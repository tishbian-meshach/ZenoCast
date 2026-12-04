//! After Effects-style Timeline panel.
//!
//! Left: layer switches (video, lock, label, #, name, parent) and twirl-down property groups
//! (Text › Source Text, Transform › Anchor Point / Position / Scale / Rotation / Opacity) with
//! stopwatches, scrubbable values and keyframe navigators. Right: time ruler with work area and
//! current-time indicator, layer duration bars (drag to move, edges to trim) and keyframes
//! (drag to retime, right-click for interpolation), or the Graph Editor.
//!
//! Shortcuts here (when no text field has focus): Page Up/Down frame step, J/K previous/next
//! keyframe, U reveal properties, F9 Easy Ease. Space, Home/End, Delete, tools and timeline
//! zoom come from the configurable shortcut registry (Settings › Hotkeys).

use egui::{
    vec2, Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Response, Sense, Stroke,
    StrokeKind, Ui,
};
use zeno_core::{LayerId, Vec3};

use crate::editor::props::{self, Interp, PropKey, PropValue};
use crate::editor::state::{KeyRef, OverlayEditor};
use crate::icon::{paint_lucide_icon, IconButton, IconKind};
use crate::theme::{
    self, strong, ACCENT, BORDER, SURFACE_1, SURFACE_2, SURFACE_3, TEXT, TEXT_FAINT, TEXT_MUTED,
};

const ROW_H: f32 = 22.0;
const LEFT_W: f32 = 470.0;
const HEADER_H: f32 = 34.0;
const RULER_H: f32 = 30.0;

/// One visible row of the timeline outline.
#[derive(Clone, Copy, PartialEq)]
enum Row {
    Layer(usize),
    Group(LayerId, &'static str),
    Prop(LayerId, PropKey),
}

/// Formats seconds as AE timecode `H:MM:SS:FF`.
pub fn timecode(t: f64, fps: f32) -> String {
    let fps = fps.max(1.0) as f64;
    let total = (t.max(0.0) * fps).round() as i64;
    let f = total % fps.round() as i64;
    let s = total / fps.round() as i64;
    format!("{}:{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60, f)
}

fn snap(t: f64, fps: f32) -> f64 {
    let fps = fps.max(1.0) as f64;
    (t * fps).round() / fps
}

struct Mapping {
    left: f32,
    right: f32,
    scroll: f64,
    pps: f32,
}

impl Mapping {
    fn x(&self, t: f64) -> f32 {
        self.left + ((t - self.scroll) as f32) * self.pps
    }
    fn t(&self, x: f32) -> f64 {
        self.scroll + ((x - self.left) / self.pps) as f64
    }
    fn visible(&self, x: f32) -> bool {
        x >= self.left - 1.0 && x <= self.right + 1.0
    }
}

/// Renders the Timeline panel in the available space.
pub fn ui_timeline_panel(editor: &mut OverlayEditor, ui: &mut Ui) {
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    let fps = editor.composition.frames_per_second.max(1.0);
    let duration = editor.composition.duration_seconds.max(0.01);
    if editor.timeline.work_area.1 > duration {
        editor.timeline.work_area = (editor.timeline.work_area.0.min(duration), duration);
    }

    let header = Rect::from_min_size(full.min, vec2(full.width(), HEADER_H));
    let body = Rect::from_min_max(egui::pos2(full.min.x, header.max.y), full.max);
    let left = Rect::from_min_max(body.min, egui::pos2(body.min.x + LEFT_W, body.max.y));
    let right = Rect::from_min_max(egui::pos2(left.max.x + 1.0, body.min.y), body.max);
    let ruler = Rect::from_min_size(right.min, vec2(right.width(), RULER_H));
    let rows_left = Rect::from_min_max(egui::pos2(left.min.x, left.min.y + RULER_H), left.max);
    let rows_right = Rect::from_min_max(egui::pos2(right.min.x, ruler.max.y), right.max);

    if editor.timeline.fit {
        editor.timeline.fit = false;
        editor.timeline.px_per_sec = ((right.width() - 24.0) / duration as f32).clamp(8.0, 4000.0);
        editor.timeline.scroll_secs = 0.0;
    }
    let map = Mapping {
        left: right.min.x + 8.0,
        right: right.max.x,
        scroll: editor.timeline.scroll_secs,
        pps: editor.timeline.px_per_sec,
    };

    let p = ui.painter().clone();
    p.rect_filled(full, CornerRadius::ZERO, SURFACE_1);
    p.line_segment(
        [egui::pos2(left.max.x, body.min.y), egui::pos2(left.max.x, body.max.y)],
        Stroke::new(1.0_f32, BORDER),
    );

    header_bar(editor, ui, header, fps, duration);
    column_header(ui, Rect::from_min_size(left.min, vec2(LEFT_W, RULER_H)));
    ruler_bar(editor, ui, ruler, &map, fps, duration);

    // Wheel: scroll vertically; Shift scrolls time, Alt/Ctrl zooms time (as in AE).
    if ui.rect_contains_pointer(body) {
        let (scroll, mods) = ui.input(|i| (i.raw_scroll_delta, i.modifiers));
        if mods.alt || mods.ctrl || mods.command {
            if scroll.y != 0.0 {
                let factor = (1.0 + scroll.y * 0.002).clamp(0.5, 2.0);
                editor.timeline.px_per_sec = (editor.timeline.px_per_sec * factor).clamp(8.0, 4000.0);
            }
        } else if mods.shift && (scroll.y != 0.0 || scroll.x != 0.0) {
            let d = if scroll.x != 0.0 { scroll.x } else { scroll.y };
            editor.timeline.scroll_secs =
                (editor.timeline.scroll_secs - (d / editor.timeline.px_per_sec) as f64).max(0.0);
        }
    }

    let rows = build_rows(editor);
    let scroll_id = Id::new("zc_tl_scroll");
    let mut scroll_y: f32 = ui.ctx().data(|d| d.get_temp(scroll_id)).unwrap_or(0.0);
    let content_h = rows.len() as f32 * ROW_H + ROW_H;
    let max_scroll = (content_h - rows_left.height()).max(0.0);
    if ui.rect_contains_pointer(body) && !ui.input(|i| i.modifiers.shift || i.modifiers.alt || i.modifiers.ctrl) {
        scroll_y -= ui.input(|i| i.raw_scroll_delta.y);
    }
    scroll_y = scroll_y.clamp(0.0, max_scroll);
    ui.ctx().data_mut(|d| d.insert_temp(scroll_id, scroll_y));

    let time = editor.clock.time();
    let mut row_y = rows_left.min.y - scroll_y;
    let clip_left = ui.painter().with_clip_rect(rows_left);
    let clip_right = ui.painter().with_clip_rect(rows_right);
    for (i, row) in rows.iter().enumerate() {
        let lr = Rect::from_min_size(egui::pos2(rows_left.min.x, row_y), vec2(LEFT_W, ROW_H));
        let rr = Rect::from_min_max(
            egui::pos2(rows_right.min.x, row_y),
            egui::pos2(rows_right.max.x, row_y + ROW_H),
        );
        row_y += ROW_H;
        if lr.max.y < rows_left.min.y || lr.min.y > rows_left.max.y {
            continue;
        }
        if i % 2 == 1 {
            clip_left.rect_filled(lr, CornerRadius::ZERO, theme::with_alpha(SURFACE_2, 90));
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(lr));
        child.set_clip_rect(lr.intersect(rows_left));
        match *row {
            Row::Layer(idx) => {
                layer_left(editor, &mut child, lr, idx);
                let mut rchild = ui.new_child(egui::UiBuilder::new().max_rect(rr));
                rchild.set_clip_rect(rr.intersect(rows_right));
                if !editor.timeline.graph {
                    layer_bar(editor, &mut rchild, rr, idx, &map, fps);
                }
            }
            Row::Group(lid, name) => group_left(editor, &mut child, lr, lid, name),
            Row::Prop(lid, key) => {
                prop_left(editor, &mut child, lr, lid, key, time, fps);
                if !editor.timeline.graph {
                    let mut rchild = ui.new_child(egui::UiBuilder::new().max_rect(rr));
                    rchild.set_clip_rect(rr.intersect(rows_right));
                    prop_keys(editor, &mut rchild, rr, lid, key, &map, fps);
                }
            }
        }
        clip_left.line_segment(
            [lr.left_bottom(), lr.right_bottom()],
            Stroke::new(1.0_f32, theme::with_alpha(BORDER, 120)),
        );
        let _ = clip_right;
    }

    if editor.timeline.graph {
        graph_editor(editor, ui, rows_right, &map, fps);
    }

    // Current-time indicator across ruler and rows.
    let cx = map.x(time);
    if map.visible(cx) {
        let line = Rect::from_min_max(right.min, right.max);
        ui.painter().with_clip_rect(line).line_segment(
            [egui::pos2(cx, ruler.min.y + 10.0), egui::pos2(cx, right.max.y)],
            Stroke::new(1.0_f32, ACCENT),
        );
    }

    shortcuts(editor, ui, body, fps, duration);
}

fn build_rows(editor: &OverlayEditor) -> Vec<Row> {
    let mut rows = Vec::new();
    for idx in (0..editor.composition.layers.len()).rev() {
        let layer = &editor.composition.layers[idx];
        rows.push(Row::Layer(idx));
        if editor.timeline.expanded.contains(&layer.id) {
            if matches!(layer.content, zeno_engine::LayerContent::Text(_)) {
                rows.push(Row::Group(layer.id, "Text"));
                rows.push(Row::Prop(layer.id, PropKey::SourceText));
            }
            rows.push(Row::Group(layer.id, "Transform"));
            for k in PropKey::TRANSFORM {
                rows.push(Row::Prop(layer.id, k));
            }
        }
    }
    rows
}

fn header_bar(editor: &mut OverlayEditor, ui: &mut Ui, rect: Rect, fps: f32, duration: f64) {
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, SURFACE_2);
    p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0_f32, BORDER));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(10.0, 4.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut child;
    ui.spacing_mut().item_spacing.x = 10.0;
    ui.label(egui::RichText::new(&editor.name).font(strong(13.0)).color(TEXT));
    // Current time: drag to scrub (like AE's blue timecode).
    let tc = timecode(editor.clock.time(), fps);
    let resp = ui.add(
        egui::Label::new(egui::RichText::new(tc).font(strong(17.0)).color(theme::VALUE_BLUE))
            .sense(Sense::drag()),
    );
    if resp.dragged() {
        let dt = resp.drag_delta().x as f64 / (fps as f64 * 4.0);
        let t = (editor.clock.time() + dt).clamp(0.0, duration);
        editor.clock.seek(t);
    }
    resp.on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag to change the current time");
    ui.label(
        egui::RichText::new(format!(
            "{} frames · {:.2} fps",
            (editor.clock.time() * fps as f64).round() as i64,
            fps
        ))
        .size(11.5)
        .color(TEXT_MUTED),
    );
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let graph = editor.timeline.graph;
        if IconButton::new(IconKind::Gauge)
            .ghost(!graph)
            .tooltip("Graph Editor (Shift+F3)")
            .show(ui)
            .clicked()
        {
            editor.timeline.graph = !graph;
        }
        ui.spacing_mut().slider_width = 120.0;
        let mut zoom = editor.timeline.px_per_sec.ln();
        if ui
            .add(egui::Slider::new(&mut zoom, 8f32.ln()..=4000f32.ln()).show_value(false))
            .on_hover_text("Time zoom (Alt+wheel)")
            .changed()
        {
            editor.timeline.px_per_sec = zoom.exp();
        }
        if IconButton::new(IconKind::Search)
            .ghost(true)
            .tooltip("Fit the composition in the timeline")
            .show(ui)
            .clicked()
        {
            editor.timeline.fit = true;
        }
    });
}

