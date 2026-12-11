use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Style, Visuals};
use std::fs;
use std::sync::Arc;

pub const BG_VOID: Color32 = Color32::from_rgb(13, 15, 20);       // #0D0F14
pub const BG_RAIL: Color32 = Color32::from_rgb(17, 20, 28);       // #11141C
pub const BG_PANEL: Color32 = Color32::from_rgb(22, 27, 37);      // #161B25
pub const BG_ELEVATED: Color32 = Color32::from_rgb(30, 37, 52);   // #1E2534
pub const BORDER_HAIR: Color32 = Color32::from_rgb(42, 51, 70);   // #2A3346

pub const ACCENT_NITRO: Color32 = Color32::from_rgb(230, 57, 70); // #E63946
pub const ACCENT_COOL: Color32 = Color32::from_rgb(56, 189, 248); // #38BDF8
pub const ACCENT_OK: Color32 = Color32::from_rgb(34, 197, 94);    // #22C55E
pub const ACCENT_WARN: Color32 = Color32::from_rgb(245, 158, 11); // #F59E0B

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(241, 245, 249); // #F1F5F9
pub const TEXT_MUTED: Color32 = Color32::from_rgb(139, 151, 173);   // #8B97AD

pub fn temp_color(temp_c: f32) -> Color32 {
    if temp_c >= 85.0 {
        ACCENT_NITRO
    } else if temp_c >= 70.0 {
        ACCENT_WARN
    } else if temp_c >= 50.0 {
        ACCENT_COOL
    } else {
        ACCENT_OK
    }
}

pub fn apply_theme(ctx: &egui::Context) {
    load_system_fonts(ctx);

    let mut visuals = Visuals::dark();
    visuals.window_fill = BG_VOID;
    visuals.panel_fill = BG_VOID;
    visuals.faint_bg_color = BG_PANEL;
    visuals.extreme_bg_color = Color32::from_rgb(9, 11, 16);
    visuals.code_bg_color = Color32::from_rgb(11, 14, 20);
    visuals.override_text_color = Some(TEXT_PRIMARY);

    visuals.selection.bg_fill = ACCENT_NITRO.gamma_multiply(0.35);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_NITRO);

    visuals.widgets.noninteractive.bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.weak_bg_fill = BG_PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_HAIR);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    visuals.widgets.inactive.bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_HAIR);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(6);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(38, 47, 66);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(38, 47, 66);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_COOL);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(6);

    visuals.widgets.active.bg_fill = ACCENT_NITRO;
    visuals.widgets.active.weak_bg_fill = ACCENT_NITRO;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_NITRO);
    visuals.widgets.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(6);

    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_HAIR);
    visuals.window_corner_radius = CornerRadius::same(8);

    let mut style = Style {
        visuals,
        ..Default::default()
    };
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.slider_width = 220.0;
    ctx.set_style(style);
}

/// Loads crisp Unicode-complete system fonts (supports Vietnamese & English)
/// with graceful fallback to egui's built-in fonts.
fn load_system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    let sans_candidates = [
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/TTF/FiraSans-Regular.ttf",
        "/usr/share/fonts/TTF/Roboto-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    for path in sans_candidates {
        if let Ok(bytes) = fs::read(path) {
            fonts
                .font_data
                .insert("system_sans".to_owned(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "system_sans".to_owned());
            break;
        }
    }

    let mono_candidates = [
        "/usr/share/fonts/TTF/JetBrainsMonoNLNerdFontMono-Regular.ttf",
        "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
        "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    ];
    for path in mono_candidates {
        if let Ok(bytes) = fs::read(path) {
            fonts
                .font_data
                .insert("system_mono".to_owned(), Arc::new(FontData::from_owned(bytes)));
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "system_mono".to_owned());
            break;
        }
    }

    ctx.set_fonts(fonts);
}

pub fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_PANEL)
        .stroke(Stroke::new(1.0_f32, BORDER_HAIR))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(14))
}
