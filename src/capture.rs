//! Captures the overlay's region a few times a second and keeps the frames that changed.

use crate::state::{Frame, MAX_FRAMES, Region, Shared};
use image::{DynamicImage, RgbaImage, imageops::FilterType};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

const INTERVAL: Duration = Duration::from_millis(250);
/// Longest edge of a stored frame, in pixels. Larger gains Claude nothing and costs tokens.
const MAX_EDGE: u32 = 1440;
const SIG_W: u32 = 48;
const SIG_H: u32 = 32;

pub fn spawn(shared: Arc<Shared>) {
    std::thread::Builder::new()
        .name("capture".into())
        .spawn(move || run(shared))
        .expect("spawn capture thread");
}

fn run(shared: Arc<Shared>) {
    loop {
        let tick = Instant::now();
        let region = *shared.region.lock().unwrap();
        if shared.is_watching() {
            if let Some(region) = region {
                match grab(region) {
                    Ok(img) => {
                        *shared.last_error.lock().unwrap() = None;
                        store(&shared, img);
                    }
                    Err(e) => {
                        let mut last = shared.last_error.lock().unwrap();
                        if last.as_deref() != Some(e.as_str()) {
                            eprintln!("porthole: capture failed: {e}");
                            *last = Some(e);
                            shared.repaint();
                        }
                    }
                }
            }
        }
        // Expire captions and markers drawn by Claude.
        {
            let mut ov = shared.overlay.lock().unwrap();
            let now = Instant::now();
            let before = (ov.caption.is_some(), ov.markers.len());
            if ov.caption.as_ref().is_some_and(|(_, until)| *until <= now) {
                ov.caption = None;
            }
            ov.markers.retain(|m| m.until > now);
            if before != (ov.caption.is_some(), ov.markers.len()) {
                shared.repaint();
            }
        }
        let spent = tick.elapsed();
        std::thread::sleep(INTERVAL.saturating_sub(spent));
    }
}

/// Capture `region` (screen points) from whichever monitor holds its centre.
fn grab(r: Region) -> Result<RgbaImage, String> {
    // xcap works in points on macOS and in physical pixels on Windows.
    let unit = if cfg!(target_os = "macos") { 1.0 } else { r.ppp };
    let cx = ((r.x + r.w / 2.0) * unit) as i32;
    let cy = ((r.y + r.h / 2.0) * unit) as i32;
    let mon = xcap::Monitor::from_point(cx, cy).map_err(|e| format!("no monitor at region: {e}"))?;
    let (mx, my) = (mon.x().map_err(s)?, mon.y().map_err(s)?);
    let (mw, mh) = (mon.width().map_err(s)? as i32, mon.height().map_err(s)? as i32);

    // Clamp the region to that monitor.
    let x0 = ((r.x * unit) as i32 - mx).clamp(0, mw - 1);
    let y0 = ((r.y * unit) as i32 - my).clamp(0, mh - 1);
    let x1 = (((r.x + r.w) * unit) as i32 - mx).clamp(x0 + 1, mw);
    let y1 = (((r.y + r.h) * unit) as i32 - my).clamp(y0 + 1, mh);
    mon.capture_region(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)
        .map_err(|e| format!("{e} (on macOS, grant Screen Recording to the app that launched porthole)"))
}

fn s(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn store(shared: &Shared, img: RgbaImage) {
    let mut img = DynamicImage::ImageRgba8(img);
    let (w, h) = (img.width(), img.height());
    if w.max(h) > MAX_EDGE {
        let k = MAX_EDGE as f32 / w.max(h) as f32;
        img = img.resize_exact((w as f32 * k) as u32, (h as f32 * k) as u32, FilterType::Triangle);
    }
    let sig = img.resize_exact(SIG_W, SIG_H, FilterType::Triangle).to_luma8().into_raw();

    {
        let frames = shared.frames.lock().unwrap();
        if let Some(last) = frames.back() {
            if last.width == img.width() && last.height == img.height() && !changed(&last.sig, &sig) {
                return;
            }
        }
    }

    let rgb = img.to_rgb8();
    let mut jpeg = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80);
    if let Err(e) = rgb.write_with_encoder(enc) {
        eprintln!("porthole: jpeg encode failed: {e}");
        return;
    }
    let frame = Frame {
        id: shared.next_id.fetch_add(1, Ordering::Relaxed),
        at: Instant::now(),
        wall: SystemTime::now(),
        width: rgb.width(),
        height: rgb.height(),
        jpeg,
        sig,
    };
    let mut frames = shared.frames.lock().unwrap();
    frames.push_back(frame);
    while frames.len() > MAX_FRAMES {
        frames.pop_front();
    }
    shared.new_frame.notify_all();
}

/// True when the thumbnails differ enough to count as a visible change
/// (a typed character or cursor blink in a small region does count; JPEG-level noise does not).
fn changed(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return true;
    }
    let mut total = 0u32;
    let mut cells = 0u32;
    for (x, y) in a.iter().zip(b) {
        let d = x.abs_diff(*y) as u32;
        total += d;
        if d > 12 {
            cells += 1;
        }
    }
    cells >= 1 || total as f32 / a.len() as f32 > 0.8
}
