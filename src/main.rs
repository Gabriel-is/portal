//! portal: frame part of your screen and let an AI agent watch it over MCP, filtered for privacy on your machine.

mod capture;
mod config;
mod mcp;
mod ocr;
mod privacy;
mod state;
mod stdio;

use capture::{BAR, EDGE};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Pos2, Rect, ResizeDirection, Sense, Stroke, StrokeKind, Vec2, ViewportCommand,
};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use state::{Region, Shared};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const BORDER: f32 = 3.0;
/// The capture area starts this far inside the window edges, clear of the drawn border.
const INSET: f32 = BORDER + 3.0;

const WATCH_COLOR: Color32 = Color32::from_rgb(255, 59, 48);
const PAUSE_COLOR: Color32 = Color32::from_rgb(10, 132, 255);
const AGENT_COLOR: Color32 = Color32::from_rgb(255, 214, 10);

struct Args {
    port: u16,
    bind: String,
    token: Option<String>,
    watch: bool,
}

const HELP: &str = "portal — frame part of your screen; AI agents watch it over MCP.

USAGE
  portal [--port 7878] [--bind 127.0.0.1] [--watch]   run the overlay and MCP server
  portal stdio [--port 7878]                          bridge stdin/stdout MCP to a running portal
  portal skill                                        print the agent skill (SKILL.md)
  portal preview <in.png> <out.png>                   show what secret redaction does to a screenshot
  portal config-path                                  print where settings live

ENV
  PORTAL_PORT, PORTAL_TOKEN (require 'Authorization: Bearer <token>')

