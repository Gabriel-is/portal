//! User settings, stored as JSON in the platform config folder. Never contains screen content.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub capture: Capture,
    pub privacy: Privacy,
    pub tokens: Tokens,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Capture {
    /// Captures per second while watching.
    pub fps: f32,
    /// Longest edge of a stored frame in pixels. Smaller = fewer tokens, less detail.
    pub max_edge: u32,
    pub jpeg_quality: u8,
    pub grayscale: bool,
    /// Frames older than this are dropped. Frames live in memory only, never on disk.
    pub keep_seconds: u32,
    pub max_frames: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Privacy {
    /// Find text on screen (on-device OCR) and black out anything that looks like a secret.
    pub redact_secrets: bool,
    /// If OCR is unavailable or fails, withhold the frame instead of sending it unredacted.
    pub fail_closed: bool,
    /// "accurate" catches small text; "fast" uses less CPU.
    pub ocr_level: String,
    /// Apps whose windows are blacked out (matched case-insensitively against the app name).
    pub blocked_apps: Vec<String>,
    /// Windows whose title contains any of these words are blacked out.
    pub blocked_title_words: Vec<String>,
    /// Extra regular expressions to treat as secrets.
    pub extra_secret_patterns: Vec<String>,
    /// Also black out email addresses.
    pub redact_emails: bool,
    /// Tell the agent window titles (not just app names) of what's in the frame.
    pub share_window_titles: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Tokens {
    /// How to estimate image tokens: "claude", "openai", "gemini" or "generic".
    pub model: String,
    /// Images estimated above this are scaled down before sending. 0 = no cap.
    pub max_tokens_per_image: u32,
    /// Stop sending images once this many estimated tokens were sent since the last reset. 0 = no budget.
    pub session_budget: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self { capture: Capture::default(), privacy: Privacy::default(), tokens: Tokens::default() }
    }
}

impl Default for Capture {
    fn default() -> Self {
        Self { fps: 4.0, max_edge: 1280, jpeg_quality: 75, grayscale: false, keep_seconds: 120, max_frames: 120 }
    }
}

impl Default for Privacy {
    fn default() -> Self {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect();
        Self {
            redact_secrets: true,
            fail_closed: true,
            ocr_level: "accurate".into(),
            blocked_apps: s(&[
                "1Password", "Bitwarden", "KeePassXC", "KeePass", "Keychain Access", "Passwords", "LastPass",
                "Dashlane", "Enpass", "Proton Pass", "NordPass", "Authy", "Credential Manager",
            ]),
            blocked_title_words: s(&["Incognito", "Private Browsing", "InPrivate"]),
            extra_secret_patterns: vec![],
            redact_emails: false,
            share_window_titles: true,
        }
    }
}

impl Default for Tokens {
    fn default() -> Self {
        Self { model: "claude".into(), max_tokens_per_image: 1600, session_budget: 0 }
    }
}

pub fn path() -> PathBuf {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    };
    base.unwrap_or_else(|| PathBuf::from(".")).join("portal").join("config.json")
}

impl Config {
    pub fn load() -> Self {
        match std::fs::read_to_string(path()) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
                eprintln!("portal: ignoring bad config {}: {e}", path().display());
                Config::default()
            }),
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let p = path();
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&p, serde_json::to_string_pretty(self).unwrap())
    }

    /// Clamp values to sane ranges.
    pub fn sanitize(&mut self) {
        let c = &mut self.capture;
        c.fps = c.fps.clamp(0.2, 15.0);
        c.max_edge = c.max_edge.clamp(256, 2560);
        c.jpeg_quality = c.jpeg_quality.clamp(30, 95);
        c.keep_seconds = c.keep_seconds.clamp(5, 900);
        c.max_frames = c.max_frames.clamp(1, 600);
        if !["accurate", "fast"].contains(&self.privacy.ocr_level.as_str()) {
            self.privacy.ocr_level = "accurate".into();
        }
        if !["claude", "openai", "gemini", "generic"].contains(&self.tokens.model.as_str()) {
            self.tokens.model = "generic".into();
        }
    }

    /// Changes from `self` to `new` that loosen privacy or the user's token budget.
    /// An agent may make these only with the user's on-screen approval.
    pub fn loosening(&self, new: &Config) -> Vec<String> {
        let (a, b) = (&self.privacy, &new.privacy);
        let mut out = vec![];
        if a.redact_secrets && !b.redact_secrets {
            out.push("turn off secret redaction".into());
        }
        if a.fail_closed && !b.fail_closed {
            out.push("send frames even when OCR fails".into());
        }
        if a.ocr_level == "accurate" && b.ocr_level == "fast" {
            out.push("use faster, less thorough OCR".into());
        }
        if a.redact_emails && !b.redact_emails {
            out.push("stop hiding email addresses".into());
        }
        if !a.share_window_titles && b.share_window_titles {
            out.push("share window titles".into());
        }
        let removed = |old: &[String], new: &[String]| -> Vec<String> {
            old.iter().filter(|x| !new.iter().any(|y| y.eq_ignore_ascii_case(x))).cloned().collect()
        };
        for x in removed(&a.blocked_apps, &b.blocked_apps) {
            out.push(format!("unblock app \"{x}\""));
        }
        for x in removed(&a.blocked_title_words, &b.blocked_title_words) {
            out.push(format!("unblock windows titled \"{x}\""));
        }
        for x in removed(&a.extra_secret_patterns, &b.extra_secret_patterns) {
            out.push(format!("drop secret pattern {x}"));
        }
        if new.capture.keep_seconds > self.capture.keep_seconds {
            out.push(format!("keep frames {}s instead of {}s", new.capture.keep_seconds, self.capture.keep_seconds));
        }
        let (ob, nb) = (self.tokens.session_budget, new.tokens.session_budget);
        if ob > 0 && (nb == 0 || nb > ob) {
            out.push(if nb == 0 { "remove the token budget".into() } else { format!("raise the token budget to {nb}") });
        }
        let (oc, nc) = (self.tokens.max_tokens_per_image, new.tokens.max_tokens_per_image);
        if oc > 0 && (nc == 0 || nc > oc) {
            out.push(format!("raise the per-image token cap to {}", if nc == 0 { "unlimited".into() } else { nc.to_string() }));
        }
        out
    }
}

/// Apply a JSON merge patch (RFC 7386 style) to the config.
pub fn merge(base: &Config, patch: &serde_json::Value) -> Result<Config, String> {
    let mut v = serde_json::to_value(base).unwrap();
    merge_value(&mut v, patch);
    let mut c: Config = serde_json::from_value(v).map_err(|e| format!("invalid settings: {e}"))?;
    for p in &c.privacy.extra_secret_patterns {
        regex::Regex::new(p).map_err(|e| format!("bad pattern {p}: {e}"))?;
    }
    c.sanitize();
    Ok(c)
}

fn merge_value(a: &mut serde_json::Value, b: &serde_json::Value) {
    match (a, b) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            for (k, v) in b {
                merge_value(a.entry(k.clone()).or_insert(serde_json::Value::Null), v);
            }
        }
        (a, b) => *a = b.clone(),
    }
}
