//! The Overlay Editor workspace, laid out like After Effects: tools on top, Project panel on
//! the left, Composition viewer in the centre, Preview / Character / Align on the right and
//! the Timeline across the bottom.

use egui::{vec2, Align, CornerRadius, Layout, Rect, RichText, Sense, Stroke, Ui};
use zeno_core::Vec3;

use crate::editor::canvas::{apply_gizmo, layer_geometry};
use crate::editor::props::{self, PropKey, PropValue};
use crate::editor::state::{EditorRequest, OverlayEditor, Tool};
use crate::icon::{paint_lucide_icon, IconButton, IconKind};
use crate::theme::{self, strong, ACCENT, BORDER, SURFACE_1, SURFACE_2, TEXT, TEXT_FAINT, TEXT_MUTED};

const TOOLBAR_H: f32 = 38.0;
const PROJECT_W: f32 = 250.0;
const SIDE_W: f32 = 280.0;
const GAP: f32 = 4.0;

/// Draws the whole Overlay Editor into `ui`'s available rect.
pub fn ui_workspace(editor: &mut OverlayEditor, ui: &mut Ui) {
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    let toolbar = Rect::from_min_size(full.min, vec2(full.width(), TOOLBAR_H));
    let rest = Rect::from_min_max(egui::pos2(full.min.x, toolbar.max.y + GAP), full.max);
    let timeline_h = (rest.height() * 0.42).clamp(220.0, 520.0);
    let top = Rect::from_min_max(rest.min, egui::pos2(rest.max.x, rest.max.y - timeline_h - GAP));
    let bottom = Rect::from_min_max(egui::pos2(rest.min.x, top.max.y + GAP), rest.max);
    let project = Rect::from_min_size(top.min, vec2(PROJECT_W, top.height()));
    let side = Rect::from_min_max(egui::pos2(top.max.x - SIDE_W, top.min.y), top.max);
    let viewer = Rect::from_min_max(
        egui::pos2(project.max.x + GAP, top.min.y),
        egui::pos2(side.min.x - GAP, top.max.y),
    );

    panel(ui, toolbar, 6.0, |ui| tools_bar(editor, ui));
    panel(ui, project, 10.0, |ui| project_panel(editor, ui));
    panel(ui, viewer, 6.0, |ui| crate::editor::canvas::ui_canvas(editor, ui));
    panel(ui, side, 10.0, |ui| side_panels(editor, ui));
    panel(ui, bottom, 0.0, |ui| crate::editor::ae_timeline::ui_timeline_panel(editor, ui));
    tool_shortcuts(editor, ui);
}

fn panel(ui: &mut Ui, rect: Rect, margin: f32, body: impl FnOnce(&mut Ui)) {
    ui.painter().rect(
        rect,
        CornerRadius::same(6),
        SURFACE_1,
        Stroke::new(1.0_f32, BORDER),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(margin.max(1.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(inner);
    body(&mut child);
}

fn heading(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).font(strong(12.5)).color(TEXT));
    ui.add_space(4.0);
}

const TOOLS: [(Tool, IconKind, &str); 6] = [
    (Tool::Select, IconKind::MousePointer2, "Selection Tool (V)"),
    (Tool::Hand, IconKind::Hand, "Hand Tool (H)"),
    (Tool::Zoom, IconKind::ZoomIn, "Zoom Tool (Z) · Alt-click zooms out"),
    (Tool::Text, IconKind::Type, "Type Tool (T) · click in the viewer and type"),
    (Tool::Rectangle, IconKind::Square, "Rectangle Tool (Q) · drag in the viewer"),
    (Tool::Ellipse, IconKind::Circle, "Ellipse Tool (Shift+Q) · drag in the viewer"),
];

fn tools_bar(editor: &mut OverlayEditor, ui: &mut Ui) {
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (tool, icon, tip) in TOOLS {
            let active = editor.tool == tool;
            if IconButton::new(icon)
                .ghost(!active)
                .size(vec2(30.0, 26.0))
                .tooltip(tip)
                .show(ui)
                .clicked()
            {
                editor.tool = tool;
            }
        }
        ui.add_space(12.0);
        ui.separator();
        ui.add_space(8.0);
        let undo = editor.history.can_undo();
        if IconButton::new(IconKind::RotateCcw)
            .ghost(true)
            .enabled(undo)
            .tooltip("Undo (Ctrl+Z)")
            .show(ui)
            .clicked()
        {
            editor.undo();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if crate::button::Button::new("Export .arx…").secondary().show(ui).clicked() {
                editor.request = Some(EditorRequest::ExportGraphic);
            }
            ui.label(
                RichText::new(format!(
                    "{} · {}×{} · {:.2} fps · {}",
                    editor.name,
                    editor.composition.width,
                    editor.composition.height,
                    editor.composition.frames_per_second,
                    crate::editor::ae_timeline::timecode(
                        editor.composition.duration_seconds,
                        editor.composition.frames_per_second
                    )
                ))
                .size(12.0)
                .color(TEXT_MUTED),
            );
        });
    });
}

