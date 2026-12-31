use super::*;
use crate::ui::context::flags::OBJECT_YOU_OWNER;
use crate::world::inventory::{FetchState, actions as rules};
use aurora_mcp::{Call, Server, ToolResult, tools};
use aurora_net::build::{BuildCmd, TaskItem, perm};
use aurora_net::inventory::InvItem;
use aurora_net::scripts::{CompileTarget, MAX_SOURCE, ScriptOptions, ScriptSaved, ScriptTarget};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use uuid::Uuid;

mod animation;
mod finish;
mod folders;
mod gesture;
mod livemesh;
mod market;
mod notes;
mod objects;
mod photo;
mod place;
mod prims;
mod profile;
mod talk;
mod textures;
mod trash;
use objects::{Known, Label, Offer, sale};

const SCRIPTS_FOLDER: i32 = 10;
const TRASH_FOLDER: i32 = 14;
const DEADLINE: Duration = Duration::from_secs(75);
const NAMES_DEADLINE: Duration = Duration::from_secs(6);
const CONTENTS_DEADLINE: Duration = Duration::from_secs(20);
const RUNNING_DEADLINE: Duration = Duration::from_secs(15);
const REZ_DEADLINE: Duration = Duration::from_secs(12);
const ADD_DEADLINE: Duration = Duration::from_secs(25);
const ASK_DEADLINE: Duration = Duration::from_secs(100);
const LIST_AGAIN: Duration = Duration::from_millis(1500);
const REZ_TOLERANCE: f32 = 1.5;
const RESTART: Duration = Duration::from_secs(5);
const NAMES_PER_FRAME: usize = 10;
const NAMES_KEPT: usize = 10_000;
const PREPROCESSED: &str = "//start_unprocessed_text";

type Running = (bool, Option<CompileTarget>);

enum Answer {
    Loaded(Result<String, String>),
    Saved(Result<ScriptSaved, String>),
    Experience(Result<Uuid, String>),
    Created(Box<Result<InvItem, String>>),
    Noted(Result<(), String>),
    Uploaded(Box<Result<aurora_net::inventory::upload::Receipt, aurora_net::inventory::upload::Error>>),
    Edited(Box<Result<aurora_net::inventory::operations::Reply, String>>),
}

#[derive(Clone, Copy)]
enum RightsOf {
    Object(Uuid),
    Content { object: Uuid, item: Uuid },
    Item(Uuid),
}

enum Action {
    Remove {
        object: Uuid,
        item: Uuid,
    },
    Rights {
        of: RightsOf,
        next: u32,
    },
    Link {
        root: Uuid,
        others: Vec<Uuid>,
    },
    Unlink {
        object: Uuid,
    },
    Sale {
        object: Uuid,
        offer: Offer,
    },
    Trash(trash::Bin),
    Profile(profile::Change),
    Upload(Box<aurora_net::inventory::upload::Request>),
    Market {
        request: aurora_net::slm::SlmRequest,
        want: market::Want,
    },
}

enum Stage {
    Gesture {
        request: Uuid,
    },
    Ask {
        id: Uuid,
        action: Action,
        title: String,
        lines: Vec<String>,
    },
    Remove {
        object: Uuid,
        item: Uuid,
        asked: Instant,
    },
    Rights {
        of: RightsOf,
        next: u32,
        asked: Instant,
        request: Uuid,
    },
    Listings {
        after: market::After,
    },
    Market {
        want: market::Want,
    },
    ReadBack {
        at: Instant,
        want: market::Want,
    },
    Talk(talk::Step),
    Photo(photo::Step),
    Live(livemesh::Step),
    Animation(animation::Step),
    Place(place::Step),
    Note(notes::Step),
    Profile(profile::Step),
    Finish(finish::Step),
    Folder(folders::Step),
    Texture(textures::Step),
    Package(market::Package),
    Trash {
        bin: trash::Bin,
        request: Uuid,
    },
    Taken {
        before: HashSet<Uuid>,
        folder: Uuid,
    },
    Edit {
        object: Uuid,
        wanted: Box<prims::Wanted>,
        before: Value,
    },
    Paint {
        object: Uuid,
        wanted: Vec<(usize, aurora_prim::te::TextureFace)>,
        before: Value,
    },
    Rename {
        of: RightsOf,
        label: Label,
        asked: Instant,
        request: Uuid,
    },
    Link {
        root: Uuid,
        order: Vec<Uuid>,
    },
    Unlink {
        prims: Vec<Uuid>,
    },
    Offer {
        object: Uuid,
        offer: Offer,
    },
    Sale {
        object: Uuid,
        offer: Offer,
        asked: Instant,
    },
    Rez {
        before: HashSet<Uuid>,
        at: Vec3,
        name: String,
        description: String,
    },
    Add {
        object: Uuid,
        before: HashSet<Uuid>,
        kind: i32,
        asked: Instant,
    },
    Names {
        missing: HashSet<Uuid>,
    },
    Contents {
        object: Uuid,
        generation: u64,
    },
    Read {
        request: Uuid,
        target: ScriptTarget,
    },
    Check {
        request: Uuid,
        target: ScriptTarget,
        source: String,
        expected: String,
    },
    Prepare {
        request: Uuid,
        target: ScriptTarget,
        source: String,
        backup: String,
        experience: Option<Uuid>,
    },
    Create {
        request: Uuid,
        source: String,
    },
    Save {
        request: Uuid,
        target: ScriptTarget,
        md5: String,
        backup: Option<String>,
        running: bool,
        compile: CompileTarget,
    },
}

impl Stage {
    fn writes_to(&self) -> Option<ScriptTarget> {
        match self {
            Stage::Check { target, .. } | Stage::Prepare { target, .. } | Stage::Save { target, .. } => Some(*target),
            _ => None,
        }
    }

    fn limit(&self) -> Duration {
        match self {
            Stage::Names { .. } => NAMES_DEADLINE,
            Stage::Finish(step) => step.limit(),
            Stage::Note(step) => step.limit(),
            Stage::Place(step) => step.limit(),
            Stage::Photo(step) => step.limit(),
            Stage::Live(step) => step.limit(),
            Stage::Animation(step) => step.limit(),
            Stage::Texture(step) => step.limit(),
            Stage::Talk(step) => step.limit(),
            Stage::Contents { .. } => CONTENTS_DEADLINE,
            Stage::Rez { .. } => REZ_DEADLINE,
            Stage::Add { .. }
            | Stage::Remove { .. }
            | Stage::Rights { .. }
            | Stage::Listings { .. }
            | Stage::Market { .. }
            | Stage::ReadBack { .. }
            | Stage::Package(_)
            | Stage::Folder(_)
            | Stage::Trash { .. }
            | Stage::Taken { .. }
            | Stage::Edit { .. }
            | Stage::Paint { .. }
            | Stage::Rename { .. }
            | Stage::Link { .. }
            | Stage::Unlink { .. }
            | Stage::Offer { .. }
            | Stage::Sale { .. } => ADD_DEADLINE,
            Stage::Ask { .. } => ASK_DEADLINE,
            Stage::Prepare { .. } => RUNNING_DEADLINE,
            _ => DEADLINE,
        }
    }

    fn late(&self) -> &'static str {
        match self {
            Stage::Contents { .. } => "The region did not send the object's contents in time.",
            Stage::Rez { .. } => "The object did not appear. This land may not allow building, or it is full.",
            Stage::Ask { .. } => "The user did not answer the question in the viewer. Nothing was changed.",
            Stage::Remove { .. } => "The region still lists the item, or did not answer. List the contents before retrying.",
            Stage::Rights { .. } => "The new permissions were not confirmed. Check them before retrying.",
            Stage::Listings { .. } => "The Marketplace did not answer in time. Use marketplace_listings before retrying a change.",
            Stage::Market { .. } | Stage::ReadBack { .. } => {
                "The Marketplace did not confirm the change in time. Use marketplace_listings before retrying."
            }
            Stage::Trash { .. } => "Not everything was confirmed in the Trash in time. Check what is left before retrying.",
            Stage::Talk(_) => "The region did not confirm whether the script runs. List the contents before retrying.",
            Stage::Photo(_) => "The photo was not ready in time.",
            Stage::Texture(_) => "The texture did not arrive in time.",
            Stage::Place(step) => step.late(),
            Stage::Live(step) => step.late(),
            Stage::Animation(step) => step.late(),
            Stage::Note(step) => step.late(),
            Stage::Profile(step) => step.late(),
            Stage::Gesture { .. } => "The new gesture was not confirmed in time. Look for it before creating it again.",
            Stage::Finish(step) => step.late(),
            Stage::Folder(_) => "The change was not confirmed in time. Look with inventory_list before retrying.",
            Stage::Package(_) => "The folder was not confirmed in time. Look with marketplace_listings before retrying.",
            Stage::Taken { .. } => "The copy did not show up in the inventory in time. Search for it before retrying.",
            Stage::Paint { .. } => "The region did not confirm the new look. Check it with object_get before retrying.",
            Stage::Rename { .. } => "The new name was not confirmed. Check it before retrying.",
            Stage::Link { .. } => "The region did not link them all: they may be too far apart. Use object_list before retrying.",
            Stage::Unlink { .. } => "The region did not confirm the unlink. Use object_list before retrying.",
            Stage::Offer { .. } => "The region did not send the object's permissions and price. Nothing was changed.",
            Stage::Sale { .. } => "The sale was not confirmed. Check it with object_list before retrying.",
            Stage::Add { .. } => "The item did not show up in the object in time. List its contents before retrying.",
            Stage::Prepare { .. } => "The region did not say whether the script runs or which experience it uses. Nothing was saved.",
            Stage::Create { .. } => {
                "The region did not confirm the new script in time. Look for it in the folder before creating it again."
            }
            Stage::Save { .. } => "The save was not confirmed in time. Read the script again before retrying.",
            _ => "Second Life did not answer in time. Nothing was changed.",
        }
    }
}

