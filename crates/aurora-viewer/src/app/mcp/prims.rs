use super::*;
use crate::build::edits::FLAGS_PHANTOM;
use crate::build::geom::{euler_from_rotation, rotation_from_euler};
use aurora_net::build::TransformUpdate;
use aurora_prim::VolumeParams;
use aurora_prim::params::LL_PCODE_PATH_LINE;
use aurora_prim::te::{BLANK_TEXTURE, TextureEntry, TextureFace, pack_texture_entry};
use glam::Quat;

const SHAPES: &[&str] = &[
    "box",
    "prism",
    "pyramid",
    "tetrahedron",
    "cylinder",
    "half_cylinder",
    "cone",
    "half_cone",
    "sphere",
    "half_sphere",
    "torus",
    "tube",
    "ring",
];
const SHINY: &[&str] = &["none", "low", "medium", "high"];
const FULLBRIGHT: u8 = 0x20;
const REGION_TOP: f32 = 4096.0;
const CHILD_REACH: f32 = 64.0;
const POSITION_ERROR: f32 = 0.02;
const ROTATION_ERROR: f32 = 0.02;
const SIZE_ERROR: f32 = 0.006;
const FULL_RIGHTS: u32 =
    crate::ui::context::flags::OBJECT_MODIFY | crate::ui::context::flags::OBJECT_COPY | crate::ui::context::flags::OBJECT_TRANSFER;

#[derive(Default)]
pub(super) struct Wanted {
    position: Option<Vec3>,
    rotation: Option<Quat>,
    size: Option<Vec3>,
    shape: Option<VolumeParams>,
    phantom: Option<bool>,
}

impl Wanted {
    fn missing(&self, o: &crate::world::objects::Object) -> Vec<&'static str> {
        let mut missing = Vec::new();
        if self.position.is_some_and(|p| p.distance(o.position) > POSITION_ERROR) {
            missing.push("position");
        }
        if self.rotation.is_some_and(|r| r.angle_between(o.rotation) > ROTATION_ERROR) {
            missing.push("rotation");
        }
        if self.size.is_some_and(|s| (s - o.scale).abs().max_element() > SIZE_ERROR) {
            missing.push("size");
        }
        if self.shape.is_some_and(|s| s != o.volume) {
            missing.push("shape");
        }
        if self.phantom.is_some_and(|on| on != (o.update_flags & FLAGS_PHANTOM != 0)) {
            missing.push("phantom");
        }
        missing
    }
}

pub(super) fn numbers<const N: usize>(arguments: &Value, name: &str, least: f32, most: f32) -> Result<Option<[f32; N]>, String> {
    if arguments[name].is_null() {
        return Ok(None);
    }
    let wrong = || format!("{name} must be {N} numbers from {least} to {most}.");
    let list = arguments[name].as_array().filter(|list| list.len() == N).ok_or_else(wrong)?;
    let mut out = [0.0; N];
    for (slot, value) in out.iter_mut().zip(list) {
        *slot = value
            .as_f64()
            .map(|v| v as f32)
            .filter(|v| (least..=most).contains(v))
            .ok_or_else(wrong)?;
    }
    Ok(Some(out))
}

pub(super) fn one_number(arguments: &Value, name: &str, least: f32, most: f32) -> Result<Option<f32>, String> {
    if arguments[name].is_null() {
        return Ok(None);
    }
    number(arguments, name, 0.0, least, most).map(Some)
}

pub(super) fn switch(arguments: &Value, name: &str) -> Result<Option<bool>, String> {
    match &arguments[name] {
        Value::Null => Ok(None),
        Value::Bool(on) => Ok(Some(*on)),
        _ => Err(format!("{name} must be true or false.")),
    }
}

fn choice(arguments: &Value, name: &str, among: &[&str]) -> Result<Option<usize>, String> {
    let chosen = text(arguments, name)?;
    if chosen.is_empty() {
        return Ok(None);
    }
    among
        .iter()
        .position(|known| *known == chosen)
        .map(Some)
        .ok_or_else(|| format!("{name} must be one of: {}.", among.join(", ")))
}

fn from_degrees(angles: [f32; 3]) -> Quat {
    rotation_from_euler(Vec3::from_array(angles.map(f32::to_radians)))
}

fn to_degrees(rotation: Quat) -> [f64; 3] {
    euler_from_rotation(rotation.normalize())
        .to_array()
        .map(|angle| round(angle.to_degrees(), 100.0))
}

