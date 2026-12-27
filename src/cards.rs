//! The floating card where agents show the user a checklist or a note. It's its own
//! always-on-top window beside the frame, so it never covers or gets into the capture.
//! It fits its text until the user resizes it, and stays where the user drags it.

use crate::spotlight::Legend;
use crate::state::{Checklist, Note, Shared, Step};
use crate::theme::Theme;
use eframe::egui::{self, Color32, RichText, Stroke};
use std::time::Instant;

const W: f32 = 420.0;
const MIN: (f32, f32) = (260.0, 120.0);
/// See-through edge around the card, for its shadow and the resize handles.
const EDGE: f32 = 16.0;
/// Space between the frame and the card. More than `EDGE`, so the card's see-through margin
/// never covers the frame's own resize edge.
const GAP: f32 = 24.0;
const HEADER: f32 = 46.0;
const PAD: egui::Vec2 = egui::vec2(18.0, 16.0);
const FADE: f32 = 0.15;

/// The card window: where it is, how big, and how far through its fade. Sizes are the card's
/// own, without `EDGE`.
#[derive(Default)]
pub struct View {
    /// Where portal put the card, in screen points.
    pos: Option<(f32, f32)>,
    /// Where the user dragged it, and where the frame was then. Used again for the next card
    /// as long as the frame hasn't moved.
    moved: Option<((f32, f32), (f32, f32))>,
    /// Sizes the user chose. The height is forgotten when the card closes.
    user_w: Option<f32>,
    user_h: Option<f32>,
    /// How far from the card's corner the user grabbed a resize handle.
    grab: egui::Vec2,
    /// Height that fits everything, measured from the last time it was drawn.
    fit_h: Option<f32>,
    /// Height on screen now, easing towards the target.
    h: f32,
    opened: Option<Instant>,
    /// What was showing, kept to fade it out after it's closed.
    last: Option<Content>,
    closing: Option<Instant>,
    /// The note and list last drawn, to notice new ones.
    seen: (u64, u64),
}

#[derive(Clone, Default)]
struct Content {
    list: Option<Checklist>,
    note: Option<Note>,
    legend: Option<Legend>,
}

