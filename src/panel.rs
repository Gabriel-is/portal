//! The panel shown inside the frame while paused: How it works, What's new, Settings.

use crate::config::{self, Config};
use crate::state::Shared;
use crate::theme::Theme;
use crate::update::{self, Status};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Ui};
use std::sync::Arc;

pub const CHANGELOG: &str = include_str!("../CHANGELOG.md");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    Guide,
    News,
    Settings,
    Sent,
}

#[derive(Default)]
pub struct Panel {
    pub open: Option<Tab>,
    /// Which shortcut is waiting for a key press (index into KEYS).
    recording: Option<usize>,
    record_error: Option<String>,
    /// Text-field drafts for list settings, committed when focus leaves.
    drafts: Option<[String; 5]>,
    folder_draft: Option<String>,
    /// Last Screen Recording check (time, allowed).
    access_checked: Option<(std::time::Instant, bool)>,
    /// Sent to AI tab: entries and bytes on disk, re-read every few seconds.
    sent: Option<(std::time::Instant, Vec<crate::sentlog::Entry>, u64)>,
    /// Images loaded for the Sent to AI tab, by file name.
    sent_tex: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    clear_armed: bool,
}

/// (version, items) newest first, parsed from CHANGELOG.md.
pub fn changelog() -> Vec<(&'static str, Vec<&'static str>)> {
    CHANGELOG
        .split("\n## ")
        .skip(1)
        .map(|sec| {
            let mut lines = sec.lines();
            let v = lines.next().unwrap_or("").trim();
            let items = lines.filter_map(|l| l.strip_prefix("- ")).collect();
            (v, items)
        })
        .collect()
}

/// Render "**Bold.** rest" as a strong lead-in plus normal text.
fn item(ui: &mut Ui, t: &Theme, s: &str) {
    let (bold, tail) = match s.strip_prefix("**").and_then(|r| r.split_once("**")) {
        Some((b, rest)) => (b.to_string(), rest.trim().replace('`', "")),
        None => (String::new(), s.replace('`', "")),
    };
    let body = egui::TextStyle::Body.resolve(ui.style());
    let mut job = egui::text::LayoutJob::default();
    if !bold.is_empty() {
        job.append(&format!("{bold} "), 0.0, egui::TextFormat { font_id: body.clone(), color: t.accent, ..Default::default() });
    }
    job.append(&tail, 0.0, egui::TextFormat { font_id: body, color: t.text, ..Default::default() });
    job.wrap.max_width = ui.available_width() - 18.0;
    let r = egui::Frame::NONE
        .inner_margin(Margin { left: 18, right: 0, top: 0, bottom: 0 })
        .show(ui, |ui| ui.add(egui::Label::new(job).wrap()))
        .response;
    // A drawn dot: the bundled font has no bullet glyph.
    ui.painter().circle_filled(egui::pos2(r.rect.min.x + 6.0, r.rect.min.y + 10.0), 3.0, t.accent);
}

fn card(ui: &mut Ui, t: &Theme, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(t.panel)
        .stroke(egui::Stroke::new(1.0, t.track_edge))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        });
}

fn heading(ui: &mut Ui, s: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(s).strong().size(15.0));
}

const KEYS: [&str; 6] = ["Watch / pause", "Show / hide", "Screenshot a region", "Screenshot, copy the path", "Outline hidden areas", "Listen on / off"];

fn key_mut(c: &mut Config, which: usize) -> &mut String {
    match which {
        0 => &mut c.hotkeys.toggle_watch,
        1 => &mut c.hotkeys.toggle_visible,
        2 => &mut c.shots.region_hotkey,
        3 => &mut c.shots.region_path_hotkey,
        4 => &mut c.hotkeys.toggle_hidden_view,
        _ => &mut c.hotkeys.toggle_listen,
    }
}

fn key_label(cfg: &Config, which: usize) -> String {
    let k = key_mut(&mut cfg.clone(), which).clone();
    if k.is_empty() { "not set".into() } else { k }
}

