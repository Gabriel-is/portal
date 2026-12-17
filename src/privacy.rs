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
    r"xox[abposr][.\-_ ]{0,2}[A-Za-z0-9\-]{10,}",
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

    #[cfg(test)]
    pub fn is_secret(&self, text: &str) -> bool {
        self.rule(text).is_some()
    }

    /// Which rule calls this text a secret: "pattern" (a known key format, a password=…
    /// assignment, your own patterns or emails), "card", "entropy" or "mixed-token".
    pub fn rule(&self, text: &str) -> Option<&'static str> {
        let text = &normalize(text);
        if self.patterns.iter().any(|r| r.is_match(text)) {
            return Some("pattern");
        }
        if card_number(text) {
            return Some("card");
        }
        for t in text.split(token_sep) {
            if high_entropy(t) {
                return Some("entropy");
            }
            if mixed_token(t) {
                return Some("mixed-token");
            }
        }
        None
    }

    /// Char ranges of `text` that are secret, for hiding just those words.
    pub fn spans(&self, text: &str) -> Vec<(usize, usize)> {
        // normalize maps char for char, so char positions line up with the original.
        let t = normalize(text);
        let ci = |b: usize| t[..b].chars().count();
        let mut out = vec![];
        for r in &self.patterns {
            out.extend(r.find_iter(&t).map(|m| (ci(m.start()), ci(m.end()))));
        }
        out.extend(card_re().find_iter(&t).filter(|m| card_number(m.as_str())).map(|m| (ci(m.start()), ci(m.end()))));
        let mut start = None;
        let chars: Vec<char> = t.chars().collect();
        for (i, &c) in chars.iter().chain(std::iter::once(&' ')).enumerate() {
            if token_sep(c) {
                if let Some(s0) = start.take() {
                    let tok: String = chars[s0..i].iter().collect();
                    if high_entropy(&tok) || mixed_token(&tok) {
                        out.push((s0, i));
                    }
                }
            } else if start.is_none() {
                start = Some(i);
            }
        }
        out
    }

    /// The text with every secret replaced by [REDACTED].
    pub fn scrub(&self, text: &str) -> String {
        let mut s = normalize(text);
        for r in &self.patterns {
            s = r.replace_all(&s, "[REDACTED]").into_owned();
        }
        let toks: Vec<String> = s.split(token_sep).filter(|t| high_entropy(t) || mixed_token(t)).map(String::from).collect();
        for t in toks {
            s = s.replace(&t, "[REDACTED]");
        }
        s = card_re().replace_all(&s, |c: &regex::Captures| if card_number(&c[0]) { "[REDACTED]".to_string() } else { c[0].to_string() }).into_owned();
        // Don't leave fragments of a secret next to the mark: take the whole word around it,
        // and everything after it on the line (the image bar runs to the edge too).
        let mut out = Vec::new();
        for w in s.split(' ') {
            if w.contains("[REDACTED]") {
                out.push("[REDACTED]");
                break;
            }
            out.push(w);
        }
        out.join(" ")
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
    let t = t.trim_matches(|c: char| c == '.' || c == '=');
    let n = t.chars().count();
    // OCR misreads a few characters as symbols (f → †); tolerate up to 1 in 10.
    let odd = t.chars().filter(|&c| !(c.is_alphanumeric() || "_-+=/.".contains(c))).count();
    if n < 20 || odd * 10 > n {
        return false;
    }
    // JWTs and dotted tokens: judge each part (domain names have short parts).
    if t.contains('.') {
        return t.split('.').any(high_entropy);
    }
    if t.contains('/') {
        // Absolute paths: only a long random run inside one segment counts; UUIDs and
        // hyphenated names (-Users-me-code) don't.
        if t.starts_with('/') || t.starts_with("~/") || t.contains("=/") {
            return t.split(['/', '=']).any(|seg| !is_uuid(seg) && seg.split('-').any(random_run));
        }
        // Relative paths like a/b/c are not keys; a long single run might be.
        if t.split('/').all(|seg| seg.chars().count() < 20) {
            return false;
        }
        // name-hash folders (portal-ef66df6d61010fad) are build output, not keys.
        if !t.contains('=') {
            return t.split('/').any(|seg| seg.split('-').any(random_run));
        }
    }
    // Git commit hashes and UUIDs are everywhere on developer screens.
    if t.len() == 40 && is_hex(t) || is_uuid(t) {
        return false;
    }
    // Hyphenated names made of short lowercase words (aarch64-unknown-linux-gnu) are not keys.
    let parts: Vec<&str> = t.split(['-', '_']).collect();
    if parts.len() >= 3 && parts.iter().all(|p| p.len() <= 10 && p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())) {
        return false;
    }
    random_run(t)
}

/// Err on the side of hiding: a 16+ character piece mixing upper case, lower case and
/// digits is treated as a key even when OCR garbled it too much for the entropy test.
fn mixed_token(t: &str) -> bool {
    t.split(['.', '/', '-', '_', ':', '=']).any(|p| {
        let n = p.chars().count();
        n >= 16
            && p.chars().filter(|c| c.is_ascii_digit()).count() >= 2
            && p.chars().any(|c| c.is_uppercase())
            && p.chars().any(|c| c.is_lowercase())
            && p.chars().filter(|c| !c.is_alphanumeric()).count() * 10 <= n
    })
}