struct Pending {
    call: Call,
    since: Instant,
    stage: Stage,
}

enum Next {
    Wait(Stage),
    Enter(Stage),
    Done(ToolResult),
}

#[derive(Default)]
pub(super) struct Mcp {
    server: Option<Server>,
    retry_at: Option<Instant>,
    failure: Option<String>,
    window: crate::ui::mcp::Mcp,
    pending: Vec<Pending>,
    issued: HashSet<Uuid>,
    answers: HashMap<Uuid, Answer>,
    contents_errors: HashMap<Uuid, String>,
    running: HashMap<(Uuid, Uuid), Running>,
    before_error: HashMap<ScriptTarget, (bool, CompileTarget)>,
    names: HashMap<Uuid, (String, String)>,
    ask_names: VecDeque<Uuid>,
    fresh: HashSet<Uuid>,
    verdicts: HashMap<Uuid, bool>,
    known: HashMap<Uuid, Known>,
    slm_asked: Option<aurora_net::slm::SlmRequest>,
    slm_reply: Option<aurora_net::slm::SlmReply>,
    shutter: photo::Shutter,
    animation: Option<Uuid>,
    cards: HashMap<notes::Card, Result<Vec<u8>, String>>,
    cards_wanted: HashSet<notes::Card>,
    cap_errors: HashMap<u64, String>,
    next_tag: u64,
}

impl Mcp {
    fn issue(&mut self) -> Uuid {
        let request = Uuid::new_v4();
        self.issued.insert(request);
        request
    }
}

fn data_folder() -> Option<PathBuf> {
    directories::UserDirs::new().map(|d| d.home_dir().join(".frost-viewer"))
}

fn key_file() -> Option<PathBuf> {
    data_folder().map(|folder| folder.join("token"))
}

fn fixed_port(switch: Option<&str>, port: Option<&str>, demo: bool) -> Option<Option<u16>> {
    if switch == Some("0") {
        return Some(None);
    }
    let port = port.and_then(|v| v.parse().ok());
    (port.is_some() || demo).then_some(port)
}

fn port_from_outside(demo: bool) -> Option<Option<u16>> {
    let read = |name: &str| std::env::var(name).ok();
    fixed_port(read("FROST_MCP").as_deref(), read("FROST_MCP_PORT").as_deref(), demo)
}

fn text<'a>(arguments: &'a Value, name: &str) -> Result<&'a str, String> {
    match &arguments[name] {
        Value::Null => Ok(""),
        Value::String(value) => Ok(value),
        _ => Err(format!("{name} must be a string.")),
    }
}

fn optional_id(arguments: &Value, name: &str) -> Result<Option<Uuid>, String> {
    let value = text(arguments, name)?;
    if value.is_empty() {
        return Ok(None);
    }
    Uuid::parse_str(value).map(Some).map_err(|_| format!("{name} is not a valid id."))
}

fn required_id(arguments: &Value, name: &str) -> Result<Uuid, String> {
    optional_id(arguments, name)?
        .filter(|id| !id.is_nil())
        .ok_or_else(|| format!("{name} is missing."))
}

fn number(arguments: &Value, name: &str, usual: f32, least: f32, most: f32) -> Result<f32, String> {
    match &arguments[name] {
        Value::Null => Ok(usual),
        value => value
            .as_f64()
            .map(|v| v as f32)
            .filter(|v| (least..=most).contains(v))
            .ok_or_else(|| format!("{name} must be a number from {least} to {most}.")),
    }
}

fn limit(arguments: &Value) -> usize {
    arguments["limit"].as_u64().unwrap_or(100).clamp(1, 500) as usize
}

fn md5_of(source: &str) -> String {
    format!("{:x}", md5::compute(source.as_bytes()))
}

fn rights(mask: u32) -> Value {
    json!({
        "copy": mask & perm::COPY != 0,
        "modify": mask & perm::MODIFY != 0,
        "transfer": mask & perm::TRANSFER != 0,
    })
}

const TYPES: &[(i32, &str)] = &[
    (0, "texture"),
    (1, "sound"),
    (2, "callcard"),
    (3, "landmark"),
    (5, "clothing"),
    (6, "object"),
    (7, "notecard"),
    (10, "script"),
    (13, "bodypart"),
    (20, "animation"),
    (21, "gesture"),
    (24, "link"),
    (25, "folder_link"),
    (49, "mesh"),
    (56, "settings"),
    (57, "material"),
];

fn type_name(kind: i32) -> &'static str {
    TYPES.iter().find(|(id, _)| *id == kind).map_or("other", |(_, name)| name)
}

fn type_filter(arguments: &Value) -> Result<Option<i32>, String> {
    let name = text(arguments, "type")?;
    if name.is_empty() {
        return Ok(None);
    }
    TYPES
        .iter()
        .find(|(_, known)| *known == name)
        .map(|(id, _)| Some(*id))
        .ok_or_else(|| format!("Unknown type: {name}"))
}

fn contains(haystack: &str, lowercase_needle: &str) -> bool {
    haystack.to_lowercase().contains(lowercase_needle)
}

fn wanted_rights(arguments: &Value) -> Result<u32, String> {
    let mut mask = 0;
    for (name, bit) in [("copy", perm::COPY), ("modify", perm::MODIFY), ("transfer", perm::TRANSFER)] {
        let on = arguments[name].as_bool().ok_or_else(|| format!("{name} must be true or false."))?;
        if on {
            mask |= bit;
        }
    }
    if mask & (perm::COPY | perm::TRANSFER) == 0 {
        return Err("Second Life requires copy or transfer for the next owner.".into());
    }
    Ok(mask)
}

fn rights_text(mask: u32) -> String {
    let names: Vec<&str> = [(perm::COPY, "copy"), (perm::MODIFY, "modify"), (perm::TRANSFER, "transfer")]
        .into_iter()
        .filter(|(bit, _)| mask & bit != 0)
        .map(|(_, name)| name)
        .collect();
    if names.is_empty() {
        aurora_i18n::tr!("mcp-rights-none").into()
    } else {
        names.join(", ")
    }
}

fn compile_target(arguments: &Value) -> Result<Option<CompileTarget>, String> {
    use CompileTarget::{Lsl2, LslLuau, Luau, Mono};
    let name = text(arguments, "compile_for")?;
    if name.is_empty() {
        return Ok(None);
    }
    [Lsl2, Mono, Luau, LslLuau]
        .into_iter()
        .find(|target| target.name() == name)
        .map(Some)
        .ok_or_else(|| format!("Unknown compile target: {name}"))
}

fn check_label(label: &str, name: &str, most: usize) -> Result<(), String> {
    if label.len() > most {
        return Err(format!("{name} is longer than {most} bytes."));
    }
    if label.chars().any(|c| c.is_control() || c == '|') {
        return Err(format!("{name} has a character Second Life refuses (a line break or |)."));
    }
    Ok(())
}

fn check_source(source: &str) -> Result<(), String> {
    if source.trim().is_empty() {
        return Err("source is empty.".into());
    }
    if source.len() > MAX_SOURCE {
        return Err("source is too large.".into());
    }
    if source.contains('\0') {
        return Err("source has a NUL character.".into());
    }
    Ok(())
}

fn write_backup(folder: &Path, name: &str, item: Uuid, kind: &str, source: &str) -> std::io::Result<String> {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(60)
        .collect();
    let folder = folder.join("backups");
    std::fs::create_dir_all(&folder)?;
    let stamp = chrono::Local::now().format("%Y-%m-%d %H-%M-%S%.3f");
    let item = item.simple().to_string();
    let path = folder.join(format!("{} {} {stamp}.{kind}", safe.trim(), &item[..8]));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
    std::io::Write::write_all(&mut file, source.as_bytes())?;
    file.sync_all()?;
    Ok(path.display().to_string())
}

fn task_item(item: &TaskItem, running: Option<&Running>) -> Value {
    let mut value = json!({
        "item_id": item.item_id,
        "name": item.name,
        "description": item.description,
        "type": type_name(item.asset_type.into()),
        "creator_id": item.creator_id,
        "permissions": rights(item.owner_mask),
        "next_owner": rights(item.next_owner_mask),
    });
    if let Some((running, compile)) = running {
        value["running"] = json!(running);
        value["compiled_for"] = json!(compile.map(CompileTarget::name));
    }
    value
}

