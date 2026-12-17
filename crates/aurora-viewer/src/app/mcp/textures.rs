use super::*;
use aurora_assets::j2k::{DecodedImage, decode_j2k};
use aurora_prim::te::BLANK_TEXTURE;
use base64::Engine;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

const LONG_SIDE: u32 = 512;
const QUALITY: u8 = 88;
const SQUARE: u32 = 16;
const MOST_BYTES: u64 = 32 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(25);

pub(super) struct Shown {
    size: (u32, u32),
    transparent: bool,
    jpeg: Vec<u8>,
}

pub(super) struct Step {
    asset: Uuid,
    answer: Receiver<Result<Shown, String>>,
}

impl Step {
    pub(super) fn limit(&self) -> Duration {
        PATIENCE + Duration::from_secs(5)
    }
}

fn pixel(image: &DecodedImage, at: usize) -> [u8; 4] {
    let count = usize::from(image.components.max(1));
    let part = |n: usize| image.data.get(at * count + n).copied().unwrap_or(255);
    match count {
        1 => [part(0), part(0), part(0), 255],
        2 => [part(0), part(0), part(0), part(1)],
        3 => [part(0), part(1), part(2), 255],
        _ => [part(0), part(1), part(2), part(3)],
    }
}

fn show(image: &DecodedImage) -> Result<Shown, String> {
    let size = (image.width, image.height);
    let pixels = size.0 as usize * size.1 as usize;
    if pixels == 0 || image.data.len() < pixels * usize::from(image.components.max(1)) {
        return Err("The texture is damaged.".into());
    }
    let raw: Vec<u8> = (0..pixels).flat_map(|at| pixel(image, at)).collect();
    let transparent = raw.as_chunks::<4>().0.iter().any(|p| p[3] < 250);
    let picture = image::RgbaImage::from_raw(size.0, size.1, raw).ok_or("The texture is damaged.")?;
    let scale = (LONG_SIDE as f32 / size.0.max(size.1) as f32).min(1.0);
    let side = |v: u32| ((v as f32 * scale).round() as u32).max(1);
    let small = image::imageops::resize(&picture, side(size.0), side(size.1), image::imageops::FilterType::Triangle);
    let flat = image::RgbImage::from_fn(small.width(), small.height(), |x, y| {
        let [r, g, b, a] = small.get_pixel(x, y).0;
        let back = if (x / SQUARE + y / SQUARE).is_multiple_of(2) { 40.0 } else { 70.0 };
        let over = f32::from(a) / 255.0;
        image::Rgb([r, g, b].map(|c| (f32::from(c) * over + back * (1.0 - over)).round() as u8))
    });
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
        .encode_image(&flat)
        .map_err(|error| format!("The texture could not be encoded: {error}"))?;
    Ok(Shown { size, transparent, jpeg })
}

async fn fetch(http: reqwest::Client, url: String) -> Result<Vec<u8>, String> {
    let failed = |error: reqwest::Error| format!("The texture did not arrive: {}", error.without_url());
    let reply = http.get(url).send().await.map_err(failed)?.error_for_status().map_err(failed)?;
    if reply.content_length().is_some_and(|size| size > MOST_BYTES) {
        return Err("The texture is too large to show.".into());
    }
    Ok(reply.bytes().await.map_err(failed)?.to_vec())
}

impl App {
    fn mcp_texture_of(&self, arguments: &Value) -> Result<Uuid, String> {
        if let Some(object) = optional_id(arguments, "object_id")? {
            let index = self.mcp_object_allowed(object)?;
            let face = arguments["face"].as_u64().unwrap_or(0) as usize;
            if face >= self.build.num_faces(&self.world, index) {
                return Err("That face does not exist.".into());
            }
            return self.mcp_face_texture(index, face);
        }
        self.mcp_inventory_allowed()?;
        let item = required_id(arguments, "item_id")?;
        let inventory = &self.world.inventory;
        let known = inventory.items.get(&item).filter(|known| matches!(known.asset_type, 0 | 15));
        let known = known.ok_or("There is no such texture in the inventory.")?;
        if known.asset_id.is_nil() {
            return Err(format!("The viewer does not know the image of {} yet.", known.name));
        }
        Ok(known.asset_id)
    }

    pub(super) fn mcp_texture_view(&mut self, arguments: &Value) -> Result<Next, String> {
        let asset = self.mcp_texture_of(arguments)?;
        if asset.is_nil() || asset == BLANK_TEXTURE {
            return Err("That face is blank: it has no picture.".into());
        }
        let base = self.world.viewer_asset_url().ok_or("The region offers no textures now.")?;
        let url = crate::scene::textures::asset_url(&base, "texture_id", &asset);
        let http = self.net.caps_http();
        let (reply, answer) = sync_channel(1);
        self.net.runtime().spawn(async move {
            let bytes = tokio::time::timeout(PATIENCE, fetch(http, url)).await;
            let bytes = bytes.unwrap_or_else(|_| Err("The texture did not arrive in time.".into()));
            std::thread::spawn(move || {
                let shown = bytes.and_then(|bytes| {
                    let image = decode_j2k(&bytes, 0).map_err(|error| format!("The texture could not be decoded: {error}"))?;
                    show(&image)
                });
                let _ = reply.send(shown);
            });
        });
        Ok(Next::Enter(Stage::Texture(Step { asset, answer })))
    }

    pub(super) fn mcp_texture_step(&mut self, step: Step) -> Next {
        match step.answer.try_recv() {
            Err(TryRecvError::Empty) => Next::Wait(Stage::Texture(step)),
            Err(TryRecvError::Disconnected) => Next::Done(Err("The texture could not be read.".into())),
            Ok(Err(reason)) => Next::Done(Err(reason)),
            Ok(Ok(shown)) => Next::Done(Ok(json!({
                "texture_asset": step.asset,
                "width": shown.size.0,
                "height": shown.size.1,
                "has_transparency": shown.transparent,
                aurora_mcp::IMAGE: base64::engine::general_purpose::STANDARD.encode(&shown.jpeg),
            }))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32, components: u8, value: u8) -> DecodedImage {
        DecodedImage {
            width,
            height,
            components,
            data: vec![value; (width * height) as usize * usize::from(components)],
            discard: 0,
        }
    }

    #[test]
    fn a_texture_is_shown_small_with_its_transparency() {
        let shown = show(&picture(1024, 256, 4, 0)).expect("clear");
        assert!(shown.transparent);
        assert_eq!(shown.size, (1024, 256));
        let read = image::load_from_memory(&shown.jpeg).expect("jpeg").into_rgb8();
        assert_eq!(read.dimensions(), (512, 128));
        assert!(read.get_pixel(4, 4).0[0].abs_diff(40) < 6);
        assert!(read.get_pixel(20, 4).0[0].abs_diff(70) < 6);
        assert!(!show(&picture(8, 8, 3, 9)).expect("solid").transparent);
        assert!(!show(&picture(8, 8, 1, 9)).expect("grey").transparent);
        assert!(
            show(&DecodedImage {
                data: vec![0; 5],
                ..picture(8, 8, 3, 0)
            })
            .is_err()
        );
    }
}
