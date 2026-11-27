//! Shared interactive on-canvas transform gizmo component.
//!
//! Reused across Live Studio Preview Canvas and Overlay Editor Canvas.
//! Implements Section 4 of UX & Completeness Pass (v1.2):
//! - Selection bounding box with 8 resize handles + rotate handle
//! - Body dragging (position)
//! - Corner scaling (Shift = preserve aspect, Alt = scale from center)
//! - Edge stretching (single axis)
//! - Rotate handle (Shift = 15° snapping)
//! - Canvas hit testing (topmost wins, click empty deselects)
//! - Arrow key nudging (1px, Shift = 10px)
//! - Multi-selection (Ctrl+click, marquee drag)

use egui::{
    pos2, vec2, CornerRadius, CursorIcon, FontId, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};

use crate::theme::{ACCENT, BORDER_WIDTH, SURFACE_0, SURFACE_3, TEXT, TEXT_MUTED};

/// Represents an item on the canvas that can be transformed.
#[derive(Debug, Clone, PartialEq)]
pub struct TransformGizmoItem {
    pub id: String,
    pub name: String,
    /// Center X coordinate in logical canvas units (e.g. 1920x1080)
    pub center_x: f32,
    /// Center Y coordinate in logical canvas units
    pub center_y: f32,
    /// Width in logical canvas units
    pub width: f32,
    /// Height in logical canvas units
    pub height: f32,
    /// Clockwise rotation in degrees
    pub rotation_degrees: f32,
    pub locked: bool,
    pub visible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GizmoHandle {
    Body,
    TopLeft,
    TopMid,
    TopRight,
    RightMid,
    BottomRight,
    BottomMid,
    BottomLeft,
    LeftMid,
    Rotate,
}

#[derive(Debug, Clone)]
pub struct ActiveGizmoDrag {
    pub handle: GizmoHandle,
    pub initial_pointer_logical: Vec2,
    pub initial_items: Vec<(String, TransformGizmoItem)>,
}

/// Internal state tracking active transform drags and marquee selection.
#[derive(Debug, Clone, Default)]
pub struct TransformGizmoState {
    pub active_drag: Option<ActiveGizmoDrag>,
    pub marquee_start_logical: Option<Vec2>,
    pub current_pointer_logical: Option<Vec2>,
}

/// Events produced during gizmo interaction to update editor or compositor state.
#[derive(Debug, Clone)]
pub enum TransformGizmoEvent {
    SelectOnly(String),
    ToggleSelect(String),
    SelectMultiple(Vec<String>),
    DeselectAll,
    DragStarted,
    /// Double-click on an item (locked items included): `rect` is its unrotated box on
    /// screen, for in-place editors such as text editing.
    DoubleClicked {
        id: String,
        rect: Rect,
    },
    Transformed {
        id: String,
        center_x: f32,
        center_y: f32,
        width: f32,
        height: f32,
        rotation_degrees: f32,
    },
}

impl TransformGizmoState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Renders gizmo overlays and handles mouse/keyboard events on the canvas.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_and_interact(
        &mut self,
        ui: &mut Ui,
        viewport_rect: Rect,
        canvas_size: Vec2,
        pan: Vec2,
        zoom: f32,
        items: &[TransformGizmoItem],
        selected_ids: &[String],
    ) -> Vec<TransformGizmoEvent> {
        let (_resp, events) = self.draw_and_interact_with_response(
            ui,
            viewport_rect,
            canvas_size,
            pan,
            zoom,
            items,
            selected_ids,
        );
        events
    }