fn column_header(ui: &mut Ui, rect: Rect) {
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, SURFACE_2);
    p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0_f32, BORDER));
    let y = rect.center().y;
    let font = FontId::proportional(11.0);
    let cols = [(74.0, "#"), (100.0, "Layer Name"), (LEFT_W - 140.0, "Parent & Link")];
    for (x, t) in cols {
        p.text(egui::pos2(rect.min.x + x, y), Align2::LEFT_CENTER, t, font.clone(), TEXT_MUTED);
    }
    paint_lucide_icon(p, IconKind::Eye, Rect::from_center_size(egui::pos2(rect.min.x + 16.0, y), vec2(13.0, 13.0)), Stroke::new(1.3_f32, TEXT_MUTED));
    paint_lucide_icon(p, IconKind::Lock, Rect::from_center_size(egui::pos2(rect.min.x + 38.0, y), vec2(12.0, 12.0)), Stroke::new(1.3_f32, TEXT_MUTED));
}

fn ruler_bar(editor: &mut OverlayEditor, ui: &mut Ui, rect: Rect, map: &Mapping, fps: f32, duration: f64) {
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, CornerRadius::ZERO, SURFACE_2);
    // Work area bar.
    let (wa0, wa1) = editor.timeline.work_area;
    let wa = Rect::from_min_max(
        egui::pos2(map.x(wa0), rect.min.y + 2.0),
        egui::pos2(map.x(wa1.min(duration)), rect.min.y + 9.0),
    );
    p.rect_filled(wa, CornerRadius::same(2), theme::with_alpha(theme::VALUE_BLUE, 120));
    // Comp end shading.
    let end = map.x(duration);
    if end < rect.max.x {
        p.rect_filled(
            Rect::from_min_max(egui::pos2(end, rect.min.y), rect.max),
            CornerRadius::ZERO,
            theme::with_alpha(SURFACE_3, 160),
        );
    }
    // Ticks: choose a step giving ~70 px between labels.
    // Frame steps divide the second so every second boundary gets a label.
    let whole = fps.round().max(1.0) as u32;
    let candidates: Vec<f64> = [1u32, 2, 3, 4, 5, 6, 8, 10, 12, 15, 20, 30]
        .iter()
        .filter(|n| **n < whole && whole % **n == 0)
        .map(|n| *n as f64 / fps as f64)
        .chain([1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0])
        .collect();
    let step = candidates
        .iter()
        .copied()
        .find(|s| (*s as f32) * map.pps >= 70.0)
        .unwrap_or(300.0);
    let first = (map.t(map.left) / step).floor().max(0.0) as i64;
    let last = (map.t(rect.max.x) / step).ceil() as i64;
    for k in first..=last {
        let t = k as f64 * step;
        let x = map.x(t);
        p.line_segment([egui::pos2(x, rect.max.y - 9.0), egui::pos2(x, rect.max.y)], Stroke::new(1.0_f32, TEXT_MUTED));
        let label = if step < 1.0 {
            let frames = (t * fps as f64).round() as i64;
            let f = frames % fps.round() as i64;
            if f == 0 { format!("{}s", frames / fps.round() as i64) } else { format!("{f}f") }
        } else {
            let secs = t.round() as i64;
            if secs >= 60 { format!("{}:{:02}", secs / 60, secs % 60) } else { format!("{secs}s") }
        };
        p.text(egui::pos2(x + 3.0, rect.min.y + 11.0), Align2::LEFT_TOP, label, FontId::proportional(10.5), TEXT_MUTED);
        // minor ticks
        for m in 1..5 {
            let xm = map.x(t + step * m as f64 / 5.0);
            p.line_segment([egui::pos2(xm, rect.max.y - 4.0), egui::pos2(xm, rect.max.y)], Stroke::new(1.0_f32, SURFACE_3));
        }
    }
    p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0_f32, BORDER));

    // Work area handles (top strip), then scrubbing (rest of the ruler).
    for (i, t) in [wa0, wa1.min(duration)].into_iter().enumerate() {
        let hr = Rect::from_center_size(egui::pos2(map.x(t), rect.min.y + 5.5), vec2(10.0, 11.0));
        let r = ui.interact(hr, Id::new(("zc_tl_wa", i)), Sense::drag());
        p.rect_filled(Rect::from_center_size(hr.center(), vec2(4.0, 9.0)), CornerRadius::same(1), theme::VALUE_BLUE);
        if r.hovered() || r.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if r.dragged() {
            if let Some(pos) = r.interact_pointer_pos() {
                let nt = snap(map.t(pos.x), fps).clamp(0.0, duration);
                if i == 0 {
                    editor.timeline.work_area.0 = nt.min(editor.timeline.work_area.1 - 1.0 / fps as f64);
                } else {
                    editor.timeline.work_area.1 = nt.max(editor.timeline.work_area.0 + 1.0 / fps as f64);
                }
            }
        }
    }
    let scrub = Rect::from_min_max(egui::pos2(rect.min.x, rect.min.y + 10.0), rect.max);
    let r = ui.interact(scrub, Id::new("zc_tl_scrub"), Sense::click_and_drag());
    if r.clicked() || r.dragged() {
        if let Some(pos) = r.interact_pointer_pos() {
            editor.clock.pause();
            editor.clock.seek(snap(map.t(pos.x), fps).clamp(0.0, duration));
        }
    }
    // CTI handle.
    let cx = map.x(editor.clock.time());
    if map.visible(cx) {
        let tri = vec![
            egui::pos2(cx - 6.0, rect.min.y + 12.0),
            egui::pos2(cx + 6.0, rect.min.y + 12.0),
            egui::pos2(cx + 6.0, rect.min.y + 20.0),
            egui::pos2(cx, rect.min.y + 26.0),
            egui::pos2(cx - 6.0, rect.min.y + 20.0),
        ];
        p.add(egui::Shape::convex_polygon(tri, ACCENT, Stroke::NONE));
    }
}

