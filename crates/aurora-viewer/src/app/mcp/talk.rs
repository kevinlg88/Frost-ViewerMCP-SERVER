use super::*;
use crate::world::notifications::{Data, Response};
use aurora_net::{ChatType, TouchSurface};

const MOST_WAIT: f32 = 60.0;
const TEXT_BOX_BYTES: usize = 250;
const CHAT_BYTES: usize = 1023;

pub(super) enum Step {
    Heard {
        after: u64,
        object: Option<Uuid>,
        until: Instant,
    },
    Running {
        object: Uuid,
        item: Uuid,
        want: bool,
        asked: Instant,
    },
}

impl Step {
    pub(super) fn limit(&self) -> Duration {
        match self {
            Step::Heard { .. } => Duration::from_secs_f32(MOST_WAIT + 5.0),
            Step::Running { .. } => RUNNING_DEADLINE,
        }
    }
}

fn kind_name(kind: ChatType) -> &'static str {
    match kind {
        ChatType::OwnerSay => "owner_say",
        ChatType::Debug => "script_error_or_debug",
        ChatType::Whisper => "whisper",
        ChatType::Shout => "shout",
        ChatType::Region => "region_say",
        _ => "say",
    }
}

fn after_number(arguments: &Value) -> Result<Option<u64>, String> {
    match &arguments["after"] {
        Value::Null => Ok(None),
        value => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| "after must be a number from an earlier answer.".into()),
    }
}

impl App {
    pub(super) fn mcp_messages(&mut self, arguments: &Value) -> Result<Next, String> {
        let object = optional_id(arguments, "object_id")?;
        let wait = number(arguments, "wait_seconds", 0.0, 0.0, MOST_WAIT)?;
        let after = after_number(arguments)?.unwrap_or(0);
        Ok(Next::Enter(Stage::Talk(Step::Heard {
            after,
            object,
            until: Instant::now() + Duration::from_secs_f32(wait),
        })))
    }

    fn mcp_menus(&self, object: Option<Uuid>) -> Vec<Value> {
        let ours = |id: Uuid| object.is_none_or(|wanted| wanted == id) && self.mcp_object_allowed(id).is_ok();
        self.world
            .notifications
            .list
            .iter()
            .filter_map(|note| {
                let (id, buttons) = match &note.data {
                    Data::Dialog { object, buttons, .. } => (*object, json!(buttons)),
                    Data::TextBox { object, .. } => (*object, Value::Null),
                    _ => return None,
                };
                ours(id).then(|| {
                    json!({
                        "menu_id": note.id,
                        "seconds_open": note.time.elapsed().map_or(0, |open| open.as_secs()),
                        "object_id": id,
                        "title": note.title,
                        "text": note.body,
                        "buttons": buttons,
                        "wants_text": buttons.is_null(),
                    })
                })
            })
            .collect()
    }

    fn mcp_offers(&self) -> Vec<Value> {
        let list = self.world.notifications.list.iter();
        list.filter_map(|note| match &note.data {
            Data::Inventory {
                task_offer: Some(offer), ..
            } if offer.own_object => Some(json!({
                "offer_id": note.id,
                "object_name": offer.object_name,
                "item_name": offer.item_name,
            })),
            _ => None,
        })
        .collect()
    }

    pub(super) fn mcp_accept_offer(&mut self, arguments: &Value) -> ToolResult {
        self.mcp_inventory_allowed()?;
        let wanted = arguments["offer_id"].as_u64().ok_or("offer_id is missing.")?;
        let item = self
            .mcp_offers()
            .into_iter()
            .find(|offer| offer["offer_id"] == wanted)
            .map(|offer| offer["item_name"].clone())
            .ok_or("There is no such offer from an object of the user. Use script_messages to see them.")?;
        let (commands, _) = self.world.respond_notification(wanted, Response::Accept);
        for command in commands {
            self.send(command);
        }
        Ok(json!({ "accepted": item, "next": "It arrives in the folder of its type in a few seconds: use inventory_search." }))
    }

