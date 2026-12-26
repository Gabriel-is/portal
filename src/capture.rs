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

/// Watch the mouse so the frame's edges and title bar (or pill) take clicks while the inside
/// passes them through.
fn hover(shared: Arc<Shared>) {
    loop {
        std::thread::sleep(Duration::from_millis(33));
        let ppp = shared.region.lock().unwrap().map(|r| r.ppp).unwrap_or(1.0);
        let Some((x, y, w, h)) = *shared.window_rect.lock().unwrap() else { continue };
        let bar = *shared.bar_rect.lock().unwrap();
        let over = ocr::cursor_pos(ppp).is_some_and(|(cx, cy)| {
            let inside = cx >= x && cx < x + w && cy >= y && cy < y + h;
            let edge = cx < x + EDGE || cx >= x + w - EDGE || cy < y + EDGE / 2.0 || cy >= y + h - EDGE;
            let on_bar = bar.is_some_and(|(bx, by, bw, bh)| cx >= bx && cx < bx + bw && cy >= by && cy < by + bh);
            inside && (edge || on_bar)
        });
        if shared.over_chrome.swap(over, Ordering::Relaxed) != over {
            shared.repaint();
        }
    }
}

/// Whether Screen Recording is allowed, without prompting.
pub fn has_screen_access() -> bool {
    #[cfg(feature = "e2e")]
    if std::env::var_os("PORTAL_E2E_SCREEN").is_some() {
        return true;
    }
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
    #[cfg(feature = "e2e")]
    if std::env::var_os("PORTAL_E2E_SCREEN").is_some() {
        return true;
    }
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
    let mut smart = Smart::default();
    loop {
        if last_sweep.is_none_or(|t| t.elapsed() > Duration::from_secs(3600)) {
            let c = shared.cfg();
            let n = crate::snip::sweep(&c.shots.dir(), c.shots.expire_days) + crate::snip::sweep(&crate::snip::private_dir(&c), 1) + crate::sentlog::sweep(&c);
            if n > 0 {
                eprintln!("portal: removed {n} expired capture(s)");
            }
            last_sweep = Some(Instant::now());
        }
        let tick = Instant::now();
        let cfg = shared.cfg();
        let region = *shared.region.lock().unwrap();
        let continuous = cfg.capture.mode == "continuous";
        if shared.is_watching() {
            if !screen_access() {
                set_error(&shared, "Screen Recording is off for portal, so frames come back blank. Turn it on in System Settings › Privacy & Security › Screen & System Audio Recording, then quit and reopen portal.".into());
            } else {
                let (shot, others) = if continuous {
                    let agent = shared.want_frame.swap(false, Ordering::Relaxed);
                    (Some((if agent { "agent" } else { "tick" }, None)), true)
                } else {
                    smart.step(&shared, &cfg, region)
                };
                if let (Some((trigger, min_change)), Some(region)) = (shot, region) {
                    smart.last_try = Some(Instant::now());
                    match grab(region).and_then(|img| process(&shared, region, img, None, trigger, min_change)) {
                        Ok(stored) => {
                            *shared.last_error.lock().unwrap() = None;
                            if stored {
                                smart.last_capture = Some(Instant::now());
                            }
                        }
                        Err(e) => set_error(&shared, e),
                    }
                }
                if others {
                    watch_windows(&shared, &cfg);
                    crate::rex::watch(&shared, &cfg);
                }
            }
            let idle = !continuous && smart.idle();
            if shared.idle.swap(idle, Ordering::Relaxed) != idle {
                shared.repaint();
            }
        } else {
            smart = Smart::default();
        }
        prune(&shared, cfg.capture.keep_seconds, cfg.capture.max_frames);
        expire_overlay(&shared);
        let interval = if continuous { Duration::from_secs_f32(1.0 / cfg.capture.fps.max(0.2)) } else { Duration::from_millis(100) };
        std::thread::sleep(interval.saturating_sub(tick.elapsed()));
    }
}

