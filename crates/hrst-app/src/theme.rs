//! Colours, letters and spacing, all in one place.

use eframe::egui::{
    self, Button, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin,
    Response, RichText, Shadow, Stroke, TextStyle, Ui, Visuals,
};
use std::path::PathBuf;
use std::sync::Arc;

/// Behind the 3D view and inside text boxes.
pub const BACK: Color32 = Color32::from_rgb(20, 22, 26);
pub const PANEL: Color32 = Color32::from_rgb(28, 31, 36);
/// Buttons, cards and what the client wrote.
pub const RAISED: Color32 = Color32::from_rgb(40, 44, 51);
pub const EDGE: Color32 = Color32::from_rgb(56, 61, 70);
pub const TEXT: Color32 = Color32::from_rgb(224, 226, 231);
pub const MUTED: Color32 = Color32::from_rgb(150, 157, 169);
/// Fired clay. Used for the main action and for whatever is selected.
pub const ACCENT: Color32 = Color32::from_rgb(228, 128, 82);
pub const GOOD: Color32 = Color32::from_rgb(116, 194, 138);
pub const BAD: Color32 = Color32::from_rgb(236, 112, 100);
pub const WARN: Color32 = Color32::from_rgb(230, 184, 92);

/// Semibold letters. egui only makes text brighter, not heavier.
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn apply(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.visuals = visuals();
        let plain = |size| FontId::new(size, FontFamily::Proportional);
        style.text_styles = [
            (TextStyle::Small, plain(12.0)),
            (TextStyle::Body, plain(14.0)),
            (TextStyle::Button, plain(14.0)),
            (TextStyle::Heading, bold(19.0)),
            (TextStyle::Monospace, FontId::new(13.0, FontFamily::Monospace)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = egui::vec2(8.0, 6.0);
        s.button_padding = egui::vec2(10.0, 5.0);
        s.interact_size.y = 26.0;
        s.menu_margin = Margin::same(6);
        s.window_margin = Margin::same(16);
        style.animation_time = 0.12;
    });
}

/// Windows' own letters, read from this computer, so the app looks at home.
/// Without them egui's built-in letters are used.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let folder = std::env::var_os("WINDIR").map(|d| PathBuf::from(d).join("Fonts"));
    let mut add = |name: &str, file: &str| {
        let bytes = folder.as_ref().and_then(|folder| std::fs::read(folder.join(file)).ok());
        let found = bytes.is_some();
        if let Some(bytes) = bytes {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
        }
        found
    };
    let (has_text, has_bold) = (add("ui", "segoeui.ttf"), add("ui bold", "seguisb.ttf"));
    let text = fonts.families.entry(FontFamily::Proportional).or_default();
    if has_text {
        text.insert(0, "ui".into());
    }
    let mut heavy = text.clone();
    if has_bold {
        heavy.insert(0, "ui bold".into());
    }
    fonts.families.insert(FontFamily::Name("bold".into()), heavy);
    fonts
}

fn visuals() -> Visuals {
    let mut v = Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.window_stroke = Stroke::new(1.0, EDGE);
    v.extreme_bg_color = BACK;
    v.faint_bg_color = RAISED;
    v.weak_text_color = Some(MUTED);
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = WARN;
    v.error_fg_color = BAD;
    v.selection.bg_fill = ACCENT.gamma_multiply(0.38);
    v.selection.stroke = Stroke::new(1.0, TEXT);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    let shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) };
    v.window_shadow = shadow;
    v.popup_shadow = shadow;
    v.slider_trailing_fill = true;

    let lit = Color32::from_rgb(52, 57, 66);
    let pressed = Color32::from_rgb(62, 68, 79);
    for (w, fill, edge, text) in [
        (&mut v.widgets.noninteractive, PANEL, EDGE, TEXT),
        (&mut v.widgets.inactive, RAISED, Color32::TRANSPARENT, TEXT),
        (&mut v.widgets.hovered, lit, EDGE, Color32::WHITE),
        (&mut v.widgets.active, pressed, EDGE, Color32::WHITE),
        (&mut v.widgets.open, lit, EDGE, TEXT),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0, edge);
        w.fg_stroke = Stroke::new(1.0, text);
        w.corner_radius = CornerRadius::same(6);
        w.expansion = 0.0;
    }
    v
}

/// The one button on a page that does the main thing.
pub fn primary(text: &str) -> Button<'static> {
    Button::new(RichText::new(text).font(bold(14.0)).color(BACK)).fill(ACCENT)
}

/// A small heading above a group of things.
pub fn caption(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).font(bold(12.5)).color(MUTED))
}

pub fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text).color(MUTED)
}

pub fn card() -> Frame {
    Frame::new().fill(RAISED).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(12, 10))
}
