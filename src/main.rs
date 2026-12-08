//! porthole: frame part of your screen with an overlay and let an AI agent watch it over MCP.

mod capture;
mod mcp;
mod state;

use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, ViewportCommand};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use state::{Region, Shared};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const BAR: f32 = 28.0;
const BORDER: f32 = 3.0;
const HANDLE: f32 = 18.0;

const WATCH_COLOR: Color32 = Color32::from_rgb(255, 59, 48);
const EDIT_COLOR: Color32 = Color32::from_rgb(10, 132, 255);
const AGENT_COLOR: Color32 = Color32::from_rgb(255, 214, 10);

struct Args {
    port: u16,
    bind: String,
    token: Option<String>,
    watch: bool,
}

fn parse_args() -> Args {
    let mut a = Args {
        port: std::env::var("PORTHOLE_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(7878),
        bind: "127.0.0.1".into(),
        token: std::env::var("PORTHOLE_TOKEN").ok().filter(|t| !t.is_empty()),
        watch: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--port" => a.port = it.next().and_then(|p| p.parse().ok()).expect("--port needs a number"),
            "--bind" => a.bind = it.next().expect("--bind needs an address"),
            "--watch" => a.watch = true,
            "-V" | "--version" => {
                println!("porthole {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "-h" | "--help" => {
                println!(
                    "porthole {}\n\nFrame part of your screen; AI agents watch it over MCP.\n\n\
                     USAGE: porthole [--port 7878] [--bind 127.0.0.1] [--watch]\n\n\
                     Env: PORTHOLE_PORT, PORTHOLE_TOKEN (require 'Authorization: Bearer <token>')\n\n\
                     Connect Claude Code:\n  claude mcp add --transport http porthole http://127.0.0.1:7878/mcp",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => {
                eprintln!("porthole: unknown argument {other} (try --help)");
                std::process::exit(2);
            }
        }
    }
    if a.bind != "127.0.0.1" && a.bind != "localhost" && a.token.is_none() {
        eprintln!(
            "porthole: refusing to listen on {} without PORTHOLE_TOKEN set (your screen would be open to the network)",
            a.bind
        );
        std::process::exit(2);
    }
    a
}

fn main() -> eframe::Result {
    let args = parse_args();
    let shared = Arc::new(Shared::new(args.port));
    mcp::spawn(shared.clone(), args.bind.clone(), args.token.clone());
    capture::spawn(shared.clone());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("porthole")
            .with_inner_size([900.0, 600.0])
            .with_min_inner_size([160.0, 120.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_has_shadow(false)
            .with_always_on_top(),
        ..Default::default()
    };
    let watch = args.watch;
    eframe::run_native(
        "porthole",
        options,
        Box::new(move |cc| {
            let _ = shared.egui_ctx.set(cc.egui_ctx.clone());
            let hotkeys = register_hotkey(&shared);
            Ok(Box::new(App { shared, _hotkeys: hotkeys, applied_watch: None, start_watching: watch }))
        }),
    )
}

fn register_hotkey(shared: &Arc<Shared>) -> Option<GlobalHotKeyManager> {
    let mods = if cfg!(target_os = "macos") {
        Modifiers::CONTROL | Modifiers::ALT | Modifiers::META
    } else {
        Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT
    };
    let manager = GlobalHotKeyManager::new().map_err(|e| eprintln!("porthole: no global hotkeys: {e}")).ok()?;
    if let Err(e) = manager.register(HotKey::new(Some(mods), Code::KeyP)) {
        eprintln!("porthole: could not register {}: {e}", shared.hotkey_label);
        return None;
    }
    let s = shared.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
        if ev.state == HotKeyState::Pressed {
            s.toggle_requested.store(true, Ordering::Relaxed);
            s.repaint();
        }
    }));
    Some(manager)
}

struct App {
    shared: Arc<Shared>,
    _hotkeys: Option<GlobalHotKeyManager>,
    /// The watch state last pushed to the window (mouse passthrough).
    applied_watch: Option<bool>,
    start_watching: bool,
}

impl App {
    fn set_watching(&mut self, on: bool) {
        self.shared.watching.store(on, Ordering::Relaxed);
        if !on {
            self.shared.frames.lock().unwrap().clear();
        }
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if std::mem::take(&mut self.start_watching) {
            self.set_watching(true);
        }
        if self.shared.toggle_requested.swap(false, Ordering::Relaxed) {
            let on = !self.shared.is_watching();
            self.set_watching(on);
        }
        let watching = self.shared.is_watching();
        if self.applied_watch != Some(watching) {
            ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(watching));
            self.applied_watch = Some(watching);
        }

        let full = ui.max_rect();
        let cap = Rect::from_min_max(
            Pos2::new(full.min.x + BORDER + 1.0, full.min.y + BAR + 1.0),
            Pos2::new(full.max.x - BORDER - 1.0, full.max.y - BORDER - 1.0),
        );

        // Publish the capture area in screen points.
        let (screen, native_ppp) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().native_pixels_per_point));
        if let Some(sr) = screen {
            let r = Region {
                x: sr.min.x + cap.min.x - full.min.x,
                y: sr.min.y + cap.min.y - full.min.y,
                w: cap.width(),
                h: cap.height(),
                ppp: native_ppp.unwrap_or(1.0),
            };
            *self.shared.region.lock().unwrap() = Some(r);
        }

        let painter = ui.painter().clone();
        let accent = if watching { WATCH_COLOR } else { EDIT_COLOR };

        // Edit mode: the whole window drags it; tint the interior.
        if !watching {
            let drag = ui.interact(full, ui.scope_id().with("drag"), Sense::click_and_drag());
            if drag.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            painter.rect_filled(cap, 0.0, Color32::from_rgba_unmultiplied(10, 132, 255, 28));
            painter.text(
                cap.center(),
                Align2::CENTER_CENTER,
                format!(
                    "Drag to move · corner to resize\nThen press {} or Watch.\nAgents connect to http://127.0.0.1:{}/mcp",
                    self.shared.hotkey_label, self.shared.port
                ),
                FontId::proportional(16.0),
                Color32::WHITE,
            );
        }

        // Frame around the capture area, drawn just outside it so it is never captured.
        painter.rect_stroke(cap.expand(1.0 + BORDER / 2.0), 0.0, Stroke::new(BORDER, accent), StrokeKind::Middle);

        // Title bar.
        let bar = Rect::from_min_max(full.min, Pos2::new(full.max.x, full.min.y + BAR));
        painter.rect_filled(bar, 0.0, Color32::from_rgba_unmultiplied(20, 20, 22, 225));
        let dot = Pos2::new(bar.min.x + 14.0, bar.center().y);
        painter.circle_filled(dot, 5.0, if watching { WATCH_COLOR } else { Color32::GRAY });

        let caption = self.shared.overlay.lock().unwrap().caption.as_ref().map(|(t, _)| t.clone());
        let err = self.shared.last_error.lock().unwrap().clone();
        let (label, color) = match (&caption, &err) {
            (Some(c), _) => (format!("Claude: {c}"), AGENT_COLOR),
            (None, Some(e)) if watching => (format!("capture error: {e}"), WATCH_COLOR),
            _ if watching => (format!("watching · {} to stop", self.shared.hotkey_label), Color32::LIGHT_GRAY),
            _ => ("porthole".to_string(), Color32::LIGHT_GRAY),
        };
        let text_w = (bar.width() - 34.0 - if watching { 0.0 } else { 110.0 }).max(0.0);
        let clip = Rect::from_min_size(Pos2::new(bar.min.x + 26.0, bar.min.y), Vec2::new(text_w, BAR));
        painter.with_clip_rect(clip).text(
            Pos2::new(bar.min.x + 26.0, bar.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            color,
        );

        if !watching {
            let quit = Rect::from_min_size(Pos2::new(bar.max.x - 28.0, bar.min.y + 4.0), Vec2::new(22.0, 20.0));
            if ui.put(quit, egui::Button::new("✕")).clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            let go = Rect::from_min_size(Pos2::new(bar.max.x - 96.0, bar.min.y + 4.0), Vec2::new(64.0, 20.0));
            if ui.put(go, egui::Button::new("Watch")).clicked() {
                self.set_watching(true);
            }
            let h = Rect::from_min_max(full.max - Vec2::splat(HANDLE), full.max);
            let resp = ui.interact(h, ui.scope_id().with("resize"), Sense::drag());
            if resp.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(egui::ResizeDirection::SouthEast));
            }
            painter.rect_filled(h, 2.0, accent);
        }

        // Markers placed by the agent.
        let markers: Vec<(Pos2, String)> = self
            .shared
            .overlay
            .lock()
            .unwrap()
            .markers
            .iter()
            .map(|m| (Pos2::new(cap.min.x + m.fx * cap.width(), cap.min.y + m.fy * cap.height()), m.label.clone()))
            .collect();
        for (p, label) in &markers {
            painter.circle_stroke(*p, 16.0, Stroke::new(3.0, AGENT_COLOR));
            painter.circle_filled(*p, 3.0, AGENT_COLOR);
            if !label.is_empty() {
                let galley = painter.layout_no_wrap(label.clone(), FontId::proportional(14.0), Color32::BLACK);
                let at = *p + Vec2::new(20.0, -10.0);
                painter.rect_filled(Rect::from_min_size(at, galley.size()).expand(4.0), 4.0, AGENT_COLOR);
                painter.galley(at, galley, Color32::BLACK);
            }
        }

        if caption.is_some() || !markers.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
}