impl Panel {
    pub fn show(&mut self, ui: &mut Ui, rect: egui::Rect, sh: &Arc<Shared>, t: &Theme, hotkey_errors: &[String]) {
        let Some(tab) = self.open else { return };
        let w = rect.width().min(560.0);
        let h = rect.height().min(560.0);
        let area = egui::Rect::from_center_size(rect.center(), egui::vec2(w, h));
        let mut close = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            egui::Frame::new()
                .fill(t.popup)
                .stroke(egui::Stroke::new(1.0, t.track_edge))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_min_size(area.size() - egui::vec2(28.0, 28.0));
                    ui.horizontal(|ui| {
                        for (tb, name) in [(Tab::Guide, "How it works"), (Tab::News, "What's new"), (Tab::Settings, "Settings"), (Tab::Sent, "Sent to AI")] {
                            if ui.selectable_label(tab == tb, name).clicked() {
                                self.open = Some(tb);
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Done").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.separator();
                    let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
                    if let Some(y) = std::env::var("PORTAL_SCROLL").ok().and_then(|v| v.parse::<f32>().ok()) {
                        scroll = scroll.vertical_scroll_offset(y);
                    }
                    scroll.show(ui, |ui| {
                        // Keep content clear of the scrollbar and the panel edge.
                        {
                            // Keep content clear of the scrollbar.
                            ui.set_max_width(ui.available_width() - 16.0);
                            ui.add_space(6.0);
                            ui.spacing_mut().item_spacing.y = 8.0;
                            ui.spacing_mut().slider_width = (ui.available_width() - 250.0).clamp(120.0, 240.0);
                            match tab {
                                Tab::Guide => self.guide(ui, sh, t),
                                Tab::News => self.news(ui, t),
                                Tab::Settings => self.settings(ui, sh, t, hotkey_errors),
                                Tab::Sent => self.sent_tab(ui, sh, t),
                            }
                            ui.add_space(12.0);
                        }
                    });
                });
        });
        if close {
            self.open = None;
            self.recording = None;
            let mut c = sh.cfg();
            if !c.ui.onboarded {
                c.ui.onboarded = true;
                sh.apply_config(c);
            }
        }
    }

