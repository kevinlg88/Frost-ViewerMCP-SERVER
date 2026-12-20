use super::*;
use crate::build::edits::LIGHT_DEFAULT;
use crate::imports::{Choice, Imports};
use crate::text_validation::{Policy, require};
use aurora_assets::{import_sound, import_texture};
use aurora_net::inventory::upload::{Kind, Permissions, Request};
use aurora_prim::extra::{LightParams, PARAMS_LIGHT, pack_light};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

const FIRST_TAG: u64 = 1 << 62;
const MATERIAL: i32 = 57;
const MOST_BYTES: u64 = 64 * 1024 * 1024;
const PICTURES: &[&str] = &["png", "jpg", "jpeg", "tga", "bmp", "webp"];
const MESHES: &[&str] = &["dae", "gltf", "glb"];
const SOUNDS: &[&str] = &["wav"];
const ANIMATIONS: &[&str] = &["anim"];
/// Second Life refuses sound assets longer than this.
const SOUND_SECONDS: u32 = 30;

pub(super) enum Shape {
    Picture(u32, u32),
    Sound(f32),
    Animation(f32),
}

type Encoded = Result<(Vec<u8>, Shape), String>;

pub(super) struct Draft {
    kind: Kind,
    folder: Uuid,
    name: String,
    description: String,
}

pub(super) enum Step {
    Light { object: Uuid, wanted: Option<LightParams> },
    Material { object: Uuid, wanted: Vec<(u8, Uuid)>, tag: u64 },
    Encode { draft: Draft, answer: Receiver<Encoded> },
    Upload { request: Uuid },
}

impl Step {
    pub(super) fn limit(&self) -> Duration {
        match self {
            Step::Encode { .. } | Step::Upload { .. } => Duration::from_secs(40),
            _ => ADD_DEADLINE,
        }
    }

    pub(super) fn late(&self) -> &'static str {
        match self {
            Step::Light { .. } => "The region did not confirm the light. Check it with object_get before retrying.",
            Step::Material { .. } => "The region did not confirm the material. Check it with object_get before retrying.",
            Step::Encode { .. } => "The file took too long to prepare. Nothing was uploaded.",
            Step::Upload { .. } => "The upload was not confirmed in time. It may have been charged: search the inventory before retrying.",
        }
    }
}

fn same_light(a: &LightParams, b: &LightParams) -> bool {
    let close = |a: f32, b: f32| (a - b).abs() < 0.01;
    a.color.iter().zip(b.color).all(|(a, b)| close(*a, b)) && close(a.radius, b.radius) && close(a.falloff, b.falloff)
}

fn new_light(arguments: &Value, now: Option<LightParams>) -> Result<Option<LightParams>, String> {
    if prims::switch(arguments, "on")? == Some(false) {
        return Ok(None);
    }
    let mut light = now.unwrap_or(LIGHT_DEFAULT);
    if let Some([r, g, b]) = prims::numbers(arguments, "color", 0.0, 1.0)? {
        light.color = [r, g, b, light.color[3]];
    }
    light.color[3] = number(arguments, "intensity", light.color[3], 0.0, 1.0)?;
    light.radius = number(arguments, "radius", light.radius, 0.1, 20.0)?;
    light.falloff = number(arguments, "falloff", light.falloff, 0.01, 2.0)?;
    Ok(Some(light))
}

fn local_file(arguments: &Value, kinds: &[&str]) -> Result<PathBuf, String> {
    let path = PathBuf::from(text(arguments, "path")?);
    let kind = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    if !path.is_absolute() || !kinds.contains(&kind.as_str()) {
        return Err(format!(
            "path must be the full path of a file of these types: {}.",
            kinds.join(", ")
        ));
    }
    let size = std::fs::metadata(&path)
        .map_err(|error| format!("The file cannot be read: {error}"))?
        .len();
    if size > MOST_BYTES {
        return Err("The file is too large.".into());
    }
    Ok(path)
}

fn encode(path: &Path, options: import_texture::Options) -> Encoded {
    let bytes = std::fs::read(path).map_err(|error| format!("The file cannot be read: {error}"))?;
    let picture = import_texture::decode(&bytes).map_err(|error| format!("The picture cannot be read: {error}"))?;
    let ready = import_texture::prepare(&picture, options).map_err(|error| error.to_string())?;
    let data = import_texture::encode(&ready, options).map_err(|error| error.to_string())?;
    Ok((data, Shape::Picture(ready.width, ready.height)))
}

fn encode_sound(path: &Path) -> Encoded {
    let bytes = std::fs::read(path).map_err(|error| format!("The file cannot be read: {error}"))?;
    let sound = import_sound::decode_wav(&bytes, SOUND_SECONDS).map_err(|error| format!("The sound cannot be read: {error}"))?;
    if sound.duration() > SOUND_SECONDS as f32 {
        return Err(format!("The sound lasts {:.1} s; Second Life takes at most {SOUND_SECONDS} s.", sound.duration()));
    }
    let data = sound.encode().map_err(|error| error.to_string())?;
    Ok((data, Shape::Sound(sound.duration())))
}