/// Smart watching ("activity" and "click" modes): a cheap check every 100 ms of what the user
/// did, a frame when something happens in the frame, and about one change check a second
/// otherwise. A burst (typing, scrolling) keeps its first frame, one every 2 s while it
/// lasts, and the settled frame after it.
#[derive(Default)]
struct Smart {
    /// Last input in the frame, and the kinds seen in the current burst.
    last_act: Option<Instant>,
    burst: Vec<&'static str>,
    last_capture: Option<Instant>,
    /// Last time a frame was grabbed, kept or not (paces captures during a burst).
    last_try: Option<Instant>,
    last_check: Option<Instant>,
    /// A click to capture once its result is on screen (click mode).
    click_due: Option<Instant>,
    /// The focused app last seen in the frame, for app_switch.
    app: Option<String>,
    /// The window list for activity checks only (which window is focused). Listing windows
    /// costs about 20 ms, and typing would otherwise ask every 100 ms. Never used for the
    /// privacy blackout, which always lists windows fresh.
    wins: Option<(Instant, Vec<privacy::Win>)>,
}

/// How long the activity checks may reuse a window list.
const WINS_FOR: Duration = Duration::from_millis(300);

impl Smart {
    fn windows(&mut self, cfg: &crate::config::Config, u: f32) -> &[privacy::Win] {
        if self.wins.as_ref().is_none_or(|(t, _)| t.elapsed() >= WINS_FOR) {
            self.wins = Some((Instant::now(), privacy::windows(&cfg.privacy, u)));
        }
        &self.wins.as_ref().unwrap().1
    }

    fn idle(&self) -> bool {
        let quiet = |t: Option<Instant>| t.is_none_or(|t| t.elapsed() > Duration::from_secs(2));
        quiet(self.last_act) && quiet(self.last_capture)
    }