impl App {
    pub(super) fn mcp_event(&mut self, ev: &NetEvent) -> bool {
        if self.mcp.server.is_none() {
            return false;
        }
        if let NetEvent::Slm { request, reply } = ev {
            return self.mcp_slm_event(request, reply);
        }
        if let NetEvent::CapReply { tag, result } = ev {
            return self.mcp_cap_event(*tag, result);
        }
        self.mcp_note_event(ev);
        let (request, answer) = match ev {
            NetEvent::AssetUploaded { request, result } if self.mcp.issued.contains(request) => {
                (*request, Answer::Uploaded(Box::new(result.clone())))
            }
            NetEvent::TaskNotecardSaved { request, result, .. } if self.mcp.issued.contains(request) => {
                (*request, Answer::Noted(result.clone().map(|_| ())))
            }
            NetEvent::ScriptLoaded { request, result, .. } if self.mcp.issued.contains(request) => {
                (*request, Answer::Loaded(result.clone()))
            }
            NetEvent::ScriptSaved { request, result, .. } if self.mcp.issued.contains(request) => (*request, Answer::Saved(result.clone())),
            NetEvent::ScriptExperiences { request, result, .. } if self.mcp.issued.contains(request) => {
                (*request, Answer::Experience(result.associated.clone()))
            }
            NetEvent::InventoryContentSaved { request, result, .. } if self.mcp.issued.contains(request) => {
                (*request, Answer::Created(Box::new(result.clone())))
            }
            NetEvent::InventoryEdited { request, result } if self.mcp.issued.contains(request) => {
                (*request, Answer::Edited(Box::new(result.clone())))
            }
            NetEvent::TaskInventory {
                object,
                result: Err(reason),
                ..
            } => {
                self.mcp.contents_errors.insert(*object, reason.clone());
                return false;
            }
            NetEvent::ScriptRunning {
                object_id,
                item_id,
                running,
                compile,
            } => {
                self.mcp.running.insert((*object_id, *item_id), (*running, *compile));
                return false;
            }
            NetEvent::ObjectProperties(list) => {
                if self.mcp.names.len() > NAMES_KEPT {
                    self.mcp.names.clear();
                    self.mcp.fresh.clear();
                    self.mcp.known.clear();
                }
                for p in list {
                    self.mcp.fresh.insert(p.object_id);
                    self.mcp.names.insert(p.object_id, (p.name.clone(), p.description.clone()));
                    self.mcp.known.insert(p.object_id, Known::of(p));
                }
                return false;
            }
            _ => return false,
        };
        self.mcp.issued.remove(&request);
        self.mcp.answers.insert(request, answer);
        true
    }

    pub(super) fn update_mcp(&mut self) {
        self.keep_mcp_server();
        while let Some(call) = self.mcp.server.as_ref().and_then(Server::next_call) {
            match self.mcp_call(&call.tool, &call.arguments) {
                Next::Done(result) => call.finish(result),
                Next::Wait(stage) | Next::Enter(stage) => self.mcp.pending.push(Pending {
                    call,
                    since: Instant::now(),
                    stage,
                }),
            }
        }
        for _ in 0..NAMES_PER_FRAME {
            let Some(object) = self.mcp.ask_names.pop_front() else { break };
            if let Some(handle) = self.mcp_region_of(object) {
                self.send(NetCommand::RequestObjectProperties { handle, object });
            }
        }
        for index in (0..self.mcp.pending.len()).rev() {
            let Pending { call, since, stage } = self.mcp.pending.remove(index);
            let next = if !self.in_world() {
                Next::Done(Err("The session ended before the answer came.".into()))
            } else if since.elapsed() > stage.limit() {
                self.mcp_late(stage, &call.arguments)
            } else {
                self.mcp_advance(stage, &call.arguments)
            };
            let (since, stage) = match next {
                Next::Done(result) => {
                    call.finish(result);
                    continue;
                }
                Next::Wait(stage) => (since, stage),
                Next::Enter(stage) => (Instant::now(), stage),
            };
            self.mcp.pending.insert(index, Pending { call, since, stage });
        }
        if self.mcp.pending.is_empty() {
            self.mcp.answers.clear();
            self.mcp.contents_errors.clear();
            self.mcp.verdicts.clear();
        }
    }

    fn keep_mcp_server(&mut self) {
        let settings = &self.settings.mcp;
        let wanted = port_from_outside(self.demo).unwrap_or(settings.enabled.then_some(settings.port));
        if self.mcp.server.as_ref().is_some_and(|server| Some(server.port()) != wanted) {
            self.stop_mcp_server();
        }
        let Some(port) = wanted else {
            self.mcp.failure = None;
            return;
        };
        let now = Instant::now();
        if self.mcp.server.is_some() || self.mcp.retry_at.is_some_and(|at| now < at) {
            return;
        }
        self.mcp.retry_at = Some(now + RESTART);
        let Some(key) = key_file() else { return };
        match aurora_mcp::load_or_create_token(&key).and_then(|token| Server::start(port, token)) {
            Ok(server) => {
                log::info!("mcp: listening on 127.0.0.1:{}", server.port());
                self.mcp.server = Some(server);
                self.mcp.failure = None;
            }
            Err(error) => {
                let reason = error.to_string();
                if self.mcp.failure.as_ref() != Some(&reason) {
                    log::warn!("mcp: not started on port {port}: {reason}");
                    self.mcp.failure = Some(reason);
                }
            }
        }
    }

    fn stop_mcp_server(&mut self) {
        self.mcp_stop_animation();
        self.mcp.server = None;
        self.mcp.pending.clear();
        self.mcp.verdicts.clear();
        self.mcp.retry_at = None;
        self.mcp.failure = None;
        log::info!("mcp: stopped");
    }

    fn mcp_window(&mut self, ctx: &egui::Context, p: &Palette) {
        use crate::ui::mcp::{Action, View};
        if self.demo && self.frame_count == 600 && std::env::var_os("AURORA_DEMO_MCP").is_some() {
            self.panels.mcp = true;
        }
        let fixed = port_from_outside(self.demo);
        let server = self.mcp.server.as_ref();
        let view = View {
            enabled: fixed.map_or(self.settings.mcp.enabled, |port| port.is_some()),
            fixed: fixed.is_some(),
            port: fixed.flatten().unwrap_or(self.settings.mcp.port),
            running: server.map(|server| (server.port(), server.token())),
            failure: self.mcp.failure.as_deref(),
            client: server.and_then(Server::client),
        };
        match self.mcp.window.show(ctx, p, &view, &mut self.panels.mcp) {
            Some(Action::Enable(on)) => self.settings.mcp.enabled = on,
            Some(Action::Port(port)) => {
                self.settings.mcp.port = port;
                self.mcp.retry_at = None;
            }
            Some(Action::NewKey) => {
                self.replace_mcp_key();
                return;
            }
            None => return,
        }
        self.settings.save();
    }

    fn replace_mcp_key(&mut self) {
        let Some(key) = key_file() else { return };
        match aurora_mcp::replace_token(&key) {
            Ok(_) => self.stop_mcp_server(),
            Err(error) => log::warn!("mcp: the new key was not written: {error}"),
        }
    }

    fn mcp_call(&mut self, tool: &str, arguments: &Value) -> Next {
        if tool == tools::STATUS {
            return Next::Done(Ok(self.mcp_status()));
        }
        if tool == tools::CLOSE {
            return Next::Done(self.mcp_close());
        }
        if !self.in_world() || self.world.agent_id.is_nil() {
            return Next::Done(Err("Nobody is logged in to Second Life in this viewer.".into()));
        }
        let result = match tool {
            tools::INVENTORY_SEARCH => self.mcp_search(arguments).map(|v| Next::Done(Ok(v))),
            tools::INVENTORY_LIST => self.mcp_folder(arguments).map(|v| Next::Done(Ok(v))),
            tools::OBJECT_LIST => Ok(self.mcp_ask_names()),
            tools::OBJECT_CONTENTS => self.mcp_ask_contents(arguments),
            tools::OBJECT_CREATE => self.mcp_rez(arguments),
            tools::OBJECT_ADD_ITEM => self.mcp_add_item(arguments),
            tools::OBJECT_REMOVE_ITEM => self.mcp_ask_remove(arguments),
            tools::OBJECT_GET => self.mcp_get(arguments).map(|v| Next::Done(Ok(v))),
            tools::OBJECT_EDIT => self.mcp_edit(arguments),
            tools::OBJECT_PAINT => self.mcp_paint(arguments),
            tools::OBJECT_TAKE_COPY => self.mcp_take_copy(arguments),
            tools::MARKETPLACE_LISTINGS => self.mcp_market_list(),
            tools::MARKETPLACE_PACKAGE => self.mcp_package(arguments),
            tools::MARKETPLACE_CREATE => self.mcp_market_create(arguments),
            tools::MARKETPLACE_UPDATE => self.mcp_market_update(arguments),
            tools::OBJECT_LINK => self.mcp_link(arguments),
            tools::OBJECT_UNLINK => self.mcp_ask_unlink(arguments),
            tools::OBJECT_SET_SALE => self.mcp_sale(arguments),
            tools::TRASH => self.mcp_trash(arguments),
            tools::FOLDER_CREATE => self.mcp_folder_create(arguments),
            tools::INVENTORY_MOVE => self.mcp_move(arguments),
            tools::INVENTORY_COPY => self.mcp_copy(arguments),
            tools::TEXTURE_VIEW => self.mcp_texture_view(arguments),
            tools::SCRIPT_SAY => self.mcp_say(arguments).map(|v| Next::Done(Ok(v))),
            tools::OFFER_ACCEPT => self.mcp_accept_offer(arguments).map(|v| Next::Done(Ok(v))),
            tools::SCRIPT_MESSAGES => self.mcp_messages(arguments),
            tools::OBJECT_TOUCH => self.mcp_touch(arguments).map(|v| Next::Done(Ok(v))),
            tools::SCRIPT_MENU_ANSWER => self.mcp_answer_menu(arguments).map(|v| Next::Done(Ok(v))),
            tools::SCRIPT_CONTROL => self.mcp_script_control(arguments),
            tools::SCENE_PHOTO => self.mcp_photo(arguments),
            tools::LIVEMESH_STATUS => Ok(Next::Done(Ok(self.mcp_live_status()))),
            tools::LIVEMESH_PREVIEW => self.mcp_live_preview(arguments),
            tools::LIVEMESH_PLACE => self.mcp_live_place(arguments),
            tools::ANIMATION_PREVIEW => self.mcp_animation(arguments),
            tools::OBJECT_REZ => self.mcp_rez_item(arguments),
            tools::OBJECT_DUPLICATE => self.mcp_duplicate(arguments),
            tools::AVATAR_WEAR => self.mcp_wear(arguments, true),
            tools::AVATAR_TAKE_OFF => self.mcp_wear(arguments, false),
            tools::NOTECARD_READ => self.mcp_read_card(arguments),
            tools::NOTECARD_SAVE => self.mcp_save_card(arguments),
            tools::NOTECARD_CREATE => self.mcp_create_card(arguments),
            tools::GESTURE_CREATE => self.mcp_create_gesture(arguments),
            tools::PROFILE_GET => Ok(self.mcp_profile(profile::After::Show)),
            tools::PROFILE_EDIT => Ok(self.mcp_profile(profile::After::Edit)),
            tools::PICK_SAVE => Ok(self.mcp_profile(profile::After::Save)),
            tools::PICK_DELETE => Ok(self.mcp_profile(profile::After::Delete)),
            tools::OBJECT_LIGHT => self.mcp_light(arguments),
            tools::OBJECT_MATERIAL => self.mcp_material(arguments),
            tools::TEXTURE_UPLOAD => self.mcp_texture_upload(arguments),
            tools::SOUND_UPLOAD => self.mcp_sound_upload(arguments),
            tools::ANIMATION_UPLOAD => self.mcp_animation_upload(arguments),
            tools::MESH_UPLOAD => self.mcp_mesh_upload(arguments).map(|v| Next::Done(Ok(v))),
            tools::RENAME => self.mcp_rename(arguments),
            tools::SET_NEXT_OWNER => self.mcp_ask_rights(arguments),
            tools::SCRIPT_READ => self.mcp_read(arguments),
            tools::SCRIPT_SAVE => self.mcp_save(arguments),
            tools::SCRIPT_CREATE => self.mcp_create(arguments),
            _ => Err("Unknown tool.".into()),
        };
        result.unwrap_or_else(|reason| Next::Done(Err(reason)))
    }

