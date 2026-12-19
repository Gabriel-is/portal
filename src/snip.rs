//! ShareX-style region screenshots: freeze the screen under the cursor, drag a box, save and copy.

use crate::config::Config;
use crate::state::Shared;
use crate::{capture, ocr, privacy};
use eframe::egui::{self, Color32, ColorImage, CursorIcon, Pos2, Rect, Stroke, StrokeKind, Vec2};
use image::RgbaImage;
use std::path::{Path, PathBuf};

pub struct Snip {
    img: RgbaImage,
    tex: Option<egui::TextureHandle>,
    /// Monitor position and size in screen points.
    origin: Pos2,
    size: Vec2,
    /// Image pixels per point.
    scale: f32,
    copy_path: bool,
    start: Option<Pos2>,
    focused: bool,
    opened: std::time::Instant,
    /// Shift was held on release: save without redaction, for the user only.
    raw: bool,
}

pub enum Outcome {
    Cancel,
    /// Selected rectangle in screen points.
    Done(Rect),
}

impl Snip {
    /// Freeze the monitor under the mouse.
    pub fn begin(copy_path: bool) -> Result<Self, String> {
        let (cx, cy) = ocr::cursor_pos(1.0).unwrap_or((0.0, 0.0));
        let mon = xcap::Monitor::from_point(cx as i32, cy as i32).map_err(|e| e.to_string())?;
        let s = |e: xcap::XCapError| e.to_string();
        let img = mon.capture_image().map_err(|e| format!("screenshot failed: {e}"))?;
        // xcap reports macOS monitors in points and Windows monitors in pixels.
        let k = if cfg!(target_os = "macos") { 1.0 } else { mon.scale_factor().map_err(s)?.max(1.0) };
        let origin = Pos2::new(mon.x().map_err(s)? as f32 / k, mon.y().map_err(s)? as f32 / k);
        let size = Vec2::new(mon.width().map_err(s)? as f32 / k, mon.height().map_err(s)? as f32 / k);
        let scale = img.width() as f32 / size.x;
        Ok(Self { img, tex: None, origin, size, scale, copy_path, start: None, focused: false, opened: std::time::Instant::now(), raw: false })
    }

    /// No selection started within a minute: give up, even if the selector never got drawn.
    pub fn expired(&self) -> bool {
        self.start.is_none() && self.opened.elapsed() > std::time::Duration::from_secs(60)
    }

