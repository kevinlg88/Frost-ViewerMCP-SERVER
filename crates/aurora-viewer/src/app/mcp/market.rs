use super::*;
use crate::text_validation::{Policy, require};
use crate::world::marketplace::{self as mp, Alert, Fetch, MarketplaceData, validate};
use aurora_net::inventory::operations::{CopyItem, Mutation, Operation};
use aurora_net::slm::{Listing, SlmReply, SlmRequest};

const READ_BACK: Duration = Duration::from_secs(5);
const MAX_ITEMS: usize = 200;
const ITEMS_SHOWN: usize = 8;

#[derive(Clone)]
pub(super) struct Want {
    folder: Uuid,
    version: Uuid,
    listed: bool,
}

impl Want {
    fn met_by(&self, listing: &Listing) -> bool {
        listing.folder == self.folder && listing.version == self.version && listing.is_listed == self.listed
    }
}

pub(super) enum After {
    Show,
    Create {
        folder: Uuid,
    },
    Update {
        folder: Uuid,
        version: Option<Uuid>,
        listed: Option<bool>,
    },
    Confirm(Want),
    Trash(super::trash::Bin),
}

pub(super) struct Package {
    listing: Uuid,
    version: Uuid,
    items: usize,
    request: Uuid,
}

fn slm_reason(reply: SlmReply) -> Result<Vec<Listing>, String> {
    match reply {
        SlmReply::Listings(listings) => Ok(listings),
        SlmReply::NotFound => Err("The Marketplace does not have that listing any more.".into()),
        SlmReply::Failed(error) => {
            let (text, _) = crate::ui::marketplace_listings::alert_text(&Alert::Failed(error));
            Err(format!("The Marketplace refused: {text}"))
        }
    }
}

fn listing_value(listing: &Listing) -> Value {
    json!({
        "listing_folder_id": listing.folder,
        "listing_id": listing.id,
        "listed": listing.is_listed,
        "version_folder_id": (!listing.version.is_nil()).then_some(listing.version),
        "stock": (listing.count >= 0).then_some(listing.count),
        "edit_url": listing.edit_url,
    })
}

fn state_text(listed: bool) -> &'static str {
    if listed {
        aurora_i18n::tr!("mcp-state-listed")
    } else {
        aurora_i18n::tr!("mcp-state-unlisted")
    }
}

impl App {
    pub(super) fn mcp_worn(&self) -> HashSet<Uuid> {
        crate::ui::appearance::items::worn_labels(&self.world).into_keys().collect()
    }

    fn mcp_listings_root(&self) -> Result<Uuid, String> {
        self.mcp_inventory_allowed()?;
        mp::root(&self.world.inventory)
            .ok_or_else(|| "The inventory has no Marketplace Listings folder. Ask the user to open that window once in the viewer.".into())
    }

    fn mcp_folder_name(&self, folder: Uuid) -> String {
        let known = self.world.inventory.folders.get(&folder);
        known.map_or_else(|| "nenhuma".into(), |f| f.info.name.clone())
    }

    pub(super) fn mcp_slm_event(&mut self, request: &SlmRequest, reply: &SlmReply) -> bool {
        if self.mcp.slm_asked.as_ref() != Some(request) {
            return false;
        }
        self.mcp.slm_asked = None;
        self.mcp.slm_reply = Some(reply.clone());
        !matches!(self.listings_ui.data.fetch(), Fetch::Loading | Fetch::Done)
    }

    fn mcp_slm(&mut self, request: SlmRequest) {
        self.mcp.slm_reply = None;
        self.mcp.slm_asked = Some(request.clone());
        self.send(NetCommand::Slm(request));
    }

    fn mcp_ask_listings(&mut self, after: After) -> Stage {
        self.mcp_slm(SlmRequest::Listings);
        Stage::Listings { after }
    }

    pub(super) fn mcp_market(&mut self, after: After) -> Result<Next, String> {
        self.mcp_listings_root()?;
        let busy = |p: &Pending| {
            matches!(
                p.stage,
                Stage::Listings { .. }
                    | Stage::Market { .. }
                    | Stage::ReadBack { .. }
                    | Stage::Ask {
                        action: Action::Market { .. },
                        ..
                    }
            )
        };
        if self.mcp.pending.iter().any(busy) {
            return Err("Another Marketplace call is still running: wait for it.".into());
        }
        Ok(Next::Enter(self.mcp_ask_listings(after)))
    }

