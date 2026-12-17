use super::*;
use crate::text_validation::{Policy, require};
use aurora_net::inventory::notecard::Notecard;

const NOTECARD: i32 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Card {
    object: Uuid,
    item: Uuid,
}

pub(super) enum Step {
    Read {
        card: Card,
    },
    Check {
        card: Card,
        text: String,
        expected: String,
    },
    Save {
        card: Card,
        request: Uuid,
        md5: String,
        backup: String,
    },
    Create {
        request: Uuid,
        md5: String,
    },
}

impl Step {
    pub(super) fn limit(&self) -> Duration {
        Duration::from_secs(40)
    }

    pub(super) fn late(&self) -> &'static str {
        match self {
            Step::Read { .. } | Step::Check { .. } => "Second Life did not send the notecard in time. Nothing was changed.",
            Step::Save { .. } => "The save was not confirmed in time. Read the notecard again before retrying.",
            Step::Create { .. } => "The new notecard was not confirmed in time. Look for it before creating it again.",
        }
    }
}

impl App {
    pub(super) fn mcp_note_event(&mut self, ev: &NetEvent) {
        let (card, result) = match ev {
            NetEvent::InventoryPreview { item, result, .. } => (
                Card {
                    object: Uuid::nil(),
                    item: *item,
                },
                result,
            ),
            NetEvent::TaskNotecardPreview { object, item, result, .. } => (
                Card {
                    object: *object,
                    item: *item,
                },
                result,
            ),
            _ => return,
        };
        if self.mcp.cards_wanted.remove(&card) {
            self.mcp.cards.insert(card, result.clone());
        }
    }

    fn mcp_card(&self, card: Card) -> Result<InvItem, String> {
        let item = if card.object.is_nil() {
            self.mcp_inventory_allowed()?;
            let found = self.world.inventory.items.get(&card.item).cloned();
            found.ok_or("There is no such item in the inventory.")?
        } else {
            self.mcp_object_allowed(card.object)?;
            let found = self.mcp_content(card.object, card.item)?.to_inv_item();
            found.ok_or("That is not an item.")?
        };
        if item.asset_type != NOTECARD {
            return Err(format!("{} is not a notecard.", item.name));
        }
        if self.world.rlva.has("viewnote") {
            return Err("A restriction (RLVa) on the avatar forbids opening notecards now.".into());
        }
        Ok(item)
    }

    fn mcp_load_card(&mut self, card: Card) -> Result<(), String> {
        let item = self.mcp_card(card)?;
        self.mcp.cards.remove(&card);
        self.mcp.cards_wanted.insert(card);
        if card.object.is_nil() {
            self.send(NetCommand::PreviewInventoryItem(item));
        } else {
            let handle = self.mcp_region_of(card.object).ok_or("The object is gone.")?;
            self.send(NetCommand::PreviewTaskNotecard {
                handle,
                object: card.object,
                item: Box::new(item),
            });
        }
        Ok(())
    }

    fn mcp_card_of(arguments: &Value) -> Result<Card, String> {
        Ok(Card {
            object: optional_id(arguments, "object_id")?.unwrap_or_default(),
            item: required_id(arguments, "item_id")?,
        })
    }

    pub(super) fn mcp_read_card(&mut self, arguments: &Value) -> Result<Next, String> {
        let card = Self::mcp_card_of(arguments)?;
        self.mcp_load_card(card)?;
        Ok(Next::Enter(Stage::Note(Step::Read { card })))
    }

    pub(super) fn mcp_save_card(&mut self, arguments: &Value) -> Result<Next, String> {
        let card = Self::mcp_card_of(arguments)?;
        let body = text(arguments, "text")?.to_owned();
        Notecard::validate_text(&body)?;
        let expected = text(arguments, "expected_md5")?.trim().to_lowercase();
        if expected.len() != 32 {
            return Err("expected_md5 is missing: call notecard_read first.".into());
        }
        let item = self.mcp_card(card)?;
        let held = if card.object.is_nil() {
            rules::held(&self.world.inventory, &item)
        } else {
            self.mcp_removable(card.object)?;
            item.owner_mask
        };
        if held & perm::MODIFY == 0 {
            return Err(format!("{} cannot be modified.", item.name));
        }
        self.mcp_load_card(card)?;
        Ok(Next::Enter(Stage::Note(Step::Check {
            card,
            text: body,
            expected,
        })))
    }

