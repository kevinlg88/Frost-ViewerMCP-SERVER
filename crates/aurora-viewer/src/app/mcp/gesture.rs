use super::*;
use crate::text_validation::{Policy, require};
use aurora_assets::gesture::{ANIM_STOP, Gesture, Step, WAIT_ANIMATIONS, WAIT_TIME};

const GESTURE: i32 = 21;
const ANIMATION: i32 = 20;
const SOUND: i32 = 1;
const MOST_BYTES: usize = 1000;
const MOST_STEPS: usize = 50;
const MOST_CHAT: usize = 255;

fn line<'a>(value: &'a Value, name: &str, most: usize) -> Result<&'a str, String> {
    let line = text(value, name)?.trim();
    if line.len() > most {
        return Err(format!("{name} is longer than {most} bytes."));
    }
    if line.chars().any(char::is_control) {
        return Err(format!("{name} must be a single line."));
    }
    Ok(line)
}

fn step(value: &Value, item: &impl Fn(Uuid, i32) -> Result<(String, Uuid), String>) -> Result<Step, String> {
    let flag = |name: &str| match &value[name] {
        Value::Null => Ok(false),
        Value::Bool(on) => Ok(*on),
        _ => Err(format!("{name} must be true or false.")),
    };
    Ok(match text(value, "type")? {
        "chat" => {
            let said = line(value, "text", MOST_CHAT)?;
            if said.is_empty() {
                return Err("a chat step needs text.".into());
            }
            Step::Chat {
                text: said.to_owned(),
                flags: 0,
            }
        }
        "animation" => {
            let (name, asset) = item(required_id(value, "item_id")?, ANIMATION)?;
            Step::Animation {
                name,
                asset,
                flags: if flag("stop")? { ANIM_STOP } else { 0 },
            }
        }
        "sound" => {
            let (name, asset) = item(required_id(value, "item_id")?, SOUND)?;
            Step::Sound { name, asset, flags: 0 }
        }
        "wait" => {
            let seconds = number(value, "seconds", 0.0, 0.0, 3600.0)?;
            let animations = flag("until_animations_end")?;
            if seconds == 0.0 && !animations {
                return Err("a wait step needs seconds or until_animations_end.".into());
            }
            Step::Wait {
                seconds,
                flags: if seconds > 0.0 { WAIT_TIME } else { 0 } | if animations { WAIT_ANIMATIONS } else { 0 },
            }
        }
        other => return Err(format!("\"{other}\" is not a step type: use chat, animation, sound or wait.")),
    })
}

fn definition(arguments: &Value, item: &impl Fn(Uuid, i32) -> Result<(String, Uuid), String>) -> Result<Gesture, String> {
    let trigger = line(arguments, "trigger", MOST_CHAT)?;
    if trigger.contains(char::is_whitespace) {
        return Err("trigger must be a single word, such as /open.".into());
    }
    let replacement = line(arguments, "replace_with", MOST_CHAT)?;
    if trigger.is_empty() && !replacement.is_empty() {
        return Err("replace_with needs a trigger.".into());
    }
    let steps = arguments["steps"]
        .as_array()
        .filter(|steps| !steps.is_empty())
        .ok_or("steps is missing.")?;
    if steps.len() > MOST_STEPS {
        return Err(format!("A gesture made here holds {MOST_STEPS} steps at most."));
    }
    let steps = steps
        .iter()
        .enumerate()
        .map(|(index, value)| step(value, item).map_err(|reason| format!("Step {}: {reason}", index + 1)))
        .collect::<Result<_, _>>()?;
    Ok(Gesture {
        trigger: trigger.to_owned(),
        replacement: replacement.to_owned(),
        steps,
        ..Default::default()
    })
}

