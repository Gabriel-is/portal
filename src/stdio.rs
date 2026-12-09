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
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\n{auth}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    let mut resp = String::new();
    s.read_to_string(&mut resp)?;
    let (head, payload) = resp.split_once("\r\n\r\n").unwrap_or((&resp, ""));
    let status = head.split_whitespace().nth(1).unwrap_or("");
    match status {
        "202" => Ok(None),
        "200" => Ok(Some(payload.trim().to_string())),
        other => Err(std::io::Error::other(format!("HTTP {other}: {}", payload.trim()))),
    }
}

#[allow(dead_code)]
fn _assert_bufread<T: BufRead>() {}