fn encode_animation(path: &Path) -> Encoded {
    let bytes = std::fs::read(path).map_err(|error| format!("The file cannot be read: {error}"))?;
    let (animation, data) =
        aurora_assets::prepare_animation_upload(&bytes).map_err(|error| format!("Second Life would refuse this animation: {error}"))?;
    Ok((data, Shape::Animation(animation.duration)))
}

impl App {
    pub(super) fn mcp_cap_event(&mut self, tag: u64, result: &Result<aurora_llsd::Llsd, String>) -> bool {
        if tag < FIRST_TAG {
            return false;
        }
        if let Err(reason) = result {
            self.mcp.cap_errors.insert(tag, reason.clone());
        }
        true
    }

    pub(super) fn mcp_light(&mut self, arguments: &Value) -> Result<Next, String> {
        let object = required_id(arguments, "object_id")?;
        let index = self.mcp_changeable(object)?;
        let now = self.world.objects.get(index).and_then(|o| o.extra.light);
        let wanted = new_light(arguments, now)?;
        let (handle, local_id) = self.mcp_place(index)?;
        self.send(NetCommand::Build(BuildCmd::SetExtraParam {
            handle,
            local_id,
            param_type: PARAMS_LIGHT,
            in_use: wanted.is_some(),
            data: pack_light(&wanted.or(now).unwrap_or(LIGHT_DEFAULT)),
        }));
        Ok(Next::Enter(Stage::Finish(Step::Light { object, wanted })))
    }

    pub(super) fn mcp_material(&mut self, arguments: &Value) -> Result<Next, String> {
        let object = required_id(arguments, "object_id")?;
        let index = self.mcp_changeable(object)?;
        let asset = match text(arguments, "material")? {
            "" => return Err("material is missing: the item_id of a material, or none.".into()),
            "none" => Uuid::nil(),
            id => {
                self.mcp_inventory_allowed()?;
                let id = Uuid::parse_str(id).map_err(|_| "material must be none or the item_id of a material in the inventory.")?;
                let inventory = &self.world.inventory;
                let item = inventory.items.get(&id).filter(|item| item.asset_type == MATERIAL);
                let item = item.ok_or("There is no such material in the inventory.")?;
                if item.asset_id.is_nil() {
                    return Err(format!("The viewer does not know the material {} yet.", item.name));
                }
                if rules::held(inventory, item) & perm::COPY == 0 {
                    return Err(format!("{} is no-copy: use it in the viewer.", item.name));
                }
                item.asset_id
            }
        };
        let faces = prims::chosen_faces(arguments, self.build.num_faces(&self.world, index))?;
        let wanted: Vec<(u8, Uuid)> = faces.into_iter().map(|face| (face as u8, asset)).collect();
        let body = wanted
            .iter()
            .map(|(face, asset)| {
                aurora_llsd::llsd_map! {
                    "object_id" => object,
                    "side" => i32::from(*face),
                    "gltf_json" => "",
                    "asset_id" => *asset
                }
            })
            .collect();
        let (handle, _) = self.mcp_place(index)?;
        self.mcp.next_tag += 1;
        let tag = FIRST_TAG + self.mcp.next_tag;
        self.send(NetCommand::Build(BuildCmd::Cap {
            handle,
            cap: "ModifyMaterialParams".into(),
            put: false,
            body: aurora_llsd::Llsd::Array(body),
            tag,
        }));
        Ok(Next::Enter(Stage::Finish(Step::Material { object, wanted, tag })))
    }

    pub(super) fn mcp_texture_upload(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_inventory_allowed()?;
        let path = local_file(arguments, PICTURES)?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("texture").to_owned();
        let name = Some(text(arguments, "name")?.trim())
            .filter(|n| !n.is_empty())
            .map_or(stem, str::to_owned);
        let description = text(arguments, "description")?.trim().to_owned();
        check_label(&name, "name", 63)?;
        check_label(&description, "description", 127)?;
        require(Policy::PrintableNoPipe, &name)?;
        require(Policy::PrintableNoPipe, &description)?;
        let folder = if arguments["folder_id"].is_null() {
            Imports::default_folder(&self.world, &self.settings.inventory, Kind::Texture)
        } else {
            self.mcp_new_item_folder(arguments, 0)?
        };
        let options = self.settings.imports.texture();
        let (reply, answer) = sync_channel(1);
        std::thread::spawn(move || {
            let _ = reply.send(encode(&path, options));
        });
        let draft = Draft { kind: Kind::Texture, folder, name, description };
        Ok(Next::Enter(Stage::Finish(Step::Encode { draft, answer })))
    }

