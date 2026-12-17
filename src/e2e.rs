//! Test seams for the end-to-end harness (`tests/e2e.sh`). Only compiled with
//! `--features e2e`, so release builds never contain them.
//!
//! - `PORTAL_E2E_SCREEN=<png>`: every capture returns this image (re-read each time, so the
//!   harness can swap it) instead of the real screen. The real screen is never captured.
//! - `PORTAL_E2E_WINDOWS=<json>`: the window list, instead of the real desktop's, so no
//!   real app names or titles reach the harness. Default: no windows.
//! - `PORTAL_E2E_SPEECH=<file>`: lines appended to it are handled as transcribed speech,
//!   with listening switched on as if the user had pressed the hotkey.

use crate::state::Shared;
use std::sync::Arc;

pub fn screen() -> Option<Result<image::RgbaImage, String>> {
    let p = std::env::var_os("PORTAL_E2E_SCREEN")?;
    Some(image::open(&p).map(|i| i.to_rgba8()).map_err(|e| format!("e2e screen: {e}")))
}

/// The fake window list. `PORTAL_E2E_WINDOWS=fail` acts as if the system couldn't list them.
pub fn windows() -> Option<Result<Vec<crate::privacy::Win>, String>> {
    if std::env::var_os("PORTAL_E2E_SCREEN").is_none() {
        return None;
    }
    let Ok(j) = std::env::var("PORTAL_E2E_WINDOWS") else { return Some(Ok(vec![])) };
    if j == "fail" {
        return Some(Err("couldn't list windows".into()));
    }
    let v: Vec<serde_json::Value> = serde_json::from_str(&j).unwrap_or_default();
    Some(Ok(
        v.iter()
            .map(|w| {
                let f = |k: &str| w.get(k).and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                let s = |k: &str| w.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
                crate::privacy::Win { x: f("x"), y: f("y"), w: f("w"), h: f("h"), focused: w.get("focused").and_then(|x| x.as_bool()).unwrap_or(false), app: s("app"), title: s("title"), blocked: false, opaque: w.get("opaque").and_then(|x| x.as_bool()).unwrap_or(true) }
            })
            .collect(),
    ))
}

pub fn spawn(sh: Arc<Shared>) {
    let Some(path) = std::env::var_os("PORTAL_E2E_SPEECH") else { return };
    sh.ears.on.store(true, std::sync::atomic::Ordering::Relaxed);
    std::thread::spawn(move || {
        let mut seen = 0usize;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let Ok(all) = std::fs::read_to_string(&path) else { continue };
            let lines: Vec<&str> = all.lines().collect();
            for l in lines.iter().skip(seen) {
                if !l.trim().is_empty() {
                    crate::listen::handle(&sh, l);
                }
            }
            seen = lines.len();
        }
    });
}
