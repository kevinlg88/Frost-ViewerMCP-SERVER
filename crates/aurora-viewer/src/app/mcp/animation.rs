use super::*;
use crate::scene::anim::BoundAnim;
use aurora_assets::{Animation, anim::parse_animation_upload};
use glam::Quat;

const MOST_BYTES: u64 = 1024 * 1024;
const SETTLE: Duration = Duration::from_secs(2);
const EASE: Duration = Duration::from_secs(1);
const SAME_POSE: f32 = 0.5;
const FOLLOWED: f32 = 3.0;

pub(super) enum Step {
    Settle { at: Instant, id: Uuid },
    Stop { at: Instant },
}

impl Step {
    pub(super) fn limit(&self) -> Duration {
        Duration::from_secs(20)
    }

    pub(super) fn late(&self) -> &'static str {
        "The viewer drew no frame in time. Its window may be minimized: ask the user to open it."
    }
}

fn read(path: &Path) -> Result<Animation, String> {
    let anim = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("anim"));
    if !path.is_absolute() || !anim {
        return Err("path must be the full path of a .anim file.".into());
    }
    let size = std::fs::metadata(path)
        .map_err(|error| format!("The file cannot be read: {error}"))?
        .len();
    if size > MOST_BYTES {
        return Err("The file is too large for an animation.".into());
    }
    let bytes = std::fs::read(path).map_err(|error| format!("The file cannot be read: {error}"))?;
    parse_animation_upload(&bytes).map_err(|error| format!("Second Life would refuse this animation: {error}"))
}

fn priority_of(clip: &BoundAnim, joint: usize) -> Option<i32> {
    let index = clip.joints.iter().position(|j| *j == Some(joint))?;
    let track = &clip.anim.joints[index];
    (!track.rot_keys.is_empty()).then_some(if track.priority >= 0 { track.priority } else { clip.anim.base_priority })
}

fn held_rotation(clip: &BoundAnim, index: usize) -> Option<Quat> {
    let keys = &clip.anim.joints[index].rot_keys;
    let first = keys.first()?.rotation;
    keys.iter()
        .all(|k| k.rotation.angle_between(first).to_degrees() < SAME_POSE)
        .then_some(first)
}

impl App {
    pub(super) fn mcp_stop_animation(&mut self) {
        if let Some(id) = self.mcp.animation.take() {
            self.world.preview_animation(id, false);
            self.scene.anims.remove_local(&id);
        }
    }

    pub(super) fn mcp_animation(&mut self, arguments: &Value) -> Result<Next, String> {
        let path = text(arguments, "path")?;
        if path.is_empty() {
            if self.mcp.animation.is_none() {
                return Ok(Next::Done(Ok(json!({ "playing": false, "stopped": false }))));
            }
            self.mcp_stop_animation();
            return Ok(Next::Enter(Stage::Animation(Step::Stop { at: Instant::now() + EASE })));
        }
        let clip = BoundAnim::bind(read(Path::new(path))?, &self.world.avatar_lib.rig);
        if clip.joints.iter().all(Option::is_none) {
            return Err("The animation moves no bone of the avatar.".into());
        }
        self.mcp_stop_animation();
        let id = Uuid::new_v4();
        self.scene.anims.insert(id, Arc::new(clip));
        self.world.preview_animation(id, true);
        self.mcp.animation = Some(id);
        Ok(Next::Enter(Stage::Animation(Step::Settle { at: Instant::now() + SETTLE, id })))
    }