fn key(v: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::hash::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

impl View {
    /// The card's size on screen, or None when nothing is showing.
    pub fn size(&self) -> Option<(f32, f32)> {
        (self.opened.is_some() && self.closing.is_none()).then(|| (self.user_w.unwrap_or(W), self.h))
    }

    fn target_h(&self, screen_h: f32) -> f32 {
        if let Some(h) = self.user_h {
            return h;
        }
        let fit = self.fit_h.unwrap_or(MIN.1);
        // A card the user dragged isn't moved up to make room, so it scrolls sooner instead.
        let room = match self.moved {
            Some(((_, y), _)) if (0.0..screen_h).contains(&y) => (screen_h - y - 8.0).max(MIN.1),
            _ => f32::INFINITY,
        };
        fit.min(screen_h * 0.6).min(room)
    }

    /// Where the card goes this pass. Portal picks the place until the user drags the card;
    /// after that it's left alone until the frame moves.
    fn position(&mut self, frame: (f32, f32, f32, f32), size: (f32, f32), screen: (f32, f32)) -> (f32, f32) {
        let near = |a: (f32, f32)| (a.0 - frame.0).abs() < 2.0 && (a.1 - frame.1).abs() < 2.0;
        match (self.pos, self.moved) {
            (Some(p), Some(_)) => p,
            (None, Some((p, f))) if near(f) => p,
            // It stays put, except to make room for longer text. Not while the user sets the height.
            (Some(p), None) if self.opened.is_some() => (p.0, if self.user_h.is_some() { p.1 } else { fit_y(p.1, size.1, screen.1) }),
            _ => {
                self.moved = None;
                place((frame.0, frame.1, frame.2), size, screen)
            }
        }
    }

    fn reset(&mut self) {
        *self = View { moved: self.moved, user_w: self.user_w, ..Default::default() };
    }
}

/// One step of easing from `from` to `to`; lands exactly.
fn ease(from: f32, to: f32, dt: f32) -> f32 {
    let next = from + (to - from) * (1.0 - (-dt * 18.0).exp());
    if (to - next).abs() < 0.5 { to } else { next }
}

/// Where the card opens: right of the frame if it fits, else left of it, and never running off
/// the bottom of the main screen.
fn place(frame: (f32, f32, f32), size: (f32, f32), screen: (f32, f32)) -> (f32, f32) {
    let (x, y, w) = frame;
    let px = if x + w + GAP + size.0 < screen.0 { x + w + GAP } else { (x - size.0 - GAP).max(8.0) };
    (px, fit_y(y, size.1, screen.1))
}

/// Moves a card up if it would run off the bottom. Another monitor's coordinates fall outside
/// this one; those are left alone.
fn fit_y(y: f32, h: f32, screen_h: f32) -> f32 {
    if (0.0..screen_h).contains(&y) { y.min(screen_h - h - 8.0).max(8.0) } else { y }
}

#[derive(Debug, PartialEq)]
struct Block {
    bullet: bool,
    /// Text and whether it's bold.
    runs: Vec<(String, bool)>,
}

/// Paragraphs (split by blank lines), "- " bullets and **bold**. Everything else is plain text.
fn blocks(text: &str) -> Vec<Block> {
    let mut raw: Vec<(bool, String)> = vec![];
    let mut fresh = true;
    for line in text.lines() {
        let line: String = line.chars().map(|c| if c == '\t' { ' ' } else { c }).filter(|c| !c.is_control()).collect();
        let trimmed = line.trim();
        if trimmed.is_empty() {
            fresh = true;
        } else if let Some(item) = trimmed.strip_prefix("- ") {
            raw.push((true, item.trim().into()));
            fresh = false;
        } else {
            match raw.last_mut() {
                Some((_, s)) if !fresh => {
                    s.push('\n');
                    s.push_str(trimmed);
                }
                _ => raw.push((false, trimmed.into())),
            }
            fresh = false;
        }
    }
    raw.into_iter().map(|(bullet, s)| Block { bullet, runs: bold_runs(&s) }).collect()
}

fn bold_runs(s: &str) -> Vec<(String, bool)> {
    let parts: Vec<&str> = s.split("**").collect();
    // An odd number of ** leaves the last one unmatched: show it as typed.
    let paired = if parts.len() % 2 == 0 { parts.len() - 2 } else { parts.len() };
    let mut out: Vec<(String, bool)> = parts[..paired].iter().enumerate().map(|(i, p)| (p.to_string(), i % 2 == 1)).collect();
    if paired < parts.len() {
        out.push((format!("{}**{}", parts[paired], parts[paired + 1]), false));
    }
    out.retain(|(t, _)| !t.is_empty());
    out
}

/// Wrapped text with bold runs. The bundled fonts have no bold face, so bold is drawn twice,
/// a hair apart.
fn rich(ui: &mut egui::Ui, runs: &[(String, bool)], size: f32, t: &Theme) {
    let width = ui.available_width();
    let job = |only_bold: bool| {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width;
        for (s, bold) in runs {
            let color = if only_bold && !bold { Color32::TRANSPARENT } else { t.text };
            job.append(s, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(size), color, line_height: Some(size * 1.5), ..Default::default() });
        }
        job
    };
    let r = ui.label(job(false));
    if runs.iter().any(|(_, b)| *b) {
        let g = ui.painter().layout_job(job(true));
        ui.painter().galley(r.rect.min + egui::vec2(0.6, 0.0), g, t.text);
    }
}

fn note_body(ui: &mut egui::Ui, n: &Note, t: &Theme) {
    ui.spacing_mut().item_spacing.y = 10.0;
    for b in blocks(&n.text) {
        if b.bullet {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 22.5), egui::Sense::hover());
                ui.painter().circle_filled(egui::pos2(r.min.x + 5.0, r.center().y), 2.5, t.text_weak);
                ui.vertical(|ui| rich(ui, &b.runs, 15.0, t));
            });
        } else {
            rich(ui, &b.runs, 15.0, t);
        }
    }
    if !n.action.is_empty() {
        egui::Frame::NONE.fill(t.accent.gamma_multiply(0.22)).corner_radius(10.0).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            rich(ui, &[(n.action.clone(), true)], 14.0, t);
        });
    }
}

/// The spotlights' list: each category with its numbered items, in the colours on screen.
fn legend_body(ui: &mut egui::Ui, l: &Legend, t: &Theme) {
    ui.spacing_mut().item_spacing.y = 10.0;
    let mut cats: Vec<&str> = vec![];
    for i in &l.items {
        if !cats.contains(&i.category.as_str()) {
            cats.push(&i.category);
        }
    }
    for c in cats {
        if !c.is_empty() {
            ui.label(RichText::new(c).size(13.0).color(t.text_weak));
        }
        for i in l.items.iter().filter(|i| i.category == c) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
                crate::spotlight::badge(ui.painter(), r.center(), if i.n > 0 { 11.5 } else { 6.0 }, i.color, i.n, 1.0);
                ui.vertical(|ui| rich(ui, &bold_runs(&i.text), 15.0, t));
            });
        }
    }
}

