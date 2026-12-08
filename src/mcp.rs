//! A small MCP server (Streamable HTTP transport, JSON responses only) exposing the watched region.

use crate::state::{Frame, Marker, Shared};
use base64::Engine;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const PROTOCOL_DEFAULT: &str = "2025-06-18";

const INSTRUCTIONS: &str = "porthole shows you a region of the user's screen that they framed with an overlay window. \
Use `look` to see it now, `recent` after the user says they reproduced something (it returns the frames that changed), \
and `wait_for_change` to watch live. Use `say` to put a short message on the user's screen and `point` to mark a spot. \
If nothing is being captured, ask the user to press the porthole hotkey or its Watch button.";

pub fn spawn(shared: Arc<Shared>, bind: String, token: Option<String>) {
    let addr = format!("{bind}:{}", shared.port);
    let server = match tiny_http::Server::http(&addr) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("porthole: cannot listen on {addr}: {e}");
            std::process::exit(2);
        }
    };
    eprintln!("porthole: MCP endpoint http://{addr}/mcp");
    std::thread::Builder::new()
        .name("mcp".into())
        .spawn(move || {
            for req in server.incoming_requests() {
                let shared = shared.clone();
                let token = token.clone();
                std::thread::spawn(move || handle(req, &shared, token.as_deref()));
            }
        })
        .expect("spawn mcp thread");
}

fn header(name: &str, value: &str) -> tiny_http::Header {
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap()
}