fn layer_left(editor: &mut OverlayEditor, ui: &mut Ui, rect: Rect, idx: usize) {
    let layer_count = editor.composition.layers.len();
    let (id, name, visible, locked, label, parent) = {
        let l = &editor.composition.layers[idx];
        (l.id, l.name.clone(), l.visible, l.locked, l.label, l.parent)
    };
    let selected = editor.selected_layer_id == Some(id);
    let p = ui.painter().clone();
    if selected {
        p.rect_filled(rect, CornerRadius::ZERO, theme::with_alpha(ACCENT, 46));
    }
    let y = rect.center().y;
    let at = |x: f32, w: f32| Rect::from_center_size(egui::pos2(rect.min.x + x, y), vec2(w, ROW_H - 4.0));

    // Video switch.
    let r = ui.interact(at(16.0, 18.0), Id::new(("zc_tl_eye", id)), Sense::click());
    paint_lucide_icon(&p, if visible { IconKind::Eye } else { IconKind::EyeOff }, Rect::from_center_size(r.rect.center(), vec2(13.0, 13.0)), Stroke::new(1.3_f32, if visible { TEXT } else { TEXT_FAINT }));
    if r.on_hover_text("Video (show / hide)").clicked() {
        editor.edit("Toggle Visibility", |c| c.layers[idx].visible = !visible);
    }
    // Lock.
    let r = ui.interact(at(38.0, 18.0), Id::new(("zc_tl_lock", id)), Sense::click());
    if locked || r.hovered() {
        paint_lucide_icon(&p, IconKind::Lock, Rect::from_center_size(r.rect.center(), vec2(12.0, 12.0)), Stroke::new(1.3_f32, if locked { TEXT } else { TEXT_FAINT }));
    }
    if r.on_hover_text("Lock").clicked() {
        editor.edit("Toggle Lock", |c| c.layers[idx].locked = !locked);
    }
    // Label colour.
    let lr = at(58.0, 12.0);
    let r = ui.interact(lr, Id::new(("zc_tl_label", id)), Sense::click());
    p.rect_filled(Rect::from_center_size(lr.center(), vec2(11.0, 11.0)), CornerRadius::same(2), theme::label_color(label));
    r.context_menu(|ui| {
        for (i, name) in ["None", "Red", "Yellow", "Aqua", "Pink", "Lavender", "Peach", "Sea Foam", "Blue", "Green", "Purple", "Orange", "Brown", "Fuchsia", "Cyan", "Sandstone", "Dark Green"].iter().enumerate() {
            ui.horizontal(|ui| {
                let (sw, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                ui.painter().rect_filled(sw, CornerRadius::same(2), theme::label_color(i as u8));
                if ui.selectable_label(label as usize == i, *name).clicked() {
                    editor.edit("Label", |c| c.layers[idx].label = i as u8);
                    ui.close_menu();
                }
            });
        }
    });
    if r.clicked() {
        editor.edit("Label", |c| c.layers[idx].label = ((label as usize + 1) % 17) as u8);
    }
    // Number.
    let number = layer_count - idx;
    p.text(egui::pos2(rect.min.x + 76.0, y), Align2::LEFT_CENTER, number.to_string(), FontId::proportional(11.5), TEXT_MUTED);
    // Twirl.
    let expanded = editor.timeline.expanded.contains(&id);
    let tr = at(94.0, 14.0);
    let r = ui.interact(tr, Id::new(("zc_tl_twirl", id)), Sense::click());
    paint_lucide_icon(&p, if expanded { IconKind::ChevronDown } else { IconKind::ChevronRight }, Rect::from_center_size(tr.center(), vec2(12.0, 12.0)), Stroke::new(1.5_f32, TEXT_MUTED));
    if r.clicked() {
        if expanded {
            editor.timeline.expanded.remove(&id);
        } else {
            editor.timeline.expanded.insert(id);
        }
    }
    // Name (double-click to rename in place).
    let name_rect = Rect::from_min_max(egui::pos2(rect.min.x + 104.0, rect.min.y + 2.0), egui::pos2(rect.min.x + LEFT_W - 150.0, rect.max.y - 2.0));
    let rename_id = Id::new("zc_tl_rename");
    let renaming: Option<(LayerId, String)> = ui.ctx().data(|d| d.get_temp(rename_id));
    match renaming {
        Some((rid, mut buf)) if rid == id => {
            let mut c = ui.new_child(egui::UiBuilder::new().max_rect(name_rect));
            let edit_id = rename_id.with(id.to_string());
            let resp = c.add(egui::TextEdit::singleline(&mut buf).id(edit_id).frame(false).margin(egui::Margin::ZERO).desired_width(name_rect.width()));
            if !resp.has_focus() && !resp.lost_focus() {
                resp.request_focus();
            }
            let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if resp.lost_focus() || cancel {
                let n = buf.trim().to_string();
                if !cancel && !n.is_empty() && n != name {
                    editor.edit("Rename Layer", |c| c.layers[idx].name = n);
                }
                ui.ctx().data_mut(|d| d.remove::<(LayerId, String)>(rename_id));
            } else {
                ui.ctx().data_mut(|d| d.insert_temp(rename_id, (id, buf)));
            }
        }
        _ => {
            let r = ui.interact(name_rect, Id::new(("zc_tl_name", id)), Sense::click_and_drag());
            p.with_clip_rect(name_rect).text(egui::pos2(name_rect.min.x, y), Align2::LEFT_CENTER, &name, FontId::proportional(12.5), if visible { TEXT } else { TEXT_MUTED });
            if r.clicked() {
                editor.selected_layer_id = Some(id);
            }
            if r.double_clicked() {
                ui.ctx().data_mut(|d| d.insert_temp(rename_id, (id, name.clone())));
            }
            layer_context_menu(editor, &r, idx);
        }
    }
    // Parent & Link.
    let pr = Rect::from_min_max(egui::pos2(rect.min.x + LEFT_W - 140.0, rect.min.y + 1.0), egui::pos2(rect.max.x - 6.0, rect.max.y - 1.0));
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(pr));
    let current = parent
        .and_then(|pid| editor.composition.layers.iter().position(|l| l.id == pid))
        .map(|pi| format!("{}. {}", layer_count - pi, editor.composition.layers[pi].name))
        .unwrap_or_else(|| "None".into());
    let mut new_parent = None;
    egui::ComboBox::from_id_salt(("zc_tl_parent", id))
        .width(pr.width() - 4.0)
        .selected_text(egui::RichText::new(current).size(11.5))
        .show_ui(&mut c, |ui| {
            if ui.selectable_label(parent.is_none(), "None").clicked() {
                new_parent = Some(None);
            }
            for (pi, l) in editor.composition.layers.iter().enumerate().rev() {
                if l.id == id || is_descendant(&editor.composition, l.id, id) {
                    continue;
                }
                if ui.selectable_label(parent == Some(l.id), format!("{}. {}", layer_count - pi, l.name)).clicked() {
                    new_parent = Some(Some(l.id));
                }
            }
        });
    if let Some(np) = new_parent {
        editor.edit("Parent", |c| c.layers[idx].parent = np);
    }
}

