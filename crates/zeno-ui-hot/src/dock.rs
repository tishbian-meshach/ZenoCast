//! Dockable studio layout and panels for Live Mode using egui_dock.

use egui::{vec2, Align2, CornerRadius, FontId, Sense, Stroke, StrokeKind, Ui};
use egui_dock::{DockState, NodeIndex, TabViewer};
use serde::{Deserialize, Serialize};

use crate::button::Button;
use crate::icon::{
    grip_handle_colored, icon_button, icon_button_enabled, icon_toggle_button_colored,
    paint_lucide_icon, IconButton, IconKind,
};
use crate::project::Project;
use crate::theme::{
    ACCENT, AMBER_WARN, CORNER_RADIUS, GREEN_OK, GRID_UNIT, RED_LIVE, ROW_HEIGHT_LIST, SURFACE_2,
    SURFACE_3, TEXT, TEXT_FAINT, TEXT_MUTED, TRANSPARENT,
};
use crate::transform_gizmo::{TransformGizmoEvent, TransformGizmoItem, TransformGizmoState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MonitorKind {
    Preview,
    Program,
}

/// Icon representing a source type.
pub fn source_kind_icon(kind: crate::project::SourceKind) -> IconKind {
    use crate::project::SourceKind as K;
    match kind {
        K::DisplayCapture => IconKind::Monitor,
        K::WindowCapture => IconKind::AppWindow,
        K::CameraFeed => IconKind::Camera,
        K::MediaFile => IconKind::Film,
        K::Image => IconKind::Image,
        K::Color => IconKind::Palette,
        K::Text => IconKind::Type,
        K::AudioInput => IconKind::Mic,
        K::AudioOutput => IconKind::Speaker,
        K::ArxOverlay => IconKind::Sparkles,
        K::Browser => IconKind::Globe,
    }
}

/// Largest size with the canvas aspect ratio that fits in `avail`.
fn fit_aspect(avail: egui::Vec2, canvas: egui::Vec2) -> egui::Vec2 {
    let aspect = canvas.x / canvas.y;
    if avail.x / aspect <= avail.y {
        vec2(avail.x, avail.x / aspect)
    } else {
        vec2(avail.y * aspect, avail.y)
    }
}

/// Studio panel tabs available in Live production mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StudioTab {
    PreviewProgram,
    Scenes,
    Sources,
    AudioMixer,
    Transitions,
    StreamControls,
}

impl StudioTab {
    /// Human-readable title for the tab bar.
    pub fn title(&self) -> &'static str {
        match self {
            Self::PreviewProgram => "Preview / Program",
            Self::Scenes => "Scenes",
            Self::Sources => "Sources",
            Self::AudioMixer => "Audio Mixer",
            Self::Transitions => "Transitions",
            Self::StreamControls => "Output",
        }
    }
}

/// Default Studio layout: Scenes and Sources on the left, monitors in the centre with the
/// audio mixer underneath, and Output / Transitions on the right.
pub fn create_default_live_layout() -> DockState<StudioTab> {
    let mut dock_state = DockState::new(vec![StudioTab::PreviewProgram]);
    let surface = dock_state.main_surface_mut();
    let [center, left] = surface.split_left(NodeIndex::root(), 0.19, vec![StudioTab::Scenes]);
    let [_scenes, _sources] = surface.split_below(left, 0.42, vec![StudioTab::Sources]);
    let [center, right] = surface.split_right(center, 0.74, vec![StudioTab::StreamControls]);
    let [_output, _transitions] = surface.split_below(right, 0.58, vec![StudioTab::Transitions]);
    let [_monitors, _mixer] = surface.split_below(center, 0.70, vec![StudioTab::AudioMixer]);
    dock_state
}

/// Dock styling: panels read as cards separated by thin gutters on the app backdrop.
pub fn studio_dock_style(style: &egui::Style) -> egui_dock::Style {
    use crate::theme::{BORDER, SURFACE_0, SURFACE_1};
    let mut s = egui_dock::Style::from_egui(style);
    s.dock_area_padding = Some(egui::Margin::same(6));
    s.main_surface_border_stroke = Stroke::NONE;
    s.main_surface_border_rounding = CornerRadius::ZERO;

    s.separator.width = 6.0;
    s.separator.extra_interact_width = 2.0;
    s.separator.extra = 120.0;
    s.separator.color_idle = SURFACE_0;
    s.separator.color_hovered = crate::theme::with_alpha(ACCENT, 140);
    s.separator.color_dragged = ACCENT;

    s.tab_bar.bg_fill = SURFACE_1;
    s.tab_bar.height = 32.0;
    s.tab_bar.hline_color = BORDER;
    s.tab_bar.corner_radius = CornerRadius {
        nw: 8,
        ne: 8,
        sw: 0,
        se: 0,
    };
    s.tab_bar.fill_tab_bar = false;

    for (t, text) in [
        (&mut s.tab.active, TEXT),
        (&mut s.tab.focused, TEXT),
        (&mut s.tab.active_with_kb_focus, TEXT),
        (&mut s.tab.focused_with_kb_focus, TEXT),
        (&mut s.tab.inactive, TEXT_MUTED),
        (&mut s.tab.inactive_with_kb_focus, TEXT_MUTED),
        (&mut s.tab.hovered, TEXT),
    ] {
        t.bg_fill = SURFACE_1;
        t.outline_color = TRANSPARENT;
        t.text_color = text;
        t.corner_radius = CornerRadius::same(6);
    }
    s.tab.hline_below_active_tab_name = false;
    s.tab.tab_body.bg_fill = SURFACE_1;
    s.tab.tab_body.stroke = Stroke::NONE;
    s.tab.tab_body.inner_margin = egui::Margin::same(10);
    s.tab.tab_body.corner_radius = CornerRadius {
        nw: 0,
        ne: 0,
        sw: 8,
        se: 8,
    };
    s.overlay.selection_color = crate::theme::with_alpha(ACCENT, 60);
    s
}

/// Dynamic context passed into tab rendering.
pub struct StudioTabViewer<'a> {
    pub project: &'a mut Project,
    pub selected_scene_id: &'a mut Option<String>,
    pub selected_source_id: &'a mut Option<String>,
    pub is_streaming: bool,
    pub is_recording: bool,
    pub output_info: OutputPanelInfo,
    pub active_transition_kind: &'a mut String,
    pub transition_duration_ms: &'a mut u32,
    pub t_bar_progress: &'a mut f32,
    pub trigger_cut: &'a mut bool,
    pub trigger_auto: &'a mut bool,
    pub trigger_toggle_stream: &'a mut bool,
    pub trigger_toggle_record: &'a mut bool,
    pub preview_texture_id: Option<egui::TextureId>,
    pub program_texture_id: Option<egui::TextureId>,
    pub audio_meters: std::collections::HashMap<String, (f32, Option<String>)>,
    pub master_peaks: [f32; 2],
    pub master_volume: &'a mut f32,
    pub master_muted: &'a mut bool,
    pub rename_scene_id: &'a mut Option<String>,
    pub rename_scene_buffer: &'a mut String,
    pub trigger_rename_scene: &'a mut Option<(String, String)>,
    pub trigger_move_scene_up: &'a mut Option<String>,
    pub trigger_move_scene_down: &'a mut Option<String>,
    pub trigger_audio_change: &'a mut bool,
    pub trigger_open_add_source: &'a mut bool,
    pub trigger_open_add_source_with_path: &'a mut Option<String>,
    pub trigger_open_edit_source: &'a mut Option<String>,
    pub trigger_remove_source: &'a mut Option<String>,
    pub trigger_toggle_source_visibility: &'a mut Option<String>,
    pub trigger_toggle_source_lock: &'a mut Option<String>,
    pub trigger_add_scene: &'a mut bool,
    pub trigger_remove_scene: &'a mut Option<String>,
    pub live_gizmo_state: &'a mut TransformGizmoState,
    pub trigger_transform_source: &'a mut Option<(String, f32, f32, f32, f32, f32)>,
    pub trigger_sync_source_order: &'a mut Option<String>,
    pub trigger_snapshot_undo: &'a mut bool,
    pub rebinding_target: &'a mut Option<crate::hotkey_registry::RebindTarget>,
    pub source_warning_message: &'a mut Option<(String, std::time::Instant)>,
    pub studio_mode: bool,
    pub trigger_toggle_studio_mode: &'a mut bool,
    pub trigger_switch_scene_direct: &'a mut Option<String>,
    pub clipboard_source: &'a mut Option<crate::project::SourceDefinition>,
    pub preview_locked: &'a mut bool,
    pub preview_scaling_mode: &'a mut crate::project::PreviewScalingMode,
    pub trigger_paste_reference: &'a mut bool,
    pub trigger_paste_duplicate: &'a mut bool,
    pub trigger_save_screenshot: &'a mut Option<(Option<String>, bool)>,
    pub trigger_resize_output_to_source: &'a mut Option<String>,
    pub trigger_open_filters: &'a mut Option<String>,
    pub trigger_copy_filters: &'a mut Option<String>,
    pub trigger_paste_filters: &'a mut Option<String>,
    pub has_clipboard_filters: bool,
    pub trigger_change_blend_mode: &'a mut Option<(String, zeno_engine::BlendMode)>,
    pub trigger_change_blend_method: &'a mut Option<(String, crate::project::BlendingMethod)>,
}

impl<'a> TabViewer for StudioTabViewer<'a> {
    type Tab = StudioTab;

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        let text = match tab {
            StudioTab::PreviewProgram if self.studio_mode => "Preview / Program",
            StudioTab::PreviewProgram => "Program",
            _ => tab.title(),
        };
        egui::RichText::new(text)
            .font(crate::theme::strong(12.0))
            .into()
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Self::Tab) {
        match tab {
            StudioTab::PreviewProgram => self.ui_preview_program(ui),
            StudioTab::Scenes => self.ui_scenes(ui),
            StudioTab::Sources => self.ui_sources(ui),
            StudioTab::AudioMixer => self.ui_audio_mixer(ui),
            StudioTab::Transitions => self.ui_transitions(ui),
            StudioTab::StreamControls => self.ui_stream_controls(ui),
        }
    }

    fn scroll_bars(&self, tab: &Self::Tab) -> [bool; 2] {
        match tab {
            // Monitors size themselves to the panel; lists scroll internally.
            StudioTab::PreviewProgram | StudioTab::AudioMixer => [false, false],
            _ => [false, true],
        }
    }

    fn closeable(&mut self, _tab: &mut Self::Tab) -> bool {
        false
    }

    fn allowed_in_windows(&self, _tab: &mut Self::Tab) -> bool {
        false
    }
}

