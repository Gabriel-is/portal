//! Keeps things out of frames before they're stored: blocked apps' windows and anything that looks like a secret.

use crate::config::Privacy;
use image::{Rgba, RgbaImage};
use regex::Regex;

const BUILTIN: &[&str] = &[
    r"AKIA[0-9A-Z]{16}",
    r"ASIA[0-9A-Z]{16}",
    r"gh[pousr]_[A-Za-z0-9]{20,}",
    r"github_pat_[A-Za-z0-9_]{20,}",
    r"glpat-[A-Za-z0-9_\-]{20,}",
    r"xox[abposr]-[A-Za-z0-9\-]{10,}",
    r"sk-[A-Za-z0-9_\-]{20,}",
    r"(sk|rk|pk)_(live|test)_[A-Za-z0-9]{16,}",
    r"AIza[0-9A-Za-z_\-]{30,}",
    r"ya29\.[0-9A-Za-z_\-]{20,}",
    r"eyJ[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}\.[A-Za-z0-9_\-]{8,}",
    r"-----BEGIN [A-Z ]*PRIVATE KEY",
    r"npm_[A-Za-z0-9]{30,}",
    r"hf_[A-Za-z0-9]{30,}",
    r"SG\.[A-Za-z0-9_\-]{16,}\.[A-Za-z0-9_\-]{16,}",
    r"(?i)(AccountKey|SharedAccessKey|aws_secret_access_key)\s*[=:]\s*\S{8,}",
    r"[A-Za-z][A-Za-z0-9+.\-]*://[^\s:/@]+:[^\s@/]{3,}@",
    r"(?i)(password|passwd|pwd|passphrase|secret|token|api[_\- ]?key|access[_\- ]?key|private[_\- ]?key|client[_\- ]?secret|auth[_\- ]?token)[\x22']?\s*[:=]\s*\S{4,}",
    r"(?i)\bbearer\s+[A-Za-z0-9._~+/\-]{16,}",
];

const EMAIL: &str = r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}";

pub struct Detector {
    patterns: Vec<Regex>,
}

impl Detector {
    pub fn new(p: &Privacy) -> Self {
        let mut patterns: Vec<Regex> = BUILTIN.iter().map(|s| Regex::new(s).unwrap()).collect();
        patterns.extend(p.extra_secret_patterns.iter().filter_map(|s| Regex::new(s).ok()));
        if p.redact_emails {
            patterns.push(Regex::new(EMAIL).unwrap());
        }
        Self { patterns }
    }

    pub fn is_secret(&self, text: &str) -> bool {
        let text = &normalize(text);
        self.patterns.iter().any(|r| r.is_match(text)) || text.split(token_sep).any(high_entropy)
    }

    /// The text with every secret replaced by [REDACTED].
    pub fn scrub(&self, text: &str) -> String {
        let mut s = normalize(text);
        for r in &self.patterns {
            s = r.replace_all(&s, "[REDACTED]").into_owned();
        }
        let toks: Vec<String> = s.split(token_sep).filter(|t| high_entropy(t)).map(String::from).collect();
        for t in toks {
            s = s.replace(&t, "[REDACTED]");
        }
        s
    }
}

/// OCR sometimes reads Latin letters as Cyrillic or Greek look-alikes; fold them back so patterns match.
fn normalize(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'А' | 'Α' => 'A', 'В' | 'Β' => 'B', 'С' | 'Ϲ' => 'C', 'Е' | 'Ε' => 'E', 'Н' | 'Η' => 'H', 'І' | 'Ι' => 'I',
            'Ј' => 'J', 'К' | 'Κ' => 'K', 'М' | 'Μ' => 'M', 'О' | 'Ο' => 'O', 'Р' | 'Ρ' => 'P', 'Ѕ' => 'S',
            'Т' | 'Τ' => 'T', 'Х' | 'Χ' => 'X', 'У' | 'Υ' => 'Y', 'Ζ' => 'Z',
            'а' => 'a', 'с' => 'c', 'е' => 'e', 'һ' => 'h', 'і' => 'i', 'ј' => 'j', 'о' | 'ο' => 'o', 'р' | 'ρ' => 'p',
            'ѕ' => 's', 'х' => 'x', 'у' => 'y', 'ν' => 'v',
            '‐' | '‑' | '‒' | '–' | '—' => '-',
            c => c,
        })
        .collect()
}