fn is_hex(s: &str) -> bool {
    s.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.split('-').map(str::len).eq([8, 4, 4, 4, 12]) && is_hex(&s.replace('-', ""))
}

/// 20+ characters mixing letters and digits with high character entropy.
fn random_run(t: &str) -> bool {
    let n = t.chars().count();
    if n < 20 || !t.chars().any(|c| c.is_ascii_digit()) || !t.chars().any(|c| c.is_alphabetic()) {
        return false;
    }
    let mut counts = [0u32; 129];
    for c in t.chars() {
        counts[(c as usize).min(128)] += 1;
    }
    let entropy: f32 = counts.iter().filter(|&&c| c > 0).map(|&c| {
        let p = c as f32 / n as f32;
        -p * p.log2()
    }).sum();
    entropy >= 3.5
}

/// Card-number-shaped digit runs (13–19 digits, spaces or dashes allowed) that pass the Luhn check.
fn card_number(text: &str) -> bool {
    let re = card_re();
    let luhn = |d: &[u32]| (13..=19).contains(&d.len()) && d.iter().rev().enumerate().map(|(i, &x)| if i % 2 == 1 { let y = x * 2; if y > 9 { y - 9 } else { y } } else { x }).sum::<u32>() % 10 == 0;
    re.find_iter(text).any(|m| {
        // Try every run of whole digit groups: "5  4111 1111 1111 1111" has a line number in front.
        let groups: Vec<Vec<u32>> = m.as_str().split([' ', '-']).filter(|g| !g.is_empty()).map(|g| g.chars().filter_map(|c| c.to_digit(10)).collect()).collect();
        (0..groups.len()).any(|i| (i + 1..=groups.len()).any(|j| luhn(&groups[i..j].concat())))
    })
}

fn card_re() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b\d(?:[ \-]?\d){12,18}\b").unwrap())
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
    #[cfg(feature = "e2e")]
    if let Some(mut v) = crate::e2e::windows() {
        for w in &mut v {
            w.blocked = p.blocked_apps.iter().any(|b| !b.is_empty() && w.app.to_lowercase().contains(&b.to_lowercase()))
                || p.blocked_title_words.iter().any(|b| !b.is_empty() && w.title.to_lowercase().contains(&b.to_lowercase()));
        }
        return v;
    }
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
    pub fn rect(&self, w: &Win) -> Option<(u32, u32, u32, u32)> {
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

/// A part of a frame that was hidden, in image pixels, and the rule that hid it.
#[derive(Clone, Debug)]
pub struct Hidden {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
    pub rule: &'static str,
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
            "2  eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTY3ODkwIiwibmFtZSI6IkZha2UifQ.IByZP8dzGMOuCpOdpuDgTWcyjRMaGdErq9blvW3Umdm",
            "xox\x62.-0761234567890-1234567890123-N70MLCuwcx0S2YCVZYA7RHFP",
            "5  y8hc8fP8Z6s5axgX46X1fwVqV91wZKS+KBZ2tEGZVojяp3AyZ00MKLE5PeeyRF6i",
            "IByZP8dzGMOuCpOdpuDgTWcyjRMaGdErq9blvW3Umdm",
            "4111 1111 1111 1111 exp 12/29",
            "5  4111 1111 1111 1111 exp 12/29",
            "4 k9J†2LmQ8vRt4XyZ1aBcDeFgHiJkLmNoPqRsTuVwXyZ0+/12aB",
            "1 Um9V25.LDN5HUXJ2VHV205nSe EY7201N)C4U1BN",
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
            "S=/private/tmp/claude-501/-Users-someone-code/a397cd53-de9d-42fa-bc3c-fc92cc243311/scratchpad; R=$(python3 -c x)",
            "call 555 123 4567 or 1234 5678 9012",
            "docs.rs/eframe/latest/eframe/struct.NativeOptions.html",
            "cargo build --target x86_64-apple-darwin and aarch64-unknown-linux-gnu",
            "target/release/build/portal-ef66df6d61010fad/out",
            "ScreenCaptureKit VNRecognizeTextRequest CGPreflightScreenCaptureAccess",
        ] {
            assert!(!d().is_secret(s), "false positive: {s}");
        }
    }

    #[test]
    fn scrubs() {
        assert_eq!(d().scrub("key AK\x49AIOSFODNN7EXAMPLE ok"), "key [REDACTED]");
        assert_eq!(d().scrub("x Y2/uVCX:f8Kq2mLp7Vn4Rt8Zw3Yb6Hc1Jd5Fg0Qa y"), "x [REDACTED]");
        assert!(!d().scrub("card 4111 1111 1111 1111 ok").contains("4111"));
    }
}

#[cfg(test)]
mod window_bench {
    #[test]
    #[ignore = "timing only; lists the real desktop's windows (names are not printed)"]
    fn window_list_cost() {
        let p = crate::config::Privacy::default();
        let _ = super::windows(&p, 1.0);
        let t = std::time::Instant::now();
        let mut n = 0;
        for _ in 0..20 {
            n = super::windows(&p, 1.0).len();
        }
        println!("windows(): {:.1} ms per call, {n} windows", t.elapsed().as_secs_f64() * 1000.0 / 20.0);
    }
}