pub fn show(ctx: &egui::Context, sh: &Shared, t: &Theme) {
    let mut cards = sh.cards.lock().unwrap();
    if cards.note.as_ref().is_some_and(|n| n.until.is_some_and(|u| u <= Instant::now())) {
        cards.note = None;
    }
    if cards.legend.as_ref().is_some_and(|l| l.until.is_some_and(|u| u <= Instant::now())) {
        cards.legend = None;
    }
    let live = cards.checklist.is_some() || cards.note.is_some() || cards.legend.is_some();
    if live {
        cards.view.last = Some(Content { list: cards.checklist.clone(), note: cards.note.clone(), legend: cards.legend.clone() });
        cards.view.closing = None;
    } else {
        let since = *cards.view.closing.get_or_insert_with(Instant::now);
        if cards.view.last.is_none() || since.elapsed().as_secs_f32() >= FADE {
            cards.view.reset();
            return;
        }
    }
    let screen = ctx.input(|i| i.viewport().monitor_size).map(|s| (s.x, s.y)).unwrap_or((1440.0, 900.0));
    let frame = sh.window_rect.lock().unwrap().unwrap_or((40.0, 40.0, 0.0, 0.0));
    let v = &mut cards.view;
    let w = v.user_w.unwrap_or(W);
    let target = v.target_h(screen.1);
    if v.opened.is_none() || v.user_h.is_some() {
        v.h = target;
    } else {
        v.h = ease(v.h, target, ctx.input(|i| i.stable_dt).min(0.05));
    }
    let pos = v.position(frame, (w, target), screen);
    v.pos = Some(pos);
    let alpha = match (v.closing, v.opened) {
        (Some(c), _) => 1.0 - c.elapsed().as_secs_f32() / FADE,
        (None, Some(o)) => o.elapsed().as_secs_f32() / FADE,
        // Not measured yet: the first pass is invisible.
        (None, None) => 0.0,
    }
    .clamp(0.0, 1.0);
    if alpha < 1.0 || v.h != target {
        ctx.request_repaint();
    }
    let h = v.h;
    drop(cards);
    let vb = egui::ViewportBuilder::default()
        .with_title("portal")
        .with_position((pos.0 - EDGE, pos.1 - EDGE))
        .with_inner_size([w + 2.0 * EDGE, h + 2.0 * EDGE])
        .with_decorations(false)
        .with_transparent(true)
        .with_has_shadow(false)
        .with_always_on_top()
        .with_taskbar(false);
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("portal-cards"), vb, |ctx, _| {
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
            draw(ui, sh, t, &Pass { live, alpha, pos, frame: (frame.0, frame.1), screen });
        });
    });
}

/// What `show` worked out for one pass of the card window.
struct Pass {
    live: bool,
    alpha: f32,
    pos: (f32, f32),
    frame: (f32, f32),
    screen: (f32, f32),
}

