//! State shared between the overlay (UI thread), the capture loop and the MCP server.

use crate::config::Config;
use crate::privacy::Detector;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime};

/// The capture area, in screen points (top-left origin), plus the window's pixels-per-point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub ppp: f32,
}

#[derive(Clone, Debug)]
pub struct AppInView {
    pub app: String,
    /// Empty when titles aren't shared.
    pub title: String,
    pub share: f32,
    pub focused: bool,
}

pub struct Frame {
    pub id: u64,
    pub at: Instant,
    pub width: u32,
    pub height: u32,
    pub jpeg: Vec<u8>,
    /// Small grayscale thumbnail used for change detection (taken before redaction).
    pub sig: Vec<u8>,
    /// Redacted on-screen text, top to bottom, when OCR ran.
    pub text: Option<Vec<String>>,
    pub apps: Vec<AppInView>,
    /// Number of secrets and blocked windows hidden in this frame.
    pub hidden_secrets: usize,
    pub hidden_windows: usize,
    /// How many areas each privacy rule hid, e.g. [("entropy", 2), ("blocked-app", 1)].
    pub hidden_rules: Vec<(&'static str, usize)>,
    /// The window this frame came from when watching windows directly (window mode).
    pub source: Option<String>,
    /// What made portal keep this frame: click, typing, scroll, motion, app_switch, settled,
    /// agent (an agent asked) or tick (continuous mode).
    pub trigger: &'static str,
}

#[derive(Clone)]
pub struct Marker {
    /// point, box, circle, arrow, highlight, text, number or blur (as in annotate).
    pub kind: String,
    pub fx: f32,
    pub fy: f32,
    /// Box size as a fraction of the frame; 0 means a point marker.
    pub fw: f32,
    pub fh: f32,
    /// Arrow end, as a fraction of the frame.
    pub fx2: f32,
    pub fy2: f32,
    pub label: String,
    pub color: Option<[u8; 3]>,
    /// A spotlight's number; 0 for none.
    pub n: u32,
    /// Sent together with spotlights, so it goes when they go.
    pub with_spots: bool,
    /// When it appeared, for the stroke-in and fade.
    pub born: Instant,
    pub until: Instant,
}

/// One step of an agent's checklist.
#[derive(Clone, serde::Serialize)]
pub struct Step {
    pub text: String,
    pub detail: String,
    /// pending, active, pass, fail or skip
    pub state: String,
    pub note: String,
    /// The user set this state (their ticks win over the agent's).
    pub by_user: bool,
}

#[derive(Clone, serde::Serialize)]
pub struct Checklist {
    pub title: String,
    /// manual (the user ticks) or auto (the agent ticks as it watches)
    pub mode: String,
    pub steps: Vec<Step>,
}

/// Floating cards the agent shows the user, outside the captured area.
#[derive(Default)]
pub struct Cards {
    pub checklist: Option<Checklist>,
    pub note: Option<Note>,
    /// What the spotlights on screen point out.
    pub legend: Option<crate::spotlight::Legend>,
    /// How the card window is placed, sized and faded.
    pub view: crate::cards::View,
}

/// A note from the agent: untrusted text, so only paragraphs, **bold** and "- " bullets.
#[derive(Clone, Default)]
pub struct Note {
    pub title: String,
    pub text: String,
    /// What to do next, set apart under the text.
    pub action: String,
    pub until: Option<Instant>,
}

/// Something the user did that an orchestrator may want to route.
#[derive(Clone, serde::Serialize)]
pub struct InputEvent {
    pub id: u64,
    pub at_ms: u64,
    /// screenshot, checklist, ...
    pub kind: String,
    pub text: String,
    pub path: Option<String>,
    pub machine: String,
    pub app: Option<String>,
}

#[derive(Default)]
pub struct Overlay {
    pub caption: Option<(String, Instant)>,
    pub markers: Vec<Marker>,
}

#[derive(Default, Clone)]
pub struct Usage {
    pub since: Option<SystemTime>,
    pub calls: u64,
    pub images: u64,
    pub image_tokens: u64,
    pub text_tokens: u64,
    pub bytes: u64,
    pub last_call_tokens: u64,
}

impl Usage {
    pub fn total(&self) -> u64 {
        self.image_tokens + self.text_tokens
    }
}

/// A settings change an agent asked for that loosens privacy; waits for the user.
pub struct Pending {
    pub id: u64,
    pub summary: String,
    pub decision: Option<bool>,
}

pub struct Shared {
    pub config: RwLock<Config>,
    pub detector: RwLock<Detector>,
    pub region: Mutex<Option<Region>>,
    /// The whole overlay window in screen points: x, y, w, h.
    pub window_rect: Mutex<Option<(f32, f32, f32, f32)>>,
    pub over_chrome: AtomicBool,
    pub frames: Mutex<VecDeque<Frame>>,
    pub new_frame: Condvar,
    pub overlay: Mutex<Overlay>,
    pub watching: AtomicBool,
    pub toggle_requested: AtomicBool,
    pub last_error: Mutex<Option<String>>,
    pub next_id: AtomicU64,
    pub egui_ctx: OnceLock<eframe::egui::Context>,
    pub visible_toggle_requested: AtomicBool,
    /// A region screenshot was requested: Some(copy_path_instead_of_image).
    pub snip_requested: Mutex<Option<bool>>,
    /// Short-lived message in the title bar.
    pub toast: Mutex<Option<(String, Instant)>>,
    /// Set by the Esc hotkey to cancel the screenshot overlay.
    pub snip_cancel: AtomicBool,
    pub cards: Mutex<Cards>,
    pub inputs: Mutex<VecDeque<InputEvent>>,
    pub new_input: Condvar,
    /// Screenshots saved this session, oldest first.
    pub captures: Mutex<Vec<std::path::PathBuf>>,
    /// The agent's name from MCP `initialize` (clientInfo.name), for the Sent-to-AI log.
    pub client: Mutex<String>,
    pub port: u16,
    pub usage: Mutex<Usage>,
    pub last_seen: Mutex<Option<Instant>>,
    pub pending: Mutex<Option<Pending>>,
    pub decided: Condvar,
    pub update: Mutex<crate::update::Status>,
    /// Parts of the last frame that were blacked out before reaching the agent, as
    /// fractions of the frame (x, y, w, h). Drawn on the overlay so the user knows.
    pub hidden: Mutex<Vec<([f32; 4], &'static str)>>,
    /// Windows watched directly, even when covered (picked in the window picker).
    pub targets: Mutex<Vec<Target>>,
    pub picker_open: AtomicBool,
    /// Rex terminal panes the user picked; read as text while watching.
    pub rex_panes: Mutex<Vec<crate::rex::Pane>>,
    /// The window the frame follows after "Frame it": its id and last seen rect, in points.
    pub framed: Mutex<Option<(u32, (f32, f32, f32, f32))>>,
    /// Listening and privacy by voice.
    pub ears: crate::listen::Ears,
    /// Where the title bar is: 0 top, 1 below the frame, 2 floating pill (crate::place::Bar).
    pub bar: std::sync::atomic::AtomicU8,
    /// The title bar (or pill) in screen points, so it takes clicks while watching.
    pub bar_rect: Mutex<Option<(f32, f32, f32, f32)>>,
    /// An agent asked for the screen: capture on the next check even while idle.
    pub want_frame: AtomicBool,
    /// Watching on activity and nothing is happening (the title bar says "idle").
    pub idle: AtomicBool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub id: u32,
    pub label: String,
}

impl Shared {
    pub fn new(port: u16, config: Config) -> Self {
        Self {
            detector: RwLock::new(Detector::new(&config.privacy)),
            config: RwLock::new(config),
            region: Mutex::new(None),
            window_rect: Mutex::new(None),
            over_chrome: AtomicBool::new(false),
            frames: Mutex::new(VecDeque::new()),
            new_frame: Condvar::new(),
            overlay: Mutex::new(Overlay::default()),
            watching: AtomicBool::new(false),
            toggle_requested: AtomicBool::new(false),
            last_error: Mutex::new(None),
            next_id: AtomicU64::new(1),
            egui_ctx: OnceLock::new(),
            visible_toggle_requested: AtomicBool::new(false),
            snip_requested: Mutex::new(None),
            toast: Mutex::new(None),
            snip_cancel: AtomicBool::new(false),
            cards: Mutex::new(Cards::default()),
            inputs: Mutex::new(VecDeque::new()),
            new_input: Condvar::new(),
            captures: Mutex::new(vec![]),
            client: Mutex::new(String::new()),
            port,
            usage: Mutex::new(Usage { since: Some(SystemTime::now()), ..Default::default() }),
            last_seen: Mutex::new(None),
            pending: Mutex::new(None),
            decided: Condvar::new(),
            update: Mutex::new(Default::default()),
            hidden: Mutex::new(Vec::new()),
            targets: Mutex::new(Vec::new()),
            picker_open: AtomicBool::new(false),
            rex_panes: Mutex::new(Vec::new()),
            framed: Mutex::new(None),
            ears: Default::default(),
            bar: Default::default(),
            bar_rect: Mutex::new(None),
            want_frame: AtomicBool::new(false),
            idle: AtomicBool::new(false),
        }
    }