    fn mcp_late(&mut self, stage: Stage, arguments: &Value) -> Next {
        match stage {
            Stage::Names { .. } => Next::Done(self.mcp_objects(arguments)),
            Stage::Photo(_) => Next::Done(self.mcp_photo_late()),
            Stage::Edit { object, wanted, before } => self.mcp_edited(object, wanted, before, true),
            stage => Next::Done(Err(stage.late().into())),
        }
    }

    fn mcp_advance(&mut self, stage: Stage, arguments: &Value) -> Next {
        match stage {
            Stage::Names { missing } => {
                if missing.iter().all(|id| self.mcp.fresh.contains(id)) {
                    Next::Done(self.mcp_objects(arguments))
                } else {
                    Next::Wait(Stage::Names { missing })
                }
            }
            Stage::Rez {
                before,
                at,
                name,
                description,
            } => {
                let new = self.mcp_own_roots().into_iter().find(|(index, id)| {
                    let near = |o: &crate::world::objects::Object| !o.is_attachment() && o.position.distance(at) < REZ_TOLERANCE;
                    !before.contains(id) && self.world.objects.get(*index).is_some_and(near)
                });
                match new {
                    Some((index, id)) => Next::Done(self.mcp_rezzed(index, id, name, description)),
                    None => Next::Wait(Stage::Rez {
                        before,
                        at,
                        name,
                        description,
                    }),
                }
            }
            Stage::Add {
                object,
                before,
                kind,
                asked,
            } => self.mcp_added(object, before, kind, asked),
            Stage::Ask { id, action, title, lines } => match self.mcp.verdicts.remove(&id).or(self.demo.then_some(true)) {
                Some(true) => self.mcp_do(action).unwrap_or_else(|reason| Next::Done(Err(reason))),
                Some(false) => Next::Done(Err("The user refused this in the viewer. Nothing was changed.".into())),
                None => Next::Wait(Stage::Ask { id, action, title, lines }),
            },
            Stage::Remove { object, item, asked } => self.mcp_removed(object, item, asked),
            Stage::Rights { of, next, asked, request } => self.mcp_rights_set(of, next, asked, request),
            Stage::Rename { of, label, asked, request } => self.mcp_renamed(of, label, asked, request),
            Stage::Edit { object, wanted, before } => self.mcp_edited(object, wanted, before, false),
            Stage::Paint { object, wanted, before } => self.mcp_painted(object, wanted, before),
            Stage::Listings { after } => self.mcp_listings(after, arguments),
            Stage::Market { want } => self.mcp_market_written(want),
            Stage::ReadBack { at, want } => self.mcp_market_read_back(at, want),
            Stage::Trash { bin, request } => self.mcp_trashed(bin, request),
            Stage::Talk(step) => self.mcp_talk(step),
            Stage::Photo(step) => self.mcp_photo_step(step),
            Stage::Live(step) => self.mcp_live_step(step),
            Stage::Animation(step) => self.mcp_animation_step(step),
            Stage::Place(step) => self.mcp_place_step(step),
            Stage::Note(step) => self.mcp_note_step(step),
            Stage::Profile(step) => self.mcp_profile_step(step, arguments),
            Stage::Gesture { request } => self.mcp_gesture_created(request),
            Stage::Finish(step) => self.mcp_finish_step(step),
            Stage::Package(package) => self.mcp_packaged(package),
            Stage::Folder(step) => self.mcp_folder_step(step),
            Stage::Texture(step) => self.mcp_texture_step(step),
            Stage::Taken { before, folder } => self.mcp_taken(before, folder),
            Stage::Link { root, order } => self.mcp_linked(root, order),
            Stage::Unlink { prims } => self.mcp_unlinked(prims),
            Stage::Offer { object, offer } => self.mcp_ask_sale(object, offer).unwrap_or_else(|reason| Next::Done(Err(reason))),
            Stage::Sale { object, offer, asked } => self.mcp_sold(object, offer, asked),
            Stage::Contents { object, generation } => {
                if let Some(reason) = self.mcp.contents_errors.remove(&object) {
                    return Next::Done(Err(format!("The contents could not be read: {reason}")));
                }
                let contents = self.build.contents.objects.get(&object);
                if contents.is_some_and(|inv| !inv.loading && inv.generation != generation) {
                    Next::Done(self.mcp_contents(object))
                } else {
                    Next::Wait(Stage::Contents { object, generation })
                }
            }
            Stage::Read { request, target } => match self.mcp.answers.remove(&request) {
                Some(Answer::Loaded(Ok(source))) => Next::Done(self.mcp_script(target, &source)),
                Some(Answer::Loaded(Err(reason))) => Next::Done(Err(format!("The script could not be read: {reason}"))),
                _ => Next::Wait(Stage::Read { request, target }),
            },
            Stage::Check {
                request,
                target,
                source,
                expected,
            } => match self.mcp.answers.remove(&request) {
                Some(Answer::Loaded(Ok(current))) => self
                    .mcp_checked(target, source, &expected, &current)
                    .unwrap_or_else(|reason| Next::Done(Err(reason))),
                Some(Answer::Loaded(Err(reason))) => {
                    Next::Done(Err(format!("The current source could not be read, so nothing was saved: {reason}")))
                }
                _ => Next::Wait(Stage::Check {
                    request,
                    target,
                    source,
                    expected,
                }),
            },
            Stage::Prepare {
                request,
                target,
                source,
                backup,
                experience,
            } => {
                let experience = match self.mcp.answers.remove(&request) {
                    Some(Answer::Experience(Ok(id))) => Some(id),
                    Some(Answer::Experience(Err(reason))) => {
                        return Next::Done(Err(format!(
                            "The script's experience could not be read, and saving would drop it. Nothing was saved: {reason}"
                        )));
                    }
                    _ => experience,
                };
                let running = self.mcp.running.get(&(target.object, target.item)).copied();
                if let (Some(experience), Some((running, compile))) = (experience, running) {
                    let (running, compile) = match self.mcp.before_error.get(&target) {
                        Some((running, compile)) => (*running, Some(*compile)),
                        None => (running, compile),
                    };
                    let running = arguments["running"].as_bool().unwrap_or(running);
                    let compile = compile_target(arguments).ok().flatten().or(compile);
                    self.mcp_upload(target, source, Some(backup), running, compile, experience)
                        .unwrap_or_else(|reason| Next::Done(Err(reason)))
                } else {
                    Next::Wait(Stage::Prepare {
                        request,
                        target,
                        source,
                        backup,
                        experience,
                    })
                }
            }
            Stage::Create { request, source } => match self.mcp.answers.remove(&request) {
                Some(Answer::Created(result)) => match *result {
                    Ok(item) => {
                        let target = ScriptTarget {
                            object: Uuid::nil(),
                            item: item.id,
                        };
                        self.world.inventory.add_items(vec![item]);
                        self.mcp_upload(target, source, None, false, None, Uuid::nil())
                            .unwrap_or_else(|reason| Next::Done(Err(format!("The script {} was created, but: {reason}", target.item))))
                    }
                    Err(reason) => Next::Done(Err(format!("The script could not be created: {reason}"))),
                },
                _ => Next::Wait(Stage::Create { request, source }),
            },
            Stage::Save {
                request,
                target,
                md5,
                backup,
                running,
                compile,
            } => match self.mcp.answers.remove(&request) {
                Some(Answer::Saved(Ok(saved))) => {
                    let mut reply = self.mcp_saved(target, &saved, &md5, backup.as_deref());
                    if !target.object.is_nil() {
                        if saved.compiled {
                            self.mcp.before_error.remove(&target);
                        } else {
                            self.mcp.before_error.insert(target, (running, compile));
                        }
                        reply["running"] = json!(running && saved.compiled);
                        reply["compiled_for"] = json!(compile.name());
                    }
                    Next::Done(Ok(reply))
                }
                Some(Answer::Saved(Err(reason))) => Next::Done(Err(format!(
                    "The save failed: {reason}. Read the script again before retrying.{}",
                    backup.map(|path| format!(" Previous source: {path}")).unwrap_or_default()
                ))),
                _ => Next::Wait(Stage::Save {
                    request,
                    target,
                    md5,
                    backup,
                    running,
                    compile,
                }),
            },
        }
    }