/// Whether `node` is `ancestor` or has it as an ancestor (prevents parent cycles).
fn is_descendant(comp: &zeno_engine::Composition, node: LayerId, ancestor: LayerId) -> bool {
    let mut cur = Some(node);
    let mut guard = 0;
    while let Some(c) = cur {
        if c == ancestor {
            return true;
        }
        cur = comp.layers.iter().find(|l| l.id == c).and_then(|l| l.parent);
        guard += 1;
        if guard > 256 {
            return true;
        }
    }
    false
}

fn layer_context_menu(editor: &mut OverlayEditor, r: &Response, idx: usize) {
    r.context_menu(|ui| {
        let id = editor.composition.layers[idx].id;
        editor.selected_layer_id = Some(id);
        if ui.button("Duplicate").clicked() {
            editor.edit("Duplicate Layer", |c| {
                let mut copy = c.layers[idx].clone();
                copy.id = LayerId::new();
                copy.name = format!("{} copy", copy.name);
                c.layers.insert(idx + 1, copy);
            });
            ui.close_menu();
        }
        if ui.button("Delete").clicked() {
            editor.edit("Delete Layer", |c| {
                c.layers.remove(idx);
                for l in c.layers.iter_mut() {
                    if l.parent == Some(id) {
                        l.parent = None;
                    }
                }
            });
            editor.selected_layer_id = None;
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Bring to Front").clicked() {
            editor.edit("Arrange", |c| {
                let l = c.layers.remove(idx);
                c.layers.push(l);
            });
            ui.close_menu();
        }
        if ui.button("Send to Back").clicked() {
            editor.edit("Arrange", |c| {
                let l = c.layers.remove(idx);
                c.layers.insert(0, l);
            });
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Reset Transform").clicked() {
            editor.edit("Reset Transform", |c| props::reset_transform(&mut c.layers[idx]));
            ui.close_menu();
        }
    });
}

fn group_left(editor: &mut OverlayEditor, ui: &mut Ui, rect: Rect, lid: LayerId, name: &str) {
    let p = ui.painter();
    p.text(egui::pos2(rect.min.x + 116.0, rect.center().y), Align2::LEFT_CENTER, name, strong(12.0), TEXT);
    if name == "Transform" {
        let rr = Rect::from_min_size(egui::pos2(rect.min.x + 210.0, rect.min.y + 3.0), vec2(40.0, ROW_H - 6.0));
        let r = ui.interact(rr, Id::new(("zc_tl_reset", lid)), Sense::click());
        p.text(rr.left_center(), Align2::LEFT_CENTER, "Reset", FontId::proportional(11.5), if r.hovered() { theme::VALUE_BLUE } else { TEXT_MUTED });
        if r.clicked() {
            editor.edit("Reset Transform", |c| {
                if let Some(l) = c.layers.iter_mut().find(|l| l.id == lid) {
                    props::reset_transform(l);
                }
            });
        }
    }
}

