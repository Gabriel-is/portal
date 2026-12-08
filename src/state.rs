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
}

pub struct Marker {
    pub fx: f32,
    pub fy: f32,
    pub label: String,
    pub until: Instant,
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
    /// Screenshots saved this session, oldest first.
    pub captures: Mutex<Vec<std::path::PathBuf>>,
    pub port: u16,
    pub usage: Mutex<Usage>,
    pub last_seen: Mutex<Option<Instant>>,
    pub pending: Mutex<Option<Pending>>,
    pub decided: Condvar,
    pub update: Mutex<crate::update::Status>,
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
            captures: Mutex::new(vec![]),
            port,
            usage: Mutex::new(Usage { since: Some(SystemTime::now()), ..Default::default() }),
            last_seen: Mutex::new(None),
            pending: Mutex::new(None),
            decided: Condvar::new(),
            update: Mutex::new(Default::default()),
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