fn round(value: f32, steps: f64) -> f64 {
    (f64::from(value) * steps).round() / steps + 0.0
}

fn twist_turn(volume: &VolumeParams) -> f32 {
    if volume.path.curve_type == LL_PCODE_PATH_LINE {
        180.0
    } else {
        360.0
    }
}

fn new_shape(arguments: &Value, now: &VolumeParams) -> Result<Option<VolumeParams>, String> {
    let chosen = choice(arguments, "shape", SHAPES)?;
    let hollow = one_number(arguments, "hollow", 0.0, 0.95)?;
    let cut = numbers::<2>(arguments, "cut", 0.0, 1.0)?;
    let top_size = numbers::<2>(arguments, "top_size", 0.0, 2.0)?;
    let top_shear = numbers::<2>(arguments, "top_shear", -0.5, 0.5)?;
    let twist = numbers::<2>(arguments, "twist", -360.0, 360.0)?;
    if chosen.is_none() && hollow.is_none() && cut.is_none() && top_size.is_none() && top_shear.is_none() && twist.is_none() {
        return Ok(None);
    }
    if now.sculpt.is_some() {
        return Err("That prim is a mesh or a sculpt: it has no shape to change.".into());
    }
    let mut shape = chosen.map_or(*now, |index| crate::build::shapes::shapes()[index].params());
    if shape.path.curve_type != LL_PCODE_PATH_LINE && (cut.is_some() || top_size.is_some() || top_shear.is_some()) {
        return Err("cut, top_size and top_shear are only for box, prism, pyramid, tetrahedron, cylinder and cone shapes.".into());
    }
    if let Some(hollow) = hollow {
        shape.profile.hollow = hollow;
    }
    if let Some([begin, end]) = cut {
        if end - begin < 0.02 {
            return Err("cut must leave at least 0.02 of the prim.".into());
        }
        (shape.profile.begin, shape.profile.end) = (begin, end);
    }
    if let Some(size) = top_size {
        shape.path.scale = size;
    }
    if let Some(shear) = top_shear {
        shape.path.shear = shear;
    }
    if let Some(twist) = twist {
        let turn = twist_turn(&shape);
        if twist.iter().any(|degrees| degrees.abs() > turn) {
            return Err(format!("twist goes from -{turn} to {turn} degrees on that shape."));
        }
        (shape.path.twist_begin, shape.path.twist_end) = (twist[0] / turn, twist[1] / turn);
    }
    shape.constrain();
    Ok(Some(shape.to_raw().to_params()))
}

fn shape_name(volume: &VolumeParams) -> Option<&'static str> {
    if let Some(sculpt) = volume.sculpt {
        return Some(if sculpt.is_mesh() { "mesh" } else { "sculpt" });
    }
    crate::build::shapes::shapes()
        .iter()
        .position(|known| {
            let known = known.params();
            let same_curves =
                known.path.curve_type == volume.path.curve_type && known.profile.curve_type & 0x0f == volume.profile.curve_type & 0x0f;
            same_curves
                && known.path.scale == volume.path.scale
                && known.path.shear == volume.path.shear
                && known.path.end == volume.path.end
                && (known.profile.begin, known.profile.end) == (volume.profile.begin, volume.profile.end)
        })
        .and_then(|index| SHAPES.get(index).copied())
}

fn shape_value(volume: &VolumeParams) -> Value {
    let mut value = json!({ "shape": shape_name(volume).unwrap_or("custom") });
    if volume.sculpt.is_some() {
        return value;
    }
    let turn = twist_turn(volume);
    value["hollow"] = json!(round(volume.profile.hollow, 1000.0));
    value["twist"] = json!([volume.path.twist_begin, volume.path.twist_end].map(|t| round(t * turn, 10.0)));
    if volume.path.curve_type == LL_PCODE_PATH_LINE {
        value["cut"] = json!([volume.profile.begin, volume.profile.end].map(|c| round(c, 1000.0)));
        value["top_size"] = json!(volume.path.scale.map(|s| round(s, 1000.0)));
        value["top_shear"] = json!(volume.path.shear.map(|s| round(s, 1000.0)));
    }
    value
}

fn same_looks(faces: impl Iterator<Item = (usize, Value)>) -> Vec<Value> {
    let mut groups: Vec<(Vec<usize>, Value)> = Vec::new();
    for (index, look) in faces {
        match groups.iter_mut().find(|(_, known)| *known == look) {
            Some((indexes, _)) => indexes.push(index),
            None => groups.push((vec![index], look)),
        }
    }
    let row = |(indexes, mut look): (Vec<usize>, Value)| {
        look["faces"] = json!(indexes);
        look
    };
    groups.into_iter().map(row).collect()
}