CONNECT
  Claude Code:  claude mcp add --transport http portal http://127.0.0.1:7878/mcp
  stdio-only clients (many local-model apps): command `portal`, args [\"stdio\"]";

fn parse_args() -> Args {
    let mut a = Args {
        port: std::env::var("PORTAL_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(7878),
        bind: "127.0.0.1".into(),
        token: std::env::var("PORTAL_TOKEN").ok().filter(|t| !t.is_empty()),
        watch: false,
    };
    let mut it = std::env::args().skip(1).peekable();
    match it.peek().map(String::as_str) {
        Some("stdio") => {
            it.next();
            let mut port = a.port;
            while let Some(x) = it.next() {
                if x == "--port" {
                    port = it.next().and_then(|p| p.parse().ok()).expect("--port needs a number");
                }
            }
            std::process::exit(stdio::run(port, a.token.as_deref()));
        }
        Some("skill") => {
            print!("{}", mcp::SKILL);
            std::process::exit(0);
        }
        Some("preview") => {
            it.next();
            let (Some(input), Some(output)) = (it.next(), it.next()) else {
                eprintln!("usage: portal preview <screenshot.png> <out.png>   (applies secret redaction as portal would)");
                std::process::exit(2);
            };
            let cfg = config::Config::load();
            let mut img = image::open(&input).unwrap_or_else(|e| panic!("{input}: {e}")).to_rgba8();
            match capture::redact_secrets(&mut img, &cfg, &privacy::Detector::new(&cfg.privacy)) {
                Ok((text, n)) => {
                    img.save(&output).expect("write output");
                    println!("{n} line(s) hidden; wrote {output}\n--- text an agent would get ---\n{}", text.join("\n"));
                    std::process::exit(0);
                }
                Err(e) => {
                    eprintln!("OCR failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("config-path") => {
            println!("{}", config::path().display());
            std::process::exit(0);
        }
        _ => {}
    }
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--port" => a.port = it.next().and_then(|p| p.parse().ok()).expect("--port needs a number"),
            "--bind" => a.bind = it.next().expect("--bind needs an address"),
            "--watch" => a.watch = true,
            "-V" | "--version" => {
                println!("portal {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "-h" | "--help" => {
                println!("{HELP}");
                std::process::exit(0);
            }
            other => {
                eprintln!("portal: unknown argument {other} (try --help)");
                std::process::exit(2);
            }
        }
    }
    if a.bind != "127.0.0.1" && a.bind != "localhost" && a.token.is_none() {
        eprintln!("portal: refusing to listen on {} without PORTAL_TOKEN (your screen would be open to the network)", a.bind);
        std::process::exit(2);
    }
    a
}

fn main() -> eframe::Result {
    let args = parse_args();
    let mut cfg = config::Config::load();
    cfg.sanitize();
    let shared = Arc::new(Shared::new(args.port, cfg));
    mcp::spawn(shared.clone(), args.bind.clone(), args.token.clone());
    capture::spawn(shared.clone());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("portal")
            .with_inner_size([900.0, 600.0])
            .with_min_inner_size([220.0, 140.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_has_shadow(false)
            .with_always_on_top(),
        ..Default::default()
    };
    let watch = args.watch;
    eframe::run_native(
        "portal",
        options,
        Box::new(move |cc| {
            let _ = shared.egui_ctx.set(cc.egui_ctx.clone());
            let hotkeys = register_hotkey(&shared);
            if watch {
                shared.watching.store(true, Ordering::Relaxed);
            }
            Ok(Box::new(App { shared, _hotkeys: hotkeys, passthrough: None }))
        }),
    )
}

fn register_hotkey(shared: &Arc<Shared>) -> Option<GlobalHotKeyManager> {
    let mods = if cfg!(target_os = "macos") {
        Modifiers::CONTROL | Modifiers::ALT | Modifiers::META
    } else {
        Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT
    };
    let manager = GlobalHotKeyManager::new().map_err(|e| eprintln!("portal: no global hotkeys: {e}")).ok()?;
    if let Err(e) = manager.register(HotKey::new(Some(mods), Code::KeyP)) {
        eprintln!("portal: could not register {}: {e}", shared.hotkey_label);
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
    passthrough: Option<bool>,
}

impl App {
    fn set_watching(&self, on: bool) {
        self.shared.watching.store(on, Ordering::Relaxed);
        if !on {
            self.shared.frames.lock().unwrap().clear();
        }
    }
}

/// Which edge or corner a point is on, if any.
fn edge_at(p: Pos2, r: Rect) -> Option<ResizeDirection> {
    let (l, rt, t, b) = (p.x < r.min.x + EDGE, p.x > r.max.x - EDGE, p.y < r.min.y + EDGE / 2.0, p.y > r.max.y - EDGE);
    Some(match (l, rt, t, b) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (_, true, true, _) => ResizeDirection::NorthEast,
        (true, _, _, true) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::West,
        (_, true, ..) => ResizeDirection::East,
        (_, _, true, _) => ResizeDirection::North,
        (.., true) => ResizeDirection::South,
        _ => return None,
    })
}

fn cursor_for(d: ResizeDirection) -> CursorIcon {
    match d {
        ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
        ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let sh = self.shared.clone();
        if sh.toggle_requested.swap(false, Ordering::Relaxed) {
            self.set_watching(!sh.is_watching());
        }
        let watching = sh.is_watching();
        let pending = sh.pending.lock().unwrap().as_ref().filter(|p| p.decision.is_none()).map(|p| p.summary.clone());

        // While watching, clicks pass through the inside; the bar and edges stay clickable.
        let pass = watching && !sh.over_chrome.load(Ordering::Relaxed);
        if self.passthrough != Some(pass) {
            ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(pass));
            self.passthrough = Some(pass);
        }

        let full = ui.max_rect();
        let cap = Rect::from_min_max(
            Pos2::new(full.min.x + INSET, full.min.y + BAR + 2.0),
            Pos2::new(full.max.x - INSET, full.max.y - INSET),
        );

        let (screen, native_ppp) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().native_pixels_per_point));
        if let Some(sr) = screen {
            *sh.window_rect.lock().unwrap() = Some((sr.min.x, sr.min.y, sr.width(), sr.height()));
            *sh.region.lock().unwrap() = Some(Region {
                x: sr.min.x + cap.min.x - full.min.x,
                y: sr.min.y + cap.min.y - full.min.y,
                w: cap.width(),
                h: cap.height(),
                ppp: native_ppp.unwrap_or(1.0),
            });
        }

        let painter = ui.painter().clone();
        let seen = sh.last_seen.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(700));
        let accent = if seen { Color32::WHITE } else if watching { WATCH_COLOR } else { PAUSE_COLOR };

        // Moving: drag the title bar (or anywhere inside while paused).
        let drag_area = if watching { Rect::from_min_max(full.min, Pos2::new(full.max.x, full.min.y + BAR)) } else { full };
        let drag = ui.interact(drag_area, ui.scope_id().with("move"), Sense::click_and_drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }

        if !watching {
            painter.rect_filled(cap, 0.0, Color32::from_rgba_unmultiplied(10, 132, 255, 30));
            painter.text(
                cap.center(),
                Align2::CENTER_CENTER,
                format!(
                    "Paused — nothing is captured.\nDrag to move · drag an edge to resize\nWatch (or {}) to share this area",
                    sh.hotkey_label
                ),
                FontId::proportional(16.0),
                Color32::WHITE,
            );
        }

        painter.rect_stroke(cap.expand(BORDER / 2.0 + 1.0), 0.0, Stroke::new(BORDER, accent), StrokeKind::Middle);

        // Title bar.
        let bar = Rect::from_min_max(full.min, Pos2::new(full.max.x, full.min.y + BAR));
        let bar_bg = if pending.is_some() { Color32::from_rgb(90, 70, 0) } else { Color32::from_rgba_unmultiplied(20, 20, 22, 230) };
        painter.rect_filled(bar, 4.0, bar_bg);
        painter.circle_filled(Pos2::new(bar.min.x + 14.0, bar.center().y), 5.0, if watching { WATCH_COLOR } else { Color32::GRAY });

        // Buttons, right to left.
        let mut x = bar.max.x - 4.0;
        let mut button = |ui: &mut egui::Ui, label: &str, w: f32| {
            x -= w;
            let r = Rect::from_min_size(Pos2::new(x, bar.min.y + 4.0), Vec2::new(w - 4.0, BAR - 8.0));
            ui.put(r, egui::Button::new(egui::RichText::new(label).size(12.0))).clicked()
        };
        if button(ui, "✕", 26.0) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if button(ui, if watching { "Pause" } else { "Watch" }, 58.0) {
            self.set_watching(!watching);
        }
        let mut decide = None;
        if pending.is_some() {
            if button(ui, "Deny", 50.0) {
                decide = Some(false);
            }
            if button(ui, "Allow", 54.0) {
                decide = Some(true);
            }
        }
        if let Some(d) = decide {
            if let Some(p) = sh.pending.lock().unwrap().as_mut() {
                p.decision = Some(d);
            }
            sh.decided.notify_all();
        }

        let caption = sh.overlay.lock().unwrap().caption.as_ref().map(|(t, _)| t.clone());
        let err = sh.last_error.lock().unwrap().clone();
        let tokens = sh.usage.lock().unwrap().total();
        let (label, color) = if let Some(p) = &pending {
            (format!("Agent wants to {p}"), Color32::WHITE)
        } else if let Some(c) = &caption {
            (format!("Agent: {c}"), AGENT_COLOR)
        } else if let (Some(e), true) = (&err, watching) {
            (e.clone(), WATCH_COLOR)
        } else if watching {
            (format!("watching · ~{} tokens sent", human(tokens)), Color32::LIGHT_GRAY)
        } else {
            ("portal · paused".to_string(), Color32::LIGHT_GRAY)
        };
        let clip = Rect::from_min_max(Pos2::new(bar.min.x + 26.0, bar.min.y), Pos2::new(x - 4.0, bar.max.y));
        painter.with_clip_rect(clip).text(
            Pos2::new(bar.min.x + 26.0, bar.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            color,
        );

        // Resizing from any edge or corner.
        let hover = ctx.input(|i| i.pointer.hover_pos());
        if let Some(d) = hover.and_then(|p| edge_at(p, full)) {
            ctx.set_cursor_icon(cursor_for(d));
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
            }
        }

        // Markers placed by the agent.
        let markers: Vec<(Pos2, String)> = sh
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

        if caption.is_some() || !markers.is_empty() || seen || pending.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
}

fn human(n: u64) -> String {
    if n >= 1000 { format!("{:.1}k", n as f64 / 1000.0) } else { n.to_string() }
}
