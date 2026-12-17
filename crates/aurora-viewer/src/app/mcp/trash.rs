use super::*;
use crate::world::marketplace::{self as mp, Holds};
use aurora_net::inventory::operations::Mutation;
use aurora_net::slm::Listing;

const MAX_AT_ONCE: usize = 20;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bin {
    entries: Vec<Uuid>,
    objects: Vec<Uuid>,
}

impl Bin {
    fn new(arguments: &Value) -> Result<Self, String> {
        let given = |name: &str| {
            if arguments[name].is_null() {
                return Ok(Vec::new());
            }
            objects::id_list(arguments, name)
        };
        let bin = Self {
            entries: given("item_ids")?,
            objects: given("object_ids")?,
        };
        let all: HashSet<Uuid> = bin.entries.iter().chain(&bin.objects).copied().collect();
        if all.is_empty() {
            return Err("Give item_ids, object_ids or both.".into());
        }
        if all.len() > MAX_AT_ONCE || all.len() != bin.entries.len() + bin.objects.len() {
            return Err(format!("Give at most {MAX_AT_ONCE} things at once, each one once."));
        }
        Ok(bin)
    }
}

impl App {
    fn mcp_listing_of(&self, entry: Uuid) -> Option<Uuid> {
        let inventory = &self.world.inventory;
        let root = mp::root(inventory)?;
        let depth = mp::depth(inventory, root, entry);
        (depth >= 1).then(|| mp::nested_parent(inventory, entry, depth))
    }

    pub(super) fn mcp_trash(&mut self, arguments: &Value) -> Result<Next, String> {
        let bin = Bin::new(arguments)?;
        if bin.entries.iter().any(|id| self.mcp_listing_of(*id).is_some()) {
            return self.mcp_market(market::After::Trash(bin));
        }
        self.mcp_ask_trash(bin, &[])
    }

    fn mcp_trash_plan(&mut self, bin: &Bin) -> Result<Mutation, String> {
        if bin.entries.is_empty() {
            return Ok(Mutation::default());
        }
        self.mcp_inventory_allowed()?;
        let trash = self
            .world
            .inventory
            .system_folder(TRASH_FOLDER)
            .ok_or("The Trash folder was not found.")?;
        for id in &bin.entries {
            let inventory = &self.world.inventory;
            if !inventory.items.contains_key(id) && !inventory.folders.contains_key(id) {
                return Err(format!("There is no such item or folder in the inventory: {id}"));
            }
            if rules::in_type(inventory, *id, TRASH_FOLDER) {
                return Err(format!("{} is already in the Trash.", rules::name(inventory, *id)));
            }
            if inventory.folders.contains_key(id) && !rules::request_tree(&mut self.world.inventory, *id) {
                return Err("That folder is still loading: try again in a few seconds.".into());
            }
        }
        let worn = self.mcp_worn();
        let free = Holds {
            unloaded: false,
            active: HashSet::new(),
        };
        let held = std::mem::replace(&mut self.world.inventory.listing_holds, free);
        let protected = &self.settings.inventory.protected;
        let plan = rules::move_selection(&self.world.inventory, &bin.entries, trash, protected, &worn);
        self.world.inventory.listing_holds = held;
        plan
    }

    fn mcp_trash_objects(&self, bin: &Bin) -> Result<Vec<(u64, u32)>, String> {
        let place = |id: &Uuid| {
            let index = self.mcp_rezzed_root(*id)?;
            if !self.world.rlva_can_edit(index) {
                return Err("A restriction (RLVa) forbids deleting that object now.".into());
            }
            self.mcp_place(index)
        };
        bin.objects.iter().map(place).collect()
    }

