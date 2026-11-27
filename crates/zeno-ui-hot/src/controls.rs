//! Shared form controls: property labels, checkboxes, segmented pickers, keyframe toggles
//! and the transform editor used by both the Studio and the Overlay Editor.

use egui::{vec2, Align2, CornerRadius, DragValue, Response, RichText, Sense, Stroke, Ui};

use crate::icon::{paint_lucide_icon, IconButton, IconKind};
use crate::theme::{
    strong, ACCENT, BORDER, BORDER_STRONG, INPUT_BG, SURFACE_3, TEXT, TEXT_FAINT,
    TEXT_MUTED, TRANSPARENT,
};

/// Width of the label column in property panels.
pub const PROP_LABEL_W: f32 = 88.0;

/// Fixed-width, left-aligned property label.
pub fn prop_label(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(PROP_LABEL_W, 24.0), Sense::hover());
    ui.painter().text(
        r.left_center(),
        Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(12.5),
        TEXT_MUTED,
    );
}

/// Small axis letter ("X", "Y"…) placed before a numeric field.
pub fn axis_label(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(12.0, 24.0), Sense::hover());
    ui.painter()
        .text(r.center(), Align2::CENTER_CENTER, text, strong(11.0), TEXT_FAINT);
}

/// A square checkbox with a check mark (egui's default renders round at our radius).
pub fn check(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    let font = egui::FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), TEXT);
    let w = 16.0 + if label.is_empty() { 0.0 } else { 8.0 + galley.size().x };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
    if resp.clicked() {
        *value = !*value;
        resp.mark_changed();
    }
    let boxr = egui::Rect::from_min_size(rect.left_center() - vec2(0.0, 8.0), vec2(16.0, 16.0));
    let p = ui.painter();
    if *value {
        p.rect_filled(boxr, CornerRadius::same(4), ACCENT);
        let a = boxr.left_center() + vec2(3.5, 0.5);
        let b = boxr.center_bottom() + vec2(-1.0, -4.0);
        let c = boxr.right_top() + vec2(-3.5, 4.5);
        let st = Stroke::new(1.8_f32, TEXT);
        p.line_segment([a, b], st);
        p.line_segment([b, c], st);
    } else {
        p.rect(
            boxr,
            CornerRadius::same(4),
            INPUT_BG,
            Stroke::new(1.0_f32, if resp.hovered() { TEXT_MUTED } else { BORDER_STRONG }),
            egui::StrokeKind::Inside,
        );
    }
    if !label.is_empty() {
        p.galley(
            egui::pos2(boxr.max.x + 8.0, rect.center().y - galley.size().y / 2.0),
            galley,
            TEXT,
        );
    }
    resp
}

/// Segmented picker; returns `true` when the selection changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, current: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    let font = egui::FontId::proportional(12.0);
    let widest = options
        .iter()
        .map(|(_, l)| {
            ui.fonts(|f| f.layout_no_wrap(l.to_string(), font.clone(), TEXT).size().x)
        })
        .fold(0.0_f32, f32::max);
    let seg_w = (widest + 24.0).max(64.0);
    let (rect, _) = ui.allocate_exact_size(
        vec2(seg_w * options.len() as f32 + 4.0, 28.0),
        Sense::hover(),
    );
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        INPUT_BG,
        Stroke::new(1.0_f32, BORDER),
        egui::StrokeKind::Inside,
    );
    for (i, (value, label)) in options.iter().enumerate() {
        let r = egui::Rect::from_min_size(
            rect.min + vec2(2.0 + i as f32 * seg_w, 2.0),
            vec2(seg_w, 24.0),
        );
        let resp = ui.interact(r, ui.id().with(("seg", i, *label)), Sense::click());
        let active = *current == *value;
        if active {
            ui.painter().rect_filled(r, CornerRadius::same(5), SURFACE_3);
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(r, CornerRadius::same(5), crate::theme::with_alpha(SURFACE_3, 120));
        }
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            *label,
            egui::FontId::proportional(12.0),
            if active { TEXT } else { TEXT_MUTED },
        );
        if resp.clicked() && !active {
            *current = *value;
            changed = true;
        }
    }
    changed
}

