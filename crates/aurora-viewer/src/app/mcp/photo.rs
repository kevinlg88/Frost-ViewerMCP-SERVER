use super::*;
use base64::Engine;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

const LONG_SIDE: u32 = 1280;
const QUALITY: u8 = 85;
const SETTLE: Duration = Duration::from_secs(3);
const ROOM: f32 = 1.2;
const NEAREST_WORN: f32 = 1.2;
const AVATAR_RADIUS: f32 = 1.1;
const JOINT_RADIUS: f32 = 0.15;

type Pixels = (u32, u32, Vec<u8>);
type Encoded = Result<(u32, u32, Vec<u8>), String>;

#[derive(Default)]
pub(super) enum Shutter {
    #[default]
    Idle,
    Wanted,
    Pending,
    Taken(Pixels),
}

pub(super) enum Step {
    Settle { at: Instant, moved: bool },
    Take { moved: bool },
    Encode { answer: Receiver<Encoded> },
}

impl Step {
    pub(super) fn limit(&self) -> Duration {
        Duration::from_secs(20)
    }
}

fn encode((width, height, rgba): Pixels) -> Encoded {
    let image = image::RgbaImage::from_raw(width, height, rgba).ok_or("The picture is damaged.")?;
    let scale = (LONG_SIDE as f32 / width.max(height).max(1) as f32).min(1.0);
    let side = |v: u32| ((v as f32 * scale).round() as u32).max(1);
    let image = image::imageops::resize(&image, side(width), side(height), image::imageops::FilterType::Triangle);
    let (width, height) = image.dimensions();
    let image = image::DynamicImage::ImageRgba8(image).into_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, QUALITY)
        .encode_image(&image)
        .map_err(|error| format!("The picture could not be encoded: {error}"))?;
    Ok((width, height, out))
}

fn keep(jpeg: &[u8]) -> Option<String> {
    let folder = data_folder()?.join("photos");
    std::fs::create_dir_all(&folder).ok()?;
    let path = folder.join(chrono::Local::now().format("%Y-%m-%d %H-%M-%S%.3f.jpg").to_string());
    std::fs::write(&path, jpeg).ok()?;
    Some(path.display().to_string())
}

impl App {
    fn mcp_joint(&self, joint: &str) -> Result<(Vec3, f32), String> {
        let index = self.world.avatar_lib.rig.names.get(joint);
        let index = *index.ok_or_else(|| format!("The avatar has no bone named {joint}."))?;
        let frame = crate::ik_edit::Frame::new(&self.world).ok_or("The avatar is not drawn yet.")?;
        let place = frame.joints.get(index).ok_or("The avatar is not drawn yet.")?;
        Ok((place.w_axis.truncate(), JOINT_RADIUS))
    }

    fn mcp_frame(&self, object: Uuid) -> Result<(Vec3, f32), String> {
        if object == self.world.agent_id {
            return Ok((self.world.agent.position, AVATAR_RADIUS));
        }
        let index = self.mcp_object_allowed(object)?;
        let now = Instant::now();
        let mut ids = vec![object];
        if crate::build::root_of(&self.world, index) == index {
            ids.extend(self.mcp_children(index));
        }
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for id in &ids {
            let Some(prim) = crate::camera::focus_object_geom(&self.world, id, now) else {
                continue;
            };
            let half = Vec3::splat(prim.scale.length() / 2.0);
            low = low.min(prim.position - half);
            high = high.max(prim.position + half);
        }
        if !low.is_finite() || !high.is_finite() {
            return Err("That object cannot be framed: it may be a HUD.".into());
        }
        Ok(((low + high) / 2.0, (high - low).length() / 2.0))
    }