/// Tool keys not covered by the shortcut registry (V, H, T and Q are configurable there).
fn tool_shortcuts(editor: &mut OverlayEditor, ui: &mut Ui) {
    if ui.ctx().wants_keyboard_input() || crate::inline_text::active(ui.ctx()) {
        return;
    }
    let (z, shift_q) = ui.input(|i| {
        let plain = !(i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt);
        (
            plain && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
            plain && i.modifiers.shift && i.key_pressed(egui::Key::Q),
        )
    });
    if z {
        editor.tool = Tool::Zoom;
    }
    if shift_q {
        editor.tool = Tool::Ellipse;
    }
}

fn project_panel(editor: &mut OverlayEditor, ui: &mut Ui) {
    heading(ui, "Project");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.menu_button(RichText::new("Import").size(12.5), |ui| {
            for (label, req) in [
                ("After Effects Project (.aep)…", EditorRequest::ImportAep),
                ("Zenocast Graphic (.arx)…", EditorRequest::OpenGraphic),
                ("Lottie or Photoshop…", EditorRequest::ImportLottiePsd),
                ("Image / Video / Audio…", EditorRequest::ImportMedia),
            ] {
                if ui.button(label).clicked() {
                    editor.request = Some(req);
                    ui.close_menu();
                }
            }
        });
        if ui.button(RichText::new("New Comp").size(12.5)).clicked() {
            let current = std::mem::replace(
                &mut editor.composition,
                zeno_engine::Composition::new(1920, 1080, 30.0, 10.0),
            );
            editor.project.push(crate::editor::state::ProjectComp {
                name: std::mem::replace(&mut editor.name, "Comp".into()),
                composition: current,
            });
            editor.history.clear();
            editor.selected_layer_id = None;
            editor.clock = zeno_engine::PlaybackClock::new(10.0, 30.0);
        }
    });
    ui.add_space(6.0);

    // Active composition settings.
    egui::CollapsingHeader::new(RichText::new("Composition Settings").size(12.0))
        .default_open(false)
        .show(ui, |ui| comp_settings(editor, ui));
    ui.add_space(4.0);
    ui.label(RichText::new("COMPOSITIONS").font(strong(10.0)).color(TEXT_FAINT));
    let row = |ui: &mut Ui, icon: IconKind, name: &str, detail: String, active: bool| {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
        if active {
            ui.painter().rect_filled(r, CornerRadius::same(4), theme::ACCENT_SOFT);
        } else if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(4), SURFACE_2);
        }
        paint_lucide_icon(
            ui.painter(),
            icon,
            Rect::from_center_size(egui::pos2(r.min.x + 12.0, r.center().y), vec2(14.0, 14.0)),
            Stroke::new(1.4_f32, if active { ACCENT } else { TEXT_MUTED }),
        );
        ui.painter().with_clip_rect(r).text(
            egui::pos2(r.min.x + 26.0, r.center().y),
            egui::Align2::LEFT_CENTER,
            name,
            egui::FontId::proportional(12.5),
            TEXT,
        );
        ui.painter().text(
            egui::pos2(r.max.x - 6.0, r.center().y),
            egui::Align2::RIGHT_CENTER,
            detail,
            egui::FontId::proportional(10.5),
            TEXT_FAINT,
        );
        resp
    };
    egui::ScrollArea::vertical()
        .id_salt("zc_project_items")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let detail = |c: &zeno_engine::Composition| format!("{}×{}", c.width, c.height);
            row(ui, IconKind::Film, &editor.name.clone(), detail(&editor.composition), true);
            let mut open = None;
            for (i, pc) in editor.project.iter().enumerate() {
                let resp = row(ui, IconKind::Film, &pc.name, detail(&pc.composition), false);
                if resp.on_hover_text("Double-click to open").double_clicked() {
                    open = Some(i);
                }
            }
            if let Some(i) = open {
                open_project_comp(editor, i);
            }
            if !editor.composition.assets.is_empty() {
                ui.add_space(8.0);
                ui.label(RichText::new("FOOTAGE").font(strong(10.0)).color(TEXT_FAINT));
                let assets = editor.composition.assets.clone();
                for a in assets {
                    let name = std::path::Path::new(&a.path)
                        .file_name()
                        .map(|f| f.to_string_lossy().to_string())
                        .unwrap_or(a.path.clone());
                    let icon = match a.kind {
                        zeno_engine::AssetKind::Video => IconKind::Film,
                        zeno_engine::AssetKind::Audio => IconKind::Volume2,
                        zeno_engine::AssetKind::Font => IconKind::Type,
                        _ => IconKind::Image,
                    };
                    let resp = row(ui, icon, &name, format!("{} KB", a.size_bytes / 1024), false);
                    if resp
                        .on_hover_text("Double-click to add it as a layer")
                        .double_clicked()
                    {
                        let (w, h) = editor
                            .asset_dimensions
                            .get(&a.id)
                            .map(|&(w, h)| (w as f32, h as f32))
                            .unwrap_or((320.0, 180.0));
                        editor.add_image_layer_from_asset(a.id, &name, w, h);
                    }
                }
            }
        });
}

