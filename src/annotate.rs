//! Agent annotations drawn onto a copy of a frame or screenshot.

use ab_glyph::{Font, FontRef, PxScale};
use image::{Rgba, RgbaImage};
use imageproc::drawing::{draw_filled_circle_mut, draw_filled_rect_mut, draw_hollow_circle_mut, draw_line_segment_mut, draw_text_mut, text_size};
use imageproc::rect::Rect;
use serde_json::Value;

/// A mark in image pixels.
pub struct Mark {
    pub kind: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub x2: f32,
    pub y2: f32,
    pub text: String,
    pub color: Rgba<u8>,
    /// No colour was asked for.
    pub auto_color: bool,
    /// Spotlights: the group it's coloured by, and its number (0 for none).
    pub category: String,
    pub n: u32,
}

pub fn parse(v: &Value) -> Result<Vec<Mark>, String> {
    parse_as(v, "box")
}

/// Marks with no type get `default`.
pub fn parse_as(v: &Value, default: &str) -> Result<Vec<Mark>, String> {
    let arr = v.as_array().ok_or("marks must be a list")?;
    if arr.is_empty() || arr.len() > 50 {
        return Err("give 1 to 50 marks".into());
    }
    let mut marks = arr.iter()
        .map(|m| {
            let f = |k: &str| m.get(k).and_then(Value::as_f64).unwrap_or(0.0) as f32;
            let kind = m.get("type").and_then(Value::as_str).unwrap_or(default).to_string();
            if !["box", "arrow", "circle", "highlight", "text", "number", "blur", "spotlight"].contains(&kind.as_str()) {
                return Err(format!("unknown mark type {kind}"));
            }
            let spot = kind == crate::spotlight::KIND;
            let (mut x, mut y, mut w, mut h) = (f("x"), f("y"), f("w"), f("h"));
            if spot {
                // Off the left or top edge: keep the part that's on the picture.
                (w, h) = (w + x.min(0.0), h + y.min(0.0));
                (x, y) = (x.max(0.0), y.max(0.0));
                if w <= 0.0 || h <= 0.0 {
                    return Err("a spotlight needs w and h, and must be on the picture".into());
                }
            }
            let asked = m.get("color").and_then(Value::as_str).and_then(crate::config::parse_hex);
            let rgb = asked.unwrap_or([255, 69, 58]);
            // Spotlight text is a description for the card's list, so it can be longer.
            let words = |k: &str, n: usize| m.get(k).and_then(Value::as_str).unwrap_or("").chars().map(|c| if c.is_control() { ' ' } else { c }).take(n).collect::<String>().trim().to_string();
            Ok(Mark {
                kind,
                x, y, w, h, x2: f("x2"), y2: f("y2"),
                text: words("text", if spot { 300 } else { 120 }),
                color: Rgba([rgb[0], rgb[1], rgb[2], 255]),
                auto_color: asked.is_none(),
                category: words("category", 40),
                n: 0,
            })
        })
        .collect::<Result<Vec<Mark>, String>>()?;
    crate::spotlight::assign(&mut marks);
    Ok(marks)
}

/// The label fonts, in order: Ubuntu-Light, then Hack for what it lacks (arrows).
fn font_bytes() -> &'static [Vec<u8>] {
    static BYTES: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    BYTES.get_or_init(|| {
        let defs = eframe::egui::FontDefinitions::default();
        ["Ubuntu-Light", "Hack"].iter().filter_map(|n| defs.font_data.get(*n)).map(|d| (*d.font).as_ref().to_vec()).collect()
    })
}

/// Glyphs no bundled font has, spelled in ASCII so a label never shows an empty box.
fn plain(c: char) -> &'static str {
    match c {
        '✓' | '✔' => "ok",
        '✗' | '✘' | '×' => "x",
        '⇐' => "<=",
        '⇒' => "=>",
        '★' | '☆' => "*",
        _ => "?",
    }
}

