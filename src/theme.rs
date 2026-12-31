use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, RichText, Shadow, Stroke, Visuals};
use std::sync::Arc;

const FONT_AFACAD_SB: &[u8] = include_bytes!("../assets/fonts/AfacadFlux-SemiBold.ttf");
const FONT_INSTRUMENT_REG: &[u8] = include_bytes!("../assets/fonts/InstrumentSans-Regular.ttf");
const FONT_INSTRUMENT_SB: &[u8] = include_bytes!("../assets/fonts/InstrumentSans-SemiBold.ttf");
const FONT_SPLINE_MONO: &[u8] = include_bytes!("../assets/fonts/SplineSansMono-Regular.ttf");

#[derive(Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub bg_lowest: Color32,
    pub bg_window: Color32,
    pub bg_rail: Color32,
    pub bg_surface: Color32,
    pub bg_card: Color32,
    pub bg_card_hover: Color32,
    pub bg_card_active: Color32,
    pub bg_input: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub accent_soft: Color32,
    pub text_on_accent: Color32,
    pub danger: Color32,
    pub success: Color32,
    pub on_success: Color32,
    pub warning: Color32,
    pub bubble_in: Color32,
    pub bubble_out: Color32,
    pub text_on_bubble_out: Color32,
    pub shadow_color: Color32,
}

impl Palette {
    /// Exact RustLink Obsidian dark palette from rustlink_design_system.md
    pub fn dark() -> Self {
        Self {
            is_dark: true,
            bg_lowest: Color32::from_rgb(5, 5, 7),         // #050507
            bg_window: Color32::from_rgb(9, 9, 11),        // #09090B
            bg_rail: Color32::from_rgb(9, 9, 11),          // #09090B (calm seamless obsidian)
            bg_surface: Color32::from_rgb(16, 16, 20),     // #101014
            bg_card: Color32::from_rgb(22, 22, 27),        // #16161B
            bg_card_hover: Color32::from_rgb(30, 30, 36),  // #1E1E24
            bg_card_active: Color32::from_rgb(39, 39, 47), // #27272F
            bg_input: Color32::from_rgb(16, 16, 20),       // #101014
            border: Color32::from_rgb(39, 39, 47),         // #27272F
            text_primary: Color32::from_rgb(244, 244, 246),   // #F4F4F6 (>16:1 on obsidian)
            text_secondary: Color32::from_rgb(186, 188, 198), // #BABCC6 (~9.5:1 on cards)
            text_muted: Color32::from_rgb(148, 150, 162),     // #9496A2 (~5.9:1 on cards — WCAG AA)
            accent: Color32::from_rgb(172, 199, 255),         // #ACC7FF
            accent_hover: Color32::from_rgb(196, 216, 255),
            accent_soft: Color32::from_rgba_unmultiplied(172, 199, 255, 34),
            text_on_accent: Color32::from_rgb(0, 47, 104),    // #002F68
            danger: Color32::from_rgb(248, 113, 113),         // coral red
            success: Color32::from_rgb(34, 197, 94),          // #22C55E
            on_success: Color32::from_rgb(5, 46, 22),         // #052E16
            warning: Color32::from_rgb(245, 158, 11),         // #F59E0B
            bubble_in: Color32::from_rgb(22, 22, 27),         // #16161B
            bubble_out: Color32::from_rgb(172, 199, 255),     // #ACC7FF
            text_on_bubble_out: Color32::from_rgb(0, 47, 104), // #002F68
            shadow_color: Color32::from_rgba_unmultiplied(0, 0, 0, 140),
        }
    }

