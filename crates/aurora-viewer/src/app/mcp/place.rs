use super::*;
use crate::world::appearance::{Action as Wear, coalesced};
use aurora_net::inventory::rez::RezInventory;

const OBJECT: i32 = 6;
const REACH: f32 = 8.0;

pub(super) enum Step {
    Arrive { before: HashSet<Uuid>, at: Vec3, alert: u64 },
    Worn { item: Uuid, on: bool },
}

impl Step {
    pub(super) fn limit(&self) -> Duration {
        match self {
            Step::Arrive { .. } => REZ_DEADLINE,
            Step::Worn { .. } => ADD_DEADLINE,
        }
    }

    pub(super) fn late(&self) -> &'static str {
        match self {
            Step::Arrive { .. } => {
                "The object did not appear. This land may not allow building, or it is full. Use object_list before retrying."
            }
            Step::Worn { on: true, .. } => "The item did not show up on the avatar in time. Check with object_list before retrying.",
            Step::Worn { on: false, .. } => "The item is still on the avatar. Check with object_list before retrying.",
        }
    }
}

impl App {
    fn mcp_arriving(&self) -> Result<(), String> {
        if !self.world.rlva_can_rez(None) {
            return Err("A restriction (RLVa) on the avatar forbids rezzing now.".into());
        }
        let busy = |p: &Pending| matches!(p.stage, Stage::Rez { .. } | Stage::Place(Step::Arrive { .. }));
        if self.mcp.pending.iter().any(busy) {
            return Err("Another object is being created: wait for it.".into());
        }
        Ok(())
    }

    fn mcp_last_alert(&self) -> u64 {
        self.world.recent_alerts.back().map_or(0, |(number, _)| *number)
    }

    fn mcp_rooted(&self) -> HashSet<Uuid> {
        self.mcp_own_roots().into_iter().map(|(_, id)| id).collect()
    }

    fn mcp_object_item(&self, id: Uuid) -> Result<&InvItem, String> {
        self.mcp_inventory_allowed()?;
        let inventory = &self.world.inventory;
        let item = inventory.items.get(&id).ok_or("There is no such item in the inventory.")?;
        if item.asset_type != OBJECT {
            return Err(format!("{} is not an object.", item.name));
        }
        if rules::in_type(inventory, id, TRASH_FOLDER) || rules::library(inventory, id) {
            return Err(format!("{} is in the Trash or in the Library.", item.name));
        }
        Ok(item)
    }

    pub(super) fn mcp_rez_item(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_arriving()?;
        let item = self.mcp_object_item(required_id(arguments, "item_id")?)?.clone();
        if rules::held(&self.world.inventory, &item) & perm::COPY == 0 {
            return Err(format!("{} is no-copy: it would leave the inventory. Refused.", item.name));
        }
        let agent = &self.world.agent;
        let ahead = agent.position + Vec3::new(agent.yaw.cos(), agent.yaw.sin(), 0.0) * 2.5;
        let at = prims::numbers::<3>(arguments, "position", 0.0, 4096.0)?.map_or(ahead, Vec3::from_array);
        if !(0.0..=256.0).contains(&at.x) || !(0.0..=256.0).contains(&at.y) {
            return Err("position must stay inside the region: x and y from 0 to 256.".into());
        }
        let rez = RezInventory {
            handle: self.world.main_region.ok_or("The region is not ready yet.")?,
            group: self.world.group_for_rez(self.settings.build.rez_under_land_group),
            source_folder: item.parent,
            item,
            ray_start: at,
            ray_end: at,
            target: Uuid::nil(),
            selected: false,
            remove: false,
            from_task: Uuid::nil(),
            notecard: None,
        };
        let (before, alert) = (self.mcp_rooted(), self.mcp_last_alert());
        self.send(NetCommand::Build(BuildCmd::RezInventory(Box::new(rez))));
        Ok(Next::Enter(Stage::Place(Step::Arrive { before, at, alert })))
    }

