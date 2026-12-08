//! Colours and type, matching scrub's "Dark Grey" (default) and "Light" skins.

use eframe::egui::{self, Color32, CornerRadius, FontId, Stroke, TextStyle};

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub panel: Color32,
    pub popup: Color32,
    pub text: Color32,
    pub text_weak: Color32,
    pub track: Color32,
    pub track_edge: Color32,
    pub accent: Color32,
    pub knob_hover: Color32,
    pub button: Color32,
    pub button_hover: Color32,
    /// Frame colour while capturing.
    pub watch: Color32,
    /// Frame colour while paused.
    pub paused: Color32,
    /// Messages and markers from the agent.
    pub agent: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const DARK: Theme = Theme {
    dark: true,
    panel: hex(0x262626),
    popup: hex(0x202020),
    text: hex(0xD7D7D7),
    text_weak: hex(0x8C8C8C),
    track: hex(0x1B1B1B),
    track_edge: hex(0x424242),
    accent: hex(0x5BA1E8),
    knob_hover: hex(0xFFFFFF),
    button: hex(0x3A3A3A),
    button_hover: hex(0x484848),
    watch: hex(0xFF453A),
    paused: hex(0x5BA1E8),
    agent: hex(0xFFD60A),
};

pub const LIGHT: Theme = Theme {
    dark: false,
    panel: hex(0xD8D4CC),
    popup: hex(0xE0DCD4),
    text: hex(0x33302B),
    text_weak: hex(0x66615A),
    track: hex(0xC2BDB4),
    track_edge: hex(0xA9A399),
    accent: hex(0x3E72B0),
    knob_hover: hex(0x1A1815),
    button: hex(0xCCC7BE),
    button_hover: hex(0xC1BCB2),
    watch: hex(0xD62F26),
    paused: hex(0x3E72B0),
    agent: hex(0xB58900),
};

pub fn get(name: &str) -> Theme {
    if name == "light" { LIGHT } else { DARK }
}

/// Push a theme into egui, the way scrub's `apply_raw` does.
pub fn apply(ctx: &egui::Context, t: &Theme) {
    let which = if t.dark { egui::Theme::Dark } else { egui::Theme::Light };
    ctx.set_theme(which);
    let mut style = (*ctx.style_of(which)).clone();
    style.text_styles = [
        // Nothing below 13pt: readable at a glance, friendly to low vision.
        (TextStyle::Body, FontId::proportional(15.0)),
        (TextStyle::Button, FontId::proportional(14.5)),
        (TextStyle::Small, FontId::proportional(13.0)),
        (TextStyle::Monospace, FontId::monospace(14.0)),
        (TextStyle::Heading, FontId::proportional(21.0)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(10.0, 7.0);
    style.spacing.button_padding = egui::vec2(10.0, 4.0);
    style.spacing.interact_size.y = 26.0;
    style.spacing.slider_width = 200.0;
    let v = &mut style.visuals;
    *v = if t.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = t.panel;
    v.window_fill = t.popup;
    v.extreme_bg_color = t.track;
    v.faint_bg_color = t.panel;
    v.window_stroke = Stroke::new(1.0, t.track_edge);
    v.window_corner_radius = CornerRadius::same(14);
    v.override_text_color = Some(t.text);
    v.hyperlink_color = t.accent;
    v.selection.bg_fill = t.accent.gamma_multiply(0.6);
    v.selection.stroke = Stroke::new(1.0, t.text);
    let w = &mut v.widgets;
    for (state, bg, fg) in [
        (&mut w.inactive, t.button, t.text),
        (&mut w.hovered, t.button_hover, t.knob_hover),
        (&mut w.active, t.button_hover, t.accent),
    ] {
        state.bg_fill = bg;
        state.weak_bg_fill = bg;
        state.fg_stroke = Stroke::new(1.5, fg);
        state.bg_stroke = Stroke::new(1.0, t.track_edge);
        state.corner_radius = CornerRadius::same(8);
    }
    w.noninteractive.bg_fill = t.panel;
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.track_edge);
    w.noninteractive.fg_stroke = Stroke::new(1.0, t.text);
    ctx.set_style_of(which, style);
}