    fn mcp_close(&mut self) -> ToolResult {
        if !self.mcp.pending.is_empty() {
            return Err("Another action is still running: wait for it before closing.".into());
        }
        self.confirm_exit(ui::exit::Action::Quit);
        if self.exit_prompt.quitting() {
            return Ok(json!({ "closing": true }));
        }
        Err("Something open in the viewer is not saved, so it stays open. Ask the user to save or discard it.".into())
    }

    fn mcp_region_of(&self, object: Uuid) -> Option<u64> {
        let index = self.world.objects.index_of_uuid(&object)?;
        self.world.objects.get(index).map(|o| o.key.region)
    }

    fn mcp_status(&self) -> Value {
        if !self.in_world() || self.world.agent_id.is_nil() {
            return json!({ "logged_in": false });
        }
        let inventory = &self.world.inventory;
        let own: Vec<_> = inventory.folders.values().filter(|f| !f.library).collect();
        json!({
            "logged_in": true,
            "agent": self.world.login.as_ref().map(|l| crate::editor_sync::agent_name(&l.first_name, &l.last_name)),
            "agent_id": self.world.agent_id,
            "region": self.world.main().map(|r| r.name.clone()),
            "inventory": {
                "items": inventory.items.len(),
                "folders": own.len(),
                "folders_not_loaded": own.iter().filter(|f| f.state != FetchState::Fetched).count(),
            },
        })
    }

    fn mcp_inventory_allowed(&self) -> Result<(), String> {
        if self.world.rlva.has("showinv") {
            return Err("A restriction (RLVa) on the avatar hides the inventory now.".into());
        }
        Ok(())
    }

    fn mcp_path(&self, folder: Uuid) -> String {
        let inventory = &self.world.inventory;
        let mut names: Vec<&str> = rules::ancestors(inventory, folder)
            .filter_map(|id| inventory.folders.get(&id))
            .map(|f| f.info.name.as_str())
            .collect();
        names.reverse();
        names.join("/")
    }

    fn mcp_item(&self, item: &InvItem) -> Value {
        let mut value = json!({
            "item_id": item.id,
            "name": item.name,
            "description": item.desc,
            "type": type_name(item.asset_type),
            "folder_id": item.parent,
            "path": self.mcp_path(item.parent),
            "permissions": rights(rules::held(&self.world.inventory, item)),
            "next_owner": rights(item.next_owner_mask),
        });
        if item.asset_type == 24 || item.asset_type == 25 {
            value["link_to"] = json!(item.asset_id);
        }
        value
    }

    fn mcp_search(&self, arguments: &Value) -> ToolResult {
        self.mcp_inventory_allowed()?;
        let query = text(arguments, "query")?.trim().to_lowercase();
        let kind = type_filter(arguments)?;
        let folder = optional_id(arguments, "folder_id")?;
        let inventory = &self.world.inventory;
        if folder.is_some_and(|id| !inventory.folders.contains_key(&id)) {
            return Err("There is no such folder.".into());
        }
        let library = inventory.lib_root;
        let mut found: Vec<&InvItem> = inventory
            .items
            .values()
            .filter(|item| kind.is_none_or(|kind| item.asset_type == kind))
            .filter(|item| contains(&item.name, &query) || contains(&item.desc, &query))
            .filter(|item| match folder {
                Some(folder) => rules::under(inventory, item.id, folder),
                None => library.is_nil() || !rules::under(inventory, item.id, library),
            })
            .collect();
        found.sort_by_cached_key(|item| (item.name.to_lowercase(), item.id));
        let items: Vec<Value> = found.iter().take(limit(arguments)).map(|item| self.mcp_item(item)).collect();
        Ok(json!({ "total": found.len(), "returned": items.len(), "items": items }))
    }

    fn mcp_folder(&mut self, arguments: &Value) -> ToolResult {
        self.mcp_inventory_allowed()?;
        let id = optional_id(arguments, "folder_id")?.unwrap_or(self.world.inventory.root);
        self.world.inventory.request(id);
        let inventory = &self.world.inventory;
        let folder = inventory.folders.get(&id).ok_or("There is no such folder.")?;
        let mut folders: Vec<_> = folder.children.iter().filter_map(|child| inventory.folders.get(child)).collect();
        folders.sort_by_cached_key(|f| f.info.name.to_lowercase());
        let mut items: Vec<_> = folder.items.iter().filter_map(|item| inventory.items.get(item)).collect();
        items.sort_by_cached_key(|item| item.name.to_lowercase());
        let most = limit(arguments);
        let folder_rows: Vec<Value> = folders
            .iter()
            .take(most)
            .map(|f| json!({ "folder_id": f.info.id, "name": f.info.name }))
            .collect();
        let item_rows: Vec<Value> = items.iter().take(most).map(|item| self.mcp_item(item)).collect();
        Ok(json!({
            "folder_id": id,
            "path": self.mcp_path(id),
            "loaded": folder.state == FetchState::Fetched,
            "total_folders": folders.len(),
            "total_items": items.len(),
            "folders": folder_rows,
            "items": item_rows,
        }))
    }

    fn mcp_own_roots(&self) -> Vec<(usize, Uuid)> {
        let objects = &self.world.objects;
        objects
            .iter()
            .filter(|(_, o)| o.update_flags & OBJECT_YOU_OWNER != 0 && !o.is_client_preview())
            .filter(|(_, o)| o.pcode == aurora_prim::params::LL_PCODE_VOLUME)
            .filter(|(index, _)| crate::build::root_of(&self.world, *index) == *index)
            .map(|(index, o)| (index, o.full_id))
            .collect()
    }

    fn mcp_label(&self, object: Uuid) -> Option<(String, String)> {
        let worn = || {
            let index = self.world.objects.index_of_uuid(&object)?;
            let item = self.world.objects.get(index)?.attachment_item_id()?;
            let item = self.world.inventory.items.get(&item)?;
            Some((item.name.clone(), item.desc.clone()))
        };
        self.mcp.names.get(&object).cloned().or_else(worn)
    }

    fn mcp_ask_names(&mut self) -> Next {
        let missing: HashSet<Uuid> = self
            .mcp_own_roots()
            .into_iter()
            .filter(|(index, id)| {
                let worn = self.world.objects.get(*index).is_some_and(|o| o.is_attachment());
                !worn || self.mcp_label(*id).is_none()
            })
            .map(|(_, id)| id)
            .collect();
        for id in &missing {
            self.mcp.fresh.remove(id);
            if !self.mcp.ask_names.contains(id) {
                self.mcp.ask_names.push_back(*id);
            }
        }
        Next::Enter(Stage::Names { missing })
    }

    fn mcp_objects(&self, arguments: &Value) -> ToolResult {
        let query = text(arguments, "query")?.trim().to_lowercase();
        let objects = &self.world.objects;
        let mut rows: Vec<(String, Value)> = Vec::new();
        for (index, id) in self.mcp_own_roots() {
            let Some(o) = objects.get(index) else { continue };
            let known = self.mcp_label(id);
            let (name, description) = known.clone().unwrap_or_default();
            if !contains(&name, &query) && !contains(&description, &query) {
                continue;
            }
            let row = json!({
                "object_id": id,
                "name": known.map(|(name, _)| name),
                "worn_item_id": o.attachment_item_id(),
                "next_owner": self.mcp.known.get(&id).map(|known| rights(known.next_owner_mask)),
                "sale": self.mcp.known.get(&id).map(|known| sale(known.offer)),
                "description": description,
                "worn": o.is_attachment(),
                "can_modify": self.build.can_modify(&self.world, index),
                "position": o.position.to_array(),
                "child_prims": self.mcp_children(index),
            });
            rows.push((name.to_lowercase(), row));
        }
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let total = rows.len();
        let list: Vec<Value> = rows.into_iter().take(limit(arguments)).map(|(_, row)| row).collect();
        Ok(json!({ "total": total, "returned": list.len(), "objects": list }))
    }

    fn mcp_object_allowed(&self, object: Uuid) -> Result<usize, String> {
        let index = self
            .world
            .objects
            .index_of_uuid(&object)
            .ok_or("That object is not in view. Use object_list to see the ones that are.")?;
        if self.world.objects.get(index).is_none_or(|o| o.update_flags & OBJECT_YOU_OWNER == 0) {
            return Err("That object does not belong to the user.".into());
        }
        if self.world.rlva_locked_attachment(index) {
            return Err("A restriction (RLVa) locks that worn object.".into());
        }
        Ok(index)
    }

    fn mcp_rez(&mut self, arguments: &Value) -> Result<Next, String> {
        let name = text(arguments, "name")?.trim().to_owned();
        let description = text(arguments, "description")?.trim().to_owned();
        if name.is_empty() {
            return Err("name is missing.".into());
        }
        check_label(&name, "name", 63)?;
        check_label(&description, "description", 127)?;
        let size = number(arguments, "size", 0.5, 0.01, 10.0)?;
        let distance = number(arguments, "distance", 2.0, 1.0, 9.0)?;
        if self.world.rlva.enabled() && self.world.rlva.has("rez") {
            return Err("A restriction (RLVa) on the avatar forbids rezzing now.".into());
        }
        if self.mcp.pending.iter().any(|p| matches!(p.stage, Stage::Rez { .. })) {
            return Err("Another object is being created: wait for it.".into());
        }
        let handle = self.world.main_region.ok_or("The region is not ready yet.")?;
        let agent = &self.world.agent;
        let at = agent.position + Vec3::new(agent.yaw.cos(), agent.yaw.sin(), 0.0) * (distance + size / 2.0);
        let size = self.world.prim_limits().clamp(size);
        let prim = aurora_net::build::NewPrim {
            handle,
            group_id: self.world.group_for_rez(self.settings.build.rez_under_land_group),
            pcode: aurora_prim::params::LL_PCODE_VOLUME,
            material: 3,
            add_flags: 0,
            shape: crate::build::shapes::shapes()[0].raw(),
            ray_start: at,
            ray_end: at,
            ray_target: Uuid::nil(),
            ray_end_is_intersection: false,
            bypass_raycast: true,
            scale: Vec3::splat(size),
            rotation: glam::Quat::IDENTITY,
            state: 0,
        };
        let before = self.mcp_own_roots().into_iter().map(|(_, id)| id).collect();
        let stage = Stage::Rez {
            before,
            at,
            name,
            description,
        };
        self.send(NetCommand::Build(BuildCmd::Add(Box::new(prim))));
        Ok(Next::Enter(stage))
    }

