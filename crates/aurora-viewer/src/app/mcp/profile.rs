use super::*;
use aurora_net::{AvatarProfile, PickInfo};

const ABOUT_CHARS: usize = 65_000;
const NAME_CHARS: usize = 63;
const NAME_BYTES: usize = 254;
const DESC_BYTES: usize = 1023;
const SHOWN_CHARS: usize = 500;
const ASK_AGAIN: Duration = Duration::from_secs(4);
const SETTLE: Duration = Duration::from_millis(1500);
const REGION_SIDE: f64 = 256.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Fields {
    about: Option<String>,
    first_life: Option<String>,
    picture: Option<Uuid>,
    first_life_picture: Option<Uuid>,
}

impl Fields {
    fn parse(arguments: &Value) -> Result<Self, String> {
        let long = |name: &str| match &arguments[name] {
            Value::Null => Ok(None),
            Value::String(value) => {
                let value = value.replace("\r\n", "\n");
                if value.chars().count() > ABOUT_CHARS {
                    return Err(format!("{name} is longer than {ABOUT_CHARS} characters."));
                }
                check_lines(&value, name)?;
                Ok(Some(value))
            }
            _ => Err(format!("{name} must be a string.")),
        };
        Ok(Self {
            about: long("about")?,
            first_life: long("first_life_about")?,
            ..Default::default()
        })
    }

    fn without_repeats(mut self, now: &AvatarProfile) -> Self {
        self.about = self.about.filter(|v| *v != now.sl_about);
        self.first_life = self.first_life.filter(|v| *v != now.fl_about);
        self.picture = self.picture.filter(|v| *v != now.sl_image);
        self.first_life_picture = self.first_life_picture.filter(|v| *v != now.fl_image);
        self
    }

    fn data(&self) -> aurora_llsd::Llsd {
        let mut data = aurora_llsd::Llsd::new_map();
        if let Some(about) = &self.about {
            data.insert("sl_about_text", about.clone());
        }
        if let Some(about) = &self.first_life {
            data.insert("fl_about_text", about.clone());
        }
        if let Some(picture) = self.picture {
            data.insert("sl_image_id", picture);
        }
        if let Some(picture) = self.first_life_picture {
            data.insert("fl_image_id", picture);
        }
        data
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Change {
    Fields(Fields),
    Pick(Box<PickInfo>),
    Delete(Uuid),
}

pub(super) enum After {
    Show,
    Edit,
    Save,
    Delete,
    Check { change: Change, backup: Option<String> },
}

pub(super) struct Step {
    after: After,
    hold: Option<Instant>,
    asked: Option<Instant>,
}

impl Step {
    pub(super) fn late(&self) -> &'static str {
        match self.after {
            After::Check { .. } => "The profile did not show the change in time. Read it with profile_get before retrying.",
            _ => "Second Life did not send the whole profile in time. Nothing was changed.",
        }
    }
}

fn check_lines(value: &str, name: &str) -> Result<(), String> {
    if value.chars().any(|c| c.is_control() && c != '\n') {
        return Err(format!("{name} has a control character."));
    }
    Ok(())
}

fn shown(value: &str) -> String {
    if value.chars().count() <= SHOWN_CHARS {
        return value.to_owned();
    }
    value.chars().take(SHOWN_CHARS).chain(['…']).collect()
}

fn pick_text(arguments: &Value, pick: &mut PickInfo) -> Result<(), String> {
    if !arguments["name"].is_null() {
        pick.name = text(arguments, "name")?.trim().to_owned();
    }
    if !arguments["description"].is_null() {
        pick.desc = text(arguments, "description")?.replace("\r\n", "\n");
    }
    if pick.name.is_empty() {
        return Err("name is missing.".into());
    }
    if pick.name.chars().count() > NAME_CHARS || pick.name.len() > NAME_BYTES {
        return Err(format!("name is longer than {NAME_CHARS} characters or {NAME_BYTES} bytes."));
    }
    if pick.name.chars().any(char::is_control) {
        return Err("name must be a single line.".into());
    }
    if pick.desc.len() > DESC_BYTES {
        return Err(format!("description has {} bytes: a pick holds {DESC_BYTES}.", pick.desc.len()));
    }
    check_lines(&pick.desc, "description")
}

fn pick_row(pick: &PickInfo) -> Value {
    let pos = pick.pos_global;
    json!({
        "pick_id": pick.id,
        "name": pick.name,
        "description": pick.desc,
        "picture": pick.snapshot,
        "region": pick.sim_name,
        "position": [pos.x.rem_euclid(REGION_SIDE).round(), pos.y.rem_euclid(REGION_SIDE).round(), pos.z.round()],
    })
}

fn holds(change: &Change, profile: &AvatarProfile, picks: &HashMap<Uuid, PickInfo>) -> bool {
    let listed = |id: &Uuid| profile.picks.iter().any(|(known, _)| known == id);
    match change {
        Change::Fields(fields) => fields.clone().without_repeats(profile) == Fields::default(),
        Change::Pick(wanted) => {
            listed(&wanted.id)
                && picks.get(&wanted.id).is_some_and(|p| {
                    p.name == wanted.name
                        && p.desc.replace("\r\n", "\n") == wanted.desc
                        && p.snapshot == wanted.snapshot
                        && !p.parcel.is_nil()
                })
        }
        Change::Delete(id) => !listed(id),
    }
}

impl App {
    pub(super) fn mcp_profile(&mut self, after: After) -> Next {
        let hold = matches!(after, After::Check { .. }).then(|| Instant::now() + SETTLE);
        if hold.is_none() {
            self.world.profiles.refresh(self.world.agent_id);
        }
        Next::Enter(Stage::Profile(Step { after, hold, asked: None }))
    }