    /// Show the selector; returns when the user finishes or cancels.
    pub fn show(&mut self, ctx: &egui::Context, accent: Color32) -> Option<Outcome> {
        let mut out = None;
        // Never leave a frozen screen up: give up after a minute of no selection.
        if self.start.is_none() && self.opened.elapsed() > std::time::Duration::from_secs(60) {
            return Some(Outcome::Cancel);
        }
        let vb = egui::ViewportBuilder::default()
            .with_title("portal capture")
            .with_position(self.origin)
            .with_inner_size(self.size)
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("portal-snip"), vb, |ctx, _| {
            if !self.focused {
                activate_app();
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.focused = true;
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
            let tex = self.tex.get_or_insert_with(|| {
                let ci = ColorImage::from_rgba_unmultiplied([self.img.width() as usize, self.img.height() as usize], self.img.as_raw());
                ctx.load_texture("portal-snip", ci, egui::TextureOptions::LINEAR)
            });
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                let full = ui.max_rect();
                let p = ui.painter();
                p.image(tex.id(), full, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                let (hover, pressed, down, released, esc, right) = ui.ctx().input(|i| {
                    (i.pointer.hover_pos(), i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released(),
                     i.key_pressed(egui::Key::Escape), i.pointer.secondary_pressed())
                });
                if esc || right {
                    out = Some(Outcome::Cancel);
                }
                if pressed {
                    self.start = hover;
                }
                let sel = match (self.start, hover) {
                    (Some(a), Some(b)) if down || released => Some(Rect::from_two_pos(a, b)),
                    _ => None,
                };
                let dim = Color32::from_black_alpha(120);
                match sel {
                    Some(r) => {
                        for band in [
                            Rect::from_min_max(full.min, Pos2::new(full.max.x, r.min.y)),
                            Rect::from_min_max(Pos2::new(full.min.x, r.max.y), full.max),
                            Rect::from_min_max(Pos2::new(full.min.x, r.min.y), Pos2::new(r.min.x, r.max.y)),
                            Rect::from_min_max(Pos2::new(r.max.x, r.min.y), Pos2::new(full.max.x, r.max.y)),
                        ] {
                            p.rect_filled(band, 0.0, dim);
                        }
                        p.rect_stroke(r, 0.0, Stroke::new(1.5, accent), StrokeKind::Outside);
                        let label = format!("{} × {}", (r.width() * self.scale) as u32, (r.height() * self.scale) as u32);
                        let at = Pos2::new(r.min.x, (r.min.y - 26.0).max(full.min.y + 4.0));
                        let g = p.layout_no_wrap(label, egui::FontId::proportional(14.0), Color32::WHITE);
                        p.rect_filled(Rect::from_min_size(at, g.size()).expand(5.0), 6.0, Color32::from_black_alpha(170));
                        p.galley(at, g, Color32::WHITE);
                    }
                    None => {
                        p.rect_filled(full, 0.0, dim);
                        let hint = if self.copy_path { "Drag to capture · the file path goes on the clipboard · hold Shift when you let go to skip redaction · Esc cancels" } else { "Drag to capture · hold Shift when you let go to skip redaction · Esc or the shortcut again cancels" };
                        let g = p.layout_no_wrap(hint.into(), egui::FontId::proportional(16.0), Color32::WHITE);
                        let at = Pos2::new(full.center().x - g.size().x / 2.0, full.min.y + 60.0);
                        p.rect_filled(Rect::from_min_size(at, g.size()).expand(10.0), 12.0, Color32::from_black_alpha(170));
                        p.galley(at, g, Color32::WHITE);
                        if let Some(h) = hover {
                            p.line_segment([Pos2::new(full.min.x, h.y), Pos2::new(full.max.x, h.y)], Stroke::new(1.0, Color32::from_white_alpha(70)));
                            p.line_segment([Pos2::new(h.x, full.min.y), Pos2::new(h.x, full.max.y)], Stroke::new(1.0, Color32::from_white_alpha(70)));
                        }
                    }
                }
                if released {
                    self.raw = ui.ctx().input(|i| i.modifiers.shift);
                    out = Some(match sel {
                        Some(r) if r.width() >= 3.0 && r.height() >= 3.0 => Outcome::Done(r.translate(self.origin.to_vec2())),
                        _ => Outcome::Cancel,
                    });
                }
            });
        });
        out
    }

    /// Crop, filter, save, and put the image or its path on the clipboard. Returns a message for the user.
    pub fn finish(self, sel: Rect, shared: &Shared, ctx: &egui::Context) -> Result<String, String> {
        let cfg = shared.cfg();
        let local = sel.translate(-self.origin.to_vec2());
        let (x0, y0) = ((local.min.x * self.scale).max(0.0) as u32, (local.min.y * self.scale).max(0.0) as u32);
        let w = ((local.width() * self.scale) as u32).min(self.img.width().saturating_sub(x0)).max(1);
        let h = ((local.height() * self.scale) as u32).min(self.img.height().saturating_sub(y0)).max(1);
        let mut img = image::imageops::crop_imm(&self.img, x0, y0, w, h).to_image();
        let mut hidden = 0;
        if cfg.shots.redact && !self.raw {
            let unit = if cfg!(target_os = "macos") { 1.0 } else { self.scale };
            let wins = privacy::windows_checked(&cfg.privacy, unit).map_err(|e| format!("not saved: {e}, so blocked apps can't be hidden"))?;
            let m = privacy::Mapping { rx: sel.min.x, ry: sel.min.y, sx: self.scale, sy: self.scale, iw: w, ih: h };
            hidden += privacy::mask_blocked(&mut img, &wins, &m);
            let cols: Vec<_> = wins.iter().filter_map(|w| m.rect(w)).collect();
            match capture::redact_secrets(&mut img, &cfg, &shared.detector.read().unwrap(), &cols) {
                Ok(r) => hidden += r.lines,
                Err(e) if cfg.privacy.fail_closed => return Err(format!("not saved: {e} (redaction is on)")),
                Err(_) => {}
            }
        }
        if self.raw {
            // Deliberate override: kept out of recent_captures, next_input and annotate.
            let path = save_as(&img, &cfg, "_unredacted")?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let what = if self.copy_path {
                copy_path_text(ctx, &path.display().to_string());
                "path copied"
            } else {
                if !copy_image_file(&path) {
                ctx.copy_image(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw()));
            }
                "image copied"
            };
            return Ok(format!("UNREDACTED: saved {name} · {what} · not shared with agents"));
        }
        let path = save(&img, &cfg)?;
        shared.captures.lock().unwrap().push(path.clone());
        shared.push_input("screenshot", format!("{w}×{h} screenshot{}", if hidden > 0 { format!(", {hidden} area(s) hidden") } else { String::new() }), Some(path.display().to_string()));
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let what = if self.copy_path {
            copy_path_text(ctx, &path.display().to_string());
            "path copied"
        } else {
            if !copy_image_file(&path) {
                ctx.copy_image(ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw()));
            }
            "image copied"
        };
        let priv_note = if hidden > 0 { format!(" · {hidden} hidden") } else { String::new() };
        Ok(format!("Saved {name} · {what}{priv_note}"))
    }
}

