//! `portal stdio`: a stdin/stdout MCP bridge to a running portal, for clients that only speak stdio
//! (many local-model apps). One JSON-RPC message per line in, one per line out.

use std::io::{BufRead, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

pub fn run(port: u16, token: Option<&str>) -> i32 {
    // Each request runs on its own thread: a long wait (next_input, wait_for_change) must
    // not hold up a look sent after it. Replies are written whole, one per line.
    let out = std::sync::Arc::new(std::sync::Mutex::new(std::io::stdout()));
    let token = token.map(str::to_string);
    let mut workers = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        let (out, token) = (out.clone(), token.clone());
        workers.push(std::thread::spawn(move || {
            let reply = match post(port, token.as_deref(), &line) {
                Ok(body) => body,
                // Answer requests with an error so the client doesn't hang.
                Err(e) => serde_json::from_str::<serde_json::Value>(&line).ok().and_then(|v| v.get("id").cloned()).map(|id| {
                    serde_json::json!({"jsonrpc": "2.0", "id": id,
                        "error": {"code": -32000, "message": format!("portal isn't reachable on port {port}: {e}. Start the portal app first.")}})
                    .to_string()
                }),
            };
            if let Some(r) = reply {
                let mut o = out.lock().unwrap();
                let _ = writeln!(o, "{r}");
                let _ = o.flush();
            }
        }));
        workers.retain(|w| !w.is_finished());
    }
    for w in workers {
        let _ = w.join();
    }
    0
}

fn post(port: u16, token: Option<&str>, body: &str) -> std::io::Result<Option<String>> {
    let mut s = TcpStream::connect(("127.0.0.1", port))?;
    s.set_read_timeout(Some(Duration::from_secs(300)))?;
    let auth = token.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
    write!(
        s,
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nX-Portal-Bridge: {}\r\n{auth}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        crate::mcp::build_id(),
        body.len()
    )?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw)?;
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(raw.len());
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let payload_bytes = raw.get(split + 4..).unwrap_or(&[]);
    let status = head.split_whitespace().nth(1).unwrap_or("");
    // Large replies (screenshots) come chunked; reassemble them, then print one compact line.
    let chunked = head.lines().any(|l| l.to_ascii_lowercase().starts_with("transfer-encoding:") && l.to_ascii_lowercase().contains("chunked"));
    let body = String::from_utf8_lossy(&if chunked { dechunk(payload_bytes) } else { payload_bytes.to_vec() }).into_owned();
    let one_line = |b: &str| serde_json::from_str::<serde_json::Value>(b.trim()).map(|v| v.to_string()).unwrap_or_else(|_| b.trim().replace(['\r', '\n'], ""));
    match status {
        "202" => Ok(None),
        "200" => Ok(Some(one_line(&body))),
        other => Err(std::io::Error::other(format!("HTTP {other}: {}", body.trim()))),
    }
}

/// Decode an HTTP/1.1 chunked body (bytes: a chunk can end inside a UTF-8 character).
fn dechunk(mut s: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(i) = s.windows(2).position(|w| w == b"\r\n") {
        let size = String::from_utf8_lossy(&s[..i]);
        let Ok(n) = usize::from_str_radix(size.split(';').next().unwrap_or("").trim(), 16) else { break };
        let rest = &s[i + 2..];
        if n == 0 || rest.len() < n {
            break;
        }
        out.extend_from_slice(&rest[..n]);
        s = rest[n..].strip_prefix(b"\r\n").unwrap_or(&rest[n..]);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn dechunks() {
        assert_eq!(super::dechunk(b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"), b"hello world");
    }
}

#[allow(dead_code)]
fn _assert_bufread<T: BufRead>() {}