    pub(super) fn mcp_photo(&mut self, arguments: &Value) -> Result<Next, String> {
        if self.mcp.pending.iter().any(|p| matches!(p.stage, Stage::Photo(_))) {
            return Err("Another photo is being taken: wait for it.".into());
        }
        let window = self.gfx.as_ref().and_then(|gfx| self.window_hidden.minimized_for_mute(&gfx.window));
        if window == Some(true) {
            return Err("The viewer is minimized and draws nothing: ask the user to open its window, even behind others.".into());
        }
        let turn = prims::one_number(arguments, "angle", -360.0, 360.0)?;
        let rise = number(arguments, "elevation", 20.0, -89.0, 89.0)?.to_radians();
        let asked = prims::one_number(arguments, "distance", 0.2, 100.0)?;
        let joint = text(arguments, "joint")?;
        let object = match optional_id(arguments, "object_id")? {
            Some(id) if !joint.is_empty() && id != self.world.agent_id => {
                return Err("joint is a bone of the user's avatar: leave object_id out.".into());
            }
            None if !joint.is_empty() => Some(self.world.agent_id),
            object => object,
        };
        let Some(object) = object else {
            return Ok(Next::Enter(Stage::Photo(Step::Settle {
                at: Instant::now(),
                moved: false,
            })));
        };
        let (center, radius) = if joint.is_empty() { self.mcp_frame(object)? } else { self.mcp_joint(joint)? };
        let worn = self
            .world
            .objects
            .index_of_uuid(&object)
            .map(|index| crate::build::root_of(&self.world, index))
            .and_then(|root| self.world.objects.get(root))
            .is_some_and(|root| root.is_attachment() || object == self.world.agent_id);
        let from = self.camera.position - center;
        let usual = if worn { self.world.agent.yaw } else { from.y.atan2(from.x) };
        let turn = turn.map_or(usual, f32::to_radians);
        let toward = Vec3::new(turn.cos() * rise.cos(), turn.sin() * rise.cos(), rise.sin());
        let nearest = if worn && joint.is_empty() { NEAREST_WORN } else { 0.3 };
        let framed = (radius * ROOM / (self.camera.fov_y / 2.0).sin().max(0.1)).clamp(nearest, 200.0);
        let distance = asked.unwrap_or(framed);
        self.camera
            .look_from(center + toward * distance, center, &mut self.world.agent, &self.settings.camera);
        Ok(Next::Enter(Stage::Photo(Step::Settle {
            at: Instant::now() + SETTLE,
            moved: true,
        })))
    }

    pub(super) fn mcp_photo_step(&mut self, step: Step) -> Next {
        match step {
            Step::Settle { at, moved } if Instant::now() < at => Next::Wait(Stage::Photo(Step::Settle { at, moved })),
            Step::Settle { moved, .. } => {
                self.mcp.shutter = Shutter::Wanted;
                Next::Enter(Stage::Photo(Step::Take { moved }))
            }
            Step::Take { moved } => {
                if !matches!(self.mcp.shutter, Shutter::Taken(_)) {
                    return Next::Wait(Stage::Photo(Step::Take { moved }));
                }
                let Shutter::Taken(pixels) = std::mem::take(&mut self.mcp.shutter) else {
                    return Next::Done(Err("The picture is gone.".into()));
                };
                if moved {
                    self.camera.reset_controls_view(&mut self.world.agent, &self.settings.camera);
                }
                let (reply, answer) = sync_channel(1);
                std::thread::spawn(move || {
                    let _ = reply.send(encode(pixels));
                });
                Next::Enter(Stage::Photo(Step::Encode { answer }))
            }
            Step::Encode { answer } => match answer.try_recv() {
                Err(TryRecvError::Empty) => Next::Wait(Stage::Photo(Step::Encode { answer })),
                Err(TryRecvError::Disconnected) => Next::Done(Err("The picture could not be encoded.".into())),
                Ok(Err(reason)) => Next::Done(Err(reason)),
                Ok(Ok((width, height, jpeg))) => Next::Done(Ok(json!({
                    "width": width,
                    "height": height,
                    "file": keep(&jpeg),
                    aurora_mcp::IMAGE: base64::engine::general_purpose::STANDARD.encode(&jpeg),
                }))),
            },
        }
    }

    pub(super) fn mcp_photo_late(&mut self) -> ToolResult {
        self.mcp.shutter = Shutter::Idle;
        Err("The viewer drew no picture in time. Its window may be minimized: ask the user to open it.".into())
    }

    pub(in crate::app) fn mcp_photo_request(&mut self, renderer: &mut aurora_render::Renderer) {
        let busy = self.report_abuse.capture_pending
            || self.inventory_images.auto_capture_pending
            || self.inventory_images.capturing.is_some()
            || self.scene_capture_pending
            || renderer.capture_request
            || renderer.capture_scene;
        if matches!(self.mcp.shutter, Shutter::Wanted) && !busy {
            renderer.capture_scene = true;
            self.mcp.shutter = Shutter::Pending;
        }
    }

    pub(in crate::app) fn mcp_photo_taken(&mut self, renderer: &mut aurora_render::Renderer) {
        if matches!(self.mcp.shutter, Shutter::Pending)
            && let Some(pixels) = renderer.captured.take()
        {
            self.mcp.shutter = Shutter::Taken(pixels);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_photo_is_scaled_and_readable() {
        let (width, height, jpeg) = encode((2560, 640, vec![200; 2560 * 640 * 4])).expect("photo");
        assert_eq!((width, height), (1280, 320));
        let read = image::load_from_memory(&jpeg).expect("jpeg");
        assert_eq!((read.width(), read.height()), (1280, 320));
        assert!(encode((10, 10, vec![0; 3])).is_err());
    }
}
