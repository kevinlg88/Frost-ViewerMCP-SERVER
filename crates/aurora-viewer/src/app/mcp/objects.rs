use super::*;
use crate::text_validation::{Policy, require_edit};

const MAX_PRICE: u64 = 999_999_999;
const OBJECTS_FOLDER: i32 = 6;
const MAX_LINKED: usize = 250;
const SELL: &[&str] = &["no", "original", "copy", "contents"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Offer {
    sell: u8,
    price: i32,
}

#[derive(Clone, Copy)]
pub(super) struct Known {
    pub(super) offer: Offer,
    owner_mask: u32,
    pub(super) next_owner_mask: u32,
}

impl Known {
    pub(super) fn of(props: &aurora_net::build::ObjectProps) -> Self {
        Self {
            offer: Offer {
                sell: props.sale_type,
                price: props.sale_price,
            },
            owner_mask: props.owner_mask,
            next_owner_mask: props.next_owner_mask,
        }
    }
}

pub(super) struct Label {
    name: Option<String>,
    description: Option<String>,
}

impl Label {
    fn matches(&self, name: &str, description: &str) -> bool {
        self.name.as_deref().is_none_or(|wanted| wanted == name) && self.description.as_deref().is_none_or(|wanted| wanted == description)
    }
}

pub(super) fn sale(offer: Offer) -> Value {
    json!({
        "sell": SELL.get(usize::from(offer.sell)),
        "price": (offer.sell != 0).then_some(offer.price),
    })
}

fn new_offer(arguments: &Value) -> Result<Offer, String> {
    let sell = SELL
        .iter()
        .position(|known| arguments["sell"].as_str() == Some(known))
        .ok_or("sell must be no, original, copy or contents.")? as u8;
    if sell == 0 {
        return Ok(Offer { sell, price: 0 });
    }
    let price = arguments["price"]
        .as_u64()
        .filter(|price| *price <= MAX_PRICE)
        .ok_or_else(|| format!("price must be a whole number from 0 to {MAX_PRICE}."))?;
    Ok(Offer { sell, price: price as i32 })
}

fn offer_text(offer: Offer) -> String {
    let price = offer.price.to_string();
    match offer.sell {
        0 => aurora_i18n::tr!("mcp-sale-none").into(),
        1 => aurora_i18n::tr!("mcp-sale-original", price = price),
        2 => aurora_i18n::tr!("mcp-sale-copy", price = price),
        _ => aurora_i18n::tr!("mcp-sale-contents", price = price),
    }
}

fn new_label(arguments: &Value) -> Result<Label, String> {
    let given = |field: &str| -> Result<Option<String>, String> {
        if arguments[field].is_null() {
            return Ok(None);
        }
        text(arguments, field).map(|value| Some(value.trim().to_owned()))
    };
    let label = Label {
        name: given("name")?,
        description: given("description")?,
    };
    if label.name.is_none() && label.description.is_none() {
        return Err("Give name, description or both.".into());
    }
    if label.name.as_deref() == Some("") {
        return Err("name is empty.".into());
    }
    check_label(label.name.as_deref().unwrap_or_default(), "name", 63)?;
    check_label(label.description.as_deref().unwrap_or_default(), "description", 127)?;
    for value in label.name.iter().chain(&label.description) {
        require_edit(Policy::PrintableNoPipe, "", value)?;
    }
    Ok(label)
}

pub(super) fn id_list(arguments: &Value, name: &str) -> Result<Vec<Uuid>, String> {
    let list = arguments[name].as_array().ok_or_else(|| format!("{name} must be a list of ids."))?;
    if list.is_empty() || list.len() > MAX_LINKED {
        return Err(format!("{name} must have from 1 to {MAX_LINKED} ids."));
    }
    list.iter()
        .map(|value| {
            value
                .as_str()
                .and_then(|value| Uuid::parse_str(value).ok())
                .filter(|id| !id.is_nil())
                .ok_or_else(|| format!("{name} has an invalid id."))
        })
        .collect()
}

impl App {
    pub(super) fn mcp_children(&self, index: usize) -> Vec<Uuid> {
        let objects = &self.world.objects;
        let Some(root) = objects.get(index) else { return Vec::new() };
        objects
            .children_of(&root.key)
            .iter()
            .filter_map(|child| objects.get(*child))
            .filter(|o| !o.is_avatar())
            .map(|o| o.full_id)
            .collect()
    }

    fn mcp_is_root(&self, object: Uuid) -> bool {
        let index = self.world.objects.index_of_uuid(&object);
        index.is_some_and(|index| crate::build::root_of(&self.world, index) == index)
    }

    pub(super) fn mcp_editable(&self, object: Uuid) -> Result<usize, String> {
        let index = self.mcp_object_allowed(object)?;
        if !self.build.can_modify(&self.world, index) {
            return Err(format!("{} cannot be modified.", self.mcp_object_name(object)));
        }
        Ok(index)
    }

    pub(super) fn mcp_place(&self, index: usize) -> Result<(u64, u32), String> {
        let o = self.world.objects.get(index).ok_or("The object is gone.")?;
        Ok((o.key.region, o.key.local_id))
    }

    pub(super) fn mcp_rezzed_root(&self, object: Uuid) -> Result<usize, String> {
        let index = self.mcp_editable(object)?;
        if crate::build::root_of(&self.world, index) != index {
            return Err(format!("{object} is a child prim: give the root of its object."));
        }
        if self.world.objects.get(index).is_some_and(|o| o.is_attachment()) {
            return Err(format!("{} is worn: rez it first.", self.mcp_object_name(object)));
        }
        Ok(index)
    }

    fn mcp_ask_properties(&mut self, object: Uuid) {
        if let Some(handle) = self.mcp_region_of(object) {
            self.send(NetCommand::RequestObjectProperties { handle, object });
        }
    }

    pub(super) fn mcp_rename(&mut self, arguments: &Value) -> Result<Next, String> {
        let label = new_label(arguments)?;
        let of = match (optional_id(arguments, "object_id")?, optional_id(arguments, "item_id")?) {
            (Some(object), Some(item)) => RightsOf::Content { object, item },
            (Some(object), None) => RightsOf::Object(object),
            (None, Some(item)) => RightsOf::Item(item),
            (None, None) => return Err("Give item_id, object_id or both.".into()),
        };
        let mut request = Uuid::nil();
        match of {
            RightsOf::Object(object) => {
                let index = self.mcp_editable(object)?;
                let (handle, local_id) = self.mcp_place(index)?;
                if let Some(name) = label.name.clone() {
                    self.send(NetCommand::Build(BuildCmd::SetName {
                        handle,
                        local_ids: vec![local_id],
                        name,
                    }));
                }
                if let Some(description) = label.description.clone() {
                    self.send(NetCommand::Build(BuildCmd::SetDescription {
                        handle,
                        local_ids: vec![local_id],
                        description,
                    }));
                }
                self.mcp.names.remove(&object);
                self.mcp_ask_properties(object);
            }
            RightsOf::Content { object, item } => {
                let index = self.mcp_removable(object)?;
                let (handle, local_id) = self.mcp_place(index)?;
                let mut changed = self.mcp_content(object, item)?.clone();
                if changed.owner_mask & perm::MODIFY == 0 {
                    return Err(format!("{} cannot be modified.", changed.name));
                }
                if let Some(name) = label.name.clone() {
                    let taken = self.build.contents.objects.get(&object).is_some_and(|inventory| {
                        let other = |i: &TaskItem| i.item_id != item && !i.is_folder && i.name == name;
                        inventory.items.iter().any(other)
                    });
                    if taken {
                        return Err(format!("Another item in that prim is already called {name}."));
                    }
                    changed.name = name;
                }
                if let Some(description) = label.description.clone() {
                    changed.description = description;
                }
                self.send(NetCommand::Build(BuildCmd::UpdateTaskInventory {
                    handle,
                    local_id,
                    item: Box::new(changed),
                }));
                self.build.contents_changed(object);
                self.mcp_list_again(object);
            }
            RightsOf::Item(item) => {
                self.mcp_inventory_allowed()?;
                let inventory = &self.world.inventory;
                let known = inventory.items.get(&item).ok_or("There is no such item in the inventory.")?;
                if !rules::renameable(inventory, item) {
                    return Err(format!("{} cannot be renamed.", known.name));
                }
                let name = label.name.clone().unwrap_or_else(|| known.name.clone());
                let description = label.description.clone().unwrap_or_else(|| known.desc.clone());
                let change = rules::patch(inventory, item, aurora_llsd::llsd_map! { "name" => name, "desc" => description })?;
                request = self.mcp.issue();
                self.send(NetCommand::EditInventory { request, change });
            }
        }
        Ok(Next::Enter(Stage::Rename {
            of,
            label,
            asked: Instant::now(),
            request,
        }))
    }

    pub(super) fn mcp_renamed(&mut self, of: RightsOf, label: Label, asked: Instant, request: Uuid) -> Next {
        let again = asked.elapsed() > LIST_AGAIN;
        let (now, mut reply) = match of {
            RightsOf::Object(object) => {
                if again {
                    self.mcp_ask_properties(object);
                }
                (self.mcp.names.get(&object).cloned(), json!({ "object_id": object }))
            }
            RightsOf::Content { object, item } => {
                let inventory = self.build.contents.objects.get(&object);
                let listed = inventory.is_some_and(|inv| !inv.loading && inv.requested.is_some());
                let known = self.mcp_content(object, item).ok().filter(|_| listed);
                let now = known.map(|i| (i.name.clone(), i.description.clone()));
                if again && listed {
                    self.mcp_list_again(object);
                }
                (now, json!({ "object_id": object, "item_id": item }))
            }
            RightsOf::Item(item) => {
                match self.mcp_inventory_edited(request) {
                    Ok(true) => {}
                    Ok(false) => {
                        return Next::Wait(Stage::Rename { of, label, asked, request });
                    }
                    Err(reason) => return Next::Done(Err(format!("The item was not renamed: {reason}"))),
                }
                if again {
                    let owner = self.world.agent_id;
                    self.send(NetCommand::FetchItems { items: vec![item], owner });
                }
                let known = self.world.inventory.items.get(&item);
                (known.map(|i| (i.name.clone(), i.desc.clone())), json!({ "item_id": item }))
            }
        };
        if let Some((name, description)) = now.filter(|(name, description)| label.matches(name, description)) {
            self.mcp_notice(aurora_i18n::tr!("mcp-did-relabel", name = name.clone()));
            reply["name"] = json!(name);
            reply["description"] = json!(description);
            return Next::Done(Ok(reply));
        }
        Next::Wait(Stage::Rename {
            of,
            label,
            asked: if again { Instant::now() } else { asked },
            request,
        })
    }

    fn mcp_object_items(&self, folder: Uuid) -> Vec<Uuid> {
        let folder = self.world.inventory.folders.get(&folder);
        folder.map(|f| f.items.to_vec()).unwrap_or_default()
    }

    pub(super) fn mcp_take_copy(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_inventory_allowed()?;
        let object = required_id(arguments, "object_id")?;
        let index = self.mcp_rezzed_root(object)?;
        let flags = self.world.objects.get(index).map_or(0, |o| o.update_flags);
        if flags & crate::ui::context::flags::OBJECT_COPY == 0 {
            return Err("That object is no-copy.".into());
        }
        if self.mcp.pending.iter().any(|p| matches!(p.stage, Stage::Taken { .. })) {
            return Err("Another copy is being taken: wait for it.".into());
        }
        let folder = self
            .world
            .inventory
            .system_folder(OBJECTS_FOLDER)
            .ok_or("The Objects folder was not found.")?;
        let before = self.mcp_object_items(folder).into_iter().collect();
        let (handle, local_id) = self.mcp_place(index)?;
        self.send(NetCommand::Build(BuildCmd::DeRez {
            handle,
            local_ids: vec![local_id],
            destination: aurora_net::build::derez::ACQUIRE_TO_AGENT_INVENTORY,
            destination_id: folder,
            group_id: self.world.groups.active,
        }));
        Ok(Next::Enter(Stage::Taken { before, folder }))
    }

    pub(super) fn mcp_taken(&mut self, before: HashSet<Uuid>, folder: Uuid) -> Next {
        let new = self.mcp_object_items(folder).into_iter().find(|id| !before.contains(id));
        let Some(item) = new.and_then(|id| self.world.inventory.items.get(&id)) else {
            return Next::Wait(Stage::Taken { before, folder });
        };
        let (name, row) = (item.name.clone(), self.mcp_item(item));
        self.mcp_notice(aurora_i18n::tr!("mcp-did-take-copy", name = name.clone()));
        Next::Done(Ok(row))
    }

    fn mcp_linkable(&self, root: Uuid, others: &[Uuid]) -> Result<Vec<usize>, String> {
        let ids: Vec<Uuid> = std::iter::once(root).chain(others.iter().copied()).collect();
        if ids.iter().collect::<HashSet<_>>().len() != ids.len() {
            return Err("The same object was given twice.".into());
        }
        let indices = ids.iter().map(|id| self.mcp_rezzed_root(*id)).collect::<Result<Vec<_>, _>>()?;
        let mut total = 0;
        for index in &indices {
            let o = self.world.objects.get(*index).ok_or("The object is gone.")?;
            if Some(o.key.region) != self.world.main_region {
                return Err("All of them must be in the region where the avatar is.".into());
            }
            if o.extra.extended_mesh_flags.unwrap_or(0) & aurora_prim::extra::EXTENDED_MESH_ANIMATED != 0 {
                return Err("One of them is an animated object (animesh): link it in the viewer.".into());
            }
            total += 1 + self.mcp_children(*index).len();
        }
        let most = self.world.link_limit();
        if total > most {
            return Err(format!("That would be {total} prims, and the limit is {most}."));
        }
        if !self.world.rlva_can_link(&indices) {
            return Err("A restriction (RLVa) forbids linking them now.".into());
        }
        Ok(indices)
    }

    pub(super) fn mcp_link(&mut self, arguments: &Value) -> Result<Next, String> {
        let root = required_id(arguments, "root_id")?;
        let others = id_list(arguments, "object_ids")?;
        let indices = self.mcp_linkable(root, &others)?;
        if indices.iter().all(|index| self.mcp_children(*index).is_empty()) {
            return self.mcp_do_link(root, others);
        }
        let mut lines = vec![aurora_i18n::tr!("mcp-line-link-root", name = self.mcp_object_name(root))];
        lines.extend(
            others
                .iter()
                .take(8)
                .map(|id| aurora_i18n::tr!("mcp-line-link-joins", name = self.mcp_object_name(*id))),
        );
        if others.len() > 8 {
            lines.push(aurora_i18n::tr!("mcp-line-and-more", count = others.len() - 8));
        }
        lines.push(aurora_i18n::tr!("mcp-line-link-warning").into());
        Ok(Next::Enter(Stage::Ask {
            id: Uuid::new_v4(),
            action: Action::Link { root, others },
            title: aurora_i18n::tr!("mcp-ask-link").into(),
            lines,
        }))
    }

    pub(super) fn mcp_do_link(&mut self, root: Uuid, others: Vec<Uuid>) -> Result<Next, String> {
        let indices = self.mcp_linkable(root, &others)?;
        let handle = self.world.main_region.ok_or("The region is not ready yet.")?;
        let mut order = Vec::new();
        for (index, id) in indices[1..].iter().zip(others) {
            order.push(id);
            order.extend(self.mcp_children(*index));
        }
        order.extend(self.mcp_children(indices[0]));
        let places = indices.iter().map(|index| self.mcp_place(*index)).collect::<Result<Vec<_>, _>>()?;
        let local_ids = places.into_iter().map(|(_, local_id)| local_id).collect();
        self.send(NetCommand::Build(BuildCmd::Link { handle, local_ids }));
        Ok(Next::Enter(Stage::Link { root, order }))
    }

    pub(super) fn mcp_linked(&mut self, root: Uuid, order: Vec<Uuid>) -> Next {
        let objects = &self.world.objects;
        let key = objects.index_of_uuid(&root).and_then(|index| objects.get(index)).map(|o| o.key);
        let joined = key.is_some()
            && order.iter().all(|id| {
                let child = objects.index_of_uuid(id).and_then(|index| objects.get(index));
                child.is_some_and(|o| o.parent_key() == key)
            });
        if !joined {
            return Next::Wait(Stage::Link { root, order });
        }
        self.world.objects.remember_link_order(root, &order);
        let name = self.mcp_object_name(root);
        self.mcp_notice(aurora_i18n::tr!("mcp-did-link", name = name.clone(), count = order.len() + 1));
        Next::Done(Ok(json!({ "root_id": root, "prims": order.len() + 1, "child_prims": order })))
    }

    fn mcp_unlinkable(&self, object: Uuid) -> Result<(u64, Vec<(Uuid, u32)>), String> {
        let index = self.mcp_editable(object)?;
        let root = crate::build::root_of(&self.world, index);
        if self.world.objects.get(root).is_none_or(|o| o.is_attachment()) {
            return Err("That object is worn: rez it first.".into());
        }
        if !self.world.rlva_can_unlink(root) {
            return Err("A restriction (RLVa) forbids unlinking it now.".into());
        }
        let mut ids = vec![object];
        if root == index {
            ids.extend(self.mcp_children(index));
            if ids.len() == 1 {
                return Err("That object is a single prim.".into());
            }
        }
        let (handle, _) = self.mcp_place(index)?;
        let prims = ids
            .into_iter()
            .map(|id| {
                let index = self.mcp_editable(id)?;
                self.mcp_place(index).map(|(_, local_id)| (id, local_id))
            })
            .collect::<Result<_, String>>()?;
        Ok((handle, prims))
    }

    pub(super) fn mcp_ask_unlink(&mut self, arguments: &Value) -> Result<Next, String> {
        let object = required_id(arguments, "object_id")?;
        let (_, prims) = self.mcp_unlinkable(object)?;
        let what = if prims.len() > 1 {
            aurora_i18n::tr!("mcp-line-unlink-all", count = prims.len())
        } else {
            aurora_i18n::tr!("mcp-line-unlink-one").into()
        };
        let index = self.mcp_object_allowed(object)?;
        let root = self.world.objects.get(crate::build::root_of(&self.world, index));
        let root = root.map_or(object, |o| o.full_id);
        let lines = vec![
            aurora_i18n::tr!("mcp-line-object", name = self.mcp_object_name(root)),
            what,
            aurora_i18n::tr!("mcp-line-unlink-warning").into(),
        ];
        Ok(Next::Enter(Stage::Ask {
            id: Uuid::new_v4(),
            action: Action::Unlink { object },
            title: aurora_i18n::tr!("mcp-ask-unlink").into(),
            lines,
        }))
    }

    pub(super) fn mcp_do_unlink(&mut self, object: Uuid) -> Result<Next, String> {
        let (handle, prims) = self.mcp_unlinkable(object)?;
        let (prims, local_ids) = prims.into_iter().unzip();
        self.send(NetCommand::Build(BuildCmd::Delink { handle, local_ids }));
        Ok(Next::Enter(Stage::Unlink { prims }))
    }

    pub(super) fn mcp_unlinked(&mut self, prims: Vec<Uuid>) -> Next {
        if prims.iter().all(|id| self.mcp_is_root(*id)) {
            return Next::Done(Ok(json!({ "unlinked": prims })));
        }
        Next::Wait(Stage::Unlink { prims })
    }

    pub(super) fn mcp_sale(&mut self, arguments: &Value) -> Result<Next, String> {
        let object = required_id(arguments, "object_id")?;
        let offer = new_offer(arguments)?;
        self.mcp_rezzed_root(object)?;
        self.mcp.known.remove(&object);
        self.mcp_ask_properties(object);
        Ok(Next::Enter(Stage::Offer { object, offer }))
    }

    pub(super) fn mcp_ask_sale(&mut self, object: Uuid, offer: Offer) -> Result<Next, String> {
        let Some(known) = self.mcp.known.get(&object).copied() else {
            return Ok(Next::Wait(Stage::Offer { object, offer }));
        };
        let needed = match offer.sell {
            1 => perm::TRANSFER,
            2 => perm::TRANSFER | perm::COPY,
            _ => 0,
        };
        let lacking = needed & !known.owner_mask;
        if lacking != 0 {
            return Err(format!(
                "The user cannot sell it that way: the object lacks {}.",
                rights_text(lacking)
            ));
        }
        let mut lines = vec![
            aurora_i18n::tr!("mcp-line-object", name = self.mcp_object_name(object)),
            aurora_i18n::tr!("mcp-line-before", value = offer_text(known.offer)),
            aurora_i18n::tr!("mcp-line-after", value = offer_text(offer)),
        ];
        if matches!(offer.sell, 1 | 2) {
            lines.push(aurora_i18n::tr!(
                "mcp-line-buyer-rights",
                rights = rights_text(known.next_owner_mask)
            ));
        }
        if offer.sell == 1 {
            lines.push(aurora_i18n::tr!("mcp-line-sale-original").into());
        }
        if offer.sell != 0 && offer.price == 0 {
            lines.push(aurora_i18n::tr!("mcp-line-sale-free").into());
        }
        Ok(Next::Enter(Stage::Ask {
            id: Uuid::new_v4(),
            action: Action::Sale { object, offer },
            title: aurora_i18n::tr!("mcp-ask-sale").into(),
            lines,
        }))
    }

    pub(super) fn mcp_do_sale(&mut self, object: Uuid, offer: Offer) -> Result<Next, String> {
        let index = self.mcp_rezzed_root(object)?;
        let (handle, local_id) = self.mcp_place(index)?;
        self.send(NetCommand::Build(BuildCmd::SetSaleInfo {
            handle,
            local_ids: vec![local_id],
            sale_type: offer.sell,
            price: offer.price,
        }));
        self.mcp.known.remove(&object);
        self.mcp_ask_properties(object);
        Ok(Next::Enter(Stage::Sale {
            object,
            offer,
            asked: Instant::now(),
        }))
    }

    pub(super) fn mcp_sold(&mut self, object: Uuid, offer: Offer, asked: Instant) -> Next {
        let now = self.mcp.known.get(&object).map(|known| known.offer);
        if let Some(now) = now.filter(|now| now.sell == offer.sell && (offer.sell == 0 || now.price == offer.price)) {
            return Next::Done(Ok(json!({ "object_id": object, "sale": sale(now) })));
        }
        let asked = if asked.elapsed() > LIST_AGAIN {
            self.mcp_ask_properties(object);
            Instant::now()
        } else {
            asked
        };
        Next::Wait(Stage::Sale { object, offer, asked })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_price_is_only_taken_when_it_is_exact() {
        let sold = |sell: &str, price: Value| new_offer(&json!({ "sell": sell, "price": price }));
        assert_eq!(sold("copy", json!(150)), Ok(Offer { sell: 2, price: 150 }));
        assert_eq!(new_offer(&json!({ "sell": "no" })), Ok(Offer { sell: 0, price: 0 }));
        assert!(new_offer(&json!({ "sell": "copy" })).is_err());
        for price in [json!(-1), json!(1.5), json!("150"), json!(MAX_PRICE + 1)] {
            assert!(sold("copy", price).is_err());
        }
        assert!(sold("everything", json!(1)).is_err());
        assert!(new_offer(&json!({ "price": 1 })).is_err());
    }

    #[test]
    fn a_label_keeps_what_was_left_out() {
        assert!(new_label(&json!({})).is_err());
        assert!(new_label(&json!({ "name": " " })).is_err());
        assert!(new_label(&json!({ "name": "a|b" })).is_err());
        let cleared = new_label(&json!({ "description": "" })).expect("label");
        assert!(cleared.matches("any", ""));
        assert!(!cleared.matches("any", "old"));
    }

    #[test]
    fn a_list_of_ids_has_no_hole() {
        let id = Uuid::from_u128(7);
        assert_eq!(id_list(&json!({ "ids": [id] }), "ids"), Ok(vec![id]));
        assert!(id_list(&json!({ "ids": [] }), "ids").is_err());
        assert!(id_list(&json!({ "ids": [id, "x"] }), "ids").is_err());
        assert!(id_list(&json!({}), "ids").is_err());
    }
}
