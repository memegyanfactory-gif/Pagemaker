//! Visual design: a quiet, Figma-like interface. Neutral panels, one accent
//! colour, Inter for UI text, hairline borders, generous spacing.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, Vec2, Visuals,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub panel: Color32,
    pub canvas: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub hover: Color32,
    pub field: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub danger: Color32,
    pub warn: Color32,
    pub margin_guide: Color32,
    pub column_guide: Color32,
    pub bleed_guide: Color32,
    pub page_shadow: Color32,
}

pub const LIGHT: Palette = Palette {
    panel: Color32::from_rgb(255, 255, 255),
    canvas: Color32::from_rgb(242, 242, 242),
    border: Color32::from_rgb(230, 230, 230),
    text: Color32::from_rgb(30, 30, 30),
    muted: Color32::from_rgb(120, 120, 120),
    faint: Color32::from_rgb(178, 178, 178),
    hover: Color32::from_rgb(242, 242, 242),
    field: Color32::from_rgb(245, 245, 245),
    accent: Color32::from_rgb(13, 153, 255),
    accent_soft: Color32::from_rgb(229, 244, 255),
    danger: Color32::from_rgb(242, 72, 34),
    warn: Color32::from_rgb(255, 176, 32),
    margin_guide: Color32::from_rgba_unmultiplied_const(200, 80, 210, 170),
    column_guide: Color32::from_rgba_unmultiplied_const(120, 90, 230, 150),
    bleed_guide: Color32::from_rgba_unmultiplied_const(230, 60, 60, 150),
    page_shadow: Color32::from_rgba_premultiplied(0, 0, 0, 28),
};

pub const DARK: Palette = Palette {
    panel: Color32::from_rgb(44, 44, 44),
    canvas: Color32::from_rgb(30, 30, 30),
    border: Color32::from_rgb(64, 64, 64),
    text: Color32::from_rgb(238, 238, 238),
    muted: Color32::from_rgb(160, 160, 160),
    faint: Color32::from_rgb(110, 110, 110),
    hover: Color32::from_rgb(56, 56, 56),
    field: Color32::from_rgb(56, 56, 56),
    accent: Color32::from_rgb(13, 153, 255),
    accent_soft: Color32::from_rgb(22, 56, 82),
    danger: Color32::from_rgb(255, 100, 70),
    warn: Color32::from_rgb(255, 186, 60),
    margin_guide: Color32::from_rgba_unmultiplied_const(200, 80, 210, 170),
    column_guide: Color32::from_rgba_unmultiplied_const(120, 90, 230, 150),
    bleed_guide: Color32::from_rgba_unmultiplied_const(230, 60, 60, 150),
    page_shadow: Color32::from_rgba_premultiplied(0, 0, 0, 90),
};

pub const INTER_MEDIUM: &str = "inter-medium";

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "inter".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/inter-400-normal.ttf"
        ))),
    );
    fonts.font_data.insert(
        INTER_MEDIUM.into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../../assets/fonts/inter-500-normal.ttf"
        ))),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "inter".into());
    let mut medium = vec![INTER_MEDIUM.to_string()];
    medium.extend(
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default(),
    );
    fonts
        .families
        .insert(FontFamily::Name(INTER_MEDIUM.into()), medium);
    ctx.set_fonts(fonts);
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(INTER_MEDIUM.into()))
}

pub fn apply(ctx: &egui::Context, p: &Palette, dark: bool) {
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.panel_fill = p.panel;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.faint_bg_color = p.hover;
    v.override_text_color = Some(p.text);
    v.window_stroke = Stroke::new(1.0, p.border);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    let soft = Shadow {
        offset: [0, 4],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 90 } else { 30 }),
    };
    v.window_shadow = soft;
    v.popup_shadow = soft;
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.hyperlink_color = p.accent;

    let r = CornerRadius::same(5);
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    w.noninteractive.corner_radius = r;
    for (state, bg, stroke) in [
        (&mut w.inactive, p.field, Stroke::NONE),
        (&mut w.hovered, p.field, Stroke::new(1.0, p.border)),
        (&mut w.active, p.field, Stroke::new(1.0, p.accent)),
        (&mut w.open, p.field, Stroke::new(1.0, p.border)),
    ] {
        state.bg_fill = bg;
        state.weak_bg_fill = bg;
        state.bg_stroke = stroke;
        state.corner_radius = r;
        state.fg_stroke = Stroke::new(1.0, p.text);
        state.expansion = 0.0;
    }
    ctx.set_visuals(v);

    ctx.global_style_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, medium(13.0)),
            (TextStyle::Body, FontId::proportional(12.0)),
            (TextStyle::Button, FontId::proportional(12.0)),
            (TextStyle::Small, FontId::proportional(10.5)),
            (TextStyle::Monospace, FontId::monospace(11.5)),
        ]
        .into();
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(8.0, 4.0);
        s.spacing.interact_size = Vec2::new(40.0, 26.0);
        s.spacing.window_margin = Margin::same(12);
        s.spacing.menu_margin = Margin::same(6);
        s.interaction.selectable_labels = false;
    });
}
