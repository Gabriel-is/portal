//! Ears, phase 1: the mic, transcribed on this machine, plus privacy by voice.
//!
//! Listening is off at every launch and only the user turns it on (the Listen shortcut or
//! Settings). Audio stays in memory: a few seconds of speech at a time are transcribed with
//! whisper.cpp and the audio is dropped. Text is scrubbed like the screen before anything
//! keeps it, and only the last `listen.keep_seconds` of text are kept, in memory.
//!
//! "Portal, go dark" turns watching and listening off at once. It is spotted in the text of
//! each piece of speech before that text is stored, and that whole piece (plus the last few
//! seconds) is dropped. While dark, speech is still transcribed so the user can say
//! "portal, I'm back", but nothing is kept and agents only hear "user went private".
//! When unsure whether the off phrase was said, portal goes dark.

use crate::state::Shared;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Whisper wants 16 kHz mono.
const RATE: usize = 16_000;

/// Speech models portal can fetch: name, file size in MB (shown before the user agrees).
pub const MODELS: [(&str, u32); 3] = [("tiny.en", 78), ("base.en", 148), ("small.en", 488)];

pub fn model_size_mb(name: &str) -> u32 {
    MODELS.iter().find(|(n, _)| *n == name).map(|m| m.1).unwrap_or(0)
}

pub fn model_path(name: &str) -> PathBuf {
    crate::config::path().with_file_name("models").join(format!("ggml-{name}.bin"))
}

/// Published size and SHA-256 of each model (from the Hugging Face LFS pointers), so a
/// truncated, corrupted or swapped file is never loaded.
const CHECKSUMS: [(&str, u64, &str); 3] = [
    ("tiny.en", 77_704_715, "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f"),
    ("base.en", 147_964_211, "a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002"),
    ("small.en", 487_614_201, "c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d"),
];

fn checksum(name: &str) -> Option<(u64, &'static str)> {
    CHECKSUMS.iter().find(|c| c.0 == name).map(|c| (c.1, c.2))
}

pub fn has_model(name: &str) -> bool {
    let size = std::fs::metadata(model_path(name)).map(|m| m.len()).unwrap_or(0);
    checksum(name).is_some_and(|(want, _)| size == want)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Marks a model file as checked, keyed by its size and modified time, so the hash is
/// worked out once rather than at every start.
fn stamp_path(p: &std::path::Path) -> PathBuf {
    p.with_extension("bin.checked")
}

fn stamp_of(p: &std::path::Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_secs();
    Some(format!("{} {t}", m.len()))
}

/// Checks a model file against its published SHA-256 (once per file).
pub fn verify_model(name: &str, p: &std::path::Path) -> Result<(), String> {
    let (size, want) = checksum(name).ok_or("unknown model")?;
    let stamp = stamp_of(p).ok_or("model file missing")?;
    if std::fs::read_to_string(stamp_path(p)).is_ok_and(|s| s == stamp) {
        return Ok(());
    }
    use sha2::Digest;
    use std::io::Read;
    let mut f = std::fs::File::open(p).map_err(|e| e.to_string())?;
    let (mut h, mut buf, mut n) = (sha2::Sha256::new(), vec![0u8; 1 << 20], 0u64);
    loop {
        let k = f.read(&mut buf).map_err(|e| e.to_string())?;
        if k == 0 {
            break;
        }
        h.update(&buf[..k]);
        n += k as u64;
    }
    if n != size || hex(&h.finalize()) != want {
        return Err("the speech model file doesn't match its published checksum".into());
    }
    let _ = std::fs::write(stamp_path(p), stamp);
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Utterance {
    pub id: u64,
    pub at: SystemTime,
    pub text: String,
}

/// What a private phrase switched off. Both false: not dark.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dark {
    pub ears: bool,
    pub eyes: bool,
}

impl Dark {
    pub fn any(&self) -> bool {
        self.ears || self.eyes
    }
}

#[derive(Default)]
pub struct Ears {
    /// The user wants listening on. Never set by an agent.
    pub on: AtomicBool,
    pub toggle_requested: AtomicBool,
    pub download_requested: AtomicBool,
    pub dark: Mutex<Dark>,
    /// Whether portal was watching when it went dark, to resume on "I'm back".
    pub was_watching: AtomicBool,
    pub speech: Mutex<VecDeque<Utterance>>,
    pub new_speech: Condvar,
    pub next_id: AtomicU64,
    /// Short state for the title bar and Settings, e.g. "listening" or "needs a speech model".
    pub status: Mutex<String>,
    /// Mic level 0..=100 for the pill.
    pub level: AtomicU32,
}

impl Ears {
    pub fn dark(&self) -> Dark {
        *self.dark.lock().unwrap()
    }
    pub fn status(&self) -> String {
        self.status.lock().unwrap().clone()
    }
    fn set_status(&self, s: &str) {
        let mut cur = self.status.lock().unwrap();
        if *cur != s {
            *cur = s.to_string();
        }
    }
}

// ---------------------------------------------------------------- phrases

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Dark(Dark),
    Back,
}