/// Makes project composition `i` the one being edited (the current one goes to the list).
pub fn open_project_comp(editor: &mut OverlayEditor, i: usize) {
    if i >= editor.project.len() {
        return;
    }
    let pc = editor.project.remove(i);
    let fps = pc.composition.frames_per_second;
    let dur = pc.composition.duration_seconds;
    let old = std::mem::replace(&mut editor.composition, pc.composition);
    let old_name = std::mem::replace(&mut editor.name, pc.name);
    editor.project.insert(
        i,
        crate::editor::state::ProjectComp {
            name: old_name,
            composition: old,
        },
    );
    editor.history.clear();
    editor.selected_layer_id = None;
    editor.timeline.selected_keys.clear();
    editor.timeline.work_area = (0.0, dur);
    editor.timeline.fit = true;
    editor.fit_view = true;
    editor.clock = zeno_engine::PlaybackClock::new(dur, fps);
}

fn comp_settings(editor: &mut OverlayEditor, ui: &mut Ui) {
    let mut name = editor.name.clone();
    let mut c = (
        editor.composition.width,
        editor.composition.height,
        editor.composition.frames_per_second,
        editor.composition.duration_seconds,
    );
    let row = |ui: &mut Ui, label: &str, add: &mut dyn FnMut(&mut Ui) -> egui::Response| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(70.0, 22.0), Sense::hover());
            ui.painter().text(
                r.left_center(),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(12.0),
                TEXT_MUTED,
            );
            add(ui)
        })
        .inner
    };
    let mut changed = false;
    changed |= row(ui, "Name", &mut |ui| ui.text_edit_singleline(&mut name)).changed();
    changed |= row(ui, "Width", &mut |ui| ui.add(egui::DragValue::new(&mut c.0).range(16..=7680).suffix(" px"))).changed();
    changed |= row(ui, "Height", &mut |ui| ui.add(egui::DragValue::new(&mut c.1).range(16..=4320).suffix(" px"))).changed();
    changed |= row(ui, "Frame rate", &mut |ui| ui.add(egui::DragValue::new(&mut c.2).range(1.0..=120.0).speed(0.1).suffix(" fps"))).changed();
    changed |= row(ui, "Duration", &mut |ui| ui.add(egui::DragValue::new(&mut c.3).range(0.1..=3600.0).speed(0.1).suffix(" s"))).changed();
    if changed {
        editor.name = name;
        editor.edit("Composition Settings", |comp| {
            comp.width = c.0;
            comp.height = c.1;
            comp.frames_per_second = c.2;
            comp.duration_seconds = c.3;
        });
        editor.clock = zeno_engine::PlaybackClock::new(c.3, c.2);
        editor.timeline.work_area = (0.0, c.3);
    }
}

