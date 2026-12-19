//! Sent-to-AI log: when the user turns it on, a copy of every tool result portal sends to an
//! agent, exactly as sent (already filtered: nothing unredacted ever reaches this folder).
//! One JSON line per call in `sent/YYYY-MM-DD.jsonl`, images beside it as JPEGs. Off by
//! default; the hourly sweep drops days past `log.keep_days` and the oldest files past
//! `log.max_mb`.

use crate::config::Config;
use base64::Engine;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub fn dir() -> PathBuf {
    crate::config::path().parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(".")).join("sent")
}

static SEQ: AtomicU64 = AtomicU64::new(0);

/// One logged call, as the Sent to AI tab shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub time: String,
    pub tool: String,
    pub client: String,
    pub error: bool,
    pub text: Vec<String>,
    /// Image file names in `dir()`; a file may be gone once the sweep has run.
    pub images: Vec<String>,
}

/// Log one `tools/call` result if the log is on. Errors and "went private" replies are a
/// single line with no content.
pub fn record(cfg: &Config, client: &str, tool: &str, result: &Value) {
    if cfg.log.enabled {
        if let Err(e) = record_in(&dir(), client, tool, result) {
            eprintln!("portal: sent-to-AI log: {e}");
        }
    }
}

fn record_in(dir: &Path, client: &str, tool: &str, result: &Value) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?;
    let now = chrono::Local::now();
    let day = now.format("%Y-%m-%d").to_string();
    let content: Vec<&Value> = result.get("content").and_then(Value::as_array).into_iter().flatten().collect();
    let error = result.get("isError").and_then(Value::as_bool).unwrap_or(false);
    let private = content.iter().any(|c| c.get("text").and_then(Value::as_str).is_some_and(|t| t.starts_with("User went private")));
    let (mut text, mut images) = (vec![], vec![]);
    if !error && !private {
        for c in content {
            match c.get("type").and_then(Value::as_str) {
                Some("text") => text.push(c.get("text").and_then(Value::as_str).unwrap_or("").to_string()),
                Some("image") => {
                    let Some(data) = c.get("data").and_then(Value::as_str) else { continue };
                    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else { continue };
                    let n = SEQ.fetch_add(1, Ordering::Relaxed);
                    let name = format!("{}_{n}.jpg", now.format("%Y-%m-%d_%H%M%S_%3f"));
                    std::fs::write(dir.join(&name), bytes)?;
                    images.push(name);
                }
                _ => {}
            }
        }
    }
    let line = json!({
        "time": now.format("%Y-%m-%d %H:%M:%S").to_string(),
        "tool": tool, "client": client, "error": error, "private": private,
        "text": text, "images": images,
    });
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(format!("{day}.jsonl")))?;
    writeln!(f, "{line}")
}

/// Newest first, at most `limit` entries.
pub fn list(limit: usize) -> Vec<Entry> {
    list_in(&dir(), limit)
}

fn list_in(dir: &Path, limit: usize) -> Vec<Entry> {
    let mut days: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    days.sort();
    let mut out = vec![];
    for day in days.iter().rev() {
        let Ok(s) = std::fs::read_to_string(day) else { continue };
        for line in s.lines().rev() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            let strs = |k: &str| -> Vec<String> {
                v.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(String::from).collect()
            };
            let mut text = strs("text");
            if v.get("private").and_then(Value::as_bool) == Some(true) {
                text = vec!["User went private (nothing was sent).".into()];
            }
            out.push(Entry {
                time: v.get("time").and_then(Value::as_str).unwrap_or("").into(),
                tool: v.get("tool").and_then(Value::as_str).unwrap_or("").into(),
                client: v.get("client").and_then(Value::as_str).unwrap_or("").into(),
                error: v.get("error").and_then(Value::as_bool).unwrap_or(false),
                text,
                images: strs("images"),
            });
            if out.len() >= limit {
                return out;
            }
        }
    }
    out
}

/// Bytes the log uses on disk.
pub fn size() -> u64 {
    size_in(&dir())
}

fn size_in(dir: &Path) -> u64 {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()
}

/// Delete everything in the log.
pub fn clear() {
    let _ = std::fs::remove_dir_all(dir());
}

/// Drop days older than `keep_days`, then the oldest files until under `max_mb`.
/// Returns how many files it removed.
pub fn sweep(cfg: &Config) -> usize {
    let today = chrono::Local::now().date_naive();
    sweep_in(&dir(), cfg.log.keep_days, cfg.log.max_mb, today)
}

fn sweep_in(dir: &Path, keep_days: u32, max_mb: u32, today: chrono::NaiveDate) -> usize {
    let mut files: Vec<(String, u64)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some((e.file_name().to_string_lossy().into_owned(), e.metadata().ok()?.len())))
        .collect();
    // Names start with the date, so sorting by name is oldest first.
    files.sort();
    let mut n = 0;
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    let cap = max_mb as u64 * 1024 * 1024;
    for (name, len) in &files {
        let day = name.get(..10).and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        let expired = keep_days > 0 && day.is_some_and(|d| (today - d).num_days() >= keep_days as i64);
        let over = max_mb > 0 && total > cap;
        if (expired || over) && std::fs::remove_file(dir.join(name)).is_ok() {
            total -= len;
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("portal_sentlog_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn records_text_and_images_and_lists_newest_first() {
        let d = tmp("rec");
        let img = base64::engine::general_purpose::STANDARD.encode([0xFFu8, 0xD8, 0xFF]);
        record_in(&d, "claude-code", "look", &json!({"content": [{"type":"text","text":"frame #1"},{"type":"image","data":img}]})).unwrap();
        record_in(&d, "codex", "status", &json!({"content": [{"type":"text","text":"ok"}]})).unwrap();
        let l = list_in(&d, 10);
        assert_eq!(l.len(), 2);
        assert_eq!((l[0].tool.as_str(), l[0].client.as_str()), ("status", "codex"));
        assert_eq!(l[1].text, vec!["frame #1"]);
        assert_eq!(l[1].images.len(), 1);
        assert_eq!(std::fs::read(d.join(&l[1].images[0])).unwrap(), vec![0xFF, 0xD8, 0xFF]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn errors_and_private_replies_keep_no_content() {
        let d = tmp("err");
        record_in(&d, "c", "look", &json!({"content": [{"type":"text","text":"secret-ish detail"}], "isError": true})).unwrap();
        record_in(&d, "c", "look", &json!({"content": [{"type":"text","text":"User went private."}]})).unwrap();
        let l = list_in(&d, 10);
        assert!(l[1].error && l[1].text.is_empty());
        assert_eq!(l[0].text, vec!["User went private (nothing was sent)."]);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn sweep_drops_old_days_and_keeps_today() {
        let d = tmp("sweep");
        std::fs::create_dir_all(&d).unwrap();
        for f in ["2026-12-01.jsonl", "2026-12-01_100000_000_0.jpg", "2026-12-17.jsonl", "2026-12-18.jsonl"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        assert_eq!(sweep_in(&d, 3, 200, today), 2);
        assert!(d.join("2026-12-17.jsonl").exists() && d.join("2026-12-18.jsonl").exists());
        // Over the size cap, the oldest go first.
        std::fs::write(d.join("2026-12-17_1_0.jpg"), vec![0u8; 2 * 1024 * 1024]).unwrap();
        assert!(sweep_in(&d, 0, 1, today) >= 1);
        assert!(!d.join("2026-12-17_1_0.jpg").exists() && d.join("2026-12-18.jsonl").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
