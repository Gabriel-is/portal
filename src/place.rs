//! Where the frame sits: the title bar's position (top, below the frame, or a floating pill
//! so the capture area can reach any screen edge), snapping to halves and quadrants, and
//! remembering the last placement for each monitor setup.

use crate::capture::BAR;
use crate::state::Shared;
use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    /// Above the capture area (the usual place).
    Top,
    /// Below it: the frame touches the top of the screen.
    Bottom,
    /// A small pill floating inside the frame: it touches the top and the bottom.
    Pill,
}

impl Bar {
    pub fn get(sh: &Shared) -> Bar {
        match sh.bar.load(Ordering::Relaxed) {
            1 => Bar::Bottom,
            2 => Bar::Pill,
            _ => Bar::Top,
        }
    }
    pub fn set(self, sh: &Shared) {
        sh.bar.store(self as u8, Ordering::Relaxed);
    }
    /// Set by a placement: keep this bar while the window moves into place.
    pub fn hold(self, sh: &Shared) {
        self.set(sh);
        *HOLD.lock().unwrap() = Some(std::time::Instant::now() + std::time::Duration::from_millis(600));
    }
    fn forced(s: &str) -> Option<Bar> {
        match s {
            "top" => Some(Bar::Top),
            "bottom" => Some(Bar::Bottom),
            "pill" => Some(Bar::Pill),
            _ => None,
        }
    }
}

static HOLD: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// A placement just chose the bar; don't second-guess it until the window has moved.
pub fn held() -> bool {
    HOLD.lock().unwrap().is_some_and(|t| std::time::Instant::now() < t)
}

/// Closer than this to a screen edge counts as touching it (points).
const TOUCH: f32 = 1.5;

/// The title bar for a window at `win` on a display whose usable area is `work`. Sticky: the
/// bar moves only when the frame is pushed against an edge, or clearly away from it, so it
/// doesn't flicker while you drag.
pub fn next_bar(cur: Bar, setting: &str, win: Rect, work: Rect) -> Bar {
    if let Some(b) = Bar::forced(setting) {
        return b;
    }
    let top = win.min.y <= work.min.y + TOUCH;
    let bottom = win.max.y >= work.max.y - TOUCH;
    let away_top = win.min.y > work.min.y + 2.0 * BAR;
    let away_bottom = win.max.y < work.max.y - 2.0 * BAR;
    match cur {
        Bar::Top if top && bottom => Bar::Pill,
        Bar::Top if top => Bar::Bottom,
        Bar::Bottom if bottom && top => Bar::Pill,
        Bar::Bottom if bottom || away_top => Bar::Top,
        Bar::Pill if away_top => Bar::Top,
        Bar::Pill if away_bottom => Bar::Bottom,
        b => b,
    }
}

/// The bar for a window that just appeared (no history to be sticky about).
pub fn first_bar(setting: &str, win: Rect, work: Rect) -> Bar {
    if let Some(b) = Bar::forced(setting) {
        return b;
    }
    match (win.min.y <= work.min.y + TOUCH, win.max.y >= work.max.y - TOUCH) {
        (true, true) => Bar::Pill,
        (true, false) => Bar::Bottom,
        _ => Bar::Top,
    }
}

/// The capture area inside a window of size `full` (local points), for a bar position.
pub fn cap_in(full: Rect, bar: Bar, inset: f32) -> Rect {
    match bar {
        Bar::Top => Rect::from_min_max(pos2(full.min.x + inset, full.min.y + BAR + 2.0), pos2(full.max.x - inset, full.max.y - inset)),
        Bar::Bottom => Rect::from_min_max(pos2(full.min.x + inset, full.min.y + inset), pos2(full.max.x - inset, full.max.y - BAR - 2.0)),
        Bar::Pill => full.shrink(inset),
    }
}

/// The window that puts the capture area on `cap` (screen points), and its bar. Prefers the bar
/// on top, then below, then a pill. True when the frame couldn't reach all of `cap`.
pub fn window_for_cap(cap: Rect, work: Rect, inset: f32, setting: &str) -> (Rect, Bar, bool) {
    let side = |r: Rect| Rect::from_min_max(pos2(cap.min.x - inset, r.min.y), pos2(cap.max.x + inset, r.max.y));
    let top = side(Rect::from_min_max(pos2(0.0, cap.min.y - BAR - 2.0), pos2(0.0, cap.max.y + inset)));
    let below = side(Rect::from_min_max(pos2(0.0, cap.min.y - inset), pos2(0.0, cap.max.y + BAR + 2.0)));
    let pill = cap.expand(inset);
    let pick = match Bar::forced(setting) {
        Some(b) => b,
        None if top.min.y > work.min.y + TOUCH => Bar::Top,
        None if below.max.y < work.max.y - TOUCH => Bar::Bottom,
        None => Bar::Pill,
    };
    let mut win = match pick {
        Bar::Top => top,
        Bar::Bottom => below,
        Bar::Pill => pill,
    };
    let clipped = win.min.y < work.min.y;
    if clipped {
        // A window can't go above the menu bar; lose a few points rather than the top strip.
        win.min.y = work.min.y;
    }
    (win, pick, clipped)
}