    fn mcp_rezzed(&mut self, index: usize, object: Uuid, name: String, description: String) -> ToolResult {
        let o = self.world.objects.get(index).ok_or("The new object is gone.")?;
        let (handle, local_id, position) = (o.key.region, o.key.local_id, o.position);
        self.send(NetCommand::Build(BuildCmd::SetName {
            handle,
            local_ids: vec![local_id],
            name: name.clone(),
        }));
        if !description.is_empty() {
            self.send(NetCommand::Build(BuildCmd::SetDescription {
                handle,
                local_ids: vec![local_id],
                description: description.clone(),
            }));
        }
        self.mcp_notice(aurora_i18n::tr!("mcp-did-create-object", name = name.clone()));
        let reply = json!({ "object_id": object, "name": name, "description": description, "position": position.to_array() });
        self.mcp.names.insert(object, (name, description));
        Ok(reply)
    }

    fn mcp_add_item(&mut self, arguments: &Value) -> Result<Next, String> {
        use crate::build::contents_drop::{Target, plan, reason_text};
        self.mcp_inventory_allowed()?;
        let object = required_id(arguments, "object_id")?;
        let item = required_id(arguments, "item_id")?;
        let stopped = arguments["running"].as_bool() == Some(false);
        let index = self.mcp_object_allowed(object)?;
        let known = self
            .world
            .inventory
            .items
            .get(&item)
            .ok_or("There is no such item in the inventory.")?;
        let (name, kind) = (known.name.clone(), known.asset_type);
        let drops =
            plan(&self.world, &[item], index, stopped, Target::Panel).map_err(|reason| format!("Refused: {}", reason_text(reason)))?;
        if drops.iter().any(|drop| drop.consume.is_some()) {
            return Err(format!("{name} is no-copy: it would leave the inventory. Refused."));
        }
        let inventory = self
            .build
            .contents
            .objects
            .get(&object)
            .ok_or("Call object_contents on that prim first, so the new item can be told from the others.")?;
        let before = inventory.items.iter().map(|i| i.item_id).collect();
        for drop in drops {
            self.send(NetCommand::Build(drop.command));
        }
        self.build.contents_changed(object);
        self.mcp_notice(aurora_i18n::tr!("mcp-did-add-item", name = name.clone()));
        Ok(Next::Enter(Stage::Add {
            object,
            before,
            kind,
            asked: Instant::now(),
        }))
    }

    fn mcp_added(&mut self, object: Uuid, before: HashSet<Uuid>, kind: i32, asked: Instant) -> Next {
        let contents = &self.build.contents;
        let found = contents.objects.get(&object).and_then(|inv| {
            inv.items
                .iter()
                .find(|i| !i.is_folder && i32::from(i.asset_type) == kind && !before.contains(&i.item_id))
        });
        if let Some(item) = found {
            let running = contents.running.get(&(object, item.item_id));
            return Next::Done(Ok(json!({ "object_id": object, "item": task_item(item, running) })));
        }
        let asked = if asked.elapsed() > LIST_AGAIN {
            if let Some(index) = self.world.objects.index_of_uuid(&object) {
                self.build.request_contents(&self.world, index, true);
                self.flush_build();
            }
            Instant::now()
        } else {
            asked
        };
        Next::Wait(Stage::Add {
            object,
            before,
            kind,
            asked,
        })
    }

    fn mcp_content(&self, object: Uuid, item: Uuid) -> Result<&TaskItem, String> {
        self.build
            .contents
            .objects
            .get(&object)
            .and_then(|inv| inv.items.iter().find(|i| i.item_id == item && !i.is_folder))
            .ok_or_else(|| "There is no such item known in that prim. Call object_contents on it first.".into())
    }

    fn mcp_object_name(&self, object: Uuid) -> String {
        self.mcp_label(object).map_or_else(|| object.to_string(), |(name, _)| name)
    }

    fn mcp_ask_remove(&mut self, arguments: &Value) -> Result<Next, String> {
        let object = required_id(arguments, "object_id")?;
        let item = required_id(arguments, "item_id")?;
        self.mcp_removable(object)?;
        let known = self.mcp_content(object, item)?;
        let lines = vec![
            aurora_i18n::tr!(
                "mcp-line-item",
                name = format!("{} ({})", known.name, type_name(known.asset_type.into()))
            ),
            aurora_i18n::tr!("mcp-line-object", name = self.mcp_object_name(object)),
            aurora_i18n::tr!("mcp-line-remove-final").into(),
        ];
        Ok(Next::Enter(Stage::Ask {
            id: Uuid::new_v4(),
            action: Action::Remove { object, item },
            title: aurora_i18n::tr!("mcp-ask-remove").into(),
            lines,
        }))
    }

    fn mcp_removable(&self, object: Uuid) -> Result<usize, String> {
        let index = self.mcp_object_allowed(object)?;
        if !self.build.contents_removable(&self.world, index) {
            return Err("That object does not allow changes to its contents.".into());
        }
        Ok(index)
    }

    fn mcp_ask_rights(&mut self, arguments: &Value) -> Result<Next, String> {
        let wanted = wanted_rights(arguments)?;
        let of = match (optional_id(arguments, "object_id")?, optional_id(arguments, "item_id")?) {
            (Some(object), Some(item)) => RightsOf::Content { object, item },
            (Some(object), None) => RightsOf::Object(object),
            (None, Some(item)) => RightsOf::Item(item),
            (None, None) => return Err("Give item_id, object_id or both.".into()),
        };
        let (name, before, held) = match of {
            RightsOf::Object(object) => {
                let index = self.mcp_object_allowed(object)?;
                if crate::build::root_of(&self.world, index) != index {
                    return Err("Give the root prim: the permissions are the whole object's.".into());
                }
                if !self.build.can_modify(&self.world, index) {
                    return Err("That object cannot be modified.".into());
                }
                if self.world.objects.get(index).is_some_and(|o| o.is_attachment()) {
                    return Err("That object is worn: change its inventory item instead.".into());
                }
                let before = self.mcp.known.get(&object).map(|known| known.next_owner_mask);
                (
                    aurora_i18n::tr!("mcp-line-object", name = self.mcp_object_name(object)),
                    before,
                    perm::UNRESTRICTED,
                )
            }
            RightsOf::Content { object, item } => {
                self.mcp_removable(object)?;
                let known = self.mcp_content(object, item)?;
                let name = aurora_i18n::tr!(
                    "mcp-line-item-inside",
                    name = known.name.clone(),
                    object = self.mcp_object_name(object)
                );
                (name, Some(known.next_owner_mask), known.base_mask & known.owner_mask)
            }
            RightsOf::Item(item) => {
                self.mcp_inventory_allowed()?;
                let inventory = &self.world.inventory;
                let known = inventory.items.get(&item).ok_or("There is no such item in the inventory.")?;
                if !rules::mutable(inventory, item) || matches!(known.asset_type, 2 | 24 | 25) || !rules::next_owner_editable(known) {
                    return Err(format!("The permissions of {} cannot be changed.", known.name));
                }
                let held = known.base_mask & rules::held(inventory, known);
                (
                    aurora_i18n::tr!("mcp-line-item-inventory", name = known.name.clone()),
                    Some(known.next_owner_mask),
                    held,
                )
            }
        };
        if wanted & !held != 0 {
            return Err(format!(
                "The user does not hold these rights to give: {}.",
                rights_text(wanted & !held)
            ));
        }
        let mut lines = vec![
            name,
            aurora_i18n::tr!(
                "mcp-line-next-owner-before",
                rights = before.map_or_else(|| aurora_i18n::tr!("mcp-rights-unknown").into(), rights_text)
            ),
            aurora_i18n::tr!("mcp-line-next-owner-after", rights = rights_text(wanted)),
        ];
        if wanted == perm::UNRESTRICTED {
            lines.push(aurora_i18n::tr!("mcp-line-full-perm").into());
        }
        Ok(Next::Enter(Stage::Ask {
            id: Uuid::new_v4(),
            action: Action::Rights { of, next: wanted },
            title: aurora_i18n::tr!("mcp-ask-rights").into(),
            lines,
        }))
    }

    fn mcp_do(&mut self, action: Action) -> Result<Next, String> {
        match action {
            Action::Remove { object, item } => {
                let index = self.mcp_removable(object)?;
                self.mcp_content(object, item)?;
                self.build.remove_item(&self.world, index, item);
                self.build.request_contents(&self.world, index, true);
                self.flush_build();
                Ok(Next::Enter(Stage::Remove {
                    object,
                    item,
                    asked: Instant::now(),
                }))
            }
            Action::Rights { of, next } => self.mcp_set_rights(of, next),
            Action::Link { root, others } => self.mcp_do_link(root, others),
            Action::Unlink { object } => self.mcp_do_unlink(object),
            Action::Sale { object, offer } => self.mcp_do_sale(object, offer),
            Action::Upload(upload) => Ok(self.mcp_do_upload(*upload)),
            Action::Trash(bin) => self.mcp_do_trash(bin),
            Action::Profile(change) => self.mcp_do_profile(change),
            Action::Market { request, want } => Ok(self.mcp_do_market(request, want)),
        }
    }