    /// Exact RustLink Obsidian light palette from rustlink_design_system.md
    pub fn light() -> Self {
        Self {
            is_dark: false,
            bg_lowest: Color32::from_rgb(236, 237, 248),
            bg_window: Color32::from_rgb(249, 249, 255),      // #F9F9FF
            bg_rail: Color32::from_rgb(242, 243, 253),        // #F2F3FD
            bg_surface: Color32::from_rgb(255, 255, 255),     // #FFFFFF
            bg_card: Color32::from_rgb(236, 237, 248),        // #ECEDF8
            bg_card_hover: Color32::from_rgb(230, 232, 242),  // #E6E8F2
            bg_card_active: Color32::from_rgb(224, 226, 236), // #E0E2EC
            bg_input: Color32::from_rgb(255, 255, 255),
            border: Color32::from_rgb(193, 198, 214),         // #C1C6D6
            text_primary: Color32::from_rgb(20, 24, 32),      // #141820
            text_secondary: Color32::from_rgb(56, 62, 76),    // #383E4C
            text_muted: Color32::from_rgb(84, 90, 106),       // #545A6A (~5.6:1 on cards — WCAG AA)
            accent: Color32::from_rgb(0, 89, 186),            // #0059BA
            accent_hover: Color32::from_rgb(13, 113, 230),    // #0D71E6
            accent_soft: Color32::from_rgba_unmultiplied(0, 89, 186, 24),
            text_on_accent: Color32::WHITE,
            danger: Color32::from_rgb(186, 26, 26),           // #BA1A1A
            success: Color32::from_rgb(22, 163, 74),
            on_success: Color32::WHITE,
            warning: Color32::from_rgb(180, 100, 0),
            bubble_in: Color32::from_rgb(236, 237, 248),
            bubble_out: Color32::from_rgb(0, 89, 186),
            text_on_bubble_out: Color32::WHITE,
            shadow_color: Color32::from_rgba_unmultiplied(0, 0, 0, 36),
        }
    }

    pub fn for_mode(is_dark: bool, wallpaper_tint: Option<[u8; 3]>) -> Self {
        let mut p = if is_dark { Self::dark() } else { Self::light() };
        if let Some([r, g, b]) = wallpaper_tint {
            // Very subtle tint so obsidian stays calm & black-first
            p.bg_rail = blend(p.bg_rail, Color32::from_rgb(r, g, b), if is_dark { 0.03 } else { 0.04 });
        }
        p
    }
}

pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let r = a.r() as f32 * (1.0 - t) + b.r() as f32 * t;
    let g = a.g() as f32 * (1.0 - t) + b.g() as f32 * t;
    let bl = a.b() as f32 * (1.0 - t) + b.b() as f32 * t;
    Color32::from_rgb(r as u8, g as u8, bl as u8)
}

pub fn heading(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text.into())
        .font(FontId::new(size, FontFamily::Name("heading".into())))
        .color(color)
}

pub fn semibold(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text.into())
        .font(FontId::new(size, FontFamily::Name("semibold".into())))
        .color(color)
}

pub fn mono(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text.into())
        .font(FontId::new(size, FontFamily::Monospace))
        .color(color)
}