fn face_value(face: &TextureFace, show_texture: bool) -> Value {
    json!({
        "color": ([face.color[0], face.color[1], face.color[2]].map(|c| round(c, 1000.0))),
        "alpha": round(face.color[3], 1000.0),
        "glow": round(face.glow, 1000.0),
        "fullbright": face.fullbright(),
        "shiny": SHINY[usize::from(face.shiny())],
        "texture_asset": show_texture.then_some(face.texture),
        "repeats": ([face.scale_s, face.scale_t].map(|v| round(v, 1000.0))),
        "offset": ([face.offset_s, face.offset_t].map(|v| round(v, 1000.0))),
        "texture_rotation": round(face.rotation.to_degrees(), 100.0),
    })
}

pub(super) fn light_value(light: &aurora_prim::extra::LightParams) -> Value {
    json!({
        "color": ([light.color[0], light.color[1], light.color[2]].map(|c| round(c, 1000.0))),
        "intensity": round(light.color[3], 1000.0),
        "radius": round(light.radius, 1000.0),
        "falloff": round(light.falloff, 1000.0),
    })
}

struct Paint {
    color: Option<[f32; 3]>,
    alpha: Option<f32>,
    glow: Option<f32>,
    fullbright: Option<bool>,
    shiny: Option<usize>,
    texture: Option<Uuid>,
    repeats: Option<[f32; 2]>,
    offset: Option<[f32; 2]>,
    rotation: Option<f32>,
}

impl Paint {
    fn new(arguments: &Value, texture: Option<Uuid>) -> Result<Self, String> {
        let paint = Self {
            color: numbers(arguments, "color", 0.0, 1.0)?,
            alpha: one_number(arguments, "alpha", 0.0, 1.0)?,
            glow: one_number(arguments, "glow", 0.0, 1.0)?,
            fullbright: switch(arguments, "fullbright")?,
            shiny: choice(arguments, "shiny", SHINY)?,
            texture,
            repeats: numbers(arguments, "repeats", -10_000.0, 10_000.0)?,
            offset: numbers(arguments, "offset", -1.0, 1.0)?,
            rotation: one_number(arguments, "texture_rotation", -360.0, 360.0)?,
        };
        let given = [
            paint.color.is_some(),
            paint.alpha.is_some(),
            paint.glow.is_some(),
            paint.fullbright.is_some(),
            paint.shiny.is_some(),
            paint.texture.is_some(),
            paint.repeats.is_some(),
            paint.offset.is_some(),
            paint.rotation.is_some(),
        ];
        if !given.contains(&true) {
            return Err("Nothing to change was given.".into());
        }
        Ok(paint)
    }

    fn apply(&self, face: &mut TextureFace) {
        if let Some([r, g, b]) = self.color {
            face.color = [r, g, b, face.color[3]];
        }
        if let Some(alpha) = self.alpha {
            face.color[3] = alpha;
        }
        if let Some(glow) = self.glow {
            face.glow = glow;
        }
        if let Some(on) = self.fullbright {
            face.bump_shiny_fullbright = face.bump_shiny_fullbright & !FULLBRIGHT | if on { FULLBRIGHT } else { 0 };
        }
        if let Some(shiny) = self.shiny {
            face.bump_shiny_fullbright = face.bump_shiny_fullbright & 0x3f | (shiny as u8) << 6;
        }
        if let Some(texture) = self.texture {
            face.texture = texture;
        }
        if let Some([s, t]) = self.repeats {
            (face.scale_s, face.scale_t) = (s, t);
        }
        if let Some([s, t]) = self.offset {
            (face.offset_s, face.offset_t) = (s, t);
        }
        if let Some(degrees) = self.rotation {
            face.rotation = degrees.to_radians();
        }
    }
}

pub(super) fn chosen_faces(arguments: &Value, count: usize) -> Result<Vec<usize>, String> {
    if arguments["faces"].is_null() {
        return Ok((0..count).collect());
    }
    let wrong = || format!("faces must be a list of face numbers from 0 to {}.", count - 1);
    let list = arguments["faces"].as_array().filter(|list| !list.is_empty()).ok_or_else(wrong)?;
    let mut faces = list
        .iter()
        .map(|value| value.as_u64().map(|v| v as usize).filter(|v| *v < count).ok_or_else(wrong))
        .collect::<Result<Vec<_>, _>>()?;
    faces.sort_unstable();
    faces.dedup();
    Ok(faces)
}