    fn mcp_list_again(&mut self, object: Uuid) {
        if let Some(index) = self.world.objects.index_of_uuid(&object) {
            self.build.request_contents(&self.world, index, true);
            self.flush_build();
        }
    }

    fn mcp_removed(&mut self, object: Uuid, item: Uuid, asked: Instant) -> Next {
        let inventory = self.build.contents.objects.get(&object);
        let listed = inventory.is_some_and(|inv| !inv.loading && inv.requested.is_some());
        if !listed {
            return Next::Wait(Stage::Remove { object, item, asked });
        }
        if self.mcp_content(object, item).is_err() {
            return Next::Done(Ok(json!({ "object_id": object, "item_id": item, "removed": true })));
        }
        let asked = if asked.elapsed() > LIST_AGAIN {
            self.mcp_list_again(object);
            Instant::now()
        } else {
            asked
        };
        Next::Wait(Stage::Remove { object, item, asked })
    }

    fn mcp_set_rights(&mut self, of: RightsOf, next: u32) -> Result<Next, String> {
        let mut request = Uuid::nil();
        match of {
            RightsOf::Object(object) => {
                let index = self.mcp_object_allowed(object)?;
                let o = self.world.objects.get(index).ok_or("The object is gone.")?;
                let (handle, local_id) = (o.key.region, o.key.local_id);
                self.mcp.known.remove(&object);
                for (set, mask) in [(true, next), (false, perm::UNRESTRICTED & !next)] {
                    if mask != 0 {
                        self.send(NetCommand::Build(BuildCmd::SetPermissions {
                            handle,
                            local_ids: vec![local_id],
                            field: aurora_net::build::perm_field::NEXT_OWNER,
                            set,
                            mask,
                        }));
                    }
                }
                self.send(NetCommand::RequestObjectProperties { handle, object });
            }
            RightsOf::Content { object, item } => {
                let index = self.mcp_removable(object)?;
                let o = self.world.objects.get(index).ok_or("The object is gone.")?;
                let (handle, local_id) = (o.key.region, o.key.local_id);
                let mut changed = self.mcp_content(object, item)?.clone();
                changed.next_owner_mask = changed.next_owner_mask & !perm::UNRESTRICTED | next;
                self.send(NetCommand::Build(BuildCmd::UpdateTaskInventory {
                    handle,
                    local_id,
                    item: Box::new(changed),
                }));
                self.build.contents_changed(object);
                self.mcp_list_again(object);
            }
            RightsOf::Item(item) => {
                let inventory = &self.world.inventory;
                let known = inventory.items.get(&item).ok_or("The item is gone.")?;
                let mask = known.next_owner_mask & !perm::UNRESTRICTED | next;
                let body = aurora_llsd::llsd_map! {
                    "permissions" => aurora_llsd::llsd_map! {
                        "next_owner_mask" => mask as i32,
                        "group_mask" => known.group_mask as i32,
                        "everyone_mask" => known.everyone_mask as i32
                    }
                };
                let change = rules::patch(inventory, item, body)?;
                request = self.mcp.issue();
                self.send(NetCommand::EditInventory { request, change });
            }
        }
        Ok(Next::Enter(Stage::Rights {
            of,
            next,
            asked: Instant::now(),
            request,
        }))
    }

    fn mcp_rights_set(&mut self, of: RightsOf, next: u32, asked: Instant, request: Uuid) -> Next {
        let again = asked.elapsed() > LIST_AGAIN;
        let (known, reply) = match of {
            RightsOf::Object(object) => {
                let known = self.mcp.known.get(&object).map(|known| known.next_owner_mask);
                if again && let Some(handle) = self.mcp_region_of(object) {
                    self.send(NetCommand::RequestObjectProperties { handle, object });
                }
                (known, json!({ "object_id": object }))
            }
            RightsOf::Content { object, item } => {
                let inventory = self.build.contents.objects.get(&object);
                let listed = inventory.is_some_and(|inv| !inv.loading && inv.requested.is_some());
                let known = self.mcp_content(object, item).ok().filter(|_| listed).map(|i| i.next_owner_mask);
                if again && listed {
                    self.mcp_list_again(object);
                }
                (known, json!({ "object_id": object, "item_id": item }))
            }
            RightsOf::Item(item) => {
                match self.mcp_inventory_edited(request) {
                    Ok(true) => {}
                    Ok(false) => return Next::Wait(Stage::Rights { of, next, asked, request }),
                    Err(reason) => return Next::Done(Err(format!("The permissions were not changed: {reason}"))),
                }
                if again {
                    let owner = self.world.agent_id;
                    self.send(NetCommand::FetchItems { items: vec![item], owner });
                }
                let known = self.world.inventory.items.get(&item).map(|i| i.next_owner_mask);
                (known, json!({ "item_id": item }))
            }
        };
        if let Some(mask) = known.filter(|mask| mask & perm::UNRESTRICTED == next) {
            let mut reply = reply;
            reply["next_owner"] = rights(mask);
            return Next::Done(Ok(reply));
        }
        let asked = if again { Instant::now() } else { asked };
        Next::Wait(Stage::Rights { of, next, asked, request })
    }

    fn mcp_inventory_edited(&mut self, request: Uuid) -> Result<bool, String> {
        if let Some(Answer::Edited(result)) = self.mcp.answers.remove(&request) {
            let reply = (*result)?;
            self.world.inventory.remove(&reply.removed);
            self.world.inventory.apply(reply.contents);
        }
        Ok(!self.mcp.issued.contains(&request))
    }

