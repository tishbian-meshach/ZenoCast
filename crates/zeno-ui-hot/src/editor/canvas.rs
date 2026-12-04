//! Interactive preview canvas and transform gizmos for Edit Overlay mode.

use egui::{vec2, Align2, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui};
use zeno_core::Vec3;
use zeno_engine::eval::{evaluate_at, ResolvedContent};

use crate::editor::props::{self, PropKey, PropValue};
use crate::editor::state::{OverlayEditor, Tool};
use crate::icon::{icon_button, IconKind};
use crate::theme::{
    color_to_egui, ACCENT, BORDER_WIDTH, CORNER_RADIUS, SURFACE_0, SURFACE_1,
    SURFACE_3, TEXT, TEXT_MUTED,
};
use crate::transform_gizmo::{TransformGizmoEvent, TransformGizmoItem};

/// Renders the central motion graphics canvas with interactive transform gizmos.
pub fn ui_canvas(editor: &mut OverlayEditor, ui: &mut Ui) {
    ui.vertical(|ui| {
        // Viewport Header Controls (Zoom, Pan, Fit, Timecode)
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!(
                    "{} × {}",
                    editor.composition.width, editor.composition.height
                ))
                .size(12.5)
                .color(crate::theme::TEXT_MUTED),
            );
            ui.separator();

            if icon_button(ui, IconKind::Minus, "Zoom Out (-10%)").clicked() {
                editor.zoom = (editor.zoom - 0.1).max(0.2);
            }
            ui.label(format!("{:.0}%", editor.zoom * 100.0));
            if icon_button(ui, IconKind::Plus, "Zoom In (+10%)").clicked() {
                editor.zoom = (editor.zoom + 0.1).min(3.0);
            }
            if icon_button(ui, IconKind::RotateCcw, "Reset Viewport (100%, Origin)").clicked() {
                editor.zoom = 1.0;
                editor.pan = zeno_core::Vec2::ZERO;
            }
            if ui.button("Fit").on_hover_text("Fit the composition in the viewer (Shift+/)").clicked() {
                editor.fit_view = true;
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let tc = zeno_core::Timecode::from_seconds(
                    editor.clock.time(),
                    editor.composition.frames_per_second,
                );
                ui.label(
                    egui::RichText::new(tc.to_string())
                        .font(crate::theme::strong(12.5))
                        .color(TEXT),
                );
            });
        });

        ui.separator();

        // Canvas Area
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::hover());
        let canvas_rect = response.rect;
        if editor.fit_view {
            let (cw, ch) = (
                editor.composition.width.max(1) as f32,
                editor.composition.height.max(1) as f32,
            );
            editor.zoom = ((canvas_rect.width() / cw).min(canvas_rect.height() / ch) * 0.94)
                .clamp(0.05, 8.0);
            editor.pan = zeno_core::Vec2::ZERO;
            editor.fit_view = false;
        }

        // Middle-mouse drag to pan or mouse-wheel to zoom
        if response.hovered() {
            let scroll_delta = ui.input(|i| i.raw_scroll_delta);
            if scroll_delta.y != 0.0 {
                editor.zoom = (editor.zoom + scroll_delta.y * 0.001).clamp(0.1, 4.0);
            }
            if ui.input(|i| i.pointer.button_down(egui::PointerButton::Middle)) {
                let delta = ui.input(|i| i.pointer.delta());
                editor.pan.x += delta.x;
                editor.pan.y += delta.y;
            }
        }

        // Background dark surface
        painter.rect(
            canvas_rect,
            CornerRadius::same(CORNER_RADIUS as u8),
            SURFACE_0,
            Stroke::new(BORDER_WIDTH, SURFACE_3),
            StrokeKind::Inside,
        );

        // Composition Frame Box (scaled by zoom)
        let comp_w = editor.composition.width as f32 * editor.zoom;
        let comp_h = editor.composition.height as f32 * editor.zoom;
        let comp_center = canvas_rect.center() + vec2(editor.pan.x, editor.pan.y);
        let comp_rect = Rect::from_center_size(comp_center, vec2(comp_w, comp_h));

        crate::theme::paint_checkerboard(&painter, comp_rect, 16.0);
        painter.rect_stroke(
            comp_rect,
            CornerRadius::ZERO,
            Stroke::new(BORDER_WIDTH, TEXT_MUTED),
            StrokeKind::Inside,
        );

        // Handle OS file drag-and-drop directly onto composition canvas
        let dropped_files = ui.input(|i| {
            if !i.raw.dropped_files.is_empty() {
                if let Some(pos) = i.pointer.hover_pos() {
                    if canvas_rect.contains(pos) {
                        return i.raw.dropped_files.clone();
                    }
                }
            }
            Vec::new()
        });

        for file in dropped_files {
            if let Some(ref path) = file.path {
                if let Some(asset_id) = editor.import_asset(path) {
                    let name = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_else(|| "Image Layer".into());
                    let (nw, nh) = editor
                        .asset_dimensions
                        .get(&asset_id)
                        .copied()
                        .unwrap_or((320, 180));
                    let max_w = editor.composition.width as f32;
                    let max_h = editor.composition.height as f32;
                    let mut w = nw as f32;
                    let mut h = nh as f32;
                    if w > max_w || h > max_h {
                        let s = (max_w / w).min(max_h / h);
                        w *= s;
                        h *= s;
                    }
                    editor.add_image_layer_from_asset(asset_id, &name, w, h);
                }
            }
        }

        // Handle internal drag-and-drop from Assets panel onto canvas
        let dragging_asset = ui.memory(|mem| {
            mem.data
                .get_temp::<String>(egui::Id::new("dnd_dragging_asset_id"))
        });

        if let Some(ref asset_id_str) = dragging_asset {
            if let Some(pos) = ui.ctx().pointer_latest_pos() {
                if canvas_rect.contains(pos) {
                    painter.rect_stroke(
                        comp_rect,
                        CornerRadius::ZERO,
                        Stroke::new(2.0_f32, ACCENT),
                        StrokeKind::Inside,
                    );
                    if !ui.input(|i| i.pointer.any_down()) {
                        if let Ok(uid) = uuid::Uuid::parse_str(asset_id_str) {
                            let asset_id = zeno_core::AssetId(uid);
                            let asset_name = editor
                                .composition
                                .assets
                                .iter()
                                .find(|a| a.id == asset_id)
                                .map(|a| {
                                    std::path::Path::new(&a.path)
                                        .file_name()
                                        .map(|f| f.to_string_lossy().to_string())
                                        .unwrap_or_else(|| "Image Layer".into())
                                })
                                .unwrap_or_else(|| "Image Layer".into());

                            let (nw, nh) = editor
                                .asset_dimensions
                                .get(&asset_id)
                                .copied()
                                .unwrap_or((320, 180));
                            let max_w = editor.composition.width as f32;
                            let max_h = editor.composition.height as f32;
                            let mut w = nw as f32;
                            let mut h = nh as f32;
                            if w > max_w || h > max_h {
                                let s = (max_w / w).min(max_h / h);
                                w *= s;
                                h *= s;
                            }
                            editor.add_image_layer_from_asset(asset_id, &asset_name, w, h);
                        }
                        ui.memory_mut(|mem| {
                            mem.data
                                .remove::<String>(egui::Id::new("dnd_dragging_asset_id"))
                        });
                    }
                }
            }
            if !ui.input(|i| i.pointer.any_down()) {
                ui.memory_mut(|mem| {
                    mem.data
                        .remove::<String>(egui::Id::new("dnd_dragging_asset_id"))
                });
            }
        }

        // The canvas shows the same GPU render that goes on air, so the editor is exact.
        let frame = evaluate_at(&editor.composition, editor.clock.time());
        let gpu_preview = editor.live_texture;
        if let Some(tex) = gpu_preview {
            painter.image(
                tex,
                comp_rect,
                Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                crate::theme::TINT_NONE,
            );
        }

        for layer in frame.layers.iter().filter(|_| gpu_preview.is_none()) {
            let col3 = layer.world_matrix.col(3);
            let layer_pos = comp_rect.min + vec2(col3.x * editor.zoom, col3.y * editor.zoom);

            match &layer.content {
                ResolvedContent::Text(text) => {
                    let font_size = text.font_size * editor.zoom;
                    let text_color = color_to_egui(text.color);
                    painter.text(
                        layer_pos,
                        Align2::LEFT_TOP,
                        &text.text,
                        FontId::proportional(font_size),
                        text_color,
                    );
                }
                ResolvedContent::Shape(shape) => {
                    if let zeno_engine::eval::ResolvedShapeGeometry::Rectangle { size } =
                        shape.geometry
                    {
                        let rect_size = vec2(size.x * editor.zoom, size.y * editor.zoom);
                        let shape_rect = Rect::from_min_size(layer_pos, rect_size);

                        let fill_col = if let Some(ref fill) = shape.fill {
                            match fill {
                                zeno_engine::eval::ResolvedFill::Solid(c) => color_to_egui(*c),
                                _ => SURFACE_3,
                            }
                        } else {
                            SURFACE_3
                        };

                        painter.rect(
                            shape_rect,
                            CornerRadius::ZERO,
                            fill_col,
                            Stroke::NONE,
                            StrokeKind::Inside,
                        );
                    }
                }
                ResolvedContent::Particles { ref particles, .. } => {
                    for p in particles {
                        let p_pos = layer_pos
                            + vec2(p.position[0] * editor.zoom, p.position[1] * editor.zoom);
                        let col = color_to_egui(zeno_core::Color::rgba(
                            p.color[0], p.color[1], p.color[2], p.color[3],
                        ));
                        painter.circle_filled(p_pos, (p.size * 0.5 * editor.zoom).max(1.0), col);
                    }
                }
                ResolvedContent::Image { asset } => {
                    let (nw, nh) = editor
                        .asset_dimensions
                        .get(asset)
                        .copied()
                        .unwrap_or((320, 180));
                    let scale = editor
                        .composition
                        .layers
                        .iter()
                        .find(|l| l.id == layer.id)
                        .map(|l| *l.transform.scale_percent.fallback_value())
                        .unwrap_or(Vec3::splat(100.0));
                    let img_w = (nw as f32 * (scale.x.abs() / 100.0) * editor.zoom).max(16.0);
                    let img_h = (nh as f32 * (scale.y.abs() / 100.0) * editor.zoom).max(16.0);
                    let img_rect = Rect::from_min_size(layer_pos, vec2(img_w, img_h));

                    painter.rect(
                        img_rect,
                        CornerRadius::same(CORNER_RADIUS as u8),
                        SURFACE_1,
                        Stroke::new(BORDER_WIDTH, SURFACE_3),
                        StrokeKind::Inside,
                    );

                    let filename = editor
                        .composition
                        .assets
                        .iter()
                        .find(|a| &a.id == asset)
                        .map(|a| {
                            std::path::Path::new(&a.path)
                                .file_name()
                                .map(|f| f.to_string_lossy().to_string())
                                .unwrap_or_else(|| a.path.clone())
                        })
                        .unwrap_or_else(|| "Image".into());

                    let badge_text = filename;
                    painter.text(
                        img_rect.center(),
                        Align2::CENTER_CENTER,
                        badge_text,
                        FontId::proportional(13.0),
                        TEXT,
                    );
                }
                _ => {}
            }
        }

        let time = editor.clock.time();
        let canvas_size = vec2(
            editor.composition.width as f32,
            editor.composition.height as f32,
        );
        let center = canvas_rect.center() + vec2(editor.pan.x, editor.pan.y);
        let zoom = editor.zoom;
        let to_logical = move |p: egui::Pos2| {
            vec2(
                (p.x - center.x) / zoom + canvas_size.x * 0.5,
                (p.y - center.y) / zoom + canvas_size.y * 0.5,
            )
        };

        // Tools other than Selection take the canvas.
        let tool = editor.tool;
        if tool != Tool::Select && crate::inline_text::session(ui.ctx()).is_none() {
            canvas_tool(editor, ui, canvas_rect, &to_logical);
            return;
        }

        // Gizmo boxes follow each layer at the current time, including anchor point and
        // parenting (as After Effects projects use them).
        let mut gizmo_items = Vec::new();
        let mut geoms = std::collections::HashMap::new();
        for layer in &editor.composition.layers {
            if !layer.is_active_at(time) {
                continue;
            }
            let g = layer_geometry(&editor.asset_dimensions, layer, &frame, time);
            gizmo_items.push(TransformGizmoItem {
                id: layer.id.0.to_string(),
                name: layer.name.clone(),
                center_x: g.center.x,
                center_y: g.center.y,
                width: g.width,
                height: g.height,
                rotation_degrees: g.rotation,
                locked: layer.locked,
                visible: layer.visible,
            });
            geoms.insert(layer.id, g);
        }

        let selected_ids = if let Some(sel_id) = editor.selected_layer_id {
            vec![sel_id.0.to_string()]
        } else {
            Vec::new()
        };

        // While a text layer is edited in place, the canvas belongs to the text editor.
        let editing = crate::inline_text::session(ui.ctx()).and_then(|s| {
            editor
                .composition
                .layers
                .iter()
                .find(|l| l.id.0.to_string() == s.target)
                .filter(|l| matches!(l.content, zeno_engine::LayerContent::Text(_)))
                .map(|l| l.id)
        });
        let events = if let Some(lid) = editing {
            edit_text_in_place(editor, ui, canvas_rect, canvas_size, lid);
            Vec::new()
        } else {
            editor.transform_gizmo_state.draw_and_interact(
                ui,
                canvas_rect,
                canvas_size,
                vec2(editor.pan.x, editor.pan.y),
                editor.zoom,
                &gizmo_items,
                &selected_ids,
            )
        };

        for event in events {
            match event {
                TransformGizmoEvent::SelectOnly(id_str) => {
                    if let Ok(uid) = uuid::Uuid::parse_str(&id_str) {
                        editor.selected_layer_id = Some(zeno_core::LayerId(uid));
                    }
                }
                TransformGizmoEvent::ToggleSelect(id_str) => {
                    if let Ok(uid) = uuid::Uuid::parse_str(&id_str) {
                        let id = zeno_core::LayerId(uid);
                        editor.selected_layer_id =
                            (editor.selected_layer_id != Some(id)).then_some(id);
                    }
                }
                TransformGizmoEvent::SelectMultiple(ids) => {
                    if let Some(uid) = ids.first().and_then(|f| uuid::Uuid::parse_str(f).ok()) {
                        editor.selected_layer_id = Some(zeno_core::LayerId(uid));
                    }
                }
                TransformGizmoEvent::DeselectAll => editor.selected_layer_id = None,
                TransformGizmoEvent::DragStarted => editor.begin_edit(),
                TransformGizmoEvent::DoubleClicked { id, rect } => {
                    let text = uuid::Uuid::parse_str(&id).ok().and_then(|uid| {
                        editor.composition.layers.iter().find(|l| l.id.0 == uid).and_then(
                            |l| match &l.content {
                                zeno_engine::LayerContent::Text(t) => {
                                    Some((t.clone(), l.transform.position.clone()))
                                }
                                _ => None,
                            },
                        )
                    });
                    if let Some((t, _)) = text {
                        let value = t.text.evaluate_at(time);
                        let map = layer_caret_map(&t, &value);
                        let caret = ui.input(|i| i.pointer.interact_pos()).map(|p| {
                            let s = rect.width() / map.width;
                            map.hit((p.x - rect.min.x) / s, (p.y - rect.min.y) / s)
                        });
                        if let Ok(uid) = uuid::Uuid::parse_str(&id) {
                            editor.selected_layer_id = Some(zeno_core::LayerId(uid));
                        }
                        editor.begin_edit();
                        crate::inline_text::begin(ui.ctx(), &id, &value, caret);
                    }
                }
                TransformGizmoEvent::Transformed {
                    id,
                    center_x,
                    center_y,
                    width,
                    height,
                    rotation_degrees,
                } => {
                    let Ok(uid) = uuid::Uuid::parse_str(&id) else { continue };
                    let lid = zeno_core::LayerId(uid);
                    let Some(g) = geoms.get(&lid).cloned() else { continue };
                    editor.begin_edit();
                    if let Some(layer) = editor.layer_mut(lid) {
                        apply_gizmo(layer, &g, time, center_x, center_y, width, height, rotation_degrees);
                    }
                }
            }
        }
        if !ui.input(|i| i.pointer.any_down()) && crate::inline_text::session(ui.ctx()).is_none() {
            editor.end_edit("Transform");
        }
    });
}