    pub(super) fn mcp_drop_menus(&mut self, object: Uuid) {
        let root = self
            .world
            .objects
            .index_of_uuid(&object)
            .map(|index| crate::build::root_of(&self.world, index));
        let root = root.and_then(|index| self.world.objects.get(index)).map(|o| o.full_id);
        let notifications = &mut self.world.notifications;
        notifications.close_script_prompts(|from, _| from == object || Some(from) == root);
    }

    pub(super) fn mcp_say(&mut self, arguments: &Value) -> ToolResult {
        let channel = arguments["channel"]
            .as_i64()
            .and_then(|channel| i32::try_from(channel).ok())
            .filter(|channel| *channel > 0)
            .ok_or("channel must be a number above 0: public chat is not for this tool.")?;
        let message = text(arguments, "message")?.to_owned();
        if message.is_empty() || message.len() > CHAT_BYTES || message.contains('\0') {
            return Err(format!("message must have from 1 to {CHAT_BYTES} bytes."));
        }
        if !self.world.rlva.allows_channel(channel) {
            return Err("A restriction (RLVa) forbids that channel now.".into());
        }
        let after = self.world.heard.last();
        self.send(NetCommand::Chat {
            message,
            channel,
            chat_type: ChatType::Whisper,
        });
        Ok(json!({ "whispered_on": channel, "next_after": after }))
    }

    pub(super) fn mcp_talk(&mut self, step: Step) -> Next {
        match step {
            Step::Heard { after, object, until } => {
                let root_of = |id: Uuid| {
                    let index = self.world.objects.index_of_uuid(&id)?;
                    let root = crate::build::root_of(&self.world, index);
                    self.world.objects.get(root).map(|o| o.full_id)
                };
                let from = |id: Uuid| object.is_none_or(|wanted| id == wanted || root_of(id) == Some(wanted));
                let lines: Vec<Value> = self
                    .world
                    .heard
                    .after(after)
                    .filter(|line| from(line.object))
                    .map(|line| {
                        let at = chrono::DateTime::<chrono::Local>::from(line.at);
                        json!({
                            "number": line.number,
                            "time": at.format("%H:%M:%S").to_string(),
                            "object_id": line.object,
                            "name": line.name,
                            "type": kind_name(line.kind),
                            "text": line.text,
                        })
                    })
                    .collect();
                let menus = self.mcp_menus(object);
                let offers = self.mcp_offers();
                if lines.is_empty() && menus.is_empty() && offers.is_empty() && Instant::now() < until {
                    return Next::Wait(Stage::Talk(Step::Heard { after, object, until }));
                }
                Next::Done(Ok(
                    json!({ "messages": lines, "menus": menus, "offers": offers, "next_after": self.world.heard.last() }),
                ))
            }
            Step::Running { object, item, want, asked } => {
                let known = self.mcp.running.get(&(object, item)).map(|(running, _)| *running);
                if known == Some(want) {
                    return Next::Done(Ok(json!({ "object_id": object, "item_id": item, "running": want })));
                }
                let asked = if asked.elapsed() > LIST_AGAIN {
                    self.mcp_ask_running(object, item);
                    Instant::now()
                } else {
                    asked
                };
                Next::Wait(Stage::Talk(Step::Running { object, item, want, asked }))
            }
        }
    }

    fn mcp_ask_running(&mut self, object: Uuid, item: Uuid) {
        if let Some(handle) = self.mcp_region_of(object) {
            self.send(NetCommand::Build(BuildCmd::GetScriptRunning {
                handle,
                object_id: object,
                item_id: item,
            }));
        }
    }