/// Keyframe toggle: a diamond, filled when the property is animated.
pub fn keyframe_button(ui: &mut Ui, animated: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(20.0, 24.0), Sense::click());
    let c = rect.center();
    let r = if resp.hovered() { 5.5 } else { 5.0 };
    let pts = vec![
        c + vec2(0.0, -r),
        c + vec2(r, 0.0),
        c + vec2(0.0, r),
        c + vec2(-r, 0.0),
    ];
    let color = if animated { ACCENT } else if resp.hovered() { TEXT } else { TEXT_FAINT };
    ui.painter().add(egui::Shape::convex_polygon(
        pts,
        if animated { color } else { TRANSPARENT },
        Stroke::new(1.3_f32, color),
    ));
    resp.on_hover_text(if animated {
        "Animated: add a keyframe at the playhead"
    } else {
        "Add a keyframe at the playhead"
    })
}

/// A numeric field showing an axis letter inside its frame, design-tool style.
pub fn number_field(
    ui: &mut Ui,
    letter: &str,
    value: &mut f32,
    width: f32,
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) -> Response {
    let frame = egui::Frame::new()
        .fill(INPUT_BG)
        .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(6, 0));
    frame
        .show(ui, |ui| {
            ui.set_width(width - 14.0);
            ui.set_height(26.0);
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                ui.label(RichText::new(letter).font(strong(11.0)).color(TEXT_FAINT));
                let v = &mut ui.visuals_mut().widgets;
                for w in [&mut v.inactive, &mut v.hovered, &mut v.active] {
                    w.bg_fill = TRANSPARENT;
                    w.weak_bg_fill = TRANSPARENT;
                    w.bg_stroke = Stroke::NONE;
                }
                ui.add_sized(
                    vec2(ui.available_width(), 22.0),
                    DragValue::new(value)
                        .speed(speed)
                        .range(range)
                        .suffix(suffix)
                        .max_decimals(1),
                )
            })
            .inner
        })
        .inner
}

/// Result of [`transform_editor`].
#[derive(Debug, Default, Clone, Copy)]
pub struct TransformEdit {
    /// Any value changed this frame.
    pub changed: bool,
    /// A drag or edit started (take an undo snapshot).
    pub began: bool,
}

/// Position / size / rotation editor with an aspect-ratio lock.
pub fn transform_editor(
    ui: &mut Ui,
    id: impl std::hash::Hash,
    x: &mut f32,
    y: &mut f32,
    w: &mut f32,
    h: &mut f32,
    rotation: &mut f32,
) -> TransformEdit {
    let mut out = TransformEdit::default();
    let lock_id = ui.id().with(("aspect_lock", id));
    let mut locked: bool = ui.data(|d| d.get_temp(lock_id).unwrap_or(false));
    let avail = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    let field_w = ((avail - PROP_LABEL_W - 26.0 - 3.0 * gap) / 2.0).max(56.0);
    let track = |resp: Response, out: &mut TransformEdit| {
        out.began |= resp.drag_started() || resp.gained_focus();
        out.changed |= resp.changed();
    };

    ui.horizontal(|ui| {
        prop_label(ui, "Position");
        track(number_field(ui, "X", x, field_w, 1.0, -100_000.0..=100_000.0, ""), &mut out);
        track(number_field(ui, "Y", y, field_w, 1.0, -100_000.0..=100_000.0, ""), &mut out);
    });
    ui.horizontal(|ui| {
        prop_label(ui, "Size");
        let (ow, oh) = (*w, *h);
        let rw = number_field(ui, "W", w, field_w, 1.0, 1.0..=16_384.0, "");
        let rh = number_field(ui, "H", h, field_w, 1.0, 1.0..=16_384.0, "");
        if locked && ow > 0.0 && oh > 0.0 {
            if rw.changed() {
                *h = (*w * oh / ow).max(1.0);
            } else if rh.changed() {
                *w = (*h * ow / oh).max(1.0);
            }
        }
        track(rw, &mut out);
        track(rh, &mut out);
        let lock = IconButton::new(if locked { IconKind::Lock } else { IconKind::Unlock })
            .ghost(true)
            .size(vec2(26.0, 26.0))
            .selected(locked)
            .tooltip(if locked { "Aspect ratio locked" } else { "Lock aspect ratio" })
            .show(ui);
        if lock.clicked() {
            locked = !locked;
            ui.data_mut(|d| d.insert_temp(lock_id, locked));
        }
    });
    ui.horizontal(|ui| {
        prop_label(ui, "Rotation");
        track(number_field(ui, "", rotation, field_w, 0.5, -3600.0..=3600.0, "°"), &mut out);
        if *rotation != 0.0
            && IconButton::new(IconKind::RotateCcw)
                .ghost(true)
                .size(vec2(26.0, 26.0))
                .tooltip("Reset rotation")
                .show(ui)
                .clicked()
        {
            *rotation = 0.0;
            out.began = true;
            out.changed = true;
        }
    });
    out
}