pub fn install_fonts(ctx: &egui::Context) -> bool {
    let mut fonts = FontDefinitions::default();
    let mut has_fluent_icons = false;

    fonts.font_data.insert(
        "instrument_reg".into(),
        Arc::new(FontData::from_static(FONT_INSTRUMENT_REG)),
    );
    fonts.font_data.insert(
        "instrument_sb".into(),
        Arc::new(FontData::from_static(FONT_INSTRUMENT_SB)),
    );
    fonts.font_data.insert(
        "afacad_sb".into(),
        Arc::new(FontData::from_static(FONT_AFACAD_SB)),
    );
    fonts.font_data.insert(
        "spline_mono".into(),
        Arc::new(FontData::from_static(FONT_SPLINE_MONO)),
    );

    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "instrument_reg".into());
    fonts
        .families
        .entry(FontFamily::Name("semibold".into()))
        .or_default()
        .push("instrument_sb".into());
    fonts
        .families
        .entry(FontFamily::Name("heading".into()))
        .or_default()
        .push("afacad_sb".into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "spline_mono".into());

    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\SegoeIcons.ttf") {
        fonts.font_data.insert("segoe_icons".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Name("icons".into())).or_default().push("segoe_icons".into());
        fonts.families.entry(FontFamily::Proportional).or_default().push("segoe_icons".into());
        fonts.families.entry(FontFamily::Name("semibold".into())).or_default().push("segoe_icons".into());
        has_fluent_icons = true;
    } else if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segmdl2.ttf") {
        fonts.font_data.insert("segoe_mdl2".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Name("icons".into())).or_default().push("segoe_mdl2".into());
        fonts.families.entry(FontFamily::Proportional).or_default().push("segoe_mdl2".into());
        fonts.families.entry(FontFamily::Name("semibold".into())).or_default().push("segoe_mdl2".into());
        has_fluent_icons = true;
    }

    // Add Windows full-color emoji (COLR/CPAL via epaint `color_fonts`), symbol, and Indic script
    // fallbacks (Hindi/Gujarati/Tamil/etc. via Nirmala.ttc) RIGHT AFTER each family's primary font
    // (and BEFORE egui's bundled monochrome NotoEmoji-Regular!) so notifications, chats, contacts,
    // and titles render original full-color emoji and mobile scripts instead of tofu boxes (□),
    // while keeping Fluent UI icons intact in `icons`.
    let mut emoji_fallbacks: Vec<String> = Vec::new();
    for (name, path) in [
        ("segoe_emoji", r"C:\Windows\Fonts\seguiemj.ttf"),
        ("segoe_symbol", r"C:\Windows\Fonts\seguisym.ttf"),
        ("windows_nirmala", r"C:\Windows\Fonts\Nirmala.ttc"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(bytes)));
            emoji_fallbacks.push(name.into());
        }
    }
    for fam in [
        FontFamily::Proportional,
        FontFamily::Name("semibold".into()),
        FontFamily::Name("heading".into()),
        FontFamily::Monospace,
    ] {
        let entry = fonts.families.entry(fam).or_default();
        let insert_at = entry.len().min(1);
        for (i, fb) in emoji_fallbacks.iter().enumerate() {
            if !entry.iter().any(|x| x == fb) {
                entry.insert((insert_at + i).min(entry.len()), fb.clone());
            }
        }
    }

    // Keep egui's remaining bundled fallback fonts (e.g. NotoEmoji for missing codepoints) at the
    // tail of semibold/heading too, without duplicating entries.
    let prop_tail: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|n| n != "instrument_reg" && n != "segoe_icons" && n != "segoe_mdl2")
        .collect();
    for fam in [FontFamily::Name("semibold".into()), FontFamily::Name("heading".into())] {
        let entry = fonts.families.entry(fam).or_default();
        for fb in &prop_tail {
            if !entry.iter().any(|x| x == fb) {
                entry.push(fb.clone());
            }
        }
    }

    ctx.set_fonts(fonts);
    has_fluent_icons
}

pub fn apply_palette(ctx: &egui::Context, p: Palette) {
    let mut visuals = if p.is_dark { Visuals::dark() } else { Visuals::light() };
    visuals.window_fill = p.bg_surface;
    visuals.panel_fill = p.bg_window;
    visuals.extreme_bg_color = p.bg_input;
    visuals.faint_bg_color = p.bg_card;
    visuals.selection.bg_fill = p.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0, p.accent);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.window_shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: p.shadow_color,
    };
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);

    visuals.widgets.noninteractive.bg_fill = p.bg_surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);

    visuals.widgets.inactive.bg_fill = p.bg_card;
    visuals.widgets.inactive.weak_bg_fill = p.bg_card;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    visuals.widgets.hovered.bg_fill = p.bg_card_hover;
    visuals.widgets.hovered.weak_bg_fill = p.bg_card_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.text_muted);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    visuals.widgets.active.bg_fill = p.bg_card_active;
    visuals.widgets.active.weak_bg_fill = p.bg_card_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    ctx.set_visuals(visuals);
    ctx.global_style_mut(|s| {
        s.interaction.selectable_labels = false;
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::new(13.0, FontFamily::Name("semibold".into())));
        s.text_styles.insert(egui::TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace));
        s.text_styles.insert(egui::TextStyle::Heading, FontId::new(22.0, FontFamily::Name("heading".into())));
    });
}

pub fn card_frame(p: Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::same(14))
}

pub fn modal_frame(p: Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.bg_surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(egui::Margin::same(18))
        .shadow(Shadow {
            offset: [0, 10],
            blur: 32,
            spread: 0,
            color: p.shadow_color,
        })
}

