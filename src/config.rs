//! User settings, stored as JSON in the platform config folder. Never contains screen content.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Config {
    pub capture: Capture,
    pub privacy: Privacy,
    pub tokens: Tokens,
    pub hotkeys: Hotkeys,
    pub ui: Ui,
    pub frame: FrameStyle,
    pub shots: Shots,
    pub listen: Listen,
    /// Sent-to-AI log: a copy on disk of what portal sent to agents. Off by default.
    pub log: Log,
    /// Commands to run or local URLs to POST to when something happens (a screenshot, a
    /// checklist tick, going private, activity in the frame). Only the user's own machine.
    pub hooks: Vec<Hook>,
}

/// One event hook. The event goes to the command as JSON on stdin (and in PORTAL_EVENT),
/// or as a JSON POST to a URL on this machine (localhost only).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct Hook {
    /// Event kinds: screenshot, checklist, private, activity, app_switch, or "*" for all.
    pub on: Vec<String>,
    /// Shell command (sh -c on Mac, cmd /C on Windows). Empty for none.
    pub run: String,
    /// http://127.0.0.1:PORT/path or http://localhost:PORT/path. Empty for none.
    pub url: String,
}

pub const HOOK_EVENTS: &[&str] = &["screenshot", "checklist", "private", "activity", "app_switch", "*"];

/// True for a URL on this machine (hooks never send events off it).
pub fn local_url(u: &str) -> bool {
    let rest = u.strip_prefix("http://").unwrap_or("");
    let host = rest.split(['/', '?']).next().unwrap_or("");
    let host = host.rsplit_once(':').map(|(h, p)| if p.chars().all(|c| c.is_ascii_digit()) { h } else { host }).unwrap_or(host);
    matches!(host, "127.0.0.1" | "localhost" | "[::1]")
}

/// Listening (the mic, transcribed on this machine) and privacy by voice.
/// Listening itself is never stored here: it starts off at every launch.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Listen {
    /// Speech model: "tiny.en", "base.en" or "small.en". Downloaded once, after the user agrees.
    pub model: String,
    /// Seconds of transcribed speech kept in memory for agents. Audio itself is never kept.
    pub keep_seconds: u32,
    /// Say one to stop watching and listening at once.
    pub dark_phrases: Vec<String>,
    /// Say one to stop listening only.
    pub ears_off_phrases: Vec<String>,
    /// Say one to stop watching only.
    pub eyes_off_phrases: Vec<String>,
    /// Say one to turn both back on (the wake word is required).
    pub back_phrases: Vec<String>,
}

impl Default for Listen {
    fn default() -> Self {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect();
        Self {
            model: "base.en".into(),
            keep_seconds: 300,
            dark_phrases: v(&["portal, go dark", "private for a minute"]),
            ears_off_phrases: v(&["don't listen"]),
            eyes_off_phrases: v(&["don't watch"]),
            back_phrases: v(&["portal, I'm back"]),
        }
    }
}

/// The Sent-to-AI log (Settings → Sent to AI).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Log {
    /// Keep a copy of every tool result sent to an agent (images and text, already filtered).
    pub enabled: bool,
    /// Delete days older than this. 0 keeps them until the size cap.
    pub keep_days: u32,
    /// Drop the oldest files past this many MB.
    pub max_mb: u32,
}

impl Default for Log {
    fn default() -> Self {
        Self { enabled: false, keep_days: 3, max_mb: 200 }
    }
}

/// Screenshots you take yourself (the ShareX-style hotkeys) and ones an agent asks for.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Shots {
    /// Folder for saved captures. "~" means your home folder.
    pub folder: String,
    /// "png" or "jpg".
    pub format: String,
    /// Delete portal's own captures older than this many days. 0 keeps them forever.
    pub expire_days: u32,
    /// Black out secrets and blocked apps in saved captures too.
    pub redact: bool,
    /// Region screenshot, then save and copy the image.
    pub region_hotkey: String,
    /// Region screenshot, then save and copy just the file path.
    pub region_path_hotkey: String,
}

impl Default for Shots {
    fn default() -> Self {
        Self {
            folder: if cfg!(windows) { "~/Pictures/portal".into() } else { "~/Pictures/portal".into() },
            format: "png".into(),
            expire_days: 0,
            redact: true,
            region_hotkey: "Alt+Enter".into(),
            region_path_hotkey: "Ctrl+Alt+Enter".into(),
        }
    }
}