/// Lowercase words, punctuation and apostrophes dropped ("Portal, I'm back." → "portal im back").
pub fn normalize(s: &str) -> Vec<String> {
    s.to_lowercase()
        .chars()
        .filter(|c| *c != '\'' && *c != '’')
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .map(String::from)
        .collect()
}

fn lev(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + (ca != *cb) as usize).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Best similarity (0..1) of `phrase` to any run of words in `words`.
pub fn score(words: &[String], phrase: &[String]) -> f32 {
    if phrase.is_empty() || words.is_empty() {
        return 0.0;
    }
    let p = phrase.join(" ");
    let mut best = 0.0f32;
    for n in phrase.len().saturating_sub(1).max(1)..=phrase.len() + 1 {
        for w in words.windows(n.min(words.len())) {
            let s = w.join(" ");
            let d = lev(&s, &p) as f32 / s.chars().count().max(p.chars().count()) as f32;
            best = best.max(1.0 - d);
        }
    }
    best
}

/// Wake words that may start a phrase. Going dark works without one (err on hiding);
/// coming back needs the whole phrase, wake word included.
const WAKE: [&str; 2] = ["portal", "hey portal"];

fn core(phrase: &[String]) -> Vec<String> {
    for w in WAKE.iter().rev() {
        let w = normalize(w);
        if phrase.len() > w.len() && phrase[..w.len()] == w[..] {
            return phrase[w.len()..].to_vec();
        }
    }
    phrase.to_vec()
}

/// Thresholds: lenient for going dark (unsure → dark), strict for coming back.
pub const DARK_AT: f32 = 0.72;
pub const BACK_AT: f32 = 0.86;

/// "portal" isn't a common word, so whisper often writes it as "porter", "portals" or
/// "port all". Map those back before matching, and "i am" to "im".
fn canon(words: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        let (w, next) = (words[i].as_str(), words.get(i + 1).map(|s| s.as_str()));
        if w == "port" && next.is_some_and(|n| ["all", "al", "el", "ol", "l"].contains(&n)) {
            out.push("portal".into());
            i += 2;
            continue;
        }
        if w == "i" && next == Some("am") {
            out.push("im".into());
            i += 2;
            continue;
        }
        let like_portal = w.len() >= 5 && w.starts_with("por") && lev(w, "portal") <= 2;
        out.push(if like_portal { "portal".into() } else { w.to_string() });
        i += 1;
    }
    out
}

fn words_of(text: &str) -> Vec<String> {
    canon(normalize(text))
}

/// How close `text` came to a come-back phrase, 0..1.
pub fn back_score(text: &str, l: &crate::config::Listen) -> f32 {
    let words = words_of(text);
    l.back_phrases.iter().map(|p| score(&words, &canon(normalize(p)))).fold(0.0, f32::max)
}

pub fn classify(text: &str, l: &crate::config::Listen) -> Option<Command> {
    let words = words_of(text);
    let hit = |list: &[String]| {
        list.iter().any(|p| {
            let p = canon(normalize(p));
            score(&words, &p) >= DARK_AT || score(&words, &core(&p)) >= DARK_AT
        })
    };
    let mut d = Dark { ears: hit(&l.dark_phrases), eyes: false };
    d.eyes = d.ears;
    d.ears |= hit(&l.ears_off_phrases);
    d.eyes |= hit(&l.eyes_off_phrases);
    if d.any() {
        return Some(Command::Dark(d));
    }
    if back_score(text, l) >= BACK_AT {
        return Some(Command::Back);
    }
    None
}

// ---------------------------------------------------------------- going dark and back

/// Drop text from this long before a private phrase too, since it was likely said in the lead-up.
const DROP_BEFORE: Duration = Duration::from_secs(15);

/// Returns whether anything newly went dark.
pub fn go_dark(sh: &Shared, d: Dark) -> bool {
    let ears = &sh.ears;
    let changed;
    {
        let mut cur = ears.dark.lock().unwrap();
        changed = (d.ears && !cur.ears) || (d.eyes && !cur.eyes);
        if !cur.eyes && d.eyes {
            ears.was_watching.store(sh.is_watching(), Ordering::Relaxed);
        }
        cur.ears |= d.ears;
        cur.eyes |= d.eyes;
    }
    if d.ears {
        let cut = SystemTime::now() - DROP_BEFORE;
        ears.speech.lock().unwrap().retain(|u| u.at < cut);
    }
    if d.eyes {
        sh.watching.store(false, Ordering::Relaxed);
        sh.frames.lock().unwrap().clear();
        sh.hidden.lock().unwrap().clear();
        crate::ocr::forget();
    }
    ears.new_speech.notify_all();
    if changed {
        sh.push_input("private", "user went private".into(), None);
    }
    sh.repaint();
    changed
}