/// Displays as (whole screen, usable area without the menu bar and Dock), in points with a
/// top-left origin.
pub fn displays() -> Vec<(Rect, Rect)> {
    #[cfg(target_os = "macos")]
    {
        let d = mac_displays();
        if !d.is_empty() {
            return d;
        }
    }
    xcap::Monitor::all()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|m| {
            let k = if cfg!(target_os = "macos") { 1.0 } else { m.scale_factor().ok()?.max(0.5) };
            let r = Rect::from_min_size(pos2(m.x().ok()? as f32 / k, m.y().ok()? as f32 / k), vec2(m.width().ok()? as f32 / k, m.height().ok()? as f32 / k));
            Some((r, r))
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn mac_displays() -> Vec<(Rect, Rect)> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_core_foundation::CGRect;
    let mut out = vec![];
    unsafe {
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        if screens.is_null() {
            return out;
        }
        let n: usize = msg_send![screens, count];
        let mut primary_h = 0.0;
        for i in 0..n {
            let s: *mut AnyObject = msg_send![screens, objectAtIndex: i];
            let f: CGRect = msg_send![s, frame];
            let v: CGRect = msg_send![s, visibleFrame];
            if i == 0 {
                primary_h = f.size.height;
            }
            // Cocoa measures up from the primary display's bottom edge.
            let flip = |r: CGRect| Rect::from_min_size(pos2(r.origin.x as f32, (primary_h - r.origin.y - r.size.height) as f32), vec2(r.size.width as f32, r.size.height as f32));
            out.push((flip(f), flip(v)));
        }
    }
    out
}

/// The usable area of the display under `p` (or the nearest one).
pub fn work_area(p: Pos2) -> Option<Rect> {
    let d = displays();
    d.iter()
        .find(|(full, _)| full.contains(p))
        .or_else(|| d.iter().min_by(|a, b| a.0.distance_sq_to_pos(p).total_cmp(&b.0.distance_sq_to_pos(p))))
        .map(|(_, work)| *work)
}

/// Snap targets offered in the title bar's Place menu.
pub const SNAPS: &[(&str, &str)] = &[
    ("left", "Left half"),
    ("right", "Right half"),
    ("top", "Top half"),
    ("bottom", "Bottom half"),
    ("tl", "Top-left quarter"),
    ("tr", "Top-right quarter"),
    ("bl", "Bottom-left quarter"),
    ("br", "Bottom-right quarter"),
    ("center", "Centre"),
    ("full", "Whole screen"),
];

/// The window rect for a snap target on a display's usable area.
pub fn snap(kind: &str, work: Rect) -> Rect {
    let (x, y, w, h) = (work.min.x, work.min.y, work.width(), work.height());
    let r = |fx: f32, fy: f32, fw: f32, fh: f32| Rect::from_min_size(pos2(x + fx * w, y + fy * h), vec2(fw * w, fh * h));
    match kind {
        "left" => r(0.0, 0.0, 0.5, 1.0),
        "right" => r(0.5, 0.0, 0.5, 1.0),
        "top" => r(0.0, 0.0, 1.0, 0.5),
        "bottom" => r(0.0, 0.5, 1.0, 0.5),
        "tl" => r(0.0, 0.0, 0.5, 0.5),
        "tr" => r(0.5, 0.0, 0.5, 0.5),
        "bl" => r(0.0, 0.5, 0.5, 0.5),
        "br" => r(0.5, 0.5, 0.5, 0.5),
        "center" => r(1.0 / 6.0, 1.0 / 6.0, 2.0 / 3.0, 2.0 / 3.0),
        _ => work,
    }
}

/// The same spot on the next display, scaled to fit it.
pub fn next_display(win: Rect) -> Option<Rect> {
    let d = displays();
    if d.len() < 2 {
        return None;
    }
    let i = d.iter().position(|(full, _)| full.contains(win.center())).unwrap_or(0);
    let (from, to) = (d[i].1, d[(i + 1) % d.len()].1);
    let fx = |v: f32| (v - from.min.x) / from.width().max(1.0);
    let fy = |v: f32| (v - from.min.y) / from.height().max(1.0);
    let min = pos2(to.min.x + fx(win.min.x) * to.width(), to.min.y + fy(win.min.y) * to.height());
    let size = vec2(win.width().min(to.width()), win.height().min(to.height()));
    Some(Rect::from_min_size(min, size))
}

/// Move and resize the root window.
pub fn move_to(ctx: &eframe::egui::Context, win: Rect) {
    use eframe::egui::{ViewportCommand, ViewportId};
    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::OuterPosition(win.min));
    ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::InnerSize(win.size()));
}