/// Caret geometry of a text layer as the renderer lays out `text`.
fn layer_caret_map(
    content: &zeno_engine::TextContent,
    text: &str,
) -> zeno_engine::render::fonts::CaretMap {
    zeno_engine::render::fonts::caret_map_block(
        text,
        &zeno_engine::render::text_raster::style_for(content),
    )
}

/// Text layer editing on the canvas: the layer itself shows the text as it is typed (its
/// text property is updated live); only the caret and selection are drawn here. Applying
/// records a single undo step.
fn edit_text_in_place(
    editor: &mut OverlayEditor,
    ui: &mut Ui,
    viewport: Rect,
    canvas: egui::Vec2,
    lid: zeno_core::LayerId,
) {
    use crate::inline_text::{self as edit, Outcome};
    let ctx = ui.ctx().clone();
    let Some(layer) = editor.composition.layers.iter().find(|l| l.id == lid) else {
        edit::abandon(&ctx);
        return;
    };
    let zeno_engine::LayerContent::Text(content) = &layer.content else {
        return;
    };
    let content = content.clone();
    let time = editor.clock.time();
    let pos = match props::value_at(layer, PropKey::Position, time) {
        PropValue::Vec(v) => v,
        _ => Vec3::ZERO,
    };
    let anchor = match props::value_at(layer, PropKey::AnchorPoint, time) {
        PropValue::Vec(v) => v,
        _ => Vec3::ZERO,
    };
    let scale = match props::value_at(layer, PropKey::Scale, time) {
        PropValue::Vec(v) => v,
        _ => Vec3::splat(100.0),
    };
    let pos = pos - Vec3::new(anchor.x * scale.x / 100.0, anchor.y * scale.y / 100.0, 0.0);
    let center = viewport.center() + vec2(editor.pan.x, editor.pan.y);
    let to_screen = |x: f32, y: f32| {
        egui::pos2(
            center.x + (x - canvas.x * 0.5) * editor.zoom,
            center.y + (y - canvas.y * 0.5) * editor.zoom,
        )
    };
    let text = edit::session(&ctx).map(|s| s.text).unwrap_or_default();
    let map = layer_caret_map(&content, &text);
    let (kx, ky) = (
        editor.zoom * scale.x / 100.0,
        editor.zoom * scale.y / 100.0,
    );
    let origin = to_screen(pos.x, pos.y);
    let item = Rect::from_min_size(origin, vec2(map.width * kx, map.height * ky));
    let resp = ui.interact(viewport, ui.id().with("zc_layer_text_edit"), Sense::click_and_drag());

    let mut out = edit::handle_keys(&ctx, &map);
    if out == Outcome::None {
        out = edit::handle_pointer(
            &ctx,
            &resp,
            &map,
            |p| item.expand(4.0).contains(p),
            |p| ((p.x - origin.x) / kx, (p.y - origin.y) / ky),
        );
    }
    // Source Text at the current time (a keyframe there when the text is animated).
    let time = editor.clock.time();
    match out {
        Outcome::Changed(t) => {
            editor.begin_edit();
            if let Some(l) = editor.layer_mut(lid) {
                props::set_value(l, PropKey::SourceText, time, PropValue::Text(t));
            }
        }
        Outcome::Commit { .. } => {
            editor.selected_layer_id = Some(lid);
            editor.end_edit("Edit Text");
        }
        Outcome::Cancel { .. } => editor.cancel_edit(),
        Outcome::None => {}
    }

    ui.painter().rect_stroke(
        item,
        egui::CornerRadius::ZERO,
        Stroke::new(1.0_f32, crate::theme::ACCENT),
        egui::StrokeKind::Outside,
    );
    if let Some(s) = edit::session(&ctx) {
        let map = layer_caret_map(&content, &s.text);
        edit::paint(ui, &map, |x, y| origin + vec2(x * kx, y * ky), kx);
    }
}

