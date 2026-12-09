//! Captures the overlay's region, filters it for privacy, and keeps the frames that changed (in memory only).

use crate::ocr;
use crate::privacy::{self, Mapping};
use crate::state::{AppInView, Frame, Region, Shared, Target};
use image::{DynamicImage, Rgba, RgbaImage, imageops::FilterType};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const SIG_W: u32 = 48;
const SIG_H: u32 = 32;
/// Title bar height and the edge band that stays clickable while watching (points).
pub const BAR: f32 = 34.0;
pub const EDGE: f32 = 8.0;

pub fn spawn(shared: Arc<Shared>) {
    let s = shared.clone();
    std::thread::Builder::new().name("capture".into()).spawn(move || run(s)).expect("spawn capture");
    std::thread::Builder::new().name("hover".into()).spawn(move || hover(shared)).expect("spawn hover");
}

/// Watch the mouse so the frame's edges and title bar take clicks while the inside passes them through.
fn hover(shared: Arc<Shared>) {
    loop {
        std::thread::sleep(Duration::from_millis(33));
        let ppp = shared.region.lock().unwrap().map(|r| r.ppp).unwrap_or(1.0);
        let Some((x, y, w, h)) = *shared.window_rect.lock().unwrap() else { continue };
        let over = ocr::cursor_pos(ppp).is_some_and(|(cx, cy)| {
            let inside = cx >= x && cx < x + w && cy >= y && cy < y + h;
            let interior = cx >= x + EDGE && cx < x + w - EDGE && cy >= y + BAR && cy < y + h - EDGE;
            inside && !interior
        });
        if shared.over_chrome.swap(over, Ordering::Relaxed) != over {
            shared.repaint();
        }
    }
}

/// Whether Screen Recording is allowed, without prompting.
pub fn has_screen_access() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGPreflightScreenCaptureAccess() -> bool;
        }
        unsafe { CGPreflightScreenCaptureAccess() }
    }
    #[cfg(not(target_os = "macos"))]
    true
}

/// Open the Screen Recording pane of System Settings.
pub fn open_screen_settings() {
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture").spawn();
}

/// Start a fresh copy of portal and quit this one (macOS applies new permissions at launch).
pub fn relaunch() -> ! {
    if let Ok(exe) = std::env::current_exe() {
        let bundle = exe.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app"));
        let _ = match bundle {
            Some(b) if cfg!(target_os = "macos") => std::process::Command::new("open").arg("-n").arg(b).args(["--args", "--after-update"]).spawn(),
            _ => std::process::Command::new(&exe).arg("--after-update").spawn(),
        };
    }
    std::process::exit(0)
}

/// Whether the OS lets portal capture the screen. macOS returns blank frames (not an
/// error) when Screen Recording isn't allowed, so ask it directly.
pub fn screen_access() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGRequestScreenCaptureAccess() -> bool;
        }
        static ASKED: std::sync::Once = std::sync::Once::new();
        let ok = has_screen_access();
        if !ok {
            // Shows macOS's prompt (or adds portal to the list) the first time per launch.
            ASKED.call_once(|| unsafe {
                CGRequestScreenCaptureAccess();
            });
        }
        ok
    }
    #[cfg(not(target_os = "macos"))]
    true
}

fn run(shared: Arc<Shared>) {
    let mut last_sweep: Option<Instant> = None;
    loop {
        if last_sweep.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
            let c = shared.cfg();
            let n = crate::snip::sweep(&c.shots.dir(), c.shots.expire_days) + crate::snip::sweep(&crate::snip::private_dir(&c), 1);
            if n > 0 {
                eprintln!("portal: removed {n} expired capture(s)");
            }
            last_sweep = Some(Instant::now());
        }
        let tick = Instant::now();
        let cfg = shared.cfg();
        let region = *shared.region.lock().unwrap();
        if shared.is_watching() {
            if !screen_access() {
                set_error(&shared, "Screen Recording is off for portal, so frames come back blank. Turn it on in System Settings › Privacy & Security › Screen & System Audio Recording, then quit and reopen portal.".into());
            } else {
                if let Some(region) = region {
                    match grab(region) {
                        Ok(img) => match process(&shared, region, img, None) {
                            Ok(()) => *shared.last_error.lock().unwrap() = None,
                            Err(e) => set_error(&shared, e),
                        },
                        Err(e) => set_error(&shared, e),
                    }
                }
                watch_windows(&shared, &cfg);
            }
        }
        prune(&shared, cfg.capture.keep_seconds, cfg.capture.max_frames);
        expire_overlay(&shared);
        let interval = Duration::from_secs_f32(1.0 / cfg.capture.fps.max(0.2));
        std::thread::sleep(interval.saturating_sub(tick.elapsed()));
    }
}

