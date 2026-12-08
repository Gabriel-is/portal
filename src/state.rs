//! State shared between the overlay (UI thread), the capture loop and the MCP server.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// Keep at most this many changed frames in memory.
pub const MAX_FRAMES: usize = 240;

/// The capture area, in screen points (top-left origin), plus the window's pixels-per-point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub ppp: f32,
}

pub struct Frame {
    pub id: u64,
    pub at: Instant,
    pub wall: SystemTime,
    pub width: u32,
    pub height: u32,
    pub jpeg: Vec<u8>,
    /// Small grayscale thumbnail used for change detection.
    pub sig: Vec<u8>,
}

pub struct Marker {
    /// Position as a fraction of the capture area (0..1).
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

pub struct Shared {
    pub region: Mutex<Option<Region>>,
    pub frames: Mutex<VecDeque<Frame>>,
    pub new_frame: Condvar,
    pub overlay: Mutex<Overlay>,
    pub watching: AtomicBool,
    pub toggle_requested: AtomicBool,
    pub last_error: Mutex<Option<String>>,
    pub next_id: AtomicU64,
    pub egui_ctx: OnceLock<eframe::egui::Context>,
    pub hotkey_label: &'static str,
    pub port: u16,
}

impl Shared {
    pub fn new(port: u16) -> Self {
        Self {
            region: Mutex::new(None),
            frames: Mutex::new(VecDeque::new()),
            new_frame: Condvar::new(),
            overlay: Mutex::new(Overlay::default()),
            watching: AtomicBool::new(false),
            toggle_requested: AtomicBool::new(false),
            last_error: Mutex::new(None),
            next_id: AtomicU64::new(1),
            egui_ctx: OnceLock::new(),
            hotkey_label: if cfg!(target_os = "macos") { "Ctrl+Option+Cmd+P" } else { "Ctrl+Alt+Shift+P" },
            port,
        }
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

    /// Wait until a frame newer than `after` exists, or the timeout passes.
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
