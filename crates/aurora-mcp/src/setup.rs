use serde_json::json;

pub const NAME: &str = "frost-viewer";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Program {
    #[default]
    ClaudeCode,
    Codex,
    Cursor,
    VsCode,
    Other,
}

impl Program {
    pub const ALL: [Program; 5] = [
        Program::ClaudeCode,
        Program::Codex,
        Program::Cursor,
        Program::VsCode,
        Program::Other,
    ];

    pub fn snippet(self, port: u16, token: &str) -> String {
        let url = format!("http://127.0.0.1:{port}/mcp");
        let key = format!("Bearer {token}");
        match self {
            Program::ClaudeCode => {
                format!("claude mcp add --transport http --scope user {NAME} {url} --header \"Authorization: {key}\"")
            }
            Program::Codex => format!("[mcp_servers.{NAME}]\nurl = \"{url}\"\nhttp_headers = {{ Authorization = \"{key}\" }}"),
            Program::Cursor => pretty(&json!({ "mcpServers": { NAME: { "url": url, "headers": { "Authorization": key } } } })),
            Program::VsCode => pretty(&json!({ "servers": { NAME: { "type": "http", "url": url, "headers": { "Authorization": key } } } })),
            Program::Other => format!("{url}\nAuthorization: {key}"),
        }
    }
}

fn pretty(value: &serde_json::Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

pub fn masked(token: &str) -> String {
    format!("{}••••••••", token.get(..4).unwrap_or_default())
}