/// Uniform height for single-row toolbar controls (buttons, search inputs, sort dropdowns).
pub const CONTROL_H: f32 = 34.0;

pub fn primary_button(ui: &mut egui::Ui, label: impl Into<String>, p: Palette) -> egui::Response {
    let text: String = label.into();
    let btn = egui::Button::new(semibold(text.clone(), 13.0, p.text_on_accent))
        .fill(p.accent)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(0.0, CONTROL_H));
    let resp = ui.add(btn);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text.clone()));
    resp
}

pub fn secondary_button(ui: &mut egui::Ui, label: impl Into<String>, p: Palette) -> egui::Response {
    let text: String = label.into();
    let btn = egui::Button::new(semibold(text.clone(), 13.0, p.text_primary))
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(0.0, CONTROL_H));
    let resp = ui.add(btn);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text.clone()));
    resp
}

pub fn danger_button(ui: &mut egui::Ui, label: impl Into<String>, p: Palette) -> egui::Response {
    let text: String = label.into();
    let btn = egui::Button::new(semibold(text.clone(), 13.0, p.danger))
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(0.0, CONTROL_H));
    let resp = ui.add(btn);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text.clone()));
    resp
}

#[allow(clippy::too_many_arguments)]
fn paint_icon_label_btn(
    ui: &mut egui::Ui,
    glyph: Option<&str>,
    fallback: &str,
    label: &str,
    has_icons: bool,
    bg: Color32,
    bg_hover: Color32,
    fg: Color32,
    border: Stroke,
    height: f32,
    pad_x: f32,
    icon_size: f32,
    text_size: f32,
    tooltip: Option<&str>,
) -> egui::Response {
    let icon_txt = glyph.map(|g| if has_icons { g } else { fallback });
    let icon_font = if has_icons {
        FontId::new(icon_size, FontFamily::Name("icons".into()))
    } else {
        FontId::new(text_size, FontFamily::Name("semibold".into()))
    };
    let text_font = FontId::new(text_size, FontFamily::Name("semibold".into()));

    let icon_g = icon_txt.map(|t| ui.painter().layout_no_wrap(t.to_string(), icon_font, fg));
    let text_g = ui.painter().layout_no_wrap(label.to_string(), text_font, fg);
    let gap = if icon_g.is_some() { 7.0 } else { 0.0 };
    let inner_w = icon_g.as_ref().map_or(0.0, |g| g.size().x) + gap + text_g.size().x;
    let total_w = inner_w + pad_x * 2.0;

    let (rect, resp) = ui.allocate_exact_size(egui::vec2(total_w, height), egui::Sense::click());
    let a11y = tooltip.unwrap_or(label);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, a11y));

    let fill = if resp.hovered() { bg_hover } else { bg };
    let stroke = if resp.hovered() && border != Stroke::NONE {
        Stroke::new(border.width, blend(border.color, fg, 0.25))
    } else {
        border
    };
    ui.painter().rect(rect, CornerRadius::same(8), fill, stroke, egui::StrokeKind::Inside);

    let mut x = rect.center().x - inner_w * 0.5;
    if let Some(ig) = icon_g {
        let w = ig.size().x;
        let iy = rect.center().y - ig.rect.center().y;
        ui.painter().galley(egui::pos2(x, iy), ig, fg);
        x += w + gap;
    }
    let ty = rect.center().y - text_g.rect.center().y;
    ui.painter().galley(egui::pos2(x, ty), text_g, fg);

    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if let Some(tip) = tooltip {
        resp.on_hover_text(tip)
    } else {
        resp
    }
}

pub fn primary_icon_button(
    ui: &mut egui::Ui,
    glyph: &str,
    fallback: &str,
    label: &str,
    has_icons: bool,
    p: Palette,
) -> egui::Response {
    paint_icon_label_btn(
        ui,
        Some(glyph),
        fallback,
        label,
        has_icons,
        p.accent,
        p.accent_hover,
        p.text_on_accent,
        Stroke::NONE,
        CONTROL_H,
        12.0,
        13.5,
        13.0,
        None,
    )
}

