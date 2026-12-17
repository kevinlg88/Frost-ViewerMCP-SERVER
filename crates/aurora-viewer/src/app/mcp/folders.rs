use super::*;

#[derive(Clone)]
pub(super) enum Step {
    Made {
        parent: Uuid,
        name: String,
        before: HashSet<Uuid>,
        request: Uuid,
    },
    Copied {
        folder: Uuid,
        before: HashSet<Uuid>,
        count: usize,
        request: Uuid,
    },
    Moved {
        entries: Vec<Uuid>,
        folder: Uuid,
        request: Uuid,
    },
}

impl App {
    pub(super) fn mcp_folder_create(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_inventory_allowed()?;
        let name = text(arguments, "name")?.trim().to_owned();
        if name.is_empty() {
            return Err("name is missing.".into());
        }
        check_label(&name, "name", 63)?;
        let parent = optional_id(arguments, "parent_id")?.unwrap_or(self.world.inventory.root);
        let inventory = &self.world.inventory;
        if !rules::destination(inventory, parent) {
            return Err("No folder can be created there.".into());
        }
        let before = inventory
            .folders
            .get(&parent)
            .ok_or("There is no such folder.")?
            .children
            .iter()
            .copied()
            .collect();
        let change = rules::create_folder(parent, &name)?;
        let request = self.mcp.issue();
        self.send(NetCommand::EditInventory { request, change });
        Ok(Next::Enter(Stage::Folder(Step::Made {
            parent,
            name,
            before,
            request,
        })))
    }

    fn mcp_entries(&self, folder: Uuid) -> HashSet<Uuid> {
        let known = self.world.inventory.folders.get(&folder);
        known
            .map(|f| f.children.iter().chain(&f.items).copied().collect())
            .unwrap_or_default()
    }

    pub(super) fn mcp_copy(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_inventory_allowed()?;
        let entries = objects::id_list(arguments, "item_ids")?;
        let folder = required_id(arguments, "folder_id")?;
        let inventory = &self.world.inventory;
        if inventory.in_folder_type(folder, TRASH_FOLDER) {
            return Err("Nothing can be copied into the Trash.".into());
        }
        if crate::world::marketplace::root(inventory).is_some_and(|root| rules::ancestors(inventory, folder).any(|up| up == root)) {
            return Err("Use marketplace_package to put copies in Marketplace Listings.".into());
        }
        for id in &entries {
            if self.world.inventory.folders.contains_key(id) && !rules::request_tree(&mut self.world.inventory, *id) {
                return Err("A folder is still loading: try again in a few seconds.".into());
            }
        }
        let worn = self.mcp_worn();
        let protected = &self.settings.inventory.protected;
        let change = rules::paste(&self.world.inventory, &entries, folder, false, false, protected, &worn)?;
        let before = self.mcp_entries(folder);
        let count = rules::roots(&self.world.inventory, &entries).len();
        let request = self.mcp.issue();
        self.send(NetCommand::EditInventory { request, change });
        Ok(Next::Enter(Stage::Folder(Step::Copied {
            folder,
            before,
            count,
            request,
        })))
    }

    pub(super) fn mcp_move(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_inventory_allowed()?;
        let entries = objects::id_list(arguments, "item_ids")?;
        let folder = required_id(arguments, "folder_id")?;
        let inventory = &self.world.inventory;
        if inventory.in_folder_type(folder, TRASH_FOLDER) {
            return Err("Use trash for that.".into());
        }
        let listings = crate::world::marketplace::root(inventory);
        if listings.is_some_and(|root| {
            entries
                .iter()
                .chain([&folder])
                .any(|id| rules::ancestors(inventory, *id).any(|up| up == root))
        }) {
            return Err("Marketplace Listings is only changed with the marketplace tools.".into());
        }
        let worn = self.mcp_worn();
        let change = rules::move_selection(inventory, &entries, folder, &self.settings.inventory.protected, &worn)?;
        let mut request = Uuid::nil();
        if !change.operations.is_empty() {
            request = self.mcp.issue();
            self.send(NetCommand::EditInventory { request, change });
        }
        Ok(Next::Enter(Stage::Folder(Step::Moved { entries, folder, request })))
    }

    pub(super) fn mcp_folder_step(&mut self, step: Step) -> Next {
        let request = match &step {
            Step::Made { request, .. } | Step::Copied { request, .. } | Step::Moved { request, .. } => *request,
        };
        if let Some(Answer::Edited(result)) = self.mcp.answers.remove(&request) {
            let mut reply = match *result {
                Ok(reply) => reply,
                Err(reason) => {
                    self.world.inventory.changed(request, false, &HashMap::new());
                    return Next::Done(Err(format!(
                        "The change was not completed: {reason}. Look with inventory_list before retrying."
                    )));
                }
            };
            let inventory = &mut self.world.inventory;
            inventory.remove(&reply.removed);
            inventory.apply(std::mem::take(&mut reply.contents));
            inventory.created_folders(std::mem::take(&mut reply.folders));
            if !reply.copies.is_empty() {
                self.mcp.issued.insert(request);
                self.send(NetCommand::FinishInventoryCopies { request, reply });
                return Next::Wait(Stage::Folder(step));
            }
            inventory.changed(request, true, &HashMap::new());
        }
        if self.mcp.issued.contains(&request) {
            return Next::Wait(Stage::Folder(step));
        }
        let inventory = &self.world.inventory;
        match &step {
            Step::Made { parent, name, before, .. } => {
                let made = inventory.folders.get(parent).and_then(|up| {
                    let new = |id: &&Uuid| !before.contains(id) && rules::name(inventory, **id) == *name;
                    up.children.iter().find(new).copied()
                });
                match made {
                    Some(id) => Next::Done(Ok(json!({ "folder_id": id, "path": self.mcp_path(id) }))),
                    None => Next::Wait(Stage::Folder(step)),
                }
            }
            Step::Copied { folder, before, count, .. } => {
                let new: Vec<Uuid> = self.mcp_entries(*folder).difference(before).copied().collect();
                if new.len() < *count {
                    return Next::Wait(Stage::Folder(step));
                }
                let row = |id: &Uuid| json!({ "id": id, "name": rules::name(inventory, *id) });
                let rows: Vec<Value> = new.iter().map(row).collect();
                Next::Done(Ok(json!({ "copies": rows, "folder_id": folder, "path": self.mcp_path(*folder) })))
            }
            Step::Moved { entries, folder, .. } => {
                if !entries.iter().all(|id| rules::parent(inventory, *id) == Some(*folder)) {
                    return Next::Wait(Stage::Folder(step));
                }
                Next::Done(Ok(json!({ "moved": entries, "folder_id": folder, "path": self.mcp_path(*folder) })))
            }
        }
    }
}