fn draw(ui: &mut egui::Ui, sh: &Shared, t: &Theme, pass: &Pass) {
    let Pass { live, alpha, pos, frame, screen } = *pass;
    let ctx = ui.ctx().clone();
    ui.multiply_opacity(alpha);
    if !live {
        ui.disable();
    }
    let card = ui.max_rect().shrink(EDGE);
    let shadow = egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(110) };
    ui.painter().add(shadow.as_shape(card, 14.0));
    ui.painter().rect(card, 14.0, t.panel.gamma_multiply(0.94), Stroke::new(1.0, t.track_edge), egui::StrokeKind::Inside);

    let mut guard = sh.cards.lock().unwrap();
    let cards = &mut *guard;
    let Content { mut list, note, legend } = if live { Content { list: cards.checklist.take(), note: cards.note.clone(), legend: cards.legend.clone() } } else { cards.view.last.clone().unwrap_or_default() };
    let mut ticked: Option<(usize, String)> = None;
    let mut close = false;

    // Header: agent dot, title, ×. The whole row drags.
    let bar = egui::Rect::from_min_size(card.min, egui::vec2(card.width(), HEADER));
    let grab = ui.interact(bar, ui.scope_id().with("card-move"), egui::Sense::click_and_drag());
    if grab.dragged() {
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if grab.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::Grab);
    }
    if grab.drag_started() {
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        cards.view.moved = Some((pos, frame));
    }
    if let Some((p, _)) = cards.view.moved.as_mut() {
        if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
            *p = (r.min.x + EDGE, r.min.y + EDGE);
        }
    }
    let p = ui.painter().clone();
    p.circle_filled(egui::pos2(bar.min.x + PAD.x + 4.5, bar.center().y), 4.5, t.agent);
    p.hline(bar.x_range(), bar.max.y, Stroke::new(1.0, t.track_edge));
    let mut right = ui.new_child(egui::UiBuilder::new().max_rect(bar.shrink2(egui::vec2(8.0, 7.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
    let (xr, x) = right.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
    x.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close the card"));
    if x.hovered() || x.has_focus() {
        p.rect_filled(xr, 8.0, t.button_hover);
    }
    let k = Stroke::new(1.8, if x.hovered() { t.text } else { t.text_weak });
    p.line_segment([xr.center() + egui::vec2(-5.0, -5.0), xr.center() + egui::vec2(5.0, 5.0)], k);
    p.line_segment([xr.center() + egui::vec2(5.0, -5.0), xr.center() + egui::vec2(-5.0, 5.0)], k);
    close |= x.clicked();
    if let Some(c) = &list {
        crate::panel::copy_button(&mut right, "Copy results", &report(&c.title, &c.steps));
    }
    let title = list.as_ref().map(|c| c.title.clone()).or_else(|| note.as_ref().map(|n| n.title.clone()).filter(|s| !s.is_empty()))
        .or_else(|| legend.as_ref().filter(|_| note.is_none()).map(|l| if l.title.is_empty() { "On screen".into() } else { l.title.clone() })).unwrap_or_else(|| "Note".into());
    let room = egui::Rect::from_min_max(egui::pos2(bar.min.x + PAD.x + 19.0, bar.min.y), egui::pos2(right.min_rect().min.x - 8.0, bar.max.y));
    let mut job = egui::text::LayoutJob::simple_singleline(title, egui::FontId::proportional(15.0), t.text);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.width().max(0.0));
    let g = p.layout_job(job);
    let at = egui::pos2(room.min.x, room.center().y - g.size().y / 2.0);
    p.galley(at, g.clone(), t.text);
    p.galley(at + egui::vec2(0.6, 0.0), g, t.text);

    // Body: scrolls when the card is shorter than its content.
    let body = egui::Rect::from_min_max(egui::pos2(card.min.x, bar.max.y + 1.0), card.max - egui::vec2(0.0, 2.0));
    let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(body));
    // New content starts at its top, wherever the last was scrolled to. What comes under
    // something else is scrolled into view when it's new.
    let note_key = note.as_ref().map_or(0, |n| key((&n.title, &n.text, &n.action)));
    let legend_key = legend.as_ref().map_or(0, |l| key((&l.title, &l.items)));
    let salt = match (&list, &note) {
        (Some(c), _) => key((&c.title, c.steps.iter().map(|s| &s.text).collect::<Vec<_>>())),
        (None, Some(_)) => note_key,
        (None, None) => legend_key,
    };
    let seen = std::mem::replace(&mut cards.view.seen, (note_key, legend_key));
    let out = egui::ScrollArea::vertical().id_salt(salt).auto_shrink(false).show(&mut bui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(PAD.x as i8, PAD.y as i8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(c) = list.as_mut() {
                ticked = steps(ui, c, t);
            }
            if let Some(n) = &note {
                if list.is_some() {
                    ui.separator();
                    if !n.title.is_empty() {
                        rich(ui, &[(n.title.clone(), true)], 15.0, t);
                    }
                }
                let r = ui.scope(|ui| note_body(ui, n, t)).response;
                if list.is_some() && note_key != seen.0 {
                    ui.scroll_to_rect(r.rect, None);
                }
            }
            if let Some(l) = &legend {
                let below = list.is_some() || note.is_some();
                if below {
                    ui.separator();
                    if !l.title.is_empty() {
                        rich(ui, &[(l.title.clone(), true)], 15.0, t);
                    }
                }
                let r = ui.scope(|ui| legend_body(ui, l, t)).response;
                if below && legend_key != seen.1 {
                    ui.scroll_to_rect(r.rect, None);
                }
            }
        });
    });

    // Resize from the right edge, the bottom edge or the corner.
    let mm = egui::Rect::from_min_max;
    let mut size = card.size();
    let mut resized = (false, false);
    for (name, rect, dx, dy, cursor) in [
        ("card-w", mm(egui::pos2(card.max.x - 2.0, bar.max.y), egui::pos2(card.max.x + 8.0, card.max.y - 14.0)), true, false, egui::CursorIcon::ResizeHorizontal),
        ("card-h", mm(egui::pos2(card.min.x + 14.0, card.max.y - 4.0), egui::pos2(card.max.x - 14.0, card.max.y + 8.0)), false, true, egui::CursorIcon::ResizeVertical),
        ("card-wh", mm(card.max - egui::vec2(18.0, 18.0), card.max + egui::vec2(8.0, 8.0)), true, true, egui::CursorIcon::ResizeNwSe),
    ] {
        let r = ui.interact(rect, ui.scope_id().with(name), egui::Sense::click_and_drag());
        if r.hovered() || r.dragged() {
            ctx.set_cursor_icon(cursor);
        }
        if r.double_clicked() {
            // Back to fitting the text.
            cards.view.user_w = None;
            cards.view.user_h = None;
        } else if r.dragged() {
            // The top left corner stays put, so the pointer gives the new size, less where
            // on the handle it was grabbed.
            if r.drag_started() {
                cards.view.grab = ui.input(|i| i.pointer.press_origin()).map(|o| o - card.max).unwrap_or_default();
            }
            if let Some(at) = r.interact_pointer_pos() {
                if dx { size.x = at.x - cards.view.grab.x - card.min.x; }
                if dy { size.y = at.y - cards.view.grab.y - card.min.y; }
                resized = (dx, dy);
            }
        }
    }
    if resized.0 {
        cards.view.user_w = Some(size.x.clamp(MIN.0, screen.0.max(MIN.0)));
    }
    if resized.1 {
        cards.view.user_h = Some(size.y.clamp(MIN.1, screen.1.max(MIN.1)));
    }
    for d in [5.0, 10.0] {
        p.line_segment([card.max - egui::vec2(5.0, 5.0 + d), card.max - egui::vec2(5.0 + d, 5.0)], Stroke::new(1.4, t.text_weak));
    }

    if live {
        let event = ticked.and_then(|(i, state)| list.as_ref().map(|c| format!("{}: step {} → {state}: {}", c.title, i + 1, c.steps[i].text)));
        cards.checklist = list;
        let fit = HEADER + 3.0 + out.content_size.y;
        if cards.view.fit_h != Some(fit) {
            cards.view.fit_h = Some(fit);
            ctx.request_repaint();
        }
        if cards.view.opened.is_none() {
            cards.view.opened = Some(Instant::now());
            cards.view.h = cards.view.target_h(screen.1);
        }
        if close {
            cards.checklist = None;
            cards.note = None;
            cards.legend = None;
        }
        drop(guard);
        if close {
            // The list explains the spotlights and the marks sent with them, so they go together.
            sh.overlay.lock().unwrap().markers.retain(|m| !m.with_spots);
        }
        if let Some(e) = event {
            sh.push_input("checklist", e, None);
        }
        if close {
            sh.push_input("checklist", "closed the card".into(), None);
            ctx.request_repaint();
        }
    }
}