/// Capture each picked window by itself: macOS returns its content even when other
/// windows cover it. Minimised windows and closed ones are skipped (closed ones dropped).
fn watch_windows(shared: &Shared, cfg: &crate::config::Config) {
    let targets = shared.targets.lock().unwrap().clone();
    if targets.is_empty() {
        return;
    }
    let Ok(all) = xcap::Window::all() else { return };
    let mut gone = vec![];
    for t in &targets {
        let Some(w) = all.iter().find(|w| w.id().ok() == Some(t.id)) else {
            gone.push(t.id);
            continue;
        };
        if w.is_minimized().unwrap_or(false) || window_blocked(cfg, w) {
            continue;
        }
        let u = if cfg!(target_os = "macos") { 1.0 } else { w.current_monitor().and_then(|m| m.scale_factor()).unwrap_or(1.0) };
        let (Ok(x), Ok(y), Ok(ww), Ok(wh)) = (w.x(), w.y(), w.width(), w.height()) else { continue };
        let region = Region { x: x as f32 / u, y: y as f32 / u, w: ww as f32 / u, h: wh as f32 / u, ppp: u };
        match w.capture_image() {
            Ok(img) if img.width() > 1 && img.height() > 1 => {
                if let Err(e) = process(shared, region, img, Some(t)) {
                    eprintln!("portal: window {}: {e}", t.label);
                }
            }
            Ok(_) => {}
            Err(e) => eprintln!("portal: window {}: {e}", t.label),
        }
    }
    if !gone.is_empty() {
        shared.targets.lock().unwrap().retain(|t| !gone.contains(&t.id));
        shared.repaint();
    }
}

/// Whether privacy settings block this window (it is then never captured directly).
pub fn window_blocked(cfg: &crate::config::Config, w: &xcap::Window) -> bool {
    let (app, title) = (w.app_name().unwrap_or_default().to_lowercase(), w.title().unwrap_or_default().to_lowercase());
    cfg.privacy.blocked_apps.iter().any(|b| !b.is_empty() && app.contains(&b.to_lowercase()))
        || cfg.privacy.blocked_title_words.iter().any(|b| !b.is_empty() && title.contains(&b.to_lowercase()))
}

fn set_error(shared: &Shared, e: String) {
    let mut last = shared.last_error.lock().unwrap();
    if last.as_deref() != Some(e.as_str()) {
        eprintln!("portal: {e}");
        *last = Some(e);
        shared.repaint();
    }
}

fn prune(shared: &Shared, keep_seconds: u32, max_frames: usize) {
    let mut frames = shared.frames.lock().unwrap();
    // Always keep the newest frame: an unchanged screen is still the current screen.
    while frames.len() > 1
        && (frames.len() > max_frames || frames.front().is_some_and(|f| f.at.elapsed().as_secs() > keep_seconds as u64))
    {
        frames.pop_front();
    }
}