    pub fn cfg(&self) -> Config {
        self.config.read().unwrap().clone()
    }

    /// Install new settings, persist them and rebuild what depends on them.
    pub fn apply_config(&self, c: Config) {
        *self.detector.write().unwrap() = Detector::new(&c.privacy);
        if let Err(e) = c.save() {
            eprintln!("portal: could not save settings: {e}");
        }
        *self.config.write().unwrap() = c;
        self.repaint();
    }

    /// Record a user action for orchestrators (`next_input` / `inputs`).
    pub fn push_input(&self, kind: &str, text: String, path: Option<String>) {
        let app = crate::privacy::windows(&self.cfg().privacy, 1.0).into_iter().find(|w| w.focused && !w.blocked).map(|w| w.app);
        let mut q = self.inputs.lock().unwrap();
        let id = q.back().map(|e| e.id + 1).unwrap_or(1);
        let at_ms = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        let e = InputEvent { id, at_ms, kind: kind.into(), text, path, machine: machine().into(), app };
        crate::hooks::fire(&self.config.read().unwrap().hooks, &e);
        q.push_back(e);
        while q.len() > 200 {
            q.pop_front();
        }
        self.new_input.notify_all();
    }

    pub fn toast(&self, msg: impl Into<String>) {
        *self.toast.lock().unwrap() = Some((msg.into(), Instant::now() + Duration::from_secs(4)));
        self.repaint();
    }

    /// The shortcut that starts and pauses capture, for messages.
    pub fn watch_key(&self) -> String {
        let k = self.config.read().unwrap().hotkeys.toggle_watch.clone();
        if k.is_empty() { "the Watch button".into() } else { k }
    }

    pub fn is_watching(&self) -> bool {
        self.watching.load(Ordering::Relaxed)
    }

    pub fn repaint(&self) {
        if let Some(ctx) = self.egui_ctx.get() {
            ctx.request_repaint();
        }
    }

    pub fn latest_id(&self) -> u64 {
        self.frames.lock().unwrap().back().map(|f| f.id).unwrap_or(0)
    }

    pub fn wait_for_frame_after(&self, after: u64, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut frames = self.frames.lock().unwrap();
        loop {
            if frames.back().map(|f| f.id > after).unwrap_or(false) {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            frames = self.new_frame.wait_timeout(frames, deadline - now).unwrap().0;
        }
    }
}

/// This computer's name, for telling portals on different machines apart.
pub fn machine() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        std::process::Command::new("hostname")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_end_matches(".local").to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "this computer".into())
    })
}