    pub(super) fn mcp_touch(&mut self, arguments: &Value) -> ToolResult {
        let object = required_id(arguments, "object_id")?;
        let index = self.mcp_object_allowed(object)?;
        let (handle, local_id) = self.mcp_place(index)?;
        let after = self.world.heard.last();
        let faces = self.build.num_faces(&self.world, index);
        let face = match &arguments["face"] {
            Value::Null => -1,
            value => value
                .as_u64()
                .filter(|face| (*face as usize) < faces)
                .ok_or_else(|| format!("face must be a number from 0 to {}.", faces - 1))? as i32,
        };
        let middle = Vec3::new(0.5, 0.5, 0.0);
        let position = self.world.objects.get(index).map_or(Vec3::ZERO, |o| o.position);
        let surface = if face < 0 {
            TouchSurface::default()
        } else {
            TouchSurface {
                uv: middle,
                st: middle,
                face,
                position,
                ..Default::default()
            }
        };
        self.send(NetCommand::ObjectGrab {
            handle,
            local_id,
            offset: Vec3::ZERO,
            surface,
        });
        self.send(NetCommand::ObjectRelease { handle, local_id, surface });
        Ok(json!({ "object_id": object, "touched": true, "next_after": after }))
    }

    pub(super) fn mcp_answer_menu(&mut self, arguments: &Value) -> ToolResult {
        let menu = arguments["menu_id"].as_u64().ok_or("menu_id is missing.")?;
        let note = self
            .world
            .notifications
            .list
            .iter()
            .find(|note| note.id == menu)
            .ok_or("That menu is closed. Use script_messages to see the open ones.")?;
        let after = self.world.heard.last();
        let (object, channel) = match &note.data {
            Data::Dialog { object, channel, .. } | Data::TextBox { object, channel, .. } => (*object, *channel),
            _ => return Err("That is not a script menu.".into()),
        };
        self.mcp_object_allowed(object)?;
        if channel == 0 {
            return Err("That menu answers in public chat: the user must answer it.".into());
        }
        let answer = text(arguments, "answer")?.to_owned();
        let response = match &note.data {
            Data::Dialog { buttons, .. } => Response::Button(
                buttons
                    .iter()
                    .position(|button| *button == answer)
                    .ok_or_else(|| format!("answer must be one of the buttons: {}", buttons.join(" | ")))?,
            ),
            _ => Response::SendText,
        };
        if matches!(response, Response::SendText) {
            if answer.len() > TEXT_BOX_BYTES {
                return Err(format!("answer is longer than {TEXT_BOX_BYTES} bytes."));
            }
            if let Some(note) = self.world.notifications.list.iter_mut().find(|note| note.id == menu) {
                note.text.clone_from(&answer);
            }
        }
        let (commands, _) = self.world.respond_notification(menu, response);
        for command in commands {
            self.send(command);
        }
        Ok(json!({ "object_id": object, "answered": answer, "next_after": after }))
    }

    pub(super) fn mcp_script_control(&mut self, arguments: &Value) -> Result<Next, String> {
        let object = required_id(arguments, "object_id")?;
        let item = required_id(arguments, "item_id")?;
        let index = self.mcp_editable(object)?;
        let known = self.mcp_content(object, item)?;
        if known.asset_type != 10 {
            return Err(format!("{} is not a script.", known.name));
        }
        let name = known.name.clone();
        let (handle, _) = self.mcp_place(index)?;
        let want = match text(arguments, "action")? {
            "start" => true,
            "stop" => false,
            "reset" => {
                let after = self.world.heard.last();
                self.mcp_drop_menus(object);
                self.send(NetCommand::Build(BuildCmd::ScriptReset {
                    handle,
                    object_id: object,
                    item_id: item,
                }));
                return Ok(Next::Done(Ok(json!({ "name": name, "reset_sent": true, "next_after": after }))));
            }
            _ => return Err("action must be start, stop or reset.".into()),
        };
        self.mcp.running.remove(&(object, item));
        self.send(NetCommand::Build(BuildCmd::SetScriptRunning {
            handle,
            object_id: object,
            item_id: item,
            running: want,
        }));
        self.mcp_ask_running(object, item);
        Ok(Next::Enter(Stage::Talk(Step::Running {
            object,
            item,
            want,
            asked: Instant::now(),
        })))
    }
}