fn token_sep(c: char) -> bool {
    c.is_whitespace() || "\"'`,;:()[]{}<>|".contains(c)
}

/// Long random-looking strings: API keys and tokens without a known prefix.
fn high_entropy(t: &str) -> bool {
    if t.len() < 20 || !t.chars().all(|c| c.is_ascii_alphanumeric() || "_-+=/".contains(c)) {
        return false;
    }
    let has_digit = t.chars().any(|c| c.is_ascii_digit());
    let has_alpha = t.chars().any(|c| c.is_ascii_alphabetic());
    if !has_digit || !has_alpha {
        return false;
    }
    // Paths like a/b/c are not keys; a long single run might be.
    if t.split('/').all(|seg| seg.len() < 20) {
        return false;
    }
    // Git commit hashes and UUIDs are everywhere on developer screens.
    let hex = |s: &str| s.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
    if t.len() == 40 && hex(t) {
        return false;
    }
    if t.len() == 36 && t.split('-').map(str::len).eq([8, 4, 4, 4, 12]) && hex(&t.replace('-', "")) {
        return false;
    }
    let mut counts = [0u32; 128];
    for b in t.bytes() {
        counts[b as usize] += 1;
    }
    let n = t.len() as f32;
    let entropy: f32 = counts.iter().filter(|&&c| c > 0).map(|&c| {
        let p = c as f32 / n;
        -p * p.log2()
    }).sum();
    entropy >= 3.5
}

/// A window on screen, front to back, in screen points.
#[derive(Clone, Debug)]
pub struct Win {
    pub app: String,
    pub title: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub focused: bool,
    pub blocked: bool,
}

/// System surfaces that cover the screen but aren't what the user is looking at.
const SYSTEM_UI: &[&str] = &[
    "Dock", "Window Server", "WindowManager", "Control Center", "SystemUIServer", "Notification Center",
    "NotificationCenter", "Spotlight", "TextInputMenuAgent", "Wallpaper", "loginwindow", "Menubar", "Program Manager",
];

/// All on-screen windows except ours, front to back. `unit` converts xcap's units to points.
pub fn windows(p: &Privacy, unit: f32) -> Vec<Win> {
    let me = std::process::id();
    let Ok(all) = xcap::Window::all() else { return vec![] };
    all.into_iter()
        .filter(|w| w.pid().map(|p| p != me).unwrap_or(true) && !w.is_minimized().unwrap_or(false))
        .filter_map(|w| {
            let app = w.app_name().unwrap_or_default();
            let title = w.title().unwrap_or_default();
            let blocked = p.blocked_apps.iter().any(|b| !b.is_empty() && app.to_lowercase().contains(&b.to_lowercase()))
                || p.blocked_title_words.iter().any(|b| !b.is_empty() && title.to_lowercase().contains(&b.to_lowercase()));
            Some(Win {
                x: w.x().ok()? as f32 / unit,
                y: w.y().ok()? as f32 / unit,
                w: w.width().ok()? as f32 / unit,
                h: w.height().ok()? as f32 / unit,
                focused: w.is_focused().unwrap_or(false),
                app,
                title,
                blocked,
            })
        })
        .filter(|w| w.w > 1.0 && w.h > 1.0 && (w.blocked || !SYSTEM_UI.contains(&w.app.as_str())))
        .collect()
}

/// Region in screen points, mapped onto an image of size (iw, ih).
pub struct Mapping {
    pub rx: f32,
    pub ry: f32,
    pub sx: f32,
    pub sy: f32,
    pub iw: u32,
    pub ih: u32,
}