impl App {
    pub(super) fn mcp_create_gesture(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_inventory_allowed()?;
        let name = text(arguments, "name")?.trim().to_owned();
        if name.is_empty() {
            return Err("name is missing.".into());
        }
        check_label(&name, "name", 63)?;
        require(Policy::PrintableNoPipe, &name)?;
        let items = &self.world.inventory.items;
        let gesture = definition(arguments, &|id, kind| {
            let item = items.get(&id).ok_or("There is no such item in the inventory.")?;
            if item.asset_type != kind || item.asset_id.is_nil() {
                return Err(format!(
                    "{} is not {} that can be used.",
                    item.name,
                    if kind == SOUND { "a sound" } else { "an animation" }
                ));
            }
            Ok((item.name.clone(), item.asset_id))
        })?;
        let data = gesture.encode().map_err(|error| error.to_string())?;
        if data.len() > MOST_BYTES {
            return Err(format!(
                "The gesture is too long for Second Life ({} of {MOST_BYTES} bytes).",
                data.len()
            ));
        }
        let parent = self.mcp_new_item_folder(arguments, GESTURE)?;
        let request = self.mcp.issue();
        self.send(NetCommand::CreateGestureItem {
            request,
            parent,
            name,
            data,
            permissions: None,
        });
        Ok(Next::Enter(Stage::Gesture { request }))
    }

    pub(super) fn mcp_gesture_created(&mut self, request: Uuid) -> Next {
        let Some(Answer::Created(result)) = self.mcp.answers.remove(&request) else {
            return Next::Wait(Stage::Gesture { request });
        };
        Next::Done(result.map_or_else(
            |reason| Err(format!("The gesture could not be created: {reason}")),
            |item| {
                let row = json!({
                    "item_id": item.id,
                    "name": item.name,
                    "folder_id": item.parent,
                    "next_owner": rights(item.next_owner_mask),
                    "active": false,
                });
                self.world.inventory.add_items(vec![item]);
                Ok(row)
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(id: Uuid, kind: i32) -> Result<(String, Uuid), String> {
        match (id.as_u128(), kind) {
            (1, ANIMATION) => Ok(("Wave".into(), Uuid::from_u128(11))),
            (2, SOUND) => Ok(("Bell".into(), Uuid::from_u128(12))),
            _ => Err("wrong item".into()),
        }
    }

    fn id(n: u128) -> String {
        Uuid::from_u128(n).to_string()
    }

    #[test]
    fn a_gesture_keeps_its_steps_in_order_through_the_asset() {
        let arguments = json!({
            "trigger": "/open",
            "replace_with": "olá",
            "steps": [
                { "type": "animation", "item_id": id(1) },
                { "type": "chat", "text": "Hello there" },
                { "type": "sound", "item_id": id(2) },
                { "type": "wait", "seconds": 1.5, "until_animations_end": true },
                { "type": "animation", "item_id": id(1), "stop": true },
            ],
        });
        let gesture = definition(&arguments, &find).expect("valid");
        assert_eq!(gesture.trigger, "/open");
        assert_eq!(gesture.key, aurora_assets::gesture::KEY_NONE);
        assert_eq!(
            gesture.steps[1],
            Step::Chat {
                text: "Hello there".into(),
                flags: 0
            }
        );
        assert_eq!(
            gesture.steps[3],
            Step::Wait {
                seconds: 1.5,
                flags: WAIT_TIME | WAIT_ANIMATIONS
            }
        );
        assert!(matches!(gesture.steps[4], Step::Animation { flags: ANIM_STOP, .. }));
        assert_eq!(Gesture::decode(&gesture.encode().expect("encode")).expect("decode"), gesture);
    }

    #[test]
    fn a_wrong_gesture_is_refused_before_anything_is_sent() {
        for wrong in [
            json!({}),
            json!({ "steps": [] }),
            json!({ "steps": [{ "type": "chat" }] }),
            json!({ "steps": [{ "type": "chat", "text": "a\nb" }] }),
            json!({ "steps": [{ "type": "dance" }] }),
            json!({ "steps": [{ "type": "wait" }] }),
            json!({ "steps": [{ "type": "wait", "seconds": -1 }] }),
            json!({ "steps": [{ "type": "sound", "item_id": id(1) }] }),
            json!({ "trigger": "two words", "steps": [{ "type": "chat", "text": "a" }] }),
            json!({ "replace_with": "x", "steps": [{ "type": "chat", "text": "a" }] }),
            json!({ "steps": vec![json!({ "type": "chat", "text": "a" }); MOST_STEPS + 1] }),
        ] {
            assert!(definition(&wrong, &find).is_err(), "{wrong}");
        }
    }
}
