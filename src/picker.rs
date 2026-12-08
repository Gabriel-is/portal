//! "Portal a window": lists the windows on the current desktop. Tick one or more to watch
//! them directly (seen even when covered), or move the portal frame around one.

use crate::capture::{BAR, EDGE};
use crate::state::{Shared, Target};
use crate::theme::Theme;
use eframe::egui::{self, RichText, Stroke};
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const W: f32 = 420.0;

#[derive(Clone)]
struct Row {
    id: u32,
    app: String,
    title: String,
    rect: (f32, f32, f32, f32),
    minimized: bool,
    blocked: bool,
}

static LIST: Mutex<Option<(Instant, Vec<Row>)>> = Mutex::new(None);

fn rows(sh: &Shared) -> Vec<Row> {
    let mut g = LIST.lock().unwrap();
    if let Some((at, r)) = g.as_ref() {
        if at.elapsed() < Duration::from_secs(2) {
            return r.clone();
        }
    }
    let cfg = sh.cfg();
    let me = std::process::id();
    let skip = ["Dock", "Window Server", "WindowManager", "Control Center", "SystemUIServer", "Notification Center", "Spotlight", "Wallpaper", "loginwindow", "Menubar", "Program Manager"];
    let list: Vec<Row> = xcap::Window::all()
        .unwrap_or_default()
        .iter()
        .filter(|w| w.pid().map(|p| p != me).unwrap_or(true))
        .filter_map(|w| {
            let app = w.app_name().unwrap_or_default();
            let u = if cfg!(target_os = "macos") { 1.0 } else { w.current_monitor().and_then(|m| m.scale_factor()).unwrap_or(1.0) };
            let r = (w.x().ok()? as f32 / u, w.y().ok()? as f32 / u, w.width().ok()? as f32 / u, w.height().ok()? as f32 / u);
            if app.is_empty() || skip.contains(&app.as_str()) || r.2 < 80.0 || r.3 < 60.0 {
                return None;
            }
            Some(Row {
                id: w.id().ok()?,
                title: if cfg.privacy.share_window_titles { w.title().unwrap_or_default() } else { String::new() },
                app,
                rect: r,
                minimized: w.is_minimized().unwrap_or(false),
                blocked: crate::capture::window_blocked(&cfg, w),
            })
        })
        .collect();
    *g = Some((Instant::now(), list.clone()));
    list
}

fn label(r: &Row) -> String {
    if r.title.is_empty() { r.app.clone() } else { format!("{} — {}", r.app, r.title) }
}

/// Move the portal frame so its capture area matches the window. If the title bar would
/// go off the top of the display, keep the frame on screen and also watch the window
/// directly, so the part under the bar still reaches the agent.
fn frame_it(ctx: &egui::Context, sh: &Shared, r: &Row) {
    let (x, y, w, h) = r.rect;
    let top = xcap::Monitor::from_point((x + w / 2.0) as i32, (y + h / 2.0) as i32)
        .ok()
        .and_then(|m| m.y().ok())
        .map(|t| t as f32 + if cfg!(target_os = "macos") { 25.0 } else { 0.0 })
        .unwrap_or(0.0);
    let oy = (y - BAR).max(top);
    let pos = egui::pos2(x - EDGE, oy);
    let size = egui::vec2(w + 2.0 * EDGE, (y + h + EDGE) - oy);
    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::OuterPosition(pos));
    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::InnerSize(size));
    if oy > y - BAR {
        add(sh, r);
        sh.toast(format!("{} reaches the top of the screen: framed it and watching it directly too", r.app));
    }
}

fn add(sh: &Shared, r: &Row) {
    let mut t = sh.targets.lock().unwrap();
    if !t.iter().any(|t| t.id == r.id) {
        t.push(Target { id: r.id, label: label(r) });
    }
}

pub fn show(ctx: &egui::Context, sh: &Shared, t: &Theme) {
    if !sh.picker_open.load(Ordering::Relaxed) {
        return;
    }
    let list = rows(sh);
    let (x, y, w, _) = sh.window_rect.lock().unwrap().unwrap_or((40.0, 40.0, 0.0, 0.0));
    let h = (150.0 + list.len() as f32 * 40.0).min(640.0);
    let vb = egui::ViewportBuilder::default()
        .with_title("portal: windows")
        .with_position(egui::pos2((x + w / 2.0 - W / 2.0).max(8.0), y + 40.0))
        .with_inner_size([W, h])
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false);
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("portal-picker"), vb, |ctx, _| {
        let frame = egui::Frame::NONE.fill(t.panel).corner_radius(14.0).stroke(Stroke::new(1.0, t.track_edge)).inner_margin(14.0);
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            let ctx = ui.ctx().clone();
            ui.style_mut().spacing.item_spacing.y = 8.0;
            let (bar, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::click_and_drag());
            ui.painter().rect_filled(bar, 8.0, if r.hovered() { t.button_hover } else { t.track });
            ui.painter().text(bar.left_center() + egui::vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, "Portal a window", egui::FontId::proportional(16.0), t.text);
            if r.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::Grab);
            }
            if r.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            ui.label(RichText::new("Watch: the agent sees that window even when it's covered. Frame it: move the portal frame around it.").color(t.text_weak));
            if !sh.is_watching() {
                ui.label(RichText::new("Paused: press Watch on the frame to start.").color(t.agent));
            }
            let mut targets = sh.targets.lock().unwrap().clone();
            let mut frame_row = None;
            egui::ScrollArea::vertical().max_height(h - 150.0).show(ui, |ui| {
                ui.set_width(ui.available_width() - 8.0);
                for r in &list {
                    ui.horizontal(|ui| {
                        let mut on = targets.iter().any(|t| t.id == r.id);
                        let note = if r.blocked { " (blocked by privacy settings)" } else if r.minimized { " (minimised: can't be seen)" } else { "" };
                        ui.add_enabled_ui(!r.blocked, |ui| {
                            if ui.checkbox(&mut on, "").on_hover_text("Watch this window directly").changed() {
                                if on {
                                    targets.push(Target { id: r.id, label: label(r) });
                                } else {
                                    targets.retain(|t| t.id != r.id);
                                }
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add_enabled(!r.blocked && !r.minimized, egui::Button::new("Frame it")).clicked() {
                                frame_row = Some(r.clone());
                            }
                            ui.add(egui::Label::new(RichText::new(format!("{}{note}", label(r))).color(if r.blocked { t.text_weak } else { t.text })).truncate());
                        });
                    });
                }
            });
            *sh.targets.lock().unwrap() = targets.clone();
            if let Some(r) = frame_row {
                frame_it(&ctx, sh, &r);
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Watching {} window{} directly", targets.len(), if targets.len() == 1 { "" } else { "s" })).color(t.text_weak));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Done").clicked() {
                        sh.picker_open.store(false, Ordering::Relaxed);
                    }
                    if !targets.is_empty() && ui.button("Clear").clicked() {
                        sh.targets.lock().unwrap().clear();
                    }
                });
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            sh.picker_open.store(false, Ordering::Relaxed);
        }
        ctx.request_repaint_after(Duration::from_secs(2));
    });
}