/// Paints the stopwatch icon.
fn stopwatch(p: &egui::Painter, c: Pos2, on: bool) {
    let col = if on { theme::VALUE_BLUE } else { TEXT_MUTED };
    p.circle_stroke(c + vec2(0.0, 1.0), 5.0, Stroke::new(1.3_f32, col));
    p.line_segment([c + vec2(0.0, 1.0), c + vec2(0.0, -2.0)], Stroke::new(1.3_f32, col));
    p.line_segment([c + vec2(-2.0, -6.0), c + vec2(2.0, -6.0)], Stroke::new(1.3_f32, col));
    if on {
        p.circle_filled(c + vec2(0.0, 1.0), 2.0, col);
    }
}

fn prop_left(editor: &mut OverlayEditor, ui: &mut Ui, rect: Rect, lid: LayerId, key: PropKey, time: f64, fps: f32) {
    let Some(layer) = editor.composition.layers.iter().find(|l| l.id == lid).cloned() else {
        return;
    };
    let p = ui.painter().clone();
    let y = rect.center().y;
    let animated = props::is_animated(&layer, key);
    let in_graph = editor.timeline.graph_prop == Some((lid, key));
    if in_graph {
        p.rect_filled(rect, CornerRadius::ZERO, theme::with_alpha(theme::VALUE_BLUE, 30));
    }
    // Stopwatch.
    let sw = Rect::from_center_size(egui::pos2(rect.min.x + 124.0, y), vec2(16.0, 16.0));
    let r = ui.interact(sw, Id::new(("zc_tl_sw", lid, key)), Sense::click());
    stopwatch(&p, sw.center(), animated);
    if r.on_hover_text(if animated { "Stop animating (keeps the current value)" } else { "Animate: add a keyframe here" }).clicked() {
        editor.edit("Stopwatch", |c| {
            if let Some(l) = c.layers.iter_mut().find(|l| l.id == lid) {
                props::toggle_stopwatch(l, key, time);
            }
        });
    }
    // Name (click: show in Graph Editor).
    let nr = Rect::from_min_size(egui::pos2(rect.min.x + 138.0, rect.min.y), vec2(100.0, ROW_H));
    let r = ui.interact(nr, Id::new(("zc_tl_pn", lid, key)), Sense::click());
    p.text(egui::pos2(nr.min.x, y), Align2::LEFT_CENTER, key.label(), FontId::proportional(12.0), if r.hovered() { TEXT } else { TEXT_MUTED });
    if r.clicked() {
        editor.timeline.graph_prop = Some((lid, key));
        editor.selected_layer_id = Some(lid);
    }
    // Values.
    let vr = Rect::from_min_max(egui::pos2(rect.min.x + 240.0, rect.min.y), egui::pos2(rect.max.x - 64.0, rect.max.y));
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(vr).layout(egui::Layout::left_to_right(egui::Align::Center)));
    value_editor(editor, &mut c, &layer, key, time);
    // Keyframe navigator.
    if animated {
        let keys = props::key_times(&layer, key);
        let at_key = keys.iter().any(|(t, _)| (t - time).abs() < 1e-4);
        let prev = keys.iter().rev().find(|(t, _)| *t < time - 1e-4).map(|k| k.0);
        let next = keys.iter().find(|(t, _)| *t > time + 1e-4).map(|k| k.0);
        let base = rect.max.x - 56.0;
        for (i, (glyph, target)) in [("prev", prev), ("key", None), ("next", next)].into_iter().enumerate() {
            let br = Rect::from_center_size(egui::pos2(base + i as f32 * 16.0, y), vec2(14.0, 16.0));
            let r = ui.interact(br, Id::new(("zc_tl_nav", lid, key, i)), Sense::click());
            let col = if r.hovered() { TEXT } else { TEXT_MUTED };
            let c = br.center();
            match glyph {
                "prev" => {
                    p.add(egui::Shape::convex_polygon(vec![c + vec2(3.0, -4.0), c + vec2(3.0, 4.0), c + vec2(-3.0, 0.0)], if prev.is_some() { col } else { TEXT_FAINT }, Stroke::NONE));
                }
                "next" => {
                    p.add(egui::Shape::convex_polygon(vec![c + vec2(-3.0, -4.0), c + vec2(-3.0, 4.0), c + vec2(3.0, 0.0)], if next.is_some() { col } else { TEXT_FAINT }, Stroke::NONE));
                }
                _ => {
                    let d = vec![c + vec2(0.0, -5.0), c + vec2(5.0, 0.0), c + vec2(0.0, 5.0), c + vec2(-5.0, 0.0)];
                    if at_key {
                        p.add(egui::Shape::convex_polygon(d, theme::VALUE_BLUE, Stroke::NONE));
                    } else {
                        p.add(egui::Shape::closed_line(d, Stroke::new(1.2_f32, col)));
                    }
                }
            }
            if r.clicked() {
                match target {
                    Some(t) => editor.clock.seek(t),
                    None if glyph == "key" => editor.edit("Keyframe", |c| {
                        if let Some(l) = c.layers.iter_mut().find(|l| l.id == lid) {
                            props::toggle_key_at(l, key, snap(time, fps));
                        }
                    }),
                    None => {}
                }
            }
        }
    }
}

