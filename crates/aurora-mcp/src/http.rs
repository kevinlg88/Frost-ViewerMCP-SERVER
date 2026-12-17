use crate::{Shared, protocol};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};

const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 4 * 1024 * 1024;
const REQUEST_TIME: Duration = Duration::from_secs(15);

struct Head {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
}

impl Head {
    fn parse(bytes: &[u8]) -> Option<Head> {
        let text = std::str::from_utf8(bytes).ok()?;
        let mut lines = text.split("\r\n");
        let mut first = lines.next()?.split(' ');
        let (method, path, version) = (first.next()?, first.next()?, first.next()?);
        if first.next().is_some() || !version.starts_with("HTTP/1.") {
            return None;
        }
        let mut headers = Vec::new();
        for line in lines.filter(|line| !line.is_empty()) {
            let (name, value) = line.split_once(':')?;
            headers.push((name.to_ascii_lowercase(), value.trim().to_owned()));
        }
        Some(Head {
            method: method.to_owned(),
            path: path.to_owned(),
            headers,
        })
    }

    fn header(&self, name: &str) -> Option<&str> {
        let mut values = self.headers.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str());
        let value = values.next()?;
        values.next().is_none().then_some(value)
    }

    fn has(&self, name: &str) -> bool {
        self.headers.iter().any(|(n, _)| n == name)
    }
}

pub(crate) fn serve(mut stream: TcpStream, shared: &Shared) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let deadline = Instant::now() + REQUEST_TIME;
    let mut data = Vec::new();
    let end = loop {
        if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break end;
        }
        if data.len() > MAX_HEAD {
            return answer(&mut stream, 431, "");
        }
        read_some(&mut stream, &mut data, deadline)?;
    };
    let Some(head) = Head::parse(&data[..end]) else {
        return answer(&mut stream, 400, "");
    };
    if let Some(status) = refusal(&head, shared) {
        return answer(&mut stream, status, "");
    }
    shared.seen(None);
    let Some(length) = head.header("content-length").and_then(|v| v.parse::<usize>().ok()) else {
        return answer(&mut stream, 411, "");
    };
    if length > MAX_BODY {
        return answer(&mut stream, 413, "");
    }
    let mut body = data.split_off(end + 4);
    if body.len() < length && head.header("expect").is_some_and(|v| v.eq_ignore_ascii_case("100-continue")) {
        stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
    }
    while body.len() < length {
        read_some(&mut stream, &mut body, deadline)?;
    }
    body.truncate(length);
    match protocol::handle(&body, shared) {
        Some(reply) => answer(&mut stream, 200, &reply.to_string()),
        None => answer(&mut stream, 202, ""),
    }
}

fn read_some(stream: &mut TcpStream, data: &mut Vec<u8>, deadline: Instant) -> io::Result<()> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    stream.set_read_timeout(Some(left))?;
    let mut buffer = [0; 8192];
    let count = stream.read(&mut buffer)?;
    if count == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    data.extend_from_slice(&buffer[..count]);
    Ok(())
}

fn refusal(head: &Head, shared: &Shared) -> Option<u16> {
    let host = head.header("host").unwrap_or_default();
    let local = [format!("127.0.0.1:{}", shared.port), format!("localhost:{}", shared.port)];
    if head.has("origin") || !local.iter().any(|known| known.eq_ignore_ascii_case(host)) {
        return Some(403);
    }
    let sent = head
        .header("authorization")
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    if !same(sent.as_bytes(), shared.token.as_bytes()) {
        return Some(401);
    }
    if head.path != "/mcp" {
        return Some(404);
    }
    (head.method != "POST").then_some(405)
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn answer(stream: &mut TcpStream, status: u16, body: &str) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        _ => "Request Header Fields Too Large",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    stream.flush()?;
    stream.shutdown(Shutdown::Write)
}
