use serde_json::{Value, json};

pub const STATUS: &str = "viewer_status";
pub const CLOSE: &str = "viewer_close";
pub const INVENTORY_SEARCH: &str = "inventory_search";
pub const INVENTORY_LIST: &str = "inventory_list";
pub const OBJECT_LIST: &str = "object_list";
pub const OBJECT_CONTENTS: &str = "object_contents";
pub const OBJECT_CREATE: &str = "object_create";
pub const OBJECT_ADD_ITEM: &str = "object_add_item";
pub const OBJECT_REMOVE_ITEM: &str = "object_remove_item";
pub const OBJECT_GET: &str = "object_get";
pub const OBJECT_EDIT: &str = "object_edit";
pub const OBJECT_PAINT: &str = "object_paint";
pub const OBJECT_TAKE_COPY: &str = "object_take_copy";
pub const MARKETPLACE_LISTINGS: &str = "marketplace_listings";
pub const MARKETPLACE_PACKAGE: &str = "marketplace_package";
pub const MARKETPLACE_CREATE: &str = "marketplace_create";
pub const MARKETPLACE_UPDATE: &str = "marketplace_update";
pub const OBJECT_LINK: &str = "object_link";
pub const OBJECT_UNLINK: &str = "object_unlink";
pub const OBJECT_SET_SALE: &str = "object_set_sale";
pub const TRASH: &str = "trash";
pub const FOLDER_CREATE: &str = "folder_create";
pub const INVENTORY_MOVE: &str = "inventory_move";
pub const INVENTORY_COPY: &str = "inventory_copy";
pub const TEXTURE_VIEW: &str = "texture_view";
pub const SCRIPT_SAY: &str = "script_say";
pub const OFFER_ACCEPT: &str = "offer_accept";
pub const SCRIPT_MESSAGES: &str = "script_messages";
pub const OBJECT_TOUCH: &str = "object_touch";
pub const SCRIPT_MENU_ANSWER: &str = "script_menu_answer";
pub const SCRIPT_CONTROL: &str = "script_control";
pub const SCENE_PHOTO: &str = "scene_photo";
pub const LIVEMESH_STATUS: &str = "livemesh_status";
pub const LIVEMESH_PREVIEW: &str = "livemesh_preview";
pub const LIVEMESH_PLACE: &str = "livemesh_place";
pub const ANIMATION_PREVIEW: &str = "animation_preview";
pub const OBJECT_REZ: &str = "object_rez";
pub const OBJECT_DUPLICATE: &str = "object_duplicate";
pub const AVATAR_WEAR: &str = "avatar_wear";
pub const AVATAR_TAKE_OFF: &str = "avatar_take_off";
pub const NOTECARD_READ: &str = "notecard_read";
pub const NOTECARD_SAVE: &str = "notecard_save";
pub const NOTECARD_CREATE: &str = "notecard_create";
pub const GESTURE_CREATE: &str = "gesture_create";
pub const PROFILE_GET: &str = "profile_get";
pub const PROFILE_EDIT: &str = "profile_edit";
pub const PICK_SAVE: &str = "pick_save";
pub const PICK_DELETE: &str = "pick_delete";
pub const OBJECT_LIGHT: &str = "object_light";
pub const OBJECT_MATERIAL: &str = "object_material";
pub const TEXTURE_UPLOAD: &str = "texture_upload";
pub const SOUND_UPLOAD: &str = "sound_upload";
pub const ANIMATION_UPLOAD: &str = "animation_upload";
pub const MESH_UPLOAD: &str = "mesh_upload";
pub const RENAME: &str = "rename";
pub const SET_NEXT_OWNER: &str = "set_next_owner";
pub const SCRIPT_READ: &str = "script_read";
pub const SCRIPT_SAVE: &str = "script_save";
pub const SCRIPT_CREATE: &str = "script_create";