    pub(super) fn mcp_ask_trash(&mut self, bin: Bin, listings: &[Listing]) -> Result<Next, String> {
        for id in &bin.entries {
            let listing = self
                .mcp_listing_of(*id)
                .and_then(|folder| listings.iter().find(|l| l.folder == folder));
            if let Some(listing) = listing {
                return Err(format!(
                    "{} belongs to the Marketplace listing {}. The listing must be deleted on the website first.",
                    rules::name(&self.world.inventory, *id),
                    listing.id
                ));
            }
        }
        self.mcp_trash_plan(&bin)?;
        self.mcp_trash_objects(&bin)?;
        let inventory = &self.world.inventory;
        let mut lines: Vec<String> = bin
            .entries
            .iter()
            .map(|id| {
                let name = rules::name(inventory, *id);
                if inventory.folders.contains_key(id) {
                    aurora_i18n::tr!("mcp-line-folder", name = name, count = mp::count_items(inventory, *id))
                } else {
                    aurora_i18n::tr!("mcp-line-item", name = name)
                }
            })
            .collect();
        lines.extend(
            bin.objects
                .iter()
                .map(|id| aurora_i18n::tr!("mcp-line-object-in-world", name = self.mcp_object_name(*id))),
        );
        lines.push(aurora_i18n::tr!("mcp-line-trash-recover").into());
        Ok(Next::Enter(Stage::Ask {
            id: Uuid::new_v4(),
            action: Action::Trash(bin),
            title: aurora_i18n::tr!("mcp-ask-trash").into(),
            lines,
        }))
    }

    pub(super) fn mcp_do_trash(&mut self, bin: Bin) -> Result<Next, String> {
        let change = self.mcp_trash_plan(&bin)?;
        let places = self.mcp_trash_objects(&bin)?;
        let trash = self
            .world
            .inventory
            .system_folder(TRASH_FOLDER)
            .ok_or("The Trash folder was not found.")?;
        let mut request = Uuid::nil();
        if !change.operations.is_empty() {
            request = self.mcp.issue();
            let inventory = &mut self.world.inventory;
            let moves = crate::world::inventory::trash_origins::TrashOrigins::moves(inventory, &change);
            inventory.trash_origins.begin(request, moves);
            self.send(NetCommand::EditInventory { request, change });
        }
        for (handle, local_id) in places {
            self.send(NetCommand::Build(BuildCmd::DeRez {
                handle,
                local_ids: vec![local_id],
                destination: aurora_net::build::derez::TRASH,
                destination_id: trash,
                group_id: self.world.groups.active,
            }));
        }
        Ok(Next::Enter(Stage::Trash { bin, request }))
    }

    pub(super) fn mcp_trashed(&mut self, bin: Bin, request: Uuid) -> Next {
        if self.mcp.answers.contains_key(&request) {
            let edited = self.mcp_inventory_edited(request);
            self.world.inventory.changed(request, edited.is_ok(), &HashMap::new());
            if let Err(reason) = edited {
                return Next::Done(Err(format!(
                    "The inventory part was not moved to the Trash: {reason}. Check what is left before retrying."
                )));
            }
        }
        let inventory = &self.world.inventory;
        let moved = bin.entries.iter().all(|id| rules::in_type(inventory, *id, TRASH_FOLDER));
        let gone = bin.objects.iter().all(|id| self.world.objects.index_of_uuid(id).is_none());
        if self.mcp.issued.contains(&request) || !moved || !gone {
            return Next::Wait(Stage::Trash { bin, request });
        }
        let total = bin.entries.len() + bin.objects.len();
        self.mcp_notice(aurora_i18n::tr!("mcp-did-trash", count = total));
        Next::Done(Ok(json!({ "in_trash": true, "item_ids": bin.entries, "object_ids": bin.objects })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trash_takes_a_short_list_without_repeats() {
        let [a, b] = [1, 2].map(Uuid::from_u128);
        assert!(Bin::new(&json!({})).is_err());
        assert!(Bin::new(&json!({ "item_ids": [a, a] })).is_err());
        assert!(Bin::new(&json!({ "item_ids": [a], "object_ids": [a] })).is_err());
        let many: Vec<Uuid> = (1..=21).map(Uuid::from_u128).collect();
        assert!(Bin::new(&json!({ "item_ids": many })).is_err());
        let wanted = Bin {
            entries: vec![a],
            objects: vec![b],
        };
        assert_eq!(Bin::new(&json!({ "item_ids": [a], "object_ids": [b] })), Ok(wanted));
    }
}