    pub(super) fn mcp_market_list(&mut self) -> Result<Next, String> {
        self.mcp_market(After::Show)
    }

    pub(super) fn mcp_market_create(&mut self, arguments: &Value) -> Result<Next, String> {
        let folder = required_id(arguments, "listing_folder_id")?;
        self.mcp_listing_version(folder)?;
        self.mcp_market(After::Create { folder })
    }

    pub(super) fn mcp_market_update(&mut self, arguments: &Value) -> Result<Next, String> {
        let folder = required_id(arguments, "listing_folder_id")?;
        let version = optional_id(arguments, "version_folder_id")?;
        let listed = prims::switch(arguments, "listed")?;
        if version.is_none() && listed.is_none() {
            return Err("Give version_folder_id, listed or both.".into());
        }
        self.mcp_market(After::Update { folder, version, listed })
    }

    pub(super) fn mcp_listings(&mut self, after: After, arguments: &Value) -> Next {
        let Some(reply) = self.mcp.slm_reply.take() else {
            return Next::Wait(Stage::Listings { after });
        };
        let listings = match slm_reason(reply) {
            Ok(listings) => listings,
            Err(reason) => return Next::Done(Err(reason)),
        };
        let next = match after {
            After::Show => self.mcp_show_listings(&listings, arguments).map(|v| Next::Done(Ok(v))),
            After::Create { folder } => self.mcp_ask_create(folder, &listings),
            After::Update { folder, version, listed } => self.mcp_plan_update(folder, version, listed, &listings),
            After::Trash(bin) => self.mcp_ask_trash(bin, &listings),
            After::Confirm(want) => self.mcp_market_done(&want, &listings),
        };
        next.unwrap_or_else(|reason| Next::Done(Err(reason)))
    }

    fn mcp_show_listings(&mut self, listings: &[Listing], arguments: &Value) -> ToolResult {
        let root = self.mcp_listings_root()?;
        let query = text(arguments, "query")?.trim().to_lowercase();
        rules::request_tree(&mut self.world.inventory, root);
        let inventory = &self.world.inventory;
        let versions = |folder: Uuid| -> Vec<Value> {
            let row = |id: &Uuid| {
                let known = inventory.folders.get(id)?;
                Some(json!({
                    "folder_id": id,
                    "name": known.info.name,
                    "items": mp::count_items(inventory, *id),
                    "loaded": known.state == FetchState::Fetched,
                }))
            };
            mp::subfolders(inventory, folder).iter().filter_map(row).collect()
        };
        let mut rows: Vec<(String, Value)> = Vec::new();
        for folder in mp::subfolders(inventory, root) {
            let name = rules::name(inventory, *folder);
            let mut row = listings
                .iter()
                .find(|l| l.folder == *folder)
                .map_or_else(|| json!({ "listing_folder_id": folder, "listing_id": null }), listing_value);
            row["name"] = json!(name);
            row["versions"] = json!(versions(*folder));
            rows.push((name.to_lowercase(), row));
        }
        for listing in listings.iter().filter(|l| !inventory.folders.contains_key(&l.folder)) {
            let mut row = listing_value(listing);
            row["name"] = Value::Null;
            rows.push((String::new(), row));
        }
        rows.retain(|(name, _)| name.contains(&query));
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let total = rows.len();
        let rows: Vec<Value> = rows.into_iter().take(limit(arguments)).map(|(_, row)| row).collect();
        Ok(json!({ "total": total, "returned": rows.len(), "listings": rows }))
    }

    fn mcp_listing_version(&mut self, folder: Uuid) -> Result<Uuid, String> {
        let root = self.mcp_listings_root()?;
        if mp::depth(&self.world.inventory, root, folder) != 1 || !self.world.inventory.folders.contains_key(&folder) {
            return Err("listing_folder_id must be a folder right inside Marketplace Listings.".into());
        }
        if !rules::request_tree(&mut self.world.inventory, folder) {
            return Err("That folder is still loading: try again in a few seconds.".into());
        }
        match mp::subfolders(&self.world.inventory, folder) {
            [only] => Ok(*only),
            _ => Err("The listing folder must have exactly one version folder before the listing is created.".into()),
        }
    }