fn expire_overlay(shared: &Shared) {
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

/// xcap works in points on macOS and in physical pixels on Windows.
pub fn unit(r: &Region) -> f32 {
    if cfg!(target_os = "macos") { 1.0 } else { r.ppp }
}

fn grab(r: Region) -> Result<RgbaImage, String> {
    let u = unit(&r);
    let cx = ((r.x + r.w / 2.0) * u) as i32;
    let cy = ((r.y + r.h / 2.0) * u) as i32;
    let mon = xcap::Monitor::from_point(cx, cy).map_err(|e| format!("no monitor under the frame: {e}"))?;
    let s = |e: xcap::XCapError| e.to_string();
    let (mx, my) = (mon.x().map_err(s)?, mon.y().map_err(s)?);
    let (mw, mh) = (mon.width().map_err(s)? as i32, mon.height().map_err(s)? as i32);
    let x0 = ((r.x * u) as i32 - mx).clamp(0, mw - 1);
    let y0 = ((r.y * u) as i32 - my).clamp(0, mh - 1);
    let x1 = (((r.x + r.w) * u) as i32 - mx).clamp(x0 + 1, mw);
    let y1 = (((r.y + r.h) * u) as i32 - my).clamp(y0 + 1, mh);
    mon.capture_region(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)
        .map_err(|e| format!("capture failed: {e} (on macOS, grant Screen Recording to portal)"))
}

fn signature(img: &RgbaImage) -> Vec<u8> {
    DynamicImage::ImageRgba8(image::imageops::thumbnail(img, SIG_W, SIG_H)).to_luma8().into_raw()
}

fn process(shared: &Shared, region: Region, mut img: RgbaImage, target: Option<&Target>) -> Result<(), String> {
    let cfg = shared.cfg();
    let sig = signature(&img);
    let source = target.map(|t| t.label.clone());
    if let Some(last) = shared.frames.lock().unwrap().iter().rev().find(|f| f.source == source) {
        if !changed(&last.sig, &sig) {
            return Ok(());
        }
    }

    let original = img.clone();
    // 1. Black out blocked apps.
    let wins = privacy::windows(&cfg.privacy, unit(&region));
    let m = Mapping {
        rx: region.x,
        ry: region.y,
        sx: img.width() as f32 / region.w,
        sy: img.height() as f32 / region.h,
        iw: img.width(),
        ih: img.height(),
    };
    // A directly captured window holds only itself, so other windows can't be masked onto it.
    let hidden_windows = if target.is_some() { 0 } else { privacy::mask_blocked(&mut img, &wins, &m) };
    let apps: Vec<AppInView> = if let Some(t) = target {
        vec![AppInView { app: t.label.clone(), title: String::new(), share: 1.0, focused: false }]
    } else { privacy::visible(&wins, &m)
        .into_iter()
        .map(|(i, share)| {
            let w = &wins[i];
            AppInView {
                app: if w.blocked { "(hidden by privacy settings)".into() } else { w.app.clone() },
                title: if w.blocked || !cfg.privacy.share_window_titles { String::new() } else { w.title.clone() },
                share,
                focused: w.focused,
            }
        })
        .collect() };

    // 2. Find text on screen and black out anything that looks like a secret.
    let (text, hidden_secrets) = if cfg.privacy.redact_secrets {
        match redact_secrets(&mut img, &cfg, &shared.detector.read().unwrap()) {
            Ok((t, n)) => (Some(t), n),
            Err(e) if cfg.privacy.fail_closed => {
                return Err(format!("{e}; frame withheld because secret redaction is on (privacy.fail_closed)"));
            }
            Err(e) => {
                eprintln!("portal: OCR failed, sending unredacted: {e}");
                (None, 0)
            }
        }
    } else {
        (None, 0)
    };

    if target.is_none() {
        *shared.hidden.lock().unwrap() = hidden_areas(&original, &img);
        shared.repaint();
    }
    drop(original);

    // 3. Shrink and encode.
    let mut img = DynamicImage::ImageRgba8(img);
    let (w, h) = (img.width(), img.height());
    let edge = cfg.capture.max_edge;
    if w.max(h) > edge {
        let k = edge as f32 / w.max(h) as f32;
        img = img.resize_exact(((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1), FilterType::Triangle);
    }
    if cfg.capture.grayscale {
        img = DynamicImage::ImageLuma8(img.to_luma8());
    }
    let jpeg = encode(&img, cfg.capture.jpeg_quality)?;

    let frame = Frame {
        id: shared.next_id.fetch_add(1, Ordering::Relaxed),
        at: Instant::now(),
        width: img.width(),
        height: img.height(),
        jpeg,
        sig,
        text,
        apps,
        hidden_secrets,
        hidden_windows,
        source,
    };
    let mut frames = shared.frames.lock().unwrap();
    frames.push_back(frame);
    shared.new_frame.notify_all();
    Ok(())
}

/// OCR the image, black out lines that look like secrets, and return the scrubbed text (reading order).
pub fn redact_secrets(img: &mut RgbaImage, cfg: &crate::config::Config, det: &privacy::Detector) -> Result<(Vec<String>, usize), String> {
    let lines = ocr::recognize(img, cfg.privacy.ocr_level == "accurate")?;
    let mut hidden = 0;
    let mut out = Vec::with_capacity(lines.len());
    let width = img.width() as f32;
    // Fail closed on text OCR couldn't read well: a long unbroken run read with low
    // confidence may be a key the model can still read in the image.
    let unsure = |l: &ocr::Line| {
        l.conf < 0.9
            && l.text.split_whitespace().any(|w| {
                w.chars().count() >= 12 && w.chars().any(|c| c.is_ascii_digit()) && w.chars().filter(|c| c.is_alphabetic()).count() >= 4
            })
    };
    // Blocked title words hide matching text anywhere in the frame too (a sidebar or tab
    // strip listing work sessions inside a personal window).
    let words: Vec<String> = cfg.privacy.blocked_title_words.iter().filter(|w| !w.trim().is_empty()).map(|w| w.to_lowercase()).collect();
    let blocked_text = |l: &ocr::Line| {
        let t = l.text.to_lowercase();
        words.iter().any(|w| t.contains(w.as_str()))
    };
    let mut blocked: Vec<bool> = lines.iter().map(|l| blocked_text(l)).collect();
    // A blocked heading (e.g. a work account name) also hides the list under it: lines in the same
    // column that follow without a big gap. Errs on the side of hiding.
    for i in 0..lines.len() {
        if !blocked[i] {
            continue;
        }
        let head = &lines[i];
        let mut last = head.y + head.h;
        let mut below: Vec<usize> = (0..lines.len()).filter(|&j| lines[j].y > head.y + head.h * 0.5).collect();
        below.sort_by(|&a, &b| lines[a].y.total_cmp(&lines[b].y));
        for j in below {
            let l = &lines[j];
            if l.y - last > 2.2 * head.h.max(l.h) {
                break;
            }
            if (l.x - head.x).abs() <= 3.0 * head.h || (l.x > head.x && l.x < head.x + head.w) {
                blocked[j] = true;
                last = last.max(l.y + l.h);
            }
        }
    }
    let secret: Vec<bool> = lines.iter().enumerate().map(|(i, l)| det.is_secret(&l.text) || unsure(l) || blocked[i]).collect();
    // Anything to the right of a secret on the same row is blacked out in the image too,
    // so keep the text output consistent with it.
    let covered: Vec<bool> = lines.iter().enumerate().map(|(i, l)| {
        secret[i] || lines.iter().enumerate().any(|(j, s)| {
            secret[j] && l.x >= s.x && (l.y + l.h).min(s.y + s.h) - l.y.max(s.y) > 0.5 * l.h.min(s.h)
        })
    }).collect();
    for (i, l) in lines.iter().enumerate() {
        if covered[i] && !secret[i] {
            out.push("[REDACTED]".into());
            continue;
        }
        if secret[i] {
            hidden += 1;
            // OCR can split one visual line into pieces and report a box that's shorter than
            // the text, so cover from the line's start to the right edge of the image, and
            // grow up/down to any other piece on the same row.
            let (mut top, mut bottom) = (l.y, l.y + l.h);
            for o in &lines {
                let overlap = (o.y + o.h).min(l.y + l.h) - o.y.max(l.y);
                if overlap > 0.5 * o.h.min(l.h) && o.x + o.w > l.x {
                    top = top.min(o.y);
                    bottom = bottom.max(o.y + o.h);
                }
            }
            // Generous: Vision's boxes for digit-only text can sit tight or a little high,
            // which left the lower half of a card number visible.
            let pad = (l.h * 0.6).max(4.0);
            privacy::fill(
                img,
                (l.x - pad).max(0.0) as u32,
                (top - pad).max(0.0) as u32,
                width as u32,
                (bottom + pad) as u32,
                Rgba([0, 0, 0, 255]),
            );
        }
        out.push(if blocked[i] { "[REDACTED]".into() } else { det.scrub(&l.text) });
    }
    Ok((out, hidden))
}

pub fn encode(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut jpeg = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, quality);
    match img {
        DynamicImage::ImageLuma8(g) => g.write_with_encoder(enc),
        other => other.to_rgb8().write_with_encoder(enc),
    }
    .map_err(|e| format!("jpeg encode failed: {e}"))?;
    Ok(jpeg)
}

/// True when the thumbnails differ enough to count as a visible change.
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

/// Rectangles (fractions of the frame) where `after` differs from `before`: the parts
/// redaction blacked out. Coarse 8 px cells, merged into horizontal runs, then stacked.
pub fn hidden_areas(before: &RgbaImage, after: &RgbaImage) -> Vec<[f32; 4]> {
    const C: u32 = 8;
    let (w, h) = (after.width(), after.height());
    if before.dimensions() != (w, h) || w == 0 || h == 0 {
        return Vec::new();
    }
    let (cw, ch) = (w.div_ceil(C), h.div_ceil(C));
    let cell = |cx: u32, cy: u32| {
        let (x1, y1) = (((cx + 1) * C).min(w), ((cy + 1) * C).min(h));
        (cy * C..y1).step_by(2).any(|y| (cx * C..x1).step_by(2).any(|x| before.get_pixel(x, y) != after.get_pixel(x, y)))
    };
    // (x0, x1, y0, y1) in cells; a run continues a rect when the row above had the same span.
    let mut done: Vec<(u32, u32, u32, u32)> = Vec::new();
    let mut open: Vec<(u32, u32, u32, u32)> = Vec::new();
    for cy in 0..ch {
        let mut runs = Vec::new();
        let mut cx = 0;
        while cx < cw {
            if cell(cx, cy) {
                let s = cx;
                while cx < cw && cell(cx, cy) {
                    cx += 1;
                }
                runs.push((s, cx));
            } else {
                cx += 1;
            }
        }
        let mut next = Vec::new();
        for (a, b) in runs {
            if let Some(i) = open.iter().position(|r| r.0.abs_diff(a) <= 1 && r.1.abs_diff(b) <= 1) {
                let r = open.swap_remove(i);
                next.push((r.0.min(a), r.1.max(b), r.2, cy + 1));
            } else {
                next.push((a, b, cy, cy + 1));
            }
        }
        done.append(&mut open);
        open = next;
    }
    done.append(&mut open);
    done.sort_by_key(|r| std::cmp::Reverse((r.1 - r.0) * (r.3 - r.2)));
    done.truncate(40);
    let (fw, fh) = (w as f32, h as f32);
    done.into_iter()
        .map(|(x0, x1, y0, y1)| {
            let (x0, y0) = ((x0 * C) as f32, (y0 * C) as f32);
            let (x1, y1) = (((x1 * C).min(w)) as f32, ((y1 * C).min(h)) as f32);
            [x0 / fw, y0 / fh, (x1 - x0) / fw, (y1 - y0) / fh]
        })
        .collect()
}

#[cfg(test)]
mod hidden_tests {
    #[test]
    fn finds_blacked_out_bars() {
        let a = image::RgbaImage::from_pixel(200, 100, image::Rgba([250, 250, 250, 255]));
        let mut b = a.clone();
        crate::privacy::fill(&mut b, 20, 10, 200, 30, image::Rgba([0, 0, 0, 255]));
        crate::privacy::fill(&mut b, 0, 60, 50, 90, image::Rgba([0, 0, 0, 255]));
        let r = super::hidden_areas(&a, &b);
        assert_eq!(r.len(), 2, "{r:?}");
        assert!(super::hidden_areas(&a, &a).is_empty());
    }
}
