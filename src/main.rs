//! portal: frame part of your screen and let an AI agent watch it over MCP, filtered for privacy on your machine.

mod activity;
mod capture;
mod hooks;
mod place;
mod config;
mod hotkeys;
mod listen;
#[cfg(feature = "e2e")]
mod e2e;
mod mcp;
mod ocr;
mod panel;
mod privacy;
mod rex;
mod sentlog;
mod snip;
mod spotlight;
mod menubar;
mod cards;
mod picker;
mod annotate;
mod state;
mod stdio;
mod theme;
mod update;

use capture::{BAR, EDGE};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Pos2, Rect, ResizeDirection, Sense, Stroke, StrokeKind, Vec2, ViewportCommand,
};
use state::{Region, Shared};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;



struct Args {
    port: u16,
    bind: String,
    token: Option<String>,
    watch: bool,
}

const HELP: &str = "portal — frame part of your screen; AI agents watch it over MCP.

USAGE
  portal [--port N] [--bind 127.0.0.1] [--watch]      run the overlay and MCP server
  portal stdio [--port N]                             bridge stdin/stdout MCP to your running portal
  portal connect                                      print the command that adds portal to Claude Code
  portal token                                        print your access token (for HTTP clients)
  portal skill                                        print the agent skill (SKILL.md)
  portal preview <in.png> <out.png>                   show what secret redaction does to a screenshot
  portal config-path                                  print where settings live

Each macOS/Linux user gets their own port (7878 + uid - 501) and a token in their
own settings folder that only they can read, so one user's agents can't see
another user's screen. HTTP clients send 'Authorization: Bearer <portal token>'.

ENV
  PORTAL_PORT, PORTAL_TOKEN (override the defaults)