/// Go dark and say so on screen (once, not for every repeat of the phrase).
fn went_dark(sh: &Shared, d: Dark) {
    if go_dark(sh, d) {
        sh.toast(match (d.ears, d.eyes) {
            (true, true) => "Gone dark: not watching, not listening",
            (true, false) => "Not listening",
            _ => "Not watching",
        });
    }
}

/// "Portal, I'm back": both come back on, and watching resumes if it was on before.
pub fn come_back(sh: &Shared) {
    let was = std::mem::take(&mut *sh.ears.dark.lock().unwrap());
    if was.eyes && sh.ears.was_watching.swap(false, Ordering::Relaxed) {
        sh.toggle_requested.store(!sh.is_watching(), Ordering::Relaxed);
    }
    sh.push_input("private", "user is back".into(), None);
    sh.repaint();
}

/// Clear one side only (the Watch button clears eyes, the Listen toggle clears ears).
pub fn clear(sh: &Shared, eyes: bool) {
    let mut d = sh.ears.dark.lock().unwrap();
    if eyes { d.eyes = false } else { d.ears = false }
}

// ---------------------------------------------------------------- the worker

pub fn spawn(sh: Arc<Shared>) {
    let _ = std::thread::Builder::new().name("portal-listen".into()).spawn(move || worker(&sh));
}