impl<'a> StudioTabViewer<'a> {
    /// Renders the Program monitor (Normal Mode) or Preview | transition bus | Program
    /// (Studio Mode).
    fn ui_preview_program(&mut self, ui: &mut Ui) {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) && !ui.ctx().wants_keyboard_input() {
            *self.selected_source_id = None;
        }
        let canvas = vec2(
            (self.project.settings.video.base_width as f32).max(1.0),
            (self.project.settings.video.base_height as f32).max(1.0),
        );
        let header_h = 26.0;
        let avail = ui.available_size() - vec2(0.0, header_h + 6.0);

        if self.studio_mode {
            const BUS_W: f32 = 92.0;
            let max_w = ((avail.x - BUS_W - 16.0) * 0.5).max(120.0);
            let size = fit_aspect(vec2(max_w, avail.y.max(80.0)), canvas);
            let total_w = size.x * 2.0 + BUS_W + 16.0;
            let pad = ((ui.available_width() - total_w) * 0.5).max(0.0);
            ui.horizontal_top(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| self.monitor(ui, size, MonitorKind::Preview, canvas));
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.set_width(BUS_W);
                    ui.add_space(header_h + 6.0 + (size.y - 220.0).max(0.0) * 0.5);
                    self.transition_bus(ui);
                });
                ui.add_space(8.0);
                ui.vertical(|ui| self.monitor(ui, size, MonitorKind::Program, canvas));
            });
        } else {
            let size = fit_aspect(vec2(avail.x.max(120.0), avail.y.max(80.0)), canvas);
            let pad = ((ui.available_width() - size.x) * 0.5).max(0.0);
            ui.horizontal_top(|ui| {
                ui.add_space(pad);
                ui.vertical(|ui| self.monitor(ui, size, MonitorKind::Program, canvas));
            });
        }
    }

    fn scene_name(&self, id: Option<&str>) -> String {
        id.and_then(|id| self.project.scenes.iter().find(|s| s.id == id))
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "No scene".into())
    }

    /// Draws one monitor with its tally header. The editable monitor (Program in Normal
    /// Mode, Preview in Studio Mode) carries the transform gizmo.
    fn monitor(&mut self, ui: &mut Ui, size: egui::Vec2, kind: MonitorKind, canvas: egui::Vec2) {
        let live = self.is_streaming || self.is_recording;
        let (label, scene_id, tex, tally) = match kind {
            MonitorKind::Preview => (
                "PREVIEW",
                self.project.preview_scene_id.clone(),
                self.preview_texture_id,
                GREEN_OK,
            ),
            MonitorKind::Program => (
                "PROGRAM",
                self.project.active_scene_id.clone(),
                self.program_texture_id,
                if live { RED_LIVE } else { SURFACE_3 },
            ),
        };
        let editable = match kind {
            MonitorKind::Preview => true,
            MonitorKind::Program => !self.studio_mode,
        };
        let scene_name = self.scene_name(scene_id.as_deref());

        // Header: tally pill, scene name, on-air marker.
        ui.allocate_ui_with_layout(
            vec2(size.x, 26.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                crate::theme::badge(ui, label, TEXT, tally);
                ui.label(
                    egui::RichText::new(&scene_name)
                        .font(crate::theme::strong(13.0))
                        .color(TEXT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if matches!(kind, MonitorKind::Program) && live {
                        ui.label(
                            egui::RichText::new(if self.is_streaming { "ON AIR" } else { "REC" })
                                .font(crate::theme::strong(11.5))
                                .color(RED_LIVE),
                        );
                    } else {
                        ui.label(
                            egui::RichText::new(format!("{}×{}", canvas.x, canvas.y))
                                .size(11.0)
                                .color(TEXT_FAINT),
                        );
                    }
                });
            },
        );
        ui.add_space(6.0);

        let (rect, _resp) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(4), crate::theme::MONITOR_BG);
        match tex {
            Some(tex_id) => {
                ui.painter().image(
                    tex_id,
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    crate::theme::TINT_NONE,
                );
            }
            None => {
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    &scene_name,
                    FontId::proportional(16.0),
                    TEXT_MUTED,
                );
            }
        }
        if editable {
            let canvas_response = self.monitor_gizmo(ui, rect, canvas);
            self.render_canvas_context_menu(&canvas_response);
        }
        let border = if matches!(kind, MonitorKind::Program) && live {
            Stroke::new(2.0_f32, RED_LIVE)
        } else if matches!(kind, MonitorKind::Preview) {
            Stroke::new(1.5_f32, crate::theme::with_alpha(GREEN_OK, 160))
        } else {
            Stroke::new(1.0_f32, crate::theme::BORDER_STRONG)
        };
        ui.painter()
            .rect_stroke(rect, CornerRadius::same(4), border, StrokeKind::Outside);
    }

    /// Transform gizmo over the editable monitor; returns the canvas response.
    fn monitor_gizmo(
        &mut self,
        ui: &mut Ui,
        rect: egui::Rect,
        canvas: egui::Vec2,
    ) -> egui::Response {
        let gizmo_items: Vec<TransformGizmoItem> = self
            .project
            .editable_sources(self.studio_mode)
            .into_iter()
            .filter(|src| {
                !matches!(
                    src.kind,
                    crate::project::SourceKind::AudioInput
                        | crate::project::SourceKind::AudioOutput
                )
            })
            .map(|src| TransformGizmoItem {
                id: src.id.clone(),
                name: src.name.clone(),
                center_x: src.x + src.width * 0.5,
                center_y: src.y + src.height * 0.5,
                width: src.width,
                height: src.height,
                rotation_degrees: src.rotation,
                locked: src.locked,
                visible: src.visible,
            })
            .collect();
        let selected_ids: Vec<String> = self.selected_source_id.iter().cloned().collect();
        let zoom = rect.width() / canvas.x;
        let (canvas_response, events) = self.live_gizmo_state.draw_and_interact_with_response(
            ui,
            rect,
            canvas,
            egui::Vec2::ZERO,
            zoom,
            &gizmo_items,
            &selected_ids,
        );

        for event in events {
            match event {
                TransformGizmoEvent::SelectOnly(id) => *self.selected_source_id = Some(id),
                TransformGizmoEvent::ToggleSelect(id) => {
                    if self.selected_source_id.as_deref() == Some(&id) {
                        *self.selected_source_id = None;
                    } else {
                        *self.selected_source_id = Some(id);
                    }
                }
                TransformGizmoEvent::SelectMultiple(ids) => {
                    if let Some(first) = ids.first() {
                        *self.selected_source_id = Some(first.clone());
                    }
                }
                TransformGizmoEvent::DeselectAll => *self.selected_source_id = None,
                TransformGizmoEvent::DragStarted => *self.trigger_snapshot_undo = true,
                TransformGizmoEvent::Transformed {
                    id,
                    center_x,
                    center_y,
                    width,
                    height,
                    rotation_degrees,
                } => {
                    if let Some(sources) = self.project.editable_sources_mut(self.studio_mode) {
                        if let Some(src) = sources.iter_mut().find(|s| s.id == id) {
                            src.x = center_x - width * 0.5;
                            src.y = center_y - height * 0.5;
                            src.width = width;
                            src.height = height;
                            src.rotation = rotation_degrees;
                            *self.trigger_transform_source = Some((
                                src.id.clone(),
                                src.x,
                                src.y,
                                src.width,
                                src.height,
                                src.rotation,
                            ));
                        }
                    }
                }
            }
        }
        canvas_response
    }

    /// CUT / AUTO buttons and the T-bar between the Studio Mode monitors.
    fn transition_bus(&mut self, ui: &mut Ui) {
        let registry = &self.project.settings.hotkeys.registry;
        let with_key = |base: &str, action| {
            let acc = registry.accelerator_text(action);
            if acc.is_empty() {
                base.to_string()
            } else {
                format!("{base}  [{acc}]")
            }
        };
        let cut_tip = with_key(
            "Cut: put Preview on air instantly",
            crate::hotkey_registry::ActionId::Cut,
        );
        let auto_tip = with_key(
            "Auto: run the transition to Preview",
            crate::hotkey_registry::ActionId::AutoTransition,
        );
        ui.vertical_centered(|ui| {
            if Button::new("CUT")
                .secondary()
                .width(84.0)
                .height(36.0)
                .tooltip(cut_tip)
                .show(ui)
                .clicked()
            {
                *self.trigger_cut = true;
            }
            ui.add_space(6.0);
            if Button::new("AUTO")
                .primary()
                .width(84.0)
                .height(36.0)
                .tooltip(auto_tip)
                .show(ui)
                .clicked()
            {
                *self.trigger_auto = true;
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!(
                    "{} · {} ms",
                    self.active_transition_kind, self.transition_duration_ms
                ))
                .size(10.5)
                .color(TEXT_FAINT),
            );
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("T-BAR")
                    .font(crate::theme::strong(10.0))
                    .color(TEXT_FAINT),
            );
            let slider = egui::Slider::new(self.t_bar_progress, 0.0..=1.0)
                .vertical()
                .show_value(false);
            let resp = ui.add_sized(vec2(36.0, 110.0), slider);
            if resp.drag_stopped() {
                if *self.t_bar_progress >= 0.95 {
                    *self.trigger_cut = true;
                }
                // Releasing early cancels the manual transition.
                *self.t_bar_progress = 0.0;
            }
        });
    }

    /// Renders all OBS-parity context menu items for a specific source.
    pub fn render_source_context_menu_items(
        &mut self,
        ui: &mut egui::Ui,
        sel_id: &str,
        canvas_w: f32,
        canvas_h: f32,
    ) {
        let sources = self.project.editable_sources(self.studio_mode);
        let src_idx_opt = sources.iter().position(|s| s.id == sel_id);
        let src_def_opt = src_idx_opt.and_then(|i| sources.get(i).cloned());
        let src_name = src_def_opt
            .as_ref()
            .map(|s| s.name.clone())
            .unwrap_or_else(|| sel_id.to_string());
        let is_locked = src_def_opt.as_ref().map(|s| s.locked).unwrap_or(false);
        let sc_id_opt = self.project.editable_scene_id(self.studio_mode);
        let num_sources = sources.len();

        ui.label(egui::RichText::new(&src_name).strong());
        ui.separator();

        // 1. Add Source
        if ui.button("+ Add Source...").clicked() {
            *self.trigger_open_add_source = true;
            ui.close_menu();
        }

        // 2. Studio Mode: Enable / Lock Preview
        if self.studio_mode {
            ui.checkbox(self.preview_locked, "Lock Preview");
        }

        // 3. Preview Scaling Submenu
        ui.menu_button("Preview Scaling", |ui| {
            if ui
                .selectable_value(
                    self.preview_scaling_mode,
                    crate::project::PreviewScalingMode::ScaleToWindow,
                    "Scale to Window (Fit)",
                )
                .clicked()
            {
                ui.close_menu();
            }
            if ui
                .selectable_value(
                    self.preview_scaling_mode,
                    crate::project::PreviewScalingMode::Canvas1To1,
                    "Canvas (1:1)",
                )
                .clicked()
            {
                ui.close_menu();
            }
            if ui
                .selectable_value(
                    self.preview_scaling_mode,
                    crate::project::PreviewScalingMode::Output1To1,
                    "Output (1:1)",
                )
                .clicked()
            {
                ui.close_menu();
            }
        });

        // 4. Projector
        ui.menu_button("Projector", |ui| {
            if ui.button("Open Windowed Projector (Source)").clicked() {
                ui.close_menu();
            }
            if ui.button("Open Fullscreen Projector (Source)").clicked() {
                ui.close_menu();
            }
        });

        // 5. Screenshot
        if ui.button("Save Source Screenshot (PNG)...").clicked() {
            *self.trigger_save_screenshot = Some((Some(sel_id.to_string()), false));
            ui.close_menu();
        }

        ui.separator();

        // 6. Scale Filtering Submenu
        ui.menu_button("Scale Filtering", |ui| {
            let cur_filter = src_def_opt
                .as_ref()
                .map(|s| s.scale_filter)
                .unwrap_or_default();
            for &(filter, label) in &[
                (
                    crate::project::ScaleFilter::Point,
                    "Point (Nearest Neighbor)",
                ),
                (crate::project::ScaleFilter::Bilinear, "Bilinear"),
                (crate::project::ScaleFilter::Bicubic, "Bicubic"),
                (crate::project::ScaleFilter::Lanczos, "Lanczos"),
            ] {
                let is_cur = cur_filter == filter;
                if ui.selectable_label(is_cur, label).clicked() {
                    *self.trigger_snapshot_undo = true;
                    if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                        if let Some(s) = srcs.iter_mut().find(|s| s.id == sel_id) {
                            s.scale_filter = filter;
                        }
                    }
                    ui.close_menu();
                }
            }
        });

        // 7. Blending Mode Submenu
        ui.menu_button("Blending Mode", |ui| {
            let cur_mode = src_def_opt
                .as_ref()
                .map(|s| s.blend_mode)
                .unwrap_or_default();
            for &(mode, label) in &[
                (zeno_engine::BlendMode::Normal, "Normal"),
                (zeno_engine::BlendMode::Add, "Add"),
                (zeno_engine::BlendMode::Subtract, "Subtract"),
                (zeno_engine::BlendMode::Multiply, "Multiply"),
                (zeno_engine::BlendMode::Screen, "Screen"),
                (zeno_engine::BlendMode::Overlay, "Overlay"),
                (zeno_engine::BlendMode::Darken, "Darken"),
                (zeno_engine::BlendMode::Lighten, "Lighten"),
                (zeno_engine::BlendMode::ColorDodge, "Color Dodge"),
                (zeno_engine::BlendMode::ColorBurn, "Color Burn"),
                (zeno_engine::BlendMode::Difference, "Difference"),
            ] {
                let is_cur = cur_mode == mode;
                if ui.selectable_label(is_cur, label).clicked() {
                    *self.trigger_snapshot_undo = true;
                    if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                        if let Some(s) = srcs.iter_mut().find(|s| s.id == sel_id) {
                            s.blend_mode = mode;
                        }
                    }
                    *self.trigger_change_blend_mode = Some((sel_id.to_string(), mode));
                    ui.close_menu();
                }
            }
        });

        // 8. Blending Method Submenu
        ui.menu_button("Blending Method", |ui| {
            let cur_method = src_def_opt
                .as_ref()
                .map(|s| s.blend_method)
                .unwrap_or_default();
            for &(method, label) in &[
                (crate::project::BlendingMethod::Linear, "Default"),
                (crate::project::BlendingMethod::SrgbOff, "SRGB Off (Linear)"),
            ] {
                let is_cur = cur_method == method;
                if ui.selectable_label(is_cur, label).clicked() {
                    *self.trigger_snapshot_undo = true;
                    if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                        if let Some(s) = srcs.iter_mut().find(|s| s.id == sel_id) {
                            s.blend_method = method;
                        }
                    }
                    *self.trigger_change_blend_method = Some((sel_id.to_string(), method));
                    ui.close_menu();
                }
            }
        });

        // 9. Show / Hide Transitions
        ui.menu_button("Show Transition", |ui| {
            let cur_tr = src_def_opt.as_ref().and_then(|s| s.show_transition.clone());
            for &(val, label) in &[
                (None, "None"),
                (Some("Cut"), "Cut"),
                (Some("Fade"), "Fade"),
                (Some("Slide"), "Slide"),
            ] {
                let is_cur = cur_tr.as_deref() == val;
                if ui.selectable_label(is_cur, label).clicked() {
                    *self.trigger_snapshot_undo = true;
                    if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                        if let Some(s) = srcs.iter_mut().find(|s| s.id == sel_id) {
                            s.show_transition = val.map(String::from);
                        }
                    }
                    ui.close_menu();
                }
            }
        });
        ui.menu_button("Hide Transition", |ui| {
            let cur_tr = src_def_opt.as_ref().and_then(|s| s.hide_transition.clone());
            for &(val, label) in &[
                (None, "None"),
                (Some("Cut"), "Cut"),
                (Some("Fade"), "Fade"),
                (Some("Slide"), "Slide"),
            ] {
                let is_cur = cur_tr.as_deref() == val;
                if ui.selectable_label(is_cur, label).clicked() {
                    *self.trigger_snapshot_undo = true;
                    if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                        if let Some(s) = srcs.iter_mut().find(|s| s.id == sel_id) {
                            s.hide_transition = val.map(String::from);
                        }
                    }
                    ui.close_menu();
                }
            }
        });

        ui.separator();

        // 10. Resize output (source size)
        if ui.button("Resize output (source size)").clicked() {
            *self.trigger_resize_output_to_source = Some(sel_id.to_string());
            ui.close_menu();
        }

        ui.separator();

        // 11. Order Submenu
        let can_front = src_idx_opt.is_some_and(|i| i + 1 < num_sources);
        let can_back = src_idx_opt.is_some_and(|i| i > 0);
        ui.menu_button("Order", |ui| {
            if ui
                .add_enabled(can_front, egui::Button::new("Move to Top\tCtrl+Shift+]"))
                .clicked()
            {
                if let (Some(idx), Some(sc_id)) = (src_idx_opt, sc_id_opt.clone()) {
                    if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                        *self.trigger_snapshot_undo = true;
                        if idx < srcs.len() {
                            let s = srcs.remove(idx);
                            srcs.push(s);
                            *self.trigger_sync_source_order = Some(sc_id);
                        }
                    }
                }
                ui.close_menu();
            }
            if ui
                .add_enabled(can_front, egui::Button::new("Move Up\tCtrl+]"))
                .clicked()
            {
                if let (Some(idx), Some(sc_id)) = (src_idx_opt, sc_id_opt.clone()) {
                    if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                        *self.trigger_snapshot_undo = true;
                        if idx + 1 < srcs.len() {
                            srcs.swap(idx, idx + 1);
                            *self.trigger_sync_source_order = Some(sc_id);
                        }
                    }
                }
                ui.close_menu();
            }
            if ui
                .add_enabled(can_back, egui::Button::new("Move Down\tCtrl+["))
                .clicked()
            {
                if let (Some(idx), Some(sc_id)) = (src_idx_opt, sc_id_opt.clone()) {
                    if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                        *self.trigger_snapshot_undo = true;
                        if idx > 0 && idx < srcs.len() {
                            srcs.swap(idx, idx - 1);
                            *self.trigger_sync_source_order = Some(sc_id);
                        }
                    }
                }
                ui.close_menu();
            }
            if ui
                .add_enabled(can_back, egui::Button::new("Move to Bottom\tCtrl+Shift+["))
                .clicked()
            {
                if let (Some(idx), Some(sc_id)) = (src_idx_opt, sc_id_opt.clone()) {
                    if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                        *self.trigger_snapshot_undo = true;
                        if idx < srcs.len() {
                            let s = srcs.remove(idx);
                            srcs.insert(0, s);
                            *self.trigger_sync_source_order = Some(sc_id);
                        }
                    }
                }
                ui.close_menu();
            }
        });

        // 12. Transform Submenu
        ui.menu_button("Transform", |ui| {
            if ui.button("Reset Transform\tCtrl+R").clicked() {
                *self.trigger_snapshot_undo = true;
                if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                    if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                        s.x = 0.0;
                        s.y = 0.0;
                        s.rotation = 0.0;
                        *self.trigger_transform_source =
                            Some((s.id.clone(), s.x, s.y, s.width, s.height, s.rotation));
                    }
                }
                ui.close_menu();
            }
            if ui.button("Rotate 90° CW").clicked() {
                *self.trigger_snapshot_undo = true;
                if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                    if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                        s.rotation = (s.rotation + 90.0) % 360.0;
                        *self.trigger_transform_source =
                            Some((s.id.clone(), s.x, s.y, s.width, s.height, s.rotation));
                    }
                }
                ui.close_menu();
            }
            if ui.button("Rotate 90° CCW").clicked() {
                *self.trigger_snapshot_undo = true;
                if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                    if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                        s.rotation = (s.rotation - 90.0 + 360.0) % 360.0;
                        *self.trigger_transform_source =
                            Some((s.id.clone(), s.x, s.y, s.width, s.height, s.rotation));
                    }
                }
                ui.close_menu();
            }
            if ui.button("Rotate 180°").clicked() {
                *self.trigger_snapshot_undo = true;
                if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                    if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                        s.rotation = (s.rotation + 180.0) % 360.0;
                        *self.trigger_transform_source =
                            Some((s.id.clone(), s.x, s.y, s.width, s.height, s.rotation));
                    }
                }
                ui.close_menu();
            }
            if ui.button("Flip Horizontal").clicked() {
                *self.trigger_snapshot_undo = true;
                if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                    if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                        s.rotation = (360.0 - s.rotation) % 360.0;
                        *self.trigger_transform_source =
                            Some((s.id.clone(), s.x, s.y, s.width, s.height, s.rotation));
                    }
                }
                ui.close_menu();
            }
            if ui.button("Flip Vertical").clicked() {
                *self.trigger_snapshot_undo = true;
                if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                    if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                        s.rotation = (180.0 - s.rotation + 360.0) % 360.0;
                        *self.trigger_transform_source =
                            Some((s.id.clone(), s.x, s.y, s.width, s.height, s.rotation));
                    }
                }
                ui.close_menu();
            }
            if ui.button("Fit to Screen\tCtrl+F").clicked() {
                *self.trigger_snapshot_undo = true;
                if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                    if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                        let aspect = if s.height > 0.0 {
                            s.width / s.height
                        } else {
                            16.0 / 9.0
                        };
                        if canvas_w / aspect <= canvas_h {
                            s.width = canvas_w;
                            s.height = canvas_w / aspect;
                        } else {
                            s.height = canvas_h;
                            s.width = canvas_h * aspect;
                        }
                        s.x = (canvas_w - s.width) * 0.5;
                        s.y = (canvas_h - s.height) * 0.5;
                        s.rotation = 0.0;
                        *self.trigger_transform_source =
                            Some((s.id.clone(), s.x, s.y, s.width, s.height, s.rotation));
                    }
                }
                ui.close_menu();
            }
            if ui.button("Stretch to Screen").clicked() {
                *self.trigger_snapshot_undo = true;
                if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                    if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                        s.x = 0.0;
                        s.y = 0.0;
                        s.width = canvas_w;
                        s.height = canvas_h;
                        s.rotation = 0.0;
                        *self.trigger_transform_source =
                            Some((s.id.clone(), s.x, s.y, s.width, s.height, s.rotation));
                    }
                }
                ui.close_menu();
            }
            if ui.button("Center to Screen\tCtrl+D").clicked() {
                *self.trigger_snapshot_undo = true;
                if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                    if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                        s.x = (canvas_w - s.width) * 0.5;
                        s.y = (canvas_h - s.height) * 0.5;
                        *self.trigger_transform_source =
                            Some((s.id.clone(), s.x, s.y, s.width, s.height, s.rotation));
                    }
                }
                ui.close_menu();
            }
            if ui.button("Center Horizontally").clicked() {
                *self.trigger_snapshot_undo = true;
                if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                    if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                        s.x = (canvas_w - s.width) * 0.5;
                        *self.trigger_transform_source =
                            Some((s.id.clone(), s.x, s.y, s.width, s.height, s.rotation));
                    }
                }
                ui.close_menu();
            }
            if ui.button("Center Vertically").clicked() {
                *self.trigger_snapshot_undo = true;
                if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                    if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                        s.y = (canvas_h - s.height) * 0.5;
                        *self.trigger_transform_source =
                            Some((s.id.clone(), s.x, s.y, s.width, s.height, s.rotation));
                    }
                }
                ui.close_menu();
            }
        });

        // 13. Group Selected Items
        if ui.button("Group Selected Items\tCtrl+G").clicked() {
            *self.trigger_snapshot_undo = true;
            if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                if let Some(s) = srcs.iter_mut().find(|s| s.id == *sel_id) {
                    s.name = format!("[Group] {}", s.name);
                }
            }
            ui.close_menu();
        }

        ui.separator();

        // 14. Copy / Paste (Reference) / Paste (Duplicate)
        if ui.button("Copy\tCtrl+C").clicked() {
            if let Some(ref s) = src_def_opt {
                *self.clipboard_source = Some(s.clone());
            }
            ui.close_menu();
        }
        let can_paste = self.clipboard_source.is_some();
        if ui
            .add_enabled(
                can_paste,
                egui::Button::new("Paste (Reference)\tCtrl+Shift+V"),
            )
            .clicked()
        {
            *self.trigger_paste_reference = true;
            ui.close_menu();
        }
        if ui
            .add_enabled(can_paste, egui::Button::new("Paste (Duplicate)\tCtrl+V"))
            .clicked()
        {
            *self.trigger_paste_duplicate = true;
            ui.close_menu();
        }

        if ui.button("Copy Filters").clicked() {
            *self.trigger_copy_filters = Some(sel_id.to_string());
            ui.close_menu();
        }
        if ui
            .add_enabled(
                self.has_clipboard_filters,
                egui::Button::new("Paste Filters"),
            )
            .clicked()
        {
            *self.trigger_paste_filters = Some(sel_id.to_string());
            ui.close_menu();
        }

        ui.separator();

        // 15. Toggle Visibility & Lock
        let vis_text = if src_def_opt.as_ref().map(|s| s.visible).unwrap_or(true) {
            "Hide Source"
        } else {
            "Show Source"
        };
        if ui.button(vis_text).clicked() {
            *self.trigger_toggle_source_visibility = Some(sel_id.to_string());
            ui.close_menu();
        }
        let lock_text = if is_locked {
            "Unlock Source"
        } else {
            "Lock Source"
        };
        if ui.button(lock_text).clicked() {
            *self.trigger_toggle_source_lock = Some(sel_id.to_string());
            ui.close_menu();
        }

        // 16. Rename
        if ui.button("Rename...").clicked() {
            *self.rename_scene_id = Some(sel_id.to_string());
            *self.rename_scene_buffer = src_name.clone();
            ui.close_menu();
        }

        // 17. Remove Source (respects lock safety block)
        let del_btn = if is_locked {
            egui::Button::new("Remove Source (Locked)")
        } else {
            egui::Button::new("Remove Source\tDelete")
        };
        if ui.add(del_btn).clicked() {
            if is_locked {
                *self.source_warning_message =
                    Some(("Unlock to delete".to_string(), std::time::Instant::now()));
            } else {
                *self.trigger_remove_source = Some(sel_id.to_string());
            }
            ui.close_menu();
        }

        ui.separator();

        // 18. Filters & Properties
        if ui.button("Filters...").clicked() {
            *self.trigger_open_filters = Some(sel_id.to_string());
            ui.close_menu();
        }
        if ui.button("Properties...").clicked() {
            *self.trigger_open_edit_source = Some(sel_id.to_string());
            ui.close_menu();
        }

        ui.separator();
        ui.label(egui::RichText::new("Source Hotkeys (OBS Parity)").strong());
        let src_hk = self
            .project
            .settings
            .hotkeys
            .registry
            .source_hotkeys
            .get(sel_id)
            .cloned()
            .unwrap_or_default();

        // Mute/Unmute
        let mute_str = src_hk.mute.unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label("Mute/Unmute:");
            let btn_text = if mute_str.is_empty() {
                egui::RichText::new("None").color(TEXT_MUTED)
            } else {
                egui::RichText::new(&mute_str).strong()
            };
            if ui.button(btn_text).clicked() {
                *self.rebinding_target = Some(crate::hotkey_registry::RebindTarget::SourceMute(
                    sel_id.to_string(),
                ));
                ui.close_menu();
            }
            if !mute_str.is_empty()
                && IconButton::new(IconKind::X)
                    .ghost(true)
                    .size(vec2(18.0, 18.0))
                    .tooltip("Clear shortcut")
                    .show(ui)
                    .clicked()
            {
                self.project
                    .settings
                    .hotkeys
                    .registry
                    .source_hotkeys
                    .entry(sel_id.to_string())
                    .or_default()
                    .mute = None;
            }
        });

        // Push-to-mute
        let ptm_str = src_hk.push_to_mute.unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label("Push-to-Mute:");
            let btn_text = if ptm_str.is_empty() {
                egui::RichText::new("None").color(TEXT_MUTED)
            } else {
                egui::RichText::new(&ptm_str).strong()
            };
            if ui.button(btn_text).clicked() {
                *self.rebinding_target = Some(
                    crate::hotkey_registry::RebindTarget::SourcePushToMute(sel_id.to_string()),
                );
                ui.close_menu();
            }
            if !ptm_str.is_empty()
                && IconButton::new(IconKind::X)
                    .ghost(true)
                    .size(vec2(18.0, 18.0))
                    .tooltip("Clear shortcut")
                    .show(ui)
                    .clicked()
            {
                self.project
                    .settings
                    .hotkeys
                    .registry
                    .source_hotkeys
                    .entry(sel_id.to_string())
                    .or_default()
                    .push_to_mute = None;
            }
        });

        // Push-to-talk
        let ptt_str = src_hk.push_to_talk.unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label("Push-to-Talk:");
            let btn_text = if ptt_str.is_empty() {
                egui::RichText::new("None").color(TEXT_MUTED)
            } else {
                egui::RichText::new(&ptt_str).strong()
            };
            if ui.button(btn_text).clicked() {
                *self.rebinding_target = Some(
                    crate::hotkey_registry::RebindTarget::SourcePushToTalk(sel_id.to_string()),
                );
                ui.close_menu();
            }
            if !ptt_str.is_empty()
                && IconButton::new(IconKind::X)
                    .ghost(true)
                    .size(vec2(18.0, 18.0))
                    .tooltip("Clear shortcut")
                    .show(ui)
                    .clicked()
            {
                self.project
                    .settings
                    .hotkeys
                    .registry
                    .source_hotkeys
                    .entry(sel_id.to_string())
                    .or_default()
                    .push_to_talk = None;
            }
        });

        // Show/Hide
        let sh_str = src_hk.show_hide.unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label("Show/Hide Toggle:");
            let btn_text = if sh_str.is_empty() {
                egui::RichText::new("None").color(TEXT_MUTED)
            } else {
                egui::RichText::new(&sh_str).strong()
            };
            if ui.button(btn_text).clicked() {
                *self.rebinding_target = Some(
                    crate::hotkey_registry::RebindTarget::SourceShowHide(sel_id.to_string()),
                );
                ui.close_menu();
            }
            if !sh_str.is_empty()
                && IconButton::new(IconKind::X)
                    .ghost(true)
                    .size(vec2(18.0, 18.0))
                    .tooltip("Clear shortcut")
                    .show(ui)
                    .clicked()
            {
                self.project
                    .settings
                    .hotkeys
                    .registry
                    .source_hotkeys
                    .entry(sel_id.to_string())
                    .or_default()
                    .show_hide = None;
            }
        });
    }

    /// Renders context menu on empty canvas or empty list space.
    pub fn render_empty_context_menu_items(&mut self, ui: &mut egui::Ui) {
        ui.label(egui::RichText::new("Canvas").strong());
        ui.separator();

        if ui.button("+ Add Source...").clicked() {
            *self.trigger_open_add_source = true;
            ui.close_menu();
        }

        let can_paste = self.clipboard_source.is_some();
        if ui
            .add_enabled(
                can_paste,
                egui::Button::new("Paste (Reference)\tCtrl+Shift+V"),
            )
            .clicked()
        {
            *self.trigger_paste_reference = true;
            ui.close_menu();
        }
        if ui
            .add_enabled(can_paste, egui::Button::new("Paste (Duplicate)\tCtrl+V"))
            .clicked()
        {
            *self.trigger_paste_duplicate = true;
            ui.close_menu();
        }

        if self.studio_mode {
            ui.separator();
            ui.checkbox(self.preview_locked, "Lock Preview");
        }

        ui.menu_button("Preview Scaling", |ui| {
            if ui
                .selectable_value(
                    self.preview_scaling_mode,
                    crate::project::PreviewScalingMode::ScaleToWindow,
                    "Scale to Window (Fit)",
                )
                .clicked()
            {
                ui.close_menu();
            }
            if ui
                .selectable_value(
                    self.preview_scaling_mode,
                    crate::project::PreviewScalingMode::Canvas1To1,
                    "Canvas (1:1)",
                )
                .clicked()
            {
                ui.close_menu();
            }
            if ui
                .selectable_value(
                    self.preview_scaling_mode,
                    crate::project::PreviewScalingMode::Output1To1,
                    "Output (1:1)",
                )
                .clicked()
            {
                ui.close_menu();
            }
        });

        ui.menu_button("Projector", |ui| {
            if ui.button("Open Windowed Projector (Preview)").clicked() {
                ui.close_menu();
            }
            if ui.button("Open Fullscreen Projector (Preview)").clicked() {
                ui.close_menu();
            }
        });

        if ui.button("Save Preview Screenshot (PNG)...").clicked() {
            *self.trigger_save_screenshot = Some((None, true));
            ui.close_menu();
        }

        ui.separator();

        if ui
            .add(egui::Button::new("Deselect All").shortcut_text("Escape"))
            .clicked()
        {
            *self.selected_source_id = None;
            ui.close_menu();
        }
    }

    /// Renders the on-canvas right-click context menu for sources and canvas area.
    fn render_canvas_context_menu(&mut self, canvas_response: &egui::Response) {
        let canvas_w = (self.project.settings.video.base_width as f32).max(1.0);
        let canvas_h = (self.project.settings.video.base_height as f32).max(1.0);

        canvas_response.context_menu(|ui| {
            if let Some(ref sel_id) = *self.selected_source_id {
                let sel = sel_id.clone();
                self.render_source_context_menu_items(ui, &sel, canvas_w, canvas_h);
            } else {
                self.render_empty_context_menu_items(ui);
            }
        });
    }

    /// Renders Scenes list with Add, Duplicate, Remove, and Switch operations.
    fn ui_scenes(&mut self, ui: &mut Ui) {
        if !self.studio_mode {
            if self.selected_scene_id.as_ref() != self.project.active_scene_id.as_ref()
                && self.project.active_scene_id.is_some()
            {
                *self.selected_scene_id = self.project.active_scene_id.clone();
                self.project.preview_scene_id = self.project.active_scene_id.clone();
            }
        } else {
            // Ensure selected_scene_id always tracks project.preview_scene_id in Studio mode
            if self.selected_scene_id.as_ref() != self.project.preview_scene_id.as_ref() {
                if self.project.preview_scene_id.is_some() {
                    *self.selected_scene_id = self.project.preview_scene_id.clone();
                } else if self.selected_scene_id.is_some() {
                    self.project.preview_scene_id = self.selected_scene_id.clone();
                }
            }
        }

        ui.horizontal(|ui| {
            if icon_button(ui, IconKind::Plus, "Add Scene").clicked() {
                *self.trigger_add_scene = true;
            }

            let can_remove = self.project.scenes.len() > 1 && self.selected_scene_id.is_some();
            if icon_button_enabled(ui, can_remove, IconKind::Trash, "Remove Scene").clicked() {
                if let Some(ref sel) = *self.selected_scene_id {
                    *self.trigger_remove_scene = Some(sel.clone());
                }
            }

            let has_sel = self.selected_scene_id.is_some();
            if icon_button_enabled(ui, has_sel, IconKind::Pencil, "Rename Scene").clicked() {
                if let Some(ref sel) = *self.selected_scene_id {
                    if let Some(sc) = self.project.scenes.iter().find(|s| &s.id == sel) {
                        *self.rename_scene_id = Some(sel.clone());
                        *self.rename_scene_buffer = sc.name.clone();
                    }
                }
            }

            let sel_idx = self
                .selected_scene_id
                .as_ref()
                .and_then(|sel| self.project.scenes.iter().position(|s| &s.id == sel));
            let can_up = sel_idx.is_some_and(|i| i > 0);
            let can_down = sel_idx.is_some_and(|i| i + 1 < self.project.scenes.len());

            if icon_button_enabled(ui, can_up, IconKind::ChevronUp, "Move Scene Up").clicked() {
                if let Some(ref sel) = *self.selected_scene_id {
                    *self.trigger_move_scene_up = Some(sel.clone());
                }
            }
            if icon_button_enabled(ui, can_down, IconKind::ChevronDown, "Move Scene Down").clicked()
            {
                if let Some(ref sel) = *self.selected_scene_id {
                    *self.trigger_move_scene_down = Some(sel.clone());
                }
            }
        });

        if let Some(sel_rename_id) = self.rename_scene_id.clone() {
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(self.rename_scene_buffer)
                        .hint_text("Scene name")
                        .desired_width(ui.available_width() - 70.0),
                );
                if !edit.has_focus() && !edit.lost_focus() {
                    edit.request_focus();
                }
                let name = self.rename_scene_buffer.trim().to_string();
                let commit = (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    || ui
                        .add_enabled(!name.is_empty(), egui::Button::new("Save"))
                        .clicked();
                if commit && !name.is_empty() {
                    *self.trigger_rename_scene = Some((sel_rename_id.clone(), name));
                    *self.rename_scene_id = None;
                } else if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    *self.rename_scene_id = None;
                }
            });
        }

        ui.separator();

        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut scene_clicked: Option<(String, Vec<crate::project::SourceDefinition>)> = None;
            let mut scene_double_clicked: Option<String> = None;
            let mut clear_scene_switch_to: Option<String> = None;
            let mut clear_scene_switch_back: Option<String> = None;

            if self.project.scenes.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(24.0);
                    ui.colored_label(TEXT_MUTED, "No scenes yet. Click + to add one.");
                });
            } else {
                for scene in &self.project.scenes {
                    let is_selected = self.selected_scene_id.as_deref() == Some(&scene.id);
                    let is_active = self.project.active_scene_id.as_deref() == Some(&scene.id);
                    let is_preview = self.project.preview_scene_id.as_deref() == Some(&scene.id);

                    let index = self
                        .project
                        .scenes
                        .iter()
                        .position(|s| s.id == scene.id)
                        .unwrap_or(0);
                    let row_w = ui.available_width();
                    let (row_rect, response) = ui.allocate_exact_size(
                        egui::vec2(row_w, ROW_HEIGHT_LIST + 2.0),
                        Sense::click(),
                    );
                    let painter = ui.painter();
                    let bg = if is_selected {
                        crate::theme::ACCENT_SOFT
                    } else if response.hovered() {
                        SURFACE_2
                    } else {
                        TRANSPARENT
                    };
                    if bg != TRANSPARENT {
                        painter.rect_filled(row_rect, CornerRadius::same(CORNER_RADIUS as u8), bg);
                    }
                    let tally = if is_active {
                        Some(RED_LIVE)
                    } else if self.studio_mode && is_preview {
                        Some(GREEN_OK)
                    } else {
                        None
                    };
                    if let Some(c) = tally {
                        painter.rect_filled(
                            egui::Rect::from_min_size(
                                row_rect.min + vec2(0.0, 6.0),
                                vec2(3.0, row_rect.height() - 12.0),
                            ),
                            CornerRadius::same(2),
                            c,
                        );
                    }
                    painter.text(
                        egui::pos2(row_rect.min.x + 12.0, row_rect.center().y),
                        Align2::LEFT_CENTER,
                        format!("{}", index + 1),
                        crate::theme::strong(11.0),
                        TEXT_FAINT,
                    );
                    let name_max = row_rect.width() - 90.0;
                    let galley = painter.layout(
                        scene.name.clone(),
                        egui::TextStyle::Body.resolve(ui.style()),
                        TEXT,
                        name_max.max(40.0),
                    );
                    let name_galley = if galley.rows.len() > 1 {
                        painter.layout_no_wrap(
                            format!("{}…", scene.name.chars().take(18).collect::<String>()),
                            egui::TextStyle::Body.resolve(ui.style()),
                            TEXT,
                        )
                    } else {
                        galley
                    };
                    painter.galley(
                        egui::pos2(
                            row_rect.min.x + 30.0,
                            row_rect.center().y - name_galley.size().y / 2.0,
                        ),
                        name_galley,
                        TEXT,
                    );
                    let (tag, tag_color) = if is_active {
                        (Some("LIVE"), RED_LIVE)
                    } else if self.studio_mode && is_preview {
                        (Some("PVW"), GREEN_OK)
                    } else {
                        (None, TEXT_FAINT)
                    };
                    match tag {
                        Some(t) => {
                            let g = painter.layout_no_wrap(
                                t.to_string(),
                                crate::theme::strong(9.5),
                                TEXT,
                            );
                            let r = egui::Rect::from_min_size(
                                egui::pos2(
                                    row_rect.max.x - g.size().x - 20.0,
                                    row_rect.center().y - g.size().y / 2.0 - 3.0,
                                ),
                                g.size() + vec2(12.0, 6.0),
                            );
                            painter.rect_filled(r, CornerRadius::same(8), tag_color);
                            painter.galley(r.min + vec2(6.0, 3.0), g, TEXT);
                        }
                        None => {
                            painter.text(
                                egui::pos2(row_rect.max.x - 12.0, row_rect.center().y),
                                Align2::RIGHT_CENTER,
                                format!("{}", scene.sources.len()),
                                egui::FontId::proportional(11.0),
                                tag_color,
                            );
                        }
                    }
                    if response.clicked() {
                        if self.studio_mode {
                            scene_clicked = Some((scene.id.clone(), scene.sources.clone()));
                        } else {
                            scene_double_clicked = Some(scene.id.clone());
                        }
                    }
                    if response.double_clicked() {
                        scene_double_clicked = Some(scene.id.clone());
                    }

                    let scene_id = scene.id.clone();
                    let scene_name = scene.name.clone();
                    let sc_hk = self
                        .project
                        .settings
                        .hotkeys
                        .registry
                        .scene_hotkeys
                        .get(&scene_id)
                        .cloned()
                        .unwrap_or_default();

                    response.context_menu(|ui| {
                        if ui.button("Switch to Scene").clicked() {
                            scene_double_clicked = Some(scene_id.clone());
                            ui.close_menu();
                        }
                        if ui.button("Rename (F2)").clicked() {
                            *self.rename_scene_id = Some(scene_id.clone());
                            *self.rename_scene_buffer = scene_name.clone();
                            ui.close_menu();
                        }
                        ui.separator();
                        ui.label(egui::RichText::new("Scene Hotkeys (OBS Parity)").strong());

                        // Switch To
                        let switch_to_str = sc_hk.switch_to.unwrap_or_default();
                        ui.horizontal(|ui| {
                            ui.label("Switch To:");
                            let btn_text = if switch_to_str.is_empty() {
                                egui::RichText::new("None").color(TEXT_MUTED)
                            } else {
                                egui::RichText::new(&switch_to_str).color(TEXT)
                            };
                            if ui.button(btn_text).clicked() {
                                *self.rebinding_target =
                                    Some(crate::hotkey_registry::RebindTarget::SceneSwitch(
                                        scene_id.clone(),
                                    ));
                                ui.close_menu();
                            }
                            if !switch_to_str.is_empty()
                                && IconButton::new(IconKind::X)
                                    .ghost(true)
                                    .size(vec2(18.0, 18.0))
                                    .tooltip("Clear shortcut")
                                    .show(ui)
                                    .clicked()
                            {
                                clear_scene_switch_to = Some(scene_id.clone());
                            }
                        });

                        // Switch Back
                        let switch_back_str = sc_hk.switch_back.unwrap_or_default();
                        ui.horizontal(|ui| {
                            ui.label("Switch Back:");
                            let btn_text = if switch_back_str.is_empty() {
                                egui::RichText::new("None").color(TEXT_MUTED)
                            } else {
                                egui::RichText::new(&switch_back_str).color(TEXT)
                            };
                            if ui.button(btn_text).clicked() {
                                *self.rebinding_target =
                                    Some(crate::hotkey_registry::RebindTarget::SceneSwitchBack(
                                        scene_id.clone(),
                                    ));
                                ui.close_menu();
                            }
                            if !switch_back_str.is_empty()
                                && IconButton::new(IconKind::X)
                                    .ghost(true)
                                    .size(vec2(18.0, 18.0))
                                    .tooltip("Clear shortcut")
                                    .show(ui)
                                    .clicked()
                            {
                                clear_scene_switch_back = Some(scene_id.clone());
                            }
                        });
                    });
                }
            }

            if let Some((sc_id, sc_sources)) = scene_clicked {
                self.project.commit_preview_working_sources();
                *self.selected_scene_id = Some(sc_id.clone());
                self.project.preview_scene_id = Some(sc_id.clone());
                self.project.preview_working_sources = Some((sc_id, sc_sources));
            }
            if let Some(sc_id) = scene_double_clicked {
                *self.trigger_switch_scene_direct = Some(sc_id);
            }
            if let Some(sc_id) = clear_scene_switch_to {
                self.project
                    .settings
                    .hotkeys
                    .registry
                    .scene_hotkeys
                    .entry(sc_id)
                    .or_default()
                    .switch_to = None;
            }
            if let Some(sc_id) = clear_scene_switch_back {
                self.project
                    .settings
                    .hotkeys
                    .registry
                    .scene_hotkeys
                    .entry(sc_id)
                    .or_default()
                    .switch_back = None;
            }
        });
    }

    /// Renders Sources list for the currently selected scene.
    fn ui_sources(&mut self, ui: &mut Ui) {
        if self.project.preview_scene_id.is_none() {
            self.project.preview_scene_id = self
                .selected_scene_id
                .clone()
                .or_else(|| self.project.scenes.first().map(|s| s.id.clone()));
        }
        let sc_id_opt = self.project.editable_scene_id(self.studio_mode);
        let Some(sc_id) = sc_id_opt else {
            ui.colored_label(TEXT_MUTED, "Select a scene to manage sources");
            return;
        };

        let sources = self.project.editable_sources(self.studio_mode);
        let num_sources = sources.len();
        let sel_idx = self
            .selected_source_id
            .as_ref()
            .and_then(|id| sources.iter().position(|s| &s.id == id));

        ui.horizontal(|ui| {
            if icon_button(ui, IconKind::Plus, "Add Source").clicked() {
                *self.trigger_open_add_source = true;
            }

            let has_sel = self.selected_source_id.is_some();
            let is_sel_locked = sel_idx.map(|i| sources[i].locked).unwrap_or(false);
            if icon_button_enabled(
                ui,
                has_sel,
                IconKind::Trash,
                if is_sel_locked {
                    "Unlock to delete (Ctrl+Shift+L)"
                } else {
                    "Remove Source (Delete)"
                },
            )
            .clicked()
            {
                if let Some(ref sel_id) = *self.selected_source_id {
                    if is_sel_locked {
                        *self.source_warning_message =
                            Some(("Unlock to delete".to_string(), std::time::Instant::now()));
                    } else {
                        *self.trigger_remove_source = Some(sel_id.clone());
                    }
                }
            }

            if icon_button_enabled(
                ui,
                has_sel,
                IconKind::Sliders,
                "Configure source properties",
            )
            .clicked()
            {
                if let Some(ref sel_id) = *self.selected_source_id {
                    *self.trigger_open_edit_source = Some(sel_id.clone());
                }
            }

            if icon_button_enabled(
                ui,
                has_sel,
                IconKind::Filter,
                "Filters... (Configure Video/Audio filter chain)",
            )
            .clicked()
            {
                if let Some(ref sel_id) = *self.selected_source_id {
                    *self.trigger_open_filters = Some(sel_id.clone());
                }
            }

            ui.separator();

            let can_bring_forward = sel_idx.is_some_and(|i| i + 1 < num_sources);
            let can_send_backward = sel_idx.is_some_and(|i| i > 0);

            if icon_button_enabled(
                ui,
                can_bring_forward,
                IconKind::ChevronUp,
                "Bring Forward (Ctrl+])",
            )
            .clicked()
            {
                if let Some(i) = sel_idx {
                    if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                        if i + 1 < srcs.len() {
                            srcs.swap(i, i + 1);
                            *self.trigger_sync_source_order = Some(sc_id.clone());
                        }
                    }
                }
            }

            if icon_button_enabled(
                ui,
                can_send_backward,
                IconKind::ChevronDown,
                "Send Backward (Ctrl+[)",
            )
            .clicked()
            {
                if let Some(i) = sel_idx {
                    if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                        if i > 0 && i < srcs.len() {
                            srcs.swap(i, i - 1);
                            *self.trigger_sync_source_order = Some(sc_id.clone());
                        }
                    }
                }
            }

            if let Some((msg, time)) = self.source_warning_message.as_ref() {
                if time.elapsed().as_secs_f32() < 3.0 {
                    ui.separator();
                    ui.colored_label(AMBER_WARN, msg);
                }
            }
        });

        ui.separator();

        // Drag & drop file onto Sources panel
        let panel_rect = ui.max_rect();
        if ui.rect_contains_pointer(panel_rect) {
            ui.ctx().input(|i| {
                if let Some(dropped) = i.raw.dropped_files.first() {
                    if let Some(ref path) = dropped.path {
                        *self.trigger_open_add_source_with_path =
                            Some(path.to_string_lossy().to_string());
                    }
                }
            });
        }

        // Keyboard shortcuts for layer reordering
        let (key_front, key_fwd, key_bwd, key_back) = ui.input(|i| {
            let reg = &self.project.settings.hotkeys.registry;
            (
                reg.action_triggered(crate::hotkey_registry::ActionId::BringToFront, i),
                reg.action_triggered(crate::hotkey_registry::ActionId::BringForward, i),
                reg.action_triggered(crate::hotkey_registry::ActionId::SendBackward, i),
                reg.action_triggered(crate::hotkey_registry::ActionId::SendToBack, i),
            )
        });

        if let Some(i) = sel_idx {
            if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                if key_front && i + 1 < srcs.len() {
                    let s = srcs.remove(i);
                    srcs.push(s);
                    *self.trigger_sync_source_order = Some(sc_id.clone());
                } else if key_fwd && i + 1 < srcs.len() {
                    srcs.swap(i, i + 1);
                    *self.trigger_sync_source_order = Some(sc_id.clone());
                } else if key_bwd && i > 0 && i < srcs.len() {
                    srcs.swap(i, i - 1);
                    *self.trigger_sync_source_order = Some(sc_id.clone());
                } else if key_back && i > 0 && i < srcs.len() {
                    let s = srcs.remove(i);
                    srcs.insert(0, s);
                    *self.trigger_sync_source_order = Some(sc_id.clone());
                }
            }
        }

        if sources.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(24.0);
                ui.colored_label(
                    TEXT_MUTED,
                    "No sources yet. Click + or drop a media file here.",
                );
            });
        }

        let dnd_source_id_key = egui::Id::new("dnd_dragging_source_id");
        let dragging_source_id: Option<String> = ui.ctx().data(|d| d.get_temp(dnd_source_id_key));

        let mut row_rects: Vec<egui::Rect> = Vec::with_capacity(num_sources);

        let scroll_output = egui::ScrollArea::vertical().show(ui, |ui| {
            let list_width = ui.available_width();
            for display_idx in 0..num_sources {
                let src_idx = num_sources - 1 - display_idx;
                let src_id = sources[src_idx].id.clone();
                let src_name = sources[src_idx].name.clone();
                let src_visible = sources[src_idx].visible;
                let src_locked = sources[src_idx].locked;
                let src_kind = sources[src_idx].kind;
                let is_sel = self.selected_source_id.as_deref() == Some(&src_id);
                let is_dragged = dragging_source_id.as_deref() == Some(&src_id);

                let (row_rect, _) =
                    ui.allocate_exact_size(egui::vec2(list_width, ROW_HEIGHT_LIST), Sense::hover());
                let is_hovered = ui.rect_contains_pointer(row_rect);

                let bg_color = if is_dragged {
                    SURFACE_2
                } else if is_sel {
                    crate::theme::ACCENT_SOFT
                } else if is_hovered {
                    SURFACE_2
                } else {
                    TRANSPARENT
                };

                if bg_color != TRANSPARENT {
                    ui.painter().rect_filled(
                        row_rect,
                        CornerRadius::same(CORNER_RADIUS as u8),
                        bg_color,
                    );
                }

                let mut grip_drag = false;
                let mut child_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(row_rect)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                child_ui.add_space(4.0);

                // Text and icon color (dimmed when hidden, matching OBS)
                let text_color = if is_sel || src_visible {
                    TEXT
                } else {
                    TEXT_MUTED
                };

                // Drag handle grip
                let grip_resp = grip_handle_colored(&mut child_ui, text_color, "Drag to reorder");
                if grip_resp.hovered() {
                    child_ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
                if grip_resp.drag_started() {
                    grip_drag = true;
                }

                // Visibility toggle
                let eye_resp = icon_toggle_button_colored(
                    &mut child_ui,
                    text_color,
                    src_visible,
                    IconKind::Eye,
                    IconKind::EyeOff,
                    if src_visible {
                        "Hide Source (Ctrl+Shift+H)"
                    } else {
                        "Show Source (Ctrl+Shift+H)"
                    },
                );
                if eye_resp.clicked() {
                    *self.trigger_toggle_source_visibility = Some(src_id.clone());
                    *self.selected_source_id = Some(src_id.clone());
                }

                // Lock toggle
                let lock_resp = icon_toggle_button_colored(
                    &mut child_ui,
                    text_color,
                    src_locked,
                    IconKind::Lock,
                    IconKind::Unlock,
                    if src_locked {
                        "Unlock Source (Ctrl+Shift+L)"
                    } else {
                        "Lock Source (Ctrl+Shift+L)"
                    },
                );
                if lock_resp.clicked() {
                    *self.trigger_toggle_source_lock = Some(src_id.clone());
                    *self.selected_source_id = Some(src_id.clone());
                }

                child_ui.add_space(2.0);
                let (icon_rect, _) = child_ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_lucide_icon(
                    child_ui.painter(),
                    source_kind_icon(src_kind),
                    icon_rect,
                    Stroke::new(1.5_f32, if is_sel { ACCENT } else { TEXT_MUTED }),
                );
                child_ui.add_space(2.0);
                child_ui.add(
                    egui::Label::new(egui::RichText::new(&src_name).color(text_color)).truncate(),
                );

                row_rects.push(row_rect);

                // Row interaction - starts after grip (16), eye (22), lock (22) + spacing (~76px)
                // so clicks on buttons are handled cleanly by the buttons themselves
                let label_interact_rect = egui::Rect::from_min_max(
                    egui::pos2((row_rect.min.x + 76.0).min(row_rect.max.x), row_rect.min.y),
                    row_rect.max,
                );
                let row_sense = ui.interact(
                    label_interact_rect,
                    egui::Id::new("source_row_interact").with(&src_id),
                    Sense::click_and_drag(),
                );

                if grip_drag || row_sense.drag_started() {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(dnd_source_id_key, src_id.clone()));
                }

                if row_sense.clicked() {
                    *self.selected_source_id = Some(src_id.clone());
                }
                if row_sense.double_clicked() {
                    *self.trigger_open_edit_source = Some(src_id.clone());
                }

                // Context menu with full OBS parity
                row_sense.context_menu(|ui| {
                    let canvas_w = (self.project.settings.video.base_width as f32).max(1.0);
                    let canvas_h = (self.project.settings.video.base_height as f32).max(1.0);
                    self.render_source_context_menu_items(ui, &src_id, canvas_w, canvas_h);
                });
            }
        });

        if let Some(ref dragged_id) = dragging_source_id {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);

            if let Some(pointer_pos) = ui.ctx().pointer_interact_pos() {
                let dragged_name = sources
                    .iter()
                    .find(|s| &s.id == dragged_id)
                    .map(|s| s.name.as_str())
                    .unwrap_or("Source");
                egui::show_tooltip(
                    ui.ctx(),
                    ui.layer_id(),
                    egui::Id::new("src_drag_tooltip"),
                    |ui| {
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                            paint_lucide_icon(
                                ui.painter(),
                                IconKind::GripVertical,
                                rect,
                                Stroke::new(1.5_f32, TEXT),
                            );
                            ui.label(dragged_name);
                        });
                    },
                );

                if !row_rects.is_empty() {
                    let mut slot_y = Vec::with_capacity(num_sources + 1);
                    slot_y.push(row_rects[0].top());
                    for i in 1..num_sources {
                        slot_y.push((row_rects[i - 1].bottom() + row_rects[i].top()) * 0.5);
                    }
                    slot_y.push(row_rects[num_sources - 1].bottom());

                    let target_slot = (0..=num_sources)
                        .min_by(|&a, &b| {
                            let dist_a = (slot_y[a] - pointer_pos.y).abs();
                            let dist_b = (slot_y[b] - pointer_pos.y).abs();
                            dist_a
                                .partial_cmp(&dist_b)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .unwrap_or(0);

                    let line_y = slot_y[target_slot];
                    let min_x = scroll_output.inner_rect.left() + 4.0;
                    let max_x = scroll_output.inner_rect.right() - 4.0;
                    ui.painter()
                        .hline(min_x..=max_x, line_y, Stroke::new(2.5_f32, ACCENT));
                    ui.painter()
                        .circle_filled(egui::pos2(min_x, line_y), 3.5_f32, ACCENT);
                    ui.painter()
                        .circle_filled(egui::pos2(max_x, line_y), 3.5_f32, ACCENT);

                    if ui.input(|i| i.pointer.any_released()) {
                        let from_row = (0..num_sources).find(|&r| {
                            let s_idx = num_sources - 1 - r;
                            &sources[s_idx].id == dragged_id
                        });
                        if let Some(from_r) = from_row {
                            if target_slot != from_r && target_slot != from_r + 1 {
                                let new_row = if target_slot < from_r {
                                    target_slot
                                } else {
                                    target_slot - 1
                                };
                                let from_idx = num_sources - 1 - from_r;
                                let to_idx = num_sources - 1 - new_row;
                                if let Some(srcs) =
                                    self.project.editable_sources_mut(self.studio_mode)
                                {
                                    if from_idx < srcs.len() && to_idx < srcs.len() {
                                        let item = srcs.remove(from_idx);
                                        srcs.insert(to_idx, item);
                                        *self.trigger_sync_source_order = Some(sc_id.clone());
                                    }
                                }
                            }
                        }
                        ui.ctx()
                            .data_mut(|d| d.remove_temp::<String>(dnd_source_id_key));
                    }
                }
            } else if ui.input(|i| i.pointer.any_released()) {
                ui.ctx()
                    .data_mut(|d| d.remove_temp::<String>(dnd_source_id_key));
            }
        }

        let mut transform_rect = egui::Rect::NOTHING;
        if let Some(ref sel_id) = *self.selected_source_id {
            if let Some(srcs) = self.project.editable_sources_mut(self.studio_mode) {
                if let Some(src) = srcs.iter_mut().find(|s| &s.id == sel_id) {
                    ui.separator();
                    let collapsing_res = egui::CollapsingHeader::new("Transform")
                        .default_open(true)
                        .id_salt(format!("src_transform_{}", sel_id))
                        .show(ui, |ui| {
                            let mut changed = false;
                            egui::Grid::new("src_transform_grid")
                                .num_columns(4)
                                .spacing(vec2(GRID_UNIT, GRID_UNIT))
                                .show(ui, |ui| {
                                    ui.label("X:");
                                    let rx = ui.add(egui::DragValue::new(&mut src.x).speed(1.0));
                                    if rx.drag_started() {
                                        *self.trigger_snapshot_undo = true;
                                    }
                                    changed |= rx.changed();

                                    ui.label("Y:");
                                    let ry = ui.add(egui::DragValue::new(&mut src.y).speed(1.0));
                                    if ry.drag_started() {
                                        *self.trigger_snapshot_undo = true;
                                    }
                                    changed |= ry.changed();
                                    ui.end_row();

                                    ui.label("Width:");
                                    let rw = ui.add(
                                        egui::DragValue::new(&mut src.width)
                                            .speed(1.0)
                                            .range(1.0..=7680.0),
                                    );
                                    if rw.drag_started() {
                                        *self.trigger_snapshot_undo = true;
                                    }
                                    changed |= rw.changed();

                                    ui.label("Height:");
                                    let rh = ui.add(
                                        egui::DragValue::new(&mut src.height)
                                            .speed(1.0)
                                            .range(1.0..=4320.0),
                                    );
                                    if rh.drag_started() {
                                        *self.trigger_snapshot_undo = true;
                                    }
                                    changed |= rh.changed();
                                    ui.end_row();
                                });

                            ui.add_space(GRID_UNIT * 0.5);
                            ui.horizontal(|ui| {
                                ui.label("Rotation:");
                                let rr = ui.add(
                                    egui::DragValue::new(&mut src.rotation)
                                        .speed(0.5)
                                        .suffix("°"),
                                );
                                if rr.drag_started() {
                                    *self.trigger_snapshot_undo = true;
                                }
                                changed |= rr.changed();
                                if icon_button(ui, IconKind::RotateCcw, "Reset Rotation to 0 deg")
                                    .clicked()
                                {
                                    *self.trigger_snapshot_undo = true;
                                    src.rotation = 0.0;
                                    changed = true;
                                }
                            });
                            if changed {
                                *self.trigger_transform_source = Some((
                                    src.id.clone(),
                                    src.x,
                                    src.y,
                                    src.width,
                                    src.height,
                                    src.rotation,
                                ));
                            }
                        });

                    transform_rect = collapsing_res.header_response.rect;
                    if let Some(ref body_resp) = collapsing_res.body_response {
                        transform_rect = transform_rect.union(body_resp.rect);
                    }
                }
            }
        }

        // Section 2.2: Clicking empty space below source rows deselects (guarding transform controls)
        if scroll_output.inner_rect.is_positive() && ui.input(|i| i.pointer.primary_clicked()) {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                let on_row = row_rects.iter().any(|r| r.contains(pos));
                let on_transform = transform_rect.is_positive() && transform_rect.contains(pos);
                let inside_empty_space = (scroll_output.inner_rect.contains(pos)
                    || (transform_rect.is_positive()
                        && pos.y > transform_rect.max.y
                        && pos.x >= scroll_output.inner_rect.min.x
                        && pos.x <= scroll_output.inner_rect.max.x))
                    && !on_row
                    && !on_transform;
                if inside_empty_space {
                    *self.selected_source_id = None;
                }
            }
        }
    }

    /// Converts linear volume [0.0..] to dBFS decibels.
    pub fn volume_to_db(vol: f32) -> f32 {
        if vol <= 0.0001 {
            -60.0
        } else {
            20.0 * vol.log10()
        }
    }

    /// Converts dBFS decibels [-60.0..] to linear volume.
    pub fn db_to_volume(db: f32) -> f32 {
        if db <= -59.9 {
            0.0
        } else {
            10.0_f32.powf(db / 20.0)
        }
    }

    /// Audio mixer: master bus plus every audio source in the program scene, each with a
    /// live peak meter, a dB fader and mute.
    fn ui_audio_mixer(&mut self, ui: &mut Ui) {
        let program = self.project.active_scene_id.clone();
        let master_peak = self.master_peaks[0].max(self.master_peaks[1]);
        let mut changed = false;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                changed |= mixer_strip(
                    ui,
                    IconKind::Volume2,
                    "Master",
                    self.master_volume,
                    self.master_muted,
                    master_peak,
                    None,
                );

                let Some(scene) = program
                    .as_ref()
                    .and_then(|id| self.project.scenes.iter_mut().find(|s| &s.id == id))
                else {
                    return;
                };
                let mut any = false;
                for src in scene.sources.iter_mut().filter(|s| {
                    matches!(
                        s.kind,
                        crate::project::SourceKind::AudioInput
                            | crate::project::SourceKind::AudioOutput
                    )
                }) {
                    any = true;
                    let (peak, status) = self
                        .audio_meters
                        .get(src.underlying_source_id())
                        .cloned()
                        .unwrap_or((0.0, None));
                    ui.add_space(4.0);
                    changed |= mixer_strip(
                        ui,
                        source_kind_icon(src.kind),
                        &src.name,
                        &mut src.volume,
                        &mut src.muted,
                        if src.visible { peak } else { 0.0 },
                        status.as_deref(),
                    );
                }
                if !any {
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(
                            "Add a Microphone or Desktop Audio source to this scene to mix it here.",
                        )
                        .size(11.5)
                        .color(TEXT_FAINT),
                    );
                }
            });
        if changed {
            *self.trigger_audio_change = true;
        }
    }

    /// Transition picker and duration.
    fn ui_transitions(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            crate::theme::section_label(ui, "Transition");
            ui.add_space(4.0);
            let kinds = ["Cut", "Fade", "Dip to Black", "Slide", "Wipe"];
            let w = (ui.available_width() - 6.0) / 2.0;
            for row in kinds.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for kind in row {
                        let selected = self.active_transition_kind.as_str() == *kind;
                        if Button::new(*kind)
                            .secondary()
                            .selected(selected)
                            .width(w)
                            .show(ui)
                            .clicked()
                        {
                            *self.active_transition_kind = kind.to_string();
                        }
                    }
                });
                ui.add_space(2.0);
            }
            ui.add_space(8.0);
            ui.add_enabled_ui(self.active_transition_kind.as_str() != "Cut", |ui| {
                crate::theme::section_label(ui, "Duration");
                ui.add_space(2.0);
                ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(60.0);
                ui.add(egui::Slider::new(self.transition_duration_ms, 100..=2000).suffix(" ms"));
            });
            ui.add_space(10.0);
            if Button::new(if self.studio_mode {
                "Transition to Preview"
            } else {
                "Enable Studio Mode to preview"
            })
            .primary()
            .enabled(self.studio_mode)
            .full_width()
            .show(ui)
            .clicked()
            {
                *self.trigger_auto = true;
            }
        });
    }

    /// Go Live / Record controls, live output telemetry and studio mode toggle.
    fn ui_stream_controls(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical().show(ui, |ui| {
            let info = &self.output_info;
            let stream_label = match info.stream_elapsed {
                Some(t) => format!("End Stream · {}", crate::outputs::format_hms(t)),
                None => "Go Live".to_string(),
            };
            let stream_btn = Button::new(stream_label)
                .icon(IconKind::Radio)
                .height(38.0)
                .full_width();
            let stream_btn = if self.is_streaming {
                stream_btn.danger()
            } else {
                stream_btn.primary()
            };
            if stream_btn.show(ui).clicked() {
                *self.trigger_toggle_stream = true;
            }
            ui.add_space(6.0);
            let rec_label = match info.record_elapsed {
                Some(t) => format!("Stop Recording · {}", crate::outputs::format_hms(t)),
                None => "Start Recording".to_string(),
            };
            let rec_btn = Button::new(rec_label)
                .icon(IconKind::Record)
                .height(38.0)
                .full_width();
            let rec_btn = if self.is_recording {
                rec_btn.danger()
            } else {
                rec_btn.secondary()
            };
            if rec_btn.show(ui).clicked() {
                *self.trigger_toggle_record = true;
            }

            ui.add_space(12.0);
            crate::theme::section_label(ui, "Output");
            ui.add_space(4.0);
            let row = |ui: &mut Ui, label: &str, value: String, color: egui::Color32| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(label).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(egui::RichText::new(value).color(color));
                    });
                });
            };
            let stream_state = if self.is_streaming {
                (format!("Live · {}", info.service), RED_LIVE)
            } else {
                ("Offline".to_string(), TEXT_MUTED)
            };
            row(ui, "Stream", stream_state.0, stream_state.1);
            row(
                ui,
                "Recording",
                if self.is_recording {
                    "Recording".into()
                } else {
                    "Off".into()
                },
                if self.is_recording {
                    RED_LIVE
                } else {
                    TEXT_MUTED
                },
            );
            if let Some(st) = &info.stats {
                row(ui, "Bitrate", format!("{:.0} kb/s", st.bitrate_kbps), TEXT);
                row(
                    ui,
                    "Encoder",
                    format!("{:.0} fps · {:.2}×", st.encode_fps, st.speed),
                    TEXT,
                );
                let dropped = st.dropped_percent();
                row(
                    ui,
                    "Dropped",
                    format!("{} ({:.1}%)", st.dropped_frames, dropped),
                    if dropped > 1.0 { AMBER_WARN } else { TEXT },
                );
            } else {
                row(ui, "Encoder", info.encoder.clone(), TEXT_MUTED);
            }
            if let Some(path) = &info.last_recording {
                ui.add_space(4.0);
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Last file").color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .link(egui::RichText::new(name).size(11.5))
                            .on_hover_text("Show in file manager")
                            .clicked()
                        {
                            if let Some(dir) = path.parent() {
                                let _ = crate::chrome::open_in_file_manager(dir);
                            }
                        }
                    });
                });
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("Studio Mode").color(TEXT));
                    ui.label(
                        egui::RichText::new("Edit in Preview, take to Program")
                            .size(11.0)
                            .color(TEXT_FAINT),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if toggle_switch(ui, self.studio_mode).clicked() {
                        *self.trigger_toggle_studio_mode = true;
                    }
                });
            });
        });
    }
}