    /// What to capture this tick, if anything: (trigger, minimum share of the frame that must
    /// change). Also says whether to read watched windows and Rex panes this tick.
    fn step(&mut self, shared: &Shared, cfg: &crate::config::Config, region: Option<Region>) -> (Option<(&'static str, Option<f32>)>, bool) {
        let c = &cfg.capture;
        let on = |t: &str| c.triggers.iter().any(|x| x == t);
        let now = Instant::now();
        let settle = Duration::from_millis(c.settle_ms as u64);
        let agent = shared.want_frame.swap(false, Ordering::Relaxed);
        let second = self.last_check.is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
        if second {
            self.last_check = Some(now);
        }

        // Input inside the frame. Clicks and scrolls count where the pointer is; typing counts
        // when the pointer is in the frame or the focused window is.
        let mut kinds: Vec<&'static str> = vec![];
        if let Some(r) = region {
            let seen: Vec<&'static str> = crate::activity::recent(0.15)
                .into_iter()
                .filter(|k| match *k {
                    "input" => on("click") || on("typing") || on("scroll"),
                    k => on(k),
                })
                .collect();
            if !seen.is_empty() {
                let inside = ocr::cursor_pos(r.ppp).is_some_and(|(x, y)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);
                let mut focused_in: Option<bool> = None;
                for k in seen {
                    if inside {
                        kinds.push(k);
                    } else if k == "typing" {
                        let f = *focused_in.get_or_insert_with(|| {
                            let wins = self.windows(cfg, unit(&r));
                            let m = Mapping { rx: r.x, ry: r.y, sx: 1.0, sy: 1.0, iw: r.w as u32, ih: r.h as u32 };
                            privacy::visible(wins, &m).into_iter().any(|(i, _)| wins[i].focused)
                        });
                        if f {
                            kinds.push(k);
                        }
                    }
                }
            }
        }

        if c.mode == "click" {
            if kinds.iter().any(|k| *k == "click" || *k == "input") && self.click_due.is_none() {
                // A beat after the click, so its result is on screen.
                self.click_due = Some(now + Duration::from_millis(350));
                self.last_act = Some(now);
            }
            if self.click_due.is_some_and(|t| now >= t) {
                self.click_due = None;
                return (Some(("click", None)), true);
            }
            return (agent.then_some(("agent", None)), second);
        }

        if let Some(k) = kinds.first().copied() {
            let fresh = self.last_act.is_none_or(|t| t.elapsed() > settle);
            for k in &kinds {
                if !self.burst.contains(k) {
                    self.burst.push(k);
                }
            }
            self.last_act = Some(now);
            if fresh || self.last_try.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
                return (Some((k, None)), fresh);
            }
            return (agent.then_some(("agent", None)), false);
        }
        if !self.burst.is_empty() && self.last_act.is_some_and(|t| t.elapsed() >= settle) {
            let what = std::mem::take(&mut self.burst).join(", ");
            shared.push_input("activity", format!("{what} in the frame"), None);
            return (Some(("settled", None)), true);
        }
        if agent {
            return (Some(("agent", None)), true);
        }
        if !second {
            return (None, false);
        }
        if on("app_switch") {
            if let Some(r) = region {
                let wins = self.windows(cfg, unit(&r));
                let m = Mapping { rx: r.x, ry: r.y, sx: 1.0, sy: 1.0, iw: r.w as u32, ih: r.h as u32 };
                let app = privacy::visible(wins, &m).into_iter().map(|(i, _)| &wins[i]).find(|w| w.focused).map(|w| if w.blocked { "(hidden)".to_string() } else { w.app.clone() });
                if app.is_some() && app != self.app {
                    let first = self.app.is_none();
                    self.app = app.clone();
                    if !first {
                        shared.push_input("app_switch", format!("{} came to the front in the frame", app.unwrap_or_default()), None);
                        return (Some(("app_switch", None)), true);
                    }
                }
            }
        }
        (on("motion").then_some(("motion", Some(c.motion_threshold))), true)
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
        static SLOT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let w2 = w.clone();
        match with_deadline(&SLOT, move || w2.capture_image().map_err(|e| e.to_string())) {
            Ok(img) if img.width() > 1 && img.height() > 1 => {
                if let Err(e) = process(shared, region, img, Some(t), "window", None) {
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

/// How long one OS capture call may take before portal calls it stuck.
const CAPTURE_DEADLINE: Duration = Duration::from_secs(4);

/// Runs one OS capture call on its own thread with a deadline. A macOS capture call once
/// hung for good inside SLWindowListCreateImage, which froze the whole capture loop with
/// no sign of it. Now the loop carries on and says so; while a call is still stuck, new
/// ones are skipped instead of piling up threads. `slot` is per call site.
fn with_deadline<T: Send + 'static>(slot: &'static std::sync::atomic::AtomicBool, f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    const STUCK: &str = "Screen capture is stuck inside a macOS call. portal keeps trying; if this stays, quit and reopen portal.";
    if slot.swap(true, Ordering::AcqRel) {
        return Err(STUCK.into());
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("capture-call".into()).spawn(move || {
        let r = f();
        slot.store(false, Ordering::Release);
        let _ = tx.send(r);
    });
    if let Err(e) = spawned {
        slot.store(false, Ordering::Release);
        return Err(format!("couldn't start a capture: {e}"));
    }
    rx.recv_timeout(CAPTURE_DEADLINE).unwrap_or_else(|_| Err(STUCK.into()))
}

fn grab(r: Region) -> Result<RgbaImage, String> {
    static SLOT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    with_deadline(&SLOT, move || grab_now(r))
}

fn grab_now(r: Region) -> Result<RgbaImage, String> {
    #[cfg(feature = "e2e")]
    if let Some(img) = crate::e2e::screen() {
        return img;
    }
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

/// Filter and store one capture. `min_change` (a share of the frame) is for idle motion
/// checks; otherwise any visible change counts. Ok(true) when a frame was kept.
fn process(shared: &Shared, region: Region, mut img: RgbaImage, target: Option<&Target>, trigger: &'static str, min_change: Option<f32>) -> Result<bool, String> {
    let cfg = shared.cfg();
    let sig = signature(&img);
    let source = target.map(|t| t.label.clone());
    if let Some(last) = shared.frames.lock().unwrap().iter().rev().find(|f| f.source == source) {
        let keep = match min_change {
            Some(share) => changed_share(&last.sig, &sig) >= share,
            None => changed(&last.sig, &sig),
        };
        if !keep {
            return Ok(false);
        }
    }
    if target.is_none() && flat(&sig) {
        // Never send a blank picture; say why instead.
        return Err("Nothing to see: the frame is one flat colour (an empty area, a locked or sleeping screen, or Screen Recording turned off)".into());
    }

    let original = img.clone();
    // 1. Black out blocked apps. Without a window list a blocked app can't be found, so
    // send nothing rather than a frame that might show one.
    let wins = privacy::windows_checked(&cfg.privacy, unit(&region)).map_err(|e| format!("Not sent: {e}, so blocked apps can't be hidden"))?;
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

    // What was hidden and why, for the overlay and the agent's privacy note.
    let mut areas: Vec<([f32; 4], &'static str)> = if target.is_none() && hidden_windows > 0 {
        hidden_areas(&original, &img).into_iter().map(|r| (r, "blocked-app")).collect()
    } else {
        vec![]
    };

    // 2. Find text on screen and black out anything that looks like a secret.
    let cols: Vec<(u32, u32, u32, u32)> = if target.is_some() { vec![] } else { wins.iter().filter_map(|w| m.rect(w)).collect() };
    let (text, hidden_secrets) = if cfg.privacy.redact_secrets {
        match redact_secrets(&mut img, &cfg, &shared.detector.read().unwrap(), &cols) {
            Ok(r) => {
                let (fw, fh) = (img.width() as f32, img.height() as f32);
                areas.extend(r.areas.iter().map(|a| {
                    ([a.x0 as f32 / fw, a.y0 as f32 / fh, (a.x1 - a.x0) as f32 / fw, (a.y1 - a.y0) as f32 / fh], a.rule)
                }));
                (Some(r.text), r.lines)
            }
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
    let mut hidden_rules: Vec<(&'static str, usize)> = vec![];
    for (_, rule) in &areas {
        match hidden_rules.iter_mut().find(|(r, _)| r == rule) {
            Some(e) => e.1 += 1,
            None => hidden_rules.push((rule, 1)),
        }
    }

    if target.is_none() {
        *shared.hidden.lock().unwrap() = areas;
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
        hidden_rules,
        source,
        trigger,
    };
    let mut frames = shared.frames.lock().unwrap();
    frames.push_back(frame);
    shared.new_frame.notify_all();
    Ok(true)
}

/// What redaction did to a frame: the scrubbed text (reading order), how many lines were
/// secret, and each blacked-out area with the rule behind it.
pub struct Redacted {
    pub text: Vec<String>,
    pub lines: usize,
    pub areas: Vec<privacy::Hidden>,
}

/// OCR the image and black out anything that looks like a secret. `windows` are the visible
/// windows' rectangles in image pixels, front to back, so a bar stops at its own window's edge
/// instead of running over the window next to it.
pub fn redact_secrets(img: &mut RgbaImage, cfg: &crate::config::Config, det: &privacy::Detector, windows: &[(u32, u32, u32, u32)]) -> Result<Redacted, String> {
    let lines = ocr::recognize(img, cfg.privacy.ocr_level == "accurate")?;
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
    spread_blocked(&lines, &mut blocked, windows);
    let rule: Vec<Option<&'static str>> = lines
        .iter()
        .enumerate()
        .map(|(i, l)| if blocked[i] { Some("title-word") } else { det.rule(&l.text).or(unsure(l).then_some("low-confidence")) })
        .collect();
    let same_row = |a: &ocr::Line, b: &ocr::Line| (a.y + a.h).min(b.y + b.h) - a.y.max(b.y) > 0.5 * a.h.min(b.h);
    // Where a bar on this line may end: the edge of the window it's in, or the start of the
    // next text column (a big gap on the same row), whichever comes first. OCR boxes can be
    // shorter than the text, so without a column break the bar runs to the window's edge.
    let right_limit = |i: usize| -> f32 {
        let l = &lines[i];
        let (px, py) = (l.x + 1.0, l.y + l.h / 2.0);
        let mut limit = windows
            .iter()
            .find(|r| px >= r.0 as f32 && px < r.2 as f32 && py >= r.1 as f32 && py < r.3 as f32)
            .map(|r| r.2 as f32)
            .unwrap_or(width);
        let mut row: Vec<&ocr::Line> = lines.iter().filter(|o| o.x >= l.x + l.w - 1.0 && same_row(o, l)).collect();
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        let mut end = l.x + l.w;
        for o in row {
            if o.x - end > 4.0 * l.h.max(o.h) {
                limit = limit.min(o.x - 2.0);
                break;
            }
            end = end.max(o.x + o.w);
        }
        limit
    };
    let mut areas: Vec<privacy::Hidden> = vec![];
    for (i, l) in lines.iter().enumerate() {
        let Some(why) = rule[i] else { continue };
        // OCR can split one visual line into pieces: grow up/down to any other piece on the row.
        let (mut top, mut bottom) = (l.y, l.y + l.h);
        for o in &lines {
            if same_row(o, l) && o.x + o.w > l.x {
                top = top.min(o.y);
                bottom = bottom.max(o.y + o.h);
            }
        }
        // Generous: Vision's boxes for digit-only text can sit tight or a little high,
        // which left the lower half of a card number visible.
        let pad = (l.h * 0.6).max(4.0);
        let limit = right_limit(i);
        // Where OCR is sure and knows each word's box, hide just the secret words (and any
        // number-ish words right after them, in case the key was split). Otherwise hide from
        // the line's start to the column or window edge.
        let tight = matches!(why, "pattern" | "card" | "entropy" | "mixed-token") && l.conf >= 0.95 && !l.words.is_empty();
        let span = tight.then(|| {
            let spans = det.spans(&l.text);
            let chars: Vec<char> = l.text.chars().collect();
            let mut sel: Option<(usize, usize)> = None;
            for (k, w) in l.words.iter().enumerate() {
                if spans.iter().any(|&(a, b)| a < w.end && b > w.start) {
                    sel = Some(sel.map_or((k, k), |(a, _)| (a, k)));
                }
            }
            let (a, mut b) = sel?;
            while let Some(next) = l.words.get(b + 1) {
                let word: String = chars[next.start..next.end].iter().collect();
                if word.chars().any(|c| c.is_ascii_digit()) || word.chars().count() >= 12 {
                    b += 1;
                } else {
                    break;
                }
            }
            Some((l.words[a].x0 - pad, (l.words[b].x1 + pad).min(limit)))
        }).flatten();
        let (x0, x1) = span.unwrap_or((l.x - pad, limit));
        let area = privacy::Hidden {
            x0: x0.max(0.0) as u32,
            y0: (top - pad).max(0.0) as u32,
            x1: (x1.min(width) as u32).max(x0.max(0.0) as u32 + 1),
            y1: ((bottom + pad) as u32).min(img.height()),
            rule: why,
        };
        privacy::fill(img, area.x0, area.y0, area.x1, area.y1, Rgba([0, 0, 0, 255]));
        areas.push(area);
    }
    // Text output matches the image: a line that sits under a bar is [REDACTED] too.
    let mut text = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        let under = areas.iter().any(|a| {
            let (ax0, ax1, ay0, ay1) = (a.x0 as f32, a.x1 as f32, a.y0 as f32, a.y1 as f32);
            let ov = (l.y + l.h).min(ay1) - l.y.max(ay0);
            ov > 0.5 * l.h && l.x < ax1 && l.x + l.w > ax0
        });
        text.push(match rule[i] {
            Some("title-word") => "[REDACTED]".to_string(),
            Some(_) => det.scrub(&l.text),
            None if under => "[REDACTED]".to_string(),
            None => det.scrub(&l.text),
        });
    }
    let n = rule.iter().filter(|r| r.is_some()).count();
    Ok(Redacted { text, lines: n, areas })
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

/// Share of the thumbnail's cells that visibly changed (0–1).
fn changed_share(a: &[u8], b: &[u8]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 1.0;
    }
    a.iter().zip(b).filter(|(x, y)| x.abs_diff(**y) > 12).count() as f32 / a.len() as f32
}

/// One flat colour: nothing worth sending.
fn flat(sig: &[u8]) -> bool {
    let (lo, hi) = sig.iter().fold((255u8, 0u8), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    !sig.is_empty() && hi.saturating_sub(lo) <= 1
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

/// A blocked heading (e.g. a work account name) also hides the list under it: lines in the same
/// column that follow without a big gap. Errs on the side of hiding, but stays in the heading's
/// own column and window: a blocked sidebar row must not black out the pane beside it.
fn spread_blocked(lines: &[ocr::Line], blocked: &mut [bool], windows: &[(u32, u32, u32, u32)]) {
    let window_of = |l: &ocr::Line| {
        let (px, py) = (l.x + 1.0, l.y + l.h / 2.0);
        windows.iter().position(|r| px >= r.0 as f32 && px < r.2 as f32 && py >= r.1 as f32 && py < r.3 as f32)
    };
    // A hidden row can head a list of its own (a sub-list chained under it), as before.
    let mut heads: Vec<usize> = (0..lines.len()).filter(|&i| blocked[i]).collect();
    while let Some(i) = heads.pop() {
        let head = &lines[i];
        let win = window_of(head);
        // Children start at the heading's left edge or indented a little under it. OCR can
        // merge a heading with text across a narrow gap, so the heading's width says nothing.
        // At least 3 line heights in, as the old rule allowed, even under a short heading.
        let (lo, hi) = (head.x - 3.0 * head.h, head.x + (3.0 * head.h).max((6.0 * head.h).min(head.w)));
        let mut last = head.y + head.h;
        let mut below: Vec<usize> = (0..lines.len()).filter(|&j| lines[j].y > head.y + head.h * 0.5).collect();
        below.sort_by(|&a, &b| lines[a].y.total_cmp(&lines[b].y));
        for j in below {
            let l = &lines[j];
            if l.x < lo || l.x > hi || window_of(l) != win {
                continue;
            }
            if l.y - last > 2.2 * head.h.max(l.h) {
                break;
            }
            if !blocked[j] {
                blocked[j] = true;
                heads.push(j);
            }
            last = last.max(l.y + l.h);
        }
    }
}

#[cfg(test)]
mod spread_tests {
    use super::*;

    fn line(text: &str, x: f32, y: f32, w: f32) -> ocr::Line {
        ocr::Line { text: text.into(), x, y, w, h: 12.0, conf: 1.0, words: vec![] }
    }

    #[test]
    fn a_blocked_heading_hides_its_list_but_not_the_pane_beside_it() {
        // Sidebar (x 0-180) with a blocked heading and three rows under it; a terminal pane
        // (x 190-1100) beside it with lines on the same rows. 2026-12-17: 32 Rex lines went black.
        let mut lines = vec![line("work mini", 10.0, 100.0, 70.0)];
        for k in 0..3 {
            lines.push(line("session", 22.0, 120.0 + 20.0 * k as f32, 90.0));
        }
        for k in 0..6 {
            lines.push(line("terminal output", 210.0, 100.0 + 20.0 * k as f32, 600.0));
        }
        lines.push(line("far below", 10.0, 400.0, 60.0));
        let windows = [(0, 0, 180, 900), (190, 0, 1100, 900)];
        let mut blocked: Vec<bool> = lines.iter().map(|l| l.text == "work mini").collect();
        spread_blocked(&lines, &mut blocked, &windows);
        assert_eq!(&blocked[..4], &[true; 4], "heading and its rows are hidden");
        assert!(blocked[4..10].iter().all(|b| !b), "the terminal pane is untouched");
        assert!(!blocked[10], "a big gap ends the list");
    }

    #[test]
    fn a_heading_merged_with_text_across_the_gap_still_stays_in_its_column() {
        // With no window list, OCR read the heading and the terminal row as one wide line.
        let mut lines = vec![line("work mini   terminal text", 10.0, 100.0, 900.0)];
        lines.push(line("session", 22.0, 120.0, 90.0));
        lines.push(line("terminal output", 210.0, 120.0, 600.0));
        let mut blocked = vec![true, false, false];
        spread_blocked(&lines, &mut blocked, &[]);
        assert_eq!(blocked, vec![true, true, false]);
    }

    #[test]
    fn a_line_in_the_column_but_in_another_window_stays_visible() {
        // A window overlapping the sidebar's column (a dialog, a pane): same x, different window.
        let lines = vec![line("work mini", 10.0, 100.0, 70.0), line("session", 22.0, 120.0, 60.0), line("dialog text", 30.0, 140.0, 80.0)];
        let windows = [(0, 135, 400, 300), (0, 0, 180, 900)];
        let mut blocked = vec![true, false, false];
        spread_blocked(&lines, &mut blocked, &windows);
        assert_eq!(blocked, vec![true, true, false]);
    }

    #[test]
    fn a_short_heading_still_hides_rows_indented_under_it() {
        // "Gabe" is narrower than 3 line heights; its rows are indented past its width.
        let lines = vec![line("Gabe", 10.0, 100.0, 30.0), line("chat one", 40.0, 120.0, 80.0), line("chat two", 40.0, 140.0, 80.0)];
        let mut blocked = vec![true, false, false];
        spread_blocked(&lines, &mut blocked, &[]);
        assert_eq!(blocked, vec![true, true, true]);
    }

    #[test]
    fn a_hidden_row_hides_the_sub_list_under_it() {
        // Heading at x 10, a row at 22, its sub-list at 100: beyond the heading's reach,
        // within the row's.
        let lines = vec![line("work mini", 10.0, 100.0, 70.0), line("project", 22.0, 120.0, 60.0), line("deep item", 70.0, 140.0, 80.0), line("deeper", 100.0, 160.0, 80.0)];
        let mut blocked = vec![true, false, false, false];
        spread_blocked(&lines, &mut blocked, &[]);
        assert_eq!(blocked, vec![true, true, true, true]);
    }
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

#[cfg(test)]
mod smart_tests {
    use super::*;

    #[test]
    fn activity_checks_reuse_the_window_list_briefly() {
        let cfg = crate::config::Config::default();
        let mut s = Smart::default();
        let _ = s.windows(&cfg, 1.0);
        let t1 = s.wins.as_ref().unwrap().0;
        let _ = s.windows(&cfg, 1.0);
        assert_eq!(s.wins.as_ref().unwrap().0, t1, "reused within {WINS_FOR:?}");
        std::thread::sleep(WINS_FOR + Duration::from_millis(20));
        let _ = s.windows(&cfg, 1.0);
        assert!(s.wins.as_ref().unwrap().0 > t1, "listed again after {WINS_FOR:?}");
    }
}

#[cfg(test)]
mod deadline_tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn a_stuck_capture_doesnt_freeze_the_loop() {
        static SLOT: AtomicBool = AtomicBool::new(false);
        assert_eq!(with_deadline(&SLOT, || Ok(7)), Ok(7));
        let t = Instant::now();
        // A call that never returns in time: the caller gets an error after the deadline...
        let r = with_deadline(&SLOT, || {
            std::thread::sleep(CAPTURE_DEADLINE + Duration::from_secs(2));
            Ok(1)
        });
        assert!(r.unwrap_err().contains("stuck"));
        assert!(t.elapsed() < CAPTURE_DEADLINE + Duration::from_secs(1));
        // ...and while it's still stuck, the next call is skipped at once, not queued.
        let t = Instant::now();
        assert!(with_deadline(&SLOT, || Ok(2)).unwrap_err().contains("stuck"));
        assert!(t.elapsed() < Duration::from_millis(100));
        // Once the stuck call returns, capture works again.
        std::thread::sleep(Duration::from_secs(3));
        assert_eq!(with_deadline(&SLOT, || Ok(3)), Ok(3));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod redact_tests {
    use super::*;
    use ab_glyph::{FontRef, PxScale};

    /// Share of dark pixels in a band, so a test can tell a black bar from a line of text.
    fn dark(img: &RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32) -> f32 {
        let mut n = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                n += (img.get_pixel(x, y)[0] < 40) as u32;
            }
        }
        n as f32 / ((x1 - x0) * (y1 - y0)) as f32
    }

    #[test]
    fn secrets_are_blacked_out_and_the_rest_stays_readable() {
        let defs = eframe::egui::FontDefinitions::default();
        let bytes = (*defs.font_data["Hack"].font).as_ref().to_vec();
        let font = FontRef::try_from_slice(&bytes).unwrap();
        let mut img = RgbaImage::from_pixel(1400, 400, image::Rgba([250, 250, 250, 255]));
        let mut put = |x: i32, y: i32, t: &str| imageproc::drawing::draw_text_mut(&mut img, image::Rgba([20, 20, 20, 255]), x, y, PxScale::from(22.0), &font, t);
        // A sidebar (x < 300) with a blocked heading and its list; a pane beside it.
        put(20, 40, "work mini");
        put(20, 75, "acme-billing");
        put(20, 110, "deploy-tools");
        put(340, 40, concat!("STRIPE_KEY=sk", "\x5flive_51HxFakeFakeFake0123456789"));
        put(340, 110, "a normal sentence that should stay readable");
        put(340, 180, "the pane beside the sidebar keeps its text");
        let mut cfg = crate::config::Config::default();
        cfg.privacy.blocked_title_words.push("work mini".into());
        let det = privacy::Detector::new(&cfg.privacy);
        let r = redact_secrets(&mut img, &cfg, &det, &[(0, 0, 300, 400), (320, 0, 1400, 400)]).expect("ocr");
        assert!(r.lines >= 4, "hid {} lines: {:?}", r.lines, r.text);
        assert!(dark(&img, 30, 45, 200, 60) > 0.6, "blocked heading is a bar");
        assert!(dark(&img, 30, 115, 200, 130) > 0.6, "the list under it is hidden too");
        assert!(dark(&img, 350, 45, 900, 60) > 0.6, "the fake key is a bar");
        assert!(dark(&img, 350, 115, 900, 130) < 0.3, "a normal sentence stays readable");
        assert!(dark(&img, 350, 185, 900, 200) < 0.3, "the pane beside the sidebar is untouched");
    }
}