/// Bring portal to the front so the overlay gets keys and the first click (macOS doesn't
/// focus windows of a background app).
fn activate_app() {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send};
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        if !app.is_null() {
            let _: () = msg_send![app, activateIgnoringOtherApps: true];
        }
    }
}

pub fn save(img: &RgbaImage, cfg: &Config) -> Result<PathBuf, String> {
    save_as(img, cfg, "")
}

/// Where deliberate unredacted screenshots go: a private subfolder (mode 700) that
/// portal never lists to agents and empties after a day.
pub fn private_dir(cfg: &Config) -> PathBuf {
    cfg.shots.dir().join("private")
}

pub fn save_as(img: &RgbaImage, cfg: &Config, suffix: &str) -> Result<PathBuf, String> {
    let private = suffix == "_unredacted";
    let dir = if private { private_dir(cfg) } else { cfg.shots.dir() };
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
    let ext = if cfg.shots.format == "jpg" { "jpg" } else { "png" };
    let mut path = dir.join(format!("portal_{stamp}{suffix}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("portal_{stamp}{suffix}_{n}.{ext}"));
        n += 1;
    }
    let res = if ext == "jpg" { image::DynamicImage::ImageRgba8(img.clone()).to_rgb8().save(&path) } else { img.save(&path) };
    res.map_err(|e| format!("can't save {}: {e}", path.display()))?;
    Ok(path)
}

/// Delete portal's own captures older than `days` (only files named portal_*).
pub fn sweep(dir: &Path, days: u32) -> usize {
    if days == 0 {
        return 0;
    }
    let max_age = std::time::Duration::from_secs(days as u64 * 86_400);
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    let mut n = 0;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let ours = name.starts_with("portal_") && (name.ends_with(".png") || name.ends_with(".jpg"));
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a > max_age);
        if ours && old && std::fs::remove_file(e.path()).is_ok() {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    #[test]
    fn sweep_only_touches_old_portal_files() {
        let dir = std::env::temp_dir().join(format!("portal-sweep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 86_400);
        for name in ["portal_old.png", "mine_old.png", "portal_new.png"] {
            let f = std::fs::File::create(dir.join(name)).unwrap();
            if name.ends_with("old.png") {
                f.set_modified(old).unwrap();
            }
        }
        assert_eq!(super::sweep(&dir, 0), 0);
        assert_eq!(super::sweep(&dir, 2), 1);
        assert!(!dir.join("portal_old.png").exists());
        assert!(dir.join("mine_old.png").exists() && dir.join("portal_new.png").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// Put text on the clipboard. On macOS write the general pasteboard directly: egui's copy
/// can be lost when the screenshot overlay closes in the same frame.
pub(crate) fn copy_path_text(ctx: &egui::Context, text: &str) {
    #[cfg(target_os = "macos")]
    {
        use std::io::Write;
        if let Ok(mut child) = std::process::Command::new("/usr/bin/pbcopy").stdin(std::process::Stdio::piped()).spawn() {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if child.wait().is_ok_and(|s| s.success()) {
                return;
            }
        }
    }
    ctx.copy_text(text.to_string());
}

/// Copy a saved PNG/JPG to the macOS pasteboard as an image. False if that didn't work.
fn copy_image_file(path: &std::path::Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        let class = if path.extension().is_some_and(|e| e == "jpg") { "JPEG picture" } else { "«class PNGf»" };
        let p = path.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!("set the clipboard to (read (POSIX file \"{p}\") as {class})");
        return std::process::Command::new("/usr/bin/osascript").args(["-e", &script]).output().is_ok_and(|o| o.status.success());
    }
    #[allow(unreachable_code)]
    {
        let _ = path;
        false
    }
}