    pub(super) fn mcp_sound_upload(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_inventory_allowed()?;
        let path = local_file(arguments, SOUNDS)?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("sound").to_owned();
        let name = Some(text(arguments, "name")?.trim())
            .filter(|n| !n.is_empty())
            .map_or(stem, str::to_owned);
        let description = text(arguments, "description")?.trim().to_owned();
        check_label(&name, "name", 63)?;
        check_label(&description, "description", 127)?;
        require(Policy::PrintableNoPipe, &name)?;
        require(Policy::PrintableNoPipe, &description)?;
        let folder = if arguments["folder_id"].is_null() {
            Imports::default_folder(&self.world, &self.settings.inventory, Kind::Sound)
        } else {
            self.mcp_new_item_folder(arguments, 0)?
        };
        let (reply, answer) = sync_channel(1);
        std::thread::spawn(move || {
            let _ = reply.send(encode_sound(&path));
        });
        let draft = Draft { kind: Kind::Sound, folder, name, description };
        Ok(Next::Enter(Stage::Finish(Step::Encode { draft, answer })))
    }

    pub(super) fn mcp_animation_upload(&mut self, arguments: &Value) -> Result<Next, String> {
        self.mcp_inventory_allowed()?;
        let path = local_file(arguments, ANIMATIONS)?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("animation").to_owned();
        let name = Some(text(arguments, "name")?.trim())
            .filter(|n| !n.is_empty())
            .map_or(stem, str::to_owned);
        let description = text(arguments, "description")?.trim().to_owned();
        check_label(&name, "name", 63)?;
        check_label(&description, "description", 127)?;
        require(Policy::PrintableNoPipe, &name)?;
        require(Policy::PrintableNoPipe, &description)?;
        let folder = if arguments["folder_id"].is_null() {
            Imports::default_folder(&self.world, &self.settings.inventory, Kind::Animation)
        } else {
            self.mcp_new_item_folder(arguments, 0)?
        };
        let (reply, answer) = sync_channel(1);
        std::thread::spawn(move || {
            let _ = reply.send(encode_animation(&path));
        });
        let draft = Draft { kind: Kind::Animation, folder, name, description };
        Ok(Next::Enter(Stage::Finish(Step::Encode { draft, answer })))
    }

    fn mcp_ask_upload(&self, draft: Draft, data: Vec<u8>, shape: Shape) -> Result<Next, String> {
        let size = match shape {
            Shape::Picture(width, height) => (width, height),
            Shape::Sound(_) | Shape::Animation(_) => (0, 0),
        };
        let cost = self.photo_prices().cost(draft.kind, size);
        let cost = cost.ok_or("The upload price is not known yet. Nothing was uploaded.")?;
        if self.world.balance.is_some_and(|balance| balance < cost) {
            return Err(format!("The balance does not cover the L${cost} of the upload."));
        }
        let permissions: Permissions = self.settings.imports.permissions();
        let what = match shape {
            Shape::Picture(width, height) => aurora_i18n::tr!("mcp-line-texture", name = format!("{} ({width} x {height})", draft.name)),
            Shape::Sound(seconds) => aurora_i18n::tr!("mcp-line-sound", name = draft.name.clone(), seconds = format!("{seconds:.1}")),
            Shape::Animation(seconds) => {
                aurora_i18n::tr!("mcp-line-animation", name = draft.name.clone(), seconds = format!("{seconds:.1}"))
            }
        };
        let lines = vec![
            what,
            aurora_i18n::tr!("mcp-line-cost", cost = cost.to_string()),
            aurora_i18n::tr!("mcp-line-next-owner", rights = rights_text(permissions.next_owner)),
        ];
        let title = match draft.kind {
            Kind::Sound => aurora_i18n::tr!("mcp-ask-upload-sound"),
            Kind::Animation => aurora_i18n::tr!("mcp-ask-upload-animation"),
            _ => aurora_i18n::tr!("mcp-ask-upload"),
        };
        let upload = Request {
            kind: draft.kind,
            folder: draft.folder,
            name: draft.name,
            description: draft.description,
            permissions,
            expected_cost: cost,
            data,
        };
        Ok(Next::Enter(Stage::Ask {
            id: Uuid::new_v4(),
            action: Action::Upload(Box::new(upload)),
            title: title.into(),
            lines,
        }))
    }

    pub(super) fn mcp_do_upload(&mut self, upload: Request) -> Next {
        let request = self.mcp.issue();
        self.send(NetCommand::UploadAsset { request, upload });
        Next::Enter(Stage::Finish(Step::Upload { request }))
    }