fn handle(mut req: tiny_http::Request, shared: &Shared, token: Option<&str>) {
    let respond = |req: tiny_http::Request, code: u16, body: String| {
        let resp = tiny_http::Response::from_string(body)
            .with_status_code(code)
            .with_header(header("Content-Type", "application/json"));
        let _ = req.respond(resp);
    };

    if let Some(tok) = token {
        let ok = req
            .headers()
            .iter()
            .any(|h| h.field.equiv("Authorization") && h.value.as_str() == format!("Bearer {tok}"));
        if !ok {
            return respond(req, 401, r#"{"error":"unauthorized"}"#.into());
        }
    }

    let path = req.url().split('?').next().unwrap_or("").to_string();
    if path != "/mcp" && path != "/" {
        return respond(req, 404, r#"{"error":"not found; use /mcp"}"#.into());
    }
    match req.method() {
        tiny_http::Method::Post => {}
        tiny_http::Method::Delete => return respond(req, 200, "{}".into()),
        // No server-initiated stream: the spec allows 405 here.
        _ => return respond(req, 405, r#"{"error":"POST JSON-RPC to /mcp"}"#.into()),
    }

    let mut body = String::new();
    if req.as_reader().read_to_string(&mut body).is_err() {
        return respond(req, 400, r#"{"error":"bad body"}"#.into());
    }
    let msg: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => {
            let err = json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":format!("parse error: {e}")}});
            return respond(req, 400, err.to_string());
        }
    };

    let reply = if let Value::Array(batch) = msg {
        let out: Vec<Value> = batch.iter().filter_map(|m| dispatch(m, shared)).collect();
        if out.is_empty() { None } else { Some(Value::Array(out)) }
    } else {
        dispatch(&msg, shared)
    };
    match reply {
        Some(v) => respond(req, 200, v.to_string()),
        None => {
            let _ = req.respond(tiny_http::Response::empty(202));
        }
    }
}

/// Handle one JSON-RPC message. Notifications (no id) get no reply.
fn dispatch(msg: &Value, shared: &Shared) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let id = id?;

    let result: Result<Value, (i64, String)> = match method {
        "initialize" => {
            let v = params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_DEFAULT);
            Ok(json!({
                "protocolVersion": v,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "porthole", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(call(name, &args, shared))
        }
        "resources/list" => Ok(json!({"resources": []})),
        "prompts/list" => Ok(json!({"prompts": []})),
        other => Err((-32601, format!("method not found: {other}"))),
    };
    Some(match result {
        Ok(r) => json!({"jsonrpc":"2.0","id":id,"result":r}),
        Err((code, message)) => json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}),
    })
}

fn tools() -> Value {
    json!([
        {
            "name": "look",
            "description": "See the screen region the user framed with porthole, as it is right now. Returns one image plus its size in pixels (use those pixel coordinates with `point`).",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "recent",
            "description": "Frames from the last N seconds in which the region visibly changed, oldest first, with timestamps. Use after the user shows you something (\"watch me reproduce this\") to replay what happened.",
            "inputSchema": {"type": "object", "properties": {
                "seconds": {"type": "number", "description": "How far back to look. Default 30, max 60."},
                "max_frames": {"type": "integer", "description": "Most frames to return, spread evenly; the last frame is always included. Default 6, max 12."}
            }},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "wait_for_change",
            "description": "Block until the region visibly changes (or the timeout passes), then return the new frame. Call it repeatedly to watch the user live.",
            "inputSchema": {"type": "object", "properties": {
                "timeout_seconds": {"type": "number", "description": "Default 30, max 120."},
                "settle_ms": {"type": "integer", "description": "After the first change, wait this long for things to settle before returning. Default 400."}
            }},
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "say",
            "description": "Show a short message to the user in porthole's title bar, outside the captured area.",
            "inputSchema": {"type": "object", "properties": {
                "text": {"type": "string"},
                "seconds": {"type": "number", "description": "How long to show it. Default 12."}
            }, "required": ["text"]}
        },
        {
            "name": "point",
            "description": "Draw a marker on the user's screen at a pixel position in the last frame you saw (same coordinates as that image). The marker is visible in later captures too.",
            "inputSchema": {"type": "object", "properties": {
                "x": {"type": "number"}, "y": {"type": "number"},
                "label": {"type": "string"},
                "seconds": {"type": "number", "description": "Default 8."}
            }, "required": ["x", "y"]}
        },
        {
            "name": "status",
            "description": "Whether porthole is capturing, the region, and how many frames are buffered.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true}
        }
    ])
}

fn text(t: impl Into<String>) -> Value {
    json!({"type": "text", "text": t.into()})
}

fn image(f: &Frame) -> Value {
    json!({"type": "image", "mimeType": "image/jpeg",
           "data": base64::engine::general_purpose::STANDARD.encode(&f.jpeg)})
}

fn ok(content: Vec<Value>) -> Value {
    json!({"content": content})
}

fn fail(msg: impl Into<String>) -> Value {
    json!({"content": [text(msg)], "isError": true})
}

fn not_watching(shared: &Shared) -> Option<Value> {
    if shared.is_watching() {
        return None;
    }
    Some(fail(format!(
        "porthole is not capturing right now. Ask the user to frame the area and press {} (or click Watch in the porthole window).",
        shared.hotkey_label
    )))
}

fn ago(f: &Frame) -> String {
    format!("{:.1}s ago", f.at.elapsed().as_secs_f32())
}

fn num(args: &Value, key: &str, default: f64, max: f64) -> f64 {
    args.get(key).and_then(Value::as_f64).unwrap_or(default).clamp(0.0, max)
}

fn call(name: &str, args: &Value, shared: &Shared) -> Value {
    match name {
        "look" => {
            if let Some(e) = not_watching(shared) {
                return e;
            }
            if shared.latest_id() == 0 {
                shared.wait_for_frame_after(0, Duration::from_secs(3));
            }
            if let Some(e) = shared.last_error.lock().unwrap().clone() {
                return fail(format!("capture is failing: {e}"));
            }
            let frames = shared.frames.lock().unwrap();
            match frames.back() {
                // An unchanged screen keeps the last frame, so it is current even if old.
                Some(f) => ok(vec![
                    text(format!("frame #{} · {}x{} px · unchanged since {}", f.id, f.width, f.height, ago(f))),
                    image(f),
                ]),
                None => fail("no frame captured yet; try again in a second"),
            }
        }
        "recent" => {
            if let Some(e) = not_watching(shared) {
                return e;
            }
            let secs = num(args, "seconds", 30.0, 60.0);
            let max = num(args, "max_frames", 6.0, 12.0).max(1.0) as usize;
            let frames = shared.frames.lock().unwrap();
            let cutoff = Instant::now() - Duration::from_secs_f64(secs);
            let picked: Vec<&Frame> = frames.iter().filter(|f| f.at >= cutoff).collect();
            if picked.is_empty() {
                return match frames.back() {
                    Some(f) => ok(vec![
                        text(format!("Nothing changed in the last {secs:.0}s. Current frame #{} ({}):", f.id, ago(f))),
                        image(f),
                    ]),
                    None => fail("no frames captured yet"),
                };
            }
            let chosen = spread(&picked, max);
            let mut out = vec![text(format!(
                "{} changed frames in the last {secs:.0}s; showing {} (oldest first).",
                picked.len(),
                chosen.len()
            ))];
            for f in chosen {
                out.push(text(format!("frame #{} · {} · {}x{}", f.id, ago(f), f.width, f.height)));
                out.push(image(f));
            }
            ok(out)
        }
        "wait_for_change" => {
            if let Some(e) = not_watching(shared) {
                return e;
            }
            let timeout = num(args, "timeout_seconds", 30.0, 120.0);
            let settle = num(args, "settle_ms", 400.0, 5000.0);
            let since = shared.latest_id();
            if !shared.wait_for_frame_after(since, Duration::from_secs_f64(timeout)) {
                return ok(vec![text(format!("No change in {timeout:.0}s."))]);
            }
            // Let a burst of changes (typing, an animation) settle.
            // Capped, so a blinking cursor or a video can't hold the call open forever.
            let settle_until = Instant::now() + Duration::from_secs(3);
            let mut last = shared.latest_id();
            while Instant::now() < settle_until
                && shared.wait_for_frame_after(last, Duration::from_millis(settle as u64))
            {
                last = shared.latest_id();
            }
            let frames = shared.frames.lock().unwrap();
            let changed = frames.iter().filter(|f| f.id > since).count();
            let f = frames.back().unwrap();
            ok(vec![
                text(format!("Changed ({changed} frames since you asked). frame #{} · {}x{}", f.id, f.width, f.height)),
                image(f),
            ])
        }
        "say" => {
            let Some(t) = args.get("text").and_then(Value::as_str) else {
                return fail("text is required");
            };
            let secs = num(args, "seconds", 12.0, 600.0);
            shared.overlay.lock().unwrap().caption =
                Some((t.to_string(), Instant::now() + Duration::from_secs_f64(secs)));
            shared.repaint();
            ok(vec![text("shown")])
        }
        "point" => {
            let (Some(x), Some(y)) = (args.get("x").and_then(Value::as_f64), args.get("y").and_then(Value::as_f64))
            else {
                return fail("x and y are required");
            };
            let Some((w, h)) = shared.frames.lock().unwrap().back().map(|f| (f.width, f.height)) else {
                return fail("no frame yet; call look first");
            };
            let label = args.get("label").and_then(Value::as_str).unwrap_or("").to_string();
            let secs = num(args, "seconds", 8.0, 600.0);
            shared.overlay.lock().unwrap().markers.push(Marker {
                fx: (x / w as f64).clamp(0.0, 1.0) as f32,
                fy: (y / h as f64).clamp(0.0, 1.0) as f32,
                label,
                until: Instant::now() + Duration::from_secs_f64(secs),
            });
            shared.repaint();
            ok(vec![text("marked")])
        }
        "status" => {
            let region = *shared.region.lock().unwrap();
            let frames = shared.frames.lock().unwrap();
            let err = shared.last_error.lock().unwrap().clone();
            ok(vec![text(
                json!({
                    "watching": shared.watching.load(Ordering::Relaxed),
                    "hotkey": shared.hotkey_label,
                    "region_points": region.map(|r| json!({"x": r.x, "y": r.y, "w": r.w, "h": r.h, "scale": r.ppp})),
                    "frames_buffered": frames.len(),
                    "latest_frame": frames.back().map(|f| json!({"id": f.id, "age_s": f.at.elapsed().as_secs_f32(),
                        "width": f.width, "height": f.height,
                        "unix": f.wall.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)})),
                    "capture_error": err,
                })
                .to_string(),
            )])
        }
        other => fail(format!("unknown tool: {other}")),
    }
}

/// Pick up to `max` items spread evenly, always keeping the last.
fn spread<'a>(items: &[&'a Frame], max: usize) -> Vec<&'a Frame> {
    if items.len() <= max {
        return items.to_vec();
    }
    (0..max)
        .map(|i| items[(i * (items.len() - 1)) / (max - 1).max(1)])
        .collect()
}