    fn mcp_ask_picks(&mut self, ids: &[Uuid]) {
        let creator = self.world.agent_id;
        for pick in ids {
            self.send(NetCommand::PickInfoRequest { creator, pick: *pick });
        }
    }

    pub(super) fn mcp_profile_step(&mut self, mut step: Step, arguments: &Value) -> Next {
        let (me, now) = (self.world.agent_id, Instant::now());
        if let Some(until) = step.hold {
            if now >= until {
                step.hold = None;
                step.asked = None;
                self.world.profiles.refresh(me);
            }
            return Next::Wait(Stage::Profile(step));
        }
        if self.world.profiles.awaiting(&me) {
            return Next::Wait(Stage::Profile(step));
        }
        let Some(profile) = self.world.profiles.get(&me).cloned() else {
            return Next::Wait(Stage::Profile(step));
        };
        let ids: Vec<Uuid> = match &step.after {
            After::Edit
            | After::Check {
                change: Change::Fields(_) | Change::Delete(_),
                ..
            } => Vec::new(),
            After::Check {
                change: Change::Pick(pick),
                ..
            } => profile.picks.iter().map(|(id, _)| *id).filter(|id| *id == pick.id).collect(),
            _ => profile.picks.iter().map(|(id, _)| *id).collect(),
        };
        if step.asked.is_none() {
            for id in &ids {
                self.world.profiles.picks.remove(id);
            }
        }
        let missing: Vec<Uuid> = ids.into_iter().filter(|id| !self.world.profiles.picks.contains_key(id)).collect();
        if !missing.is_empty() {
            if step.asked.is_none_or(|at| at.elapsed() > ASK_AGAIN) {
                step.asked = Some(now);
                self.mcp_ask_picks(&missing);
            }
            return Next::Wait(Stage::Profile(step));
        }
        let asked = match step.after {
            After::Show => return Next::Done(Ok(self.mcp_profile_value(&profile))),
            After::Edit => self.mcp_ask_fields(arguments, &profile),
            After::Save => self.mcp_ask_pick(arguments, &profile),
            After::Delete => self.mcp_ask_delete(arguments, &profile),
            After::Check { change, backup } => return self.mcp_profile_changed(change, backup, &profile),
        };
        asked.unwrap_or_else(|reason| Next::Done(Err(reason)))
    }

