use super::*;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpStream;

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn server() -> Server {
    Server::start(0, TOKEN.into()).expect("server")
}

fn raw(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).expect("connect");
    stream.write_all(request.as_bytes()).expect("send");
    let mut reply = String::new();
    stream.read_to_string(&mut reply).expect("reply");
    reply
}

fn post(port: u16, extra: &str, token: &str, body: &str) -> String {
    raw(
        port,
        &format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\n{extra}Content-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
}

fn result(reply: &str) -> Value {
    let (head, body) = reply.split_once("\r\n\r\n").expect("body");
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    serde_json::from_str(body).expect("json")
}

fn message(method: &str, params: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string()
}

#[test]
fn only_a_local_program_with_the_token_gets_in() {
    let server = server();
    let port = server.port();
    let ping = message("ping", json!({}));
    assert!(post(port, "", TOKEN, &ping).starts_with("HTTP/1.1 200"));
    assert!(post(port, "", "", &ping).starts_with("HTTP/1.1 401"));
    assert!(post(port, "", &TOKEN.replace('0', "1"), &ping).starts_with("HTTP/1.1 401"));
    assert!(post(port, "Origin: https://evil.example\r\n", TOKEN, &ping).starts_with("HTTP/1.1 403"));
    let rebound = format!("POST /mcp HTTP/1.1\r\nHost: evil.example:{port}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: 0\r\n\r\n");
    assert!(raw(port, &rebound).starts_with("HTTP/1.1 403"));
    let get = format!("GET /mcp HTTP/1.1\r\nHost: localhost:{port}\r\nAuthorization: Bearer {TOKEN}\r\n\r\n");
    assert!(raw(port, &get).starts_with("HTTP/1.1 405"));
    let huge = format!("POST /mcp HTTP/1.1\r\nHost: localhost:{port}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Length: 99999999\r\n\r\n");
    assert!(raw(port, &huge).starts_with("HTTP/1.1 413"));
}

#[test]
fn the_handshake_lists_the_tools() {
    let server = server();
    let hello = result(&post(
        server.port(),
        "",
        TOKEN,
        &message("initialize", json!({ "protocolVersion": "2025-03-26" })),
    ));
    assert_eq!(hello["result"]["protocolVersion"], "2025-03-26");
    let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }).to_string();
    assert!(post(server.port(), "", TOKEN, &note).starts_with("HTTP/1.1 202"));
    let listed = result(&post(server.port(), "", TOKEN, &message("tools/list", json!({}))));
    let names: Vec<_> = listed["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|t| t["name"].as_str().expect("name").to_owned())
        .collect();
    assert!(names.iter().all(|n| tools::exists(n)));
    assert!(names.contains(&tools::SCRIPT_SAVE.to_owned()));
}

#[test]
fn a_call_reaches_the_viewer_and_its_answer_comes_back() {
    let server = server();
    let port = server.port();
    let ask = |name: &'static str| {
        std::thread::spawn(move || {
            post(
                port,
                "",
                TOKEN,
                &message("tools/call", json!({ "name": name, "arguments": { "query": "ação" } })),
            )
        })
    };
    let wait = || loop {
        if let Some(call) = server.next_call() {
            break call;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let client = ask(tools::INVENTORY_SEARCH);
    let call = wait();
    assert_eq!(
        (call.tool.as_str(), &call.arguments["query"]),
        (tools::INVENTORY_SEARCH, &json!("ação"))
    );
    call.finish(Ok(json!({ "total": 3 })));
    let reply = result(&client.join().expect("client"));
    assert_eq!(reply["result"]["isError"], false);
    assert!(
        reply["result"]["content"][0]["text"]
            .as_str()
            .expect("text")
            .contains("\"total\": 3")
    );

    let client = ask(tools::STATUS);
    wait().finish(Err("not logged in".into()));
    let reply = result(&client.join().expect("client"));
    assert_eq!(reply["result"]["isError"], true);

    let client = ask(tools::SCENE_PHOTO);
    wait().finish(Ok(json!({ "width": 2, IMAGE: "QUJD" })));
    let reply = result(&client.join().expect("client"));
    let text = reply["result"]["content"][0]["text"].as_str().expect("text");
    assert!(text.contains("width") && !text.contains("QUJD"));
    assert_eq!(
        reply["result"]["content"][1],
        json!({ "type": "image", "data": "QUJD", "mimeType": "image/jpeg" })
    );

    let unknown = result(&post(port, "", TOKEN, &message("tools/call", json!({ "name": "pay" }))));
    assert_eq!(unknown["error"]["code"], -32602);
}

#[test]
fn the_token_is_kept_between_starts_and_replaced_when_damaged() {
    let folder = std::env::temp_dir().join(format!("aurora-mcp-{}", uuid::Uuid::new_v4()));
    let path = folder.join("token");
    let first = load_or_create_token(&path).expect("token");
    assert!(valid_token(&first));
    assert_eq!(load_or_create_token(&path).expect("token"), first);
    std::fs::write(&path, "short").expect("write");
    let second = load_or_create_token(&path).expect("token");
    assert!(valid_token(&second) && second != first);
    std::fs::remove_dir_all(&folder).expect("clean up");
}

#[test]
fn the_viewer_knows_which_program_talked_to_it() {
    let server = server();
    assert_eq!(server.client(), None);
    post(
        server.port(),
        "",
        "",
        &message("initialize", json!({ "clientInfo": { "name": "stranger" } })),
    );
    assert_eq!(server.client(), None, "a program without the key is never shown");
    let name = format!("claude\n-code{}", "x".repeat(200));
    post(
        server.port(),
        "",
        TOKEN,
        &message("initialize", json!({ "clientInfo": { "name": name } })),
    );
    let first = server.client().expect("client");
    assert!(first.name.starts_with("claude-code") && first.name.chars().count() == CLIENT_NAME);
    post(server.port(), "", TOKEN, &message("ping", json!({})));
    let second = server.client().expect("client");
    assert!(second.name == first.name && second.seen >= first.seen);
}

#[test]
fn a_new_key_replaces_the_old_one() {
    let folder = std::env::temp_dir().join(format!("frost-mcp-key-{}", uuid::Uuid::new_v4()));
    let path = folder.join("token");
    let first = load_or_create_token(&path).expect("first");
    assert_eq!(load_or_create_token(&path).expect("again"), first);
    let second = replace_token(&path).expect("second");
    assert_ne!(first, second);
    assert_eq!(load_or_create_token(&path).expect("kept"), second);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn every_program_gets_its_address_and_key() {
    use setup::Program;
    for program in Program::ALL {
        let text = program.snippet(17800, TOKEN);
        assert!(
            text.contains("http://127.0.0.1:17800/mcp") && text.contains(&format!("Bearer {TOKEN}")),
            "{text}"
        );
    }
    let json = |program: Program| serde_json::from_str::<Value>(&program.snippet(1, TOKEN)).expect("json");
    assert_eq!(json(Program::Cursor)["mcpServers"]["frost-viewer"]["url"], "http://127.0.0.1:1/mcp");
    assert_eq!(json(Program::VsCode)["servers"]["frost-viewer"]["type"], "http");
    assert!(!setup::masked(TOKEN).contains(&TOKEN[..8]));
}