CONNECT
  Claude Code:  run `portal connect` and paste what it prints (uses stdio, no secret in config)
  stdio-only clients (many local-model apps): command `portal`, args [\"stdio\"]";

fn parse_args() -> Args {
    let mut a = Args {
        port: std::env::var("PORTAL_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or_else(default_port),
        bind: "127.0.0.1".into(),
        // Always require a token: other macOS users on this machine can reach localhost too.
        token: Some(std::env::var("PORTAL_TOKEN").ok().filter(|t| !t.is_empty()).unwrap_or_else(user_token)),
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
        Some("token") => {
            println!("{}", a.token.unwrap_or_default());
            std::process::exit(0);
        }
        Some("connect") => {
            let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "portal".into());
            println!("claude mcp add portal -- \"{exe}\" stdio");
            std::process::exit(0);
        }
        Some("skill") => {
            print!("{}", mcp::SKILL);
            std::process::exit(0);
        }
        Some("hear") => {
            it.next();
            let (Some(model), Some(wav)) = (it.next(), it.next()) else {
                eprintln!("usage: portal hear <ggml-model.bin> <16 kHz mono wav>   (dev aid: what Listen would do)");
                std::process::exit(2);
            };
            let bytes = std::fs::read(&wav).unwrap_or_else(|e| panic!("{wav}: {e}"));
            let samples = listen::wav_16k_mono(&bytes).unwrap_or_else(|e| panic!("{wav}: {e}"));
            let mut cfg = config::Config::load();
            cfg.sanitize();
            match listen::hear(&model, samples, &cfg) {
                Ok(()) => std::process::exit(0),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
        }
        Some("preview") => {
            it.next();
            let (Some(input), Some(output)) = (it.next(), it.next()) else {
                eprintln!("usage: portal preview <screenshot.png> <out.png>   (applies secret redaction as portal would)");
                std::process::exit(2);
            };
            let cfg = config::Config::load();
            let mut img = image::open(&input).unwrap_or_else(|e| panic!("{input}: {e}")).to_rgba8();
            match capture::redact_secrets(&mut img, &cfg, &privacy::Detector::new(&cfg.privacy), &[]) {
                Ok(r) => {
                    img.save(&output).expect("write output");
                    let rules: Vec<String> = r.areas.iter().map(|a| format!("[{}] {}x{} at {},{}", a.rule, a.x1 - a.x0, a.y1 - a.y0, a.x0, a.y0)).collect();
                    println!("{} line(s) hidden; wrote {output}\n--- hidden areas ---\n{}\n--- text an agent would get ---\n{}", r.lines, rules.join("\n"), r.text.join("\n"));
                    std::process::exit(0);
                }
                Err(e) => {
                    eprintln!("OCR failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("usage") => {
            it.next();
            let mut port = a.port;
            let mut json = false;
            while let Some(x) = it.next() {
                match x.as_str() {
                    "--port" => port = it.next().and_then(|p| p.parse().ok()).expect("--port needs a number"),
                    "--json" => json = true,
                    _ => {}
                }
            }
            // Prints nothing when portal isn't running, so status lines stay clean.
            let Some(body) = http_get(port, "/usage") else { std::process::exit(0) };
            if json {
                println!("{body}");
            } else if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                let n = v["tokens"].as_u64().unwrap_or(0);
                let budget = v["budget"].as_u64().unwrap_or(0);
                let dot = if v["watching"].as_bool() == Some(true) { "●" } else { "○" };
                if budget > 0 {
                    println!("{dot} portal {}/{}", human(n), human(budget));
                } else {
                    println!("{dot} portal {} tok", human(n));
                }
            }
            std::process::exit(0);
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
            // Started by the updater: give the old process a moment to release the port.
            "--after-update" => std::thread::sleep(Duration::from_millis(1500)),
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
    update::cleanup();
    // Dev aid: PORTAL_EXIT_AFTER=seconds quits a test instance on its own.
    if let Some(secs) = std::env::var("PORTAL_EXIT_AFTER").ok().and_then(|s| s.parse::<u64>().ok()) {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(secs));
            std::process::exit(0);
        });
    }
    let args = parse_args();
    let mut cfg = config::Config::load();
    cfg.sanitize();
    let shared = Arc::new(Shared::new(args.port, cfg));
    mcp::spawn(shared.clone(), args.bind.clone(), args.token.clone());
    capture::spawn(shared.clone());
    update::spawn_daily(shared.clone());
    listen::spawn(shared.clone());
    #[cfg(feature = "e2e")]
    e2e::spawn(shared.clone());

    // Where the frame was last time on this monitor setup.
    let mut vb = egui::ViewportBuilder::default().with_inner_size([900.0, 600.0]);
    if let Some(r) = place::saved() {
        vb = vb.with_position(r.min).with_inner_size(r.size());
    }
    let options = eframe::NativeOptions {
        viewport: vb
            .with_title("portal")
            .with_min_inner_size([220.0, 140.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_has_shadow(false)
            .with_always_on_top()
            .with_icon(std::sync::Arc::new(app_icon())),
        ..Default::default()
    };
    let watch = args.watch;
    eframe::run_native(
        "portal",
        options,
        Box::new(move |cc| {
            let _ = shared.egui_ctx.set(cc.egui_ctx.clone());
            // Ubuntu-Light has no arrows; Hack (already bundled for monospace) does.
            let mut fonts = egui::FontDefinitions::default();
            let prop = fonts.families.entry(egui::FontFamily::Proportional).or_default();
            prop.insert(prop.len().min(1), "Hack".into());
            cc.egui_ctx.set_fonts(fonts);
            if watch {
                shared.watching.store(true, Ordering::Relaxed);
            }
            let mut panel = panel::Panel::default();
            let mut c = shared.cfg();
            if !c.ui.onboarded {
                panel.open = Some(panel::Tab::Guide);
            } else if c.ui.seen_version != panel::VERSION {
                panel.open = Some(panel::Tab::News);
            }
            // Dev aid for checking layouts: PORTAL_OPEN=guide|news|settings.
            match std::env::var("PORTAL_OPEN").as_deref() {
                Ok("guide") => panel.open = Some(panel::Tab::Guide),
                Ok("news") => panel.open = Some(panel::Tab::News),
                Ok("settings") => panel.open = Some(panel::Tab::Settings),
                _ => {}
            }
            if c.ui.seen_version != panel::VERSION {
                c.ui.seen_version = panel::VERSION.into();
                shared.apply_config(c);
            }
            if panel.open.is_some() {
                shared.watching.store(false, Ordering::Relaxed);
            }
            let hotkeys = hotkeys::Hotkeys::new(&shared);
            Ok(Box::new(App { shared, hotkeys, passthrough: None, panel, theme: None, hidden: false, glass: None, snip: None, selftest: (std::env::var("PORTAL_SELFTEST").as_deref() == Ok("minimize")).then(|| (std::time::Instant::now(), 0)), ui_frames: 0, was_minimized: false, bar_known: false, placed: None, menu_open: false }))
        }),
    )
}

struct App {
    shared: Arc<Shared>,
    hotkeys: Option<hotkeys::Hotkeys>,
    passthrough: Option<bool>,
    panel: panel::Panel,
    /// The theme name last applied to egui.
    theme: Option<String>,
    hidden: bool,
    /// Whether the glass backdrop is currently applied.
    glass: Option<bool>,
    snip: Option<snip::Snip>,
    /// Dev aid: PORTAL_SELFTEST=minimize replays the minimise → hotkey → restore path and logs.
    selftest: Option<(std::time::Instant, u32)>,
    ui_frames: u64,
    /// Whether the window was minimised last frame, to catch the restore.
    was_minimized: bool,
    /// The title bar's position has been worked out for this window.
    bar_known: bool,
    /// The window's last rect and when it got there, to remember placement once it settles.
    placed: Option<(Rect, std::time::Instant, bool)>,
    /// The Place menu is open (so clicks reach it while watching).
    menu_open: bool,
}

impl App {
    fn set_watching(&self, on: bool) {
        if on {
            // The user pressing Watch is a way back from "don't watch" / "go dark".
            listen::clear(&self.shared, true);
        }
        self.shared.watching.store(on, Ordering::Relaxed);
        if !on {
            self.shared.frames.lock().unwrap().clear();
            self.shared.hidden.lock().unwrap().clear();
            ocr::forget();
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

    /// Runs every frame, even while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let sh = self.shared.clone();
        let cfg = sh.cfg();
        if let Some((t0, mut step)) = self.selftest {
            let s = t0.elapsed().as_secs_f32();
            let min = ctx.input(|i| i.viewport().minimized);
            let next = match step {
                0 if s > 1.0 => { eprintln!("selftest: minimise (frames so far {})", self.ui_frames); sh.watching.store(false, Ordering::Relaxed); ctx.send_viewport_cmd(ViewportCommand::Minimized(true)); true }
                1 if s > 2.5 => { eprintln!("selftest: hotkey while minimised (minimized={min:?})"); sh.toggle_requested.store(true, Ordering::Relaxed); if std::env::var("PORTAL_SELFTEST_SNIP").is_ok() { *sh.snip_requested.lock().unwrap() = Some(false); } true }
                2 if s > 4.0 => { eprintln!("selftest: 1.5s after the hotkey: minimized={min:?}, watching={}", sh.is_watching()); true }
                3 if s > 4.5 => { self.ui_frames = 0; true }
                4 if s > 7.0 => { eprintln!("selftest: after restore: minimized={min:?} watching={} passthrough={:?} snip_open={} ui frames in 2.5s={}", sh.is_watching(), self.passthrough, self.snip.is_some(), self.ui_frames); std::process::exit(0) }
                _ => false,
            };
            if next { step += 1; }
            self.selftest = Some((t0, step));
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        if let Some(h) = self.hotkeys.as_mut() {
            h.sync(&cfg.hotkeys, &cfg.shots);
        }
        // Minimised: a shortcut brings portal back first, so its result is on screen. Before,
        // a shortcut pressed while minimised could start watching or a snip out of sight, and
        // portal looked frozen after the restore.
        // The menu bar item (portal has no Dock icon on macOS).
        menubar::sync(&sh, sh.is_watching(), !self.hidden);
        if menubar::take(&menubar::QUIT) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if menubar::take(&menubar::OPEN_SETTINGS) {
            self.hidden = false;
            self.panel.open = Some(panel::Tab::Settings);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        let minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        let wants_window = sh.toggle_requested.load(Ordering::Relaxed)
            || sh.visible_toggle_requested.load(Ordering::Relaxed)
            || sh.snip_requested.lock().unwrap().is_some();
        if minimized && wants_window {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            if sh.visible_toggle_requested.swap(false, Ordering::Relaxed) {
                // Show/hide on a minimised portal means show.
                self.hidden = false;
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            }
        }
        if self.was_minimized && !minimized {
            // Restored: resend the click-through state and redraw right away.
            self.passthrough = None;
            ctx.request_repaint();
        }
        self.was_minimized = minimized;
        if self.snip.as_ref().is_some_and(|s| s.expired()) || (minimized && !wants_window && self.snip.is_some()) {
            // Never leave a frozen screen (or its Esc grab) up out of sight.
            self.snip = None;
        }
        if self.theme.as_deref() != Some(cfg.ui.theme.as_str()) {
            theme::apply(ctx, &theme::get(&cfg.ui.theme));
            self.theme = Some(cfg.ui.theme.clone());
        }
        if sh.toggle_requested.swap(false, Ordering::Relaxed) {
            let on = !sh.is_watching();
            if on && self.hidden {
                self.hidden = false;
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            }
            if on && !capture::has_screen_access() {
                // Show the setup card instead of capturing blank frames.
                capture::screen_access();
                self.panel.open = Some(panel::Tab::Guide);
            } else {
                if on {
                    self.panel.open = None;
                }
                self.set_watching(on);
            }
        }
        if sh.ears.toggle_requested.swap(false, Ordering::Relaxed) {
            let ears = &sh.ears;
            if ears.dark().ears {
                // Listen while dark means "listen again", not off.
                listen::clear(&sh, false);
                ears.on.store(true, Ordering::Relaxed);
            } else {
                let on = !ears.on.load(Ordering::Relaxed);
                ears.on.store(on, Ordering::Relaxed);
                if on && !listen::has_model(&cfg.listen.model) {
                    self.panel.open = Some(panel::Tab::Settings);
                }
            }
            ears.new_speech.notify_all();
        }
        if let Some(copy_path) = sh.snip_requested.lock().unwrap().take() {
            if self.snip.is_some() {
                // Pressing the shortcut again backs out.
                self.snip = None;
            } else {
                sh.snip_cancel.store(false, Ordering::Relaxed);
                match snip::Snip::begin(copy_path) {
                    Ok(s) => self.snip = Some(s),
                    Err(e) => sh.toast(e),
                }
            }
        }
        if sh.visible_toggle_requested.swap(false, Ordering::Relaxed) {
            self.hidden = !self.hidden;
            if self.hidden {
                // Never capture while the frame (the visible "you're being watched" sign) is hidden.
                self.set_watching(false);
            }
            ctx.send_viewport_cmd(ViewportCommand::Visible(!self.hidden));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.ui_frames += 1;
        let sh = self.shared.clone();
        let cfg = sh.cfg();
        exclude_from_capture(cfg.frame.all_spaces);
        let mut t = theme::get(&cfg.ui.theme);
        let fs = &cfg.frame;
        let hexc = |s: &str, d: Color32| config::parse_hex(s).map(|[r, g, b]| Color32::from_rgb(r, g, b)).unwrap_or(d);
        t.watch = hexc(&fs.watch_color, t.watch);
        t.paused = hexc(&fs.paused_color, t.paused);
        t.agent = hexc(&fs.agent_color, t.agent);
        let border = fs.border_width;
        // The capture area starts inside the drawn border (and any glow), so neither is ever captured.
        let inset = border + 4.0;
        if self.panel.open.is_some() && sh.is_watching() {
            self.set_watching(false);
        }
        let watching = sh.is_watching();
        let pending = sh.pending.lock().unwrap().as_ref().filter(|p| p.decision.is_none()).map(|p| p.summary.clone());

        // Paused in "border" or "hidden" style: the frame stays out of the way, clicks pass
        // through, and the title bar appears only while the pointer is on it.
        let quiet = !watching
            && fs.when_paused != "full"
            && self.panel.open.is_none()
            && pending.is_none()
            && self.snip.is_none()
            && !sh.picker_open.load(Ordering::Relaxed);
        let reveal = sh.over_chrome.load(Ordering::Relaxed);
        picker::follow(&ctx, &sh);

        // While watching, clicks pass through the inside; the bar and edges stay clickable.
        let pass = (watching || quiet) && !sh.over_chrome.load(Ordering::Relaxed) && !self.menu_open;
        if self.passthrough != Some(pass) {
            ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(pass));
            self.passthrough = Some(pass);
        }

        let want_glass = !watching && fs.glass && !quiet;
        let _ = (frame, &mut self.glass);

        let full = ui.max_rect();
        let (screen, native_ppp) = ctx.input(|i| (i.viewport().inner_rect, i.viewport().native_pixels_per_point));
        // The title bar sits on top, below the frame when the frame touches the top of the
        // screen, or floats as a pill when it touches both, so the capture area reaches any edge.
        let mut bar_pos = place::Bar::get(&sh);
        if let Some(sr) = screen {
            if let Some(work) = place::work_area(sr.center()) {
                let next = if place::held() {
                    bar_pos
                } else if self.bar_known { place::next_bar(bar_pos, &fs.bar, sr, work) } else { place::first_bar(&fs.bar, sr, work) };
                self.bar_known = true;
                if next != bar_pos {
                    next.set(&sh);
                    bar_pos = next;
                }
            }
            // Remember the placement once the frame has stayed put for a moment.
            match self.placed {
                Some((r, _, _)) if r == sr => {}
                _ => self.placed = Some((sr, std::time::Instant::now(), false)),
            }
            if let Some((r, at, false)) = self.placed {
                if at.elapsed() > Duration::from_millis(1500) {
                    place::save(r);
                    self.placed = Some((r, at, true));
                } else {
                    ctx.request_repaint_after(Duration::from_millis(1600));
                }
            }
        }
        let cap = place::cap_in(full, bar_pos, inset);
        let pill = bar_pos == place::Bar::Pill;
        // The bar, or the pill: folded small while watching unless the pointer is on it.
        let over = sh.over_chrome.load(Ordering::Relaxed);
        let folded = pill && (watching || quiet) && !over && pending.is_none() && self.panel.open.is_none();
        let bar = match bar_pos {
            place::Bar::Top => Rect::from_min_max(full.min, Pos2::new(full.max.x, full.min.y + BAR)),
            place::Bar::Bottom => Rect::from_min_max(Pos2::new(full.min.x, full.max.y - BAR), full.max),
            place::Bar::Pill => {
                let w = if folded { 132.0 } else { (cap.width() - 16.0).min(620.0).max(160.0) };
                Rect::from_min_size(Pos2::new(cap.max.x - 8.0 - w, cap.min.y + 8.0), Vec2::new(w, BAR))
            }
        };
        if let Some(sr) = screen {
            *sh.bar_rect.lock().unwrap() = Some((sr.min.x + bar.min.x - full.min.x, sr.min.y + bar.min.y - full.min.y, bar.width(), bar.height()));
        }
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
        if quiet && !reveal {
            let ring = cap.expand(border / 2.0 + 1.0);
            if fs.when_paused == "border" {
                painter.rect_stroke(ring, 10.0, Stroke::new(1.5, t.paused.gamma_multiply(0.8)), StrokeKind::Middle);
            }
            if let Some(h) = self.hotkeys.as_mut() {
                h.hold_escape(false);
            }
            cards::show(&ctx, &sh, &t);
            return;
        }
        let seen = sh.last_seen.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(700));
        let pulse = if watching && fs.effect == "pulse" {
            let s = (ctx.input(|i| i.time) * std::f64::consts::TAU / 2.4).sin() as f32;
            0.55 + 0.45 * (s * 0.5 + 0.5)
        } else {
            1.0
        };
        let accent = if seen {
            Color32::WHITE
        } else if watching {
            t.watch.gamma_multiply(fs.intensity)
        } else {
            t.paused
        };

        // Moving: drag the title bar (or anywhere inside while paused).
        let drag_area = if watching { bar } else { full };
        let drag = ui.interact(drag_area, ui.scope_id().with("move"), Sense::click_and_drag());
        if drag.drag_started() {
            // Moving the frame by hand stops it following a framed window.
            *sh.framed.lock().unwrap() = None;
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }

        if want_glass {
            // Smoked glass: a translucent tint over the whole frame with a faint top highlight.
            painter.rect_filled(full.shrink(1.0), 14.0, t.popup.gamma_multiply(0.72));
            let hl = if t.dark { Color32::from_white_alpha(22) } else { Color32::from_white_alpha(90) };
            painter.rect_stroke(full.shrink(1.5), 14.0, Stroke::new(1.0, hl), StrokeKind::Inside);
        }
        if !watching && !quiet && self.panel.open.is_none() {
            let msg = format!(
                "Paused — nothing is captured.\nDrag to move · drag an edge to resize\nWatch (or {}) to share this area",
                sh.watch_key()
            );
            let galley = painter.layout(msg, FontId::proportional(16.0), t.text, cap.width() - 40.0);
            let at = cap.center() - galley.size() / 2.0;
            if !want_glass {
                // Glass off means a clear frame: only the border and this small label, on a
                // chip so it reads over anything. (Before, it swapped the glass for a blue tint.)
                painter.rect_filled(Rect::from_min_size(at, galley.size()).expand2(Vec2::new(14.0, 10.0)), 10.0, t.popup.gamma_multiply(0.92));
            }
            painter.galley(at, galley, t.text);
        }

        let ring = cap.expand(border / 2.0 + 1.0);
        if watching && fs.effect != "none" {
            // A soft halo outside the border; "pulse" makes it breathe.
            for (i, a) in [0.30f32, 0.16, 0.07].iter().enumerate() {
                let w = border + 3.0 * (i as f32 + 1.0);
                painter.rect_stroke(ring, 10.0, Stroke::new(w, t.watch.gamma_multiply(a * pulse * fs.intensity)), StrokeKind::Outside);
            }
            if fs.effect == "pulse" {
                ctx.request_repaint_after(Duration::from_millis(33));
            }
        }
        painter.rect_stroke(ring, 10.0, Stroke::new(border, accent), StrokeKind::Middle);

        // Title bar.
        let caption = sh.overlay.lock().unwrap().caption.as_ref().map(|(t, _)| t.clone());
        let err = sh.last_error.lock().unwrap().clone();
        let toast = sh.toast.lock().unwrap().clone().filter(|(_, until)| *until > std::time::Instant::now()).map(|(m, _)| m);
        let update = sh.update.lock().unwrap().clone();
        'bar: {
        if folded {
            // The pill, folded: a light and one word; the full controls open under the pointer.
            painter.rect_filled(bar, BAR / 2.0, t.popup.gamma_multiply(0.55));
            painter.circle_filled(Pos2::new(bar.min.x + 16.0, bar.center().y), 4.5, if watching { t.watch } else { t.text_weak });
            let idle = watching && sh.idle.load(Ordering::Relaxed);
            let word = if !watching { "paused" } else if idle { "idle" } else { "watching" };
            painter.text(Pos2::new(bar.min.x + 28.0, bar.center().y), Align2::LEFT_CENTER, format!("portal · {word}"), FontId::proportional(13.0), t.text_weak);
            break 'bar;
        }
        let bar_bg = if pending.is_some() {
            t.agent.gamma_multiply(0.45)
        } else {
            t.popup.gamma_multiply(0.92)
        };
        painter.rect_filled(bar.shrink2(Vec2::new(0.0, 2.0)), 10.0, bar_bg);
        // Window controls where each platform puts them.
        let mac = cfg!(target_os = "macos");
        let mut text_x = bar.min.x + 12.0;
        let mut right = bar.max.x - 4.0;
        let mut win_action = None;
        if mac {
            // Traffic lights: close, minimize, zoom. Symbols appear when the pointer is over the group.
            let group = Rect::from_min_size(Pos2::new(bar.min.x + 6.0, bar.min.y), Vec2::new(66.0, BAR));
            let hot = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| group.contains(p));
            for (i, (col, glyph)) in [(0xFF5F57u32, "x"), (0xFEBC2E, "-"), (0x28C840, "+")].into_iter().enumerate() {
                let c = Pos2::new(bar.min.x + 18.0 + i as f32 * 20.0, bar.center().y);
                let color = Color32::from_rgb((col >> 16) as u8, (col >> 8) as u8, col as u8);
                let r = ui.interact(Rect::from_center_size(c, Vec2::splat(16.0)), ui.scope_id().with(("tl", i)), Sense::click());
                painter.circle_filled(c, 6.5, color);
                painter.circle_stroke(c, 6.5, Stroke::new(0.5, Color32::from_black_alpha(60)));
                if hot {
                    let g = Color32::from_black_alpha(150);
                    let k = 3.0;
                    match glyph {
                        "x" => {
                            painter.line_segment([c - Vec2::splat(k), c + Vec2::splat(k)], Stroke::new(1.2, g));
                            painter.line_segment([c + Vec2::new(-k, k), c + Vec2::new(k, -k)], Stroke::new(1.2, g));
                        }
                        "-" => {
                            painter.line_segment([c - Vec2::new(k + 0.5, 0.0), c + Vec2::new(k + 0.5, 0.0)], Stroke::new(1.4, g));
                        }
                        _ => {
                            painter.line_segment([c - Vec2::new(k, 0.0), c + Vec2::new(k, 0.0)], Stroke::new(1.3, g));
                            painter.line_segment([c - Vec2::new(0.0, k), c + Vec2::new(0.0, k)], Stroke::new(1.3, g));
                        }
                    }
                }
                if r.clicked() {
                    win_action = Some(i);
                }
            }
            text_x = bar.min.x + 84.0;
        } else {
            // Minimize, maximize, close on the right, Windows-style.
            for (i, kind) in [2usize, 1, 0].into_iter().enumerate() {
                let rr = Rect::from_min_max(Pos2::new(bar.max.x - 46.0 * (i as f32 + 1.0), bar.min.y), Pos2::new(bar.max.x - 46.0 * i as f32, bar.max.y));
                let r = ui.interact(rr, ui.scope_id().with(("wc", kind)), Sense::click());
                let fg = if r.hovered() && kind == 2 { Color32::WHITE } else { t.text };
                if r.hovered() {
                    painter.rect_filled(rr, 0.0, if kind == 2 { Color32::from_rgb(0xC4, 0x2B, 0x1C) } else { t.button_hover });
                }
                let c = rr.center();
                let k = 5.0;
                match kind {
                    2 => {
                        painter.line_segment([c - Vec2::splat(k), c + Vec2::splat(k)], Stroke::new(1.0, fg));
                        painter.line_segment([c + Vec2::new(-k, k), c + Vec2::new(k, -k)], Stroke::new(1.0, fg));
                    }
                    1 => {
                        painter.rect_stroke(Rect::from_center_size(c, Vec2::splat(2.0 * k)), 1.0, Stroke::new(1.0, fg), StrokeKind::Inside);
                    }
                    _ => {
                        painter.line_segment([c - Vec2::new(k, 0.0), c + Vec2::new(k, 0.0)], Stroke::new(1.0, fg));
                    }
                }
                if r.clicked() {
                    // Same order as the traffic lights: 0 close, 1 minimize, 2 maximize.
                    win_action = Some(match kind { 2 => 0, 0 => 1, _ => 2 });
                }
            }
            right = bar.max.x - 46.0 * 3.0 - 4.0;
        }
        match win_action {
            Some(0) => ctx.send_viewport_cmd(ViewportCommand::Close),
            Some(1) => {
                // Out of sight means not watching.
                self.set_watching(false);
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            Some(2) => {
                let maxed = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maxed));
            }
            _ => {}
        }
        painter.circle_filled(Pos2::new(text_x + 4.0, bar.center().y), 4.5, if watching { t.watch } else { t.text_weak });
        let mut text_x = text_x + 16.0;
        // Normal mode: hidden areas are just a count by the watch light ("● 3 hidden").
        let n_hidden = sh.hidden.lock().unwrap().len();
        if watching && n_hidden > 0 && cfg.ui.hidden_view != "outline" && last_error_none(&sh) {
            let ink = Color32::from_rgb(0xFF, 0xB0, 0x20);
            let g = painter.layout_no_wrap(format!("{n_hidden} hidden"), FontId::proportional(12.5), t.text);
            let chip = Rect::from_min_size(Pos2::new(text_x, bar.center().y - 10.0), Vec2::new(g.size().x + 22.0, 20.0));
            painter.rect_filled(chip, 10.0, t.track);
            painter.circle_filled(Pos2::new(chip.min.x + 9.0, chip.center().y), 3.5, ink);
            painter.galley(Pos2::new(chip.min.x + 16.0, chip.center().y - g.size().y / 2.0), g, t.text);
            let tip = format!("{n_hidden} area{} of this frame hidden from Claude. {} outlines them.", if n_hidden == 1 { "" } else { "s" }, if cfg.hotkeys.toggle_hidden_view.is_empty() { "Settings → Outline hidden areas".to_string() } else { cfg.hotkeys.toggle_hidden_view.clone() });
            if ui.interact(chip, ui.scope_id().with("hidden-chip"), Sense::click()).on_hover_text(tip).clicked() {
                let mut c = sh.cfg();
                c.ui.hidden_view = "outline".into();
                sh.apply_config(c);
            }
            text_x = chip.max.x + 8.0;
        }

        // Buttons, right to left.
        let mut x = right;
        // `gap` leaves empty space to the right of the button.
        let mut button = |ui: &mut egui::Ui, label: &str, w: f32, gap: f32| {
            x -= w;
            let r = Rect::from_min_size(Pos2::new(x, bar.min.y + 4.0), Vec2::new(w - 4.0 - gap, BAR - 8.0));
            ui.put(r, egui::Button::new(egui::RichText::new(label).size(14.0)).corner_radius(8.0))
        };
        if button(ui, if watching { "Pause" } else { "Watch" }, 76.0, 0.0).clicked() {
            sh.toggle_requested.store(true, Ordering::Relaxed);
        }
        let nw = sh.targets.lock().unwrap().len() + sh.rex_panes.lock().unwrap().len();
        if button(ui, &if nw > 0 { format!("Windows ({nw})") } else { "Windows".into() }, if nw > 0 { 108.0 } else { 86.0 }, 0.0).clicked() {
            let open = sh.picker_open.load(Ordering::Relaxed);
            sh.picker_open.store(!open, Ordering::Relaxed);
        }
        if button(ui, "?", 30.0, 0.0).clicked() {
            self.panel.open = if self.panel.open.is_some() { None } else { Some(panel::Tab::Guide) };
        }
        let place_btn = button(ui, "Place", 64.0, 0.0).on_hover_text("Snap the frame to half or a quarter of the screen, another display, or every Space");
        let below = bar_pos == place::Bar::Bottom;
        let menu = egui::Popup::menu(&place_btn)
            .align(if below { egui::RectAlign::TOP_END } else { egui::RectAlign::BOTTOM_END })
            .show(|ui| {
                let here = screen.map(|r| r.center()).and_then(place::work_area);
                for (k, name) in place::SNAPS {
                    if ui.button(*name).clicked() {
                        if let Some(work) = here {
                            *sh.framed.lock().unwrap() = None;
                            place::move_to(&ctx, place::snap(k, work));
                        }
                    }
                }
                if place::displays().len() > 1 && ui.button("Next display").clicked() {
                    if let Some(to) = screen.and_then(place::next_display) {
                        *sh.framed.lock().unwrap() = None;
                        place::move_to(&ctx, to);
                    }
                }
                ui.separator();
                let mut c = sh.cfg();
                let mut changed = false;
                if cfg!(target_os = "macos") {
                    changed |= ui.checkbox(&mut c.frame.all_spaces, "On every Space").changed();
                }
                ui.label(egui::RichText::new("Title bar").small());
                ui.horizontal(|ui| {
                    for (v, name) in [("auto", "Auto"), ("top", "Top"), ("bottom", "Below"), ("pill", "Pill")] {
                        changed |= ui.selectable_value(&mut c.frame.bar, v.to_string(), name).changed();
                    }
                });
                if changed {
                    sh.apply_config(c);
                    self.bar_known = false;
                }
            });
        self.menu_open = menu.is_some();
        if button(ui, "Settings", 80.0, 0.0).clicked() {
            self.panel.open = Some(panel::Tab::Settings);
        }
        if let update::Status::Available { version, .. } = &update {
            if button(ui, &format!("Update {version}"), 110.0, 0.0).clicked() {
                update::install(sh.clone());
            }
        }
        let mut decide = None;
        if pending.is_some() {
            // Wide enough not to wrap, with a gap so Allow isn't hit by mistake.
            if button(ui, "Deny", 72.0, 0.0).clicked() {
                decide = Some(false);
            }
            if button(ui, "Allow", 78.0 + 18.0, 18.0).clicked() {
                decide = Some(true);
            }
        }
        // The bar's one line can't hold a long request, so list every change in full, one
        // per line, next to the bar. Allow approves exactly what's listed here.
        if let Some(p) = &pending {
            let items: Vec<&str> = p.split("; ").collect();
            let width = (full.width() - 32.0).clamp(200.0, 560.0);
            let (pos, pivot) = match bar_pos {
                place::Bar::Bottom => (Pos2::new(bar.min.x + 12.0, bar.min.y - 6.0), Align2::LEFT_BOTTOM),
                _ => (Pos2::new(bar.min.x + 12.0, bar.max.y + 6.0), Align2::LEFT_TOP),
            };
            egui::Area::new(egui::Id::unique("approval-details"))
                .fixed_pos(pos)
                .pivot(pivot)
                .interactable(false)
                .order(egui::Order::Foreground)
                .show(&ctx, |ui| {
                    egui::Frame::new().fill(t.popup).stroke(egui::Stroke::new(1.0, t.agent)).corner_radius(8.0).inner_margin(10.0).show(ui, |ui| {
                        ui.set_max_width(width);
                        ui.label(egui::RichText::new(format!("An agent asks to make {} change{}. Allow approves all of them:", items.len(), if items.len() == 1 { "" } else { "s" })).color(t.text).strong());
                        for i in &items {
                            ui.label(egui::RichText::new(format!("• {i}")).color(t.text));
                        }
                    });
                });
        }
        if let Some(d) = decide {
            if let Some(p) = sh.pending.lock().unwrap().as_mut() {
                p.decision = Some(d);
            }
            sh.decided.notify_all();
        }

        let tokens = sh.usage.lock().unwrap().total();
        let dark = sh.ears.dark();
        let listening = sh.ears.on.load(Ordering::Relaxed);
        let ears_status = sh.ears.status();
        let (label, color) = if let Some(p) = &pending {
            (match p.split("; ").count() {
                1 => format!("Agent wants to {p}"),
                n => format!("Agent asks for {n} changes (listed below)"),
            }, t.text)
        } else if let Some(m) = &toast {
            (m.clone(), t.text)
        } else if let Some(c) = &caption {
            (format!("Agent: {c}"), t.agent)
        } else if let update::Status::Installing(m) = &update {
            (format!("Updating: {m}"), t.accent)
        } else if dark.any() {
            let back = cfg.listen.back_phrases.first().cloned().unwrap_or_default();
            let eyes = if dark.eyes { "watching off" } else if watching { "watching" } else { "paused" };
            let ears = if dark.ears { "listening off" } else if listening { "listening" } else { "not listening" };
            (format!("private · {ears} · {eyes} · say \"{back}\""), t.accent)
        } else if listening && ears_status != "listening" && ears_status != "off" && !watching {
            (format!("Listen: {ears_status}"), t.text)
        } else if let (Some(e), true) = (&err, watching) {
            (e.clone(), t.watch)
        } else if watching {
            let n = sh.hidden.lock().unwrap().len();
            let nw = sh.targets.lock().unwrap().len() + sh.rex_panes.lock().unwrap().len();
            let word = if sh.idle.load(Ordering::Relaxed) { "watching · idle" } else { "watching" };
            let mut base = if cfg.ui.token_meter { word.to_string() } else { format!("{word} · ~{} tokens sent", human(tokens)) };
            if listening {
                base = if ears_status == "listening" { format!("{base} · listening") } else { format!("{base} · Listen: {ears_status}") };
            }
            if nw > 0 {
                base += &format!(" · +{nw} source{}", if nw == 1 { "" } else { "s" });
            }
            if n > 0 && cfg.ui.hidden_view == "outline" {
                (format!("{base} · {n} area{} hidden from Claude", if n == 1 { "" } else { "s" }), t.text)
            } else {
                (base, t.text_weak)
            }
        } else {
            (if listening { "portal · paused · listening".to_string() } else { "portal · paused".to_string() }, t.text_weak)
        };
        let mut label_end = x - 4.0;
        if cfg.ui.token_meter && pending.is_none() && (tokens > 0 || watching) {
            let budget = cfg.tokens.session_budget;
            let txt = if budget > 0 { format!("{} / {}", human(tokens), human(budget)) } else { format!("{} tok", human(tokens)) };
            let g = painter.layout_no_wrap(txt, FontId::monospace(13.0), t.text_weak);
            let pill = Rect::from_min_size(Pos2::new(x - 12.0 - g.size().x - 16.0, bar.center().y - 11.0), egui::vec2(g.size().x + 16.0, 22.0));
            if pill.min.x > text_x + 120.0 {
                painter.rect_filled(pill, 11.0, t.track);
                if budget > 0 {
                    let frac = (tokens as f32 / budget as f32).clamp(0.0, 1.0);
                    let fill = if frac > 0.9 { t.watch } else if frac > 0.7 { t.agent } else { t.accent };
                    let mut r = pill;
                    r.set_width(pill.width() * frac);
                    painter.rect_filled(r, 11.0, fill.gamma_multiply(0.35));
                }
                let tip = format!("Tokens portal has sent since the last reset{}", if budget > 0 { format!(" (budget {budget})") } else { String::new() });
                ui.interact(pill, ui.scope_id().with("token-meter"), egui::Sense::hover()).on_hover_text(tip);
                painter.galley(pill.center() - g.size() / 2.0, g, t.text_weak);
                label_end = pill.min.x - 8.0;
            }
        }
        let clip = Rect::from_min_max(Pos2::new(text_x, bar.min.y), Pos2::new(label_end, bar.max.y));
        painter.with_clip_rect(clip).text(
            Pos2::new(text_x, bar.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14.5),
            color,
        );
        }

        if sh.snip_cancel.swap(false, Ordering::Relaxed) {
            self.snip = None;
        }
        if let Some(h) = self.hotkeys.as_mut() {
            h.hold_escape(self.snip.is_some());
        }
        if let Some(s) = self.snip.as_mut() {
            match s.show(&ctx, t.accent) {
                Some(snip::Outcome::Done(r)) => {
                    let s = self.snip.take().unwrap();
                    match s.finish(r, &sh, &ctx) {
                        Ok(m) => sh.toast(m),
                        Err(e) => sh.toast(e),
                    }
                }
                Some(snip::Outcome::Cancel) => self.snip = None,
                None => {}
            }
        }
        cards::show(&ctx, &sh, &t);
        picker::show(&ctx, &sh, &t);
        if self.panel.open.is_some() {
            let errs = self.hotkeys.as_ref().map(|h| h.errors.clone()).unwrap_or_default();
            self.panel.show(ui, cap.shrink(8.0), &sh, &t, &errs);
        }

        // Resizing from any edge or corner.
        let hover = ctx.input(|i| i.pointer.hover_pos());
        if let Some(d) = hover.and_then(|p| edge_at(p, full)) {
            ctx.set_cursor_icon(cursor_for(d));
            if ctx.input(|i| i.pointer.primary_pressed()) {
                *sh.framed.lock().unwrap() = None;
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
            }
        }

        // What the agent can't see: blacked-out areas of the last frame, or the whole frame
        // when capture is failing. Shown only while watching (otherwise nothing is sent).
        if watching {
            if let Some(e) = &err {
                painter.rect_filled(cap, 0.0, Color32::from_black_alpha(70));
                let g = painter.layout(format!("Claude can't see this frame\n{e}"), FontId::proportional(15.0), Color32::WHITE, (cap.width() - 48.0).max(120.0));
                let r = Rect::from_center_size(cap.center(), g.size()).expand(12.0);
                painter.rect_filled(r, 10.0, Color32::from_black_alpha(200));
                painter.galley(r.min + Vec2::splat(12.0), g, Color32::WHITE);
            } else {
                let areas = if cfg.ui.hidden_view == "outline" { sh.hidden.lock().unwrap().clone() } else { vec![] };
                let ink = Color32::from_rgb(0xFF, 0xB0, 0x20);
                for (a, rule) in areas.iter() {
                    let a = *a;
                    let r = Rect::from_min_size(
                        Pos2::new(cap.min.x + a[0] * cap.width(), cap.min.y + a[1] * cap.height()),
                        Vec2::new(a[2] * cap.width(), a[3] * cap.height()),
                    )
                    .intersect(cap);
                    if r.width() < 2.0 || r.height() < 2.0 {
                        continue;
                    }
                    painter.rect_stroke(r, 2.0, Stroke::new(1.5, ink.gamma_multiply(0.9)), StrokeKind::Inside);
                    // Light diagonal hatching, so the content under it stays readable for the user.
                    let hatch = painter.with_clip_rect(r);
                    let step = 10.0;
                    let mut d = -r.height();
                    while d < r.width() {
                        hatch.line_segment(
                            [Pos2::new(r.min.x + d, r.max.y), Pos2::new(r.min.x + d + r.height(), r.min.y)],
                            Stroke::new(1.0, ink.gamma_multiply(0.35)),
                        );
                        d += step;
                    }
                    // Each area says which rule hid it, so false alarms are easy to report.
                    if r.height() >= 12.0 && r.width() >= 40.0 {
                        let g = painter.layout_no_wrap(format!("hidden · {rule}"), FontId::proportional(11.5), Color32::BLACK);
                        let at = Pos2::new(r.max.x - g.size().x - 6.0, r.min.y + 2.0).max(Pos2::new(r.min.x + 2.0, cap.min.y));
                        painter.rect_filled(Rect::from_min_size(at, g.size()).expand(3.0), 4.0, ink);
                        painter.galley(at, g, Color32::BLACK);
                    }
                }
            }
        }

        // Marks placed by the agent (point, draw, annotate show:true): each kind drawn as
        // annotate draws it, stroking in over ~0.45 s and fading out over the last 0.8 s.
        let now = std::time::Instant::now();
        let markers: Vec<state::Marker> = {
            let mut ov = sh.overlay.lock().unwrap();
            // Capture prunes these only while watching; without this an expired mark kept
            // the overlay repainting at 60 fps forever.
            ov.markers.retain(|m| m.until > now);
            ov.markers.clone()
        };
        let mut animating = false;
        let mut numbers = 0;
        let at = |fx: f32, fy: f32| Pos2::new(cap.min.x + fx * cap.width(), cap.min.y + fy * cap.height());
        let fade = |m: &state::Marker| {
            let (age, left) = (now.saturating_duration_since(m.born).as_secs_f32(), m.until.saturating_duration_since(now).as_secs_f32());
            (age / 0.15).min(1.0) * (left / 0.8).min(1.0)
        };
        // Spotlights first, so other marks land on top of the dimming.
        let spots: Vec<spotlight::Spot> = markers.iter().filter(|m| m.kind == spotlight::KIND).map(|m| spotlight::Spot {
            rect: Rect::from_min_size(at(m.fx, m.fy), Vec2::new(m.fw * cap.width(), m.fh * cap.height())),
            color: m.color.unwrap_or([255, 214, 10]),
            n: m.n,
            alpha: fade(m),
        }).collect();
        // Never over portal's own panel or a question waiting for the user, and not over the pill.
        if watching && self.panel.open.is_none() && pending.is_none() {
            spotlight::paint(&painter, cap, &spots, bar, HIDDEN_FROM_CAPTURE.load(Ordering::Relaxed));
        }
        for m in &markers {
            if m.born > now {
                animating = true;
                continue;
            }
            let age: f32 = now.saturating_duration_since(m.born).as_secs_f32();
            let left = m.until.saturating_duration_since(now).as_secs_f32();
            let alpha = fade(m);
            let p: f32 = 1.0 - (1.0 - (age / 0.45).min(1.0)).powi(3); // ease-out
            if age < 0.45 || left < 0.8 {
                animating = true;
            }
            if m.kind == spotlight::KIND {
                continue;
            }
            let base = m.color.map(|c| Color32::from_rgb(c[0], c[1], c[2])).unwrap_or(t.agent);
            let col = base.gamma_multiply(alpha);
            let stroke = Stroke::new(3.0, col);
            let p0 = at(m.fx, m.fy);
            let size = Vec2::new(m.fw * cap.width(), m.fh * cap.height());
            let r = Rect::from_min_size(p0, size.max(Vec2::splat(1.0)));
            let mut label_at = p0 + Vec2::new(20.0, -10.0);
            match m.kind.as_str() {
                "box" | "blur" => {
                    // Trace the outline clockwise from the top-left corner.
                    let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
                    let total = 2.0 * (r.width() + r.height());
                    let mut remain = total * p;
                    for w in pts.windows(2) {
                        let len = (w[1] - w[0]).length();
                        if remain <= 0.0 {
                            break;
                        }
                        let k = (remain / len).min(1.0);
                        painter.line_segment([w[0], w[0] + (w[1] - w[0]) * k], stroke);
                        remain -= len;
                    }
                    if m.kind == "blur" {
                        painter.rect_filled(r, 2.0, base.gamma_multiply(0.25 * alpha));
                    }
                    label_at = r.left_top() + Vec2::new(0.0, -22.0);
                }
                "circle" => {
                    let c = r.center();
                    let (rx, ry) = (r.width() / 2.0, r.height() / 2.0);
                    let n = 64;
                    let upto = ((n as f32) * p).ceil() as usize;
                    let pts: Vec<Pos2> = (0..=upto.min(n)).map(|i| {
                        let a = -std::f32::consts::FRAC_PI_2 + i as f32 / n as f32 * std::f32::consts::TAU;
                        c + Vec2::new(rx * a.cos(), ry * a.sin())
                    }).collect();
                    painter.add(egui::Shape::line(pts, stroke));
                    label_at = r.left_top() + Vec2::new(0.0, -22.0);
                }
                "arrow" => {
                    let p1 = at(m.fx2, m.fy2);
                    let tip = p0 + (p1 - p0) * p;
                    painter.line_segment([p0, tip], stroke);
                    if p > 0.6 {
                        let dir = (p1 - p0).normalized();
                        let n = Vec2::new(-dir.y, dir.x);
                        let head = 14.0 * ((p - 0.6) / 0.4).min(1.0);
                        painter.add(egui::Shape::convex_polygon(vec![tip, tip - dir * head + n * head * 0.55, tip - dir * head - n * head * 0.55], col, Stroke::NONE));
                    }
                    label_at = p0 + Vec2::new(-4.0, -24.0);
                }
                "highlight" => {
                    let mut hr = r;
                    hr.set_width(r.width() * p);
                    painter.rect_filled(hr, 2.0, base.gamma_multiply(0.30 * alpha));
                    label_at = r.left_top() + Vec2::new(0.0, -22.0);
                }
                "number" => {
                    numbers += 1;
                    let txt = if m.label.is_empty() { numbers.to_string() } else { m.label.clone() };
                    let rad = 13.0 * (0.6 + 0.4 * p);
                    painter.circle_filled(p0, rad, col);
                    painter.text(p0, Align2::CENTER_CENTER, txt, FontId::proportional(14.0), spotlight::rgb(spotlight::ink([base.r(), base.g(), base.b()])).gamma_multiply(alpha));
                    continue;
                }
                "text" => {
                    label_at = p0;
                }
                _ => {
                    // point: a ring that settles onto the spot.
                    painter.circle_stroke(p0, 16.0 + 10.0 * (1.0 - p), stroke);
                    painter.circle_filled(p0, 3.0, col);
                }
            }
            if !m.label.is_empty() {
                // A neutral chip with a dot in the mark's colour reads on any background.
                let galley = painter.layout_no_wrap(m.label.clone(), FontId::proportional(14.0), t.text.gamma_multiply(alpha));
                let chip = Rect::from_min_size(label_at, galley.size() + Vec2::new(14.0, 0.0)).expand2(Vec2::new(8.0, 4.0));
                painter.rect(chip, 7.0, t.panel.gamma_multiply(0.95 * alpha), Stroke::new(1.0, t.track_edge.gamma_multiply(alpha)), egui::StrokeKind::Inside);
                painter.circle_filled(Pos2::new(label_at.x + 4.0, chip.center().y), 4.0, col);
                painter.galley(label_at + Vec2::new(14.0, 0.0), galley, t.text.gamma_multiply(alpha));
            }
        }
        if animating {
            ctx.request_repaint_after(Duration::from_millis(16));
        }

        if caption.is_some() || !markers.is_empty() || seen || pending.is_some() || matches!(update, update::Status::Installing(_)) || toast.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }
}

fn last_error_none(sh: &Shared) -> bool {
    sh.last_error.lock().unwrap().is_none()
}

/// A tiny localhost GET for `portal usage`; None if portal isn't answering.
/// 7878 for the first user, 7879 for the next, and so on, so users never share a port.
fn default_port() -> u16 {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn getuid() -> u32;
        }
        let uid = unsafe { getuid() };
        return 7878u32.saturating_add(uid.saturating_sub(501)).min(65000) as u16;
    }
    #[allow(unreachable_code)]
    7878
}

/// This user's access token, created on first use in their settings folder (mode 600).
fn user_token() -> String {
    token_at(&config::path().with_file_name("token"))
}

/// Reads the token at `path`, or makes a new one there. A token file that other users
/// can read (left by an older build) is tightened to 600 before it's used.
fn token_at(path: &std::path::Path) -> String {
    if let Ok(t) = std::fs::read_to_string(path) {
        let t = t.trim().to_string();
        if t.len() >= 32 {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o077 != 0) {
                    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
                }
            }
            return t;
        }
    }
    // 24 bytes from the OS's secure random source, on every platform.
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).expect("the OS random source is unavailable");
    let t: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    if let Ok(mut f) = o.open(path) {
        use std::io::Write;
        let _ = f.write_all(t.as_bytes());
    }
    t
}

