//! The floating card where agents show the user a checklist or a note. It's its own
//! always-on-top window beside the frame, so it never covers or gets into the capture.

use crate::state::{Shared, Step};
use crate::theme::Theme;
use eframe::egui::{self, Color32, RichText, Stroke};
use std::time::Instant;

const W: f32 = 360.0;

pub fn show(ctx: &egui::Context, sh: &Shared, t: &Theme) {
    let mut cards = sh.cards.lock().unwrap();
    if cards.note.as_ref().is_some_and(|(_, until)| until.is_some_and(|u| u <= Instant::now())) {
        cards.note = None;
    }
    if cards.checklist.is_none() && cards.note.is_none() {
        cards.pos = None;
        return;
    }
    let pos = *cards.pos.get_or_insert_with(|| {
        let (x, y, w, _) = sh.window_rect.lock().unwrap().unwrap_or((40.0, 40.0, 0.0, 0.0));
        let screen_w = ctx.input(|i| i.viewport().monitor_size).map(|s| s.x).unwrap_or(1440.0);
        if x + w + 12.0 + W < screen_w { (x + w + 12.0, y) } else { ((x - W - 12.0).max(8.0), y) }
    });
    let rows = cards.checklist.as_ref().map(|c| c.steps.len()).unwrap_or(0);
    let h = (120.0 + rows as f32 * 46.0 + if cards.note.is_some() { 120.0 } else { 0.0 }).min(720.0);
    drop(cards);
    let vb = egui::ViewportBuilder::default()
        .with_title("portal")
        .with_position(pos)
        .with_inner_size([W, h])
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
        .with_taskbar(false);
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("portal-cards"), vb, |ctx, _| {
        let frame = egui::Frame::NONE
            .fill(t.panel)
            .corner_radius(14.0)
            .stroke(Stroke::new(1.0, t.track_edge))
            .inner_margin(14.0);
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            let ctx = ui.ctx().clone();
            ui.style_mut().spacing.item_spacing.y = 8.0;
            let mut cards = sh.cards.lock().unwrap();
            let mut ticked: Option<(usize, String)> = None;
            let mut close = false;
            // Header: drag the title to move the card.
            let title = cards.checklist.as_ref().map(|c| c.title.clone()).unwrap_or_else(|| "Note".into());
            // A full-width grab bar with a grip, so it's clear where to hold the card.
            let (bar, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::click_and_drag());
            let p = ui.painter();
            let hot = r.hovered() || r.dragged();
            p.rect_filled(bar, 8.0, if hot { t.button_hover } else { t.track });
            for row in 0..3 {
                for col in 0..2 {
                    let c = egui::pos2(bar.min.x + 12.0 + col as f32 * 5.0, bar.center().y - 5.0 + row as f32 * 5.0);
                    p.circle_filled(c, 1.4, t.text_weak);
                }
            }
            let g = p.layout_no_wrap(title, egui::FontId::proportional(16.0), t.text);
            let clip = egui::Rect::from_min_max(egui::pos2(bar.min.x + 28.0, bar.min.y), egui::pos2(bar.max.x - 8.0, bar.max.y));
            p.with_clip_rect(clip).galley(egui::pos2(bar.min.x + 28.0, bar.center().y - g.size().y / 2.0), g, t.text);
            if r.dragged() {
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if r.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::Grab);
            }
            let r = r.on_hover_text("Drag to move");
            if r.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                    if let Some(c) = &cards.checklist {
                        if ui.button("Copy results").clicked() {
                            ctx.copy_text(report(&c.title, &c.steps));
                        }
                    }
                });
            });
            if let Some(c) = cards.checklist.as_mut() {
                let hint = if c.mode == "auto" { "The agent ticks steps as it sees them. Click a step to change it." } else { "Click a step to tick it." };
                ui.label(RichText::new(hint).color(t.text_weak));
                egui::ScrollArea::vertical().max_height(560.0).show(ui, |ui| {
                    for (i, s) in c.steps.iter_mut().enumerate() {
                        let (color, filled) = match s.state.as_str() {
                            "pass" => (Color32::from_rgb(48, 209, 88), true),
                            "fail" => (t.watch, true),
                            "skip" => (t.text_weak, true),
                            "active" => (t.agent, false),
                            _ => (t.text_weak, false),
                        };
                        let row = ui.horizontal(|ui| {
                            // Drawn status dot: fonts lack check/cross glyphs.
                            let (r, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                            let c = r.center();
                            if filled {
                                ui.painter().circle_filled(c, 8.0, color);
                                let k = Color32::BLACK;
                                match s.state.as_str() {
                                    "pass" => { ui.painter().line_segment([c + egui::vec2(-4.0, 0.0), c + egui::vec2(-1.0, 3.5)], Stroke::new(2.0, k)); ui.painter().line_segment([c + egui::vec2(-1.0, 3.5), c + egui::vec2(4.5, -3.5)], Stroke::new(2.0, k)); }
                                    "fail" => { ui.painter().line_segment([c + egui::vec2(-3.5, -3.5), c + egui::vec2(3.5, 3.5)], Stroke::new(2.0, k)); ui.painter().line_segment([c + egui::vec2(3.5, -3.5), c + egui::vec2(-3.5, 3.5)], Stroke::new(2.0, k)); }
                                    _ => { ui.painter().line_segment([c + egui::vec2(-4.0, 0.0), c + egui::vec2(4.0, 0.0)], Stroke::new(2.0, k)); }
                                }
                            } else {
                                ui.painter().circle_stroke(c, 7.5, Stroke::new(if s.state == "active" { 3.0 } else { 1.5 }, color));
                            }
                            ui.vertical(|ui| {
                                let mut txt = RichText::new(format!("{}. {}", i + 1, s.text)).color(t.text);
                                if s.state == "active" {
                                    txt = txt.strong();
                                }
                                ui.label(txt);
                                if !s.detail.is_empty() {
                                    ui.label(RichText::new(&s.detail).color(t.text_weak));
                                }
                                if !s.note.is_empty() {
                                    ui.label(RichText::new(&s.note).color(if s.state == "fail" { t.watch } else { t.text_weak }));
                                }
                            });
                        });
                        if row.response.interact(egui::Sense::click()).clicked() {
                            s.state = match s.state.as_str() { "pass" => "fail", "fail" => "skip", "skip" => "pending", _ => "pass" }.into();
                            s.by_user = true;
                            ticked = Some((i, s.state.clone()));
                        }
                    }
                });
            }
            if let Some((text, _)) = &cards.note {
                ui.separator();
                ui.label(RichText::new(text).color(t.text));
            }
            if close {
                cards.checklist = None;
                cards.note = None;
            }
            let event = ticked.and_then(|(i, state)| cards.checklist.as_ref().map(|c| format!("{}: step {} → {state}: {}", c.title, i + 1, c.steps[i].text)));
            drop(cards);
            if let Some(e) = event {
                sh.push_input("checklist", e, None);
            }
            if close {
                sh.push_input("checklist", "closed the card".into(), None);
            }
        });
    });
}

pub fn report(title: &str, steps: &[Step]) -> String {
    let mut out = format!("{title}\n");
    for (i, s) in steps.iter().enumerate() {
        out.push_str(&format!("{}. [{}] {}{}\n", i + 1, s.state, s.text, if s.note.is_empty() { String::new() } else { format!(" ({})", s.note) }));
    }
    out
}
