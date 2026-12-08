//! Render assets/icon.svg into the PNG, icns iconset and ico files the builds use.
//! Run: cargo run --example make_icon
use std::path::Path;

fn render(tree: &resvg::usvg::Tree, size: u32) -> image::RgbaImage {
    let mut pm = resvg::tiny_skia::Pixmap::new(size, size).unwrap();
    let s = size as f32 / tree.size().width();
    resvg::render(tree, resvg::tiny_skia::Transform::from_scale(s, s), &mut pm.as_mut());
    // tiny-skia is premultiplied; image wants straight alpha.
    let mut img = image::RgbaImage::from_raw(size, size, pm.take()).unwrap();
    for p in img.pixels_mut() {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in 0..3 {
                p[c] = ((p[c] as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    img
}

fn main() {
    let svg = std::fs::read("assets/icon.svg").unwrap();
    let tree = resvg::usvg::Tree::from_data(&svg, &Default::default()).unwrap();
    render(&tree, 1024).save("assets/icon-1024.png").unwrap();
    render(&tree, 256).save("assets/icon-256.png").unwrap();
    let set = Path::new("target/portal.iconset");
    std::fs::create_dir_all(set).unwrap();
    for s in [16u32, 32, 128, 256, 512] {
        render(&tree, s).save(set.join(format!("icon_{s}x{s}.png"))).unwrap();
        render(&tree, s * 2).save(set.join(format!("icon_{s}x{s}@2x.png"))).unwrap();
    }
    let frames: Vec<_> = [16u32, 24, 32, 48, 64, 128, 256]
        .iter()
        .map(|&s| image::codecs::ico::IcoFrame::as_png(render(&tree, s).as_raw(), s, s, image::ExtendedColorType::Rgba8).unwrap())
        .collect();
    image::codecs::ico::IcoEncoder::new(std::fs::File::create("assets/icon.ico").unwrap()).encode_images(&frames).unwrap();
    println!("wrote assets/icon-1024.png, assets/icon-256.png, assets/icon.ico, target/portal.iconset");
}