    pub(super) fn mcp_animation_step(&mut self, step: Step) -> Next {
        let (at, id) = match step {
            Step::Stop { at } if Instant::now() < at => return Next::Wait(Stage::Animation(Step::Stop { at })),
            Step::Stop { .. } => return Next::Done(Ok(json!({ "playing": false, "stopped": true }))),
            Step::Settle { at, id } => (at, id),
        };
        if self.mcp.animation != Some(id) {
            return Next::Done(Err("Another preview replaced this one.".into()));
        }
        if Instant::now() < at {
            return Next::Wait(Stage::Animation(Step::Settle { at, id }));
        }
        let Some(clip) = self.scene.anims.peek(&id) else {
            return Next::Done(Err("The preview is gone.".into()));
        };
        let Some(motions) = self.scene.motions_of(&self.world.agent_id) else {
            return Next::Wait(Stage::Animation(Step::Settle { at, id }));
        };
        let playing = motions.playing(Instant::now());
        let ours = playing.iter().any(|(motion, ..)| *motion == id);
        if !ours && clip.anim.looping {
            return Next::Wait(Stage::Animation(Step::Settle { at, id }));
        }
        let name = |joint: usize| &self.world.avatar_lib.rig.canonical_names[joint];
        let others: Vec<Value> = playing
            .iter()
            .filter(|(motion, ..)| *motion != id)
            .filter_map(|(motion, other, _, weight)| {
                let shared: Vec<(usize, i32, i32)> = clip
                    .joints
                    .iter()
                    .flatten()
                    .filter_map(|joint| Some((*joint, priority_of(&clip, *joint)?, priority_of(other, *joint)?)))
                    .collect();
                let highest = shared.iter().map(|(_, _, theirs)| *theirs).max()?;
                let stronger: Vec<_> = shared.iter().filter(|(_, mine, theirs)| theirs > mine).map(|(joint, ..)| name(*joint)).collect();
                Some(json!({
                    "animation_id": motion,
                    "shared_joints": shared.len(),
                    "highest_priority": highest,
                    "weight": weight,
                    "beats_the_preview_on": stronger,
                }))
            })
            .collect();
        let (shown, ..) = motions.held_pose();
        let astray: Vec<Value> = (0..clip.joints.len())
            .filter(|_| ours)
            .filter_map(|index| {
                let joint = clip.joints[index]?;
                let off = shown.get(joint)?.angle_between(held_rotation(&clip, index)?).to_degrees();
                (off > FOLLOWED).then(|| json!({ "joint": name(joint), "degrees_off": off.round() }))
            })
            .collect();
        let unknown: Vec<&str> = clip
            .anim
            .joints
            .iter()
            .zip(&clip.joints)
            .filter(|(_, joint)| joint.is_none())
            .map(|(track, _)| track.joint_name.as_str())
            .collect();
        Next::Done(Ok(json!({
            "playing": ours,
            "seen_by": "this viewer only",
            "looping": clip.anim.looping,
            "duration": clip.anim.duration,
            "priority": clip.anim.base_priority,
            "joints": clip.anim.joints.len(),
            "unknown_joints": unknown,
            "joints_not_following": astray,
            "others_on_the_same_joints": others,
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aurora_assets::{JointMotion, anim::RotKey};

    fn clip(angles: &[f32], priority: i32) -> Animation {
        let keys = angles.iter().enumerate().map(|(i, a)| RotKey {
            time: i as f32,
            rotation: Quat::from_rotation_x(a.to_radians()),
        });
        Animation {
            base_priority: 4,
            duration: 1.0,
            emote_name: String::new(),
            loop_in: 0.0,
            loop_out: 1.0,
            looping: true,
            ends_after: None,
            ease_in: 0.0,
            ease_out: 0.0,
            hand_pose: 0,
            joints: vec![JointMotion {
                joint_name: "mHandIndex1Left".into(),
                priority,
                rot_keys: keys.collect(),
                pos_keys: Vec::new(),
            }],
        }
    }

    #[test]
    fn a_held_joint_and_its_priority_are_read() {
        let rig = crate::scene::avatar::AvatarLibrary::load().rig;
        let joint = rig.names["mHandIndex1Left"];
        let held = BoundAnim::bind(clip(&[-40.0, -40.0], -1), &rig);
        assert_eq!(priority_of(&held, joint), Some(4));
        assert!(held_rotation(&held, 0).is_some());
        let moving = BoundAnim::bind(clip(&[0.0, -40.0], 6), &rig);
        assert_eq!(priority_of(&moving, joint), Some(6));
        assert!(held_rotation(&moving, 0).is_none());
    }

    #[test]
    fn only_a_whole_path_to_an_anim_file_is_read() {
        assert!(read(Path::new("pose.anim")).is_err());
        assert!(read(&std::env::temp_dir().join("pose.bvh")).is_err());
        assert!(read(&std::env::temp_dir().join("frost-missing.anim")).is_err());
    }
}