    pub(super) fn show_mcp(&mut self, ctx: &egui::Context, p: &Palette) {
        use egui::RichText;
        self.mcp_window(ctx, p);
        let question = self.mcp.pending.iter().find_map(|pending| match &pending.stage {
            Stage::Ask { id, title, lines, .. } if !self.mcp.verdicts.contains_key(id) => Some((*id, title, lines)),
            _ => None,
        });
        let Some((id, title, lines)) = question else { return };
        let mut answer = None;
        crate::ui::widgets::Modal::new(egui::Id::unique("frost_mcp_question")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(title).size(15.0).strong().color(p.ink));
            ui.add_space(8.0);
            for line in lines {
                ui.add(egui::Label::new(RichText::new(line).size(12.5).color(p.ink)).wrap());
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if crate::ui::widgets::flat_button(ui, p, aurora_i18n::tr!("mcp-ask-allow")).clicked() {
                    answer = Some(true);
                }
                if crate::ui::widgets::default_button(crate::ui::widgets::flat_button(ui, p, aurora_i18n::tr!("mcp-ask-refuse"))).clicked()
                {
                    answer = Some(false);
                }
            });
        });
        if let Some(answer) = answer {
            self.mcp.verdicts.insert(id, answer);
        }
    }

    pub(super) fn mcp_notice(&mut self, title: String) {
        self.world.notifications.push_ai(title);
    }

    fn mcp_ask_contents(&mut self, arguments: &Value) -> Result<Next, String> {
        let object = required_id(arguments, "object_id")?;
        let index = self.mcp_object_allowed(object)?;
        let generation = self.build.contents.objects.get(&object).map_or(0, |inv| inv.generation);
        self.mcp.contents_errors.remove(&object);
        self.build.request_contents(&self.world, index, true);
        self.flush_build();
        Ok(Next::Enter(Stage::Contents { object, generation }))
    }

    fn mcp_contents(&self, object: Uuid) -> ToolResult {
        let contents = &self.build.contents;
        let inventory = contents.objects.get(&object).ok_or("The contents are gone.")?;
        let items: Vec<Value> = inventory
            .items
            .iter()
            .filter(|item| !item.is_folder)
            .map(|item| task_item(item, contents.running.get(&(object, item.item_id))))
            .collect();
        Ok(json!({ "object_id": object, "total": items.len(), "items": items }))
    }

    fn mcp_target(&self, arguments: &Value) -> Result<(ScriptTarget, scripts::ScriptInfo), String> {
        if self.world.rlva.has("viewscript") {
            return Err("A restriction (RLVa) on the avatar forbids opening scripts now.".into());
        }
        let target = ScriptTarget {
            object: optional_id(arguments, "object_id")?.unwrap_or_default(),
            item: required_id(arguments, "item_id")?,
        };
        if !target.object.is_nil() {
            self.mcp_object_allowed(target.object)?;
        }
        let info = self.script_info(target).ok_or(if target.object.is_nil() {
            "There is no such script in the inventory. A link is not a script: use the original."
        } else {
            "There is no such script known in that prim. Call object_contents on it first."
        })?;
        if !info.can_read {
            return Err(format!(
                "No permission to read the script {} (it needs copy and modify).",
                info.name
            ));
        }
        Ok((target, info))
    }

    fn mcp_load(&mut self, target: ScriptTarget, info: &scripts::ScriptInfo, stage: impl FnOnce(Uuid) -> Stage) -> Next {
        let request = self.mcp.issue();
        self.send(NetCommand::LoadScript {
            request,
            target,
            handle: info.handle,
            owner: info.owner,
            asset: info.asset,
        });
        Next::Enter(stage(request))
    }

    fn mcp_read(&mut self, arguments: &Value) -> Result<Next, String> {
        let (target, info) = self.mcp_target(arguments)?;
        Ok(self.mcp_load(target, &info, |request| Stage::Read { request, target }))
    }

    fn mcp_script(&self, target: ScriptTarget, source: &str) -> ToolResult {
        let info = self.script_info(target).ok_or("The script is gone.")?;
        Ok(json!({
            "item_id": target.item,
            "object_id": (!target.object.is_nil()).then_some(target.object),
            "name": info.name,
            "can_save": info.can_edit,
            "md5": md5_of(source),
            "source": source,
        }))
    }

    fn mcp_not_in_use(&self, target: ScriptTarget, name: &str) -> Result<(), String> {
        if self.script_editors.documents.iter().any(|e| e.target == target) {
            return Err(format!(
                "The script {name} is open in the viewer's editor. Ask the user to close it first, so nothing typed there is lost."
            ));
        }
        if self.mcp.pending.iter().any(|p| p.stage.writes_to() == Some(target)) {
            return Err(format!("The script {name} is already being saved."));
        }
        Ok(())
    }

    fn mcp_save(&mut self, arguments: &Value) -> Result<Next, String> {
        let source = text(arguments, "source")?.to_owned();
        check_source(&source)?;
        let expected = text(arguments, "expected_md5")?.trim().to_lowercase();
        if expected.len() != 32 {
            return Err("expected_md5 is missing: call script_read first.".into());
        }
        compile_target(arguments)?;
        let (target, info) = self.mcp_target(arguments)?;
        if !info.can_edit {
            return Err(format!("No permission to change the script {}.", info.name));
        }
        self.mcp_not_in_use(target, &info.name)?;
        Ok(self.mcp_load(target, &info, |request| Stage::Check {
            request,
            target,
            source,
            expected,
        }))
    }

    fn mcp_checked(&mut self, target: ScriptTarget, source: String, expected: &str, current: &str) -> Result<Next, String> {
        let found = md5_of(current);
        if found != expected {
            return Err(format!(
                "The script changed since it was read (its md5 is now {found}). Nothing was saved: read it again and redo the edit."
            ));
        }
        if current.contains(PREPROCESSED) {
            return Err(
                "This script was written with the viewer's preprocessor, and saving it here would break its original text. Nothing was saved: edit it in the viewer."
                    .into(),
            );
        }
        let info = self.script_info(target).ok_or("The script is gone. Nothing was saved.")?;
        self.mcp_not_in_use(target, &info.name)?;
        let folder = data_folder().ok_or("No folder for the backup. Nothing was saved.")?;
        let backup = write_backup(&folder, &info.name, target.item, "lsl", current)
            .map_err(|error| format!("The backup could not be written, so nothing was saved: {error}"))?;
        if target.object.is_nil() {
            return self.mcp_upload(target, source, Some(backup), false, None, Uuid::nil());
        }
        let request = self.mcp.issue();
        self.mcp.running.remove(&(target.object, target.item));
        self.send(NetCommand::LoadScriptExperiences {
            request,
            target,
            handle: info.handle,
        });
        self.send(NetCommand::Build(BuildCmd::GetScriptRunning {
            handle: info.handle,
            object_id: target.object,
            item_id: target.item,
        }));
        Ok(Next::Enter(Stage::Prepare {
            request,
            target,
            source,
            backup,
            experience: None,
        }))
    }

    fn mcp_upload(
        &mut self,
        target: ScriptTarget,
        source: String,
        backup: Option<String>,
        running: bool,
        compile: Option<CompileTarget>,
        experience: Uuid,
    ) -> Result<Next, String> {
        let info = self
            .script_info(target)
            .filter(|info| info.can_edit)
            .ok_or("The script can no longer be changed. Nothing was saved.")?;
        self.mcp_not_in_use(target, &info.name)?;
        let request = self.mcp.issue();
        let md5 = md5_of(&source);
        let compile = compile.unwrap_or_else(|| CompileTarget::for_item(info.flags));
        self.send(NetCommand::SaveScript {
            request,
            target,
            handle: info.handle,
            options: ScriptOptions {
                compile,
                running,
                experience,
            },
            source,
        });
        Ok(Next::Enter(Stage::Save {
            request,
            target,
            md5,
            backup,
            running,
            compile,
        }))
    }

    fn mcp_saved(&mut self, target: ScriptTarget, saved: &ScriptSaved, md5: &str, backup: Option<&str>) -> Value {
        let name = self.script_info(target).map(|info| info.name).unwrap_or_default();
        if target.object.is_nil() {
            if let Some(mut item) = self.world.inventory.items.get(&target.item).cloned() {
                item.asset_id = saved.asset;
                self.world.inventory.add_items(vec![item]);
            }
            let owner = self.world.agent_id;
            self.send(NetCommand::FetchItems {
                items: vec![target.item],
                owner,
            });
        } else if let Some(index) = self.world.objects.index_of_uuid(&target.object) {
            self.mcp_drop_menus(target.object);
            self.build.request_contents(&self.world, index, true);
            self.flush_build();
        }
        let notice = match (backup.is_some(), saved.compiled) {
            (true, true) => aurora_i18n::tr!("mcp-did-save-script", name = name.clone()),
            (true, false) => aurora_i18n::tr!("mcp-did-save-script-broken", name = name.clone()),
            (false, true) => aurora_i18n::tr!("mcp-did-create-script", name = name.clone()),
            (false, false) => aurora_i18n::tr!("mcp-did-create-script-broken", name = name.clone()),
        };
        self.mcp_notice(notice);
        json!({
            "item_id": target.item,
            "object_id": (!target.object.is_nil()).then_some(target.object),
            "name": name,
            "saved": true,
            "compiled": saved.checked.then_some(saved.compiled),
            "errors": saved.errors,
            "md5": md5,
            "backup_of_previous_source": backup,
        })
    }

    fn mcp_new_item_folder(&self, arguments: &Value, usual: i32) -> Result<Uuid, String> {
        let inventory = &self.world.inventory;
        let parent = optional_id(arguments, "folder_id")?
            .or_else(|| inventory.system_folder(usual))
            .ok_or("The usual folder was not found: give folder_id.")?;
        let folder = inventory.folders.get(&parent).ok_or("There is no such folder.")?;
        if folder.library || inventory.in_folder_type(parent, TRASH_FOLDER) {
            return Err("Nothing can be created in the Library or in the Trash.".into());
        }
        Ok(parent)
    }

    fn mcp_create(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_inventory_allowed()?;
        let name = text(arguments, "name")?.trim().to_owned();
        let description = text(arguments, "description")?.trim().to_owned();
        let source = text(arguments, "source")?.to_owned();
        if name.is_empty() {
            return Err("name is missing.".into());
        }
        check_label(&name, "name", 63)?;
        check_label(&description, "description", 127)?;
        check_source(&source)?;
        let parent = self.mcp_new_item_folder(arguments, SCRIPTS_FOLDER)?;
        let request = self.mcp.issue();
        self.send(NetCommand::CreateScriptItem {
            request,
            parent,
            name,
            description,
            source: source.clone(),
        });
        Ok(Next::Enter(Stage::Create { request, source }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_only_starts_for_who_turned_it_on() {
        assert!(!crate::settings::Settings::default().mcp.enabled);
        assert_eq!(fixed_port(None, None, false), None, "the window decides");
        assert_eq!(fixed_port(Some("0"), Some("17800"), false), Some(None));
        assert_eq!(fixed_port(None, Some("17800"), true), Some(Some(17800)));
        assert_eq!(fixed_port(None, None, true), Some(None), "a demo listens only when asked");
        assert_eq!(fixed_port(None, Some("x"), false), None);
    }

    #[test]
    fn a_backup_keeps_the_exact_source_and_stays_in_its_folder() {
        let folder = std::env::temp_dir().join(format!("frost-mcp-{}", Uuid::new_v4()));
        let source = "default { state_entry() { llSay(0, \"olá\"); } }\r\n";
        let path = write_backup(&folder, "../FROST: Holo?", Uuid::from_u128(7), "lsl", source).expect("backup");
        let path = Path::new(&path);
        assert_eq!(path.parent(), Some(folder.join("backups").as_path()));
        assert_eq!(std::fs::read_to_string(path).expect("read"), source);
        std::fs::remove_dir_all(&folder).expect("clean up");
    }

    #[test]
    fn arguments_are_checked_before_anything_is_sent() {
        assert!(required_id(&json!({}), "item_id").is_err());
        assert!(required_id(&json!({ "item_id": Uuid::nil().to_string() }), "item_id").is_err());
        assert!(optional_id(&json!({ "object_id": "abc" }), "object_id").is_err());
        assert!(text(&json!({ "query": 3 }), "query").is_err());
        assert_eq!(limit(&json!({ "limit": 9999 })), 500);
        assert_eq!(type_filter(&json!({ "type": "script" })), Ok(Some(10)));
        assert!(type_filter(&json!({ "type": "gold" })).is_err());
        assert_eq!(compile_target(&json!({ "compile_for": "mono" })), Ok(Some(CompileTarget::Mono)));
        assert_eq!(compile_target(&json!({})), Ok(None));
        let wanted = |copy, modify, transfer| wanted_rights(&json!({ "copy": copy, "modify": modify, "transfer": transfer }));
        assert_eq!(wanted(true, false, false), Ok(perm::COPY));
        assert_eq!(wanted(true, true, true), Ok(perm::UNRESTRICTED));
        assert!(wanted(false, true, false).is_err());
        assert!(wanted_rights(&json!({ "copy": true })).is_err());
        assert!(compile_target(&json!({ "compile_for": "java" })).is_err());
        assert!(check_label("a|b", "name", 63).is_err());
        assert!(check_label(&"é".repeat(32), "name", 63).is_err());
        assert!(check_source(" \n").is_err());
        assert!(check_source("default {}\0").is_err());
    }
}
