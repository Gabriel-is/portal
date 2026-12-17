//! On-device text recognition (macOS Vision, Windows.Media.Ocr) and the cursor position.
//! Nothing here touches the network.

/// A line of text and its box in image pixels (top-left origin).
#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The engine's confidence, 0–1 (1 where the engine doesn't say).
    pub conf: f32,
    /// Horizontal extent of each whitespace-separated word, where the engine reports it.
    /// Empty means only the line box is known.
    pub words: Vec<Word>,
}

/// A word in a line: char range in `Line::text` and its left/right edge in image pixels.
#[derive(Clone, Debug)]
pub struct Word {
    pub start: usize,
    pub end: usize,
    pub x0: f32,
    pub x1: f32,
}

/// Char ranges of the whitespace-separated words in `text`, with their UTF-16 offsets.
pub fn word_ranges(text: &str) -> Vec<(usize, usize, usize, usize)> {
    let mut out = vec![];
    let (mut ci, mut ui) = (0usize, 0usize);
    let mut cur: Option<(usize, usize)> = None;
    for c in text.chars() {
        if c.is_whitespace() {
            if let Some((cs, us)) = cur.take() {
                out.push((cs, ci, us, ui - us));
            }
        } else if cur.is_none() {
            cur = Some((ci, ui));
        }
        ci += 1;
        ui += c.len_utf16();
    }
    if let Some((cs, us)) = cur {
        out.push((cs, ci, us, ui - us));
    }
    out
}

/// Recognise text in an RGBA image. `Err` means OCR is unavailable or failed.
pub fn recognize(img: &image::RgbaImage, accurate: bool) -> Result<Vec<Line>, String> {
    // OCR engines shrink big images internally, and normal-sized text on a wide frame
    // (two monitors) then disappears: nothing is read, so nothing is hidden. Read big
    // frames in overlapping tiles; a line up to STRIDE wide always fits whole in one tile.
    const TILE: u32 = 1024;
    const STRIDE: u32 = 512;
    const ROW_OVERLAP: u32 = 256;
    let (w, h) = (img.width(), img.height());
    if w <= 1600 && h <= 1600 {
        return imp::recognize(img, accurate);
    }
    // Horizontally, a line up to STRIDE wide must fit whole in one tile. Vertically a line
    // is only as tall as its text, so rows of tiles need just ROW_OVERLAP in common; the old
    // STRIDE-spaced rows read most of the frame twice.
    let starts = |len: u32, stride: u32| -> Vec<u32> {
        if len <= TILE {
            return vec![0];
        }
        let mut v: Vec<u32> = (0..).map(|i| i * stride).take_while(|&x| x + TILE < len).collect();
        v.push(len - TILE);
        v
    };
    let tiles: Vec<(u32, u32)> = starts(h, TILE - ROW_OVERLAP).iter().flat_map(|&y| starts(w, STRIDE).into_iter().map(move |x| (x, y))).collect();
    let mut out: Vec<Line> = vec![];
    let mut cache = TILE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let prev = cache.iter().position(|c| c.accurate == accurate && c.img.dimensions() == img.dimensions() && c.tiles.len() == tiles.len());
    let prev = prev.map(|i| cache.remove(i));
    let mut fresh: Vec<Vec<Line>> = Vec::with_capacity(tiles.len());
    for (i, &(x, y)) in tiles.iter().enumerate() {
        let (tw, th) = (TILE.min(w - x), TILE.min(h - y));
        // A tile whose pixels are byte-for-byte what OCR read last time gives the same
        // lines, so reuse them. Anything changed is read again.
        let lines = match &prev {
            Some(p) if same_pixels(&p.img, img, x, y, tw, th) => p.tiles[i].clone(),
            _ => imp::recognize(&image::imageops::crop_imm(img, x, y, tw, th).to_image(), accurate)?,
        };
        for mut l in lines.iter().cloned() {
            l.x += x as f32;
            l.y += y as f32;
            for wd in &mut l.words {
                wd.x0 += x as f32;
                wd.x1 += x as f32;
            }
            out.push(l);
        }
        fresh.push(lines);
    }
    cache.insert(0, TileCache { accurate, img: img.clone(), tiles: fresh });
    cache.truncate(CACHED_FRAMES);
    Ok(dedupe(out))
}