impl App {
    fn mcp_prim(&self, index: usize) -> Result<Value, String> {
        let o = self.world.objects.get(index).ok_or("The object is gone.")?;
        let root = self.world.objects.get(crate::build::root_of(&self.world, index)).unwrap_or(o);
        let child = root.full_id != o.full_id;
        let full = root.update_flags & FULL_RIGHTS == FULL_RIGHTS;
        let count = self.build.num_faces(&self.world, index);
        let faces: Vec<Value> =
            o.te.as_deref()
                .map(|te| same_looks((0..count).map(|face| (face, face_value(te.face(face), full)))))
                .unwrap_or_default();
        let pbr: Vec<u8> = o.extra.render_materials.iter().map(|(face, _)| *face).collect();
        let mut value = json!({
            "object_id": o.full_id,
            "root_id": root.full_id,
            "position": o.position.to_array().map(|v| round(v, 10_000.0)),
            "position_is": if child { "relative to the root" } else if o.is_attachment() { "relative to the attachment point" } else { "in the region" },
            "rotation": to_degrees(o.rotation),
            "size": o.scale.to_array().map(|v| round(v, 10_000.0)),
            "phantom": root.update_flags & FLAGS_PHANTOM != 0,
            "faces": faces,
            "pbr_faces": pbr,
            "light": o.extra.light.as_ref().map(light_value),
        });
        if let (Some(value), Value::Object(shape)) = (value.as_object_mut(), shape_value(&o.volume)) {
            value.extend(shape);
        }
        Ok(value)
    }

    pub(super) fn mcp_face_texture(&self, index: usize, face: usize) -> Result<Uuid, String> {
        let o = self.world.objects.get(index).ok_or("The object is gone.")?;
        let root = self.world.objects.get(crate::build::root_of(&self.world, index)).unwrap_or(o);
        if root.update_flags & FULL_RIGHTS != FULL_RIGHTS {
            return Err("The texture of an object without full permissions is not shown.".into());
        }
        let entry = o.te.as_deref().ok_or("The viewer does not know that prim's faces yet.")?;
        Ok(entry.face(face).texture)
    }

    pub(super) fn mcp_get(&mut self, arguments: &Value) -> ToolResult {
        let index = self.mcp_object_allowed(required_id(arguments, "object_id")?)?;
        self.mcp_prim(index)
    }

    pub(super) fn mcp_changeable(&self, object: Uuid) -> Result<usize, String> {
        let index = self.mcp_editable(object)?;
        if !self.world.rlva_can_edit(index) {
            return Err("A restriction (RLVa) forbids editing that object now.".into());
        }
        let busy =
            |p: &Pending| matches!(&p.stage, Stage::Edit { object: other, .. } | Stage::Paint { object: other, .. } if *other == object);
        if self.mcp.pending.iter().any(busy) {
            return Err("Another change to that prim is still being confirmed: wait for it.".into());
        }
        Ok(index)
    }

