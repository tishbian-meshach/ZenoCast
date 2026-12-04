//! Zenocast design tokens and egui theme.
//!
//! A calm, near-neutral dark interface built for long live shows: low-contrast chrome so the
//! monitors carry the colour, one indigo accent for selection and focus, and the broadcast
//! tally convention for state (green = preview, red = program / on air, amber = warning).
//!
//! All UI colours live in this module; other files reference these tokens.

use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke, Style,
    TextStyle, Visuals,
};

// ── Surfaces (darkest → lightest) ───────────────────────────────────────────────
/// App backdrop, gutters between docked panels, monitor wells.
pub const SURFACE_0: Color32 = Color32::from_rgb(0x0B, 0x0C, 0x0E);
/// Panel background.
pub const SURFACE_1: Color32 = Color32::from_rgb(0x14, 0x15, 0x18);
/// Raised controls: inputs, buttons, list rows on hover.
pub const SURFACE_2: Color32 = Color32::from_rgb(0x1C, 0x1E, 0x22);
/// Hover / pressed controls.
pub const SURFACE_3: Color32 = Color32::from_rgb(0x26, 0x28, 0x2E);

/// Card background: between panel and control tones so controls and rails stay visible.
pub const CARD_BG: Color32 = Color32::from_rgb(0x18, 0x19, 0x1D);

/// Text field / inset background (slightly darker than panels, clearly bordered).
pub const INPUT_BG: Color32 = Color32::from_rgb(0x10, 0x11, 0x14);

/// Hairline borders.
pub const BORDER: Color32 = Color32::from_rgb(0x25, 0x27, 0x2D);
/// Stronger borders (focused inputs, popups).
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x34, 0x37, 0x3F);

// ── Text ──────────────────────────────────────────────────────────────────────
pub const TEXT: Color32 = Color32::from_rgb(0xE6, 0xE8, 0xEB);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x8B, 0x91, 0x9B);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x5B, 0x61, 0x6B);

// ── Semantic ──────────────────────────────────────────────────────────────────
/// Selection, focus and primary actions.
pub const ACCENT: Color32 = Color32::from_rgb(0x6D, 0x72, 0xF6);
/// Accent tint for selected rows.
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0x24, 0x26, 0x4A);
/// On-air / program tally / recording.
pub const RED_LIVE: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
/// Preview tally / healthy state.
pub const GREEN_OK: Color32 = Color32::from_rgb(0x22, 0xC5, 0x5E);
pub const AMBER_WARN: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);

// ── Utility ───────────────────────────────────────────────────────────────────
pub const TINT_NONE: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// Monitor well behind the program image (matches what is encoded: opaque black).
pub const MONITOR_BG: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);
/// Dimming layer behind modal dialogs.
pub const MODAL_SCRIM: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 130);
pub const TRANSPARENT: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 0);
pub const HOVER_OVERLAY: Color32 = Color32::from_rgba_premultiplied(18, 18, 20, 18);
pub const PRESS_OVERLAY: Color32 = Color32::from_rgba_premultiplied(34, 34, 38, 34);

// ── Spacing & sizing ──────────────────────────────────────────────────────────
pub const GRID_UNIT: f32 = 8.0;
pub const BORDER_WIDTH: f32 = 1.0;
pub const CORNER_RADIUS: f32 = 6.0;
pub const ROW_HEIGHT_LIST: f32 = 30.0;
pub const BUTTON_HEIGHT: f32 = 30.0;
pub const BUTTON_PADDING_H: f32 = 14.0;
pub const PANEL_PADDING: f32 = 10.0;

// Timeline lifecycle region tints.
pub const REGION_IN: Color32 = Color32::from_rgba_premultiplied(0x10, 0x16, 0x10, 60);
pub const REGION_LOOP: Color32 = Color32::from_rgba_premultiplied(0x14, 0x15, 0x2A, 60);
pub const REGION_OUT: Color32 = Color32::from_rgba_premultiplied(0x1A, 0x10, 0x10, 60);

/// Font family name of the semibold UI face (headings, buttons, labels that need weight).
pub const FONT_STRONG: &str = "Inter SemiBold";