const ALL: &[&str] = &[
    STATUS,
    CLOSE,
    INVENTORY_SEARCH,
    INVENTORY_LIST,
    OBJECT_LIST,
    OBJECT_CONTENTS,
    OBJECT_CREATE,
    OBJECT_ADD_ITEM,
    OBJECT_REMOVE_ITEM,
    OBJECT_GET,
    OBJECT_EDIT,
    OBJECT_PAINT,
    OBJECT_TAKE_COPY,
    MARKETPLACE_LISTINGS,
    MARKETPLACE_PACKAGE,
    MARKETPLACE_CREATE,
    MARKETPLACE_UPDATE,
    OBJECT_LINK,
    OBJECT_UNLINK,
    OBJECT_SET_SALE,
    TRASH,
    FOLDER_CREATE,
    INVENTORY_MOVE,
    INVENTORY_COPY,
    TEXTURE_VIEW,
    SCRIPT_SAY,
    OFFER_ACCEPT,
    SCRIPT_MESSAGES,
    OBJECT_TOUCH,
    SCRIPT_MENU_ANSWER,
    SCRIPT_CONTROL,
    SCENE_PHOTO,
    LIVEMESH_STATUS,
    LIVEMESH_PREVIEW,
    LIVEMESH_PLACE,
    ANIMATION_PREVIEW,
    OBJECT_REZ,
    OBJECT_DUPLICATE,
    AVATAR_WEAR,
    AVATAR_TAKE_OFF,
    NOTECARD_READ,
    NOTECARD_SAVE,
    NOTECARD_CREATE,
    GESTURE_CREATE,
    PROFILE_GET,
    PROFILE_EDIT,
    PICK_SAVE,
    PICK_DELETE,
    OBJECT_LIGHT,
    OBJECT_MATERIAL,
    TEXTURE_UPLOAD,
    SOUND_UPLOAD,
    ANIMATION_UPLOAD,
    MESH_UPLOAD,
    RENAME,
    SET_NEXT_OWNER,
    SCRIPT_READ,
    SCRIPT_SAVE,
    SCRIPT_CREATE,
];

pub fn exists(name: &str) -> bool {
    ALL.contains(&name)
}