/// Splits a label into runs, each drawn with the first font that has its glyphs.
fn runs<'a>(fonts: &'a [FontRef<'a>], text: &str) -> Vec<(&'a FontRef<'a>, String)> {
    let mut out: Vec<(&FontRef, String)> = vec![];
    // Zero-width joiners and emoji variation selectors draw nothing; don't turn them into "?".
    for c in text.chars().filter(|c| !matches!(c, '\u{200B}'..='\u{200D}' | '\u{FE0E}' | '\u{FE0F}')) {
        let pick = fonts.iter().position(|f| c.is_whitespace() || f.glyph_id(c).0 != 0);
        let (fi, piece) = match pick {
            Some(i) => (i, c.to_string()),
            None => (0, plain(c).to_string()),
        };
        match out.last_mut() {
            Some((f, s)) if std::ptr::eq(*f, &fonts[fi]) => s.push_str(&piece),
            _ => out.push((&fonts[fi], piece)),
        }
    }
    out
}

fn label_size(fonts: &[FontRef], scale: PxScale, text: &str) -> (u32, u32) {
    runs(fonts, text).iter().fold((0, 0), |(w, h), (f, s)| {
        let (rw, rh) = text_size(scale, *f, s);
        (w + rw, h.max(rh))
    })
}

/// Breaks text into lines no wider than `max`, between words (or inside one that's too long).
fn wrap(fonts: &[FontRef], scale: PxScale, text: &str, max: u32) -> Vec<String> {
    let fits = |s: &str| label_size(fonts, scale, s).0 <= max;
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last_mut().unwrap();
        let joined = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if fits(&joined) {
            *line = joined;
            continue;
        }
        if !line.is_empty() {
            lines.push(String::new());
        }
        for c in word.chars() {
            let line = lines.last_mut().unwrap();
            if !line.is_empty() && !fits(&format!("{line}{c}")) {
                lines.push(c.to_string());
            } else {
                line.push(c);
            }
        }
    }
    lines
}

fn draw_label(img: &mut RgbaImage, color: Rgba<u8>, x: i32, y: i32, scale: PxScale, fonts: &[FontRef], text: &str) {
    let mut x = x;
    for (f, s) in runs(fonts, text) {
        draw_text_mut(img, color, x, y, scale, f, &s);
        x += text_size(scale, f, &s).0 as i32;
    }
}

fn ink(c: Rgba<u8>) -> Rgba<u8> {
    let [r, g, b] = crate::spotlight::ink([c[0], c[1], c[2]]);
    Rgba([r, g, b, 255])
}

/// Darkens everything outside the spotlights, if there are any.
fn dim(img: &mut RgbaImage, marks: &[Mark]) {
    use eframe::egui::{pos2, vec2, Rect};
    let holes: Vec<Rect> = marks.iter().filter(|m| m.kind == crate::spotlight::KIND).map(|m| Rect::from_min_size(pos2(m.x.floor(), m.y.floor()), vec2(m.w.ceil(), m.h.ceil()))).collect();
    if holes.is_empty() {
        return;
    }
    let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(img.width() as f32, img.height() as f32));
    for r in crate::spotlight::around(area, &holes) {
        for y in r.min.y as u32..r.max.y as u32 {
            for x in r.min.x as u32..r.max.x as u32 {
                let p = img.get_pixel_mut(x, y);
                for c in 0..3 {
                    p[c] = (p[c] as f32 * (1.0 - crate::spotlight::DIM)) as u8;
                }
            }
        }
    }
}

