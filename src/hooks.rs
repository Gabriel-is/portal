//! Event hooks: when portal reports something (a screenshot, a checklist tick, going private,
//! activity in the frame), run the user's command or POST the event to a URL on this machine.
//! A cheap watcher (a small model, a script) can then decide what's worth waking a main
//! session for. Events carry what `next_input` carries: never pixels or screen text.

use crate::config::Hook;
use crate::state::InputEvent;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Hooks still running, by index, so a slow command never piles up copies of itself.
static BUSY: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn wants(h: &Hook, kind: &str) -> bool {
    h.on.iter().any(|e| e == "*" || e == kind)
}

pub fn fire(hooks: &[Hook], e: &InputEvent) {
    for h in hooks.iter().filter(|h| wants(h, &e.kind)) {
        let key = format!("{}|{}", h.run, h.url);
        {
            let mut busy = BUSY.lock().unwrap();
            if busy.contains(&key) {
                continue;
            }
            busy.push(key.clone());
        }
        let (h, json) = (h.clone(), serde_json::to_string(e).unwrap_or_default());
        let kind = e.kind.clone();
        std::thread::spawn(move || {
            if !h.run.trim().is_empty() {
                if let Err(err) = run(&h.run, &kind, &json) {
                    eprintln!("portal: hook `{}` failed: {err}", h.run);
                }
            }
            if !h.url.is_empty() && crate::config::local_url(&h.url) {
                let agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(5))).build().new_agent();
                if let Err(err) = agent.post(&h.url).header("Content-Type", "application/json").send(json.as_bytes()) {
                    eprintln!("portal: hook POST to {} failed: {err}", h.url);
                }
            }
            BUSY.lock().unwrap().retain(|k| *k != key);
        });
    }
}

/// Run a hook command with the event as JSON on stdin and in PORTAL_EVENT; killed after 30 s.
fn run(cmd: &str, kind: &str, json: &str) -> Result<(), String> {
    let mut c = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", cmd]);
        c
    } else {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", cmd]);
        c
    };
    let mut child = c
        .env("PORTAL_EVENT", json)
        .env("PORTAL_EVENT_KIND", kind)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(json.as_bytes());
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(s)) => return Err(format!("exited with {s}")),
            Ok(None) if Instant::now() > deadline => {
                let _ = child.kill();
                return Err("still running after 30 s; stopped it".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_a_command_with_the_event() {
        let dir = std::env::temp_dir().join(format!("portal-hook-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let out = dir.join("event.json");
        let e = InputEvent { id: 7, at_ms: 1, kind: "screenshot".into(), text: "800×600 screenshot".into(), path: None, machine: "test".into(), app: None };
        let hook = Hook { on: vec!["screenshot".into()], run: format!("cat > '{}'", out.display()), url: String::new() };
        assert!(!wants(&hook, "checklist"));
        fire(&[hook], &e);
        for _ in 0..100 {
            if std::fs::read_to_string(&out).is_ok_and(|s| s.contains("\"id\":7")) {
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("hook did not write the event");
    }
}