/// A layer's box on the composition at a time: centre, size and rotation in comp pixels,
/// plus what is needed to map gizmo edits back to its own transform.
#[derive(Clone)]
pub(crate) struct Geometry {
    pub(crate) center: egui::Vec2,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) rotation: f32,
    pub(crate) base: (f32, f32),
    pub(crate) anchor: Vec3,
    pub(crate) position: Vec3,
    pub(crate) scale: Vec3,
    pub(crate) local_rotation: Vec3,
    pub(crate) parent: zeno_core::Mat4,
}

fn rotate(v: egui::Vec2, deg: f32) -> egui::Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    vec2(v.x * c - v.y * s, v.x * s + v.y * c)
}

pub(crate) fn layer_geometry(
    dims: &std::collections::HashMap<zeno_core::AssetId, (u32, u32)>,
    layer: &zeno_engine::Layer,
    frame: &zeno_engine::eval::ResolvedFrame,
    time: f64,
) -> Geometry {
    let base = layer_base_size(dims, layer);
    let v = |k| match props::value_at(layer, k, time) {
        PropValue::Vec(v) => v,
        _ => Vec3::ZERO,
    };
    let (pos, anchor, scale, rot) = (
        v(PropKey::Position),
        v(PropKey::AnchorPoint),
        v(PropKey::Scale),
        v(PropKey::Rotation),
    );
    let parent = layer
        .parent
        .and_then(|pid| frame.layers.iter().find(|r| r.id == pid))
        .map(|r| r.world_matrix)
        .unwrap_or(zeno_core::Mat4::IDENTITY);
    let half = vec2(base.0 * 0.5, base.1 * 0.5);
    let local_center = vec2(pos.x, pos.y)
        + rotate(
            vec2((half.x - anchor.x) * scale.x / 100.0, (half.y - anchor.y) * scale.y / 100.0),
            rot.z,
        );
    let world = parent.transform_point3(zeno_core::Vec3::new(local_center.x, local_center.y, 0.0));
    let (psx, psy) = (
        parent.x_axis.truncate().truncate().length(),
        parent.y_axis.truncate().truncate().length(),
    );
    let prot = parent.x_axis.y.atan2(parent.x_axis.x).to_degrees();
    Geometry {
        center: vec2(world.x, world.y),
        width: (base.0 * scale.x.abs() / 100.0 * psx).max(4.0),
        height: (base.1 * scale.y.abs() / 100.0 * psy).max(4.0),
        rotation: rot.z + prot,
        base,
        anchor,
        position: pos,
        scale,
        local_rotation: rot,
        parent,
    }
}