    pub(super) fn mcp_edit(&mut self, arguments: &Value) -> Result<Next, String> {
        let object = required_id(arguments, "object_id")?;
        let index = self.mcp_changeable(object)?;
        let before = self.mcp_prim(index)?;
        let o = self.world.objects.get(index).ok_or("The object is gone.")?;
        let (handle, local_id) = (o.key.region, o.key.local_id);
        let is_root = crate::build::root_of(&self.world, index) == index;
        let limits = self.world.prim_limits();
        let wanted = Wanted {
            position: if is_root && !o.is_attachment() {
                let place = numbers::<3>(arguments, "position", 0.0, REGION_TOP)?;
                if place.is_some_and(|[x, y, _]| x > 256.0 || y > 256.0) {
                    return Err("position must stay inside the region: x and y from 0 to 256.".into());
                }
                place
            } else {
                let reach = if is_root { crate::build::MAX_ATTACHMENT_DIST } else { CHILD_REACH };
                numbers::<3>(arguments, "position", -reach, reach)?
            }
            .map(Vec3::from_array),
            rotation: numbers::<3>(arguments, "rotation", -360.0, 360.0)?.map(from_degrees),
            size: numbers::<3>(arguments, "size", limits.min, limits.max)?.map(Vec3::from_array),
            shape: new_shape(arguments, &o.volume)?,
            phantom: switch(arguments, "phantom")?,
        };
        if wanted.phantom.is_some() && !is_root {
            return Err("phantom belongs to the whole object: give its root prim.".into());
        }
        if wanted.position.or(wanted.size).is_none() && wanted.rotation.is_none() && wanted.shape.is_none() && wanted.phantom.is_none() {
            return Err("Nothing to change was given.".into());
        }
        let flags = o.update_flags;
        let place = o.position;
        if let Some(shape) = wanted.shape {
            self.send(NetCommand::Build(BuildCmd::SetShape {
                handle,
                local_ids: vec![local_id],
                shape: shape.to_raw(),
            }));
        }
        let change = |position, rotation, scale, linked, uniform| TransformUpdate {
            local_id,
            position,
            rotation,
            scale,
            linked,
            uniform,
        };
        if wanted.size.is_some() {
            let keep_place = (!is_root && wanted.position.is_none()).then_some(place);
            self.send(NetCommand::Build(BuildCmd::Transform {
                handle,
                updates: vec![change(keep_place, None, wanted.size, false, false)],
            }));
        }
        if wanted.position.is_some() || wanted.rotation.is_some() {
            self.send(NetCommand::Build(BuildCmd::Transform {
                handle,
                updates: vec![change(wanted.position, wanted.rotation, None, is_root, false)],
            }));
        }
        if let Some(phantom) = wanted.phantom {
            self.send(NetCommand::Build(BuildCmd::SetFlags {
                handle,
                local_id,
                physics: flags & crate::build::edits::FLAGS_USE_PHYSICS != 0,
                temporary: flags & crate::build::edits::FLAGS_TEMPORARY_ON_REZ != 0,
                phantom,
            }));
        }
        Ok(Next::Enter(Stage::Edit {
            object,
            wanted: Box::new(wanted),
            before,
        }))
    }

    pub(super) fn mcp_edited(&self, object: Uuid, wanted: Box<Wanted>, before: Value, late: bool) -> Next {
        let Some(index) = self.world.objects.index_of_uuid(&object) else {
            return Next::Done(Err("The object left the view while it was being changed.".into()));
        };
        let missing = self.world.objects.get(index).map(|o| wanted.missing(o)).unwrap_or_default();
        if !missing.is_empty() && !late {
            return Next::Wait(Stage::Edit { object, wanted, before });
        }
        let now = match self.mcp_prim(index) {
            Ok(now) => now,
            Err(reason) => return Next::Done(Err(reason)),
        };
        if missing.is_empty() {
            return Next::Done(Ok(json!({ "before": before, "now": now })));
        }
        Next::Done(Err(format!(
            "The region did not confirm: {}. The prim is now: {now}. Before: {before}",
            missing.join(", ")
        )))
    }

    fn mcp_texture(&self, arguments: &Value) -> Result<Option<Uuid>, String> {
        match text(arguments, "texture")? {
            "" => Ok(None),
            "blank" => Ok(Some(BLANK_TEXTURE)),
            id => {
                self.mcp_inventory_allowed()?;
                let id = Uuid::parse_str(id).map_err(|_| "texture must be blank or the item_id of a texture in the inventory.")?;
                let inventory = &self.world.inventory;
                let item = inventory
                    .items
                    .get(&id)
                    .filter(|item| item.asset_type == 0)
                    .ok_or("There is no such texture in the inventory.")?;
                if item.asset_id.is_nil() {
                    return Err(format!("The viewer does not know the image of {} yet.", item.name));
                }
                if rules::held(inventory, item) & perm::COPY == 0 {
                    return Err(format!("{} is no-copy: use it in the viewer.", item.name));
                }
                Ok(Some(item.asset_id))
            }
        }
    }

    pub(super) fn mcp_paint(&mut self, arguments: &Value) -> Result<Next, String> {
        let object = required_id(arguments, "object_id")?;
        let index = self.mcp_changeable(object)?;
        let paint = Paint::new(arguments, self.mcp_texture(arguments)?)?;
        let count = self.build.num_faces(&self.world, index);
        let faces = chosen_faces(arguments, count)?;
        let before = self.mcp_prim(index)?;
        let o = self.world.objects.get(index).ok_or("The object is gone.")?;
        let mut entry = o.te.as_deref().cloned().ok_or("The viewer does not know that prim's faces yet.")?;
        for face in &faces {
            paint.apply(entry.faces.get_mut(*face).ok_or("That face does not exist.")?);
        }
        let texture_entry = pack_texture_entry(&entry, count);
        let sent = aurora_prim::te::parse_texture_entry(&texture_entry).ok_or("The new faces could not be written.")?;
        let wanted = faces.into_iter().map(|face| (face, *sent.face(face))).collect();
        let command = BuildCmd::SetTextures {
            handle: o.key.region,
            local_id: o.key.local_id,
            media_url: o.media_url.clone(),
            texture_entry,
        };
        self.send(NetCommand::Build(command));
        Ok(Next::Enter(Stage::Paint { object, wanted, before }))
    }