    fn mcp_write_card(&mut self, card: Card, body: &str, expected: &str, data: &[u8]) -> Result<Next, String> {
        let current = Notecard::decode(data)?;
        let found = md5_of(&current.text);
        if found != expected {
            return Err(format!(
                "The notecard changed since it was read (its md5 is now {found}). Nothing was saved: read it again and redo the edit."
            ));
        }
        let data = current.encode(body)?;
        let item = self.mcp_card(card)?;
        let folder = data_folder().ok_or("No folder for the backup. Nothing was saved.")?;
        let backup = write_backup(&folder, &item.name, card.item, "txt", &current.text)
            .map_err(|error| format!("The backup could not be written, so nothing was saved: {error}"))?;
        let request = self.mcp.issue();
        if card.object.is_nil() {
            self.send(NetCommand::SaveInventoryContent {
                request,
                item: card.item,
                asset_type: NOTECARD,
                lua: false,
                data,
            });
        } else {
            let handle = self.mcp_region_of(card.object).ok_or("The object is gone.")?;
            self.send(NetCommand::SaveTaskNotecard {
                request,
                handle,
                object: card.object,
                item: card.item,
                data,
            });
        }
        Ok(Next::Enter(Stage::Note(Step::Save {
            card,
            request,
            md5: md5_of(body),
            backup,
        })))
    }

    pub(super) fn mcp_create_card(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_inventory_allowed()?;
        let name = text(arguments, "name")?.trim().to_owned();
        if name.is_empty() {
            return Err("name is missing.".into());
        }
        check_label(&name, "name", 63)?;
        require(Policy::PrintableNoPipe, &name)?;
        let body = text(arguments, "text")?;
        let parent = self.mcp_new_item_folder(arguments, NOTECARD)?;
        let data = Notecard::default().encode(body)?;
        let request = self.mcp.issue();
        self.send(NetCommand::CreateNotecardItem {
            request,
            parent,
            name,
            data,
            permissions: None,
        });
        Ok(Next::Enter(Stage::Note(Step::Create {
            request,
            md5: md5_of(body),
        })))
    }

    pub(super) fn mcp_note_step(&mut self, step: Step) -> Next {
        match step {
            Step::Read { card } => match self.mcp.cards.remove(&card) {
                None => Next::Wait(Stage::Note(Step::Read { card })),
                Some(Err(reason)) => Next::Done(Err(format!("The notecard could not be read: {reason}"))),
                Some(Ok(data)) => Next::Done(Notecard::decode(&data).map(|note| {
                    let names = note.attachment_names(&note.text);
                    json!({
                        "item_id": card.item,
                        "object_id": (!card.object.is_nil()).then_some(card.object),
                        "md5": md5_of(&note.text),
                        "attached_items": names,
                        "text": note.text,
                    })
                })),
            },
            Step::Check { card, text, expected } => match self.mcp.cards.remove(&card) {
                None => Next::Wait(Stage::Note(Step::Check { card, text, expected })),
                Some(Err(reason)) => Next::Done(Err(format!("The current text could not be read, so nothing was saved: {reason}"))),
                Some(Ok(data)) => self
                    .mcp_write_card(card, &text, &expected, &data)
                    .unwrap_or_else(|reason| Next::Done(Err(reason))),
            },
            Step::Save {
                card,
                request,
                md5,
                backup,
            } => {
                let saved = match self.mcp.answers.remove(&request) {
                    Some(Answer::Created(result)) => result.map(|item| self.world.inventory.add_items(vec![item])),
                    Some(Answer::Noted(result)) => result,
                    _ => {
                        return Next::Wait(Stage::Note(Step::Save {
                            card,
                            request,
                            md5,
                            backup,
                        }));
                    }
                };
                if let Err(reason) = saved {
                    return Next::Done(Err(format!("The save failed: {reason}. Previous text: {backup}")));
                }
                if !card.object.is_nil() {
                    self.build.contents_changed(card.object);
                    self.mcp_list_again(card.object);
                }
                self.mcp_notice(aurora_i18n::tr!("mcp-did-save-notecard").into());
                Next::Done(Ok(
                    json!({ "item_id": card.item, "saved": true, "md5": md5, "backup_of_previous_text": backup }),
                ))
            }
            Step::Create { request, md5 } => match self.mcp.answers.remove(&request) {
                Some(Answer::Created(result)) => Next::Done(result.map_or_else(
                    |reason| Err(format!("The notecard could not be created: {reason}")),
                    |item| {
                        let row = json!({ "item_id": item.id, "name": item.name, "folder_id": item.parent, "md5": md5 });
                        self.world.inventory.add_items(vec![item]);
                        Ok(row)
                    },
                )),
                _ => Next::Wait(Stage::Note(Step::Create { request, md5 })),
            },
        }
    }
}