    fn mcp_audit(&mut self, folder: Uuid, depth: i32) -> Result<(), String> {
        let root = self.mcp_listings_root()?;
        if !rules::request_tree(&mut self.world.inventory, folder) {
            return Err("That folder is still loading: try again in a few seconds.".into());
        }
        if mp::count_items(&self.world.inventory, folder) == 0 {
            return Err("There is nothing inside to sell.".into());
        }
        let report = validate::validate(&self.world.inventory, root, folder, false, depth, &self.mcp_worn());
        if report.ok {
            Ok(())
        } else {
            Err(format!("The Marketplace would refuse it: {}", report.errors()))
        }
    }

    fn mcp_stock(&self, version: Uuid) -> Result<i32, String> {
        let root = self.mcp_listings_root()?;
        let count = MarketplaceData::default().stock_count(&self.world.inventory, root, version, true);
        if count == mp::STOCK_NOT_EVALUATED {
            return Err("The stock folder is still loading: try again in a few seconds.".into());
        }
        Ok(count)
    }

    fn mcp_delivery_lines(&self, version: Uuid) -> Vec<String> {
        let inventory = &self.world.inventory;
        let mut items = Vec::new();
        let mut folders = vec![version];
        let mut seen = HashSet::new();
        while let Some(folder) = folders.pop().and_then(|id| inventory.folders.get(&id)) {
            if seen.insert(folder.info.id) {
                items.extend(folder.items.iter().filter_map(|id| inventory.items.get(id)));
                folders.extend(&folder.children);
            }
        }
        let mut lines: Vec<String> = items
            .iter()
            .take(ITEMS_SHOWN)
            .map(|item| {
                aurora_i18n::tr!(
                    "mcp-line-delivers",
                    name = format!("{} ({})", item.name, rights_text(item.next_owner_mask))
                )
            })
            .collect();
        if items.len() > ITEMS_SHOWN {
            lines.push(aurora_i18n::tr!("mcp-line-and-more", count = items.len() - ITEMS_SHOWN));
        }
        if items
            .iter()
            .any(|item| item.next_owner_mask & perm::UNRESTRICTED == perm::UNRESTRICTED)
        {
            lines.push(aurora_i18n::tr!("mcp-line-full-perm-item").into());
        }
        lines
    }

    fn mcp_ask_create(&mut self, folder: Uuid, listings: &[Listing]) -> Result<Next, String> {
        if let Some(listing) = listings.iter().find(|l| l.folder == folder) {
            return Err(format!("That folder already has the listing {}.", listing.id));
        }
        let version = self.mcp_listing_version(folder)?;
        self.mcp_audit(folder, 1)?;
        let name = self.mcp_folder_name(folder);
        let mut lines = vec![aurora_i18n::tr!("mcp-line-listing", name = name.clone())];
        lines.extend(self.mcp_delivery_lines(version));
        lines.push(aurora_i18n::tr!("mcp-line-listing-born-off").into());
        let request = SlmRequest::Create {
            folder,
            name,
            version,
            count: self.mcp_stock(version)?,
        };
        let want = Want {
            folder,
            version,
            listed: false,
        };
        Ok(Next::Enter(Stage::Ask {
            id: Uuid::new_v4(),
            action: Action::Market { request, want },
            title: aurora_i18n::tr!("mcp-ask-listing-create").into(),
            lines,
        }))
    }