    fn mcp_profile_value(&self, profile: &AvatarProfile) -> Value {
        let picks: Vec<Value> = profile
            .picks
            .iter()
            .filter_map(|(id, _)| self.world.profiles.picks.get(id))
            .map(pick_row)
            .collect();
        json!({
            "about": profile.sl_about,
            "picture": profile.sl_image,
            "first_life_about": profile.fl_about,
            "first_life_picture": profile.fl_image,
            "shown_in_search": profile.allow_publish(),
            "picks": picks,
            "most_picks": crate::ui::profile::picks_limit(&self.world),
        })
    }

    fn mcp_picture(&self, arguments: &Value, name: &str) -> Result<Option<(Uuid, String)>, String> {
        let Some(id) = optional_id(arguments, name)? else { return Ok(None) };
        self.mcp_inventory_allowed()?;
        let item = self.world.inventory.items.get(&id).filter(|item| matches!(item.asset_type, 0 | 15));
        let item = item.ok_or_else(|| format!("{name} is not a texture of the inventory."))?;
        if item.asset_id.is_nil() {
            return Err(format!("The viewer does not know the image of {} yet.", item.name));
        }
        Ok(Some((item.asset_id, item.name.clone())))
    }

    fn mcp_ask_profile(&self, change: Change, title: &str, lines: Vec<String>) -> Next {
        Next::Enter(Stage::Ask {
            id: Uuid::new_v4(),
            action: Action::Profile(change),
            title: title.to_owned(),
            lines,
        })
    }

    fn mcp_ask_fields(&mut self, arguments: &Value, profile: &AvatarProfile) -> Result<Next, String> {
        let mut fields = Fields::parse(arguments)?;
        let picture = self.mcp_picture(arguments, "picture_item_id")?;
        let first_life = self.mcp_picture(arguments, "first_life_picture_item_id")?;
        fields.picture = picture.as_ref().map(|(id, _)| *id);
        fields.first_life_picture = first_life.as_ref().map(|(id, _)| *id);
        if fields == Fields::default() {
            return Err("Give about, first_life_about, picture_item_id or first_life_picture_item_id.".into());
        }
        let fields = fields.without_repeats(profile);
        if fields == Fields::default() {
            return Ok(Next::Done(Ok(json!({ "changed": false }))));
        }
        let mut lines = Vec::new();
        if let Some(about) = &fields.about {
            lines.push(aurora_i18n::tr!("mcp-line-about", value = shown(about)));
        }
        if let Some(about) = &fields.first_life {
            lines.push(aurora_i18n::tr!("mcp-line-first-life", value = shown(about)));
        }
        if let Some((_, name)) = picture.filter(|_| fields.picture.is_some()) {
            lines.push(aurora_i18n::tr!("mcp-line-profile-picture", name = name));
        }
        if let Some((_, name)) = first_life.filter(|_| fields.first_life_picture.is_some()) {
            lines.push(aurora_i18n::tr!("mcp-line-first-life-picture", name = name));
        }
        Ok(self.mcp_ask_profile(Change::Fields(fields), aurora_i18n::tr!("mcp-ask-profile"), lines))
    }