/// AE-style blue scrubbable value(s) for a property at `time`.
fn value_editor(editor: &mut OverlayEditor, ui: &mut Ui, layer: &zeno_engine::Layer, key: PropKey, time: f64) {
    ui.spacing_mut().item_spacing.x = 8.0;
    let v = &mut ui.visuals_mut().widgets;
    for w in [&mut v.inactive, &mut v.hovered, &mut v.active] {
        w.bg_fill = theme::TRANSPARENT;
        w.weak_bg_fill = theme::TRANSPARENT;
        w.bg_stroke = Stroke::NONE;
        w.fg_stroke = Stroke::new(1.0_f32, theme::VALUE_BLUE);
    }
    ui.visuals_mut().override_text_color = Some(theme::VALUE_BLUE);
    let lid = layer.id;
    let value = props::value_at(layer, key, time);
    let mut commit: Option<PropValue> = None;
    let mut ended = false;
    let track = |r: Response, ended: &mut bool| -> bool {
        if r.drag_stopped() || r.lost_focus() {
            *ended = true;
        }
        r.changed()
    };
    match (key, value) {
        (PropKey::SourceText, PropValue::Text(t)) => {
            let shown: String = t.replace('\n', " ").chars().take(36).collect();
            let r = ui.add(egui::Label::new(egui::RichText::new(shown).italics()).sense(Sense::click()));
            if r.on_hover_text("Double-click the text in the viewer to edit it").double_clicked() {
                editor.selected_layer_id = Some(lid);
                editor.begin_edit();
                crate::inline_text::begin(ui.ctx(), &lid.0.to_string(), &t, None);
            }
        }
        (PropKey::Opacity, PropValue::Num(mut o)) => {
            let r = ui.add(egui::DragValue::new(&mut o).range(0.0..=100.0).speed(0.5).suffix("%").fixed_decimals(1));
            if track(r, &mut ended) {
                commit = Some(PropValue::Num(o));
            }
        }
        (PropKey::Rotation, PropValue::Vec(mut r3)) => {
            let turns = (r3.z / 360.0).trunc();
            let mut deg = r3.z - turns * 360.0;
            ui.label(format!("{}x", turns as i64));
            let r = ui.add(egui::DragValue::new(&mut deg).speed(0.5).suffix("°").fixed_decimals(1));
            if track(r, &mut ended) {
                r3.z = turns * 360.0 + deg;
                commit = Some(PropValue::Vec(r3));
            }
            if layer.is_3d {
                for (lab, axis) in [("X", 0usize), ("Y", 1)] {
                    let mut val = r3[axis];
                    let r = ui.add(egui::DragValue::new(&mut val).speed(0.5).prefix(format!("{lab} ")).suffix("°").fixed_decimals(1));
                    if track(r, &mut ended) {
                        r3[axis] = val;
                        commit = Some(PropValue::Vec(r3));
                    }
                }
            }
        }
        (k, PropValue::Vec(mut v3)) => {
            let suffix = if k == PropKey::Scale { "%" } else { "" };
            let dims = if layer.is_3d { 3 } else { 2 };
            let before = v3;
            let mut changed = false;
            for i in 0..dims {
                let r = ui.add(egui::DragValue::new(&mut v3[i]).speed(if k == PropKey::Scale { 0.5 } else { 1.0 }).suffix(suffix).fixed_decimals(1));
                changed |= track(r, &mut ended);
            }
            if changed {
                // Scale keeps its aspect ratio while dragging (AE's constrain link is on).
                if k == PropKey::Scale && before.x.abs() > 1e-6 && (v3.x - before.x).abs() > 1e-6 {
                    let f = v3.x / before.x;
                    v3.y = before.y * f;
                } else if k == PropKey::Scale && before.y.abs() > 1e-6 && (v3.y - before.y).abs() > 1e-6 {
                    let f = v3.y / before.y;
                    v3.x = before.x * f;
                }
                commit = Some(PropValue::Vec(v3));
            }
        }
        _ => {}
    }
    if let Some(v) = commit {
        editor.begin_edit();
        if let Some(l) = editor.layer_mut(lid) {
            props::set_value(l, key, time, v);
        }
    }
    if ended {
        editor.end_edit(&format!("Change {}", key.label()));
    }
}

fn layer_bar(editor: &mut OverlayEditor, ui: &mut Ui, rect: Rect, idx: usize, map: &Mapping, fps: f32) {
    let (id, t_in, t_out, label, locked) = {
        let l = &editor.composition.layers[idx];
        (l.id, l.in_point_seconds, l.out_point_seconds, l.label, l.locked)
    };
    let selected = editor.selected_layer_id == Some(id);
    let x0 = map.x(t_in);
    let x1 = map.x(t_out);
    let bar = Rect::from_min_max(egui::pos2(x0, rect.min.y + 3.0), egui::pos2(x1.max(x0 + 2.0), rect.max.y - 3.0));
    let base = if label == 0 { theme::with_alpha(theme::VALUE_BLUE, 150) } else { theme::label_color(label) };
    let fill = if selected { base } else { theme::with_alpha(base, 150) };
    let p = ui.painter();
    p.rect(bar, CornerRadius::same(2), fill, Stroke::new(1.0_f32, if selected { TEXT } else { theme::TRANSPARENT }), StrokeKind::Inside);
    if locked {
        return;
    }
    let drag_key = Id::new(("zc_tl_bar_orig", id));
    let mut handle = |part: u8, r: Rect, cursor: egui::CursorIcon| {
        let resp = ui.interact(r, Id::new(("zc_tl_bar", id, part)), Sense::click_and_drag());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(cursor);
        }
        if resp.clicked() || resp.drag_started() {
            editor.selected_layer_id = Some(id);
        }
        if resp.drag_started() {
            editor.begin_edit();
            let origin = resp.interact_pointer_pos().map(|p| map.t(p.x)).unwrap_or(0.0);
            ui.ctx().data_mut(|d| d.insert_temp(drag_key, (origin, t_in, t_out)));
        }
        if resp.dragged() {
            if let (Some(pos), Some((origin, oin, oout))) = (resp.interact_pointer_pos(), ui.ctx().data(|d| d.get_temp::<(f64, f64, f64)>(drag_key))) {
                let dt = snap(map.t(pos.x) - origin, fps);
                let l = &mut editor.composition.layers[idx];
                match part {
                    0 => {
                        let cur = l.in_point_seconds;
                        let target = oin + dt;
                        shift_layer_time(l, target - cur);
                        let _ = oout;
                    }
                    1 => l.in_point_seconds = (oin + dt).min(l.out_point_seconds - 1.0 / fps as f64),
                    _ => l.out_point_seconds = (oout + dt).max(l.in_point_seconds + 1.0 / fps as f64),
                }
            }
        }
        if resp.drag_stopped() {
            editor.end_edit(match part { 0 => "Move Layer", 1 => "Trim In", _ => "Trim Out" });
        }
    };
    let edge = 5.0;
    handle(0, Rect::from_min_max(egui::pos2(bar.min.x + edge, bar.min.y), egui::pos2(bar.max.x - edge, bar.max.y)), egui::CursorIcon::Grab);
    handle(1, Rect::from_min_max(egui::pos2(bar.min.x - edge, bar.min.y), egui::pos2(bar.min.x + edge, bar.max.y)), egui::CursorIcon::ResizeHorizontal);
    handle(2, Rect::from_min_max(egui::pos2(bar.max.x - edge, bar.min.y), egui::pos2(bar.max.x + edge, bar.max.y)), egui::CursorIcon::ResizeHorizontal);
}

/// Moves a layer in time with its keyframes (AE: dragging the duration bar).
fn shift_layer_time(l: &mut zeno_engine::Layer, dt: f64) {
    if dt == 0.0 {
        return;
    }
    l.in_point_seconds += dt;
    l.out_point_seconds += dt;
    for key in PropKey::for_layer(l) {
        let times: Vec<f64> = props::key_times(l, key).into_iter().map(|k| k.0).collect();
        let ordered: Vec<f64> = if dt > 0.0 { times.into_iter().rev().collect() } else { times };
        for t in ordered {
            props::move_keyframe(l, key, t, t + dt);
        }
    }
}