    pub(super) fn mcp_painted(&self, object: Uuid, wanted: Vec<(usize, TextureFace)>, before: Value) -> Next {
        let Some(index) = self.world.objects.index_of_uuid(&object) else {
            return Next::Done(Err("The object left the view while it was being changed.".into()));
        };
        let same = |entry: &TextureEntry| wanted.iter().all(|(face, look)| entry.face(*face) == look);
        if !self.world.objects.get(index).and_then(|o| o.te.as_deref()).is_some_and(same) {
            return Next::Wait(Stage::Paint { object, wanted, before });
        }
        Next::Done(
            self.mcp_prim(index)
                .map(|now| json!({ "before_faces": before["faces"], "now_faces": now["faces"], "pbr_faces": now["pbr_faces"] })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_with_the_same_look_share_one_row() {
        let rows = same_looks([(0, json!({ "glow": 0 })), (1, json!({ "glow": 1 })), (2, json!({ "glow": 0 }))].into_iter());
        assert_eq!(
            rows,
            vec![json!({ "glow": 0, "faces": [0, 2] }), json!({ "glow": 1, "faces": [1] })]
        );
    }

    #[test]
    fn degrees_turn_like_lsl() {
        let read_in_world = Quat::from_euler(glam::EulerRot::ZYX, 30_f32.to_radians(), 20_f32.to_radians(), 10_f32.to_radians());
        assert_eq!(to_degrees(read_in_world), [-1.12, 22.24, 28.45]);
        assert_eq!(to_degrees(from_degrees([0.0, 90.0, 0.0])), [0.0, 90.0, 0.0]);
        assert_eq!(to_degrees(from_degrees([10.0, 20.0, 30.0])), [10.0, 20.0, 30.0]);
    }

    #[test]
    fn numbers_are_complete_and_in_range() {
        assert_eq!(numbers::<3>(&json!({}), "size", 0.0, 1.0), Ok(None));
        assert_eq!(numbers::<2>(&json!({ "a": [0, 0.5] }), "a", 0.0, 1.0), Ok(Some([0.0, 0.5])));
        for bad in [json!([1]), json!([0, 2]), json!("1,1"), json!([0, null])] {
            assert!(numbers::<2>(&json!({ "a": bad }), "a", 0.0, 1.0).is_err());
        }
    }

    #[test]
    fn every_shape_is_recognized_by_its_name() {
        let plain = crate::build::shapes::shapes()[0].params();
        for name in SHAPES {
            let made = new_shape(&json!({ "shape": name }), &plain).expect("shape").expect("shape");
            assert_eq!(shape_name(&made), Some(*name));
            let hollow = new_shape(&json!({ "hollow": 0.5 }), &made).expect("shape").expect("shape");
            assert_eq!(hollow.path, made.path);
            assert!((hollow.profile.hollow - 0.5).abs() < 1e-4);
        }
        assert!(new_shape(&json!({ "shape": "sphere", "cut": [0, 0.5] }), &plain).is_err());
        assert!(new_shape(&json!({ "cut": [0.5, 0.5] }), &plain).is_err());
        assert_eq!(new_shape(&json!({}), &plain), Ok(None));
    }

    #[test]
    fn paint_only_touches_what_was_given() {
        let mut face = TextureFace {
            bump_shiny_fullbright: 0xc5,
            glow: 0.2,
            ..TextureFace::default()
        };
        let paint = Paint::new(&json!({ "color": [1, 0, 0], "fullbright": true, "shiny": "low" }), None).expect("paint");
        paint.apply(&mut face);
        assert_eq!(face.color, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(face.bump_shiny_fullbright, 0x65);
        assert_eq!(face.glow, 0.2);
        assert!(Paint::new(&json!({}), None).is_err());
        assert_eq!(chosen_faces(&json!({ "faces": [2, 0, 2] }), 6), Ok(vec![0, 2]));
        assert!(chosen_faces(&json!({ "faces": [6] }), 6).is_err());
    }
}