fn side_panels(editor: &mut OverlayEditor, ui: &mut Ui) {
    egui::ScrollArea::vertical()
        .id_salt("zc_side_panels")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            preview_panel(editor, ui);
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            character_panel(editor, ui);
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            align_panel(editor, ui);
        });
}

fn preview_panel(editor: &mut OverlayEditor, ui: &mut Ui) {
    heading(ui, "Preview");
    let fps = editor.composition.frames_per_second.max(1.0) as f64;
    let dur = editor.composition.duration_seconds;
    let t = editor.clock.time();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if IconButton::new(IconKind::SkipBack).ghost(true).tooltip("First frame (Home)").show(ui).clicked() {
            editor.clock.seek(editor.timeline.work_area.0);
        }
        if IconButton::new(IconKind::StepBack).ghost(true).tooltip("Previous frame (Page Up)").show(ui).clicked() {
            editor.clock.seek((t - 1.0 / fps).max(0.0));
        }
        let playing = editor.clock.is_playing();
        if IconButton::new(if playing { IconKind::Pause } else { IconKind::Play })
            .size(vec2(34.0, 28.0))
            .tooltip("Play / Stop (Space)")
            .show(ui)
            .clicked()
        {
            if playing {
                editor.clock.pause();
            } else {
                editor.clock.play();
            }
        }
        if IconButton::new(IconKind::StepForward).ghost(true).tooltip("Next frame (Page Down)").show(ui).clicked() {
            editor.clock.seek((t + 1.0 / fps).min(dur));
        }
        if IconButton::new(IconKind::SkipForward).ghost(true).tooltip("Last frame (End)").show(ui).clicked() {
            editor.clock.seek(editor.timeline.work_area.1.min(dur) - 1.0 / fps);
        }
    });
    // Playback loops over the work area.
    let (wa0, wa1) = editor.timeline.work_area;
    editor.clock.set_loop_range(wa0, wa1.min(dur));
}