impl Shots {
    pub fn dir(&self) -> PathBuf {
        match self.folder.strip_prefix('~') {
            Some(rest) => {
                let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).unwrap_or_default();
                PathBuf::from(home).join(rest.trim_start_matches(['/', '\\']))
            }
            None => PathBuf::from(&self.folder),
        }
    }
}

/// How the frame looks in each mode. The watching indicator can't be made invisible:
/// width and intensity have floors so you always know when you're being watched.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct FrameStyle {
    /// Border colour while capturing, "#RRGGBB".
    pub watch_color: String,
    /// Border colour while paused.
    pub paused_color: String,
    /// Colour of the agent's messages and markers.
    pub agent_color: String,
    /// Border width in points (2–12).
    pub border_width: f32,
    /// Border opacity while watching (0.6–1.0).
    pub intensity: f32,
    /// "none", "glow" (soft halo) or "pulse" (gently breathing glow) while watching.
    pub effect: String,
    /// Smoked-glass background while paused.
    pub glass: bool,
    /// How the frame looks while paused: "full" (title bar and tint), "border" (a thin line;
    /// the title bar shows when the pointer is over it) or "hidden" (nothing until the pointer
    /// reaches the title bar). Clicks pass through a paused frame's inside unless "full".
    pub when_paused: String,
    /// Where the title bar goes: "auto" (top; below the frame when the frame touches the top
    /// of the screen; a small floating pill when it touches both), "top", "bottom" or "pill".
    pub bar: String,
    /// Show the frame on every Space (macOS desktops), not just the one it was opened on.
    pub all_spaces: bool,
}

impl Default for FrameStyle {
    fn default() -> Self {
        Self {
            watch_color: "#FF453A".into(),
            paused_color: "#5BA1E8".into(),
            agent_color: "#FFD60A".into(),
            border_width: 3.0,
            intensity: 1.0,
            effect: "glow".into(),
            glass: true,
            when_paused: "full".into(),
            bar: "auto".into(),
            all_spaces: false,
        }
    }
}

