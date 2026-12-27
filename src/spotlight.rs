//! Spotlight marks: an outline box around each thing, the rest of the frame dimmed. Several at
//! once are numbered and coloured by category, and the card lists the same numbers and colours.

use crate::annotate::Mark;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, StrokeKind};
use std::time::Instant;

pub const KIND: &str = "spotlight";
/// How dark the rest gets.
pub const DIM: f32 = 0.55;
/// Space between a thing and its outline, in points.
const ROOM: f32 = 6.0;
const PALETTE: [[u8; 3]; 6] = [[0x4C, 0x9B, 0xFF], [0xFF, 0xD6, 0x0A], [0xFF, 0x7A, 0x45], [0x30, 0xD1, 0x58], [0xC7, 0x7D, 0xFF], [0x40, 0xC8, 0xE0]];

/// The card's list of what's spotlit.
#[derive(Clone, Default)]
pub struct Legend {
    pub title: String,
    pub items: Vec<Item>,
    pub until: Option<Instant>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Item {
    /// 0 when it's the only one, so it needs no number.
    pub n: u32,
    pub color: [u8; 3],
    pub category: String,
    pub text: String,
}

/// Numbers the spotlights in the order given and colours them by category. A colour the agent
/// chose for one mark goes to its whole category.
pub fn assign(marks: &mut [Mark]) {
    let count = marks.iter().filter(|m| m.kind == KIND).count();
    let mut colors: Vec<(String, [u8; 3])> = vec![];
    for m in marks.iter().filter(|m| m.kind == KIND && !m.auto_color) {
        if !colors.iter().any(|(c, _)| *c == m.category) {
            colors.push((m.category.clone(), [m.color[0], m.color[1], m.color[2]]));
        }
    }
    let mut n = 0;
    for m in marks.iter_mut().filter(|m| m.kind == KIND) {
        n += 1;
        m.n = if count > 1 { n } else { 0 };
        if !m.auto_color {
            continue;
        }
        let c = match colors.iter().find(|(c, _)| *c == m.category) {
            Some((_, c)) => *c,
            None => {
                let free = PALETTE.iter().find(|p| !colors.iter().any(|(_, c)| c == *p)).copied().unwrap_or(PALETTE[colors.len() % PALETTE.len()]);
                colors.push((m.category.clone(), free));
                free
            }
        };
        m.color = image::Rgba([c[0], c[1], c[2], 255]);
    }
}

/// The list for the card, or None when no spotlight says anything.
pub fn legend(marks: &[Mark], title: &str, until: Instant) -> Option<Legend> {
    let items: Vec<Item> = marks.iter().filter(|m| m.kind == KIND)
        .map(|m| Item { n: m.n, color: [m.color[0], m.color[1], m.color[2]], category: m.category.clone(), text: m.text.clone() }).collect();
    items.iter().any(|i| !i.text.is_empty()).then(|| Legend { title: title.into(), items, until: Some(until) })
}

/// Black or white, whichever reads better on `c`.
pub fn ink(c: [u8; 3]) -> [u8; 3] {
    let lum = 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32;
    if lum > 120.0 { [16, 17, 20] } else { [255, 255, 255] }
}

/// `area` minus the holes, as rectangles that don't overlap.
pub fn around(area: Rect, holes: &[Rect]) -> Vec<Rect> {
    let holes: Vec<Rect> = holes.iter().map(|h| h.intersect(area)).filter(|h| h.is_positive()).collect();
    let mut ys = vec![area.min.y, area.max.y];
    ys.extend(holes.iter().flat_map(|h| [h.min.y, h.max.y]));
    ys.sort_by(f32::total_cmp);
    ys.dedup();
    let mut out = vec![];
    for y in ys.windows(2) {
        let mut row: Vec<&Rect> = holes.iter().filter(|h| h.min.y <= y[0] && h.max.y >= y[1]).collect();
        row.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
        let mut x = area.min.x;
        for h in row {
            if h.min.x > x {
                out.push(Rect::from_min_max(Pos2::new(x, y[0]), Pos2::new(h.min.x, y[1])));
            }
            x = x.max(h.max.x);
        }
        if x < area.max.x {
            out.push(Rect::from_min_max(Pos2::new(x, y[0]), Pos2::new(area.max.x, y[1])));
        }
    }
    out
}

/// How long marks stay when the agent doesn't say: `plain` seconds, unless there are spotlights.
/// Ones with a list stay until the user closes the card; ones without can't be closed.
pub fn default_secs(marks: &[Mark], plain: f64) -> f64 {
    let mut spots = marks.iter().filter(|m| m.kind == KIND).peekable();
    match (spots.peek().is_some(), spots.any(|m| !m.text.is_empty())) {
        (false, _) => plain,
        (true, true) => 600.0,
        (true, false) => 20.0,
    }
}

/// The longest marks may stay. Spotlights the user has no card to close get a minute.
pub fn max_secs(marks: &[Mark]) -> f64 {
    let mut spots = marks.iter().filter(|m| m.kind == KIND).peekable();
    if spots.peek().is_some() && spots.all(|m| m.text.is_empty()) { 60.0 } else { 600.0 }
}

pub struct Spot {
    pub rect: Rect,
    pub color: [u8; 3],
    pub n: u32,
    /// 0 to 1, for fading.
    pub alpha: f32,
}

/// Dims `area` around the spots and outlines them. `keep` is never dimmed (portal's bar).
/// With `dim` off, only the outlines are drawn.
pub fn paint(painter: &egui::Painter, area: Rect, spots: &[Spot], keep: Rect, dim: bool) {
    let Some(alpha) = spots.iter().map(|s| s.alpha).reduce(f32::max) else { return };
    let boxes: Vec<Rect> = spots.iter().map(|s| s.rect.expand(ROOM).intersect(area.shrink(2.0))).collect();
    // One mesh: separate see-through rectangles would show seams where they meet.
    let mut mesh = egui::Mesh::default();
    let mut holes = boxes.clone();
    holes.push(keep);
    if dim {
        for r in around(area, &holes) {
            mesh.add_colored_rect(r, Color32::BLACK.gamma_multiply(DIM * alpha));
        }
        painter.add(mesh);
    }
    for (s, r) in spots.iter().zip(&boxes).filter(|(_, r)| r.is_positive()) {
        painter.rect_stroke(*r, 5.0, Stroke::new(3.5, rgb(s.color).gamma_multiply(s.alpha)), StrokeKind::Middle);
    }
    for (s, r) in spots.iter().zip(&boxes).filter(|(s, r)| s.n > 0 && r.is_positive()) {
        badge(painter, r.left_top().max(area.min + egui::vec2(13.0, 13.0)), 13.0, s.color, s.n, s.alpha);
    }
}

pub fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// The numbered dot, the same on the screen and in the card. No number for 0.
pub fn badge(painter: &egui::Painter, at: Pos2, radius: f32, color: [u8; 3], n: u32, alpha: f32) {
    painter.circle_filled(at, radius, rgb(color).gamma_multiply(alpha));
    if n > 0 {
        let ink = rgb(ink(color)).gamma_multiply(alpha);
        for dx in [0.0, 0.5] {
            painter.text(at + egui::vec2(dx, 0.0), Align2::CENTER_CENTER, n, FontId::proportional(radius * 1.15), ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(Pos2::new(x, y), egui::vec2(w, h))
    }

    #[test]
    fn dims_everything_but_the_holes_exactly_once() {
        let area = r(0.0, 0.0, 100.0, 80.0);
        // Two that overlap, one hanging off the edge, one outside.
        let holes = [r(10.0, 10.0, 30.0, 20.0), r(30.0, 20.0, 30.0, 30.0), r(90.0, 70.0, 50.0, 50.0), r(300.0, 0.0, 10.0, 10.0)];
        let rects = around(area, &holes);
        for x in 0..100 {
            for y in 0..80 {
                let p = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
                let covered = rects.iter().filter(|r| r.contains(p)).count();
                assert_eq!(covered, usize::from(!holes.iter().any(|h| h.contains(p))), "at {p:?}");
            }
        }
        assert_eq!(around(area, &[]), vec![area]);
        assert!(around(area, &[area]).is_empty());
    }

    #[test]
    fn several_are_numbered_and_share_a_colour_by_category() {
        let marks = crate::annotate::parse_as(&json!([
            {"x": 1, "y": 1, "w": 9, "h": 9, "category": "Changed", "text": "a"},
            {"x": 1, "y": 1, "w": 9, "h": 9, "category": "New"},
            {"type": "arrow", "x": 1, "y": 1},
            {"x": 1, "y": 1, "w": 9, "h": 9, "category": "Changed"},
            {"x": 1, "y": 1, "w": 9, "h": 9, "category": "Broken"},
            {"x": 1, "y": 1, "w": 9, "h": 9, "category": "Broken", "color": "#4C9BFF"}
        ]), KIND).unwrap();
        let spots: Vec<&Mark> = marks.iter().filter(|m| m.kind == KIND).collect();
        assert_eq!(spots.iter().map(|m| m.n).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
        assert_eq!(spots[0].color, spots[2].color);
        assert_ne!(spots[0].color, spots[1].color);
        // "Broken" asked for blue, so all of it is blue and nothing else is.
        assert_eq!(spots[3].color, image::Rgba([0x4C, 0x9B, 0xFF, 255]));
        assert_ne!(spots[0].color, spots[3].color);
        let l = legend(&marks, "T", Instant::now()).unwrap();
        assert_eq!((l.items.len(), l.items[4].n), (5, 5));
    }

    #[test]
    fn a_single_one_has_no_number_and_no_words_means_no_list() {
        let marks = crate::annotate::parse_as(&json!([{"x": 1, "y": 1, "w": 9, "h": 9}]), KIND).unwrap();
        assert_eq!(marks[0].n, 0);
        assert!(legend(&marks, "T", Instant::now()).is_none());
        assert!(crate::annotate::parse_as(&json!([{"x": 1, "y": 1}]), KIND).is_err(), "needs a size");
    }

    #[test]
    fn numbers_read_on_every_colour() {
        for c in PALETTE {
            assert_eq!(ink(c), [16, 17, 20]);
        }
        assert_eq!(ink([120, 0, 0]), [255, 255, 255]);
    }

    #[test]
    fn spotlights_nobody_can_close_dont_stay_long() {
        let p = |v| crate::annotate::parse_as(&v, KIND).unwrap();
        let (words, none, arrow) = (p(json!([{"w": 9, "h": 9}, {"w": 9, "h": 9, "text": "a"}])), p(json!([{"w": 9, "h": 9}])), p(json!([{"type": "arrow"}])));
        assert_eq!([&words, &none, &arrow].map(|m| (default_secs(m, 8.0), max_secs(m))), [(600.0, 600.0), (20.0, 60.0), (8.0, 600.0)]);
    }

    #[test]
    fn a_spotlight_off_the_left_or_top_keeps_only_whats_on_the_picture() {
        let m = &crate::annotate::parse_as(&json!([{"x": -30, "y": -5, "w": 60, "h": 50}]), KIND).unwrap()[0];
        assert_eq!((m.x, m.y, m.w, m.h), (0.0, 0.0, 30.0, 45.0));
        assert!(crate::annotate::parse_as(&json!([{"x": -30, "y": 5, "w": 20, "h": 50}]), KIND).is_err());
    }

    #[test]
    fn the_bar_is_never_dimmed_and_dimming_can_be_off() {
        let (area, bar) = (r(0.0, 0.0, 400.0, 300.0), r(150.0, 5.0, 100.0, 30.0));
        let spot = [Spot { rect: r(50.0, 100.0, 80.0, 60.0), color: PALETTE[0], n: 0, alpha: 1.0 }];
        let dimmed = |dim: bool, at: Pos2| {
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(Default::default(), |ui| paint(ui.painter(), area, &spot, bar, dim));
            out.textures_delta.clear();
            out.shapes.iter().any(|s| match &s.shape {
                egui::Shape::Mesh(m) => m.vertices.chunks(4).any(|v| Rect::from_points(&v.iter().map(|v| v.pos).collect::<Vec<_>>()).contains(at)),
                _ => false,
            })
        };
        assert!(dimmed(true, Pos2::new(300.0, 200.0)));
        assert!(!dimmed(true, bar.center()) && !dimmed(true, spot[0].rect.center()));
        assert!(!dimmed(false, Pos2::new(300.0, 200.0)));
    }
}