pub fn secondary_icon_button(
    ui: &mut egui::Ui,
    glyph: &str,
    fallback: &str,
    label: &str,
    has_icons: bool,
    p: Palette,
) -> egui::Response {
    paint_icon_label_btn(
        ui,
        Some(glyph),
        fallback,
        label,
        has_icons,
        p.bg_card,
        p.bg_card_hover,
        p.text_primary,
        Stroke::new(1.0, p.border),
        CONTROL_H,
        12.0,
        13.5,
        13.0,
        None,
    )
}

pub fn labeled_toolbar_btn(
    ui: &mut egui::Ui,
    glyph: &str,
    label: &str,
    active: bool,
    has_icons: bool,
    p: Palette,
    tooltip: &str,
) -> bool {
    let bg = if active { p.accent } else { p.bg_card };
    let bg_hover = if active { p.accent_hover } else { p.bg_card_hover };
    let fg = if active { p.text_on_accent } else { p.text_primary };
    let border = if active { Stroke::NONE } else { Stroke::new(1.0, p.border) };
    paint_icon_label_btn(
        ui,
        Some(glyph),
        "",
        label,
        has_icons,
        bg,
        bg_hover,
        fg,
        border,
        CONTROL_H,
        11.0,
        13.5,
        12.5,
        Some(tooltip),
    )
    .clicked()
}

pub fn status_pill(ui: &mut egui::Ui, label: &str, color: Color32) {
    let font = FontId::new(11.5, FontFamily::Name("semibold".into()));
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, color);
    let w = galley.size().x + 22.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 24.0), egui::Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same(12),
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 30),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 120)),
        egui::StrokeKind::Inside,
    );
    ui.painter().circle_filled(egui::pos2(rect.left() + 9.0, rect.center().y), 3.5, color);
    ui.painter().galley(
        egui::pos2(rect.left() + 16.0, rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
}

pub fn icon_square_btn(
    ui: &mut egui::Ui,
    glyph: &str,
    size: f32,
    active: bool,
    has_icons: bool,
    p: Palette,
    tooltip: &str,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tooltip));
    let bg = if active {
        if resp.hovered() { p.accent_hover } else { p.accent }
    } else if resp.hovered() {
        p.bg_card_hover
    } else {
        p.bg_surface
    };
    let fg = if active { p.text_on_accent } else { p.text_primary };
    let border = if active { Stroke::NONE } else { Stroke::new(1.0, p.border) };
    ui.painter().rect(rect, CornerRadius::same(8), bg, border, egui::StrokeKind::Inside);
    let txt = if has_icons { glyph.to_string() } else { "?".into() };
    let font = if has_icons {
        FontId::new(14.5, FontFamily::Name("icons".into()))
    } else {
        FontId::proportional(13.0)
    };
    let galley = ui.painter().layout_no_wrap(txt, font, fg);
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tooltip).clicked()
}

pub fn fluent_toggle(ui: &mut egui::Ui, value: &mut bool, p: Palette) -> egui::Response {
    let desired_size = egui::vec2(40.0, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, egui::Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }

    let t = ui.ctx().animate_bool_responsive(response.id, *value);
    let fill = if *value {
        if response.hovered() { p.accent_hover } else { p.accent }
    } else if response.hovered() {
        p.bg_card_active
    } else {
        p.bg_card_hover
    };
    let stroke = if *value {
        Stroke::NONE
    } else {
        Stroke::new(1.0, p.border)
    };
    ui.painter().rect(rect, CornerRadius::same(11), fill, stroke, egui::StrokeKind::Inside);

    let thumb_x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    let thumb_r = if response.is_pointer_button_down_on() { 7.2 } else { 6.6 };
    let thumb_color = if *value { p.text_on_accent } else { p.text_secondary };
    ui.painter().circle_filled(egui::pos2(thumb_x, rect.center().y), thumb_r, thumb_color);

    response
}