    pub(super) fn mcp_mesh_upload(&mut self, arguments: &Value) -> ToolResult {
        let path = local_file(arguments, MESHES)?;
        if !self.imports.open_path(path, Choice::Mesh, &self.scene.jobs, &self.egui_ctx) {
            return Err("The viewer's import window is busy: wait for it.".into());
        }
        Ok(json!({
            "opened": true,
            "next": "The model is in the viewer's import window. The user checks it there, calculates the price in L$ and presses upload. Then look for the new item with inventory_search.",
        }))
    }

    pub(super) fn mcp_finish_step(&mut self, step: Step) -> Next {
        match step {
            Step::Light { object, wanted } => {
                let index = self.world.objects.index_of_uuid(&object);
                let now = index.and_then(|index| self.world.objects.get(index)).map(|o| o.extra.light);
                let met = match (&now, &wanted) {
                    (Some(None), None) => true,
                    (Some(Some(now)), Some(wanted)) => same_light(now, wanted),
                    _ => false,
                };
                if !met {
                    return Next::Wait(Stage::Finish(Step::Light { object, wanted }));
                }
                Next::Done(Ok(json!({ "object_id": object, "light": wanted.as_ref().map(prims::light_value) })))
            }
            Step::Material { object, wanted, tag } => {
                if let Some(reason) = self.mcp.cap_errors.remove(&tag) {
                    return Next::Done(Err(format!("The region refused the material: {reason}")));
                }
                let index = self.world.objects.index_of_uuid(&object);
                let Some(o) = index.and_then(|index| self.world.objects.get(index)) else {
                    return Next::Done(Err("The object left the view while it was being changed.".into()));
                };
                let shown = |face: u8| {
                    let known = o.extra.render_materials.iter().find(|(f, _)| *f == face);
                    known.map_or(Uuid::nil(), |(_, id)| *id)
                };
                if !wanted.iter().all(|(face, asset)| shown(*face) == *asset) {
                    return Next::Wait(Stage::Finish(Step::Material { object, wanted, tag }));
                }
                let pbr: Vec<u8> = o.extra.render_materials.iter().map(|(face, _)| *face).collect();
                Next::Done(Ok(json!({ "object_id": object, "pbr_faces": pbr })))
            }
            Step::Encode { draft, answer } => match answer.try_recv() {
                Err(TryRecvError::Empty) => Next::Wait(Stage::Finish(Step::Encode { draft, answer })),
                Err(TryRecvError::Disconnected) => Next::Done(Err("The file could not be prepared.".into())),
                Ok(Err(reason)) => Next::Done(Err(reason)),
                Ok(Ok((data, shape))) => self
                    .mcp_ask_upload(draft, data, shape)
                    .unwrap_or_else(|reason| Next::Done(Err(reason))),
            },
            Step::Upload { request } => match self.mcp.answers.remove(&request) {
                Some(Answer::Uploaded(result)) => {
                    self.send(NetCommand::RequestBalance);
                    Next::Done(match *result {
                        Ok(receipt) => {
                            let row = self.mcp_item(&receipt.item);
                            self.mcp_notice(aurora_i18n::tr!(
                                "mcp-did-upload",
                                name = receipt.item.name.clone(),
                                cost = receipt.cost.to_string()
                            ));
                            self.world.inventory.add_items(vec![receipt.item]);
                            Ok(json!({ "paid": receipt.cost, "item": row }))
                        }
                        Err(reason) => Err(format!("The upload failed: {reason}")),
                    })
                }
                _ => Next::Wait(Stage::Finish(Step::Upload { request })),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_keeps_what_was_left_out() {
        assert_eq!(new_light(&json!({ "on": false }), Some(LIGHT_DEFAULT)), Ok(None));
        let dim = new_light(&json!({ "intensity": 0.5, "color": [1, 0, 0] }), None);
        let dim = dim.expect("light").expect("on");
        assert_eq!(dim.color, [1.0, 0.0, 0.0, 0.5]);
        assert!(same_light(&LightParams { radius: 10.0, ..dim }, &dim));
        assert!(!same_light(&LightParams { radius: 5.0, ..dim }, &dim));
        assert!(new_light(&json!({ "radius": 50 }), None).is_err());
    }

    #[test]
    fn only_a_full_path_of_a_known_type_is_read() {
        for path in ["photo.png", "C:/secret.txt", "", "C:/none/missing.png"] {
            assert!(local_file(&json!({ "path": path }), PICTURES).is_err(), "{path}");
        }
        for path in ["C:/sound.mp3", "C:/none/missing.wav"] {
            assert!(local_file(&json!({ "path": path }), SOUNDS).is_err(), "{path}");
        }
        for path in ["C:/pose.bvh", "pose.anim", "C:/none/missing.anim"] {
            assert!(local_file(&json!({ "path": path }), ANIMATIONS).is_err(), "{path}");
        }
    }
}