/// This monitor setup, so a placement is remembered per setup (laptop alone, docked, ...).
fn setup() -> String {
    let mut v: Vec<String> = xcap::Monitor::all()
        .unwrap_or_default()
        .iter()
        .filter_map(|m| Some(format!("{},{},{}x{}", m.x().ok()?, m.y().ok()?, m.width().ok()?, m.height().ok()?)))
        .collect();
    v.sort();
    v.join(";")
}

fn file() -> std::path::PathBuf {
    crate::config::path().with_file_name("placement.json")
}

/// Remember where the frame is for this monitor setup.
pub fn save(win: Rect) {
    let mut all: serde_json::Map<String, serde_json::Value> =
        std::fs::read_to_string(file()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    all.insert(setup(), serde_json::json!([win.min.x, win.min.y, win.width(), win.height()]));
    if let Err(e) = std::fs::write(file(), serde_json::to_string_pretty(&all).unwrap_or_default()) {
        eprintln!("portal: could not save the frame's placement: {e}");
    }
}

/// Where the frame last was on this monitor setup, if it's still on a screen.
pub fn saved() -> Option<Rect> {
    let all: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(file()).ok()?).ok()?;
    let v = all.get(setup())?.as_array()?;
    let n: Vec<f32> = v.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect();
    let r = Rect::from_min_size(pos2(*n.first()?, *n.get(1)?), Vec2::new(*n.get(2)?, *n.get(3)?));
    let on_screen = displays().iter().any(|(full, _)| full.intersects(r) && full.intersect(r).area() > 0.25 * r.area());
    (on_screen && r.width() >= 220.0 && r.height() >= 140.0).then_some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work() -> Rect {
        Rect::from_min_max(pos2(0.0, 25.0), pos2(1440.0, 875.0))
    }

    #[test]
    fn bar_flips_below_at_the_top_and_becomes_a_pill_at_full_height() {
        let w = work();
        let mid = Rect::from_min_size(pos2(100.0, 200.0), vec2(800.0, 400.0));
        assert_eq!(next_bar(Bar::Top, "auto", mid, w), Bar::Top);
        let at_top = Rect::from_min_size(pos2(100.0, 25.0), vec2(800.0, 400.0));
        assert_eq!(next_bar(Bar::Top, "auto", at_top, w), Bar::Bottom);
        // Sticky: a little way down it stays below.
        let near = Rect::from_min_size(pos2(100.0, 40.0), vec2(800.0, 400.0));
        assert_eq!(next_bar(Bar::Bottom, "auto", near, w), Bar::Bottom);
        assert_eq!(next_bar(Bar::Bottom, "auto", mid, w), Bar::Top);
        let tall = Rect::from_min_max(pos2(0.0, 25.0), pos2(720.0, 875.0));
        assert_eq!(next_bar(Bar::Top, "auto", tall, w), Bar::Pill);
        assert_eq!(next_bar(Bar::Pill, "auto", tall, w), Bar::Pill);
        assert_eq!(next_bar(Bar::Pill, "auto", snap("bottom", w), w), Bar::Top);
        assert_eq!(next_bar(Bar::Pill, "auto", snap("top", w), w), Bar::Bottom);
        assert_eq!(next_bar(Bar::Top, "pill", mid, w), Bar::Pill);
    }

    #[test]
    fn placing_a_frame_agrees_with_the_bar_rules() {
        let w = work();
        for cap in [
            Rect::from_min_size(pos2(100.0, 300.0), vec2(600.0, 300.0)),
            Rect::from_min_size(pos2(100.0, 25.0), vec2(600.0, 300.0)),
            Rect::from_min_max(pos2(0.0, 25.0), pos2(700.0, 875.0)),
            Rect::from_min_max(pos2(0.0, 500.0), pos2(700.0, 875.0)),
        ] {
            let (win, bar, _) = window_for_cap(cap, w, 7.0, "auto");
            assert_eq!(next_bar(bar, "auto", win, w), bar, "cap {cap:?} win {win:?}");
            let local = Rect::from_min_size(Pos2::ZERO, win.size());
            let got = cap_in(local, bar, 7.0).translate(win.min.to_vec2());
            assert!(got.min.y <= cap.min.y + 7.01 && got.max.y >= cap.max.y - 0.01, "{bar:?}: {got:?} vs {cap:?}");
        }
    }

    #[test]
    fn snaps_cover_the_work_area() {
        let w = work();
        assert_eq!(snap("full", w), w);
        let l = snap("left", w);
        let r = snap("right", w);
        assert_eq!(l.width() + r.width(), w.width());
        assert_eq!(snap("br", w).max, w.max);
    }
}