/// Parse "#RRGGBB" into RGB.
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// Global shortcuts, e.g. "Ctrl+Alt+Cmd+P". Empty disables one.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hotkeys {
    /// Start or pause capture.
    pub toggle_watch: String,
    /// Hide or show the frame (hiding also pauses capture).
    pub toggle_visible: String,
    /// Switch between outlining hidden areas (testing) and a small count (normal).
    pub toggle_hidden_view: String,
    /// Start or stop listening.
    pub toggle_listen: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        if cfg!(target_os = "macos") {
            Self { toggle_watch: "Ctrl+Alt+Cmd+P".into(), toggle_visible: "Ctrl+Alt+Cmd+H".into(), toggle_hidden_view: "Ctrl+Alt+Cmd+O".into(), toggle_listen: "Ctrl+Alt+Cmd+L".into() }
        } else {
            Self { toggle_watch: "Ctrl+Alt+Shift+P".into(), toggle_visible: "Ctrl+Alt+Shift+H".into(), toggle_hidden_view: "Ctrl+Alt+Shift+O".into(), toggle_listen: "Ctrl+Alt+Shift+L".into() }
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Ui {
    /// "dark" (default) or "light".
    pub theme: String,
    /// Check GitHub releases for updates once a day.
    pub check_updates: bool,
    /// Last version whose "What's new" the user has seen.
    pub seen_version: String,
    /// Whether the first-run "How portal works" has been shown.
    pub onboarded: bool,
    /// Show the token meter in the title bar.
    pub token_meter: bool,
    /// How hidden areas show while watching: "count" (a small "● 3 hidden" in the title bar)
    /// or "outline" (testing mode: an outline on each area with the rule that hid it).
    pub hidden_view: String,
}

impl Default for Ui {
    fn default() -> Self {
        Self { theme: "dark".into(), check_updates: true, seen_version: String::new(), onboarded: false, token_meter: true, hidden_view: "count".into() }
    }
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
    /// "activity" (default: capture when you click, type, scroll, switch apps or the frame
    /// visibly changes; about one cheap check a second otherwise), "continuous" (every tick,
    /// at `fps`) or "click" (one frame shortly after each click in the frame).
    pub mode: String,
    /// What counts as activity: click, typing, scroll, motion, app_switch.
    pub triggers: Vec<String>,
    /// Share of the frame that must change to count as motion while idle (0.005–0.5).
    pub motion_threshold: f32,
    /// After a burst of activity, wait this long for things to settle, then keep one frame.
    pub settle_ms: u32,
}

pub const CAPTURE_MODES: &[&str] = &["activity", "continuous", "click"];
pub const TRIGGERS: &[&str] = &["click", "typing", "scroll", "motion", "app_switch"];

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

impl Default for Capture {
    fn default() -> Self {
        Self {
            fps: 4.0,
            max_edge: 1280,
            jpeg_quality: 75,
            grayscale: false,
            keep_seconds: 120,
            max_frames: 120,
            mode: "activity".into(),
            triggers: TRIGGERS.iter().map(|s| s.to_string()).collect(),
            motion_threshold: 0.02,
            settle_ms: 600,
        }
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

/// Unix permission bits for portal's own settings files; no-op elsewhere.
pub fn private_mode(p: &std::path::Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode));
    }
    let _ = (p, mode);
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

    /// Writes the settings, readable by this user only (they name your hooks and the
    /// apps and patterns you hide).
    pub fn save(&self) -> std::io::Result<()> {
        let p = path();
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
            private_mode(dir, 0o700);
        }
        std::fs::write(&p, serde_json::to_string_pretty(self).unwrap())?;
        private_mode(&p, 0o600);
        Ok(())
    }

    /// Clamp values to sane ranges.
    pub fn sanitize(&mut self) {
        let c = &mut self.capture;
        c.fps = c.fps.clamp(0.2, 15.0);
        c.max_edge = c.max_edge.clamp(256, 2560);
        c.jpeg_quality = c.jpeg_quality.clamp(30, 95);
        c.keep_seconds = c.keep_seconds.clamp(5, 900);
        c.max_frames = c.max_frames.clamp(1, 600);
        if !CAPTURE_MODES.contains(&c.mode.as_str()) {
            c.mode = "activity".into();
        }
        c.triggers.retain(|t| TRIGGERS.contains(&t.as_str()));
        c.triggers.dedup();
        c.motion_threshold = if c.motion_threshold.is_finite() { c.motion_threshold.clamp(0.005, 0.5) } else { 0.02 };
        c.settle_ms = c.settle_ms.clamp(150, 5000);
        for h in &mut self.hooks {
            h.on.retain(|e| HOOK_EVENTS.contains(&e.as_str()));
            if !h.url.is_empty() && !local_url(&h.url) {
                eprintln!("portal: hook URL {} ignored: hooks only send to this machine (http://127.0.0.1:PORT/...)", h.url);
                h.url.clear();
            }
        }
        self.hooks.retain(|h| !h.on.is_empty() && (!h.run.trim().is_empty() || !h.url.is_empty()));
        if !["accurate", "fast"].contains(&self.privacy.ocr_level.as_str()) {
            self.privacy.ocr_level = "accurate".into();
        }
        let f = &mut self.frame;
        let d = FrameStyle::default();
        f.border_width = f.border_width.clamp(2.0, 12.0);
        f.intensity = f.intensity.clamp(0.6, 1.0);
        if !["none", "glow", "pulse"].contains(&f.effect.as_str()) {
            f.effect = d.effect;
        }
        if !["count", "outline"].contains(&self.ui.hidden_view.as_str()) {
            self.ui.hidden_view = "count".into();
        }
        let f = &mut self.frame;
        if !["full", "border", "hidden"].contains(&f.when_paused.as_str()) {
            f.when_paused = d.when_paused.clone();
        }
        if !["auto", "top", "bottom", "pill"].contains(&f.bar.as_str()) {
            f.bar = d.bar.clone();
        }
        for (c, def) in [(&mut f.watch_color, d.watch_color), (&mut f.paused_color, d.paused_color), (&mut f.agent_color, d.agent_color)] {
            if parse_hex(c).is_none() {
                *c = def;
            }
        }
        let l = &mut self.listen;
        if !crate::listen::MODELS.iter().any(|(m, _)| *m == l.model) {
            l.model = Listen::default().model;
        }
        l.keep_seconds = l.keep_seconds.clamp(10, 3600);
        if l.dark_phrases.iter().all(|p| p.trim().is_empty()) {
            // There is always a way to go dark by voice.
            l.dark_phrases = Listen::default().dark_phrases;
        }
        if self.shots.format != "jpg" {
            self.shots.format = "png".into();
        }
        if self.shots.folder.trim().is_empty() {
            self.shots.folder = Shots::default().folder;
        }
        if self.ui.theme != "light" {
            self.ui.theme = "dark".into();
        }
        if !["claude", "openai", "gemini", "generic"].contains(&self.tokens.model.as_str()) {
            self.tokens.model = "generic".into();
        }
    }

    /// Changes from `self` to `new` that an agent may never make, only the user in Settings
    /// or the settings file. Agents get an allowlist: privacy, capture, Listen's phrases and
    /// speech time, the token budgets, screenshot redaction, the title bar and the paused
    /// look, and URL hooks. Loosening any of those still needs the user's OK (`loosening`).
    pub fn agent_refused(&self, new: &Config) -> Vec<String> {
        const ALLOWED: &[&str] = &[
            "privacy.",
            "capture.",
            "listen.keep_seconds",
            "listen.dark_phrases",
            "listen.ears_off_phrases",
            "listen.eyes_off_phrases",
            "listen.back_phrases",
            "tokens.session_budget",
            "tokens.max_tokens_per_image",
            "shots.redact",
            "frame.bar",
            "frame.when_paused",
            "log.",
        ];
        fn leaves(v: &serde_json::Value, at: String, out: &mut Vec<(String, serde_json::Value)>) {
            match v {
                serde_json::Value::Object(m) => {
                    for (k, x) in m {
                        leaves(x, if at.is_empty() { k.clone() } else { format!("{at}.{k}") }, out);
                    }
                }
                _ => out.push((at, v.clone())),
            }
        }
        let (mut a, mut b) = (vec![], vec![]);
        let mut old = serde_json::to_value(self).unwrap_or_default();
        let mut newv = serde_json::to_value(new).unwrap_or_default();
        // Hooks are checked one by one below.
        old.as_object_mut().map(|o| o.remove("hooks"));
        newv.as_object_mut().map(|o| o.remove("hooks"));
        leaves(&old, String::new(), &mut a);
        leaves(&newv, String::new(), &mut b);
        let mut out = vec![];
        for (path, v) in &b {
            let was = a.iter().find(|(p, _)| p == path).map(|(_, v)| v);
            if was != Some(v) && !ALLOWED.iter().any(|ok| if ok.ends_with('.') { path.starts_with(ok) } else { path == ok }) {
                out.push(format!("change {path}"));
            }
        }
        for h in new.hooks.iter().filter(|h| !self.hooks.contains(h)) {
            if !h.run.trim().is_empty() {
                out.push(format!("add a hook that runs `{}`", h.run.trim()));
            }
        }
        out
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
        let (la, lb) = (&self.listen, &new.listen);
        for (old, new, what) in [
            (&la.dark_phrases, &lb.dark_phrases, "go-dark"),
            (&la.ears_off_phrases, &lb.ears_off_phrases, "stop-listening"),
            (&la.eyes_off_phrases, &lb.eyes_off_phrases, "stop-watching"),
        ] {
            for x in removed(old, new) {
                out.push(format!("drop the {what} phrase \"{x}\""));
            }
        }
        for x in lb.back_phrases.iter().filter(|x| !la.back_phrases.iter().any(|y| y.eq_ignore_ascii_case(x))) {
            out.push(format!("add the come-back phrase \"{x}\""));
        }
        if lb.keep_seconds > la.keep_seconds {
            out.push(format!("keep speech {}s instead of {}s", lb.keep_seconds, la.keep_seconds));
        }
        let (ga, gb) = (&self.log, &new.log);
        if !ga.enabled && gb.enabled {
            out.push("keep a copy on disk of everything sent to AI".into());
        }
        if gb.enabled && (gb.keep_days == 0 && ga.keep_days != 0 || gb.keep_days > ga.keep_days && ga.keep_days != 0) {
            out.push(format!("keep the sent-to-AI log {} days instead of {}", gb.keep_days, ga.keep_days));
        }
        if gb.enabled && (gb.max_mb == 0 && ga.max_mb != 0 || gb.max_mb > ga.max_mb && ga.max_mb != 0) {
            out.push(format!("let the sent-to-AI log use {} MB instead of {}", gb.max_mb, ga.max_mb));
        }
        if self.shots.redact && !new.shots.redact {
            out.push("save screenshots without redaction".into());
        }
        if new.capture.keep_seconds > self.capture.keep_seconds {
            out.push(format!("keep frames {}s instead of {}s", new.capture.keep_seconds, self.capture.keep_seconds));
        }
        let (ca, cb) = (&self.capture, &new.capture);
        if ca.mode != "continuous" && cb.mode == "continuous" {
            out.push("capture continuously instead of on activity".into());
        } else if ca.mode == "click" && cb.mode == "activity" {
            out.push("capture on any activity, not only clicks".into());
        }
        for t in cb.triggers.iter().filter(|t| !ca.triggers.contains(t)) {
            out.push(format!("also capture on {t}"));
        }
        if cb.motion_threshold < ca.motion_threshold {
            out.push(format!("capture on smaller changes ({:.1}% of the frame instead of {:.1}%)", cb.motion_threshold * 100.0, ca.motion_threshold * 100.0));
        }
        for h in new.hooks.iter().filter(|h| !self.hooks.contains(h)) {
            let what = h.on.join(", ");
            if !h.run.trim().is_empty() {
                out.push(format!("run `{}` on {what} events", h.run.trim()));
            }
            if !h.url.is_empty() {
                out.push(format!("send {what} events to {}", h.url));
            }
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
    for k in [&c.hotkeys.toggle_watch, &c.hotkeys.toggle_visible, &c.shots.region_hotkey, &c.shots.region_path_hotkey] {
        if !k.is_empty() {
            k.parse::<global_hotkey::hotkey::HotKey>().map_err(|e| format!("bad hotkey {k:?}: {e} (try e.g. \"Ctrl+Alt+Cmd+P\")"))?;
        }
    }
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

#[cfg(test)]
mod tests {
    #[test]
    fn hook_urls_stay_local() {
        for u in ["http://127.0.0.1:9000/e", "http://localhost/x", "http://[::1]:80"] {
            assert!(super::local_url(u), "{u}");
        }
        for u in ["https://127.0.0.1/x", "http://example.com/x", "http://127.0.0.1.evil.com/x", "http://localhost@evil.com/", "ftp://localhost",
            // Userinfo, fragment, backslash and port tricks that fool looser parsers.
            "http://127.0.0.1@evil.com/", "http://localhost:80@evil.com/", "http://127.0.0.1#@evil.com/",
            "http://127.0.0.1\\@evil.com/", "http://evil.com/?http://127.0.0.1", "http://0x7f000001/", "http://127.1/", "HTTP://evil.com"] {
            assert!(!super::local_url(u), "{u}");
        }
    }

    #[test]
    fn new_hooks_need_the_users_ok() {
        let a = super::Config::default();
        let mut b = a.clone();
        b.hooks.push(super::Hook { on: vec!["screenshot".into()], run: "say hi".into(), url: String::new() });
        assert!(a.loosening(&b).iter().any(|l| l.contains("say hi")));
        let mut c = a.clone();
        c.capture.mode = "continuous".into();
        assert!(!a.loosening(&c).is_empty());
    }

    #[test]
    fn default_hotkeys_parse() {
        let h = super::Hotkeys::default();
        for k in [h.toggle_watch, h.toggle_visible] {
            k.parse::<global_hotkey::hotkey::HotKey>().unwrap();
        }
    }

#[cfg(test)]
mod agent_tests {
    use crate::config::*;

    #[test]
    fn agents_only_change_the_allowlist() {
        let a = Config::default();
        let ok = merge(&a, &serde_json::json!({"privacy": {"blocked_apps": ["Slack"]}, "capture": {"fps": 1.0}, "frame": {"bar": "top"}, "tokens": {"session_budget": 5000}})).unwrap();
        assert!(a.agent_refused(&ok).is_empty(), "{:?}", a.agent_refused(&ok));
        for bad in [
            serde_json::json!({"hotkeys": {"toggle_watch": "F1"}}),
            serde_json::json!({"shots": {"folder": "/tmp/x"}}),
            serde_json::json!({"tokens": {"model": "openai"}}),
            serde_json::json!({"listen": {"model": "small.en"}}),
            serde_json::json!({"ui": {"check_updates": false}}),
            serde_json::json!({"frame": {"intensity": 0.0}}),
            serde_json::json!({"hooks": [{"on": ["screenshot"], "run": "say hi", "url": ""}]}),
        ] {
            let b = merge(&a, &bad).unwrap();
            assert!(b != a, "{bad} is a real change");
            assert!(!a.agent_refused(&b).is_empty(), "{bad} should be refused");
        }
    }
}
}