/// A small search field with a leading magnifier icon.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    // One framed box with the magnifier inside, like a native search field.
    let id = ui.next_auto_id();
    let focused = ui.memory(|m| m.has_focus(id));
    egui::Frame::new()
        .fill(INPUT_BG)
        .stroke(Stroke::new(1.0_f32, if focused { ACCENT } else { BORDER_STRONG }))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 0))
        .show(ui, |ui| {
            ui.set_width(width - 16.0);
            ui.set_height(30.0);
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_lucide_icon(
                    ui.painter(),
                    IconKind::Search,
                    r,
                    Stroke::new(1.5_f32, TEXT_FAINT),
                );
                ui.add(
                    egui::TextEdit::singleline(text)
                        .id(id)
                        .hint_text(hint)
                        .frame(false)
                        .margin(egui::Margin::symmetric(0, 4))
                        .desired_width(ui.available_width()),
                )
            })
            .inner
        })
        .inner
}

/// One field of a [`vector_row`].
pub struct Field<'a> {
    pub letter: &'a str,
    pub value: &'a mut f32,
    pub speed: f64,
    pub range: std::ops::RangeInclusive<f32>,
    pub suffix: &'a str,
}

impl<'a> Field<'a> {
    pub fn new(letter: &'a str, value: &'a mut f32) -> Self {
        Self {
            letter,
            value,
            speed: 1.0,
            range: -100_000.0..=100_000.0,
            suffix: "",
        }
    }
    pub fn speed(mut self, speed: f64) -> Self {
        self.speed = speed;
        self
    }
    pub fn range(mut self, range: std::ops::RangeInclusive<f32>) -> Self {
        self.range = range;
        self
    }
    pub fn suffix(mut self, suffix: &'a str) -> Self {
        self.suffix = suffix;
        self
    }
}

/// A keyframeable property row: keyframe diamond, label, and equal-width numeric fields
/// that always fit the available width. Returns (keyframe clicked, value changed).
pub fn vector_row(ui: &mut Ui, animated: bool, label: &str, fields: Vec<Field>) -> (bool, bool) {
    let mut key = false;
    let mut changed = false;
    ui.horizontal(|ui| {
        key = keyframe_button(ui, animated).clicked();
        prop_label(ui, label);
        let n = fields.len().max(1) as f32;
        let gap = ui.spacing().item_spacing.x;
        let w = ((ui.available_width() - gap * (n - 1.0)) / n).clamp(52.0, 120.0);
        for f in fields {
            changed |= number_field(ui, f.letter, f.value, w, f.speed, f.range, f.suffix).changed();
        }
    });
    (key, changed)
}

/// Label column for dialogs (wider than property panels).
pub fn dialog_label(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(130.0, 26.0), Sense::hover());
    ui.painter().text(
        r.left_center(),
        Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(13.0),
        TEXT_MUTED,
    );
}

/// How the text being edited is drawn, so the editor looks like the graphic itself.
#[derive(Clone, Debug)]
pub struct InlineStyle {
    pub family: String,
    pub weight: u16,
    /// Font size on screen, in em pixels (already multiplied by the view zoom).
    pub size_px: f32,
    pub color: egui::Color32,
    pub align: egui::Align,
    /// Shrink to fit and centre vertically in the box, like Studio text sources.
    pub fit_box: bool,
}

impl InlineStyle {
    /// Plain UI text (names, labels).
    pub fn ui() -> Self {
        Self {
            family: "Inter Medium".into(),
            weight: 500,
            size_px: 13.0,
            color: TEXT,
            align: egui::Align::Min,
            fit_box: false,
        }
    }
}

/// State of an in-place text edit, kept in egui temp memory under the caller's key.
#[derive(Clone)]
struct InlineText {
    target: String,
    buffer: String,
    rect: egui::Rect,
    style: InlineStyle,
    focused_once: bool,
}

/// Outcome of [`inline_text_editor`] for one frame.
pub enum InlineEdit {
    /// Nothing is being edited under this key.
    Idle,
    /// The editor is open.
    Editing,
    /// The operator confirmed: `(target id, new text)`.
    Commit(String, String),
    /// The operator cancelled.
    Cancel,
}

/// Starts editing `text` of `target` in place over `rect` (screen space).
pub fn begin_inline_edit(
    ctx: &egui::Context,
    key: &str,
    target: &str,
    text: &str,
    rect: egui::Rect,
    style: InlineStyle,
) {
    ctx.data_mut(|d| {
        d.insert_temp(
            egui::Id::new(key),
            InlineText {
                target: target.to_string(),
                buffer: text.to_string(),
                rect,
                style,
                focused_once: false,
            },
        )
    });
}