    /// Renders gizmo overlays, handles interaction, and returns the canvas egui::Response for context menus.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_and_interact_with_response(
        &mut self,
        ui: &mut Ui,
        viewport_rect: Rect,
        canvas_size: Vec2,
        pan: Vec2,
        zoom: f32,
        items: &[TransformGizmoItem],
        selected_ids: &[String],
    ) -> (egui::Response, Vec<TransformGizmoEvent>) {
        let mut events = Vec::new();

        let interact_rect = if ui.max_rect().is_positive() {
            ui.max_rect().union(viewport_rect)
        } else {
            viewport_rect
        };
        let response = ui.interact(
            interact_rect,
            ui.id().with("transform_canvas_interact"),
            Sense::click_and_drag(),
        );

        // Helper functions for coordinate projections
        let screen_center = viewport_rect.center() + pan;
        let logical_to_screen = |lx: f32, ly: f32| -> Pos2 {
            let sx = screen_center.x + (lx - canvas_size.x * 0.5) * zoom;
            let sy = screen_center.y + (ly - canvas_size.y * 0.5) * zoom;
            pos2(sx, sy)
        };

        let screen_to_logical = |sp: Pos2| -> Vec2 {
            let lx = canvas_size.x * 0.5 + (sp.x - screen_center.x) / zoom;
            let ly = canvas_size.y * 0.5 + (sp.y - screen_center.y) / zoom;
            vec2(lx, ly)
        };

        // Use unclipped layer painter so handles/bounding-box can extend outside canvas rect (Image 2)
        let painter = ui.painter();
        let pointer_pos = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|i| i.pointer.latest_pos()));
        let pointer_logical = pointer_pos.map(screen_to_logical);
        self.current_pointer_logical = pointer_logical;

        let modifiers = ui.input(|i| i.modifiers);
        let shift_held = modifiers.shift;
        let alt_held = modifiers.alt;
        let ctrl_held = modifiers.ctrl || modifiers.command;

        // 1. Arrow key nudging when selected item exists and canvas is hovered/focused
        if (response.hovered() || response.has_focus()) && !selected_ids.is_empty() {
            let nudge_step = if shift_held { 10.0 } else { 1.0 };
            let mut nudge_x = 0.0;
            let mut nudge_y = 0.0;

            if ui.input(|i| i.key_pressed(Key::ArrowLeft)) {
                nudge_x -= nudge_step;
            }
            if ui.input(|i| i.key_pressed(Key::ArrowRight)) {
                nudge_x += nudge_step;
            }
            if ui.input(|i| i.key_pressed(Key::ArrowUp)) {
                nudge_y -= nudge_step;
            }
            if ui.input(|i| i.key_pressed(Key::ArrowDown)) {
                nudge_y += nudge_step;
            }

            if nudge_x != 0.0 || nudge_y != 0.0 {
                events.push(TransformGizmoEvent::DragStarted);
                for id in selected_ids {
                    if let Some(item) = items.iter().find(|it| &it.id == id && !it.locked) {
                        events.push(TransformGizmoEvent::Transformed {
                            id: item.id.clone(),
                            center_x: item.center_x + nudge_x,
                            center_y: item.center_y + nudge_y,
                            width: item.width,
                            height: item.height,
                            rotation_degrees: item.rotation_degrees,
                        });
                    }
                }
            }
        }

        // 2. Determine hovered handle if an item is selected
        let handle_radius_screen = 6.0;
        let hit_dist = handle_radius_screen + 6.0; // 12.0px comfortable hit radius

        let primary_item_opt = selected_ids
            .first()
            .and_then(|id| items.iter().find(|it| &it.id == id && !it.locked).cloned());

        let test_primary_handle = |pos: Pos2| -> Option<GizmoHandle> {
            let item = primary_item_opt.as_ref()?;
            let center_screen = logical_to_screen(item.center_x, item.center_y);
            let half_w = (item.width * 0.5 * zoom).max(4.0);
            let half_h = (item.height * 0.5 * zoom).max(4.0);
            let rad = item.rotation_degrees.to_radians();
            let (cos_a, sin_a) = (rad.cos(), rad.sin());

            let rotate_local = |lx: f32, ly: f32| -> Pos2 {
                let rx = lx * cos_a - ly * sin_a;
                let ry = lx * sin_a + ly * cos_a;
                pos2(center_screen.x + rx, center_screen.y + ry)
            };

            let h_rot = rotate_local(0.0, -half_h - 18.0);
            let h_tl = rotate_local(-half_w, -half_h);
            let h_tr = rotate_local(half_w, -half_h);
            let h_br = rotate_local(half_w, half_h);
            let h_bl = rotate_local(-half_w, half_h);
            let h_tm = rotate_local(0.0, -half_h);
            let h_bm = rotate_local(0.0, half_h);
            let h_lm = rotate_local(-half_w, 0.0);
            let h_rm = rotate_local(half_w, 0.0);

            if (pos - h_rot).length() <= hit_dist {
                Some(GizmoHandle::Rotate)
            } else if (pos - h_tl).length() <= hit_dist {
                Some(GizmoHandle::TopLeft)
            } else if (pos - h_tr).length() <= hit_dist {
                Some(GizmoHandle::TopRight)
            } else if (pos - h_br).length() <= hit_dist {
                Some(GizmoHandle::BottomRight)
            } else if (pos - h_bl).length() <= hit_dist {
                Some(GizmoHandle::BottomLeft)
            } else if (pos - h_tm).length() <= hit_dist {
                Some(GizmoHandle::TopMid)
            } else if (pos - h_bm).length() <= hit_dist {
                Some(GizmoHandle::BottomMid)
            } else if (pos - h_lm).length() <= hit_dist {
                Some(GizmoHandle::LeftMid)
            } else if (pos - h_rm).length() <= hit_dist {
                Some(GizmoHandle::RightMid)
            } else {
                None
            }
        };

        let is_inside_primary_body = |pos: Pos2| -> bool {
            let Some(item) = primary_item_opt.as_ref() else {
                return false;
            };
            let center_screen = logical_to_screen(item.center_x, item.center_y);
            let half_w = (item.width * 0.5 * zoom).max(4.0);
            let half_h = (item.height * 0.5 * zoom).max(4.0);
            let rad = item.rotation_degrees.to_radians();
            let (cos_a, sin_a) = (rad.cos(), rad.sin());
            let diff = pos - center_screen;
            let unrot_x = diff.x * cos_a + diff.y * sin_a;
            let unrot_y = -diff.x * sin_a + diff.y * cos_a;
            unrot_x.abs() <= half_w && unrot_y.abs() <= half_h
        };

        let mut hovered_handle: Option<(String, GizmoHandle)> = None;
        if let (Some(ref item), Some(ptr)) = (&primary_item_opt, pointer_pos) {
            if let Some(h) = test_primary_handle(ptr) {
                hovered_handle = Some((item.id.clone(), h));
            } else if is_inside_primary_body(ptr) {
                hovered_handle = Some((item.id.clone(), GizmoHandle::Body));
            }
        }

        // Set appropriate cursor icon when hovering handles
        if let Some((_, handle)) = hovered_handle {
            let cursor = match handle {
                GizmoHandle::Rotate => CursorIcon::Crosshair,
                GizmoHandle::TopLeft | GizmoHandle::BottomRight => CursorIcon::ResizeNwSe,
                GizmoHandle::TopRight | GizmoHandle::BottomLeft => CursorIcon::ResizeNeSw,
                GizmoHandle::TopMid | GizmoHandle::BottomMid => CursorIcon::ResizeVertical,
                GizmoHandle::LeftMid | GizmoHandle::RightMid => CursorIcon::ResizeHorizontal,
                GizmoHandle::Body => CursorIcon::Move,
            };
            ui.ctx().set_cursor_icon(cursor);
        }

        // Helper: hit test topmost visible item
        let find_topmost_hit = |ptr: Vec2| -> Option<TransformGizmoItem> {
            for item in items.iter().rev() {
                if !item.visible {
                    continue;
                }
                let dx = ptr.x - item.center_x;
                let dy = ptr.y - item.center_y;
                let rad = item.rotation_degrees.to_radians();
                let unrot_x = dx * rad.cos() + dy * rad.sin();
                let unrot_y = -dx * rad.sin() + dy * rad.cos();
                if unrot_x.abs() <= item.width * 0.5 && unrot_y.abs() <= item.height * 0.5 {
                    return Some(item.clone());
                }
            }
            None
        };

        // 3. Handle Direct Mouse Left-Click (Select without requiring a drag)
        if response.clicked() {
            let click_pos = ui.input(|i| i.pointer.interact_pos()).or(pointer_pos);
            if let Some(pos) = click_pos {
                let ptr_log = screen_to_logical(pos);
                let hit_handle = test_primary_handle(pos).is_some();
                if !hit_handle {
                    if let Some(hit_item) = find_topmost_hit(ptr_log) {
                        if shift_held || ctrl_held {
                            events.push(TransformGizmoEvent::ToggleSelect(hit_item.id));
                        } else {
                            events.push(TransformGizmoEvent::SelectOnly(hit_item.id));
                        }
                    } else if !shift_held && !ctrl_held {
                        // Clicking empty canvas or empty space outside canvas deselects
                        events.push(TransformGizmoEvent::DeselectAll);
                    }
                }
            }
        }

        // 3b. Double-click: hand the item to the caller (e.g. in-place text editing).
        if response.double_clicked() {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()).or(pointer_pos) {
                if let Some(hit) = find_topmost_hit(screen_to_logical(pos)) {
                    let min = logical_to_screen(
                        hit.center_x - hit.width * 0.5,
                        hit.center_y - hit.height * 0.5,
                    );
                    let max = logical_to_screen(
                        hit.center_x + hit.width * 0.5,
                        hit.center_y + hit.height * 0.5,
                    );
                    events.push(TransformGizmoEvent::DoubleClicked {
                        id: hit.id,
                        rect: Rect::from_min_max(min, max),
                    });
                }
            }
        }

        // 4. Handle Secondary Click (Right-click selects the target layer before context menu)
        if response.secondary_clicked() {
            let click_pos = ui.input(|i| i.pointer.interact_pos()).or(pointer_pos);
            if let Some(pos) = click_pos {
                let ptr_log = screen_to_logical(pos);
                if let Some(hit_item) = find_topmost_hit(ptr_log) {
                    if !selected_ids.contains(&hit_item.id) {
                        events.push(TransformGizmoEvent::SelectOnly(hit_item.id));
                    }
                }
            }
        }

        // 5. Handle Mouse Drag Initiation
        if response.drag_started() {
            let drag_origin = ui.input(|i| i.pointer.press_origin()).or(pointer_pos);
            if let Some(orig_pos) = drag_origin {
                let orig_log = screen_to_logical(orig_pos);

                // Section 2.4: Disambiguate handle drag from body/multi-select
                if let (Some(ref item), Some(handle)) =
                    (&primary_item_opt, test_primary_handle(orig_pos))
                {
                    // Shift held while starting a drag on an already-selected layer's handle
                    // -> constrain-proportions on that one layer's transform only. No change to selection!
                    self.active_drag = Some(ActiveGizmoDrag {
                        handle,
                        initial_pointer_logical: orig_log,
                        initial_items: vec![(item.id.clone(), item.clone())],
                    });
                    events.push(TransformGizmoEvent::DragStarted);
                } else if is_inside_primary_body(orig_pos) {
                    // Dragging body of selected primary item
                    let snapshot: Vec<(String, TransformGizmoItem)> = items
                        .iter()
                        .filter(|it| selected_ids.contains(&it.id) && !it.locked)
                        .map(|it| (it.id.clone(), it.clone()))
                        .collect();

                    self.active_drag = Some(ActiveGizmoDrag {
                        handle: GizmoHandle::Body,
                        initial_pointer_logical: orig_log,
                        initial_items: snapshot,
                    });
                    events.push(TransformGizmoEvent::DragStarted);
                } else {
                    // Clicked directly on another layer (topmost wins)
                    if let Some(hit_item) = find_topmost_hit(orig_log) {
                        // Shift held while clicking a layer's body (not a handle) -> add to selection
                        if shift_held || ctrl_held {
                            events.push(TransformGizmoEvent::ToggleSelect(hit_item.id.clone()));
                        } else {
                            events.push(TransformGizmoEvent::SelectOnly(hit_item.id.clone()));
                        }
                        if !hit_item.locked {
                            self.active_drag = Some(ActiveGizmoDrag {
                                handle: GizmoHandle::Body,
                                initial_pointer_logical: orig_log,
                                initial_items: vec![(hit_item.id.clone(), hit_item)],
                            });
                            events.push(TransformGizmoEvent::DragStarted);
                        }
                    } else {
                        // Clicked empty canvas or empty monitor space: start marquee drag
                        if !shift_held && !ctrl_held {
                            events.push(TransformGizmoEvent::DeselectAll);
                        }
                        self.marquee_start_logical = Some(orig_log);
                    }
                }
            }
        }

        // 4. Handle Ongoing Drag
        if response.dragged() {
            if let Some(ref drag) = self.active_drag {
                if let Some(ptr_log) = pointer_logical {
                    let delta = ptr_log - drag.initial_pointer_logical;

                    for (id, initial_item) in &drag.initial_items {
                        match drag.handle {
                            GizmoHandle::Body => {
                                events.push(TransformGizmoEvent::Transformed {
                                    id: id.clone(),
                                    center_x: initial_item.center_x + delta.x,
                                    center_y: initial_item.center_y + delta.y,
                                    width: initial_item.width,
                                    height: initial_item.height,
                                    rotation_degrees: initial_item.rotation_degrees,
                                });
                            }
                            GizmoHandle::Rotate => {
                                let orig_center =
                                    vec2(initial_item.center_x, initial_item.center_y);
                                let dir = ptr_log - orig_center;
                                let angle_rad = dir.y.atan2(dir.x);
                                let mut angle_deg = angle_rad.to_degrees() + 90.0;
                                if shift_held {
                                    angle_deg = (angle_deg / 15.0).round() * 15.0;
                                }
                                events.push(TransformGizmoEvent::Transformed {
                                    id: id.clone(),
                                    center_x: initial_item.center_x,
                                    center_y: initial_item.center_y,
                                    width: initial_item.width,
                                    height: initial_item.height,
                                    rotation_degrees: angle_deg,
                                });
                            }
                            handle => {
                                // Scale & stretch handles
                                let rad = initial_item.rotation_degrees.to_radians();
                                let (cos_a, sin_a) = (rad.cos(), rad.sin());
                                let unrot_delta_x = delta.x * cos_a + delta.y * sin_a;
                                let unrot_delta_y = -delta.x * sin_a + delta.y * cos_a;

                                let mut new_w = initial_item.width;
                                let mut new_h = initial_item.height;
                                let mut shift_cx = 0.0;
                                let mut shift_cy = 0.0;

                                let scale_mult = if alt_held { 2.0 } else { 1.0 };

                                match handle {
                                    GizmoHandle::RightMid => {
                                        new_w = (initial_item.width + unrot_delta_x * scale_mult)
                                            .max(10.0);
                                        if !alt_held {
                                            shift_cx = (new_w - initial_item.width) * 0.5;
                                        }
                                    }
                                    GizmoHandle::LeftMid => {
                                        new_w = (initial_item.width - unrot_delta_x * scale_mult)
                                            .max(10.0);
                                        if !alt_held {
                                            shift_cx = -(new_w - initial_item.width) * 0.5;
                                        }
                                    }
                                    GizmoHandle::BottomMid => {
                                        new_h = (initial_item.height + unrot_delta_y * scale_mult)
                                            .max(10.0);
                                        if !alt_held {
                                            shift_cy = (new_h - initial_item.height) * 0.5;
                                        }
                                    }
                                    GizmoHandle::TopMid => {
                                        new_h = (initial_item.height - unrot_delta_y * scale_mult)
                                            .max(10.0);
                                        if !alt_held {
                                            shift_cy = -(new_h - initial_item.height) * 0.5;
                                        }
                                    }
                                    GizmoHandle::BottomRight => {
                                        new_w = (initial_item.width + unrot_delta_x * scale_mult)
                                            .max(10.0);
                                        new_h = (initial_item.height + unrot_delta_y * scale_mult)
                                            .max(10.0);
                                        if shift_held && initial_item.height > 0.0 {
                                            let aspect = initial_item.width / initial_item.height;
                                            let scale = (new_w / initial_item.width)
                                                .max(new_h / initial_item.height);
                                            new_w = initial_item.width * scale;
                                            new_h = new_w / aspect;
                                        }
                                        if !alt_held {
                                            shift_cx = (new_w - initial_item.width) * 0.5;
                                            shift_cy = (new_h - initial_item.height) * 0.5;
                                        }
                                    }
                                    GizmoHandle::TopLeft => {
                                        new_w = (initial_item.width - unrot_delta_x * scale_mult)
                                            .max(10.0);
                                        new_h = (initial_item.height - unrot_delta_y * scale_mult)
                                            .max(10.0);
                                        if shift_held && initial_item.height > 0.0 {
                                            let aspect = initial_item.width / initial_item.height;
                                            let scale = (new_w / initial_item.width)
                                                .max(new_h / initial_item.height);
                                            new_w = initial_item.width * scale;
                                            new_h = new_w / aspect;
                                        }
                                        if !alt_held {
                                            shift_cx = -(new_w - initial_item.width) * 0.5;
                                            shift_cy = -(new_h - initial_item.height) * 0.5;
                                        }
                                    }
                                    GizmoHandle::TopRight => {
                                        new_w = (initial_item.width + unrot_delta_x * scale_mult)
                                            .max(10.0);
                                        new_h = (initial_item.height - unrot_delta_y * scale_mult)
                                            .max(10.0);
                                        if shift_held && initial_item.height > 0.0 {
                                            let aspect = initial_item.width / initial_item.height;
                                            let scale = (new_w / initial_item.width)
                                                .max(new_h / initial_item.height);
                                            new_w = initial_item.width * scale;
                                            new_h = new_w / aspect;
                                        }
                                        if !alt_held {
                                            shift_cx = (new_w - initial_item.width) * 0.5;
                                            shift_cy = -(new_h - initial_item.height) * 0.5;
                                        }
                                    }
                                    GizmoHandle::BottomLeft => {
                                        new_w = (initial_item.width - unrot_delta_x * scale_mult)
                                            .max(10.0);
                                        new_h = (initial_item.height + unrot_delta_y * scale_mult)
                                            .max(10.0);
                                        if shift_held && initial_item.height > 0.0 {
                                            let aspect = initial_item.width / initial_item.height;
                                            let scale = (new_w / initial_item.width)
                                                .max(new_h / initial_item.height);
                                            new_w = initial_item.width * scale;
                                            new_h = new_w / aspect;
                                        }
                                        if !alt_held {
                                            shift_cx = -(new_w - initial_item.width) * 0.5;
                                            shift_cy = (new_h - initial_item.height) * 0.5;
                                        }
                                    }
                                    _ => {}
                                }

                                // Rotate offset delta back to world canvas space
                                let world_shift_x = shift_cx * cos_a - shift_cy * sin_a;
                                let world_shift_y = shift_cx * sin_a + shift_cy * cos_a;

                                events.push(TransformGizmoEvent::Transformed {
                                    id: id.clone(),
                                    center_x: initial_item.center_x + world_shift_x,
                                    center_y: initial_item.center_y + world_shift_y,
                                    width: new_w,
                                    height: new_h,
                                    rotation_degrees: initial_item.rotation_degrees,
                                });
                            }
                        }
                    }
                }
            }
        }

        // 5. Handle Drag Completion
        if response.drag_stopped() {
            if let (Some(m_start), Some(m_end)) = (self.marquee_start_logical, pointer_logical) {
                let min_x = m_start.x.min(m_end.x);
                let max_x = m_start.x.max(m_end.x);
                let min_y = m_start.y.min(m_end.y);
                let max_y = m_start.y.max(m_end.y);
                let m_rect = Rect::from_min_max(pos2(min_x, min_y), pos2(max_x, max_y));

                // Find all items whose bounds intersect marquee
                let mut found_ids = Vec::new();
                for item in items {
                    if item.visible && !item.locked {
                        let item_r = Rect::from_center_size(
                            pos2(item.center_x, item.center_y),
                            vec2(item.width, item.height),
                        );
                        if m_rect.intersects(item_r) {
                            found_ids.push(item.id.clone());
                        }
                    }
                }

                if !found_ids.is_empty() {
                    events.push(TransformGizmoEvent::SelectMultiple(found_ids));
                }
            }

            self.active_drag = None;
            self.marquee_start_logical = None;
        }

        // 6. Draw Marquee Box if dragging on canvas
        if let (Some(m_start), Some(m_curr)) = (self.marquee_start_logical, pointer_logical) {
            let sp1 = logical_to_screen(m_start.x, m_start.y);
            let sp2 = logical_to_screen(m_curr.x, m_curr.y);
            let screen_m_rect = Rect::from_two_pos(sp1, sp2);

            painter.rect(
                screen_m_rect,
                CornerRadius::ZERO,
                ACCENT.linear_multiply(0.15),
                Stroke::new(1.0_f32, ACCENT),
                StrokeKind::Inside,
            );
        }

        // 7. Paint Transform Gizmos for Selected Items
        for sel_id in selected_ids {
            if let Some(item) = items.iter().find(|it| &it.id == sel_id) {
                let center_screen = logical_to_screen(item.center_x, item.center_y);
                let half_w = (item.width * 0.5 * zoom).max(4.0);
                let half_h = (item.height * 0.5 * zoom).max(4.0);
                let rad = item.rotation_degrees.to_radians();
                let (cos_a, sin_a) = (rad.cos(), rad.sin());

                let rotate_local = |lx: f32, ly: f32| -> Pos2 {
                    let rx = lx * cos_a - ly * sin_a;
                    let ry = lx * sin_a + ly * cos_a;
                    pos2(center_screen.x + rx, center_screen.y + ry)
                };

                let p_tl = rotate_local(-half_w, -half_h);
                let p_tr = rotate_local(half_w, -half_h);
                let p_br = rotate_local(half_w, half_h);
                let p_bl = rotate_local(-half_w, half_h);

                // Bounding box outline
                let stroke = Stroke::new(1.0_f32, if item.locked { TEXT_MUTED } else { ACCENT });
                painter.line_segment([p_tl, p_tr], stroke);
                painter.line_segment([p_tr, p_br], stroke);
                painter.line_segment([p_br, p_bl], stroke);
                painter.line_segment([p_bl, p_tl], stroke);

                // Locked items show their outline only.
                if !item.locked {
                    let handle = |pos: Pos2| {
                        painter.rect(
                            Rect::from_center_size(pos, vec2(7.0, 7.0)),
                            CornerRadius::same(2),
                            TEXT,
                            Stroke::new(1.0_f32, ACCENT),
                            StrokeKind::Middle,
                        );
                    };

                    // Rotation knob on a short stem above the top edge.
                    let p_tm = rotate_local(0.0, -half_h);
                    let p_rot = rotate_local(0.0, -half_h - 18.0);
                    painter.line_segment([p_tm, p_rot], Stroke::new(1.0_f32, ACCENT));
                    painter.circle(p_rot, 4.0, TEXT, Stroke::new(1.0_f32, ACCENT));

                    for p in [p_tl, p_tr, p_br, p_bl] {
                        handle(p);
                    }
                    // Edge handles only when there is room, so small items stay readable.
                    if half_w * 2.0 > 56.0 {
                        handle(p_tm);
                        handle(rotate_local(0.0, half_h));
                    }
                    if half_h * 2.0 > 56.0 {
                        handle(rotate_local(half_w, 0.0));
                        handle(rotate_local(-half_w, 0.0));
                    }

                    // Live size readout while transforming.
                    if self.active_drag.is_some() {
                        let label = format!(
                            "{:.0} × {:.0}{}",
                            item.width,
                            item.height,
                            if item.rotation_degrees.abs() > 0.05 {
                                format!("  {:.1}°", item.rotation_degrees)
                            } else {
                                String::new()
                            }
                        );
                        let g = painter.layout_no_wrap(label, FontId::proportional(11.0), TEXT);
                        let bottom = p_tl.y.max(p_tr.y).max(p_br.y).max(p_bl.y);
                        let pill = Rect::from_center_size(
                            pos2(center_screen.x, bottom + 16.0),
                            g.size() + vec2(12.0, 6.0),
                        );
                        painter.rect_filled(pill, CornerRadius::same(5), ACCENT);
                        painter.galley(pill.min + vec2(6.0, 3.0), g, TEXT);
                    }
                }
            }
        }

        // 8. Modifier hint badge while dragging (Section 2.5)
        if let Some(ref drag) = self.active_drag {
            let hint_text = match drag.handle {
                GizmoHandle::Rotate => {
                    if shift_held {
                        "Shift: 15° snap (Active)"
                    } else {
                        "Shift: Snap to 15°"
                    }
                }
                GizmoHandle::BottomRight
                | GizmoHandle::BottomLeft
                | GizmoHandle::TopRight
                | GizmoHandle::TopLeft => {
                    if shift_held && alt_held {
                        "Shift: Constrain aspect (Active) | Alt: Center scale (Active)"
                    } else if shift_held {
                        "Shift: Constrain aspect (Active) | Alt: Scale from center"
                    } else if alt_held {
                        "Shift: Constrain aspect | Alt: Center scale (Active)"
                    } else {
                        "Shift: Constrain aspect | Alt: Scale from center"
                    }
                }
                GizmoHandle::RightMid
                | GizmoHandle::LeftMid
                | GizmoHandle::TopMid
                | GizmoHandle::BottomMid => {
                    if alt_held {
                        "Alt: Scale from center (Active)"
                    } else {
                        "Alt: Scale from center"
                    }
                }
                GizmoHandle::Body => "Shift / Arrow keys: Nudge (10px)",
            };

            let galley =
                painter.layout_no_wrap(hint_text.to_string(), FontId::proportional(12.0), TEXT);
            let pad = vec2(8.0, 4.0);
            let badge_size = galley.size() + pad * 2.0;
            let badge_pos = pos2(
                viewport_rect.center().x - badge_size.x * 0.5,
                (viewport_rect.bottom() - 32.0).max(viewport_rect.top() + 8.0),
            );
            let badge_rect = Rect::from_min_size(badge_pos, badge_size);
            painter.rect(
                badge_rect,
                CornerRadius::same(4),
                SURFACE_0,
                Stroke::new(BORDER_WIDTH, SURFACE_3),
                StrokeKind::Inside,
            );
            painter.galley(badge_pos + pad, galley, TEXT);
        }

        // 8. Modifier hint badge while dragging (Section 2.5)
        if let Some(ref drag) = self.active_drag {
            let hint_text = match drag.handle {
                GizmoHandle::Rotate => {
                    if shift_held {
                        "Shift: 15° snap (Active)"
                    } else {
                        "Shift: Snap to 15°"
                    }
                }
                GizmoHandle::BottomRight
                | GizmoHandle::BottomLeft
                | GizmoHandle::TopRight
                | GizmoHandle::TopLeft => {
                    if shift_held && alt_held {
                        "Shift: Constrain aspect (Active) | Alt: Center scale (Active)"
                    } else if shift_held {
                        "Shift: Constrain aspect (Active) | Alt: Scale from center"
                    } else if alt_held {
                        "Shift: Constrain aspect | Alt: Center scale (Active)"
                    } else {
                        "Shift: Constrain aspect | Alt: Scale from center"
                    }
                }
                GizmoHandle::RightMid
                | GizmoHandle::LeftMid
                | GizmoHandle::TopMid
                | GizmoHandle::BottomMid => {
                    if alt_held {
                        "Alt: Scale from center (Active)"
                    } else {
                        "Alt: Scale from center"
                    }
                }
                GizmoHandle::Body => "Shift / Arrow keys: Nudge (10px)",
            };

            let galley =
                painter.layout_no_wrap(hint_text.to_string(), FontId::proportional(12.0), TEXT);
            let pad = vec2(8.0, 4.0);
            let badge_size = galley.size() + pad * 2.0;
            let badge_pos = pos2(
                viewport_rect.center().x - badge_size.x * 0.5,
                (viewport_rect.bottom() - 32.0).max(viewport_rect.top() + 8.0),
            );
            let badge_rect = Rect::from_min_size(badge_pos, badge_size);
            painter.rect(
                badge_rect,
                CornerRadius::same(4),
                SURFACE_0,
                Stroke::new(BORDER_WIDTH, SURFACE_3),
                StrokeKind::Inside,
            );
            painter.galley(badge_pos + pad, galley, TEXT);
        }

        (response, events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gizmo_item_creation() {
        let item = TransformGizmoItem {
            id: "src_1".into(),
            name: "Camera".into(),
            center_x: 960.0,
            center_y: 540.0,
            width: 640.0,
            height: 360.0,
            rotation_degrees: 0.0,
            locked: false,
            visible: true,
        };

        assert_eq!(item.id, "src_1");
        assert_eq!(item.center_x, 960.0);
        assert_eq!(item.width, 640.0);
        assert!(!item.locked);
        assert!(item.visible);
    }

    #[test]
    fn test_rotation_15_degree_snapping() {
        let snap_15 = |angle: f32| -> f32 { (angle / 15.0).round() * 15.0 };

        assert_eq!(snap_15(14.2), 15.0);
        assert_eq!(snap_15(1.5), 0.0);
        assert_eq!(snap_15(44.0), 45.0);
        assert_eq!(snap_15(89.0), 90.0);
        assert_eq!(snap_15(-16.0), -15.0);
    }

    #[test]
    fn test_aspect_ratio_preservation_calc() {
        let orig_w = 400.0;
        let orig_h = 200.0;
        let aspect = orig_w / orig_h; // 2.0

        let new_w_raw = 600.0_f32;
        let new_h_raw = 250.0_f32;

        let scale = f32::max(new_w_raw / orig_w, new_h_raw / orig_h); // 1.5
        let final_w = orig_w * scale;
        let final_h = final_w / aspect;

        assert_eq!(final_w, 600.0);
        assert_eq!(final_h, 300.0);
        assert_eq!(final_w / final_h, 2.0);
    }

    #[test]
    fn test_hit_test_unrotated() {
        let item = TransformGizmoItem {
            id: "src_a".into(),
            name: "Display".into(),
            center_x: 500.0,
            center_y: 500.0,
            width: 200.0,
            height: 100.0,
            rotation_degrees: 0.0,
            locked: false,
            visible: true,
        };

        // Point inside
        let pt_in = vec2(550.0, 520.0);
        let dx = pt_in.x - item.center_x;
        let dy = pt_in.y - item.center_y;
        assert!(dx.abs() <= item.width * 0.5 && dy.abs() <= item.height * 0.5);

        // Point outside
        let pt_out = vec2(650.0, 500.0);
        let dx_out = pt_out.x - item.center_x;
        let dy_out = pt_out.y - item.center_y;
        assert!(!(dx_out.abs() <= item.width * 0.5 && dy_out.abs() <= item.height * 0.5));
    }

    #[test]
    fn test_canvas_click_and_right_click_selection() {
        let ctx = egui::Context::default();
        let items = vec![
            TransformGizmoItem {
                id: "item_bg".into(),
                name: "Background".into(),
                center_x: 960.0,
                center_y: 540.0,
                width: 1920.0,
                height: 1080.0,
                rotation_degrees: 0.0,
                locked: false,
                visible: true,
            },
            TransformGizmoItem {
                id: "item_cam".into(),
                name: "Player Cam".into(),
                center_x: 1600.0,
                center_y: 900.0,
                width: 400.0,
                height: 300.0,
                rotation_degrees: 0.0,
                locked: false,
                visible: true,
            },
        ];

        let mut gizmo = TransformGizmoState::default();

        let screen_r = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));

        // Frame 0: Warmup frame so egui registers the widget rect and ID
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen_r),
                time: Some(0.05),
                predicted_dt: 1.0 / 60.0,
                events: vec![egui::Event::PointerMoved(pos2(1600.0, 900.0))],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = gizmo.draw_and_interact_with_response(
                        ui,
                        screen_r,
                        vec2(1920.0, 1080.0),
                        egui::Vec2::ZERO,
                        1.0,
                        &items,
                        &[],
                    );
                });
            },
        );

        // 1. Simulate left-click on "Player Cam" (mouse down in frame 1, mouse up in frame 2)
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen_r),
                time: Some(0.1),
                predicted_dt: 1.0 / 60.0,
                events: vec![egui::Event::PointerButton {
                    pos: pos2(1600.0, 900.0),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: Default::default(),
                }],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = gizmo.draw_and_interact_with_response(
                        ui,
                        screen_r,
                        vec2(1920.0, 1080.0),
                        egui::Vec2::ZERO,
                        1.0,
                        &items,
                        &[],
                    );
                });
            },
        );

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen_r),
                time: Some(0.15),
                predicted_dt: 1.0 / 60.0,
                events: vec![
                    egui::Event::PointerMoved(pos2(1600.0, 900.0)),
                    egui::Event::PointerButton {
                        pos: pos2(1600.0, 900.0),
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (resp, events) = gizmo.draw_and_interact_with_response(
                        ui,
                        screen_r,
                        vec2(1920.0, 1080.0),
                        egui::Vec2::ZERO,
                        1.0,
                        &items,
                        &[],
                    );
                    assert!(resp.clicked());
                    assert!(events.iter().any(
                        |e| matches!(e, TransformGizmoEvent::SelectOnly(id) if id == "item_cam")
                    ));
                });
            },
        );

        // 2. Simulate right-click (secondary click) on "Background"
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen_r),
                time: Some(0.2),
                predicted_dt: 1.0 / 60.0,
                events: vec![
                    egui::Event::PointerMoved(pos2(500.0, 500.0)),
                    egui::Event::PointerButton {
                        pos: pos2(500.0, 500.0),
                        button: egui::PointerButton::Secondary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = gizmo.draw_and_interact_with_response(
                        ui,
                        screen_r,
                        vec2(1920.0, 1080.0),
                        egui::Vec2::ZERO,
                        1.0,
                        &items,
                        &["item_cam".into()],
                    );
                });
            },
        );

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen_r),
                time: Some(0.25),
                predicted_dt: 1.0 / 60.0,
                events: vec![
                    egui::Event::PointerMoved(pos2(500.0, 500.0)),
                    egui::Event::PointerButton {
                        pos: pos2(500.0, 500.0),
                        button: egui::PointerButton::Secondary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (resp, events) = gizmo.draw_and_interact_with_response(
                        ui,
                        screen_r,
                        vec2(1920.0, 1080.0),
                        egui::Vec2::ZERO,
                        1.0,
                        &items,
                        &["item_cam".into()],
                    );
                    assert!(resp.secondary_clicked());
                    assert!(events.iter().any(
                        |e| matches!(e, TransformGizmoEvent::SelectOnly(id) if id == "item_bg")
                    ));
                });
            },
        );
    }

    #[test]
    fn test_shift_drag_handle_constrains_aspect_without_affecting_layers_below() {
        let ctx = egui::Context::default();
        let items = vec![
            TransformGizmoItem {
                id: "layer_bottom".into(),
                name: "Background".into(),
                center_x: 960.0,
                center_y: 540.0,
                width: 1920.0,
                height: 1080.0,
                rotation_degrees: 0.0,
                locked: false,
                visible: true,
            },
            TransformGizmoItem {
                id: "layer_top".into(),
                name: "Foreground".into(),
                center_x: 1000.0,
                center_y: 500.0,
                width: 400.0,
                height: 200.0,
                rotation_degrees: 0.0,
                locked: false,
                visible: true,
            },
        ];

        let mut gizmo = TransformGizmoState::default();
        let screen_r = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));

        // BottomRight handle of layer_top is at (1000 + 200, 500 + 100) = (1200.0, 600.0)
        let br_handle_pos = pos2(1200.0, 600.0);

        // Frame 0: Warmup with layer_top selected
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen_r),
                time: Some(0.05),
                predicted_dt: 1.0 / 60.0,
                events: vec![egui::Event::PointerMoved(br_handle_pos)],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = gizmo.draw_and_interact_with_response(
                        ui,
                        screen_r,
                        vec2(1920.0, 1080.0),
                        egui::Vec2::ZERO,
                        1.0,
                        &items,
                        &["layer_top".into()],
                    );
                });
            },
        );

        // Frame 1: Shift-click on handle
        let shift_mod = egui::Modifiers {
            shift: true,
            ..Default::default()
        };
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen_r),
                time: Some(0.1),
                predicted_dt: 1.0 / 60.0,
                modifiers: shift_mod,
                events: vec![egui::Event::PointerButton {
                    pos: br_handle_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: shift_mod,
                }],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (_, events) = gizmo.draw_and_interact_with_response(
                        ui,
                        screen_r,
                        vec2(1920.0, 1080.0),
                        egui::Vec2::ZERO,
                        1.0,
                        &items,
                        &["layer_top".into()],
                    );
                    // Must not trigger select or multi-select of layer_bottom
                    assert!(!events.iter().any(|e| matches!(e,
                        TransformGizmoEvent::SelectOnly(id) | TransformGizmoEvent::ToggleSelect(id)
                        if id == "layer_bottom"
                    )));
                });
            },
        );

        // Frame 2: Drag handle outward to (1250.0, 650.0)
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen_r),
                time: Some(0.15),
                predicted_dt: 1.0 / 60.0,
                modifiers: shift_mod,
                events: vec![egui::Event::PointerMoved(pos2(1250.0, 650.0))],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (_, events) = gizmo.draw_and_interact_with_response(
                        ui,
                        screen_r,
                        vec2(1920.0, 1080.0),
                        egui::Vec2::ZERO,
                        1.0,
                        &items,
                        &["layer_top".into()],
                    );

                    // Transform must be emitted ONLY for layer_top, NEVER layer_bottom
                    for ev in &events {
                        if let TransformGizmoEvent::Transformed {
                            id, width, height, ..
                        } = ev
                        {
                            assert_eq!(
                                id, "layer_top",
                                "Only the handle's owning layer may be transformed"
                            );
                            // Aspect ratio 400:200 = 2.0 must be preserved!
                            let aspect = width / height;
                            assert!(
                                (aspect - 2.0).abs() < 0.01,
                                "Aspect ratio must be preserved on Shift-drag: got {}",
                                aspect
                            );
                        }
                    }
                });
            },
        );
    }

    #[test]
    fn test_clicking_empty_space_deselects() {
        let ctx = egui::Context::default();
        let items = vec![TransformGizmoItem {
            id: "layer_small".into(),
            name: "Small Box".into(),
            center_x: 960.0,
            center_y: 540.0,
            width: 100.0,
            height: 100.0,
            rotation_degrees: 0.0,
            locked: false,
            visible: true,
        }];

        let mut gizmo = TransformGizmoState::default();
        let screen_r = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1080.0));

        // Click at top-left corner (50.0, 50.0) far away from the 100x100 center box
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen_r),
                time: Some(0.05),
                predicted_dt: 1.0 / 60.0,
                events: vec![egui::Event::PointerMoved(pos2(50.0, 50.0))],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = gizmo.draw_and_interact_with_response(
                        ui,
                        screen_r,
                        vec2(1920.0, 1080.0),
                        egui::Vec2::ZERO,
                        1.0,
                        &items,
                        &["layer_small".into()],
                    );
                });
            },
        );

        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen_r),
                time: Some(0.1),
                predicted_dt: 1.0 / 60.0,
                events: vec![
                    egui::Event::PointerButton {
                        pos: pos2(50.0, 50.0),
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: Default::default(),
                    },
                    egui::Event::PointerButton {
                        pos: pos2(50.0, 50.0),
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: Default::default(),
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (resp, events) = gizmo.draw_and_interact_with_response(
                        ui,
                        screen_r,
                        vec2(1920.0, 1080.0),
                        egui::Vec2::ZERO,
                        1.0,
                        &items,
                        &["layer_small".into()],
                    );
                    assert!(resp.clicked());
                    assert!(events
                        .iter()
                        .any(|e| matches!(e, TransformGizmoEvent::DeselectAll)));
                });
            },
        );
    }
}
