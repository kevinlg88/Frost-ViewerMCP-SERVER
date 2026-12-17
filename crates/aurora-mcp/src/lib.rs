mod http;
mod protocol;
pub mod setup;
pub mod tools;

use serde_json::Value;
use std::io;
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 17717;
const MAX_CONNECTIONS: usize = 16;
const MAX_WAITING_CALLS: usize = 32;
const CALL_TIMEOUT: Duration = Duration::from_secs(170);
const CLIENT_NAME: usize = 40;

pub const IMAGE: &str = "_image_jpeg";

pub type ToolResult = Result<Value, String>;

pub struct Call {
    pub tool: String,
    pub arguments: Value,
    reply: SyncSender<ToolResult>,
}

impl Call {
    pub fn finish(self, result: ToolResult) {
        let _ = self.reply.try_send(result);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
    pub name: String,
    pub seen: Instant,
}

struct Shared {
    token: String,
    port: u16,
    calls: SyncSender<Call>,
    stop: AtomicBool,
    connections: AtomicUsize,
    client: Mutex<Option<Client>>,
}

impl Shared {
    fn seen(&self, name: Option<&str>) {
        let mut client = self.client.lock().unwrap_or_else(PoisonError::into_inner);
        let client = client.get_or_insert_with(|| Client {
            name: String::new(),
            seen: Instant::now(),
        });
        client.seen = Instant::now();
        if let Some(name) = name {
            client.name = name.chars().filter(|c| !c.is_control()).take(CLIENT_NAME).collect();
        }
    }

    fn call(&self, tool: &str, arguments: Value) -> ToolResult {
        let (reply, answer) = sync_channel(1);
        let call = Call {
            tool: tool.to_owned(),
            arguments,
            reply,
        };
        match self.calls.try_send(call) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err("The viewer is busy with other calls; try again in a moment.".into()),
            Err(TrySendError::Disconnected(_)) => return Err("The viewer is closing.".into()),
        }
        answer.recv_timeout(CALL_TIMEOUT).unwrap_or_else(|_| {
            Err("The viewer did not answer in time. The action may still have happened: read the item again before retrying.".into())
        })
    }
}

pub struct Server {
    shared: Arc<Shared>,
    calls: Receiver<Call>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(port: u16, token: String) -> io::Result<Server> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let (sender, calls) = sync_channel(MAX_WAITING_CALLS);
        let shared = Arc::new(Shared {
            token,
            port,
            calls: sender,
            stop: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
            client: Mutex::new(None),
        });
        let accepting = shared.clone();
        let thread = std::thread::Builder::new()
            .name("mcp".into())
            .spawn(move || accept(&listener, &accepting))?;
        Ok(Server {
            shared,
            calls,
            thread: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.shared.port
    }

    pub fn token(&self) -> &str {
        &self.shared.token
    }

    pub fn client(&self) -> Option<Client> {
        self.shared.client.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn next_call(&self) -> Option<Call> {
        self.calls.try_recv().ok()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Slot(Arc<Shared>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.connections.fetch_sub(1, Ordering::AcqRel);
    }
}

fn accept(listener: &TcpListener, shared: &Arc<Shared>) {
    while !shared.stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                if shared.connections.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
                    shared.connections.fetch_sub(1, Ordering::AcqRel);
                    continue;
                }
                let slot = Slot(shared.clone());
                let spawned = std::thread::Builder::new().name("mcp-client".into()).spawn(move || {
                    if let Err(error) = http::serve(stream, &slot.0) {
                        log::debug!("mcp: connection ended: {}", error.kind());
                    }
                });
                if spawned.is_err() {
                    log::warn!("mcp: no thread for a connection");
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(25)),
            Err(error) => {
                log::warn!("mcp: accept failed: {error}");
                std::thread::sleep(Duration::from_millis(250));
            }
        }
    }
}

pub fn load_or_create_token(path: &Path) -> io::Result<String> {
    match std::fs::read_to_string(path) {
        Ok(text) if valid_token(text.trim()) => return Ok(text.trim().to_owned()),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    replace_token(path)
}

pub fn replace_token(path: &Path) -> io::Result<String> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let token = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    std::fs::write(path, &token)?;
    Ok(token)
}

fn valid_token(token: &str) -> bool {
    token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests;