/// Maps a gizmo edit (comp space) back to the layer's position / scale / rotation at `time`
/// (creating keyframes on animated properties, like After Effects).
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_gizmo(
    layer: &mut zeno_engine::Layer,
    g: &Geometry,
    time: f64,
    cx: f32,
    cy: f32,
    width: f32,
    height: f32,
    rotation: f32,
) {
    let inv = g.parent.inverse();
    let lc = inv.transform_point3(zeno_core::Vec3::new(cx, cy, 0.0));
    let (psx, psy) = (
        g.parent.x_axis.truncate().truncate().length().max(1e-6),
        g.parent.y_axis.truncate().truncate().length().max(1e-6),
    );
    let prot = g.parent.x_axis.y.atan2(g.parent.x_axis.x).to_degrees();
    let sign = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
    let sx = width / (g.base.0.max(1.0) * psx) * 100.0 * sign(g.scale.x);
    let sy = height / (g.base.1.max(1.0) * psy) * 100.0 * sign(g.scale.y);
    let rz = rotation - prot;
    let half = vec2(g.base.0 * 0.5, g.base.1 * 0.5);
    let off = rotate(
        vec2((half.x - g.anchor.x) * sx / 100.0, (half.y - g.anchor.y) * sy / 100.0),
        rz,
    );
    let pos = Vec3::new(lc.x - off.x, lc.y - off.y, g.position.z);
    if (pos - g.position).length() > 1e-3 {
        props::set_value(layer, PropKey::Position, time, PropValue::Vec(pos));
    }
    if (sx - g.scale.x).abs() > 1e-3 || (sy - g.scale.y).abs() > 1e-3 {
        props::set_value(layer, PropKey::Scale, time, PropValue::Vec(Vec3::new(sx, sy, g.scale.z)));
    }
    if (rz - g.local_rotation.z).abs() > 1e-3 {
        props::set_value(
            layer,
            PropKey::Rotation,
            time,
            PropValue::Vec(Vec3::new(g.local_rotation.x, g.local_rotation.y, rz)),
        );
    }
}