/// OCR results of recent big frames, per tile, so unchanged tiles aren't read again. A few
/// entries because the frame and directly watched windows take turns.
struct TileCache {
    accurate: bool,
    img: image::RgbaImage,
    tiles: Vec<Vec<Line>>,
}

const CACHED_FRAMES: usize = 3;
static TILE_CACHE: std::sync::Mutex<Vec<TileCache>> = std::sync::Mutex::new(Vec::new());

/// Drops the cached frames (pausing, going dark), so no raw frame outlives watching.
pub fn forget() {
    TILE_CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// Whether a rectangle has exactly the same pixels in two images of the same size.
fn same_pixels(a: &image::RgbaImage, b: &image::RgbaImage, x: u32, y: u32, w: u32, h: u32) -> bool {
    let stride = a.width() as usize * 4;
    let (ra, rb) = (a.as_raw(), b.as_raw());
    (y..y + h).all(|row| {
        let s = row as usize * stride + x as usize * 4;
        ra[s..s + w as usize * 4] == rb[s..s + w as usize * 4]
    })
}

/// Drop lines that another line on the same row already covers (tile overlaps read the
/// same text twice, or a cut-off piece of it).
fn dedupe(mut lines: Vec<Line>) -> Vec<Line> {
    lines.sort_by(|a, b| b.text.len().cmp(&a.text.len()));
    let mut keep: Vec<Line> = vec![];
    for l in lines {
        let covered = keep.iter().any(|k| {
            let overlap = (k.y + k.h).min(l.y + l.h) - k.y.max(l.y);
            overlap > 0.5 * l.h.min(k.h) && l.x >= k.x - 8.0 && l.x + l.w <= k.x + k.w + 8.0 && k.text.contains(l.text.trim())
        });
        if !covered {
            keep.push(l);
        }
    }
    keep.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    keep
}

/// The mouse position in screen points (top-left origin), if the platform tells us.
/// `ppp` converts from physical pixels where the OS reports those.
pub fn cursor_pos(ppp: f32) -> Option<(f32, f32)> {
    imp::cursor_pos(ppp)
}

#[cfg(target_os = "macos")]
mod imp {
    use super::Line;
    use objc2::AnyThread;
    use objc2::rc::autoreleasepool;
    use objc2_core_graphics::{
        CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGEvent, CGImage,
    };
    use objc2_foundation::{NSArray, NSDictionary};
    use objc2_vision::{
        VNImageRequestHandler, VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
    };
    use std::ffi::c_void;

    pub fn recognize(img: &image::RgbaImage, accurate: bool) -> Result<Vec<Line>, String> {
        let (w, h) = (img.width() as usize, img.height() as usize);
        let raw = img.as_raw();
        autoreleasepool(|_| unsafe {
            let provider = CGDataProvider::with_data(std::ptr::null_mut(), raw.as_ptr() as *const c_void, raw.len(), None)
                .ok_or("CGDataProvider failed")?;
            let space = CGColorSpace::new_device_rgb().ok_or("no colour space")?;
            // kCGImageAlphaNoneSkipLast: RGBA bytes, alpha ignored.
            let cg = CGImage::new(
                w,
                h,
                8,
                32,
                w * 4,
                Some(&space),
                CGBitmapInfo(5),
                Some(&provider),
                std::ptr::null(),
                false,
                CGColorRenderingIntent::RenderingIntentDefault,
            )
            .ok_or("CGImage failed")?;

            let req = VNRecognizeTextRequest::init(VNRecognizeTextRequest::alloc());
            req.setRecognitionLevel(if accurate {
                VNRequestTextRecognitionLevel::Accurate
            } else {
                VNRequestTextRecognitionLevel::Fast
            });
            // Secrets aren't dictionary words; correction would "fix" them.
            req.setUsesLanguageCorrection(false);
            // Vision skips text shorter than 1/32 of the image height by default, which on a
            // wide frame is every normal-sized line. Read text down to ~6 px.
            req.setMinimumTextHeight((6.0 / h as f32).min(0.03125));
            let opts = NSDictionary::new();
            let handler = VNImageRequestHandler::initWithCGImage_options(VNImageRequestHandler::alloc(), &cg, &opts);
            let as_req: &VNRequest = &req;
            let reqs = NSArray::from_slice(&[as_req]);
            handler.performRequests_error(&reqs).map_err(|e| format!("Vision: {}", e.localizedDescription()))?;

            let mut out = vec![];
            if let Some(results) = req.results() {
                for obs in results.iter() {
                    let cands = obs.topCandidates(1);
                    let Some(best) = cands.iter().next() else { continue };
                    let text = best.string().to_string();
                    let conf = best.confidence();
                    // Vision boxes are normalised with a bottom-left origin.
                    let b = obs.boundingBox();
                    let mut words = vec![];
                    for (cs, ce, us, ul) in super::word_ranges(&text) {
                        let range = objc2_foundation::NSRange::new(us, ul);
                        if let Ok(r) = best.boundingBoxForRange_error(range) {
                            let wb = r.boundingBox();
                            words.push(super::Word { start: cs, end: ce, x0: (wb.origin.x * w as f64) as f32, x1: ((wb.origin.x + wb.size.width) * w as f64) as f32 });
                        } else {
                            // Missing a word box: fall back to the whole line.
                            words.clear();
                            break;
                        }
                    }
                    out.push(Line {
                        words,
                        text,
                        x: (b.origin.x * w as f64) as f32,
                        y: ((1.0 - b.origin.y - b.size.height) * h as f64) as f32,
                        w: (b.size.width * w as f64) as f32,
                        h: (b.size.height * h as f64) as f32,
                        conf,
                    });
                }
            }
            Ok(out)
        })
    }

    pub fn cursor_pos(_ppp: f32) -> Option<(f32, f32)> {
        let ev = CGEvent::new(None)?;
        let p = CGEvent::location(Some(&ev));
        Some((p.x as f32, p.y as f32))
    }
}

#[cfg(windows)]
mod imp {
    use super::Line;
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

    pub fn recognize(img: &image::RgbaImage, _accurate: bool) -> Result<Vec<Line>, String> {
        let e = |x: windows::core::Error| format!("Windows OCR: {x}");
        let (w, h) = (img.width(), img.height());
        let max = OcrEngine::MaxImageDimension().map_err(e)?;
        // Windows OCR rejects large images; scale down and map boxes back.
        let (img, k) = if w.max(h) > max {
            let k = max as f32 / w.max(h) as f32;
            let small = image::imageops::resize(img, (w as f32 * k) as u32, (h as f32 * k) as u32, image::imageops::FilterType::Triangle);
            (small, k)
        } else {
            (img.clone(), 1.0)
        };
        let mut bgra = img.into_raw();
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let writer = DataWriter::new().map_err(e)?;
        writer.WriteBytes(&bgra).map_err(e)?;
        let buffer = writer.DetachBuffer().map_err(e)?;
        let (bw, bh) = ((w as f32 * k) as i32, (h as f32 * k) as i32);
        let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(&buffer, BitmapPixelFormat::Bgra8, bw, bh, BitmapAlphaMode::Ignore)
            .map_err(e)?;
        let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(e)?;
        let result = engine.RecognizeAsync(&bitmap).map_err(e)?.join().map_err(e)?;
        let mut out = vec![];
        for line in result.Lines().map_err(e)? {
            let text = line.Text().map_err(e)?.to_string();
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, 0f32, 0f32);
            let ranges = super::word_ranges(&text);
            let mut words = vec![];
            for (i, word) in line.Words().map_err(e)?.into_iter().enumerate() {
                let r = word.BoundingRect().map_err(e)?;
                if let Some(&(cs, ce, _, _)) = ranges.get(i) {
                    words.push(super::Word { start: cs, end: ce, x0: r.X / k, x1: (r.X + r.Width) / k });
                }
                x0 = x0.min(r.X);
                y0 = y0.min(r.Y);
                x1 = x1.max(r.X + r.Width);
                y1 = y1.max(r.Y + r.Height);
            }
            if x1 > x0 {
                // Word boxes only count when they line up one-to-one with the text's words.
                if words.len() != ranges.len() {
                    words.clear();
                }
                out.push(Line { text, x: x0 / k, y: y0 / k, w: (x1 - x0) / k, h: (y1 - y0) / k, conf: 1.0, words });
            }
        }
        Ok(out)
    }

    pub fn cursor_pos(ppp: f32) -> Option<(f32, f32)> {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p).ok()? };
        Some((p.x as f32 / ppp, p.y as f32 / ppp))
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod imp {
    use super::Line;
    pub fn recognize(_img: &image::RgbaImage, _accurate: bool) -> Result<Vec<Line>, String> {
        Err("OCR is not implemented on this platform yet".into())
    }
    pub fn cursor_pos(_ppp: f32) -> Option<(f32, f32)> {
        None
    }
}

