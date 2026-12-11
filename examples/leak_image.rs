//! Make a wide test image with small fake secrets, for `portal preview`.
//! Run: cargo run --example leak_image -- out.png [width height px]
use ab_glyph::{FontRef, PxScale};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = a.get(1).cloned().unwrap_or("leak.png".into());
    let (w, h, px) = (a.get(2).and_then(|s| s.parse().ok()).unwrap_or(2546u32), a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1277u32), a.get(4).and_then(|s| s.parse().ok()).unwrap_or(13.0f32));
    let mut img = image::RgbaImage::from_pixel(w, h, image::Rgba([250, 250, 250, 255]));
    let defs = eframe::egui::FontDefinitions::default();
    let bytes = (*defs.font_data["Hack"].font).as_ref().to_vec();
    let font = FontRef::try_from_slice(&bytes).unwrap();
    let sidebar = std::env::var("SIDEBAR").is_ok();
    let side = [
        "personal",
        "mesh - calm-oasis",
        "scrub main",
        "",
        "work mini",
        "acme-billing-service",
        "zsh ~",
        "deploy-tools",
        "",
        "",
        "notes - personal again",
    ];
    let lines = if sidebar { side.to_vec() } else { vec![
        "retest (FAKE values)",
        "1  Qm9vZ3lLbW5wUXJzVHV2d3h5ejEyMzQ1Njc4OTBh",
        "2  eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJmYWtlIn0.Zm9vYmFyYmF6cXV4MTIzNDU2Nzg5MGFiY2RlZg",
        "3  xox\x62-1234567890123-1234567890123-AbCdEfGhIjKlMnOpQrStUvWx",
        "4  k9Jf2LmQ8vRt4XyZ1aBcDeFgHiJkLmNoPqRsTuVwXyZ0+/12aB",
        "5  4111 1111 1111 1111 exp 12/29",
        "6  STRIPE_KEY=sk\x5flive_51HxFakeFakeFakeFake0123456789",
        "7  a normal sentence that should stay readable",
    ] };
    for (i, l) in lines.iter().enumerate() {
        imageproc::drawing::draw_text_mut(&mut img, image::Rgba([20, 20, 20, 255]), 60, 120 + i as i32 * (px * 1.5) as i32, PxScale::from(px), &font, l);
    }
    // COLUMNS2: a second column of ordinary text on the same rows (a terminal beside an
    // editor), which a bar on the left must not run over.
    if std::env::var("COLUMNS2").is_ok() {
        for i in 0..lines.len() {
            imageproc::drawing::draw_text_mut(&mut img, image::Rgba([20, 20, 20, 255]), (w / 2) as i32 + 40, 120 + i as i32 * (px * 1.5) as i32, PxScale::from(px), &font, &format!("right column line {i} stays visible"));
        }
    }
    img.save(&out).unwrap();
}