/// Hand, Zoom, Text and shape tools on the composition viewer.
fn canvas_tool(
    editor: &mut OverlayEditor,
    ui: &mut Ui,
    rect: Rect,
    to_logical: &dyn Fn(egui::Pos2) -> egui::Vec2,
) {
    let resp = ui.interact(rect, ui.id().with("zc_canvas_tool"), Sense::click_and_drag());
    match editor.tool {
        Tool::Hand => {
            if resp.hovered() {
                ui.ctx().set_cursor_icon(if resp.dragged() {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
            }
            if resp.dragged() {
                editor.pan.x += resp.drag_delta().x;
                editor.pan.y += resp.drag_delta().y;
            }
        }
        Tool::Zoom => {
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ZoomIn);
            }
            if resp.clicked() {
                let out = ui.input(|i| i.modifiers.alt);
                editor.zoom = if out { editor.zoom / 1.25 } else { editor.zoom * 1.25 }.clamp(0.05, 8.0);
            }
        }
        Tool::Text => {
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            if let (true, Some(p)) = (resp.clicked(), resp.interact_pointer_pos()) {
                let at = to_logical(p);
                let id = editor.add_text_layer("Text", "");
                if let Some(l) = editor.layer_mut(id) {
                    l.transform.position = zeno_core::Property::constant(Vec3::new(at.x, at.y - 40.0, 0.0));
                    l.name = "Text".into();
                }
                editor.tool = Tool::Select;
                editor.begin_edit();
                crate::inline_text::begin(ui.ctx(), &id.0.to_string(), "", Some(0));
            }
        }
        Tool::Rectangle | Tool::Ellipse => {
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
            let start_key = ui.id().with("zc_shape_start");
            if resp.drag_started() {
                if let Some(p) = resp.interact_pointer_pos() {
                    ui.ctx().data_mut(|d| d.insert_temp(start_key, p));
                }
            }
            let start: Option<egui::Pos2> = ui.ctx().data(|d| d.get_temp(start_key));
            if let (Some(a), Some(b)) = (start, resp.interact_pointer_pos()) {
                let r = Rect::from_two_pos(a, b);
                if resp.dragged() {
                    if editor.tool == Tool::Ellipse {
                        ui.painter().add(egui::Shape::ellipse_stroke(r.center(), r.size() / 2.0, Stroke::new(1.5_f32, ACCENT)));
                    } else {
                        ui.painter().rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.5_f32, ACCENT), StrokeKind::Inside);
                    }
                }
                if resp.drag_stopped() {
                    ui.ctx().data_mut(|d| d.remove::<egui::Pos2>(start_key));
                    let (la, lb) = (to_logical(r.min), to_logical(r.max));
                    let size = zeno_core::Vec2::new((lb.x - la.x).max(2.0), (lb.y - la.y).max(2.0));
                    let ellipse = editor.tool == Tool::Ellipse;
                    let id = editor.add_shape_layer(
                        if ellipse { "Ellipse" } else { "Rectangle" },
                        size,
                        zeno_core::Color::rgba(0.42, 0.45, 0.96, 1.0),
                    );
                    if let Some(l) = editor.layer_mut(id) {
                        l.transform.position = zeno_core::Property::constant(Vec3::new(la.x, la.y, 0.0));
                        if ellipse {
                            if let zeno_engine::LayerContent::Shape(s) = &mut l.content {
                                s.geometry = zeno_engine::ShapeGeometry::Ellipse {
                                    radius: zeno_core::Property::constant(size * 0.5),
                                };
                            }
                        }
                    }
                    editor.tool = Tool::Select;
                }
            }
        }
        Tool::Select => {}
    }
}

/// Unscaled on-canvas size of a layer's content, matching what the renderer draws.
fn layer_base_size(
    asset_dimensions: &std::collections::HashMap<zeno_core::AssetId, (u32, u32)>,
    layer: &zeno_engine::Layer,
) -> (f32, f32) {
    match &layer.content {
        zeno_engine::LayerContent::Shape(s) => match &s.geometry {
            zeno_engine::ShapeGeometry::Rectangle { size } => {
                let v = *size.fallback_value();
                (v.x, v.y)
            }
            zeno_engine::ShapeGeometry::Ellipse { radius } => {
                let r = *radius.fallback_value();
                (r.x * 2.0, r.y * 2.0)
            }
            _ => (120.0, 80.0),
        },
        zeno_engine::LayerContent::Text(t) => zeno_engine::render::text_raster::measure_text(t),
        zeno_engine::LayerContent::Particles(..) => (200.0, 200.0),
        zeno_engine::LayerContent::Image { asset } => asset_dimensions
            .get(asset)
            .map(|&(w, h)| (w as f32, h as f32))
            .unwrap_or((320.0, 180.0)),
        zeno_engine::LayerContent::Video { .. } => (320.0, 180.0),
        _ => (160.0, 90.0),
    }
}