/// Live output information shown in the Output panel.
#[derive(Debug, Clone, Default)]
pub struct OutputPanelInfo {
    pub stream_elapsed: Option<std::time::Duration>,
    pub record_elapsed: Option<std::time::Duration>,
    pub stats: Option<zeno_output::SessionStats>,
    pub last_recording: Option<std::path::PathBuf>,
    pub service: String,
    pub encoder: String,
}

/// An iOS-style on/off switch. Returns the click response; the caller flips the state.
pub fn toggle_switch(ui: &mut Ui, on: bool) -> egui::Response {
    let size = vec2(34.0, 20.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let t = ui.ctx().animate_bool(resp.id, on);
    let bg = if on {
        ACCENT
    } else if resp.hovered() {
        crate::theme::BORDER_STRONG
    } else {
        SURFACE_3
    };
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    let x = egui::lerp(rect.min.x + 10.0..=rect.max.x - 10.0, t);
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 7.0, TEXT);
    resp
}

/// Fader range in dB.
const FADER_MIN_DB: f32 = -60.0;
const FADER_MAX_DB: f32 = 6.0;

/// One mixer strip. Returns `true` when the volume or mute changed.
fn mixer_strip(
    ui: &mut Ui,
    icon: IconKind,
    name: &str,
    volume: &mut f32,
    muted: &mut bool,
    peak: f32,
    status: Option<&str>,
) -> bool {
    let mut changed = false;
    let width = ui.available_width();
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        paint_lucide_icon(ui.painter(), icon, r, Stroke::new(1.5_f32, TEXT_MUTED));
        ui.add(
            egui::Label::new(egui::RichText::new(name).color(if *muted {
                TEXT_MUTED
            } else {
                TEXT
            }))
            .truncate(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mute = IconButton::new(if *muted {
                IconKind::VolumeX
            } else {
                IconKind::Volume2
            })
            .ghost(true)
            .size(vec2(24.0, 24.0))
            .color(if *muted { RED_LIVE } else { TEXT_MUTED })
            .tooltip(if *muted { "Unmute" } else { "Mute" })
            .show(ui);
            if mute.clicked() {
                *muted = !*muted;
                changed = true;
            }
            let db = volume_to_db(*volume);
            ui.label(
                egui::RichText::new(if *volume <= 0.0001 {
                    "-inf dB".to_string()
                } else {
                    format!("{db:+.1} dB")
                })
                .monospace()
                .size(11.0)
                .color(TEXT_MUTED),
            );
        });
    });
    if let Some(err) = status {
        ui.label(egui::RichText::new(err).size(11.0).color(AMBER_WARN));
    }

    // Meter (post-fader peak) with -20 / -9 dB colour zones.
    let (meter, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(meter, CornerRadius::same(3), SURFACE_2);
    let norm = |db: f32| ((db - FADER_MIN_DB) / (0.0 - FADER_MIN_DB)).clamp(0.0, 1.0);
    let level = if *muted {
        0.0
    } else {
        norm(zeno_audio::linear_to_db(peak))
    };
    if level > 0.0 {
        for (from, to, color) in [
            (0.0, norm(-20.0), GREEN_OK),
            (norm(-20.0), norm(-9.0), AMBER_WARN),
            (norm(-9.0), 1.0, RED_LIVE),
        ] {
            let end = level.min(to);
            if end > from {
                let r = egui::Rect::from_min_max(
                    egui::pos2(egui::lerp(meter.x_range(), from), meter.min.y),
                    egui::pos2(egui::lerp(meter.x_range(), end), meter.max.y),
                );
                p.rect_filled(r, CornerRadius::same(3), color);
            }
        }
    }

    // Fader.
    ui.add_space(2.0);
    let (track, resp) = ui.allocate_exact_size(vec2(width, 16.0), Sense::click_and_drag());
    let db = volume_to_db(*volume).clamp(FADER_MIN_DB, FADER_MAX_DB);
    let t = (db - FADER_MIN_DB) / (FADER_MAX_DB - FADER_MIN_DB);
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.dragged() || resp.clicked() {
            let nt = ((pos.x - track.min.x) / track.width()).clamp(0.0, 1.0);
            let mut ndb = FADER_MIN_DB + nt * (FADER_MAX_DB - FADER_MIN_DB);
            if ndb.abs() < 0.75 {
                ndb = 0.0; // detent at unity
            }
            *volume = db_to_volume(ndb);
            changed = true;
        }
    }
    if resp.double_clicked() {
        *volume = 1.0;
        changed = true;
    }
    let p = ui.painter();
    let rail = egui::Rect::from_center_size(track.center(), vec2(track.width(), 3.0));
    p.rect_filled(rail, CornerRadius::same(2), SURFACE_3);
    let unity_x = egui::lerp(
        track.x_range(),
        (0.0 - FADER_MIN_DB) / (FADER_MAX_DB - FADER_MIN_DB),
    );
    p.line_segment(
        [
            egui::pos2(unity_x, track.min.y + 3.0),
            egui::pos2(unity_x, track.max.y - 3.0),
        ],
        Stroke::new(1.0_f32, TEXT_FAINT),
    );
    let x = egui::lerp(track.x_range(), t);
    let filled = egui::Rect::from_min_max(rail.min, egui::pos2(x, rail.max.y));
    p.rect_filled(
        filled,
        CornerRadius::same(2),
        if *muted { TEXT_FAINT } else { ACCENT },
    );
    p.circle(
        egui::pos2(x, track.center().y),
        if resp.hovered() || resp.dragged() {
            7.0
        } else {
            6.0
        },
        TEXT,
        Stroke::new(1.0_f32, SURFACE_3),
    );
    resp.on_hover_text("Drag to set level · double-click for 0 dB");
    changed
}

/// Converts linear volume [0.0..] to dBFS decibels.
pub fn volume_to_db(vol: f32) -> f32 {
    if vol <= 0.0001 {
        -60.0
    } else {
        20.0 * vol.log10()
    }
}

/// Converts dBFS decibels [-60.0..] to linear volume.
pub fn db_to_volume(db: f32) -> f32 {
    if db <= -59.9 {
        0.0
    } else {
        10.0_f32.powf(db / 20.0)
    }
}