#[cfg(test)]
mod tests {
    /// PORTAL_OCR_IMAGE=path cargo test --release ocr_file -- --ignored --nocapture
    #[test]
    #[ignore]
    fn ocr_file() {
        let path = std::env::var("PORTAL_OCR_IMAGE").expect("set PORTAL_OCR_IMAGE");
        let img = image::open(path).unwrap().to_rgba8();
        let t = std::time::Instant::now();
        let lines = super::recognize(&img, true).unwrap();
        println!("{} lines in {:?} ({}x{})", lines.len(), t.elapsed(), img.width(), img.height());
        for l in lines.iter().take(8) {
            println!("{:>5.0},{:>5.0} {}", l.x, l.y, l.text);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tile_tests {
    use super::*;

    /// A Retina-sized frame of stand-in text: fake secrets and normal lines.
    pub fn page(w: u32, h: u32, seed: u32) -> image::RgbaImage {
        let mut img = image::RgbaImage::from_pixel(w, h, image::Rgba([250, 250, 250, 255]));
        let defs = eframe::egui::FontDefinitions::default();
        let bytes = (*defs.font_data["Hack"].font).as_ref().to_vec();
        let font = ab_glyph::FontRef::try_from_slice(&bytes).unwrap();
        let lines = ["export STRIPE_KEY=sk\x5flive_51HxFakeFakeFakeFake0123456789", "a normal sentence that should stay readable", "token: gh\x70_16C7e42F292c6912E7710c838347Ae178B4a", "cargo build --release && ./run"];
        let (mut y, mut i) = (20u32, seed);
        while y + 40 < h {
            let x = 30 + (i * 397 % (w / 2)) as i32;
            imageproc::drawing::draw_text_mut(&mut img, image::Rgba([20, 20, 20, 255]), x, y as i32, ab_glyph::PxScale::from(26.0), &font, lines[i as usize % lines.len()]);
            y += 46;
            i += 1;
        }
        img
    }

    fn texts(l: &[Line]) -> Vec<String> {
        let mut v: Vec<String> = l.iter().map(|l| l.text.clone()).collect();
        v.sort();
        v
    }

    // One test, so the shared cache isn't used by two tests at once.
    #[test]
    fn unchanged_tiles_are_reused_and_changes_are_read() {
        forget();
        let a = page(2560, 1600, 0);
        let first = recognize(&a, true).unwrap();
        assert!(first.len() > 20, "the page is read ({} lines)", first.len());
        // The same frame again: same result, now from the cache.
        let t = std::time::Instant::now();
        let again = recognize(&a, true).unwrap();
        assert_eq!(texts(&first), texts(&again));
        assert!(t.elapsed().as_millis() < 100, "cached frame took {:?}", t.elapsed());
        // Write a new fake secret into one corner: it must be read, not served from the cache.
        let mut b = a.clone();
        let defs = eframe::egui::FontDefinitions::default();
        let bytes = (*defs.font_data["Hack"].font).as_ref().to_vec();
        let font = ab_glyph::FontRef::try_from_slice(&bytes).unwrap();
        imageproc::drawing::draw_filled_rect_mut(&mut b, imageproc::rect::Rect::at(1700, 1450).of_size(800, 60), image::Rgba([250, 250, 250, 255]));
        imageproc::drawing::draw_text_mut(&mut b, image::Rgba([20, 20, 20, 255]), 1720, 1460, ab_glyph::PxScale::from(26.0), &font, "AWS_KEY=AK\x49AIOSFODNN7EXAMPLE");
        let changed = recognize(&b, true).unwrap();
        assert!(changed.iter().any(|l| l.text.contains("AK\x49AIOSFODNN7EXAMPLE")), "the new secret is read");
        forget();
        let fresh = recognize(&b, true).unwrap();
        assert_eq!(texts(&changed), texts(&fresh), "cached + re-read tiles match a fresh read");
        forget();
    }

    #[test]
    #[ignore = "timing only"]
    fn tile_timing() {
        let a = page(2560, 1600, 0);
        let b = page(2560, 1600, 1);
        forget();
        let _ = recognize(&a, true);
        let t = std::time::Instant::now();
        for i in 0..4 {
            forget();
            recognize(if i % 2 == 0 { &a } else { &b }, true).unwrap();
        }
        println!("new frame every time: {:.0} ms", t.elapsed().as_secs_f64() * 250.0);
        let mut c = a.clone();
        let t = std::time::Instant::now();
        for i in 0..4 {
            // Typing: one small area changes per frame.
            imageproc::drawing::draw_filled_rect_mut(&mut c, imageproc::rect::Rect::at(100 + i * 30, 100).of_size(20, 20), image::Rgba([0, 0, 0, 255]));
            recognize(&c, true).unwrap();
        }
        println!("small change per frame: {:.0} ms", t.elapsed().as_secs_f64() * 250.0);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod row_tests {
    use super::*;

    /// The old layout: rows of tiles every STRIDE (512 px), as before 0.8.3.
    fn old_tiling(img: &image::RgbaImage) -> Vec<Line> {
        let (w, h) = (img.width(), img.height());
        let starts = |len: u32| -> Vec<u32> {
            let mut v: Vec<u32> = (0..).map(|i| i * 512).take_while(|&x| x + 1024 < len).collect();
            v.push(len - 1024);
            v
        };
        let mut out = vec![];
        for &y in &starts(h) {
            for &x in &starts(w) {
                for mut l in imp::recognize(&image::imageops::crop_imm(img, x, y, 1024, 1024).to_image(), true).unwrap() {
                    l.x += x as f32;
                    l.y += y as f32;
                    out.push(l);
                }
            }
        }
        dedupe(out)
    }

    #[test]
    #[ignore = "slow (reads two layouts); run with --ignored before changing the tiling"]
    fn fewer_rows_hide_everything_the_old_layout_hid() {
        let det = crate::privacy::Detector::new(&crate::config::Privacy::default());
        for (w, h, seed) in [(2560, 1600, 0), (2560, 1600, 3), (3440, 1440, 1), (1800, 2200, 2)] {
            let img = super::tile_tests::page(w, h, seed);
            forget();
            let new = recognize(&img, true).unwrap();
            let old = old_tiling(&img);
            // Every secret the old layout found is covered by one the new layout finds there.
            let secret = |l: &Line| det.rule(&l.text).is_some();
            let missed: Vec<&Line> = old
                .iter()
                .filter(|o| secret(o))
                .filter(|o| {
                    !new.iter().filter(|n| secret(n)).any(|n| {
                        let dy = (n.y + n.h).min(o.y + o.h) - n.y.max(o.y);
                        let dx = (n.x + n.w).min(o.x + o.w) - n.x.max(o.x);
                        dy > 0.5 * o.h && dx > 0.0
                    })
                })
                .collect();
            assert!(missed.is_empty(), "{w}x{h}: the new layout misses {:?}", missed.iter().map(|l| (&l.text, l.x, l.y)).collect::<Vec<_>>());
            let n_new = new.iter().filter(|l| secret(l)).count();
            let n_old = old.iter().filter(|l| secret(l)).count();
            println!("{w}x{h}: secret lines old {n_old}, new {n_new}");
        }
        forget();
    }
}