/// True while any in-place editor was open last frame (studio shortcuts pause meanwhile).
pub fn inline_edit_active(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<u64>(egui::Id::new("zc_inline_active")))
        .is_some_and(|frame| frame + 1 >= ctx.cumulative_pass_nr())
}

/// Draws the in-place editor for `key` over the item, in the item's own typeface, size,
/// colour and alignment. Enter commits, Shift+Enter adds a line, Esc cancels, clicking
/// elsewhere commits.
pub fn inline_text_editor(ctx: &egui::Context, key: &str) -> InlineEdit {
    let id = egui::Id::new(key);
    let Some(mut st) = ctx.data(|d| d.get_temp::<InlineText>(id)) else {
        return InlineEdit::Idle;
    };
    let edit_id = id.with("edit");
    let has_focus = ctx.memory(|m| m.has_focus(edit_id));
    let mut result = InlineEdit::Editing;
    if has_focus {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            result = InlineEdit::Cancel;
        } else if ctx.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift) {
            ctx.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(e, egui::Event::Key { key: egui::Key::Enter, .. })
                })
            });
            result = InlineEdit::Commit(st.target.clone(), st.buffer.clone());
        }
    }
    if matches!(result, InlineEdit::Editing) {
        let rect = st.rect;
        let style = st.style.clone();
        // Same margin and shrink-to-fit rule as the text source rasteriser.
        let margin = if style.fit_box {
            (style.size_px * 0.15).clamp(2.0, 24.0)
        } else {
            0.0
        };
        let avail = (rect.size() - vec2(2.0 * margin, 2.0 * margin)).max(vec2(8.0, 8.0));
        let mut font = crate::theme::graphics_font(&style.family, style.weight, style.size_px);
        let measure = |font: &egui::FontId, text: &str| {
            ctx.fonts(|f| {
                f.layout_no_wrap(
                    if text.is_empty() { " ".into() } else { text.to_string() },
                    font.clone(),
                    style.color,
                )
                .size()
            })
        };
        if style.fit_box {
            let sz = measure(&font, &st.buffer);
            let fit = (avail.x / sz.x.max(1.0)).min(avail.y / sz.y.max(1.0)).min(1.0);
            font.size *= fit;
        }
        let text_size = measure(&font, &st.buffer);
        let text_h = text_size.y;
        // Lines only break where the text has newlines, as in the renderer.
        let edit_w = avail.x.max(text_size.x + 4.0);
        let top_pad = if style.fit_box {
            ((rect.height() - text_h) / 2.0).max(0.0)
        } else {
            0.0
        };

        egui::Area::new(id.with("area"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(rect.size());
                // Dim the rendered graphic underneath so only the editable copy reads.
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(2),
                    crate::theme::with_alpha(crate::theme::MONITOR_BG, 238),
                );
                ui.painter().rect_stroke(
                    rect.expand(1.0),
                    CornerRadius::same(2),
                    Stroke::new(1.5_f32, ACCENT),
                    egui::StrokeKind::Outside,
                );
                let inner = egui::Rect::from_min_size(
                    rect.min + vec2(margin, top_pad),
                    vec2(edit_w, (rect.height() - top_pad).max(text_h)),
                );
                let resp = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut st.buffer)
                                .id(edit_id)
                                .frame(false)
                                .margin(egui::Margin::ZERO)
                                .font(font.clone())
                                .text_color(style.color)
                                .horizontal_align(style.align)
                                .desired_rows(1)
                                .desired_width(edit_w),
                        )
                    })
                    .inner;
                if !st.focused_once {
                    resp.request_focus();
                    if let Some(mut state) = egui::TextEdit::load_state(ctx, edit_id) {
                        let all = egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(st.buffer.chars().count()),
                        );
                        state.cursor.set_char_range(Some(all));
                        state.store(ctx, edit_id);
                    }
                    st.focused_once = true;
                } else if resp.lost_focus() {
                    result = InlineEdit::Commit(st.target.clone(), st.buffer.clone());
                }
            });
        // Key hints in a small pill under the box, outside the graphic.
        egui::Area::new(id.with("hint"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.left_bottom() + vec2(0.0, 6.0))
            .constrain(false)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(crate::theme::SURFACE_2)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Enter apply · Shift+Enter new line · Esc cancel")
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                    });
            });
    }
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("zc_inline_active"), pass));
    match result {
        InlineEdit::Editing => ctx.data_mut(|d| d.insert_temp(id, st)),
        _ => ctx.data_mut(|d| d.remove::<InlineText>(id)),
    }
    result
}