thread_local! {
    /// Whether the current UI thread's context has the custom families loaded.
    static STRONG_READY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Proportional semibold font at `size` (falls back to the body face until fonts are loaded).
pub fn strong(size: f32) -> FontId {
    if STRONG_READY.with(|r| r.get()) {
        FontId::new(size, FontFamily::Name(FONT_STRONG.into()))
    } else {
        FontId::proportional(size)
    }
}

/// Converts a `zeno_core::Color` into an `egui::Color32`.
pub fn color_to_egui(c: zeno_core::Color) -> Color32 {
    Color32::from_rgba_premultiplied(
        (c.r.clamp(0.0, 1.0) * 255.0) as u8,
        (c.g.clamp(0.0, 1.0) * 255.0) as u8,
        (c.b.clamp(0.0, 1.0) * 255.0) as u8,
        (c.a.clamp(0.0, 1.0) * 255.0) as u8,
    )
}

/// egui font matching a graphics typeface (as `zeno_engine::render::fonts::font_for`
/// resolves it) at `em_px` pixels per em.
pub fn graphics_font(family: &str, weight: u16, em_px: f32) -> FontId {
    let face = match family {
        "Inter Medium" => "Inter Medium",
        "Inter SemiBold" => FONT_STRONG,
        "Inter Display Bold" | "Inter Bold" => "Inter Display Bold",
        "Inter Display Black" | "Inter Black" => "Inter Display Black",
        "Inter Regular" => "Inter Regular",
        _ => match weight {
            0..=449 => "Inter Regular",
            450..=549 => "Inter Medium",
            550..=649 => FONT_STRONG,
            650..=799 => "Inter Display Bold",
            _ => "Inter Display Black",
        },
    };
    // egui sizes fonts by ascent-to-descent height; Inter's is ~1.21 em, so scale up to
    // get the same em size the renderer uses.
    FontId::new((em_px * 1.21).max(1.0), FontFamily::Name(face.into()))
}

/// After Effects' blue for scrubbable values, timecode and the work area.
pub const VALUE_BLUE: Color32 = Color32::from_rgb(0x4C, 0x9A, 0xFF);

/// Timeline label colours (After Effects order: None, Red, Yellow, Aqua, Pink, Lavender,
/// Peach, Sea Foam, Blue, Green, Purple, Orange, Brown, Fuchsia, Cyan, Sandstone, Dark Green).
pub const LABEL_COLORS: [Color32; 17] = [
    Color32::from_rgb(0x55, 0x58, 0x60),
    Color32::from_rgb(0xB5, 0x38, 0x38),
    Color32::from_rgb(0xE4, 0xD8, 0x4C),
    Color32::from_rgb(0xA9, 0xCB, 0xC7),
    Color32::from_rgb(0xE5, 0xBC, 0xC9),
    Color32::from_rgb(0xA9, 0xA9, 0xCA),
    Color32::from_rgb(0xE7, 0xC1, 0x9E),
    Color32::from_rgb(0xB3, 0xC7, 0xB3),
    Color32::from_rgb(0x67, 0x7D, 0xE0),
    Color32::from_rgb(0x4A, 0xA4, 0x4C),
    Color32::from_rgb(0x8E, 0x2C, 0x9A),
    Color32::from_rgb(0xE8, 0x92, 0x0D),
    Color32::from_rgb(0x7F, 0x45, 0x2A),
    Color32::from_rgb(0xF4, 0x6D, 0xD6),
    Color32::from_rgb(0x3D, 0xA2, 0xA5),
    Color32::from_rgb(0xA8, 0x96, 0x77),
    Color32::from_rgb(0x1E, 0x40, 0x1E),
];

/// Label colour for a layer label index.
pub fn label_color(label: u8) -> Color32 {
    LABEL_COLORS[(label as usize).min(LABEL_COLORS.len() - 1)]
}

/// Straight-alpha RGBA (0..1) to `Color32`.
pub fn rgba_to_egui(c: [f32; 4]) -> Color32 {
    let u = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(u(c[0]), u(c[1]), u(c[2]), u(c[3]))
}

/// Converts an `egui::Color32` into a `zeno_core::Color`.
pub fn egui_to_color(c: Color32) -> zeno_core::Color {
    zeno_core::Color::rgba(
        c.r() as f32 / 255.0,
        c.g() as f32 / 255.0,
        c.b() as f32 / 255.0,
        c.a() as f32 / 255.0,
    )
}

/// Creates an `egui::Color32` with altered alpha channel.
pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Draws a transparency checkerboard inside `rect`.
pub fn paint_checkerboard(painter: &egui::Painter, rect: egui::Rect, cell_size: f32) {
    let cell_size = if cell_size <= 0.0 { 16.0 } else { cell_size };
    let clipped = painter.with_clip_rect(rect);
    clipped.rect_filled(rect, CornerRadius::ZERO, SURFACE_1);

    let cols = (rect.width() / cell_size).ceil() as usize;
    let rows = (rect.height() / cell_size).ceil() as usize;
    for row in 0..rows {
        for col in 0..cols {
            if (row + col) % 2 == 1 {
                let min = rect.min + egui::vec2(col as f32 * cell_size, row as f32 * cell_size);
                let cell = egui::Rect::from_min_size(min, egui::vec2(cell_size, cell_size))
                    .intersect(rect);
                if cell.width() > 0.0 && cell.height() > 0.0 {
                    clipped.rect_filled(cell, CornerRadius::ZERO, SURFACE_2);
                }
            }
        }
    }
}

/// Installs the bundled Inter typefaces as the UI fonts.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let faces: [(&str, &'static [u8]); 5] = [
        (
            "Inter",
            include_bytes!("../../../assets/fonts/Inter-Regular.ttf"),
        ),
        (
            "Inter Medium",
            include_bytes!("../../../assets/fonts/Inter-Medium.ttf"),
        ),
        (
            FONT_STRONG,
            include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf"),
        ),
        (
            "Inter Display Bold",
            include_bytes!("../../../assets/fonts/InterDisplay-Bold.ttf"),
        ),
        (
            "Inter Display Black",
            include_bytes!("../../../assets/fonts/InterDisplay-Black.ttf"),
        ),
    ];
    for (name, bytes) in faces {
        fonts.font_data.insert(
            name.to_owned(),
            std::sync::Arc::new(FontData::from_static(bytes)),
        );
    }
    // Body text uses Inter Medium: the regular weight looks thin on dark backgrounds at 13px.
    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    prop.insert(0, "Inter Medium".to_owned());
    let fallbacks: Vec<String> = prop.iter().skip(1).cloned().collect();
    let mut strong_family = vec![FONT_STRONG.to_owned()];
    strong_family.extend(fallbacks.iter().cloned());
    fonts
        .families
        .insert(FontFamily::Name(FONT_STRONG.into()), strong_family);
    let mut regular = vec!["Inter".to_owned()];
    regular.extend(fallbacks);
    fonts
        .families
        .insert(FontFamily::Name("Inter Regular".into()), regular.clone());
    // Graphics typefaces, so in-place editors can show text exactly as it renders.
    for face in ["Inter Medium", "Inter Display Bold", "Inter Display Black"] {
        let mut fam = vec![face.to_owned()];
        fam.extend(regular.iter().cloned());
        fonts.families.insert(FontFamily::Name(face.into()), fam);
    }
    ctx.set_fonts(fonts);
}

