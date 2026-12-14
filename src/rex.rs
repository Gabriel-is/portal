//! Rex panes as sources: portal reads a terminal pane's text through the `rex` command
//! instead of its pixels. Far fewer tokens, redaction runs on the text itself, and it works
//! while the pane is covered or on another Space. Only the user adds panes (in the picker).

use crate::state::{AppInView, Frame, Shared};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// Lines of a pane sent to the agent: the bottom of the screen, where the action is.
const TAIL: usize = 80;

#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub id: String,
    pub title: String,
}

/// The rex command. Apps opened from the Dock get a bare PATH, so look in the usual places.
fn bin() -> Option<PathBuf> {
    static BIN: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    BIN.get_or_init(|| {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        let mut c: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).map(|d| d.join("rex")).collect())
            .unwrap_or_default();
        c.extend([
            home.join("Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/Rex Server.app/Contents/MacOS/rex"),
            PathBuf::from("/opt/homebrew/bin/rex"),
            PathBuf::from("/usr/local/bin/rex"),
            home.join(".local/bin/rex"),
        ]);
        c.into_iter().find(|p| p.is_file())
    })
    .clone()
}

pub fn available() -> bool {
    bin().is_some()
}

fn run(args: &[&str]) -> Option<String> {
    // Never start a Rex server just because portal asked.
    let out = Command::new(bin()?).args(args).arg("--autostart=false").output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

static LIST: Mutex<Option<(Instant, Vec<Pane>)>> = Mutex::new(None);
static REFRESHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Terminal panes in every Rex session, with their titles. Returns the cached list at once
/// and refreshes it in the background when it's a few seconds old, so the UI never waits on
/// the rex command. The first call waits for the first list.
pub fn panes() -> Vec<Pane> {
    let cached = LIST.lock().unwrap().clone();
    match cached {
        Some((at, p)) => {
            if at.elapsed() > Duration::from_secs(4) && !REFRESHING.swap(true, Ordering::Relaxed) {
                std::thread::spawn(|| {
                    let p = list();
                    *LIST.lock().unwrap() = Some((Instant::now(), p));
                    REFRESHING.store(false, Ordering::Relaxed);
                });
            }
            p
        }
        None => {
            let p = list();
            *LIST.lock().unwrap() = Some((Instant::now(), p.clone()));
            p
        }
    }
}

fn list() -> Vec<Pane> {
    let mut out = vec![];
    let json = |args: &[&str]| run(args).and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
    let sessions: Vec<String> = json(&["ls", "--json"])
        .map(|v| v["sessions"].as_array().into_iter().flatten().filter_map(|s| s["session_id"].as_str().map(String::from)).collect())
        .unwrap_or_default();
    for sid in sessions {
        let Some(v) = json(&["block", "ls", "-s", &sid, "--json"]) else { continue };
        for b in v["blocks"].as_array().into_iter().flatten() {
            let (Some(id), Some(flavor)) = (b["block_id"].as_str(), b["flavor"].as_str()) else { continue };
            if !flavor.contains("terminal") {
                continue;
            }
            let title = run(&["block", "call", "-b", id, "title"])
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .and_then(|t| t["title"].as_str().map(String::from))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| b["label"].as_str().unwrap_or("terminal").to_string());
            out.push(Pane { id: id.to_string(), title });
        }
    }
    out
}

fn capture(id: &str) -> Option<Vec<String>> {
    let s = run(&["capture", "-b", id, "--trim", "--unwrap"])?;
    let lines: Vec<String> = s.lines().map(|l| l.trim_end().to_string()).collect();
    Some(lines[lines.len().saturating_sub(TAIL)..].to_vec())
}

static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// Read each picked pane about once a second while watching; store a text-only frame when
/// its text changed. Panes whose title contains a blocked word are skipped.
pub fn watch(shared: &Shared, cfg: &crate::config::Config) {
    let picked = shared.rex_panes.lock().unwrap().clone();
    if picked.is_empty() {
        return;
    }
    {
        let mut last = LAST.lock().unwrap();
        if last.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) {
            return;
        }
        *last = Some(Instant::now());
    }
    let words: Vec<String> = cfg.privacy.blocked_title_words.iter().filter(|w| !w.trim().is_empty()).map(|w| w.to_lowercase()).collect();
    let live = panes();
    let mut gone = vec![];
    for p in &picked {
        let Some(now) = live.iter().find(|l| l.id == p.id) else {
            gone.push(p.id.clone());
            continue;
        };
        let title_lc = now.title.to_lowercase();
        if words.iter().any(|w| title_lc.contains(w.as_str())) {
            continue;
        }
        let Some(raw) = capture(&p.id) else { continue };
        let source = Some(format!("Rex pane: {}", now.title));
        let det = shared.detector.read().unwrap();
        let mut hidden = 0;
        let text: Vec<String> = raw
            .iter()
            .map(|l| {
                let lc = l.to_lowercase();
                let s = if words.iter().any(|w| lc.contains(w.as_str())) { "[REDACTED]".to_string() } else { det.scrub(l) };
                if s != *l {
                    hidden += 1;
                }
                s
            })
            .collect();
        drop(det);
        let sig: Vec<u8> = {
            use sha2::Digest;
            sha2::Sha256::digest(text.join("\n").as_bytes()).to_vec()
        };
        if shared.frames.lock().unwrap().iter().rev().find(|f| f.source == source).is_some_and(|f| f.sig == sig) {
            continue;
        }
        let frame = Frame {
            id: shared.next_id.fetch_add(1, Ordering::Relaxed),
            at: Instant::now(),
            width: 0,
            height: 0,
            jpeg: vec![],
            sig,
            text: Some(text),
            apps: vec![AppInView { app: "Rex".into(), title: if cfg.privacy.share_window_titles { now.title.clone() } else { String::new() }, share: 1.0, focused: false }],
            hidden_secrets: hidden,
            hidden_windows: 0,
            hidden_rules: if hidden > 0 { vec![("text-scrub", hidden)] } else { vec![] },
            source,
            trigger: "text",
        };
        shared.frames.lock().unwrap().push_back(frame);
        shared.new_frame.notify_all();
    }
    if !gone.is_empty() {
        shared.rex_panes.lock().unwrap().retain(|p| !gone.contains(&p.id));
        shared.repaint();
    }
}

#[cfg(test)]
mod tests {
    /// Needs a running Rex: lists panes and reads the first one.
    #[test]
    #[ignore]
    fn reads_a_pane() {
        let p = super::panes();
        assert!(!p.is_empty(), "no Rex panes found");
        let text = super::capture(&p[0].id).expect("capture");
        println!("{} panes; first {:?} has {} lines", p.len(), p[0].title, text.len());
    }
}