    fn mcp_plan_update(&mut self, folder: Uuid, version: Option<Uuid>, listed: Option<bool>, listings: &[Listing]) -> Result<Next, String> {
        let now = listings
            .iter()
            .find(|l| l.folder == folder)
            .ok_or("That folder has no listing. Use marketplace_listings to see the ones that have.")?;
        let want = Want {
            folder,
            version: version.unwrap_or(now.version),
            listed: listed.unwrap_or(now.is_listed),
        };
        if want.met_by(now) {
            return Ok(Next::Done(Ok(json!({ "changed": false, "listing": listing_value(now) }))));
        }
        if want.version.is_nil() && want.listed {
            return Err("The listing has no version folder: give version_folder_id.".into());
        }
        let root = self.mcp_listings_root()?;
        let inside =
            rules::parent(&self.world.inventory, want.version) == Some(folder) && mp::depth(&self.world.inventory, root, folder) == 1;
        let mut count = now.count;
        if want.listed || version.is_some() {
            if !inside {
                return Err("version_folder_id must be a folder right inside the listing folder.".into());
            }
            self.mcp_audit(want.version, 2)?;
            count = self.mcp_stock(want.version)?;
        }
        let mut lines = vec![aurora_i18n::tr!(
            "mcp-line-listing",
            name = format!("{} ({})", self.mcp_folder_name(folder), now.id)
        )];
        if want.listed != now.is_listed {
            lines.push(aurora_i18n::tr!(
                "mcp-line-state-change",
                before = state_text(now.is_listed),
                after = state_text(want.listed)
            ));
        } else {
            lines.push(aurora_i18n::tr!("mcp-line-state-same", state = state_text(now.is_listed)));
        }
        if want.version != now.version {
            lines.push(aurora_i18n::tr!(
                "mcp-line-version-before",
                name = self.mcp_folder_name(now.version)
            ));
            lines.push(aurora_i18n::tr!(
                "mcp-line-version-after",
                name = self.mcp_folder_name(want.version)
            ));
        }
        if want.listed {
            lines.extend(self.mcp_delivery_lines(want.version));
        }
        let request = SlmRequest::Update {
            folder,
            id: now.id,
            version: want.version,
            is_listed: want.listed,
            count,
        };
        if !want.listed && !now.is_listed {
            return Ok(self.mcp_do_market(request, want));
        }
        Ok(Next::Enter(Stage::Ask {
            id: Uuid::new_v4(),
            action: Action::Market { request, want },
            title: aurora_i18n::tr!("mcp-ask-listing-change").into(),
            lines,
        }))
    }

    pub(super) fn mcp_do_market(&mut self, request: SlmRequest, want: Want) -> Next {
        self.mcp_slm(request);
        Next::Enter(Stage::Market { want })
    }

    pub(super) fn mcp_market_written(&mut self, want: Want) -> Next {
        let Some(reply) = self.mcp.slm_reply.take() else {
            return Next::Wait(Stage::Market { want });
        };
        match slm_reason(reply) {
            Ok(listings) if listings.is_empty() => Next::Enter(Stage::ReadBack {
                at: Instant::now() + READ_BACK,
                want,
            }),
            Ok(listings) => self
                .mcp_market_done(&want, &listings)
                .unwrap_or_else(|reason| Next::Done(Err(reason))),
            Err(reason) => Next::Done(Err(reason)),
        }
    }

    pub(super) fn mcp_market_read_back(&mut self, at: Instant, want: Want) -> Next {
        if Instant::now() < at {
            return Next::Wait(Stage::ReadBack { at, want });
        }
        Next::Enter(self.mcp_ask_listings(After::Confirm(want)))
    }

    fn mcp_market_done(&mut self, want: &Want, listings: &[Listing]) -> Result<Next, String> {
        let listing = listings
            .iter()
            .find(|l| l.folder == want.folder)
            .ok_or("The Marketplace did not confirm the listing. Check it with marketplace_listings before retrying.")?;
        if !want.met_by(listing) {
            return Err(format!(
                "The Marketplace kept other values than asked. The listing may be incomplete on the website. It is now: {}",
                listing_value(listing)
            ));
        }
        self.mcp_notice(aurora_i18n::tr!(
            "mcp-did-change-listing",
            name = self.mcp_folder_name(want.folder),
            state = state_text(listing.is_listed)
        ));
        Ok(Next::Done(Ok(json!({ "changed": true, "listing": listing_value(listing) }))))
    }