    fn mcp_ask_pick(&mut self, arguments: &Value, profile: &AvatarProfile) -> Result<Next, String> {
        let known = optional_id(arguments, "pick_id")?;
        let here = match &arguments["here"] {
            Value::Null => known.is_none(),
            Value::Bool(here) => *here,
            _ => return Err("here must be true or false.".into()),
        };
        let mut pick = match known {
            Some(id) => {
                let listed = profile.picks.iter().any(|(known, _)| *known == id);
                let pick = self.world.profiles.picks.get(&id).filter(|_| listed);
                pick.cloned().ok_or("There is no such pick in the user's profile.")?
            }
            None => {
                let most = crate::ui::profile::picks_limit(&self.world);
                if profile.picks.len() >= most {
                    return Err(format!("The profile is full: it holds {most} picks. Change or delete one."));
                }
                if !here {
                    return Err("A new pick is made where the avatar is: leave here out.".into());
                }
                PickInfo {
                    id: Uuid::new_v4(),
                    ..Default::default()
                }
            }
        };
        let before = known.map(|_| pick.clone());
        pick_text(arguments, &mut pick)?;
        let picture = self.mcp_picture(arguments, "picture_item_id")?;
        if let Some((asset, _)) = &picture {
            pick.snapshot = *asset;
        }
        if here {
            if self.world.rlva.has("showloc") {
                return Err("A restriction (RLVa) hides the avatar's location now.".into());
            }
            pick.pos_global = self.world.agent_global().ok_or("The avatar's position is not known yet.")?;
            pick.parcel = Uuid::nil();
        } else if pick.parcel.is_nil() {
            return Err("The region did not say which parcel this pick is in. Try again in a few seconds.".into());
        }
        if before.as_ref() == Some(&pick) {
            return Ok(Next::Done(Ok(json!({ "changed": false, "pick": pick_row(&pick) }))));
        }
        pick.enabled = true;
        let mut lines = vec![
            aurora_i18n::tr!("mcp-line-pick", name = pick.name.clone()),
            aurora_i18n::tr!("mcp-line-pick-text", value = shown(&pick.desc)),
        ];
        if let Some((_, name)) = picture {
            lines.push(aurora_i18n::tr!("mcp-line-pick-picture", name = name));
        }
        if here {
            lines.push(aurora_i18n::tr!("mcp-line-pick-here").into());
        }
        let title = if before.is_some() {
            aurora_i18n::tr!("mcp-ask-pick-change")
        } else {
            aurora_i18n::tr!("mcp-ask-pick-create")
        };
        Ok(self.mcp_ask_profile(Change::Pick(Box::new(pick)), title, lines))
    }

    fn mcp_ask_delete(&mut self, arguments: &Value, profile: &AvatarProfile) -> Result<Next, String> {
        let id = required_id(arguments, "pick_id")?;
        let (_, name) = profile
            .picks
            .iter()
            .find(|(known, _)| *known == id)
            .ok_or("There is no such pick in the user's profile.")?;
        let lines = vec![
            aurora_i18n::tr!("mcp-line-pick", name = name.clone()),
            aurora_i18n::tr!("mcp-line-pick-final").into(),
        ];
        Ok(self.mcp_ask_profile(Change::Delete(id), aurora_i18n::tr!("mcp-ask-pick-delete"), lines))
    }

    fn mcp_profile_backup(&self, change: &Change) -> Result<Option<String>, String> {
        let me = self.world.agent_id;
        let (name, id, old) = match change {
            Change::Fields(_) => {
                let profile = self.world.profiles.get(&me).ok_or("The profile is not known. Nothing was saved.")?;
                let old = json!({
                    "about": profile.sl_about,
                    "first_life_about": profile.fl_about,
                    "picture": profile.sl_image,
                    "first_life_picture": profile.fl_image,
                });
                ("profile".to_owned(), me, old)
            }
            Change::Pick(pick) => match self.world.profiles.picks.get(&pick.id) {
                Some(old) => (format!("pick {}", old.name), pick.id, pick_row(old)),
                None => return Ok(None),
            },
            Change::Delete(id) => {
                let old = self
                    .world
                    .profiles
                    .picks
                    .get(id)
                    .ok_or("The pick is not known. Nothing was deleted.")?;
                (format!("pick {}", old.name), *id, pick_row(old))
            }
        };
        let folder = data_folder().ok_or("No folder for the backup. Nothing was saved.")?;
        write_backup(&folder, &name, id, "json", &format!("{old:#}"))
            .map(Some)
            .map_err(|error| format!("The backup could not be written, so nothing was saved: {error}"))
    }

    pub(super) fn mcp_do_profile(&mut self, change: Change) -> Result<Next, String> {
        let backup = self.mcp_profile_backup(&change)?;
        let command = match &change {
            Change::Fields(fields) => self.world.save_profile(self.world.agent_id, fields.data()),
            Change::Pick(pick) => NetCommand::PickUpdate(pick.clone()),
            Change::Delete(id) => NetCommand::PickDelete(*id),
        };
        self.world.profile_command(&command);
        self.send(command);
        Ok(self.mcp_profile(After::Check { change, backup }))
    }