pub fn setting_toggle_row(
    ui: &mut egui::Ui,
    title: &str,
    description: &str,
    value: &mut bool,
    p: Palette,
) -> bool {
    let mut changed = false;
    card_frame(p).inner_margin(egui::Margin::symmetric(16, 13)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_max_width((ui.available_width() - 62.0).max(160.0));
                ui.label(semibold(title, 13.5, p.text_primary));
                if !description.is_empty() {
                    ui.label(RichText::new(description).size(12.0).color(p.text_secondary));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if fluent_toggle(ui, value, p).changed() {
                    changed = true;
                }
            });
        });
    });
    changed
}

pub fn badge_pill(ui: &mut egui::Ui, count: u32, p: Palette) {
    if count == 0 {
        return;
    }
    let text = if count > 99 { "99+".to_string() } else { count.to_string() };
    let font = FontId::new(11.5, FontFamily::Name("semibold".into()));
    let galley = ui.painter().layout_no_wrap(text, font, p.text_on_accent);
    let w = (galley.size().x + 10.0).max(20.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 19.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(9), p.accent);
    ui.painter().galley(
        rect.center() - galley.size() * 0.5,
        galley,
        p.text_on_accent,
    );
}

pub fn muted_badge_pill(ui: &mut egui::Ui, count: u32, p: Palette) {
    if count == 0 {
        return;
    }
    let text = if count > 99 { "99+".to_string() } else { count.to_string() };
    let font = FontId::new(11.5, FontFamily::Name("semibold".into()));
    let galley = ui.painter().layout_no_wrap(text, font, p.text_primary);
    let w = (galley.size().x + 10.0).max(20.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 19.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(9), p.bg_card_active);
    ui.painter().galley(
        rect.center() - galley.size() * 0.5,
        galley,
        p.text_primary,
    );
}

pub fn search_input(ui: &mut egui::Ui, value: &mut String, hint: &str, p: Palette) -> egui::Response {
    search_input_sized(ui, value, hint, ui.available_width(), p)
}

pub fn search_input_sized(
    ui: &mut egui::Ui,
    value: &mut String,
    hint: &str,
    width: f32,
    p: Palette,
) -> egui::Response {
    let outer_w = width.max(80.0);
    let inner_w = (outer_w - 22.0).max(40.0);
    egui::Frame::new()
        .fill(p.bg_input)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 0))
        .show(ui, |ui| {
            ui.set_min_height(CONTROL_H - 2.0);
            ui.set_max_height(CONTROL_H - 2.0);
            ui.allocate_ui_with_layout(
                egui::vec2(inner_w, CONTROL_H - 2.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(RichText::new("\u{E721}").size(12.5).color(p.text_muted));
                    let edit_w = (ui.available_width()).max(20.0);
                    ui.add(
                        egui::TextEdit::singleline(value)
                            .frame(egui::Frame::NONE)
                            .hint_text(hint)
                            .align(egui::Align2::LEFT_CENTER)
                            .desired_width(edit_w),
                    )
                },
            )
            .inner
        })
        .inner
}

/// Uniform 32px-tall dropdown matching `secondary_button` and `search_input`.
pub fn sort_combo<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id_salt: &str,
    current: &mut T,
    options: &[T],
    label_of: impl Fn(T) -> &'static str,
    width: f32,
    p: Palette,
) {
    ui.scope(|ui| {
        let s = ui.style_mut();
        s.spacing.interact_size.y = CONTROL_H;
        s.spacing.button_padding = egui::vec2(10.0, 0.0);
        s.visuals.widgets.inactive.bg_fill = p.bg_card;
        s.visuals.widgets.inactive.weak_bg_fill = p.bg_card;
        s.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
        s.visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
        s.visuals.widgets.hovered.bg_fill = p.bg_card_hover;
        s.visuals.widgets.hovered.weak_bg_fill = p.bg_card_hover;
        s.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.text_muted);
        s.visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
        s.visuals.widgets.active.bg_fill = p.bg_card_active;
        s.visuals.widgets.active.weak_bg_fill = p.bg_card_active;
        s.visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
        s.visuals.widgets.active.corner_radius = CornerRadius::same(8);

        egui::ComboBox::from_id_salt(id_salt)
            .selected_text(semibold(label_of(*current), 13.0, p.text_primary))
            .width(width)
            .show_ui(ui, |ui| {
                for &opt in options {
                    ui.selectable_value(current, opt, semibold(label_of(opt), 13.0, p.text_primary));
                }
            });
    });
}