impl Mapping {
    /// A window's rectangle in image pixels, clipped to the image.
    fn rect(&self, w: &Win) -> Option<(u32, u32, u32, u32)> {
        let x0 = ((w.x - self.rx) * self.sx).floor().max(0.0) as u32;
        let y0 = ((w.y - self.ry) * self.sy).floor().max(0.0) as u32;
        let x1 = (((w.x + w.w - self.rx) * self.sx).ceil().max(0.0) as u32).min(self.iw);
        let y1 = (((w.y + w.h - self.ry) * self.sy).ceil().max(0.0) as u32).min(self.ih);
        (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
    }
}

/// Black out blocked windows, leaving visible any unblocked window in front of them.
/// Returns how many blocked windows touched the frame.
pub fn mask_blocked(img: &mut RgbaImage, wins: &[Win], m: &Mapping) -> usize {
    if !wins.iter().any(|w| w.blocked && m.rect(w).is_some()) {
        return 0;
    }
    let original = img.clone();
    let mut hits = 0;
    // Back to front, so a blocked window in front re-blacks what an unblocked one restored.
    for (i, b) in wins.iter().enumerate().rev() {
        if !b.blocked {
            continue;
        }
        let Some((x0, y0, x1, y1)) = m.rect(b) else { continue };
        hits += 1;
        fill(img, x0, y0, x1, y1, Rgba([0, 0, 0, 255]));
        for f in wins[..i].iter().filter(|f| !f.blocked) {
            let Some((fx0, fy0, fx1, fy1)) = m.rect(f) else { continue };
            let (ax, ay, bx, by) = (x0.max(fx0), y0.max(fy0), x1.min(fx1), y1.min(fy1));
            for y in ay..by {
                for x in ax..bx {
                    img.put_pixel(x, y, *original.get_pixel(x, y));
                }
            }
        }
    }
    hits
}

/// What fraction of the frame each visible window covers, front to back.
pub fn visible(wins: &[Win], m: &Mapping) -> Vec<(usize, f32)> {
    const GX: u32 = 48;
    const GY: u32 = 32;
    let mut counts = vec![0u32; wins.len()];
    for gy in 0..GY {
        for gx in 0..GX {
            let px = (gx as f32 + 0.5) * m.iw as f32 / GX as f32;
            let py = (gy as f32 + 0.5) * m.ih as f32 / GY as f32;
            let sx = m.rx + px / m.sx;
            let sy = m.ry + py / m.sy;
            if let Some(i) = wins.iter().position(|w| sx >= w.x && sx < w.x + w.w && sy >= w.y && sy < w.y + w.h) {
                counts[i] += 1;
            }
        }
    }
    let total = (GX * GY) as f32;
    counts.iter().enumerate().filter(|(_, c)| **c > 0).map(|(i, c)| (i, *c as f32 / total)).collect()
}

pub fn fill(img: &mut RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32, c: Rgba<u8>) {
    let (x1, y1) = (x1.min(img.width()), y1.min(img.height()));
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x, y, c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d() -> Detector {
        Detector::new(&Privacy::default())
    }

    #[test]
    fn finds_secrets() {
        for s in [
            "export OPENAI_API_KEY=sk-proj-abc123DEF456ghi789JKL012",
            "AK\x49AIOSFODNN7EXAMPLE",
            "token: gh\x70_16C7e42F292c6912E7710c838347Ae178B4a",
            "password = hunter2!!",
            "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
            "postgres://admin:s3cretpass@db.internal:5432/app",
            "-----BEGIN OPENSSH\x20PRIVATE KEY-----",
            "x9Kq2mLp7Vn4Rt8Zw3Yb6Hc1Jd5Fg0Qa",
            "export OPENAI_API_KEY=sk-proj-Хa81kLm29QpZv4Rt7Yw3Nc6Hb",
            "MY_SERVICE_TOKEN=abcd1234",
        ] {
            assert!(d().is_secret(s), "missed: {s}");
        }
    }

    #[test]
    fn leaves_normal_text() {
        for s in [
            "cargo build --release",
            "commit 4f2a9c1e8b7d6a5f4e3d2c1b0a9f8e7d6c5b4a3f",
            "id 550e8400-e29b-41d4-a716-446655440000",
            "/Users/someone/Library/Application Support/portal/config.json",
            "VNRequestTextRecognitionLevel",
            "The password field is below",
        ] {
            assert!(!d().is_secret(s), "false positive: {s}");
        }
    }

    #[test]
    fn scrubs() {
        assert_eq!(d().scrub("key AK\x49AIOSFODNN7EXAMPLE ok"), "key [REDACTED] ok");
    }
}