    fn mcp_profile_changed(&mut self, change: Change, backup: Option<String>, profile: &AvatarProfile) -> Next {
        if !holds(&change, profile, &self.world.profiles.picks) {
            return Next::Wait(Stage::Profile(Step {
                after: After::Check { change, backup },
                hold: Some(Instant::now() + ASK_AGAIN),
                asked: None,
            }));
        }
        let (notice, mut reply) = match &change {
            Change::Fields(_) => (
                aurora_i18n::tr!("mcp-did-profile").to_owned(),
                json!({ "changed": true, "about": profile.sl_about, "picture": profile.sl_image }),
            ),
            Change::Pick(pick) => {
                let saved = self.world.profiles.picks.get(&pick.id).unwrap_or(pick);
                (
                    aurora_i18n::tr!("mcp-did-pick", name = pick.name.clone()),
                    json!({ "changed": true, "pick": pick_row(saved) }),
                )
            }
            Change::Delete(id) => (
                aurora_i18n::tr!("mcp-did-pick-delete").to_owned(),
                json!({ "deleted": true, "pick_id": id }),
            ),
        };
        if let Some(path) = backup {
            reply["backup"] = json!(path);
        }
        self.mcp_notice(notice);
        Next::Done(Ok(reply))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(id: u128, name: &str) -> PickInfo {
        PickInfo {
            id: Uuid::from_u128(id),
            parcel: Uuid::from_u128(90),
            name: name.into(),
            desc: "one\ntwo".into(),
            ..Default::default()
        }
    }

    #[test]
    fn only_what_differs_is_sent() {
        let now = AvatarProfile {
            sl_about: "same".into(),
            fl_about: "old".into(),
            ..Default::default()
        };
        let fields = Fields::parse(&json!({ "about": "same", "first_life_about": "new\r\nline" })).expect("valid");
        let fields = fields.without_repeats(&now);
        assert_eq!(fields.about, None);
        let data = fields.data();
        assert!(!data.has("sl_about_text") && !data.has("sl_image_id"));
        assert_eq!(data["fl_about_text"].as_str(), "new\nline");
        assert!(Fields::parse(&json!({ "about": 3 })).is_err());
        assert!(Fields::parse(&json!({ "about": "a\u{7}" })).is_err());
        assert!(Fields::parse(&json!({ "about": "a".repeat(ABOUT_CHARS + 1) })).is_err());
    }

    #[test]
    fn a_pick_keeps_what_was_left_out_and_refuses_what_does_not_fit() {
        let mut known = pick(1, "Shop");
        pick_text(&json!({ "description": "new" }), &mut known).expect("valid");
        assert_eq!((known.name.as_str(), known.desc.as_str()), ("Shop", "new"));
        for wrong in [
            json!({ "name": "" }),
            json!({ "name": "a\nb" }),
            json!({ "name": "a".repeat(64) }),
            json!({ "name": "\u{1D4D0}".repeat(64) }),
            json!({ "description": "\u{1D4D0}".repeat(256) }),
        ] {
            assert!(pick_text(&wrong, &mut pick(1, "Shop")).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_change_counts_only_when_the_server_shows_it() {
        let wanted = pick(1, "Shop");
        let change = Change::Pick(Box::new(wanted.clone()));
        let mut profile = AvatarProfile::default();
        let mut picks = HashMap::from([(wanted.id, wanted.clone())]);
        assert!(!holds(&change, &profile, &picks));
        profile.picks.push((wanted.id, wanted.name.clone()));
        assert!(holds(&change, &profile, &picks));
        assert!(!holds(&Change::Delete(wanted.id), &profile, &picks));
        picks.get_mut(&wanted.id).expect("pick").desc = "old".into();
        assert!(!holds(&change, &profile, &picks));
        profile.picks.clear();
        assert!(holds(&Change::Delete(wanted.id), &profile, &picks));
        let about = Change::Fields(Fields {
            about: Some("new".into()),
            ..Default::default()
        });
        assert!(!holds(&about, &profile, &picks));
        profile.sl_about = "new".into();
        assert!(holds(&about, &profile, &picks));
    }
}