    pub(super) fn mcp_package(&mut self, arguments: &Value) -> Result<Next, String> {
        let root = self.mcp_listings_root()?;
        let name = text(arguments, "name")?.trim().to_owned();
        if name.is_empty() {
            return Err("name is missing.".into());
        }
        check_label(&name, "name", 63)?;
        require(Policy::PrintableNoPipe, &name)?;
        let items = objects::id_list(arguments, "item_ids")?;
        if items.len() > MAX_ITEMS || items.iter().collect::<HashSet<_>>().len() != items.len() {
            return Err(format!("item_ids must have at most {MAX_ITEMS} items, each one once."));
        }
        let into = optional_id(arguments, "listing_folder_id")?;
        let inventory = &self.world.inventory;
        if into.is_some_and(|id| !inventory.folders.contains_key(&id) || mp::depth(inventory, root, id) != 1) {
            return Err("listing_folder_id must be a folder right inside Marketplace Listings.".into());
        }
        let place = into.unwrap_or(root);
        if inventory.folders.get(&place).is_none_or(|f| f.state != FetchState::Fetched) {
            self.world.inventory.request(place);
            return Err("That folder is still loading: try again in a few seconds.".into());
        }
        if mp::subfolders(inventory, place)
            .iter()
            .any(|id| rules::name(inventory, *id) == name)
        {
            return Err(format!("There already is a folder called {name} there."));
        }
        let worn = self.mcp_worn();
        let mut copies = Vec::new();
        let (listing, version) = (into.unwrap_or_else(Uuid::new_v4), Uuid::new_v4());
        for id in &items {
            let item = inventory.items.get(id).ok_or("There is no such item in the inventory.")?;
            validate::sellable(inventory, *id, &worn).map_err(|reason| format!("{}: {reason}", item.name))?;
            if rules::held(inventory, item) & perm::COPY == 0 {
                return Err(format!("{} is no-copy: it would leave its folder. Refused.", item.name));
            }
            copies.push(CopyItem {
                item: *id,
                owner: item.owner,
                parent: version,
                name: String::new(),
            });
        }
        let folder = |id, parent| Operation::Folder {
            id,
            parent,
            name: name.clone(),
            type_default: -1,
        };
        let mut operations = Vec::new();
        if into.is_none() {
            operations.push(folder(listing, root));
        }
        operations.push(folder(version, listing));
        let change = Mutation {
            operations,
            copies,
            refresh: vec![root, listing, version],
            defer_folder_contents: true,
            ..Default::default()
        };
        let request = self.mcp.issue();
        self.send(NetCommand::EditInventory { request, change });
        Ok(Next::Enter(Stage::Package(Package {
            listing,
            version,
            items: items.len(),
            request,
        })))
    }

    pub(super) fn mcp_packaged(&mut self, mut package: Package) -> Next {
        let request = package.request;
        if let Some(Answer::Edited(result)) = self.mcp.answers.remove(&request) {
            let mut reply = match *result {
                Ok(reply) => reply,
                Err(reason) => {
                    return Next::Done(Err(format!(
                        "The folder was not completed: {reason}. Look at Marketplace Listings with marketplace_listings before retrying."
                    )));
                }
            };
            for id in [&mut package.listing, &mut package.version] {
                *id = reply.created.get(id).copied().unwrap_or(*id);
            }
            let inventory = &mut self.world.inventory;
            inventory.remove(&reply.removed);
            inventory.apply(std::mem::take(&mut reply.contents));
            inventory.created_folders(std::mem::take(&mut reply.folders));
            if !reply.copies.is_empty() {
                self.mcp.issued.insert(request);
                self.send(NetCommand::FinishInventoryCopies { request, reply });
                return Next::Enter(Stage::Package(package));
            }
        }
        let inventory = &self.world.inventory;
        let version = inventory.folders.get(&package.version);
        if self.mcp.issued.contains(&request) || version.is_none_or(|f| f.items.len() < package.items) {
            return Next::Wait(Stage::Package(package));
        }
        let delivers: Vec<Value> = version
            .into_iter()
            .flat_map(|f| &f.items)
            .filter_map(|id| inventory.items.get(id))
            .map(|item| json!({ "item_id": item.id, "name": item.name, "next_owner": rights(item.next_owner_mask) }))
            .collect();
        let name = self.mcp_folder_name(package.version);
        self.mcp_notice(aurora_i18n::tr!("mcp-did-package", name = name.clone()));
        Next::Done(Ok(json!({
            "listing_folder_id": package.listing,
            "version_folder_id": package.version,
            "delivers": delivers,
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listing_is_only_confirmed_with_every_value_asked() {
        let (folder, version) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let want = Want {
            folder,
            version,
            listed: true,
        };
        let listing = Listing {
            id: 7,
            is_listed: true,
            edit_url: String::new(),
            folder,
            version,
            count: -1,
        };
        assert!(want.met_by(&listing));
        assert!(!want.met_by(&Listing {
            is_listed: false,
            ..listing.clone()
        }));
        assert!(!want.met_by(&Listing {
            version: Uuid::nil(),
            ..listing.clone()
        }));
        assert_eq!(listing_value(&listing)["stock"], Value::Null);
        assert!(slm_reason(SlmReply::NotFound).is_err());
    }
}