fn key_shape(p: &egui::Painter, c: Pos2, interp: Interp, fill: Color32, stroke: Stroke) {
    match interp {
        Interp::Linear => {
            p.add(egui::Shape::convex_polygon(vec![c + vec2(0.0, -6.0), c + vec2(6.0, 0.0), c + vec2(0.0, 6.0), c + vec2(-6.0, 0.0)], fill, stroke));
        }
        Interp::EasyEase => {
            // AE "hourglass" for eased keys.
            p.add(egui::Shape::convex_polygon(vec![c + vec2(-5.0, -6.0), c + vec2(5.0, -6.0), c + vec2(0.0, 0.0)], fill, stroke));
            p.add(egui::Shape::convex_polygon(vec![c + vec2(0.0, 0.0), c + vec2(5.0, 6.0), c + vec2(-5.0, 6.0)], fill, stroke));
        }
        Interp::Hold => {
            p.rect(Rect::from_center_size(c, vec2(9.0, 11.0)), CornerRadius::same(1), fill, stroke, StrokeKind::Inside);
        }
    }
}

fn prop_keys(editor: &mut OverlayEditor, ui: &mut Ui, rect: Rect, lid: LayerId, key: PropKey, map: &Mapping, fps: f32) {
    let Some(layer) = editor.composition.layers.iter().find(|l| l.id == lid) else { return };
    let keys = props::key_times(layer, key);
    let drag_key = Id::new("zc_tl_key_drag");
    for (time, interp) in keys {
        let x = map.x(time);
        if !map.visible(x) {
            continue;
        }
        let c = egui::pos2(x, rect.center().y);
        let kr = KeyRef { layer: lid, prop: key, time };
        let selected = editor.timeline.selected_keys.iter().any(|k| k.layer == lid && k.prop == key && (k.time - time).abs() < 1e-4);
        let resp = ui.interact(Rect::from_center_size(c, vec2(14.0, 16.0)), Id::new(("zc_tl_key", lid, key, (time * 1000.0).round() as i64)), Sense::click_and_drag());
        let fill = if selected { theme::VALUE_BLUE } else { SURFACE_3 };
        let stroke = Stroke::new(1.0_f32, if resp.hovered() || selected { TEXT } else { TEXT_MUTED });
        key_shape(ui.painter(), c, interp, fill, stroke);
        if resp.clicked() || resp.drag_started() {
            let shift = ui.input(|i| i.modifiers.shift);
            if !selected && !shift {
                editor.timeline.selected_keys.clear();
            }
            if !selected {
                editor.timeline.selected_keys.push(kr);
            } else if shift && resp.clicked() {
                editor.timeline.selected_keys.retain(|k| !(k.layer == lid && k.prop == key && (k.time - time).abs() < 1e-4));
            }
        }
        if resp.double_clicked() {
            editor.clock.seek(time);
        }
        if resp.drag_started() {
            editor.begin_edit();
            let origin = resp.interact_pointer_pos().map(|p| map.t(p.x)).unwrap_or(time);
            ui.ctx().data_mut(|d| d.insert_temp(drag_key, (origin, 0.0f64)));
        }
        if resp.dragged() {
            if let (Some(pos), Some((origin, applied))) = (resp.interact_pointer_pos(), ui.ctx().data(|d| d.get_temp::<(f64, f64)>(drag_key))) {
                let dt = snap(map.t(pos.x) - origin, fps);
                let step = dt - applied;
                if step.abs() > 1e-9 {
                    let sel = editor.timeline.selected_keys.clone();
                    let mut moved = Vec::new();
                    // Move in the drag direction order so keys never collide with each other.
                    let mut ordered = sel.clone();
                    ordered.sort_by(|a, b| if step > 0.0 { b.time.total_cmp(&a.time) } else { a.time.total_cmp(&b.time) });
                    for k in ordered {
                        if let Some(l) = editor.layer_mut(k.layer) {
                            let to = (k.time + step).max(0.0);
                            props::move_keyframe(l, k.prop, k.time, to);
                            moved.push(KeyRef { time: to, ..k });
                        }
                    }
                    editor.timeline.selected_keys = moved;
                    ui.ctx().data_mut(|d| d.insert_temp(drag_key, (origin, dt)));
                }
            }
        }
        if resp.drag_stopped() {
            editor.end_edit("Move Keyframes");
        }
        resp.context_menu(|ui| {
            ui.label(egui::RichText::new("Keyframe Interpolation").size(11.0).color(TEXT_MUTED));
            for (name, it) in [("Linear", Interp::Linear), ("Easy Ease (F9)", Interp::EasyEase), ("Hold", Interp::Hold)] {
                if ui.selectable_label(interp == it, name).clicked() {
                    let targets = if selected { editor.timeline.selected_keys.clone() } else { vec![kr] };
                    editor.edit("Keyframe Interpolation", |c| {
                        for k in &targets {
                            if let Some(l) = c.layers.iter_mut().find(|l| l.id == k.layer) {
                                props::set_interpolation(l, k.prop, k.time, it);
                            }
                        }
                    });
                    ui.close_menu();
                }
            }
            ui.separator();
            if ui.button("Delete Keyframe").clicked() {
                editor.edit("Delete Keyframe", |c| {
                    if let Some(l) = c.layers.iter_mut().find(|l| l.id == lid) {
                        props::remove_keyframe(l, key, time);
                    }
                });
                editor.timeline.selected_keys.clear();
                ui.close_menu();
            }
        });
    }
}