fn character_panel(editor: &mut OverlayEditor, ui: &mut Ui) {
    heading(ui, "Character");
    let Some(id) = editor.selected_layer_id else {
        ui.label(RichText::new("Select a text layer").size(12.0).color(TEXT_FAINT));
        return;
    };
    let Some(zeno_engine::LayerContent::Text(t)) = editor
        .composition
        .layers
        .iter()
        .find(|l| l.id == id)
        .map(|l| l.content.clone())
    else {
        ui.label(RichText::new("Select a text layer").size(12.0).color(TEXT_FAINT));
        return;
    };
    let mut t2 = t.clone();
    let mut size = *t.font_size.fallback_value();
    let mut tracking = *t.letter_spacing.fallback_value();
    let mut leading = *t.line_height_multiplier.fallback_value();
    let mut color = crate::theme::color_to_egui(*t.color.fallback_value());
    let mut dragging = false;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("zc_char_font")
            .width(ui.available_width() - 4.0)
            .selected_text(&t.font_family)
            .show_ui(ui, |ui| {
                for f in zeno_engine::render::fonts::FONT_FAMILIES {
                    ui.selectable_value(&mut t2.font_family, f.to_string(), *f);
                }
            });
    });
    ui.horizontal(|ui| {
        let r = ui.add(egui::DragValue::new(&mut size).range(1.0..=1000.0).suffix(" px")).on_hover_text("Font size");
        dragging |= r.dragged();
        if r.changed() {
            t2.font_size = zeno_core::Property::constant(size);
        }
        let r = ui.add(egui::DragValue::new(&mut tracking).range(-50.0..=200.0).prefix("VA ")).on_hover_text("Tracking");
        dragging |= r.dragged();
        if r.changed() {
            t2.letter_spacing = zeno_core::Property::constant(tracking);
        }
        let r = ui.add(egui::DragValue::new(&mut leading).range(0.5..=3.0).speed(0.01).prefix("↕ ")).on_hover_text("Leading (line height)");
        dragging |= r.dragged();
        if r.changed() {
            t2.line_height_multiplier = zeno_core::Property::constant(leading);
        }
    });
    ui.horizontal(|ui| {
        if ui.color_edit_button_srgba(&mut color).changed() {
            t2.color = zeno_core::Property::constant(crate::theme::egui_to_color(color));
        }
        let mut align = t.alignment;
        crate::controls::segmented(
            ui,
            &mut align,
            &[
                (zeno_engine::TextAlignment::Left, "Left"),
                (zeno_engine::TextAlignment::Center, "Center"),
                (zeno_engine::TextAlignment::Right, "Right"),
            ],
        );
        t2.alignment = align;
    });
    if t2 != t {
        editor.begin_edit();
        if let Some(l) = editor.layer_mut(id) {
            l.content = zeno_engine::LayerContent::Text(t2);
        }
    }
    if !dragging && !ui.input(|i| i.pointer.any_down()) {
        editor.end_edit("Character");
    }
}

fn align_panel(editor: &mut OverlayEditor, ui: &mut Ui) {
    heading(ui, "Align");
    let Some(id) = editor.selected_layer_id else {
        ui.label(RichText::new("Select a layer").size(12.0).color(TEXT_FAINT));
        return;
    };
    let time = editor.clock.time();
    let (cw, ch) = (
        editor.composition.width as f32,
        editor.composition.height as f32,
    );
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (icon, tip, mode) in [
            (IconKind::AlignStartVertical, "Align left", 0),
            (IconKind::AlignCenterVertical, "Align horizontal centres", 1),
            (IconKind::AlignEndVertical, "Align right", 2),
            (IconKind::AlignStartHorizontal, "Align top", 3),
            (IconKind::AlignCenterHorizontal, "Align vertical centres", 4),
            (IconKind::AlignEndHorizontal, "Align bottom", 5),
        ] {
            if IconButton::new(icon).ghost(true).tooltip(tip).show(ui).clicked() {
                let frame = zeno_engine::eval::evaluate_at(&editor.composition, time);
                let dims = editor.asset_dimensions.clone();
                editor.edit("Align", |c| {
                    if let Some(l) = c.layers.iter_mut().find(|l| l.id == id) {
                        let g = layer_geometry(&dims, l, &frame, time);
                        let (hw, hh) = (g.width / 2.0, g.height / 2.0);
                        let (mut x, mut y) = (g.center.x, g.center.y);
                        match mode {
                            0 => x = hw,
                            1 => x = cw / 2.0,
                            2 => x = cw - hw,
                            3 => y = hh,
                            4 => y = ch / 2.0,
                            _ => y = ch - hh,
                        }
                        apply_gizmo(l, &g, time, x, y, g.width, g.height, g.rotation);
                    }
                });
            }
        }
    });
    if let Some(l) = editor.composition.layers.iter().find(|l| l.id == id) {
        ui.add_space(6.0);
        let pos = match props::value_at(l, PropKey::Position, time) {
            PropValue::Vec(v) => v,
            _ => Vec3::ZERO,
        };
        ui.label(
            RichText::new(format!("{} · X {:.1}  Y {:.1}", l.name, pos.x, pos.y))
                .size(11.5)
                .color(TEXT_MUTED),
        );
    }
}