fn worker(sh: &Shared) {
    whisper_rs::install_logging_hooks();
    let mut model: Option<(String, whisper_rs::WhisperContext)> = None;
    loop {
        let cfg = sh.cfg().listen;
        if sh.ears.download_requested.swap(false, Ordering::Relaxed) {
            download(sh, &cfg.model);
        }
        if !sh.ears.on.load(Ordering::Relaxed) {
            sh.ears.set_status("off");
            sh.ears.level.store(0, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(250));
            continue;
        }
        if !has_model(&cfg.model) {
            sh.ears.set_status(&format!("needs the {} speech model ({} MB): Settings → Listen", cfg.model, model_size_mb(&cfg.model)));
            sh.repaint();
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        if model.as_ref().is_none_or(|(n, _)| *n != cfg.model) {
            sh.ears.set_status("loading the speech model…");
            sh.repaint();
            let p = model_path(&cfg.model);
            sh.ears.set_status("checking the speech model…");
            if let Err(e) = verify_model(&cfg.model, &p) {
                // Our own download, so it's safe to remove: Settings offers it again.
                let _ = std::fs::remove_file(&p);
                let _ = std::fs::remove_file(stamp_path(&p));
                sh.ears.on.store(false, Ordering::Relaxed);
                sh.toast(format!("Listen: {e}. It was removed; download it again in Settings → Listen."));
                sh.repaint();
                continue;
            }
            match whisper_rs::WhisperContext::new_with_params(&p, whisper_rs::WhisperContextParameters::default()) {
                Ok(c) => model = Some((cfg.model.clone(), c)),
                Err(e) => {
                    sh.ears.set_status(&format!("couldn't load the speech model: {e}"));
                    sh.ears.on.store(false, Ordering::Relaxed);
                    sh.repaint();
                    continue;
                }
            }
        }
        let ctx = &model.as_ref().unwrap().1;
        if let Err(e) = run(sh, ctx) {
            sh.ears.set_status(&e);
            sh.ears.on.store(false, Ordering::Relaxed);
            sh.toast(format!("Listen stopped: {e}"));
        }
        sh.ears.level.store(0, Ordering::Relaxed);
        sh.repaint();
    }
}

/// Simple energy-based speech detector over 30 ms frames.
struct Vad {
    floor: f32,
    in_speech: bool,
    quiet_ms: u32,
}

const FRAME: usize = RATE * 30 / 1000;
const PRE_ROLL: usize = RATE * 3 / 10;
const END_QUIET_MS: u32 = 600;
const MAX_SEG: usize = RATE * 10;
const OVERLAP: usize = RATE;

impl Vad {
    /// Feed one frame; true while it (or the hangover after it) counts as speech.
    fn push(&mut self, f: &[f32]) -> bool {
        let rms = (f.iter().map(|x| x * x).sum::<f32>() / f.len().max(1) as f32).sqrt();
        let loud = rms > (self.floor * 3.0).max(0.008);
        if !loud {
            // Track the room's noise floor slowly; drop fast to a quieter room.
            self.floor = if rms < self.floor { rms } else { self.floor * 0.995 + rms * 0.005 };
        }
        if loud {
            self.in_speech = true;
            self.quiet_ms = 0;
        } else if self.in_speech {
            self.quiet_ms += 30;
        }
        self.in_speech
    }
}

/// Splits 16 kHz audio into pieces of speech: starts on sound (with a little pre-roll),
/// ends after a short quiet or at the length cap.
#[derive(Default)]
pub struct Segmenter {
    vad: Option<Vad>,
    carry: Vec<f32>,
    pre: VecDeque<f32>,
    seg: Vec<f32>,
}

impl Segmenter {
    /// Feed samples; returns finished pieces of speech and the peak level.
    pub fn push(&mut self, mut samples: Vec<f32>) -> (Vec<Vec<f32>>, f32) {
        let vad = self.vad.get_or_insert(Vad { floor: 0.01, in_speech: false, quiet_ms: 0 });
        let mut all = std::mem::take(&mut self.carry);
        all.append(&mut samples);
        let (mut out, mut peak) = (vec![], 0.0f32);
        let mut chunks = all.chunks_exact(FRAME);
        for f in chunks.by_ref() {
            peak = peak.max(f.iter().fold(0.0f32, |m, x| m.max(x.abs())));
            let was = vad.in_speech;
            if vad.push(f) {
                if !was {
                    self.seg.extend(self.pre.drain(..));
                }
                self.seg.extend_from_slice(f);
            } else {
                self.pre.extend(f.iter());
                while self.pre.len() > PRE_ROLL {
                    self.pre.pop_front();
                }
            }
            if vad.in_speech && vad.quiet_ms >= END_QUIET_MS {
                vad.in_speech = false;
                vad.quiet_ms = 0;
                out.push(std::mem::take(&mut self.seg));
            } else if self.seg.len() >= MAX_SEG {
                // Still talking: cut here, but start the next piece with the last second so
                // a phrase that straddles the cut is still heard whole.
                let keep = self.seg[self.seg.len() - OVERLAP..].to_vec();
                out.push(std::mem::replace(&mut self.seg, keep));
            }
        }
        self.carry = chunks.remainder().to_vec();
        (out, peak)
    }

    /// Whatever speech is still open (end of a file).
    pub fn finish(&mut self) -> Option<Vec<f32>> {
        (!self.seg.is_empty()).then(|| std::mem::take(&mut self.seg))
    }
}


/// What the live pipeline heard: a finished piece of speech, or a private phrase caught
/// while the piece was still being spoken.
pub enum Heard {
    Piece(String),
    Dark(Dark, String),
}

/// How often to peek at the piece still being spoken, and how much of its end to read.
const CHECK_EVERY: usize = RATE * 7 / 10;
const CHECK_TAIL: usize = RATE * 3;

/// Segmenter plus an early check, shared by the mic and `portal hear`. Pieces of speech
/// end on a pause, which can take seconds while someone keeps talking (or never comes in
/// a noisy room), so "go dark" is also looked for in the open piece every ~0.7 s.
#[derive(Default)]
pub struct Listener {
    sg: Segmenter,
    checked: usize,
}

impl Listener {
    pub fn feed(&mut self, state: &mut whisper_rs::WhisperState, samples: Vec<f32>, l: &crate::config::Listen, dark: Dark) -> (Vec<Heard>, f32) {
        let (segs, peak) = self.sg.push(samples);
        let mut out = vec![];
        for a in segs {
            self.checked = 0;
            if let Some(t) = transcribe(state, &a) {
                out.push(Heard::Piece(t));
            }
        }
        let open = self.sg.seg.len();
        if !(dark.ears && dark.eyes) && open >= RATE && open >= self.checked + CHECK_EVERY {
            self.checked = open;
            if let Some(t) = transcribe(state, &self.sg.seg[open.saturating_sub(CHECK_TAIL)..]) {
                if let Some(Command::Dark(d)) = classify(&t, l) {
                    if (d.ears && !dark.ears) || (d.eyes && !dark.eyes) {
                        // The open piece holds the phrase and its lead-up: drop it now.
                        self.sg.seg.clear();
                        self.checked = 0;
                        out.push(Heard::Dark(d, t));
                    }
                }
            }
        }
        (out, peak)
    }

    pub fn finish(&mut self, state: &mut whisper_rs::WhisperState) -> Option<String> {
        self.sg.finish().and_then(|a| transcribe(state, &a))
    }
}

/// Dev aid: `portal hear <model.bin> <16k mono wav>` runs a recording through the same
/// segmenter, model and phrase rules as the mic, and prints what each piece would do.
pub fn hear(model: &str, samples: Vec<f32>, cfg: &crate::config::Config) -> Result<(), String> {
    whisper_rs::install_logging_hooks();
    let ctx = whisper_rs::WhisperContext::new_with_params(model, whisper_rs::WhisperContextParameters::default()).map_err(|e| e.to_string())?;
    let mut state = ctx.create_state().map_err(|e| e.to_string())?;
    let det = crate::privacy::Detector::new(&cfg.privacy);
    let mut li = Listener::default();
    let mut dark = Dark::default();
    let chunk = RATE * 60 / 1000;
    let report = |at: f32, h: Heard, dark: &mut Dark| {
        let action = match h {
            Heard::Dark(d, t) => {
                dark.ears |= d.ears;
                dark.eyes |= d.eyes;
                format!("heard \"{t}\" mid-speech → GO DARK ears={} eyes={}", d.ears, d.eyes)
            }
            Heard::Piece(t) => {
                let a = match classify(&t, &cfg.listen) {
                    Some(Command::Dark(d)) => {
                        dark.ears |= d.ears;
                        dark.eyes |= d.eyes;
                        format!("GO DARK ears={} eyes={}", d.ears, d.eyes)
                    }
                    Some(Command::Back) if dark.any() => {
                        *dark = Dark::default();
                        "COME BACK".into()
                    }
                    _ if dark.ears => format!("dropped (dark; back score {:.2})", back_score(&t, &cfg.listen)),
                    _ => format!("kept: {}", scrub_speech(&det, &t)),
                };
                format!("heard \"{t}\" → {a}")
            }
        };
        println!("{at:5.1}s  {action}");
    };
    for (i, c) in samples.chunks(chunk).enumerate() {
        let (hs, _) = li.feed(&mut state, c.to_vec(), &cfg.listen, dark);
        for h in hs {
            report((i + 1) as f32 * 0.06, h, &mut dark);
        }
    }
    if let Some(t) = li.finish(&mut state) {
        report(samples.len() as f32 / RATE as f32, Heard::Piece(t), &mut dark);
    }
    Ok(())
}

fn run(sh: &Shared, ctx: &whisper_rs::WhisperContext) -> Result<(), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let dev = host.default_input_device().ok_or("no microphone found")?;
    let sup = dev.default_input_config().map_err(|e| format!("microphone: {e}"))?;
    let (rate, ch) = (sup.sample_rate() as usize, sup.channels() as usize);
    let buf: Arc<Mutex<Vec<f32>>> = Arc::default();
    let failed: Arc<Mutex<Option<String>>> = Arc::default();
    let config: cpal::StreamConfig = sup.config();
    let ef = failed.clone();
    let err = move |e: cpal::Error| *ef.lock().unwrap() = Some(format!("microphone: {e}"));
    macro_rules! stream {
        ($t:ty) => {{
            let b = buf.clone();
            dev.build_input_stream::<$t, _, _>(
                config.clone(),
                move |data: &[$t], _: &_| {
                    let mut b = b.lock().unwrap();
                    for f in data.chunks(ch.max(1)) {
                        b.push(f.iter().map(|s| <f32 as cpal::FromSample<$t>>::from_sample_(*s)).sum::<f32>() / ch as f32);
                    }
                },
                err,
                None,
            )
        }};
    }
    let stream = match sup.sample_format() {
        cpal::SampleFormat::F32 => stream!(f32),
        cpal::SampleFormat::I16 => stream!(i16),
        cpal::SampleFormat::I32 => stream!(i32),
        cpal::SampleFormat::U16 => stream!(u16),
        f => return Err(format!("unsupported microphone format {f}")),
    }
    .map_err(|e| format!("microphone: {e} (System Settings → Privacy & Security → Microphone)"))?;
    stream.play().map_err(|e| format!("microphone: {e}"))?;

    let mut state = ctx.create_state().map_err(|e| format!("speech model: {e}"))?;
    let mut listener = Listener::default();
    let mut pending: Vec<f32> = vec![]; // 16 kHz
    let mut pos = 0.0f64; // resampler phase
    let mut last_src = 0.0f32;
    while sh.ears.on.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(60));
        if let Some(e) = failed.lock().unwrap().take() {
            return Err(e);
        }
        let raw = std::mem::take(&mut *buf.lock().unwrap());
        // Linear resample to 16 kHz.
        let step = rate as f64 / RATE as f64;
        while pos < raw.len() as f64 {
            let i = pos.floor() as usize;
            let a = if i == 0 { last_src } else { raw[i - 1] };
            let b = raw[i];
            let t = (pos - pos.floor()) as f32;
            pending.push(a + (b - a) * t);
            pos += step;
        }
        pos -= raw.len() as f64;
        if let Some(&l) = raw.last() {
            last_src = l;
        }
        let dark = sh.ears.dark();
        sh.ears.set_status(if dark.ears { "dark" } else { "listening" });
        // Audio is never kept: it's transcribed and dropped inside feed.
        let (heard, peak) = listener.feed(&mut state, std::mem::take(&mut pending), &sh.cfg().listen, dark);
        sh.ears.level.store((peak.min(1.0) * 100.0) as u32, Ordering::Relaxed);
        for h in heard {
            match h {
                Heard::Dark(d, _) => went_dark(sh, d),
                Heard::Piece(text) => handle(sh, &text),
            }
        }
        sh.repaint();
    }
    drop(stream);
    Ok(())
}