    pub(super) fn mcp_duplicate(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_arriving()?;
        let object = required_id(arguments, "object_id")?;
        let index = self.mcp_rezzed_root(object)?;
        let o = self.world.objects.get(index).ok_or("The object is gone.")?;
        if o.update_flags & crate::ui::context::flags::OBJECT_COPY == 0 {
            return Err("That object is no-copy.".into());
        }
        let offset = prims::numbers::<3>(arguments, "offset", -64.0, 64.0)?.map_or(Vec3::new(0.5, 0.0, 0.0), Vec3::from_array);
        let at = o.position + offset;
        let (handle, local_id) = self.mcp_place(index)?;
        let (before, alert) = (self.mcp_rooted(), self.mcp_last_alert());
        self.send(NetCommand::Build(BuildCmd::Duplicate {
            handle,
            local_ids: vec![local_id],
            offset,
            flags: 0,
            group_id: self.world.group_for_rez(self.settings.build.rez_under_land_group),
        }));
        Ok(Next::Enter(Stage::Place(Step::Arrive { before, at, alert })))
    }

    pub(super) fn mcp_point(&self, name: &str) -> Result<u8, String> {
        if name.is_empty() {
            return Ok(0);
        }
        let points = &self.world.avatar_lib.attach_names;
        let wanted = name.to_lowercase();
        points
            .iter()
            .find(|(_, known)| known.to_lowercase() == wanted)
            .map(|(id, _)| *id)
            .ok_or_else(|| {
                let mut names: Vec<&str> = points.values().map(String::as_str).collect();
                names.sort_unstable();
                format!("point must be one of: {}", names.join(", "))
            })
    }

    pub(super) fn mcp_wear(&mut self, arguments: &Value, on: bool) -> Result<Next, String> {
        let item = required_id(arguments, "item_id")?;
        let known = self.mcp_object_item(item)?;
        if on && coalesced(known) {
            return Err(format!("{} holds several objects: it cannot be worn.", known.name));
        }
        let name = known.name.clone();
        let point = self.mcp_point(text(arguments, "point")?)?;
        if self.world.worn_attachment(&item).is_some() == on {
            return Ok(self.mcp_worn_now(item, on));
        }
        if self.appearance_ui.pending.is_some() {
            return Err("The avatar's outfit is still changing: try again in a few seconds.".into());
        }
        let action = if on {
            Wear::WearItem {
                item,
                replace: false,
                point,
            }
        } else {
            Wear::RemoveItems(vec![item])
        };
        self.inventory_ui.message.clear();
        self.apply_appearance_action(action);
        if self.appearance_ui.pending.is_none() && !self.inventory_ui.message.is_empty() {
            return Err(format!("Refused: {}", self.inventory_ui.message));
        }
        self.mcp_notice(if on {
            aurora_i18n::tr!("mcp-did-wear", name = name.clone())
        } else {
            aurora_i18n::tr!("mcp-did-take-off", name = name.clone())
        });
        Ok(Next::Enter(Stage::Place(Step::Worn { item, on })))
    }

    fn mcp_worn_now(&self, item: Uuid, on: bool) -> Next {
        let worn = self.world.worn_attachment(&item);
        if worn.is_some() != on {
            return Next::Wait(Stage::Place(Step::Worn { item, on }));
        }
        let object = worn.and_then(|index| self.world.objects.get(index)).map(|o| o.full_id);
        Next::Done(Ok(json!({ "item_id": item, "worn": on, "object_id": object })))
    }

    pub(super) fn mcp_place_step(&mut self, step: Step) -> Next {
        let (before, at, alert) = match step {
            Step::Worn { item, on } => return self.mcp_worn_now(item, on),
            Step::Arrive { before, at, alert } => (before, at, alert),
        };
        let near = |index: usize| {
            let o = self.world.objects.get(index).filter(|o| !o.is_attachment())?;
            Some(o.position.distance(at)).filter(|distance| *distance < REACH)
        };
        let new = self
            .mcp_own_roots()
            .into_iter()
            .filter(|(_, id)| !before.contains(id))
            .filter_map(|(index, id)| near(index).map(|distance| (distance, index, id)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, index, object)) = new else {
            let refusal = self.world.recent_alerts.iter().find(|(number, text)| {
                let text = text.to_lowercase();
                *number > alert && (text.contains("rez") || text.contains("object"))
            });
            if let Some((_, text)) = refusal {
                return Next::Done(Err(format!("Second Life refused: {text}")));
            }
            return Next::Wait(Stage::Place(Step::Arrive { before, at, alert }));
        };
        self.mcp_notice(aurora_i18n::tr!("mcp-did-rez").into());
        let position = self.world.objects.get(index).map(|o| o.position.to_array());
        Next::Done(Ok(json!({ "object_id": object, "position": position })))
    }
}