#[cfg(test)]
mod token_tests {
    #[test]
    fn only_windows_2004_and_later_hides_windows_from_captures() {
        assert!(!super::can_hide_windows(0), "unknown version");
        assert!(!super::can_hide_windows(17763) && !super::can_hide_windows(18363));
        assert!(super::can_hide_windows(19041) && super::can_hide_windows(26100));
    }

    #[test]
    fn token_is_random_private_and_kept() {
        let dir = std::env::temp_dir().join(format!("portal-token-test-{}", std::process::id()));
        let p = dir.join("token");
        let a = super::token_at(&p);
        assert_eq!(a.len(), 48);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(super::token_at(&p), a, "the same token comes back");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
            // An old world-readable token file is tightened.
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(super::token_at(&p), a);
            assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let other = dir.join("token2");
        assert_ne!(super::token_at(&other), a);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn http_get(port: u16, path: &str) -> Option<String> {
    use std::io::{Read, Write};
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(300)).ok()?;
    s.set_read_timeout(Some(std::time::Duration::from_millis(800))).ok()?;
    let tok = std::env::var("PORTAL_TOKEN").ok().filter(|t| !t.is_empty()).unwrap_or_else(user_token);
    write!(s, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {tok}\r\nConnection: close\r\n\r\n").ok()?;
    let mut buf = String::new();
    s.read_to_string(&mut buf).ok()?;
    let (head, body) = buf.split_once("\r\n\r\n")?;
    head.starts_with("HTTP/1.1 200").then(|| body.to_string())
}

fn human(n: u64) -> String {
    if n >= 1000 { format!("{:.1}k", n as f64 / 1000.0) } else { n.to_string() }
}

fn app_icon() -> egui::IconData {
    let img = image::load_from_memory(include_bytes!("../assets/icon-256.png")).expect("bundled icon").to_rgba8();
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}

/// Whether portal's drawings stay out of its captures. Without that, dimming would darken what
/// the privacy filter reads, and it could miss a secret.
///
/// Taken as given on the Mac, because xcap's stills use CGWindowListCreateImage, which honours
/// it. Check again if xcap moves them to ScreenCaptureKit.
static HIDDEN_FROM_CAPTURE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(cfg!(target_os = "macos"));

/// Windows builds that can leave a window out of captures (10 version 2004 and later). Older
/// ones accept the request but show the window as a black box, which would blank the picture.
#[cfg(any(windows, test))]
fn can_hide_windows(build: u32) -> bool {
    build >= 19041
}

/// The real Windows build number; 0 if it can't be read. (GetVersionEx reports an old one to
/// apps without a manifest.)
#[cfg(windows)]
fn windows_build() -> u32 {
    use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
    }
    static BUILD: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *BUILD.get_or_init(|| {
        let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
        if unsafe { RtlGetVersion(&mut v) } == 0 { v.dwBuildNumber } else { 0 }
    })
}

/// Keep portal's own windows (frame drawings, cards, picker) out of every capture, so
/// the agent and screenshots see the screen, not portal. macOS: NSWindowSharingNone. Windows
/// 10 2004 and later: WDA_EXCLUDEFROMCAPTURE; `HIDDEN_FROM_CAPTURE` says whether it worked.
/// Also puts portal's windows on every Space (macOS desktops) when the user asked.
fn exclude_from_capture(all_spaces: bool) {
    #[cfg(not(target_os = "macos"))]
    let _ = all_spaces;
    #[cfg(windows)]
    unsafe {
        use windows::core::BOOL;
        use windows::Win32::Foundation::{HWND, LPARAM};
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, IsWindowVisible, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
        static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
        let mut last = LAST.lock().unwrap();
        if last.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return;
        }
        *last = Some(std::time::Instant::now());
        if !can_hide_windows(windows_build()) {
            return;
        }
        // Every portal window belongs to this (the UI) thread. Helper windows that never show
        // may refuse; only visible ones matter.
        unsafe extern "system" fn hide(w: HWND, all: LPARAM) -> BOOL {
            unsafe {
                if IsWindowVisible(w).as_bool() && SetWindowDisplayAffinity(w, WDA_EXCLUDEFROMCAPTURE).is_err() {
                    *(all.0 as *mut bool) = false;
                }
            }
            true.into()
        }
        let mut all = true;
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(hide), LPARAM(&mut all as *mut bool as isize));
        HIDDEN_FROM_CAPTURE.store(all, Ordering::Relaxed);
    }
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
        let mut last = LAST.lock().unwrap();
        if last.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
            return;
        }
        *last = Some(std::time::Instant::now());
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if app.is_null() {
            return;
        }
        let wins: *mut AnyObject = msg_send![app, windows];
        if wins.is_null() {
            return;
        }
        let n: usize = msg_send![wins, count];
        for i in 0..n {
            let w: *mut AnyObject = msg_send![wins, objectAtIndex: i];
            if !w.is_null() {
                let _: () = msg_send![w, setSharingType: 0usize];
                // NSWindowCollectionBehaviorCanJoinAllSpaces | FullScreenAuxiliary
                const ALL: usize = 1 | (1 << 8);
                let b: usize = msg_send![w, collectionBehavior];
                let want = if all_spaces { b | ALL } else { b & !ALL };
                if want != b {
                    let _: () = msg_send![w, setCollectionBehavior: want];
                }
            }
        }
    }
}