/// The checklist's steps. Returns the step the user just changed and its new state.
fn steps(ui: &mut egui::Ui, c: &mut Checklist, t: &Theme) -> Option<(usize, String)> {
    let mut ticked = None;
    ui.spacing_mut().item_spacing.y = 8.0;
    let hint = if c.mode == "auto" { "The agent ticks steps as it sees them. Click a step to change it." } else { "Click a step to tick it." };
    ui.label(RichText::new(hint).color(t.text_weak));
    for (i, s) in c.steps.iter_mut().enumerate() {
        let (color, filled) = match s.state.as_str() {
            "pass" => (Color32::from_rgb(48, 209, 88), true),
            "fail" => (t.watch, true),
            "skip" => (t.text_weak, true),
            "active" => (t.agent, false),
            _ => (t.text_weak, false),
        };
        let row = ui.horizontal_top(|ui| {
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
    ticked
}

pub fn report(title: &str, steps: &[Step]) -> String {
    let mut out = format!("{title}\n");
    for (i, s) in steps.iter().enumerate() {
        out.push_str(&format!("{}. [{}] {}{}\n", i + 1, s.state, s.text, if s.note.is_empty() { String::new() } else { format!(" ({})", s.note) }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &str, b: bool) -> (String, bool) {
        (s.into(), b)
    }

    #[test]
    fn notes_split_into_paragraphs_bullets_and_bold() {
        let b = blocks("All **36 pass**, so go.\nSame paragraph.\n\nSecond.\n- one\n- **two**\n");
        assert_eq!(b.len(), 4);
        assert_eq!(b[0].runs, vec![run("All ", false), run("36 pass", true), run(", so go.\nSame paragraph.", false)]);
        assert!(!b[1].bullet && b[2].bullet && b[3].bullet);
        assert_eq!(b[3].runs, vec![run("two", true)]);
    }

    #[test]
    fn odd_or_hostile_markup_stays_plain_text() {
        assert_eq!(bold_runs("2 ** 3"), vec![run("2 ** 3", false)]);
        assert_eq!(bold_runs("**a** and **b"), vec![run("a", true), run(" and **b", false)]);
        assert_eq!(blocks("<b>x</b> [y](http://z)\u{7}")[0].runs, vec![run("<b>x</b> [y](http://z)", false)]);
        assert!(bold_runs("****").is_empty());
        assert!(blocks(" \n\n").is_empty());
    }

    #[test]
    fn the_card_fits_its_text_up_to_60_percent_and_the_users_size_wins() {
        let mut v = View { fit_h: Some(200.0), ..Default::default() };
        assert_eq!(v.target_h(1000.0), 200.0);
        v.fit_h = Some(5000.0);
        assert_eq!(v.target_h(1000.0), 600.0);
        v.user_h = Some(300.0);
        v.user_w = Some(700.0);
        assert_eq!(v.target_h(1000.0), 300.0);
        // Closing forgets the height, so the next card fits its text, and keeps the width.
        v.reset();
        assert_eq!((v.user_w, v.user_h, v.fit_h), (Some(700.0), None, None));
    }

    #[test]
    fn easing_moves_towards_the_target_and_lands() {
        let mut h = 100.0;
        for _ in 0..60 {
            let next = ease(h, 400.0, 0.016);
            assert!(next >= h && next <= 400.0);
            h = next;
        }
        assert_eq!(h, 400.0);
    }

    #[test]
    fn the_card_opens_beside_the_frame_and_on_the_screen() {
        assert_eq!(place((100.0, 50.0, 500.0), (420.0, 200.0), (1440.0, 900.0)), (624.0, 50.0));
        // No room on the right: left of the frame. Near the bottom: moved up to fit.
        assert_eq!(place((900.0, 800.0, 500.0), (420.0, 300.0), (1440.0, 900.0)), (456.0, 592.0));
        assert!(GAP >= EDGE + 4.0, "the margin must stay clear of the frame's resize edge");
        // Another monitor above this one: its height is left alone.
        assert_eq!(place((100.0, -700.0, 500.0), (420.0, 300.0), (1440.0, 900.0)).1, -700.0);
    }

    /// Runs the card without a screen, feeding it one list of events per pass.
    fn drive(sh: &Shared, passes: Vec<Vec<egui::Event>>) {
        let ctx = egui::Context::default();
        for events in passes {
            let (w, h) = { let v = &sh.cards.lock().unwrap().view; (v.user_w.unwrap_or(W), if v.h > 0.0 { v.h } else { 200.0 }) };
            let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w + 2.0 * EDGE, h + 2.0 * EDGE));
            let input = egui::RawInput { screen_rect: Some(screen_rect), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                draw(ui, sh, &crate::theme::DARK, &Pass { live: true, alpha: 1.0, pos: (0.0, 0.0), frame: (0.0, 0.0), screen: (1440.0, 900.0) });
            });
            // Nothing paints here; debug builds insist that's said out loud.
            out.textures_delta.clear();
            let v = &mut sh.cards.lock().unwrap().view;
            v.h = v.target_h(900.0);
        }
    }

    fn press(at: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    fn with_note(text: &str) -> Shared {
        let sh = Shared::new(0, Default::default());
        sh.cards.lock().unwrap().note = Some(Note { text: text.into(), ..Default::default() });
        sh
    }

    #[test]
    fn a_longer_note_makes_a_taller_card() {
        let height = |s: &str| {
            let sh = with_note(s);
            drive(&sh, vec![vec![]; 3]);
            let h = sh.cards.lock().unwrap().view.size().unwrap().1;
            h
        };
        let (one, five, lots) = (height("Hi"), height("a\n\nb\n\nc\n\nd\n\ne"), height(&"a\n\n".repeat(200)));
        assert!(one < five && five < lots, "{one} {five} {lots}");
        assert_eq!(lots, 540.0);
    }

    #[test]
    fn dragging_the_corner_resizes_and_a_double_click_fits_the_text_again() {
        let sh = with_note("Hello");
        drive(&sh, vec![vec![]; 3]);
        let h = sh.cards.lock().unwrap().view.h;
        let grip = egui::pos2(EDGE + W - 2.0, EDGE + h - 2.0);
        let to = grip + egui::vec2(102.0, 152.0);
        drive(&sh, vec![vec![], vec![egui::Event::PointerMoved(grip)], vec![press(grip, true)], vec![egui::Event::PointerMoved(to)], vec![press(to, false)]]);
        {
            let v = &sh.cards.lock().unwrap().view;
            assert_eq!((v.user_w, v.user_h), (Some(W + 102.0), Some(h + 152.0)));
        }
        let grip = egui::pos2(EDGE + W + 100.0, EDGE + h + 150.0);
        drive(&sh, vec![vec![], vec![egui::Event::PointerMoved(grip)], vec![press(grip, true), press(grip, false)], vec![press(grip, true), press(grip, false)], vec![]]);
        let v = &sh.cards.lock().unwrap().view;
        assert_eq!((v.user_w, v.user_h), (None, None));
    }

    #[test]
    fn the_x_closes_the_card_and_tells_the_agent() {
        let sh = with_note("Hello");
        let x = egui::pos2(EDGE + W - 8.0 - 16.0, EDGE + HEADER / 2.0);
        drive(&sh, vec![vec![], vec![egui::Event::PointerMoved(x)], vec![press(x, true)], vec![press(x, false)]]);
        let c = sh.cards.lock().unwrap();
        assert!(c.note.is_none());
        assert!(c.view.moved.is_none(), "pressing × must not start a move");
        drop(c);
        assert!(sh.inputs.lock().unwrap().iter().any(|e| e.kind == "checklist" && e.text == "closed the card"));
    }

    #[test]
    fn a_dragged_card_stays_put_until_the_frame_moves() {
        let (frame, size, screen) = ((100.0, 50.0, 500.0, 400.0), (420.0, 200.0), (1440.0, 900.0));
        let mut v = View::default();
        let home = v.position(frame, size, screen);
        v.pos = Some(home);
        v.opened = Some(Instant::now());
        // Portal's own spot moves up for longer text, and doesn't follow the frame sideways.
        v.pos = Some((home.0, 600.0));
        assert_eq!(v.position((140.0, 50.0, 500.0, 400.0), (420.0, 500.0), screen), (home.0, 392.0));
        // Dragged, closed and opened again: same place while the frame is where it was.
        v.moved = Some(((700.0, 640.0), (100.0, 50.0)));
        v.reset();
        assert_eq!(v.position(frame, size, screen), (700.0, 640.0));
        assert_eq!(v.position((300.0, 50.0, 500.0, 400.0), size, screen), place((300.0, 50.0, 500.0), size, screen));
        assert!(v.moved.is_none());
    }

    #[test]
    fn a_card_dragged_low_scrolls_instead_of_running_off_the_screen() {
        let mut v = View { fit_h: Some(500.0), moved: Some(((700.0, 640.0), (0.0, 0.0))), ..Default::default() };
        assert_eq!(v.target_h(900.0), 252.0);
        v.moved = Some(((700.0, 100.0), (0.0, 0.0)));
        assert_eq!(v.target_h(900.0), 500.0);
    }

    #[test]
    fn a_new_note_starts_at_the_top() {
        let sh = with_note(&"first\n\n".repeat(100));
        let ctx = egui::Context::default();
        let tops = std::cell::RefCell::new(vec![]);
        let pass = |events: Vec<egui::Event>| {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(W + 32.0, 400.0))), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| draw(ui, &sh, &crate::theme::DARK, &Pass { live: true, alpha: 1.0, pos: (0.0, 0.0), frame: (0.0, 0.0), screen: (1440.0, 900.0) }));
            out.textures_delta.clear();
            // Highest text drawn, header aside: above the body once it's scrolled.
            let top = out.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { (t.galley.text() == "first" || t.galley.text() == "second").then_some(t.pos.y) } else { None }).fold(f32::MAX, f32::min);
            tops.borrow_mut().push(top);
        };
        let at = egui::pos2(200.0, 200.0);
        pass(vec![]);
        pass(vec![egui::Event::PointerMoved(at)]);
        let start = *tops.borrow().last().unwrap();
        pass(vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, -300.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: Default::default() }]);
        for _ in 0..30 { pass(vec![]); }
        assert!(*tops.borrow().last().unwrap() < start - 20.0, "the wheel should have scrolled the note");
        sh.cards.lock().unwrap().note.as_mut().unwrap().text = "second\n\n".repeat(100);
        for _ in 0..3 { pass(vec![]); }
        assert_eq!(*tops.borrow().last().unwrap(), start);
    }

    #[test]
    fn a_closed_card_fades_out_and_a_new_note_brings_it_back() {
        let sh = with_note("Hello");
        let ctx = egui::Context::default();
        let pass = || {
            let mut out = ctx.run_ui(Default::default(), |ui| show(ui.ctx(), &sh, &crate::theme::DARK));
            out.textures_delta.clear();
        };
        let view = |f: &dyn Fn(&mut View) -> bool| f(&mut sh.cards.lock().unwrap().view);
        for _ in 0..3 { pass(); }
        assert!(view(&|v| v.size().is_some()));
        sh.cards.lock().unwrap().note = None;
        pass();
        assert!(view(&|v| v.closing.is_some() && v.last.is_some() && v.size().is_none()), "still fading out");
        sh.cards.lock().unwrap().note = Some(Note { text: "Again".into(), ..Default::default() });
        pass();
        assert!(view(&|v| v.closing.is_none() && v.size().is_some()), "a new note brings it back");
        sh.cards.lock().unwrap().note = None;
        pass();
        std::thread::sleep(std::time::Duration::from_secs_f32(FADE + 0.05));
        pass();
        assert!(view(&|v| v.last.is_none() && v.opened.is_none()), "gone after the fade");
    }

    fn checklist(title: &str) -> Checklist {
        let steps = (1..=30).map(|i| Step { text: format!("step {i}"), detail: String::new(), state: "pending".into(), note: String::new(), by_user: false }).collect();
        Checklist { title: title.into(), mode: "manual".into(), steps }
    }

    /// Draws a 400 pt tall card a few times and returns where the text starting with `what` is.
    fn find(ctx: &egui::Context, sh: &Shared, what: &str) -> f32 {
        let mut y = f32::NAN;
        for _ in 0..40 {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(W + 32.0, 400.0))), time: Some(ctx.cumulative_pass_nr() as f64 / 30.0), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| draw(ui, sh, &crate::theme::DARK, &Pass { live: true, alpha: 1.0, pos: (0.0, 0.0), frame: (0.0, 0.0), screen: (1440.0, 900.0) }));
            out.textures_delta.clear();
            y = out.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { t.galley.text().starts_with(what).then_some(t.pos.y) } else { None }).next().unwrap_or(f32::NAN);
        }
        y
    }

    #[test]
    fn a_note_under_a_long_checklist_scrolls_into_view_and_a_new_checklist_starts_at_its_top() {
        let sh = Shared::new(0, Default::default());
        sh.cards.lock().unwrap().checklist = Some(checklist("One"));
        let ctx = egui::Context::default();
        let top = find(&ctx, &sh, "1. ");
        assert!(top > HEADER && top < 150.0, "{top}");
        sh.cards.lock().unwrap().note = Some(Note { text: "Look here".into(), ..Default::default() });
        let y = find(&ctx, &sh, "Look here");
        assert!(y > EDGE + HEADER && y < 400.0 - EDGE, "the note should be on screen, not at {y}");
        {
            let mut c = sh.cards.lock().unwrap();
            c.note = None;
            c.checklist = Some(checklist("Two"));
        }
        assert_eq!(find(&ctx, &sh, "1. "), top);
    }

    #[test]
    fn closing_the_list_removes_the_spotlights_and_what_came_with_them() {
        let sh = Shared::new(0, Default::default());
        let item = |n| crate::spotlight::Item { n, color: [76, 155, 255], category: "Changed".into(), text: "It moved".into() };
        sh.cards.lock().unwrap().legend = Some(Legend { title: "Tour".into(), items: vec![item(1), item(2)], until: None });
        let now = Instant::now();
        for (kind, with_spots) in [("spotlight", true), ("arrow", true), ("circle", false), ("spotlight", true)] {
            sh.overlay.lock().unwrap().markers.push(crate::state::Marker { kind: kind.into(), fx: 0.0, fy: 0.0, fw: 0.1, fh: 0.1, fx2: 0.0, fy2: 0.0, label: String::new(), color: None, n: 0, with_spots, born: now, until: now + std::time::Duration::from_secs(60) });
        }
        let x = egui::pos2(EDGE + W - 24.0, EDGE + HEADER / 2.0);
        drive(&sh, vec![vec![], vec![egui::Event::PointerMoved(x)], vec![press(x, true)], vec![press(x, false)]]);
        assert!(sh.cards.lock().unwrap().legend.is_none());
        let left: Vec<String> = sh.overlay.lock().unwrap().markers.iter().map(|m| m.kind.clone()).collect();
        assert_eq!(left, ["circle"], "only the mark drawn on its own stays");
    }
}