pub fn list() -> Vec<Value> {
    let id = |text: &str| json!({ "type": "string", "format": "uuid", "description": text });
    let text = |text: &str| json!({ "type": "string", "description": text });
    let limit = json!({ "type": "integer", "minimum": 1, "maximum": 500, "description": "Most results to return (default 100)" });
    let object = "Prim that holds the script; leave out for a script in the inventory";
    vec![
        tool(
            STATUS,
            "Who is logged in, the current region and how much of the inventory is loaded.",
            true,
            json!({}),
            &[],
        ),
        tool(
            CLOSE,
            "Log out and close the viewer, saving its settings as usual. Tell the user first: it ends their session. \
             Refused while something open in the viewer is not saved.",
            false,
            json!({}),
            &[],
        ),
        tool(
            INVENTORY_SEARCH,
            "Search the user's inventory by name or description.",
            true,
            json!({
                "query": text("Text to find, case-insensitive; empty matches everything"),
                "type": text("Only this type: script, notecard, object, texture, sound, landmark, clothing, bodypart, animation, gesture, mesh, settings, material, link"),
                "folder_id": id("Only inside this folder and its subfolders"),
                "limit": limit,
            }),
            &["query"],
        ),
        tool(
            INVENTORY_LIST,
            "List the subfolders and items of one inventory folder. Without folder_id, lists the root.",
            true,
            json!({ "folder_id": id("Folder to list"), "limit": limit }),
            &[],
        ),
        tool(
            OBJECT_LIST,
            "List the user's own objects in view: rezzed nearby or worn. Returns linkset roots with their prims.",
            true,
            json!({ "query": text("Only objects whose name or description contains this"), "limit": limit }),
            &[],
        ),
        tool(
            OBJECT_CONTENTS,
            "List the contents of one prim: scripts, notecards and other items, with permissions.",
            true,
            json!({ "object_id": id("The prim to look into (a root or a child prim)") }),
            &["object_id"],
        ),
        tool(
            OBJECT_CREATE,
            "Rez a new box prim in front of the avatar. The land must allow building.",
            false,
            json!({
                "name": text("Name, 63 characters at most"),
                "description": text("Description, 127 characters at most"),
                "size": { "type": "number", "minimum": 0.01, "maximum": 10, "description": "Side of the box in meters (default 0.5)" },
                "distance": { "type": "number", "minimum": 1, "maximum": 9, "description": "Meters in front of the avatar (default 2)" },
            }),
            &["name"],
        ),
        tool(
            OBJECT_ADD_ITEM,
            "Put a copy of an inventory item (a script, a notecard...) into one of the user's prims. \
             Refused for no-copy items, which would leave the inventory.",
            false,
            json!({
                "object_id": id("The prim that receives it"),
                "item_id": id("The inventory item to copy into it"),
                "running": { "type": "boolean", "description": "For a script: start it (default true)" },
            }),
            &["object_id", "item_id"],
        ),
        tool(
            OBJECT_REMOVE_ITEM,
            "Delete one item from inside one of the user's prims, for good (it does not go to the Trash). \
             The user must accept it in a window of the viewer. Call object_contents first.",
            false,
            json!({
                "object_id": id("The prim that holds the item"),
                "item_id": id("The item to delete, as object_contents names it"),
            }),
            &["object_id", "item_id"],
        ),
        tool(
            OBJECT_GET,
            "Read one prim: position, rotation, size, shape and the look of each face. \
             A child prim's position and rotation are relative to its root; a root's are in the region.",
            true,
            json!({ "object_id": id("A root or a child prim") }),
            &["object_id"],
        ),
        tool(
            OBJECT_EDIT,
            "Move, turn, resize or reshape one prim. Moving or turning the root takes the whole object along; \
             size and shape only change the prim itself. What is left out stays as it is. Returns the prim before and after.",
            false,
            json!({
                "object_id": id("A root or a child prim"),
                "position": { "type": "array", "items": { "type": "number", "minimum": -64, "maximum": 4096 }, "minItems": 3, "maxItems": 3, "description": "x, y, z in meters: in the region for a root, relative to the root for a child" },
                "rotation": { "type": "array", "items": { "type": "number", "minimum": -360, "maximum": 360 }, "minItems": 3, "maxItems": 3, "description": "x, y, z in degrees, as the build window shows and llEuler2Rot takes; relative to the root for a child" },
                "size": { "type": "array", "items": { "type": "number", "minimum": 0.01, "maximum": 64 }, "minItems": 3, "maxItems": 3, "description": "x, y, z in meters" },
                "shape": { "type": "string", "enum": ["box", "prism", "pyramid", "tetrahedron", "cylinder", "half_cylinder", "cone", "half_cone", "sphere", "half_sphere", "torus", "tube", "ring"], "description": "New basic shape; drops the previous cut, hollow, twist and so on" },
                "hollow": { "type": "number", "minimum": 0, "maximum": 0.95 },
                "cut": { "type": "array", "items": { "type": "number", "minimum": 0, "maximum": 1 }, "minItems": 2, "maxItems": 2, "description": "Begin and end of the path cut; not for round shapes such as sphere and torus" },
                "twist": { "type": "array", "items": { "type": "number", "minimum": -360, "maximum": 360 }, "minItems": 2, "maxItems": 2, "description": "Begin and end in degrees; up to 180 on box-like shapes" },
                "top_size": { "type": "array", "items": { "type": "number", "minimum": 0, "maximum": 2 }, "minItems": 2, "maxItems": 2, "description": "x, y of the top relative to the base: 1 is equal, 0 a point; not for round shapes" },
                "top_shear": { "type": "array", "items": { "type": "number", "minimum": -0.5, "maximum": 0.5 }, "minItems": 2, "maxItems": 2, "description": "x, y the top leans; not for round shapes" },
                "phantom": { "type": "boolean", "description": "Whether avatars pass through the whole object; give its root" },
            }),
            &["object_id"],
        ),
        tool(
            OBJECT_PAINT,
            "Change the look of a prim's faces: color, transparency, glow, fullbright, shininess and texture. \
             What is left out stays as it is. Faces in pbr_faces show a PBR material over this. Returns the faces before and after.",
            false,
            json!({
                "object_id": id("A root or a child prim"),
                "faces": { "type": "array", "items": { "type": "integer", "minimum": 0 }, "minItems": 1, "description": "Face numbers, as object_get lists them; all of them when left out" },
                "color": { "type": "array", "items": { "type": "number", "minimum": 0, "maximum": 1 }, "minItems": 3, "maxItems": 3, "description": "Red, green, blue, as in LSL" },
                "alpha": { "type": "number", "minimum": 0, "maximum": 1, "description": "1 is opaque, 0 invisible" },
                "glow": { "type": "number", "minimum": 0, "maximum": 1 },
                "fullbright": { "type": "boolean" },
                "shiny": { "type": "string", "enum": ["none", "low", "medium", "high"] },
                "texture": text("blank, or the item_id of a texture in the inventory"),
                "repeats": { "type": "array", "items": { "type": "number", "minimum": -10000, "maximum": 10000 }, "minItems": 2, "maxItems": 2, "description": "Texture repeats, horizontal and vertical" },
                "offset": { "type": "array", "items": { "type": "number", "minimum": -1, "maximum": 1 }, "minItems": 2, "maxItems": 2, "description": "Texture offset, horizontal and vertical" },
                "texture_rotation": { "type": "number", "minimum": -360, "maximum": 360, "description": "Degrees" },
            }),
            &["object_id"],
        ),
        tool(
            OBJECT_TAKE_COPY,
            "Copy a rezzed object into the inventory's Objects folder. The object stays in world. Returns the new item.",
            false,
            json!({ "object_id": id("The object's root prim") }),
            &["object_id"],
        ),
        tool(
            MARKETPLACE_LISTINGS,
            "List the user's Second Life Marketplace listings: their folder, whether they are listed (on sale), the version folder \
             buyers receive and the stock (null is unlimited). A folder with listing_id null has no listing yet. \
             Title, price, description and pictures are only on the website, at edit_url.",
            true,
            json!({ "query": text("Only folders whose name contains this"), "limit": limit }),
            &[],
        ),
        tool(
            MARKETPLACE_PACKAGE,
            "Copy inventory items into a new version folder, in a new listing folder or in an existing one. \
             The originals stay where they are, and nothing is published: buyers get it only after marketplace_create or marketplace_update. \
             Check next_owner in the answer: it is what buyers may do with each item. Refused for no-copy items.",
            false,
            json!({
                "name": text("Name of the new folder, 63 characters at most"),
                "item_ids": { "type": "array", "items": { "type": "string", "format": "uuid" }, "minItems": 1, "maxItems": 200, "description": "Inventory items to deliver" },
                "listing_folder_id": id("Existing listing folder that gets a new version; leave out for a new listing folder"),
            }),
            &["name", "item_ids"],
        ),
        tool(
            MARKETPLACE_CREATE,
            "Create the Marketplace listing of a listing folder that has exactly one version folder. It starts unlisted (not on sale). \
             The user must accept it in a window of the viewer. The rest is filled in on the website, at edit_url.",
            false,
            json!({ "listing_folder_id": id("The folder right inside Marketplace Listings") }),
            &["listing_folder_id"],
        ),
        tool(
            MARKETPLACE_UPDATE,
            "Change which version folder a listing delivers, put it on sale or take it off sale. \
             The user must accept it in a window of the viewer when the listing is or becomes on sale.",
            false,
            json!({
                "listing_folder_id": id("The listing's folder"),
                "version_folder_id": id("The version folder to deliver, right inside the listing's folder"),
                "listed": { "type": "boolean", "description": "true puts it on sale, false takes it off" },
            }),
            &["listing_folder_id"],
        ),
        tool(
            OBJECT_LINK,
            "Link rezzed objects of the user into one linkset. root_id stays the root (link 1), then come object_ids in this order, \
             then the prims the root already had. When one of them already is a linkset, its link numbers change \
             and the user must accept it in a window of the viewer.",
            false,
            json!({
                "root_id": id("The root prim of the resulting linkset"),
                "object_ids": {
                    "type": "array",
                    "items": { "type": "string", "format": "uuid" },
                    "minItems": 1,
                    "maxItems": 250,
                    "description": "The other objects to link, by their root prims",
                },
            }),
            &["root_id", "object_ids"],
        ),
        tool(
            OBJECT_UNLINK,
            "Take one child prim out of its linkset, or the whole linkset apart when given its root. \
             The user must accept it in a window of the viewer.",
            false,
            json!({ "object_id": id("A child prim to take out, or the root to take everything apart") }),
            &["object_id"],
        ),
        tool(
            OBJECT_SET_SALE,
            "Put a rezzed object up for sale, change its price or take it off sale. The user must accept it in a window of the viewer.",
            false,
            json!({
                "object_id": id("The object's root prim"),
                "sell": { "type": "string", "enum": ["no", "original", "copy", "contents"], "description": "What the buyer gets; no takes it off sale" },
                "price": { "type": "integer", "minimum": 0, "maximum": 999999999, "description": "Price in L$; required unless sell is no" },
            }),
            &["object_id", "sell"],
        ),
        tool(
            TRASH,
            "Move inventory items and folders, and the user's rezzed objects, to the inventory's Trash, where they can be recovered. \
             The user must accept it in a window of the viewer. Never empties the Trash. \
             Refused for worn items, system folders and folders that still have a Marketplace listing.",
            false,
            json!({
                "item_ids": { "type": "array", "items": { "type": "string", "format": "uuid" }, "minItems": 1, "maxItems": 20, "description": "Inventory items or folders" },
                "object_ids": { "type": "array", "items": { "type": "string", "format": "uuid" }, "minItems": 1, "maxItems": 20, "description": "Rezzed objects, by their root prims" },
            }),
            &[],
        ),
        tool(
            FOLDER_CREATE,
            "Create a folder in the inventory.",
            false,
            json!({
                "name": text("Name, 63 characters at most"),
                "parent_id": id("Folder to create it in; the inventory's root when left out"),
            }),
            &["name"],
        ),
        tool(
            INVENTORY_MOVE,
            "Move inventory items and folders into another folder. Refused for system folders and for Marketplace Listings.",
            false,
            json!({
                "item_ids": { "type": "array", "items": { "type": "string", "format": "uuid" }, "minItems": 1, "maxItems": 250, "description": "Items or folders to move" },
                "folder_id": id("Folder that receives them"),
            }),
            &["item_ids", "folder_id"],
        ),
        tool(
            INVENTORY_COPY,
            "Copy inventory items and folders into another folder; the originals stay. Refused for no-copy items. Returns the copies.",
            false,
            json!({
                "item_ids": { "type": "array", "items": { "type": "string", "format": "uuid" }, "minItems": 1, "maxItems": 250, "description": "Items or folders to copy" },
                "folder_id": id("Folder that receives the copies"),
            }),
            &["item_ids", "folder_id"],
        ),
        tool(
            TEXTURE_VIEW,
            "Look at a texture: one of the inventory, or the one on a face of a prim with full permissions. \
             Returns the picture, at most 512 pixels wide, over a dark checkerboard where it is transparent.",
            true,
            json!({
                "item_id": id("The texture or snapshot in the inventory"),
                "object_id": id("Instead of item_id: the prim that shows it"),
                "face": { "type": "integer", "minimum": 0, "description": "With object_id: the face (default 0)" },
            }),
            &[],
        ),
        tool(
            SCRIPT_SAY,
            "Whisper a command on a script channel as the user, as typing /7 menu does, to drive the user's own objects up to 10 meters away. \
             Never public chat: channel 0 is refused. Then call script_messages with the next_after it returns.",
            false,
            json!({
                "channel": { "type": "integer", "minimum": 1, "maximum": 2147483647, "description": "The channel the script listens to" },
                "message": text("The command"),
            }),
            &["channel", "message"],
        ),
        tool(
            OFFER_ACCEPT,
            "Accept an item that one of the user's own objects offers (llGiveInventory), as script_messages lists it. Offers from residents and from other people's objects are never listed.",
            false,
            json!({ "offer_id": { "type": "integer", "minimum": 0, "description": "As script_messages lists it" } }),
            &["offer_id"],
        ),
        tool(
            SCRIPT_MESSAGES,
            "Read what the user's own objects said (llOwnerSay, llSay and so on) and their script errors, with the menus they have open and the items they offer. \
             Never shows what residents or other people's objects say. Pass next_after from an earlier answer as after to get only what is new.",
            true,
            json!({
                "object_id": id("Only this object, its root or one prim"),
                "after": { "type": "integer", "minimum": 0, "description": "Only messages after this number" },
                "wait_seconds": { "type": "number", "minimum": 0, "maximum": 60, "description": "Wait this long for something to arrive (default 0)" },
            }),
            &[],
        ),
        tool(
            OBJECT_TOUCH,
            "Touch (click) one of the user's own objects, as a click in world. Then call script_messages with the next_after it returns.",
            false,
            json!({
                "object_id": id("The prim to touch, rezzed or worn"),
                "face": { "type": "integer", "minimum": 0, "description": "Touch the middle of this face; leave out when the script does not care" },
            }),
            &["object_id"],
        ),
        tool(
            SCRIPT_MENU_ANSWER,
            "Press a button of a menu that one of the user's own objects opened, or send the text it asks for.",
            false,
            json!({
                "menu_id": { "type": "integer", "minimum": 0, "description": "As script_messages lists it" },
                "answer": text("The button's exact label, or the text when wants_text"),
            }),
            &["menu_id", "answer"],
        ),
        tool(
            SCRIPT_CONTROL,
            "Start, stop or reset a script inside one of the user's prims. Call object_contents first. A reset loses the script's memory.",
            false,
            json!({
                "object_id": id("The prim that holds the script"),
                "item_id": id("The script, as object_contents names it"),
                "action": { "type": "string", "enum": ["start", "stop", "reset"] },
            }),
            &["object_id", "item_id", "action"],
        ),
        tool(
            SCENE_PHOTO,
            "Take a picture of the world as the viewer draws it, without the interface. With object_id, the camera goes to frame one of the \
             user's objects and returns behind the avatar afterwards. Without it, the picture is what the camera sees now.",
            true,
            json!({
                "object_id": id("The user's object to frame; its root frames all of it. The agent_id of viewer_status frames the user's avatar from the front"),
                "joint": text("Bone of the user's avatar to frame closely, such as mWristLeft or mHandMiddle2Right; leave object_id out"),
                "angle": { "type": "number", "minimum": -360, "maximum": 360, "description": "Where the camera stands around it, in degrees: 0 is +X (east), 90 is +Y (north). Default: the side it is on, or the avatar's front for something worn" },
                "elevation": { "type": "number", "minimum": -89, "maximum": 89, "description": "Degrees above the object (default 20)" },
                "distance": { "type": "number", "minimum": 0.2, "maximum": 100, "description": "Meters from the object's middle; chosen to frame it when left out" },
            }),
            &[],
        ),
        tool(
            LIVEMESH_STATUS,
            "The LiveMesh preview: whether it is on, whether Blender is connected, and the meshes it sends, with their triangles, \
             where they show and what could not be sent.",
            true,
            json!({}),
            &[],
        ),
        tool(
            LIVEMESH_PREVIEW,
            "Turn the LiveMesh preview on or off. While it is on, the Aurora LiveMesh add-on in Blender can connect and its meshes show \
             in this viewer only: rigged ones on the avatar, the others in world. Nothing is uploaded or charged. Off clears them.",
            false,
            json!({
                "on": { "type": "boolean" },
                "port": { "type": "integer", "minimum": 1024, "maximum": 65535, "description": "Local port the add-on connects to; leave out to keep the viewer's (17655)" },
            }),
            &["on"],
        ),
        tool(
            LIVEMESH_PLACE,
            "Place a previewed mesh that is not rigged, with its linkset: rez it in front of the avatar, drop it to the ground where it is, \
             detach it, or attach it to the avatar. Only this viewer shows it.",
            false,
            json!({
                "source_id": id("The mesh, as livemesh_status gives it"),
                "action": { "type": "string", "enum": ["rez", "drop", "detach", "attach"] },
                "point": text("For attach: attachment point by its name, such as Skull or Right Hand"),
            }),
            &["source_id", "action"],
        ),
        tool(
            ANIMATION_PREVIEW,
            "Play a .anim file from the user's computer on their avatar, over what already plays, in this viewer only: nothing is uploaded \
             or charged and nobody else sees it. It replaces the previous preview; call it without path to stop. Tells which bones do not \
             follow the file and which other animations use the same bones. Look at the result with scene_photo and its joint.",
            false,
            json!({ "path": text("Full path of a .anim file; leave out to stop the preview") }),
            &[],
        ),
        tool(
            OBJECT_REZ,
            "Rez a copy of an object item from the inventory in world. The item stays in the inventory. Refused for no-copy items.",
            false,
            json!({
                "item_id": id("The object item"),
                "position": { "type": "array", "items": { "type": "number", "minimum": 0, "maximum": 4096 }, "minItems": 3, "maxItems": 3, "description": "x, y, z in the region; in front of the avatar when left out" },
            }),
            &["item_id"],
        ),
        tool(
            OBJECT_DUPLICATE,
            "Make a copy of a rezzed object next to it.",
            false,
            json!({
                "object_id": id("The object's root prim"),
                "offset": { "type": "array", "items": { "type": "number", "minimum": -64, "maximum": 64 }, "minItems": 3, "maxItems": 3, "description": "x, y, z in meters from the original (default 0.5, 0, 0)" },
            }),
            &["object_id"],
        ),
        tool(
            AVATAR_WEAR,
            "Attach an object item to the user's avatar, keeping everything already worn. Returns the worn object's id, to touch, edit or photograph it.",
            false,
            json!({
                "item_id": id("The object item"),
                "point": text("Attachment point by its name, such as Right Hand or HUD Center; where it was last worn when left out"),
            }),
            &["item_id"],
        ),
        tool(
            AVATAR_TAKE_OFF,
            "Detach a worn object item from the user's avatar. It stays in the inventory.",
            false,
            json!({ "item_id": id("The worn object item, as object_list gives it in worn_item_id") }),
            &["item_id"],
        ),
        tool(
            NOTECARD_READ,
            "Read a notecard's text, from the inventory or from inside a prim. Returns its md5, needed to save it.",
            true,
            json!({ "item_id": id("The notecard"), "object_id": id("Prim that holds it; leave out for the inventory") }),
            &["item_id"],
        ),
        tool(
            NOTECARD_SAVE,
            "Replace a notecard's text. Refused when it changed since expected_md5. The previous text is backed up to a local file first. \
             Items attached to the notecard stay while their marker character is kept in the text.",
            false,
            json!({
                "item_id": id("The notecard"),
                "object_id": id("Prim that holds it; leave out for the inventory"),
                "text": text("The whole new text"),
                "expected_md5": text("The md5 that notecard_read returned"),
            }),
            &["item_id", "text", "expected_md5"],
        ),
        tool(
            NOTECARD_CREATE,
            "Create a new notecard in an inventory folder.",
            false,
            json!({
                "name": text("Name, 63 characters at most"),
                "text": text("The whole text"),
                "folder_id": id("Folder to create it in; the Notecards folder when left out"),
            }),
            &["name", "text"],
        ),
        tool(
            GESTURE_CREATE,
            "Create a new gesture in an inventory folder: its steps play in order when the resident plays it or says its trigger. \
             It is created inactive and without a keyboard shortcut. Nothing is charged.",
            false,
            json!({
                "name": text("Name, 63 characters at most"),
                "trigger": text("One word that plays it when typed in chat, such as /open; leave out for none"),
                "replace_with": text("What is said instead of the trigger; leave out to say nothing"),
                "steps": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 50,
                    "items": {
                        "type": "object",
                        "properties": {
                            "type": { "type": "string", "enum": ["chat", "animation", "sound", "wait"] },
                            "text": text("For chat: the line said in local chat, or on a channel as /7 command"),
                            "item_id": id("For animation and sound: the inventory item"),
                            "stop": { "type": "boolean", "description": "For animation: stop it instead of starting it" },
                            "seconds": { "type": "number", "minimum": 0, "maximum": 3600, "description": "For wait" },
                            "until_animations_end": { "type": "boolean", "description": "For wait" },
                        },
                        "required": ["type"],
                        "additionalProperties": false,
                    },
                },
                "folder_id": id("Folder to create it in; the Gestures folder when left out"),
            }),
            &["name", "steps"],
        ),
        tool(
            PROFILE_GET,
            "Read the user's own Second Life profile: the about texts, the pictures and every pick with its text and place.",
            true,
            json!({}),
            &[],
        ),
        tool(
            PROFILE_EDIT,
            "Change the user's own public profile. Read it with profile_get first: a text given replaces the whole old one, and what is left out stays. The user must allow it in a window of the viewer; the old texts are kept in a backup file.",
            false,
            json!({
                "about": text("The Second Life about text, with line breaks and [https://address label] links"),
                "first_life_about": text("The first life text"),
                "picture_item_id": id("A texture or snapshot of the inventory, for the profile picture"),
                "first_life_picture_item_id": id("A texture or snapshot of the inventory, for the first life picture"),
            }),
            &[],
        ),
        tool(
            PICK_SAVE,
            "Create a pick in the user's profile where the avatar is now, or change one of theirs. What is left out stays. The user must allow it in a window of the viewer; a changed pick is kept in a backup file.",
            false,
            json!({
                "pick_id": id("The pick to change, as profile_get gives it; leave out to create one"),
                "name": text("Name, 63 characters at most; needed for a new pick"),
                "description": text("Text, 1023 bytes at most"),
                "picture_item_id": id("A texture or snapshot of the inventory"),
                "here": { "type": "boolean", "description": "For a pick that exists: move it to where the avatar is now (default false)" },
            }),
            &[],
        ),
        tool(
            PICK_DELETE,
            "Delete a pick from the user's profile for good. The user must allow it in a window of the viewer; its text is kept in a backup file.",
            false,
            json!({ "pick_id": id("The pick, as profile_get gives it") }),
            &["pick_id"],
        ),
        tool(
            OBJECT_LIGHT,
            "Make a prim give light, change its light or turn it off. What is left out stays as it is.",
            false,
            json!({
                "object_id": id("A root or a child prim"),
                "on": { "type": "boolean", "description": "false turns the light off (default true)" },
                "color": { "type": "array", "items": { "type": "number", "minimum": 0, "maximum": 1 }, "minItems": 3, "maxItems": 3, "description": "Red, green, blue, as in PRIM_POINT_LIGHT" },
                "intensity": { "type": "number", "minimum": 0, "maximum": 1 },
                "radius": { "type": "number", "minimum": 0.1, "maximum": 20, "description": "Meters" },
                "falloff": { "type": "number", "minimum": 0.01, "maximum": 2 },
            }),
            &["object_id"],
        ),
        tool(
            OBJECT_MATERIAL,
            "Put a PBR (glTF) material from the inventory on a prim's faces, or take it off.",
            false,
            json!({
                "object_id": id("A root or a child prim"),
                "material": text("The item_id of a material in the inventory, or none to take it off"),
                "faces": { "type": "array", "items": { "type": "integer", "minimum": 0 }, "minItems": 1, "description": "Face numbers, as object_get lists them; all of them when left out" },
            }),
            &["object_id", "material"],
        ),
        tool(
            TEXTURE_UPLOAD,
            "Upload a picture from the user's computer as a texture. It costs L$: the user sees the price and must accept it in a window of the viewer.",
            false,
            json!({
                "path": text("Full path of a png, jpg, tga, bmp or webp file"),
                "name": text("Name in the inventory, 63 characters at most; the file's name when left out"),
                "description": text("Description, 127 characters at most"),
                "folder_id": id("Inventory folder; the usual folder for textures when left out"),
            }),
            &["path"],
        ),
        tool(
            SOUND_UPLOAD,
            "Upload a sound from the user's computer. It is turned into mono Ogg Vorbis, as the viewer's import window does. It costs L$: the user sees the price and must accept it in a window of the viewer.",
            false,
            json!({
                "path": text("Full path of a wav file, 30 seconds at most"),
                "name": text("Name in the inventory, 63 characters at most; the file's name when left out"),
                "description": text("Description, 127 characters at most"),
                "folder_id": id("Inventory folder; the usual folder for sounds when left out"),
            }),
            &["path"],
        ),
        tool(
            ANIMATION_UPLOAD,
            "Upload a .anim animation from the user's computer, unchanged: priority, loop, easing and length stay as in the file. Show it first with animation_preview. It may cost L$: the user sees the price and must accept it in a window of the viewer.",
            false,
            json!({
                "path": text("Full path of a .anim file"),
                "name": text("Name in the inventory, 63 characters at most; the file's name when left out"),
                "description": text("Description, 127 characters at most"),
                "folder_id": id("Inventory folder; the usual folder for animations when left out"),
            }),
            &["path"],
        ),
        tool(
            MESH_UPLOAD,
            "Open a 3D model file in the viewer's import window. Nothing is sent or charged: the user checks it, sees the price and uploads it there.",
            false,
            json!({ "path": text("Full path of a dae, gltf or glb file") }),
            &["path"],
        ),
        tool(
            RENAME,
            "Change the name, the description or both of an inventory item (item_id), an item inside a prim (item_id and object_id) \
             or a rezzed prim itself (object_id, a root or a child). What is left out stays as it is.",
            false,
            json!({
                "item_id": id("The item; leave out for the prim itself"),
                "object_id": id("The prim that holds the item, or the prim itself"),
                "name": text("New name, 63 characters at most"),
                "description": text("New description, 127 characters at most; empty clears it"),
            }),
            &[],
        ),
        tool(
            SET_NEXT_OWNER,
            "Set what the next owner may do with an inventory item (item_id), an item inside a prim (item_id and object_id) \
             or a rezzed object itself (object_id). The user must accept it in a window of the viewer. \
             Second Life requires copy or transfer.",
            false,
            json!({
                "item_id": id("The item; leave out for the object itself"),
                "object_id": id("The prim that holds the item, or the object itself"),
                "copy": { "type": "boolean" },
                "modify": { "type": "boolean" },
                "transfer": { "type": "boolean" },
            }),
            &["copy", "modify", "transfer"],
        ),
        tool(
            SCRIPT_READ,
            "Read a script's source, from the inventory or from inside a prim. Returns its md5, needed to save it.",
            true,
            json!({ "item_id": id("The script"), "object_id": id(object) }),
            &["item_id"],
        ),
        tool(
            SCRIPT_SAVE,
            "Replace a script's source and compile it. Refused when the script changed since expected_md5. \
             The previous source is backed up to a local file first. Returns the compiler's errors. \
             Inside a prim, the script keeps running (or stopped) and its compile target, also across a save that did not compile.",
            false,
            json!({
                "running": { "type": "boolean", "description": "Inside a prim: start or stop it, instead of keeping its state" },
                "compile_for": { "type": "string", "enum": ["mono", "lsl2", "luau", "lsl-luau"], "description": "Inside a prim: change the compile target, instead of keeping it" },
                "item_id": id("The script"),
                "object_id": id(object),
                "source": text("The whole new source"),
                "expected_md5": text("The md5 that script_read returned"),
            }),
            &["item_id", "source", "expected_md5"],
        ),
        tool(
            SCRIPT_CREATE,
            "Create a new script in an inventory folder and compile it. Returns the compiler's errors.",
            false,
            json!({
                "folder_id": id("Folder to create it in; the Scripts folder when left out"),
                "name": text("Name, 63 characters at most"),
                "description": text("Description, 127 characters at most"),
                "source": text("The whole source"),
            }),
            &["name", "source"],
        ),
    ]
}

fn tool(name: &str, description: &str, read_only: bool, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        },
        "annotations": { "readOnlyHint": read_only, "destructiveHint": matches!(name, SCRIPT_SAVE | TEXTURE_UPLOAD | SOUND_UPLOAD | ANIMATION_UPLOAD | NOTECARD_SAVE | TRASH | OBJECT_REMOVE_ITEM | OBJECT_UNLINK | OBJECT_SET_SALE | MARKETPLACE_UPDATE | SET_NEXT_OWNER | PROFILE_EDIT | PICK_SAVE | PICK_DELETE), "openWorldHint": false },
    })
}