    /// Setup step for Screen Recording: a button to the right System Settings pane, and it
    /// notices when the switch is on (rechecks every second).
    fn permission_card(&mut self, ui: &mut Ui, t: &Theme) {
        let now = std::time::Instant::now();
        if self.access_checked.is_none_or(|(at, _)| now.duration_since(at).as_secs_f32() > 1.0) {
            self.access_checked = Some((now, crate::capture::has_screen_access()));
        }
        let granted = self.access_checked.map(|(_, g)| g).unwrap_or(false);
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        card(ui, t, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 18.0), egui::Sense::hover());
                let c = if granted { Color32::from_rgb(48, 209, 88) } else { t.agent };
                ui.painter().circle_filled(egui::pos2(r.center().x, r.min.y + 10.0), 5.0, c);
                ui.label(RichText::new("Screen Recording").strong());
                ui.label(RichText::new(if granted { "allowed" } else { "needed" }).color(t.text_weak));
            });
            if granted {
                ui.label("You're set. portal can see the area you frame.");
            } else {
                ui.add(egui::Label::new("macOS needs your OK before portal can see the screen. Open the setting, switch Portal on, and this card updates by itself.").wrap());
                ui.horizontal(|ui| {
                    if ui.button("Open Screen Recording settings").clicked() {
                        crate::capture::screen_access();
                        crate::capture::open_screen_settings();
                    }
                    if ui.button("Restart portal").on_hover_text("macOS may apply the change only after portal restarts").clicked() {
                        crate::capture::relaunch();
                    }
                });
                ui.add(egui::Label::new(RichText::new("Switched it on but this still says needed? Restart portal. Not in the list? Click + there and add Portal from Applications.").color(t.text_weak)).wrap());
            }
        });
        ui.add_space(4.0);
    }

    fn guide(&mut self, ui: &mut Ui, sh: &Arc<Shared>, t: &Theme) {
        let cfg = sh.cfg();
        // stdio keeps the access token out of the client's config: the bridge reads it from
        // this user's settings folder, so only this user's agents can connect.
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "portal".into());
        let add = format!("claude mcp add portal -- \"{exe}\" stdio");
        let step = |ui: &mut Ui, n: &str, title: &str, body: &str| {
            card(ui, t, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(n).color(t.accent).strong().size(17.0));
                    ui.label(RichText::new(title).strong());
                });
                ui.label(body);
            });
            ui.add_space(4.0);
        };
        if cfg!(target_os = "macos") {
            self.permission_card(ui, t);
        }
        step(ui, "1", "Frame it", "Drag the title bar to move the frame, and drag any edge or corner to resize it, until it covers what you want your agent to see.");
        step(ui, "2", "Watch", &format!(
            "Press Watch or {}. The frame turns red and clicks inside pass through to your apps. Press it again to pause; pausing drops every frame. {} hides the frame (and pauses).",
            key_label(&cfg, 0), key_label(&cfg, 1)));
        step(ui, "3", "Talk to your agent", "Say \"look at portal\", or \"watch me reproduce this\" and then \"done\". The border flashes white whenever it looks. Its messages and markers show up on the frame.");
        step(ui, "4", "Privacy stays on your machine", "Blocked apps are blacked out, and on-device OCR hides anything that looks like a password, key or token before a frame is stored. Nothing is written to disk. If an agent wants to loosen any of this, you'll see Allow / Deny up top.");
        step(ui, "5", "Mind the tokens", "Frames are only kept when the screen changes. The title bar shows an estimate of tokens sent; set a budget or a smaller image size in Settings.");
        card(ui, t, |ui| {
            ui.label(RichText::new("Connect an agent").strong());
            // The command holds the full app path, which is wider than the panel: keep the
            // Copy button on the label's row and let the command wrap below it.
            ui.horizontal(|ui| {
                ui.label("Claude Code:");
                copy_button(ui, "Copy", &add);
            });
            ui.add(egui::Label::new(RichText::new(&add).code()).wrap());
            ui.label(format!("HTTP clients: http://127.0.0.1:{}/mcp with header Authorization: Bearer <portal token>", sh.port));
            ui.label(RichText::new("Then ask it to \"set up portal\". It can walk you through every setting.").color(t.text_weak));
        });
    }

    fn sent_tab(&mut self, ui: &mut Ui, sh: &Arc<Shared>, t: &Theme) {
        let old = sh.cfg();
        let mut c = old.clone();
        card(ui, t, |ui| {
            ui.checkbox(&mut c.log.enabled, RichText::new("Keep a copy of everything sent to AI").strong());
            ui.label(RichText::new(
                "Each image and text portal sends to an agent, exactly as sent: already filtered, so hidden things stay hidden. \
                 Stored only on this Mac, in portal's settings folder.").color(t.text_weak));
            ui.add(egui::Slider::new(&mut c.log.keep_days, 1..=30).text("keep (days)"));
            ui.add(egui::Slider::new(&mut c.log.max_mb, 50..=2000).text("at most (MB)"));
        });
        if c != old {
            sh.apply_config(c.clone());
        }
        let stale = self.sent.as_ref().is_none_or(|(at, _, _)| at.elapsed().as_secs_f32() > 3.0);
        if stale {
            self.sent = Some((std::time::Instant::now(), crate::sentlog::list(100), crate::sentlog::size()));
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(3));
        let (_, entries, bytes) = self.sent.clone().unwrap_or_else(|| (std::time::Instant::now(), vec![], 0));
        ui.horizontal(|ui| {
            ui.label(format!("{} shown · uses {:.1} MB", entries.len(), bytes as f64 / 1_048_576.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.clear_armed {
                    if ui.button("Really clear everything").clicked() {
                        crate::sentlog::clear();
                        self.sent = None;
                        self.sent_tex.clear();
                        self.clear_armed = false;
                    }
                    if ui.small_button("Cancel").clicked() {
                        self.clear_armed = false;
                    }
                } else if ui.add_enabled(!entries.is_empty(), egui::Button::new("Clear")).clicked() {
                    self.clear_armed = true;
                }
            });
        });
        if entries.is_empty() {
            ui.label(RichText::new(if c.log.enabled { "Nothing sent yet." } else { "The log is off." }).color(t.text_weak));
        }
        let dir = crate::sentlog::dir();
        for (i, e) in entries.iter().enumerate() {
            card(ui, t, |ui| {
                let what = if e.error {
                    "error (not kept)".to_string()
                } else {
                    let mut parts = vec![];
                    if !e.images.is_empty() {
                        parts.push(format!("{} image{}", e.images.len(), if e.images.len() == 1 { "" } else { "s" }));
                    }
                    if !e.text.is_empty() {
                        parts.push("text".into());
                    }
                    parts.join(" + ")
                };
                let who = if e.client.is_empty() { "agent" } else { &e.client };
                let id = ui.make_persistent_id(("sent", i, &e.time, &e.tool));
                egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
                    .show_header(ui, |ui| {
                        ui.label(RichText::new(&e.time[e.time.len().saturating_sub(8)..]).monospace());
                        ui.label(RichText::new(&e.tool).strong());
                        ui.label(RichText::new(format!("{who} · {what}")).color(t.text_weak));
                    })
                    .body(|ui| {
                        for name in &e.images {
                            let tex = self.sent_tex.entry(name.clone()).or_insert_with(|| {
                                let img = image::open(dir.join(name)).ok()?.to_rgba8();
                                let size = [img.width() as usize, img.height() as usize];
                                let ci = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
                                Some(ui.ctx().load_texture(format!("sent-{name}"), ci, egui::TextureOptions::LINEAR))
                            });
                            match tex {
                                Some(tex) => {
                                    let w = ui.available_width();
                                    let sz = tex.resolution_vec2();
                                    ui.add(egui::Image::new(&*tex).fit_to_exact_size(egui::vec2(w, w * sz.y / sz.x.max(1.0))));
                                }
                                None => {
                                    ui.label(RichText::new("image removed by the size or age limit").color(t.text_weak));
                                }
                            }
                        }
                        for tx in &e.text {
                            let short: String = tx.chars().take(3000).collect();
                            ui.add(egui::Label::new(RichText::new(short).monospace().size(12.0)).wrap());
                        }
                    });
            });
        }
    }

    fn news(&mut self, ui: &mut Ui, t: &Theme) {
        for (i, (v, items)) in changelog().into_iter().enumerate() {
            card(ui, t, |ui| {
                let id = ui.make_persistent_id(("news", v));
                egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, i < 2)
                    .show_header(ui, |ui| {
                        ui.label(RichText::new(format!("portal {v}")).strong());
                        if v == VERSION {
                            egui::Frame::new()
                                .fill(t.accent)
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(8, 1))
                                .show(ui, |ui| ui.label(RichText::new("this version").size(13.0).color(Color32::WHITE)));
                        }
                    })
                    .body(|ui| {
                        for it in items {
                            item(ui, t, it);
                        }
                    });
            });
            ui.add_space(4.0);
        }
    }

    fn settings(&mut self, ui: &mut Ui, sh: &Arc<Shared>, t: &Theme, hotkey_errors: &[String]) {
        let old = sh.cfg();
        let mut c = old.clone();

        heading(ui, "Shortcuts");
        self.capture_key(ui, &mut c);
        for (i, name) in KEYS.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(*name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Clear").clicked() {
                        set_key(&mut c, i, String::new());
                    }
                    let label = if self.recording == Some(i) { "Press keys… (Esc cancels)".to_string() } else { key_label(&c, i) };
                    if ui.button(RichText::new(label).monospace()).clicked() {
                        self.recording = Some(i);
                        self.record_error = None;
                    }
                });
            });
        }
        if ui.small_button("Reset shortcuts").clicked() {
            c.hotkeys = config::Hotkeys::default();
            let d = config::Shots::default();
            c.shots.region_hotkey = d.region_hotkey;
            c.shots.region_path_hotkey = d.region_path_hotkey;
        }
        for e in self.record_error.iter().chain(hotkey_errors) {
            ui.label(RichText::new(e).color(t.watch));
        }

        heading(ui, "Privacy");
        ui.checkbox(&mut c.privacy.redact_secrets, "Hide anything that looks like a secret (on-device OCR)");
        ui.checkbox(&mut c.privacy.fail_closed, "If OCR fails, don't send the frame");
        ui.checkbox(&mut c.privacy.redact_emails, "Hide email addresses");
        ui.checkbox(&mut c.privacy.share_window_titles, "Tell the agent window titles (not just app names)");
        let drafts = self.drafts.get_or_insert_with(|| {
            [
                old.privacy.blocked_apps.join(", "),
                old.privacy.blocked_title_words.join(", "),
                old.privacy.extra_secret_patterns.join("  "),
                old.listen.dark_phrases.join(", "),
                old.listen.back_phrases.join(", "),
            ]
        });
        ui.label("Never show these apps (comma-separated):");
        if ui.add(egui::TextEdit::multiline(&mut drafts[0]).desired_rows(2).desired_width(ui.available_width())).lost_focus() {
            c.privacy.blocked_apps = split_list(&drafts[0], ',');
        }
        ui.label("Hide windows whose title contains:");
        if ui.add(egui::TextEdit::singleline(&mut drafts[1]).desired_width(ui.available_width())).lost_focus() {
            c.privacy.blocked_title_words = split_list(&drafts[1], ',');
        }
        ui.label("Extra secret patterns (regex, separated by two spaces):");
        if ui.add(egui::TextEdit::singleline(&mut drafts[2]).desired_width(ui.available_width()).code_editor()).lost_focus() {
            c.privacy.extra_secret_patterns = drafts[2].split("  ").map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect();
        }

        heading(ui, "Listen");
        let ears = &sh.ears;
        let on = ears.on.load(std::sync::atomic::Ordering::Relaxed);
        ui.horizontal(|ui| {
            let status = ears.status();
            ui.label(if on { format!("Listening: {status}") } else { "Not listening. Listening starts off every time portal opens.".into() });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(if on { "Stop listening" } else { "Start listening" }).clicked() {
                    ears.toggle_requested.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            });
        });
        if on {
            // Peak level of the last ~60 ms, square-rooted so normal speech fills about half.
            let lv = ears.level.load(std::sync::atomic::Ordering::Relaxed).min(100) as f32 / 100.0;
            ui.horizontal(|ui| {
                ui.label("Mic");
                ui.add(egui::ProgressBar::new(lv.sqrt()).desired_width(160.0).desired_height(8.0));
            });
        }
        egui::ComboBox::from_label("Speech model")
            .selected_text(format!("{} ({} MB)", c.listen.model, crate::listen::model_size_mb(&c.listen.model)))
            .show_ui(ui, |ui| {
                for (m, mb) in crate::listen::MODELS {
                    ui.selectable_value(&mut c.listen.model, m.to_string(), format!("{m} ({mb} MB){}", if m == "base.en" { ", recommended" } else { "" }));
                }
            });
        if !crate::listen::has_model(&c.listen.model) {
            let st = ears.status();
            if st.starts_with("downloading") {
                ui.label(RichText::new(st).color(t.text_weak));
            } else if ui.button(format!("Download {} ({} MB, once, from Hugging Face)", c.listen.model, crate::listen::model_size_mb(&c.listen.model))).clicked() {
                ears.download_requested.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
        ui.label("Go dark (stop watching and listening) when you say (comma-separated):");
        if ui.add(egui::TextEdit::singleline(&mut drafts[3]).desired_width(ui.available_width())).lost_focus() {
            c.listen.dark_phrases = split_list(&drafts[3], ',');
        }
        ui.label("Come back when you say:");
        if ui.add(egui::TextEdit::singleline(&mut drafts[4]).desired_width(ui.available_width())).lost_focus() {
            c.listen.back_phrases = split_list(&drafts[4], ',');
        }
        ui.label(RichText::new(format!(
            "Speech is turned into text on this Mac; audio is never saved. Agents can read the last {} min of text, scrubbed like the screen. \
             \"don't listen\" stops listening only, \"don't watch\" stops watching only. When portal isn't sure it heard you, it goes dark. \
             Watch or Listen also brings that side back.",
            c.listen.keep_seconds / 60
        )).color(t.text_weak));

        heading(ui, "Tokens");
        egui::ComboBox::from_label("Estimate for")
            .selected_text(c.tokens.model.clone())
            .show_ui(ui, |ui| {
                for m in ["claude", "openai", "gemini", "generic"] {
                    ui.selectable_value(&mut c.tokens.model, m.to_string(), m);
                }
            });
        ui.add(egui::Slider::new(&mut c.tokens.max_tokens_per_image, 200..=3000).text("max tokens per image"));
        let mut budget = c.tokens.session_budget > 0;
        ui.horizontal(|ui| {
            ui.checkbox(&mut budget, "Budget");
            if budget {
                if c.tokens.session_budget == 0 {
                    c.tokens.session_budget = 50_000;
                }
                ui.add(egui::DragValue::new(&mut c.tokens.session_budget).speed(1000).range(1000..=10_000_000).suffix(" tokens"));
            } else {
                c.tokens.session_budget = 0;
            }
        });
        let used = sh.usage.lock().unwrap().total();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("~{used} tokens sent since reset")).color(t.text_weak));
            if ui.small_button("Reset").clicked() {
                *sh.usage.lock().unwrap() = crate::state::Usage { since: Some(std::time::SystemTime::now()), ..Default::default() };
            }
        });

        heading(ui, "Capture");
        ui.horizontal(|ui| {
            ui.label("Capture:");
            for (v, name) in [("activity", "when something happens"), ("continuous", "all the time"), ("click", "on each click")] {
                ui.selectable_value(&mut c.capture.mode, v.to_string(), name);
            }
        });
        match c.capture.mode.as_str() {
            "activity" => {
                ui.label(RichText::new("A frame when you click, type, scroll or switch apps in the frame, or it visibly changes; one cheap check a second otherwise (no OCR while idle).").color(t.text_weak));
                ui.horizontal_wrapped(|ui| {
                    ui.label("Counts as activity:");
                    for (k, name) in [("click", "clicks"), ("typing", "typing"), ("scroll", "scrolling"), ("app_switch", "app switches"), ("motion", "changes on screen")] {
                        let mut on = c.capture.triggers.iter().any(|t| t == k);
                        if ui.checkbox(&mut on, name).changed() {
                            c.capture.triggers.retain(|t| t != k);
                            if on {
                                c.capture.triggers.push(k.to_string());
                            }
                        }
                    }
                });
                let mut pct = c.capture.motion_threshold * 100.0;
                if ui.add(egui::Slider::new(&mut pct, 0.5..=30.0).text("% of the frame that must change").fixed_decimals(1)).changed() {
                    c.capture.motion_threshold = pct / 100.0;
                }
            }
            "click" => {
                ui.label(RichText::new("One frame a moment after each click in the frame, and when your agent asks.").color(t.text_weak));
            }
            _ => {
                ui.add(egui::Slider::new(&mut c.capture.fps, 0.5..=10.0).text("captures per second").fixed_decimals(1));
            }
        }
        ui.add(egui::Slider::new(&mut c.capture.max_edge, 512..=2048).text("max image size (px)"));
        ui.add(egui::Slider::new(&mut c.capture.keep_seconds, 10..=600).text("keep frames (seconds, memory only)"));
        ui.checkbox(&mut c.capture.grayscale, "Grayscale (fewer bytes)");
        ui.checkbox(&mut c.ui.token_meter, "Show the token meter in the title bar");

        heading(ui, "Screenshots");
        ui.horizontal(|ui| {
            ui.label("Save to");
            let draft = self.folder_draft.get_or_insert_with(|| old.shots.folder.clone());
            if ui.add(egui::TextEdit::singleline(draft).desired_width(ui.available_width())).lost_focus() && !draft.trim().is_empty() {
                c.shots.folder = draft.trim().to_string();
            }
        });
        ui.horizontal(|ui| {
            ui.label("Format");
            ui.selectable_value(&mut c.shots.format, "png".to_string(), "PNG");
            ui.selectable_value(&mut c.shots.format, "jpg".to_string(), "JPG");
        });
        ui.add(egui::Slider::new(&mut c.shots.expire_days, 0..=90).text("delete after (days, 0 keeps forever)"));
        ui.checkbox(&mut c.shots.redact, "Hide secrets and blocked apps in screenshots too");
        ui.horizontal(|ui| {
            if ui.button("Open folder").clicked() {
                let dir = c.shots.dir();
                let _ = std::fs::create_dir_all(&dir);
                let opener = if cfg!(target_os = "macos") { "open" } else if cfg!(windows) { "explorer" } else { "xdg-open" };
                let _ = std::process::Command::new(opener).arg(&dir).spawn();
            }
            ui.label(RichText::new("Only files named portal_… are ever deleted.").color(t.text_weak));
        });

        heading(ui, "Look");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut c.ui.theme, "dark".to_string(), "Dark");
            ui.selectable_value(&mut c.ui.theme, "light".to_string(), "Light");
        });
        for (label, field) in [("Watching", 0), ("Paused", 1), ("Agent", 2)] {
            let s = match field { 0 => &mut c.frame.watch_color, 1 => &mut c.frame.paused_color, _ => &mut c.frame.agent_color };
            let mut rgb = config::parse_hex(s).unwrap_or([255, 255, 255]);
            ui.horizontal(|ui| {
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    *s = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
                }
                ui.label(format!("{label} colour"));
            });
        }
        ui.add(egui::Slider::new(&mut c.frame.border_width, 2.0..=12.0).text("border width").fixed_decimals(1));
        ui.add(egui::Slider::new(&mut c.frame.intensity, 0.6..=1.0).text("border intensity while watching").fixed_decimals(2));
        ui.horizontal(|ui| {
            ui.label("While watching:");
            for e in ["none", "glow", "pulse"] {
                ui.selectable_value(&mut c.frame.effect, e.to_string(), e);
            }
        });
        ui.checkbox(&mut c.frame.glass, "Frosted glass while paused");
        ui.horizontal(|ui| {
            ui.label("While paused:");
            for (v, name) in [("full", "full frame"), ("border", "thin border"), ("hidden", "hidden")] {
                ui.selectable_value(&mut c.frame.when_paused, v.to_string(), name);
            }
        });
        ui.label(RichText::new("Thin border and hidden let clicks through the frame and show the title bar when the pointer reaches it.").color(t.text_weak));

        heading(ui, "Updates");
        ui.checkbox(&mut c.ui.check_updates, "Check for updates once a day");
        let status = sh.update.lock().unwrap().clone();
        ui.horizontal(|ui| {
            match &status {
                Status::Idle => ui.label(format!("portal {VERSION}")),
                Status::Checking => ui.label("Checking…"),
                Status::UpToDate => ui.label(format!("portal {VERSION} is the latest.")),
                Status::NoReleases => ui.label(RichText::new(format!("No releases published yet at github.com/{}. You're on {VERSION}.", crate::update::REPO)).color(t.text_weak)),
                Status::Available { version, .. } => {
                    ui.label(RichText::new(format!("portal {version} is available.")).color(t.accent));
                    if ui.button("Install and restart").clicked() {
                        update::install(sh.clone());
                    }
                    ui.label("")
                }
                Status::Installing(m) => ui.label(m),
                Status::Failed(e) => ui.label(RichText::new(e).color(t.watch)),
            };
            if !matches!(status, Status::Checking | Status::Installing(_)) && ui.small_button("Check now").clicked() {
                let s = sh.clone();
                std::thread::spawn(move || update::check(&s));
            }
        });
        if let Status::Available { notes, .. } = &status {
            if !notes.is_empty() {
                card(ui, t, |ui| {
                    for l in notes.lines().filter(|l| !l.trim().is_empty()).take(12) {
                        item(ui, t, l.trim_start_matches("- ").trim_start_matches("* "));
                    }
                });
            }
        }

        ui.add_space(10.0);
        ui.separator();
        ui.horizontal(|ui| {
            if ui.small_button("Reset all settings to defaults").clicked() {
                let mut d = Config::default();
                d.ui.onboarded = true;
                d.ui.seen_version = VERSION.into();
                c = d;
                self.drafts = None;
                self.folder_draft = None;
            }
        });
        ui.add(egui::Label::new(RichText::new(format!("portal {VERSION} · settings file: {}", config::path().display())).color(t.text_weak)).wrap());

        c.sanitize();
        if c != old {
            sh.apply_config(c);
        }
    }

    /// While recording, turn the next key press with modifiers into a shortcut string.
    fn capture_key(&mut self, ui: &mut Ui, c: &mut Config) {
        let Some(which) = self.recording else { return };
        let events = ui.input(|i| i.events.clone());
        for ev in events {
            if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev {
                if key == egui::Key::Escape {
                    self.recording = None;
                    return;
                }
                let mut parts = vec![];
                if modifiers.ctrl {
                    parts.push("Ctrl");
                }
                if modifiers.alt {
                    parts.push("Alt");
                }
                if modifiers.shift {
                    parts.push("Shift");
                }
                if modifiers.mac_cmd || (cfg!(not(target_os = "macos")) && modifiers.command && !modifiers.ctrl) {
                    parts.push(if cfg!(target_os = "macos") { "Cmd" } else { "Super" });
                }
                if parts.is_empty() {
                    self.record_error = Some("Use at least one modifier (Ctrl, Alt, Shift or Cmd) so the shortcut doesn't steal a normal key.".into());
                    return;
                }
                let spec = format!("{}+{}", parts.join("+"), key.name());
                match spec.parse::<global_hotkey::hotkey::HotKey>() {
                    Ok(_) => {
                        for o in (0..KEYS.len()).filter(|&o| o != which) {
                            if key_mut(c, o).eq_ignore_ascii_case(&spec) {
                                set_key(c, o, String::new());
                                self.record_error = Some(format!("{spec} moved from “{}”.", KEYS[o]));
                            }
                        }
                        set_key(c, which, spec);
                    }
                    Err(e) => self.record_error = Some(format!("{spec}: {e}")),
                }
                self.recording = None;
                return;
            }
        }
    }
}

fn set_key(c: &mut Config, which: usize, spec: String) {
    *key_mut(c, which) = spec;
}

fn split_list(s: &str, sep: char) -> Vec<String> {
    s.split(sep).map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_version_has_release_notes() {
        assert!(super::changelog().iter().any(|(v, items)| *v == super::VERSION && !items.is_empty()),
            "add a CHANGELOG.md entry for {}", super::VERSION);
    }
}

/// A copy button that works from Portal's child windows (egui's own copy can be lost there,
/// so this writes the pasteboard directly) and reads "Copied!" for 1.5 s after a press.
pub(crate) fn copy_button(ui: &mut Ui, label: &str, text: &str) {
    let id = ui.make_persistent_id(("copied", label));
    let now = ui.input(|i| i.time);
    let at: f64 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(f64::NEG_INFINITY);
    let fresh = now - at < 1.5;
    if ui.button(if fresh { "Copied!" } else { label }).clicked() {
        crate::snip::copy_path_text(ui.ctx(), text);
        ui.ctx().data_mut(|d| d.insert_temp(id, now));
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(1600));
    } else if fresh {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(1.5 - (now - at)));
    }
}