/// Applies the theme if this context does not have it yet (headless/test contexts).
/// Returns `false` when they were just installed and only become usable next pass.
pub fn ensure_fonts(ctx: &egui::Context) -> bool {
    let has = ctx.fonts(|f| f.families().contains(&FontFamily::Name(FONT_STRONG.into())));
    if !has {
        apply_theme(ctx);
    } else if ctx
        .style()
        .text_styles
        .get(&TextStyle::Heading)
        .map(|f| &f.family)
        != Some(&FontFamily::Name(FONT_STRONG.into()))
    {
        ctx.style_mut(|s| {
            s.text_styles.insert(
                TextStyle::Heading,
                FontId::new(15.0, FontFamily::Name(FONT_STRONG.into())),
            );
        });
    }
    STRONG_READY.with(|r| r.set(has));
    has
}

/// Applies the Zenocast theme (fonts, visuals, spacing) to an egui context.
pub fn apply_theme(ctx: &egui::Context) {
    install_fonts(ctx);

    let radius = CornerRadius::same(CORNER_RADIUS as u8);
    let mut v = Visuals::dark();
    v.panel_fill = SURFACE_1;
    v.window_fill = SURFACE_1;
    v.faint_bg_color = SURFACE_2;
    v.extreme_bg_color = INPUT_BG;
    v.code_bg_color = SURFACE_2;
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = AMBER_WARN;
    v.error_fg_color = RED_LIVE;
    v.window_stroke = Stroke::new(BORDER_WIDTH, BORDER_STRONG);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 32,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    v.popup_shadow = egui::epaint::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(120),
    };
    v.resize_corner_size = 10.0;
    v.collapsing_header_frame = false;
    v.indent_has_left_vline = false;
    v.striped = false;
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Circle;
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v.text_cursor.stroke = Stroke::new(2.0_f32, ACCENT);

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = SURFACE_1;
    w.noninteractive.weak_bg_fill = SURFACE_1;
    w.noninteractive.bg_stroke = Stroke::new(BORDER_WIDTH, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_MUTED);
    w.noninteractive.corner_radius = radius;

    w.inactive.bg_fill = SURFACE_2;
    w.inactive.weak_bg_fill = SURFACE_2;
    w.inactive.bg_stroke = Stroke::new(BORDER_WIDTH, BORDER_STRONG);
    w.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.inactive.corner_radius = radius;
    w.inactive.expansion = 0.0;

    w.hovered.bg_fill = SURFACE_3;
    w.hovered.weak_bg_fill = SURFACE_3;
    w.hovered.bg_stroke = Stroke::new(BORDER_WIDTH, BORDER_STRONG);
    w.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.hovered.corner_radius = radius;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = SURFACE_3;
    w.active.weak_bg_fill = SURFACE_3;
    w.active.bg_stroke = Stroke::new(BORDER_WIDTH, ACCENT);
    w.active.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.active.corner_radius = radius;
    w.active.expansion = 0.0;

    w.open.bg_fill = SURFACE_3;
    w.open.weak_bg_fill = SURFACE_3;
    w.open.bg_stroke = Stroke::new(BORDER_WIDTH, BORDER_STRONG);
    w.open.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.open.corner_radius = radius;

    v.selection.bg_fill = with_alpha(ACCENT, 110);
    v.selection.stroke = Stroke::new(1.0_f32, TEXT);

    let mut style = Style {
        visuals: v,
        ..Style::default()
    };
    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(8.0, 6.0);
    s.window_margin = Margin::same(16);
    s.menu_margin = Margin::same(6);
    s.button_padding = egui::vec2(12.0, 5.0);
    s.indent = 16.0;
    s.interact_size = egui::vec2(40.0, 26.0);
    s.slider_width = 140.0;
    s.slider_rail_height = 4.0;
    s.combo_width = 140.0;
    s.text_edit_width = 220.0;
    s.icon_width = 14.0;
    s.icon_width_inner = 8.0;
    s.icon_spacing = 6.0;
    s.tooltip_width = 320.0;
    s.menu_width = 220.0;
    s.combo_height = 260.0;

    let mut scroll = egui::style::ScrollStyle::floating();
    scroll.bar_width = 6.0;
    scroll.floating_allocated_width = 0.0;
    scroll.handle_min_length = 24.0;
    scroll.bar_inner_margin = 2.0;
    scroll.bar_outer_margin = 2.0;
    s.scroll = scroll;

    style.text_styles = [
        (TextStyle::Small, FontId::proportional(11.0)),
        (TextStyle::Body, FontId::proportional(13.0)),
        (TextStyle::Button, FontId::proportional(13.0)),
        (TextStyle::Heading, FontId::proportional(15.0)),
        (TextStyle::Monospace, FontId::monospace(12.0)),
    ]
    .into();
    style.interaction.tooltip_delay = 0.35;
    style.interaction.selectable_labels = false;
    style.animation_time = 0.12;
    ctx.set_style(style);
}

/// A rounded "card" frame used for grouped content inside panels.
pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD_BG)
        .stroke(Stroke::new(BORDER_WIDTH, BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
}

/// Small uppercase section caption ("SOURCES", "OUTPUT"…).
pub fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .font(strong(10.5))
            .color(TEXT_FAINT)
            .extra_letter_spacing(0.6),
    );
}

/// A pill-shaped status badge (e.g. LIVE, REC) at the current cursor position.
pub fn badge(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), strong(10.5), fg);
    let size = galley.size() + egui::vec2(14.0, 6.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same((size.y / 2.0) as u8), bg);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, fg);
    resp
}

/// A single-line text field with comfortable padding; `width` is the outer width,
/// including the inner margin, so `ui.available_width()` fits exactly.
pub fn text_field<'a>(text: &'a mut String, width: f32) -> egui::TextEdit<'a> {
    egui::TextEdit::singleline(text)
        .desired_width((width - 16.0).max(24.0))
        .margin(Margin::symmetric(8, 6))
}
