use serde_json::{Value, json};

pub const STATUS: &str = "viewer_status";
pub const INVENTORY_SEARCH: &str = "inventory_search";
pub const INVENTORY_LIST: &str = "inventory_list";
pub const OBJECT_LIST: &str = "object_list";
pub const OBJECT_CONTENTS: &str = "object_contents";
pub const SCRIPT_READ: &str = "script_read";
pub const SCRIPT_SAVE: &str = "script_save";
pub const SCRIPT_CREATE: &str = "script_create";

const ALL: &[&str] = &[
    STATUS,
    INVENTORY_SEARCH,
    INVENTORY_LIST,
    OBJECT_LIST,
    OBJECT_CONTENTS,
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
            SCRIPT_READ,
            "Read a script's source, from the inventory or from inside a prim. Returns its md5, needed to save it.",
            true,
            json!({ "item_id": id("The script"), "object_id": id(object) }),
            &["item_id"],
        ),
        tool(
            SCRIPT_SAVE,
            "Replace a script's source and compile it. Refused when the script changed since expected_md5. \
             The previous source is backed up to a local file first. Returns the compiler's errors.",
            false,
            json!({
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
        "annotations": { "readOnlyHint": read_only, "destructiveHint": name == SCRIPT_SAVE, "openWorldHint": false },
    })
}