/// Value graph of the chosen property: one curve per dimension, keyframes draggable in time
/// and value.
fn graph_editor(editor: &mut OverlayEditor, ui: &mut Ui, rect: Rect, map: &Mapping, fps: f32) {
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, CornerRadius::ZERO, theme::with_alpha(SURFACE_1, 250));
    let Some((lid, key)) = editor.timeline.graph_prop else {
        p.text(rect.center(), Align2::CENTER_CENTER, "Click a property name to show its graph", FontId::proportional(12.5), TEXT_MUTED);
        return;
    };
    let Some(layer) = editor.composition.layers.iter().find(|l| l.id == lid).cloned() else {
        editor.timeline.graph_prop = None;
        return;
    };
    if key == PropKey::SourceText {
        p.text(rect.center(), Align2::CENTER_CENTER, "Source Text has no value graph", FontId::proportional(12.5), TEXT_MUTED);
        return;
    }
    let dims: Vec<usize> = match key {
        PropKey::Opacity => vec![0],
        PropKey::Rotation => vec![2],
        _ if layer.is_3d => vec![0, 1, 2],
        _ => vec![0, 1],
    };
    let get = |t: f64, d: usize| -> f32 {
        match props::value_at(&layer, key, t) {
            PropValue::Num(v) => v,
            PropValue::Vec(v) => v[d],
            _ => 0.0,
        }
    };
    // Value range from samples across the visible time.
    let (t0, t1) = (map.t(rect.min.x), map.t(rect.max.x));
    let n = 160;
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    for i in 0..=n {
        let t = t0 + (t1 - t0) * i as f64 / n as f64;
        for &d in &dims {
            let v = get(t, d);
            lo = lo.min(v);
            hi = hi.max(v);
        }
    }
    if (hi - lo).abs() < 1e-3 {
        lo -= 1.0;
        hi += 1.0;
    }
    let pad = (hi - lo) * 0.12;
    let (lo, hi) = (lo - pad, hi + pad);
    let vy = |v: f32| rect.max.y - 14.0 - (v - lo) / (hi - lo) * (rect.height() - 28.0);
    let yv = |y: f32| lo + (rect.max.y - 14.0 - y) / (rect.height() - 28.0) * (hi - lo);
    // Grid.
    for i in 0..=4 {
        let v = lo + (hi - lo) * i as f32 / 4.0;
        let y = vy(v);
        p.line_segment([egui::pos2(rect.min.x, y), egui::pos2(rect.max.x, y)], Stroke::new(1.0_f32, theme::with_alpha(BORDER, 160)));
        p.text(egui::pos2(rect.min.x + 4.0, y - 2.0), Align2::LEFT_BOTTOM, format!("{v:.1}"), FontId::proportional(10.0), TEXT_FAINT);
    }
    let colors = [theme::RED_LIVE, theme::GREEN_OK, theme::VALUE_BLUE];
    for &d in &dims {
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let t = t0 + (t1 - t0) * i as f64 / n as f64;
                egui::pos2(map.x(t), vy(get(t, d)))
            })
            .collect();
        p.add(egui::Shape::line(pts, Stroke::new(1.6_f32, if dims.len() == 1 { theme::VALUE_BLUE } else { colors[d] })));
    }
    p.text(egui::pos2(rect.max.x - 8.0, rect.min.y + 6.0), Align2::RIGHT_TOP, format!("{} · {}", layer.name, key.label()), FontId::proportional(11.5), TEXT_MUTED);
    // Keyframe handles.
    let drag_key = Id::new("zc_tl_graph_drag");
    for (time, interp) in props::key_times(&layer, key) {
        for &d in &dims {
            let c = egui::pos2(map.x(time), vy(get(time, d)));
            let resp = ui.interact(Rect::from_center_size(c, vec2(12.0, 12.0)), Id::new(("zc_tl_gkey", (time * 1000.0).round() as i64, d)), Sense::click_and_drag());
            key_shape(&p, c, interp, if resp.hovered() || resp.dragged() { theme::VALUE_BLUE } else { SURFACE_3 }, Stroke::new(1.0_f32, TEXT));
            if resp.drag_started() {
                editor.begin_edit();
                ui.ctx().data_mut(|dd| dd.insert_temp(drag_key, time));
            }
            if resp.dragged() {
                if let (Some(pos), Some(cur_t)) = (resp.interact_pointer_pos(), ui.ctx().data(|dd| dd.get_temp::<f64>(drag_key))) {
                    let new_t = snap(map.t(pos.x), fps).max(0.0);
                    let new_v = yv(pos.y);
                    if let Some(l) = editor.layer_mut(lid) {
                        let mut val = props::value_at(l, key, cur_t);
                        match &mut val {
                            PropValue::Num(v) => *v = new_v,
                            PropValue::Vec(v) => v[d] = new_v,
                            _ => {}
                        }
                        props::set_value(l, key, cur_t, val);
                        props::move_keyframe(l, key, cur_t, new_t);
                    }
                    ui.ctx().data_mut(|dd| dd.insert_temp(drag_key, new_t));
                }
            }
            if resp.drag_stopped() {
                editor.end_edit("Edit Keyframe Value");
            }
        }
    }
}

fn shortcuts(editor: &mut OverlayEditor, ui: &mut Ui, body: Rect, fps: f32, duration: f64) {
    if ui.ctx().wants_keyboard_input() || crate::inline_text::active(ui.ctx()) {
        return;
    }
    if !ui.rect_contains_pointer(body) && !ui.ctx().is_pointer_over_area() {
        // Timeline shortcuts also work when the pointer is over the viewer; skip only
        // when it is elsewhere in the window (menus, dialogs).
    }
    let frame = 1.0 / fps as f64;
    let t = editor.clock.time();
    let (pgup, pgdn, j, k, u, f9) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::PageUp),
            i.key_pressed(egui::Key::PageDown),
            i.key_pressed(egui::Key::J),
            i.key_pressed(egui::Key::K),
            i.key_pressed(egui::Key::U),
            i.key_pressed(egui::Key::F9),
        )
    });
    if pgup {
        editor.clock.seek((t - frame).max(0.0));
    }
    if pgdn {
        editor.clock.seek((t + frame).min(duration));
    }
    if j || k {
        let mut times: Vec<f64> = Vec::new();
        for l in &editor.composition.layers {
            if editor.selected_layer_id.is_some() && editor.selected_layer_id != Some(l.id) {
                continue;
            }
            for key in PropKey::for_layer(l) {
                times.extend(props::key_times(l, key).into_iter().map(|k| k.0));
            }
        }
        let target = if j {
            times.into_iter().filter(|x| *x < t - 1e-4).fold(None, |a: Option<f64>, x| Some(a.map_or(x, |a| a.max(x))))
        } else {
            times.into_iter().filter(|x| *x > t + 1e-4).fold(None, |a: Option<f64>, x| Some(a.map_or(x, |a| a.min(x))))
        };
        if let Some(x) = target {
            editor.clock.seek(x);
        }
    }
    if u {
        // Reveal (or hide) the selected layer's animated properties.
        if let Some(id) = editor.selected_layer_id {
            if !editor.timeline.expanded.remove(&id) {
                editor.timeline.expanded.insert(id);
            }
        }
    }
    if f9 && !editor.timeline.selected_keys.is_empty() {
        let keys = editor.timeline.selected_keys.clone();
        editor.edit("Easy Ease", |c| {
            for k in &keys {
                if let Some(l) = c.layers.iter_mut().find(|l| l.id == k.layer) {
                    props::set_interpolation(l, k.prop, k.time, Interp::EasyEase);
                }
            }
        });
    }
    let _ = Vec3::ZERO;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timecode_formats_like_after_effects() {
        assert_eq!(timecode(0.0, 30.0), "0:00:00:00");
        assert_eq!(timecode(1.5, 30.0), "0:00:01:15");
        assert_eq!(timecode(3725.0, 25.0), "1:02:05:00");
    }

    #[test]
    fn moving_a_layer_moves_its_keyframes() {
        let mut l = zeno_engine::Layer::new(LayerId::new(), "L", zeno_engine::LayerContent::Null);
        l.out_point_seconds = 5.0;
        props::toggle_stopwatch(&mut l, PropKey::Opacity, 1.0);
        props::set_value(&mut l, PropKey::Opacity, 2.0, PropValue::Num(10.0));
        shift_layer_time(&mut l, 1.5);
        assert_eq!(l.in_point_seconds, 1.5);
        assert_eq!(l.out_point_seconds, 6.5);
        let t: Vec<f64> = props::key_times(&l, PropKey::Opacity).into_iter().map(|k| k.0).collect();
        assert_eq!(t, vec![2.5, 3.5]);
    }
}