pub fn render(img: &mut RgbaImage, marks: &[Mark]) {
    let (iw, ih) = (img.width() as f32, img.height() as f32);
    let t = (iw.max(ih) / 220.0).clamp(3.0, 10.0) as i32;
    let mut numbers = 0;
    let fonts: Vec<FontRef> = font_bytes().iter().filter_map(|b| FontRef::try_from_slice(b).ok()).collect();
    let scale = PxScale::from((iw.max(ih) / 36.0).clamp(16.0, 56.0));
    dim(img, marks);
    for m in marks {
        let (x, y) = (m.x.clamp(0.0, iw - 1.0), m.y.clamp(0.0, ih - 1.0));
        let (w, h) = (m.w.clamp(1.0, iw - x), m.h.clamp(1.0, ih - y));
        match m.kind.as_str() {
            "box" | "spotlight" => {
                for i in 0..t {
                    let r = Rect::at(x as i32 - i, y as i32 - i).of_size((w as i32 + 2 * i).max(1) as u32, (h as i32 + 2 * i).max(1) as u32);
                    imageproc::drawing::draw_hollow_rect_mut(img, r, m.color);
                }
            }
            "circle" => {
                let (cx, cy, r) = ((x + w / 2.0) as i32, (y + h / 2.0) as i32, (w.max(h) / 2.0) as i32);
                for i in 0..t {
                    draw_hollow_circle_mut(img, (cx, cy), r + i, m.color);
                }
            }
            "highlight" => {
                let a = Rgba([m.color[0], m.color[1], m.color[2], 255]);
                for py in y as u32..(y + h) as u32 {
                    for px in x as u32..(x + w) as u32 {
                        let p = img.get_pixel_mut(px, py);
                        for c in 0..3 {
                            p[c] = ((p[c] as u16 * 6 + a[c] as u16 * 4) / 10) as u8;
                        }
                    }
                }
            }
            "blur" => {
                let sub = image::imageops::crop_imm(img, x as u32, y as u32, w as u32, h as u32).to_image();
                let blurred = imageproc::filter::gaussian_blur_f32(&sub, (w.min(h) / 6.0).max(6.0));
                image::imageops::replace(img, &blurred, x as i64, y as i64);
            }
            "arrow" => {
                let (x2, y2) = (m.x2.clamp(0.0, iw - 1.0), m.y2.clamp(0.0, ih - 1.0));
                let (dx, dy) = (x2 - x, y2 - y);
                let len = (dx * dx + dy * dy).sqrt().max(1.0);
                let (nx, ny) = (-dy / len, dx / len);
                for i in -t / 2..=t / 2 {
                    let o = i as f32;
                    draw_line_segment_mut(img, (x + nx * o, y + ny * o), (x2 + nx * o, y2 + ny * o), m.color);
                }
                let head = (len * 0.25).clamp(10.0, 40.0);
                for side in [1.0f32, -1.0] {
                    let (hx, hy) = (x2 - dx / len * head + nx * head * 0.5 * side, y2 - dy / len * head + ny * head * 0.5 * side);
                    for i in -t / 2..=t / 2 {
                        let o = i as f32;
                        draw_line_segment_mut(img, (x2 + nx * o, y2 + ny * o), (hx + nx * o, hy + ny * o), m.color);
                    }
                }
            }
            "number" => {
                let r = (scale.y * 0.75) as i32;
                draw_filled_circle_mut(img, (x as i32, y as i32), r, m.color);
                if !fonts.is_empty() {
                    numbers += 1;
                    let label = if m.text.is_empty() { numbers.to_string() } else { m.text.clone() };
                    let (tw, th) = label_size(&fonts, scale, &label);
                    draw_label(img, ink(m.color), x as i32 - tw as i32 / 2, y as i32 - th as i32 / 2 - 2, scale, &fonts, &label);
                }
                continue;
            }
            _ => {}
        }
        let badge = if m.n > 0 { (scale.y * 0.75) as i32 } else { 0 };
        if m.n > 0 && !fonts.is_empty() {
            let (cx, cy) = ((x as i32).max(badge), (y as i32).max(badge));
            let label = m.n.to_string();
            let (tw, th) = label_size(&fonts, scale, &label);
            draw_filled_circle_mut(img, (cx, cy), badge, m.color);
            draw_label(img, ink(m.color), cx - tw as i32 / 2, cy - th as i32 / 2 - 2, scale, &fonts, &label);
        }
        // Labels: "text" marks, and any mark that carries text.
        if !fonts.is_empty() && !m.text.is_empty() {
            // A neutral chip with a dot in the mark's colour reads on any background.
            let dot = (scale.y * 0.2) as i32;
            let side = 18 + 2 * dot;
            let text = if m.kind == crate::spotlight::KIND { m.text.replace("**", "") } else { m.text.clone() };
            // Long text wraps at under half the image.
            let lines = wrap(&fonts, scale, &text, (iw * 0.45) as u32);
            let tw = lines.iter().map(|l| label_size(&fonts, scale, l).0).max().unwrap_or(0) as i32;
            let step = (scale.y * 1.15) as i32;
            let th = if lines.len() > 1 { step * lines.len() as i32 } else { label_size(&fonts, scale, &text).1 as i32 };
            let lx = x as i32 + if badge > 0 { badge + 10 } else { 0 };
            let lx = lx.min(iw as i32 - tw - side).max(6);
            let ly = if m.kind == "text" { y as i32 } else { y as i32 - th - 12 };
            // Pushed back over the number by the edge: go above it.
            let ly = if badge > 0 && lx < x as i32 + badge { ly - badge } else { ly };
            let ly = ly.min(ih as i32 - th - 8).max(4);
            draw_filled_rect_mut(img, Rect::at(lx - 6, ly - 4).of_size((tw + side) as u32, (th + 10) as u32), Rgba([35, 35, 38, 255]));
            draw_filled_circle_mut(img, (lx + dot, ly + step / 2), dot, m.color);
            for (i, l) in lines.iter().enumerate() {
                draw_label(img, Rgba([240, 240, 242, 255]), lx + 2 * dot + 6, ly + step * i as i32, scale, &fonts, l);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn draws_every_kind() {
        let mut img = image::RgbaImage::from_pixel(400, 300, image::Rgba([30, 30, 30, 255]));
        let marks = super::parse(&serde_json::json!([
            {"type": "box", "x": 10, "y": 10, "w": 100, "h": 60, "text": "here"},
            {"type": "arrow", "x": 200, "y": 200, "x2": 120, "y2": 60},
            {"type": "circle", "x": 250, "y": 20, "w": 60, "h": 60},
            {"type": "highlight", "x": 20, "y": 200, "w": 100, "h": 30, "color": "#FFD60A"},
            {"type": "number", "x": 350, "y": 250},
            {"type": "text", "x": 150, "y": 250, "text": "click"},
            {"type": "blur", "x": 300, "y": 100, "w": 80, "h": 80}
        ])).unwrap();
        super::render(&mut img, &marks);
        let mut lit = image::RgbaImage::from_pixel(400, 300, image::Rgba([200, 200, 200, 255]));
        super::render(&mut lit, &super::parse(&serde_json::json!([{"type": "spotlight", "x": 100, "y": 100, "w": 100, "h": 80, "text": "this"}])).unwrap());
        assert_eq!(lit.get_pixel(150, 140)[0], 200, "inside stays bright");
        assert_eq!(lit.get_pixel(390, 290)[0], 90, "the rest is dimmed");
        assert_ne!(*img.get_pixel(10, 40), image::Rgba([30, 30, 30, 255]), "box edge drawn");
        assert!(super::parse(&serde_json::json!([{"type": "laser"}])).is_err());
    }

    #[test]
    fn labels_with_arrows_and_checks_draw_every_glyph() {
        // 2026-12-17: "←" in a label drew as an empty box (Ubuntu-Light has no arrows).
        use ab_glyph::Font;
        let fonts: Vec<ab_glyph::FontRef> = super::font_bytes().iter().map(|b| ab_glyph::FontRef::try_from_slice(b).unwrap()).collect();
        assert_eq!(fonts.len(), 2, "Ubuntu-Light and Hack both load");
        let drawn: String = super::runs(&fonts, "\u{2190} back").into_iter().map(|(_, s)| s).collect();
        assert_eq!(drawn, "\u{2190} back", "the arrow is drawn, not spelled");
        let emoji: String = super::runs(&fonts, "next \u{2192}\u{FE0F}").into_iter().map(|(_, s)| s).collect();
        assert_eq!(emoji, "next \u{2192}", "a variation selector adds no stray ?");
        for (f, s) in super::runs(&fonts, "← back · next → ✓") {
            for c in s.chars().filter(|c| !c.is_whitespace()) {
                assert_ne!(f.glyph_id(c).0, 0, "{c:?} has no glyph in its run {s:?}");
            }
        }
        let joined: String = super::runs(&fonts, "done ✓").into_iter().map(|(_, s)| s).collect();
        assert_eq!(joined, "done ok");
    }

    #[test]
    fn parse_checks_the_mark_list() {
        use serde_json::json;
        assert!(super::parse(&json!([])).is_err(), "no marks");
        assert!(super::parse(&json!("box")).is_err(), "not a list");
        let many: Vec<_> = (0..51).map(|_| json!({"type": "box"})).collect();
        assert!(super::parse(&json!(many)).is_err(), "over 50");
        let m = super::parse(&json!([{"x": 5, "text": "x".repeat(500)}, {"type": "box", "color": "#30D158"}])).unwrap();
        assert_eq!(m[0].kind, "box", "box is the default kind");
        assert_eq!(m[0].text.chars().count(), 120, "labels are capped");
        assert_eq!(m[0].color, image::Rgba([255, 69, 58, 255]), "red by default");
        assert_eq!(m[1].color, image::Rgba([0x30, 0xD1, 0x58, 255]));
    }

    #[test]
    fn marks_off_the_image_or_degenerate_dont_panic() {
        let mut img = image::RgbaImage::from_pixel(120, 80, image::Rgba([30, 30, 30, 255]));
        let marks = super::parse(&serde_json::json!([
            {"type": "box", "x": -50, "y": -50, "w": 10000, "h": 10000, "text": "huge"},
            {"type": "blur", "x": 115, "y": 75, "w": 500, "h": 500},
            {"type": "highlight", "x": 200, "y": 200, "w": 50, "h": 50},
            {"type": "arrow", "x": 10, "y": 10, "x2": 10, "y2": 10},
            {"type": "circle", "x": 60, "y": 40, "w": 0, "h": 0},
            {"type": "number", "x": 0, "y": 0, "text": "12"},
            {"type": "spotlight", "x": -30, "y": 70, "w": 900, "h": 900, "text": "off"},
            {"type": "spotlight", "x": 500, "y": 500, "w": 5, "h": 5},
            {"type": "text", "x": 119, "y": 79, "text": "edge \u{2190}"}
        ])).unwrap();
        super::render(&mut img, &marks);
    }

    #[test]
    fn long_labels_wrap_and_stay_on_the_image() {
        let fonts: Vec<ab_glyph::FontRef> = super::font_bytes().iter().map(|b| ab_glyph::FontRef::try_from_slice(b).unwrap()).collect();
        let scale = ab_glyph::PxScale::from(20.0);
        let text = format!("several words that need more than one line {}", "x".repeat(60));
        let lines = super::wrap(&fonts, scale, &text, 200);
        assert!(lines.len() > 2);
        assert!(lines.iter().all(|l| super::label_size(&fonts, scale, l).0 <= 200), "{lines:?}");
        assert_eq!(lines.concat().replace(' ', ""), text.replace(' ', ""), "nothing is lost");
        // Drawn at the far corner, the chip still ends inside the image.
        let mut img = image::RgbaImage::from_pixel(600, 400, image::Rgba([200, 200, 200, 255]));
        super::render(&mut img, &super::parse(&serde_json::json!([{"type": "text", "x": 590, "y": 390, "text": "a label at the very corner of the picture"}])).unwrap());
        let chip: Vec<(u32, u32)> = img.enumerate_pixels().filter(|(_, _, p)| p.0 == [35, 35, 38, 255]).map(|(x, y, _)| (x, y)).collect();
        assert!(!chip.is_empty() && chip.iter().all(|(x, y)| *x < 598 && *y < 399));
    }

    #[test]
    fn a_label_pushed_back_from_the_edge_doesnt_cover_the_number() {
        let mut img = image::RgbaImage::from_pixel(1000, 600, image::Rgba([200, 200, 200, 255]));
        super::render(&mut img, &super::parse(&serde_json::json!([
            {"type": "spotlight", "x": 50, "y": 300, "w": 100, "h": 100},
            {"type": "spotlight", "x": 700, "y": 300, "w": 250, "h": 160, "color": "#FFD60A", "text": "New here, and near the right edge of the picture"}
        ])).unwrap());
        // Just inside the top of the number's circle.
        for dy in 14..19 {
            assert_eq!(*img.get_pixel(700, 300 - dy), image::Rgba([0xFF, 0xD6, 0x0A, 255]), "{dy} above the centre");
        }
    }
}