pub fn avatar_circle(ui: &mut egui::Ui, initials: &str, bg: Color32, fg: Color32, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), size * 0.5, bg);
    let clean: String = initials.chars().filter(|c| !c.is_control()).take(2).collect();
    let mut font_size = size * 0.34;
    let mut galley = ui.painter().layout_no_wrap(
        clean.clone(),
        FontId::new(font_size, FontFamily::Name("semibold".into())),
        fg,
    );
    let max_w = size * 0.72;
    if galley.size().x > max_w {
        font_size *= max_w / galley.size().x.max(1.0);
        galley = ui.painter().layout_no_wrap(
            clean,
            FontId::new(font_size, FontFamily::Name("semibold".into())),
            fg,
        );
    }
    let pos = rect.center() - galley.rect.center().to_vec2();
    ui.painter().galley(pos, galley, fg);
}

pub fn contact_avatar_colors(raw: [u8; 3], p: Palette, highlighted: bool) -> (Color32, Color32) {
    if highlighted {
        (p.accent, p.text_on_accent)
    } else if p.is_dark {
        // Muted calm tinted avatar for Obsidian aesthetic
        let c = Color32::from_rgb(raw[0], raw[1], raw[2]);
        (blend(Color32::from_rgb(24, 24, 30), c, 0.28), blend(Color32::WHITE, c, 0.28))
    } else {
        (Color32::from_rgb(raw[0], raw[1], raw[2]), Color32::WHITE)
    }
}

pub fn initials_for(name: &str) -> String {
    let words: Vec<String> = name
        .split_whitespace()
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>())
        .filter(|w| !w.is_empty())
        .collect();
    match words.len() {
        0 => {
            let fallback: String = name.chars().filter(|c| !c.is_whitespace() && !c.is_control()).take(2).collect();
            if fallback.is_empty() { "?".into() } else { fallback.to_uppercase() }
        }
        1 => words[0].chars().take(2).collect::<String>().to_uppercase(),
        _ => {
            let mut s = String::new();
            if let Some(c) = words[0].chars().next() {
                s.push(c);
            }
            if let Some(c) = words[words.len() - 1].chars().next() {
                s.push(c);
            }
            s.to_uppercase()
        }
    }
}

pub fn segmented_pill<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    current: &mut T,
    items: &[(T, &str)],
    p: Palette,
) -> bool {
    let mut changed = false;
    let gap = 6.0;
    let pad_x = 12.0;
    let btn_h = CONTROL_H;
    let font = FontId::new(12.5, FontFamily::Name("semibold".into()));

    let widths: Vec<f32> = items
        .iter()
        .map(|(_, lbl)| {
            let g = ui.painter().layout_no_wrap((*lbl).to_string(), font.clone(), p.text_primary);
            (g.size().x + pad_x * 2.0).max(52.0)
        })
        .collect();
    let total_w: f32 = widths.iter().sum::<f32>() + gap * (items.len().saturating_sub(1) as f32);

    ui.allocate_ui_with_layout(
        egui::vec2(total_w, btn_h),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (idx, &(val, lbl)) in items.iter().enumerate() {
                let active = *current == val;
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(widths[idx], btn_h), egui::Sense::click());
                let fill = if active {
                    if resp.hovered() { p.accent_hover } else { p.accent }
                } else if resp.hovered() {
                    p.bg_card_hover
                } else {
                    p.bg_card
                };
                let stroke = if active {
                    Stroke::NONE
                } else {
                    Stroke::new(1.0, p.border)
                };
                let fg = if active { p.text_on_accent } else { p.text_primary };
                ui.painter().rect(rect, CornerRadius::same(8), fill, stroke, egui::StrokeKind::Inside);
                let g = ui.painter().layout_no_wrap(lbl.to_string(), font.clone(), fg);
                ui.painter().galley(rect.center() - g.size() * 0.5, g, fg);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && *current != val {
                    *current = val;
                    changed = true;
                }
            }
        },
    );
    changed
}