fn transcribe(state: &mut whisper_rs::WhisperState, audio: &[f32]) -> Option<String> {
    if audio.len() < RATE / 4 {
        return None;
    }
    let mut p = whisper_rs::FullParams::new(whisper_rs::SamplingStrategy::Greedy { best_of: 1 });
    p.set_language(Some("en"));
    p.set_n_threads(std::thread::available_parallelism().map(|n| n.get().min(4) as i32).unwrap_or(2));
    p.set_no_context(true);
    // Nudges the spelling of the wake word, which whisper otherwise often writes as "porter".
    p.set_initial_prompt("Portal.");
    p.set_single_segment(true);
    p.set_no_timestamps(true);
    p.set_suppress_blank(true);
    p.set_suppress_nst(true);
    p.set_print_progress(false);
    p.set_print_realtime(false);
    p.set_print_special(false);
    p.set_print_timestamps(false);
    state.full(p, audio).ok()?;
    let mut out = String::new();
    for s in state.as_iter() {
        if s.no_speech_probability() > 0.6 {
            continue;
        }
        out += &s.to_str_lossy().map(|c| c.into_owned()).unwrap_or_default();
    }
    let t = strip_noise(&out);
    (!t.is_empty()).then_some(t)
}

/// Drop whisper's non-speech tags like "[BLANK_AUDIO]" or "(music)".
fn strip_noise(s: &str) -> String {
    let (mut out, mut depth, mut star) = (String::new(), 0u32, false);
    for c in s.chars() {
        match c {
            '[' | '(' => depth += 1,
            ']' | ')' => depth = depth.saturating_sub(1),
            '*' => star = !star,
            _ if depth == 0 && !star => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A come-back attempt this close gets a "say it again" hint.
const NEAR_BACK: f32 = 0.6;

/// One piece of speech: private phrases first, then (if not dark) scrub and keep it.
pub fn handle(sh: &Shared, text: &str) {
    let cfg = sh.cfg();
    match classify(text, &cfg.listen) {
        Some(Command::Dark(d)) => {
            went_dark(sh, d);
            return; // the phrase's own piece of speech is dropped too
        }
        Some(Command::Back) if sh.ears.dark().any() => {
            come_back(sh);
            sh.toast("Welcome back");
            return;
        }
        _ => {}
    }
    if sh.ears.dark().any() && back_score(text, &cfg.listen) >= NEAR_BACK {
        // Close but not sure enough: say so, so the user knows to try again.
        let back = cfg.listen.back_phrases.first().cloned().unwrap_or_default();
        sh.toast(format!("Still private. Didn't quite catch \"{back}\": say it again"));
    }
    if sh.ears.dark().ears {
        return; // dark: nothing is kept
    }
    let words: Vec<String> = cfg.privacy.blocked_title_words.iter().map(|w| w.to_lowercase()).filter(|w| !w.is_empty()).collect();
    let lc = text.to_lowercase();
    let clean = if words.iter().any(|w| lc.contains(w.as_str())) { "[REDACTED]".to_string() } else { scrub_speech(&sh.detector.read().unwrap(), text) };
    let ears = &sh.ears;
    let mut q = ears.speech.lock().unwrap();
    q.push_back(Utterance { id: ears.next_id.fetch_add(1, Ordering::Relaxed) + 1, at: SystemTime::now(), text: clean });
    let cut = SystemTime::now() - Duration::from_secs(cfg.listen.keep_seconds as u64);
    while q.front().is_some_and(|u| u.at < cut) {
        q.pop_front();
    }
    drop(q);
    ears.new_speech.notify_all();
}

/// Spoken secrets are short and don't look like keys, so after a word that announces one
/// ("my password is …", "the PIN's …", "API key: …") the rest of the piece is hidden.
pub fn scrub_speech(det: &crate::privacy::Detector, text: &str) -> String {
    static CUE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = CUE.get_or_init(|| {
        regex::Regex::new(r"(?i)\b(pass ?words?|pass ?codes?|pass ?phrases?|pins?|tokens?|api keys?|secret keys?|keys?|secrets?|codes?|social security( number)?|card numbers?|account numbers?|routing numbers?|cvv|seed phrases?)(\s+(is|was|are|it'?s|would be|reads))?\s*(:|'s|is|was|\bare\b|equals)\s*").unwrap()
    });
    let cut = match re.find(text) {
        Some(m) => format!("{}[REDACTED]", &text[..m.end()]),
        None => text.to_string(),
    };
    det.scrub(&cut)
}

/// Speech from the last `seconds`, oldest first.
pub fn recent(sh: &Shared, seconds: u64) -> Vec<Utterance> {
    let cut = SystemTime::now() - Duration::from_secs(seconds);
    sh.ears.speech.lock().unwrap().iter().filter(|u| u.at >= cut).cloned().collect()
}

/// Block until speech arrives after id `after` (matching `phrase` if given), dark, or timeout.
pub fn wait(sh: &Shared, after: u64, phrase: Option<&str>, timeout: Duration) -> Option<Utterance> {
    let end = Instant::now() + timeout;
    let want = phrase.map(normalize);
    let mut q = sh.ears.speech.lock().unwrap();
    let mut seen = after;
    loop {
        if sh.ears.dark().ears {
            return None;
        }
        let floor = seen;
        for u in q.iter().filter(|u| u.id > floor) {
            seen = u.id;
            if want.as_ref().is_none_or(|w| score(&normalize(&u.text), w) >= BACK_AT) {
                return Some(u.clone());
            }
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        q = sh.ears.new_speech.wait_timeout(q, left).unwrap().0;
    }
}

/// Read a 16 kHz mono WAV (16-bit PCM or 32-bit float) for `portal hear`.
pub fn wav_16k_mono(b: &[u8]) -> Result<Vec<f32>, String> {
    if b.len() < 12 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let (mut i, mut fmt) = (12, None);
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let n = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = &b[i + 8..(i + 8 + n).min(b.len())];
        if id == b"fmt " && body.len() >= 16 {
            let u16at = |o: usize| u16::from_le_bytes([body[o], body[o + 1]]);
            let rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            fmt = Some((u16at(0), u16at(2), rate, u16at(14)));
        } else if id == b"data" {
            let Some((kind, ch, rate, bits)) = fmt else { return Err("no fmt chunk".into()) };
            if ch != 1 || rate != RATE as u32 {
                return Err(format!("need 16 kHz mono, got {rate} Hz × {ch}"));
            }
            return match (kind, bits) {
                (1, 16) => Ok(body.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect()),
                (3, 32) | (0xFFFE, 32) => Ok(body.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect()),
                _ => Err(format!("unsupported WAV format {kind}/{bits}-bit")),
            };
        }
        i += 8 + n + (n & 1);
    }
    Err("no data chunk".into())
}

// ---------------------------------------------------------------- model download

fn download(sh: &Shared, name: &str) {
    if has_model(name) || model_size_mb(name) == 0 {
        return;
    }
    let url = format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{name}.bin");
    let dest = model_path(name);
    let part = dest.with_extension("part");
    let res = (|| -> Result<(), String> {
        std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
        let mut resp = crate::update::agent_long().get(&url).call().map_err(|e| e.to_string())?;
        let total = resp.body().content_length().unwrap_or(model_size_mb(name) as u64 * 1_000_000);
        let mut r = resp.body_mut().with_config().limit(1 << 30).reader();
        let mut f = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut got = 0u64;
        let mut chunk = vec![0u8; 1 << 16];
        use sha2::Digest;
        let mut h = sha2::Sha256::new();
        loop {
            use std::io::{Read, Write};
            let n = r.read(&mut chunk).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            h.update(&chunk[..n]);
            f.write_all(&chunk[..n]).map_err(|e| e.to_string())?;
            got += n as u64;
            sh.ears.set_status(&format!("downloading the {name} model… {}%", got * 100 / total.max(1)));
            sh.repaint();
        }
        drop(f);
        let (size, want) = checksum(name).ok_or("unknown model")?;
        if got != size || hex(&h.finalize()) != want {
            return Err("the file didn't match its published checksum, so it wasn't kept".into());
        }
        std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
        if let Some(st) = stamp_of(&dest) {
            let _ = std::fs::write(stamp_path(&dest), st);
        }
        Ok(())
    })();
    match res {
        Ok(()) => sh.toast(format!("Speech model {name} ready")),
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            sh.toast(format!("Model download failed: {e}"));
        }
    }
    sh.ears.set_status("off");
    sh.repaint();
}

#[cfg(test)]
mod tests {
    use super::*;
    fn l() -> crate::config::Listen {
        crate::config::Listen::default()
    }

    #[test]
    fn go_dark_variants() {
        for s in ["Portal, go dark.", "portal go dark", "Go dark.", "uh, portal, go dark please", "Portal, no dark", "Portal go dog", "Private for a minute."] {
            assert_eq!(classify(s, &l()), Some(Command::Dark(Dark { ears: true, eyes: true })), "{s}");
        }
    }

    #[test]
    fn ears_or_eyes_only() {
        assert_eq!(classify("Don't listen.", &l()), Some(Command::Dark(Dark { ears: true, eyes: false })));
        assert_eq!(classify("don't watch", &l()), Some(Command::Dark(Dark { ears: false, eyes: true })));
    }

    #[test]
    fn back_needs_the_wake_word() {
        assert_eq!(classify("Portal, I'm back.", &l()), Some(Command::Back));
        assert_eq!(classify("I'm back.", &l()), None);
        assert_eq!(classify("Hold on, I'm back now", &l()), None);
    }

    #[test]
    fn misheard_wake_word_still_counts() {
        for s in ["Porter, I'm back.", "Portals, I'm back", "Port all, I'm back.", "Portal, I am back."] {
            assert_eq!(classify(s, &l()), Some(Command::Back), "{s}");
        }
        assert!(back_score("Porter, I'm bad.", &l()) >= NEAR_BACK);
        assert_eq!(classify("Report, I'm back", &l()), None);
        assert_eq!(classify("The port is back up", &l()), None);
    }

    #[test]
    fn dark_beats_back() {
        assert!(matches!(classify("portal I'm back, no wait, go dark", &l()), Some(Command::Dark(_))));
    }

    #[test]
    fn ordinary_speech_is_not_a_command() {
        for s in ["Let's look at the build log.", "Can you check the dark mode toggle?", "I'm going to the park", "Open the portal settings"] {
            assert_eq!(classify(s, &l()), None, "{s}");
        }
    }

    #[test]
    fn close_enough_goes_dark() {
        // Errs on the side of hiding: a near miss counts.
        assert!(matches!(classify("the portal frame is too dark", &l()), Some(Command::Dark(_))));
    }

    #[test]
    fn spoken_secrets_hidden() {
        let det = crate::privacy::Detector::new(&crate::config::Privacy::default());
        assert_eq!(scrub_speech(&det, "My token is sk-live-4829"), "My token is [REDACTED]");
        assert_eq!(scrub_speech(&det, "the wifi password's hunter two okay"), "the wifi password's [REDACTED]");
        assert_eq!(scrub_speech(&det, "PIN: 4 4 1 9"), "PIN: [REDACTED]");
        assert_eq!(scrub_speech(&det, "Let's look at the build log."), "Let's look at the build log.");
    }

    fn rpc(sh: &Shared, tool: &str, args: serde_json::Value) -> String {
        let body = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}});
        crate::mcp::handle_body(&body.to_string(), sh).unwrap_or_default()
    }

    #[test]
    fn going_dark_end_to_end() {
        let sh = Shared::new(0, crate::config::Config::default());
        sh.ears.on.store(true, Ordering::Relaxed);
        sh.watching.store(true, Ordering::Relaxed);
        handle(&sh, "the deploy finished");
        assert!(rpc(&sh, "listen", serde_json::json!({})).contains("the deploy finished"));

        handle(&sh, "my password is open sesame");
        let r = rpc(&sh, "listen", serde_json::json!({}));
        assert!(r.contains("[REDACTED]") && !r.contains("sesame"), "{r}");

        handle(&sh, "Portal, go dark.");
        assert_eq!(sh.ears.dark(), Dark { ears: true, eyes: true });
        assert!(!sh.is_watching());
        // The lead-up is dropped too, and agents get no content.
        assert!(sh.ears.speech.lock().unwrap().is_empty());
        for t in ["listen", "look", "context", "wait_for_speech"] {
            assert!(rpc(&sh, t, serde_json::json!({"timeout_seconds": 1})).contains("User went private"), "{t}");
        }
        handle(&sh, "this is private");
        handle(&sh, "I'm back");
        assert!(sh.ears.dark().any() && sh.ears.speech.lock().unwrap().is_empty());
        assert!(rpc(&sh, "status", serde_json::json!({})).contains(r#"\"private\":true"#));

        handle(&sh, "Portal, I'm back.");
        assert!(!sh.ears.dark().any());
        // Watching resumes through the normal path (the UI picks this up).
        assert!(sh.toggle_requested.load(Ordering::Relaxed));
        handle(&sh, "public again");
        let r = rpc(&sh, "listen", serde_json::json!({}));
        assert!(r.contains("public again") && !r.contains("private"), "{r}");
        let kinds: Vec<String> = sh.inputs.lock().unwrap().iter().map(|e| e.text.clone()).collect();
        assert!(kinds.contains(&"user went private".to_string()) && kinds.contains(&"user is back".to_string()));
    }

    #[test]
    fn listen_needs_the_user() {
        let sh = Shared::new(0, crate::config::Config::default());
        assert!(rpc(&sh, "listen", serde_json::json!({})).contains("Listening is off"));
        // An agent can't remove a go-dark phrase without the user's OK.
        let mut c = crate::config::Config::default();
        c.listen.dark_phrases.clear();
        assert!(!crate::config::Config::default().loosening(&c).is_empty());
    }

    #[test]
    fn model_checksum_is_enforced() {
        let dir = std::env::temp_dir().join(format!("portal-model-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("ggml-tiny.en.bin");
        std::fs::write(&p, b"not a model").unwrap();
        assert!(verify_model("tiny.en", &p).unwrap_err().contains("checksum"));
        assert!(!stamp_path(&p).exists(), "a bad file is never marked as checked");
        assert!(verify_model("nope", &p).is_err());
        let _ = std::fs::remove_dir_all(&dir);
        for (name, _) in MODELS {
            assert!(checksum(name).is_some(), "{name} has a checksum");
        }
    }

    #[test]
    #[ignore = "needs the real base.en model in the config folder"]
    fn real_model_passes() {
        let p = model_path("base.en");
        let _ = std::fs::remove_file(stamp_path(&p));
        verify_model("base.en", &p).unwrap();
        assert!(stamp_path(&p).exists());
        verify_model("base.en", &p).unwrap();
    }

    #[test]
    fn noise_tags_stripped() {
        assert_eq!(strip_noise(" [BLANK_AUDIO] hello (music) there *laughs*"), "hello there");
    }
}
