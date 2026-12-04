//! Application chrome: top bar (brand, menus, mode switcher, on-air indicators), status bar,
//! non-blocking file pickers, confirmation prompts and the About window.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use egui::{
    vec2, Align, Align2, Color32, Context, CornerRadius, Frame, Layout, Margin, RichText, Sense,
    Stroke, TopBottomPanel, Ui,
};

use crate::app::{AppMode, ZenocastApp};
use crate::hotkey_registry::ActionId;
use crate::icon::{IconButton, IconKind};
use crate::theme::{
    self, strong, BORDER, GREEN_OK, RED_LIVE, SURFACE_0, SURFACE_2, SURFACE_3, TEXT, TEXT_FAINT,
    TEXT_MUTED,
};

/// What a pending native file dialog is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickPurpose {
    OpenProject,
    SaveProjectAs,
    ImportGraphic,
    LinkSpreadsheet,
    OpenGraphic,
    ExportGraphic,
    ImportAep,
    ImportMedia,
}

/// Bundled graphic templates: next to the executable, or in the source tree when developing.
fn templates_dir() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    [
        exe_dir.join("templates").join("esports"),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../templates/esports"),
    ]
    .into_iter()
    .find(|d| d.is_dir())
}

/// A native file dialog running on a helper thread so the engine keeps ticking.
pub struct PendingPick {
    purpose: PickPurpose,
    rx: Receiver<Option<PathBuf>>,
}

/// An action that needs the operator to confirm first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmAction {
    NewProject,
    OpenProject,
    Quit,
    RestoreAutosave,
}

/// Chrome-related state owned by the app.
#[derive(Default)]
pub struct ChromeState {
    pub pending_pick: Option<PendingPick>,
    pub confirm: Option<ConfirmAction>,
    pub show_about: bool,
    /// Serialized project at the last save/open, for the unsaved-changes indicator.
    pub saved_snapshot: Option<String>,
    dirty_cache: Option<(Instant, bool)>,
    /// Smoothed compositor frame rate.
    pub render_fps: f32,
    pub quit_confirmed: bool,
    /// Autosave left behind by a session that did not exit cleanly.
    pub recovery: Option<PathBuf>,
    /// Summary of the last Lottie / PSD import.
    pub import_report: crate::import_dialog::ImportReportDialog,
}

fn project_fingerprint(project: &crate::project::Project) -> String {
    let mut p = project.clone();
    p.last_modified = 0;
    // Switching scenes on air is operation, not editing.
    p.active_scene_id = None;
    p.preview_scene_id = None;
    serde_json::to_string(&p).unwrap_or_default()
}

impl ZenocastApp {
    /// Records the current project as "saved" (no unsaved changes).
    pub fn mark_project_saved(&mut self) {
        self.capture_live_data();
        self.chrome.saved_snapshot = Some(project_fingerprint(&self.project));
        self.chrome.dirty_cache = None;
    }

    /// `true` when the project differs from what was last saved or opened.
    pub fn project_dirty(&mut self) -> bool {
        if let Some((at, dirty)) = self.chrome.dirty_cache {
            if at.elapsed() < Duration::from_millis(750) {
                return dirty;
            }
        }
        self.capture_live_data();
        let dirty = match &self.chrome.saved_snapshot {
            Some(s) => *s != project_fingerprint(&self.project),
            None => false,
        };
        self.chrome.dirty_cache = Some((Instant::now(), dirty));
        dirty
    }

    /// Display name of the project (file stem, else project name).
    pub fn project_title(&self) -> String {
        self.project_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                if self.project.name.trim().is_empty() {
                    "Untitled".to_string()
                } else {
                    self.project.name.clone()
                }
            })
    }

    fn spawn_pick(&mut self, purpose: PickPurpose) {
        if self.chrome.pending_pick.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let start_dir = if purpose == PickPurpose::OpenGraphic {
            templates_dir()
        } else {
            self.project_path
                .as_ref()
                .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        };
        let graphic_name = format!("{}.arx", self.overlay_editor.name);
        let file_name = format!("{}.arxproj", self.project_title());
        let spawned = std::thread::Builder::new()
            .name("zc-file-dialog".into())
            .spawn(move || {
                let mut dialog = if purpose == PickPurpose::ImportAep {
                    rfd::FileDialog::new()
                        .add_filter("After Effects Project", &["aep"])
                        .add_filter("All Files", &["*"])
                } else if purpose == PickPurpose::ImportMedia {
                    rfd::FileDialog::new()
                        .add_filter(
                            "Media",
                            &["png", "jpg", "jpeg", "gif", "webp", "mp4", "mov", "webm", "wav", "mp3", "ttf", "otf"],
                        )
                        .add_filter("All Files", &["*"])
                } else if matches!(purpose, PickPurpose::OpenGraphic | PickPurpose::ExportGraphic) {
                    rfd::FileDialog::new()
                        .add_filter("Zenocast Graphic", &["arx"])
                        .add_filter("All Files", &["*"])
                } else if purpose == PickPurpose::LinkSpreadsheet {
                    rfd::FileDialog::new()
                        .add_filter("Spreadsheet", &["xlsx", "xlsm", "csv", "tsv"])
                        .add_filter("All Files", &["*"])
                } else if purpose == PickPurpose::ImportGraphic {
                    rfd::FileDialog::new()
                        .add_filter("Lottie or Photoshop", &["json", "psd"])
                        .add_filter("All Files", &["*"])
                } else {
                    rfd::FileDialog::new()
                        .add_filter("Zenocast Project", &["arxproj"])
                        .add_filter("All Files", &["*"])
                };
                if let Some(dir) = start_dir {
                    dialog = dialog.set_directory(dir);
                }
                let picked = match purpose {
                    PickPurpose::OpenProject
                    | PickPurpose::ImportGraphic
                    | PickPurpose::LinkSpreadsheet
                    | PickPurpose::OpenGraphic
                    | PickPurpose::ImportAep
                    | PickPurpose::ImportMedia => dialog.pick_file(),
                    PickPurpose::ExportGraphic => dialog.set_file_name(&graphic_name).save_file(),
                    PickPurpose::SaveProjectAs => dialog.set_file_name(&file_name).save_file(),
                };
                let _ = tx.send(picked);
            });
        match spawned {
            Ok(_) => self.chrome.pending_pick = Some(PendingPick { purpose, rx }),
            Err(e) => self
                .toasts
                .error("Could not open the file dialog", Some(e.to_string())),
        }
    }

    /// File › Open: asks to discard unsaved changes first.
    pub fn request_open_project(&mut self) {
        if self.project_dirty() {
            self.chrome.confirm = Some(ConfirmAction::OpenProject);
        } else {
            self.spawn_pick(PickPurpose::OpenProject);
        }
    }

    /// File › New: asks to discard unsaved changes first.
    pub fn request_new_project(&mut self) {
        if self.project_dirty() {
            self.chrome.confirm = Some(ConfirmAction::NewProject);
        } else {
            self.new_project_now();
        }
    }

    fn new_project_now(&mut self) {
        self.reset_to_project(crate::project::Project::starter());
        self.mark_project_saved();
        self.toasts.info("New project");
    }

    /// File › Import Lottie or PSD: opens it as a new overlay in the editor.
    pub fn request_import_graphic(&mut self) {
        self.spawn_pick(PickPurpose::ImportGraphic);
    }

    /// Converts a Lottie JSON or PSD file into an overlay and opens it in the editor.
    pub fn import_graphic(&mut self, path: &std::path::Path) {
        let file_name = path
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_default();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.toasts
                    .error(format!("Could not read {file_name}"), Some(e.to_string()));
                return;
            }
        };
        let result = match ext.as_str() {
            "psd" => zeno_import::PsdImporter::import(&bytes, &path.to_string_lossy()).map(|p| (p.composition, p.report)),
            "json" => match std::str::from_utf8(&bytes) {
                Ok(text) => zeno_import::LottieImporter::import_str(text),
                Err(_) => {
                    self.toasts
                        .error(format!("{file_name} is not a text JSON file"), None);
                    return;
                }
            },
            _ => {
                self.toasts.error(
                    "Unsupported file",
                    Some("Choose a Lottie .json or Photoshop .psd file".into()),
                );
                return;
            }
        };
        match result {
            Ok((composition, mut report)) => {
                report.file_name = file_name;
                let mut editor = crate::editor::state::OverlayEditor::new(
                    composition.width,
                    composition.height,
                    composition.frames_per_second,
                    composition.duration_seconds,
                );
                editor.name = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Imported Overlay".into());
                editor.selected_layer_id = composition.layers.last().map(|l| l.id);
                editor.composition = composition;
                self.overlay_editor = editor;
                self.app_mode = AppMode::EditOverlay;
                self.chrome.import_report.open(report);
            }
            Err(e) => self
                .toasts
                .error(format!("Could not import {file_name}"), Some(e.to_string())),
        }
    }

    /// Control Room › Link spreadsheet.
    pub fn request_link_spreadsheet(&mut self) {
        self.spawn_pick(PickPurpose::LinkSpreadsheet);
    }

    /// Runs a file action requested by the Overlay Editor's panels.
    pub fn handle_editor_request(&mut self, req: crate::editor::state::EditorRequest) {
        use crate::editor::state::EditorRequest as R;
        self.spawn_pick(match req {
            R::ImportAep => PickPurpose::ImportAep,
            R::OpenGraphic => PickPurpose::OpenGraphic,
            R::ExportGraphic => PickPurpose::ExportGraphic,
            R::ImportLottiePsd => PickPurpose::ImportGraphic,
            R::ImportMedia => PickPurpose::ImportMedia,
        });
    }

    /// Opens an After Effects project: every composition goes to the Project panel and the
    /// first (or largest) one opens in the editor.
    pub fn import_aep(&mut self, path: &std::path::Path) {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.toasts.error("Could not read the file", Some(e.to_string()));
                return;
            }
        };
        match zeno_import::aep::import_project(&bytes) {
            Ok(project) if !project.compositions.is_empty() => {
                let mut comps = project.compositions;
                // Open the composition with the most layers first (usually the main one).
                comps.sort_by_key(|c| std::cmp::Reverse(c.composition.layers.len()));
                let first = comps.remove(0);
                let mut editor = crate::editor::state::OverlayEditor::new(
                    first.composition.width,
                    first.composition.height,
                    first.composition.frames_per_second,
                    first.composition.duration_seconds,
                );
                editor.name = first.name;
                editor.composition = first.composition;
                editor.project = comps
                    .into_iter()
                    .map(|c| crate::editor::state::ProjectComp {
                        name: c.name,
                        composition: c.composition,
                    })
                    .collect();
                self.overlay_editor = editor;
                self.overlay_live.cue = None;
                self.app_mode = AppMode::EditOverlay;
                let notes = if project.warnings.is_empty() {
                    None
                } else {
                    Some(project.warnings.join("\n"))
                };
                self.toasts.success(
                    format!(
                        "Opened {} ({} composition{})",
                        path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
                        self.overlay_editor.project.len() + 1,
                        if self.overlay_editor.project.is_empty() { "" } else { "s" }
                    ),
                    notes,
                );
            }
            Ok(_) => self.toasts.error("That project has no compositions", None),
            Err(e) => self.toasts.error("Could not open the After Effects project", Some(e)),
        }
    }

    /// Opens a `.arx` graphic (e.g. a bundled template) in the Overlay Editor.
    pub fn open_graphic(&mut self, path: &std::path::Path) {
        match crate::editor::state::OverlayEditor::load_from_arx(path) {
            Ok(editor) => {
                self.overlay_editor = editor;
                self.overlay_live.cue = None;
                self.app_mode = AppMode::EditOverlay;
                self.toasts
                    .success(format!("Opened {}", self.overlay_editor.name), None);
            }
            Err(e) => self
                .toasts
                .error("Could not open the graphic", Some(e.to_string())),
        }
    }

    /// Saves the Overlay Editor's graphic as a `.arx` package.
    pub fn export_graphic(&mut self, path: &std::path::Path) {
        match self.overlay_editor.save_to_arx(path) {
            Ok(()) => self.toasts.success(
                "Graphic exported",
                Some(path.display().to_string()),
            ),
            Err(e) => self
                .toasts
                .error("Could not export the graphic", Some(e.to_string())),
        }
    }

    /// File › Save As.
    pub fn request_save_project_as(&mut self) {
        self.spawn_pick(PickPurpose::SaveProjectAs);
    }

    /// File › Save: writes to the current path, or asks for one.
    pub fn save_project(&mut self) {
        match self.project_path.clone() {
            Some(path) => self.save_project_with_feedback(path),
            None => self.request_save_project_as(),
        }
    }

    fn save_project_with_feedback(&mut self, mut path: PathBuf) {
        if path.extension().is_none() {
            path.set_extension("arxproj");
        }
        match self.save_project_to_path(path.clone()) {
            Ok(()) => {
                self.mark_project_saved();
                self.toasts
                    .success("Project saved", Some(path.display().to_string()));
            }
            Err(e) => self
                .toasts
                .error("Could not save the project", Some(e.to_string())),
        }
    }

    pub(crate) fn open_project_with_feedback(&mut self, path: PathBuf) {
        match self.open_project_from_path(path.clone()) {
            Ok(()) => {
                self.mark_project_saved();
                self.toasts
                    .success(format!("Opened {}", self.project_title()), None);
            }
            Err(e) => self
                .toasts
                .error("Could not open the project", Some(e.to_string())),
        }
    }

    /// Applies results from finished file dialogs.
    pub fn poll_file_picks(&mut self) {
        let Some(pick) = &self.chrome.pending_pick else {
            return;
        };
        let purpose = pick.purpose;
        let result = match pick.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        self.chrome.pending_pick = None;
        if let Some(path) = result {
            match purpose {
                PickPurpose::OpenProject => self.open_project_with_feedback(path),
                PickPurpose::SaveProjectAs => self.save_project_with_feedback(path),
                PickPurpose::ImportGraphic => self.import_graphic(&path),
                PickPurpose::LinkSpreadsheet => self.link_data_feed(path),
                PickPurpose::OpenGraphic => self.open_graphic(&path),
                PickPurpose::ExportGraphic => self.export_graphic(&path),
                PickPurpose::ImportAep => self.import_aep(&path),
                PickPurpose::ImportMedia => {
                    if self.overlay_editor.import_asset(&path).is_some() {
                        self.toasts.success("Imported to the project", None);
                    } else {
                        self.toasts.error("Could not import that file", None);
                    }
                }
            }
        }
    }

    /// Intercepts window close while live, and confirms unsaved changes.
    pub fn handle_close_request(&mut self, ctx: &Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.chrome.quit_confirmed {
            return;
        }
        if self.is_streaming || self.is_recording || self.project_dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.chrome.confirm = Some(ConfirmAction::Quit);
        }
    }

    /// Top bar: brand, menus, mode switcher, project title and on-air indicators.
    pub fn draw_top_bar(&mut self, ctx: &Context) {
        TopBottomPanel::top("zc_top_bar")
            .exact_height(44.0)
            .frame(
                Frame::new()
                    .fill(SURFACE_0)
                    .inner_margin(Margin::symmetric(12, 0))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    brand_mark(ui);
                    ui.add_space(4.0);
                    ui.label(RichText::new("Zenocast").font(strong(14.0)).color(TEXT));
                    ui.add_space(14.0);
                    self.draw_menus(ui);

                    // Centered mode switcher.
                    let switch_w = 360.0;
                    let center_x = ui.max_rect().center().x;
                    let rect = egui::Rect::from_center_size(
                        egui::pos2(center_x, ui.max_rect().center().y),
                        vec2(switch_w, 30.0),
                    );
                    if rect.min.x > ui.cursor().min.x + 8.0 {
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(rect)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        self.mode_switcher(&mut child, switch_w);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if IconButton::new(IconKind::Settings)
                            .ghost(true)
                            .size(vec2(30.0, 30.0))
                            .tooltip("Settings")
                            .show(ui)
                            .clicked()
                        {
                            self.show_settings = true;
                        }
                        ui.add_space(6.0);
                        let blink = (ctx.input(|i| i.time) * 1.25).fract() < 0.6;
                        if let Some(t) = self.outputs.streaming_elapsed() {
                            on_air_pill(
                                ui,
                                "LIVE",
                                &crate::outputs::format_hms(t),
                                RED_LIVE,
                                blink,
                            );
                            ctx.request_repaint_after(Duration::from_millis(200));
                        }
                        if let Some(t) = self.outputs.recording_elapsed() {
                            on_air_pill(ui, "REC", &crate::outputs::format_hms(t), RED_LIVE, blink);
                            ctx.request_repaint_after(Duration::from_millis(200));
                        }
                        ui.add_space(8.0);
                        let dirty = self.project_dirty();
                        let title = self.project_title();
                        let resp = ui.label(
                            RichText::new(if dirty {
                                format!("{title} (edited)")
                            } else {
                                title
                            })
                            .color(TEXT_MUTED),
                        );
                        if dirty {
                            resp.on_hover_text("Unsaved changes");
                        }
                    });
                });
            });
    }

    fn mode_switcher(&mut self, ui: &mut Ui, width: f32) {
        let modes = [
            (AppMode::LiveStudio, "Studio"),
            (AppMode::EditOverlay, "Overlay Editor"),
            (AppMode::DataControl, "Control Room"),
        ];
        let outer = ui.max_rect();
        ui.painter()
            .rect_filled(outer, CornerRadius::same(8), SURFACE_2);
        let seg_w = (width - 6.0) / modes.len() as f32;
        for (i, (mode, label)) in modes.into_iter().enumerate() {
            let r = egui::Rect::from_min_size(
                egui::pos2(outer.min.x + 3.0 + i as f32 * seg_w, outer.min.y + 3.0),
                vec2(seg_w, outer.height() - 6.0),
            );
            let resp = ui.interact(r, ui.id().with(("mode", i)), Sense::click());
            let active = self.app_mode == mode;
            if active {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(6), SURFACE_3);
            } else if resp.hovered() {
                ui.painter().rect_filled(
                    r,
                    CornerRadius::same(6),
                    theme::with_alpha(SURFACE_3, 120),
                );
            }
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                label,
                strong(12.5),
                if active { TEXT } else { TEXT_MUTED },
            );
            let shortcut = match mode {
                AppMode::LiveStudio => ActionId::ModeLiveStudio,
                AppMode::EditOverlay => ActionId::ModeEditOverlay,
                AppMode::DataControl => ActionId::ModeDataControl,
            };
            let acc = self.accelerator(shortcut);
            let resp = if acc.is_empty() {
                resp
            } else {
                resp.on_hover_text(acc)
            };
            if resp.clicked() {
                self.app_mode = mode;
            }
        }
    }

    fn draw_menus(&mut self, ui: &mut Ui) {
        let item = |ui: &mut Ui, label: &str, shortcut: String| -> bool {
            ui.add(egui::Button::new(label).shortcut_text(shortcut))
                .clicked()
        };
        ui.menu_button(RichText::new("File").color(TEXT_MUTED), |ui| {
            if item(ui, "New Project", self.accelerator(ActionId::NewProject)) {
                ui.close_menu();
                self.request_new_project();
            }
            if item(ui, "Open Project…", self.accelerator(ActionId::OpenProject)) {
                ui.close_menu();
                self.request_open_project();
            }
            ui.separator();
            if item(ui, "Save", self.accelerator(ActionId::SaveProject)) {
                ui.close_menu();
                self.save_project();
            }
            if item(ui, "Save As…", self.accelerator(ActionId::SaveProjectAs)) {
                ui.close_menu();
                self.request_save_project_as();
            }
            ui.separator();
            if ui.button("Open Graphic (.arx)…").clicked() {
                ui.close_menu();
                self.spawn_pick(PickPurpose::OpenGraphic);
            }
            if ui.button("Export Graphic (.arx)…").clicked() {
                ui.close_menu();
                self.spawn_pick(PickPurpose::ExportGraphic);
            }
            if ui.button("Import Lottie or PSD…").clicked() {
                ui.close_menu();
                self.request_import_graphic();
            }
            ui.separator();
            if ui.button("Save Program Screenshot").clicked() {
                ui.close_menu();
                self.save_screenshot(None, false);
            }
            if ui.button("Show Recordings Folder").clicked() {
                ui.close_menu();
                let dir = crate::outputs::recording_dir(&self.project.settings);
                let _ = std::fs::create_dir_all(&dir);
                if let Err(e) = open_in_file_manager(&dir) {
                    self.toasts.error("Could not open the folder", Some(e));
                }
            }
            ui.separator();
            if item(ui, "Settings…", self.accelerator(ActionId::OpenSettings)) {
                ui.close_menu();
                self.show_settings = true;
            }
            ui.separator();
            if ui.button("Quit").clicked() {
                ui.close_menu();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });

        ui.menu_button(RichText::new("Edit").color(TEXT_MUTED), |ui| {
            for (label, action) in [("Undo", ActionId::Undo), ("Redo", ActionId::Redo)] {
                if item(ui, label, self.accelerator(action)) {
                    ui.close_menu();
                    self.dispatch_action(action);
                }
            }
            ui.separator();
            for (label, action) in [
                ("Duplicate", ActionId::DuplicateSelected),
                ("Delete", ActionId::DeleteSelected),
            ] {
                if item(ui, label, self.accelerator(action)) {
                    ui.close_menu();
                    self.dispatch_action(action);
                }
            }
            ui.separator();
            ui.menu_button("Arrange", |ui| {
                for (label, action) in [
                    ("Bring to Front", ActionId::BringToFront),
                    ("Bring Forward", ActionId::BringForward),
                    ("Send Backward", ActionId::SendBackward),
                    ("Send to Back", ActionId::SendToBack),
                ] {
                    if item(ui, label, self.accelerator(action)) {
                        ui.close_menu();
                        self.dispatch_action(action);
                    }
                }
            });
        });

        ui.menu_button(RichText::new("View").color(TEXT_MUTED), |ui| {
            let mut studio = self.studio_mode;
            if crate::controls::check(ui, &mut studio, "Studio Mode")
                .clicked()
            {
                ui.close_menu();
                self.toggle_studio_mode();
            }
            let mut stats = self.show_performance;
            if crate::controls::check(ui, &mut stats, "Performance Stats").clicked() {
                self.show_performance = stats;
                ui.close_menu();
            }
            if item(
                ui,
                "Full Screen",
                self.accelerator(ActionId::ToggleFullscreen),
            ) {
                ui.close_menu();
                self.dispatch_action(ActionId::ToggleFullscreen);
            }
            ui.separator();
            if ui.button("Reset Panel Layout").clicked() {
                ui.close_menu();
                self.dock_state = crate::dock::create_default_live_layout();
            }
        });

        ui.menu_button(RichText::new("Tools").color(TEXT_MUTED), |ui| {
            if ui.button("Auto-Configuration Wizard…").clicked() {
                ui.close_menu();
                self.wizard.is_open = true;
            }
            if ui.button("Remote Control API…").clicked() {
                ui.close_menu();
                self.show_settings = true;
                self.settings_tab = crate::app::SettingsTab::Remote;
            }
        });

        ui.menu_button(RichText::new("Help").color(TEXT_MUTED), |ui| {
            if ui.button("Keyboard Shortcuts").clicked() {
                ui.close_menu();
                self.show_settings = true;
                self.settings_tab = crate::app::SettingsTab::Hotkeys;
            }
            if ui.button("About Zenocast").clicked() {
                ui.close_menu();
                self.chrome.show_about = true;
            }
        });
    }

    /// Bottom status bar with real engine and output information.
    pub fn draw_status_bar(&mut self, ctx: &Context) {
        TopBottomPanel::bottom("zc_status_bar")
            .exact_height(26.0)
            .frame(
                Frame::new()
                    .fill(SURFACE_0)
                    .inner_margin(Margin::symmetric(12, 0))
                    .stroke(Stroke::new(1.0_f32, BORDER)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let small = |t: String, c: Color32| RichText::new(t).size(11.5).color(c);
                    let (state, color) = if self.is_streaming {
                        ("Streaming", RED_LIVE)
                    } else if self.is_recording {
                        ("Recording", RED_LIVE)
                    } else if self.outputs.is_finalizing() {
                        ("Finishing recording…", theme::AMBER_WARN)
                    } else {
                        ("Ready", GREEN_OK)
                    };
                    status_dot(ui, color);
                    ui.label(small(state.into(), TEXT_MUTED));
                    sep(ui);
                    let (w, h) = self.output_dimensions();
                    ui.label(small(
                        format!("{w}×{h} · {:.0} fps", self.project.settings.video.fps),
                        TEXT_MUTED,
                    ));
                    sep(ui);
                    ui.label(small(
                        format!("Render {:.0} fps", self.chrome.render_fps),
                        TEXT_FAINT,
                    ));
                    if let Some(st) = self
                        .outputs
                        .streaming_stats()
                        .or_else(|| self.outputs.recording_stats())
                    {
                        sep(ui);
                        ui.label(small(
                            format!(
                                "{:.0} kb/s · {:.1}% dropped · {:.2}×",
                                st.bitrate_kbps,
                                st.dropped_percent(),
                                st.speed
                            ),
                            if st.dropped_percent() > 1.0 {
                                theme::AMBER_WARN
                            } else {
                                TEXT_FAINT
                            },
                        ));
                    }
                    if let Some((msg, time)) = &self.source_warning_message {
                        if time.elapsed().as_secs_f32() < 4.0 {
                            sep(ui);
                            ui.label(small(msg.clone(), theme::AMBER_WARN));
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(small(format!("v{}", env!("CARGO_PKG_VERSION")), TEXT_FAINT));
                        sep(ui);
                        if zeno_output::find_ffmpeg().is_some() {
                            ui.label(small(
                                crate::outputs::resolve_encoder(
                                    &self.project.settings.output.encoder_kind,
                                )
                                .display_name()
                                .to_string(),
                                TEXT_FAINT,
                            ));
                        } else {
                            ui.label(small("FFmpeg not found".into(), theme::AMBER_WARN))
                                .on_hover_text(
                                    "Recording and streaming need FFmpeg on your PATH \
                                     (or set ZENOCAST_FFMPEG).",
                                );
                        }
                        if let Some(addr) = self.remote_api_address() {
                            sep(ui);
                            ui.label(small(format!("API {addr}"), TEXT_FAINT))
                                .on_hover_text(
                                    "Remote control API (Stream Deck, Companion, scripts)",
                                );
                        }
                    });
                });
            });
    }

    /// Floating performance card (View › Performance Stats).
    pub fn draw_performance_overlay(&mut self, ctx: &Context) {
        if !self.show_performance {
            return;
        }
        let sources = self.source_registry.read().count();
        let stats = self
            .outputs
            .streaming_stats()
            .or_else(|| self.outputs.recording_stats());
        egui::Area::new(egui::Id::new("zc_perf"))
            .anchor(Align2::RIGHT_TOP, vec2(-16.0, 56.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(theme::SURFACE_2)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(220.0);
                        let row = |ui: &mut Ui, k: &str, v: String| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(k).size(12.0).color(TEXT_MUTED));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(v).size(12.0).color(TEXT));
                                });
                            });
                        };
                        let fps = self.chrome.render_fps.max(0.01);
                        row(ui, "Render", format!("{fps:.0} fps"));
                        row(ui, "Frame time", format!("{:.1} ms", 1000.0 / fps));
                        row(ui, "Sources", sources.to_string());
                        row(ui, "Audio channels", self.audio_channels.len().to_string());
                        if let Some(st) = stats {
                            row(ui, "Encoder", format!("{:.0} fps · {:.2}×", st.encode_fps, st.speed));
                            row(ui, "Bitrate", format!("{:.0} kb/s", st.bitrate_kbps));
                            row(ui, "Dropped", format!("{:.1}%", st.dropped_percent()));
                        }
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    /// Confirmation prompt and About window.
    pub fn draw_chrome_dialogs(&mut self, ctx: &Context) {
        self.chrome.import_report.show(ctx);
        if let Some(action) = self.chrome.confirm {
            let (title, body, confirm) = match action {
                ConfirmAction::NewProject => (
                    "Discard unsaved changes?",
                    "Starting a new project will discard the changes to this one.".to_string(),
                    "Discard & Create",
                ),
                ConfirmAction::OpenProject => (
                    "Discard unsaved changes?",
                    "Opening another project will discard the changes to this one.".to_string(),
                    "Discard & Open",
                ),
                ConfirmAction::RestoreAutosave => (
                    "Restore your last session?",
                    "Zenocast didn't close properly last time. An autosave of your show is \
                     available."
                        .to_string(),
                    "Restore",
                ),
                ConfirmAction::Quit => {
                    let mut parts = Vec::new();
                    if self.is_streaming {
                        parts.push("end the live stream");
                    }
                    if self.is_recording {
                        parts.push("stop and save the recording");
                    }
                    if self.project_dirty() {
                        parts.push("discard unsaved project changes");
                    }
                    (
                        "Quit Zenocast?",
                        format!("Quitting now will {}.", parts.join(", ")),
                        "Quit",
                    )
                }
            };
            let mut result: Option<bool> = None;
            modal_backdrop(ctx);
            egui::Window::new(title)
            // Above the modal backdrop, which would otherwise take focus and clicks.
            .order(egui::Order::Foreground)
                .id(egui::Id::new("zc_confirm"))
                .collapsible(false)
                .resizable(false)
                .title_bar(false)
                .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .fixed_size(vec2(380.0, 0.0))
                .show(ctx, |ui| {
                    ui.label(RichText::new(title).font(strong(16.0)).color(TEXT));
                    ui.add_space(6.0);
                    ui.label(RichText::new(body).color(TEXT_MUTED));
                    ui.add_space(16.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::button::Button::new(confirm)
                            .danger()
                            .show(ui)
                            .clicked()
                        {
                            result = Some(true);
                        }
                        if crate::button::Button::new("Cancel")
                            .secondary()
                            .show(ui)
                            .clicked()
                        {
                            result = Some(false);
                        }
                    });
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        result = Some(false);
                    }
                });
            if let Some(ok) = result {
                self.chrome.confirm = None;
                if ok {
                    match action {
                        ConfirmAction::NewProject => self.new_project_now(),
                        ConfirmAction::OpenProject => self.spawn_pick(PickPurpose::OpenProject),
                        ConfirmAction::Quit => {
                            self.chrome.quit_confirmed = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        ConfirmAction::RestoreAutosave => {
                            if let Some(path) = self.chrome.recovery.take() {
                                match crate::project::Project::load_from_file(&path) {
                                    Ok(project) => {
                                        self.reset_to_project(project);
                                        self.chrome.saved_snapshot = Some(String::new());
                                        self.toasts.success(
                                            "Session restored",
                                            Some("Save it to keep the changes".into()),
                                        );
                                    }
                                    Err(e) => self.toasts.error(
                                        "Could not restore the autosave",
                                        Some(e.to_string()),
                                    ),
                                }
                            }
                        }
                    }
                } else if action == ConfirmAction::RestoreAutosave {
                    self.chrome.recovery = None;
                    crate::project::Autosaver::clear_crash_recovery(
                        &crate::preferences::autosave_dir(),
                    );
                }
            }
        }

        if self.chrome.show_about {
            let mut open = true;
            egui::Window::new("About Zenocast")
                .collapsible(false)
                .resizable(false)
                .open(&mut open)
                .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .fixed_size(vec2(360.0, 0.0))
                .show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(6.0);
                        brand_mark_sized(ui, 56.0);
                        ui.add_space(8.0);
                        ui.label(RichText::new("Zenocast").font(strong(20.0)).color(TEXT));
                        ui.label(
                            RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(
                                "Live production and motion graphics in one studio. \
                                 What you edit is what goes on air.",
                            )
                            .color(TEXT_MUTED),
                        );
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new("Inter typeface © The Inter Project Authors (OFL 1.1)")
                                .size(11.0)
                                .color(TEXT_FAINT),
                        );
                    });
                });
            if !open {
                self.chrome.show_about = false;
            }
        }
    }
}

/// Dims everything behind a modal.
pub fn modal_backdrop(ctx: &Context) {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new("zc_modal_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, theme::MODAL_SCRIM);
        });
}

fn sep(ui: &mut Ui) {
    ui.label(RichText::new("·").color(TEXT_FAINT));
}

fn status_dot(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 3.5, color);
}

fn on_air_pill(ui: &mut Ui, label: &str, time: &str, color: Color32, blink: bool) {
    let text = format!("{label}  {time}");
    let galley = ui.painter().layout_no_wrap(text, strong(11.5), TEXT);
    let size = galley.size() + vec2(30.0, 10.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same((size.y / 2.0) as u8),
        theme::with_alpha(color, 40),
        Stroke::new(1.0_f32, theme::with_alpha(color, 150)),
        egui::StrokeKind::Inside,
    );
    let dot = egui::pos2(rect.min.x + 11.0, rect.center().y);
    ui.painter().circle_filled(
        dot,
        4.0,
        if blink {
            color
        } else {
            theme::with_alpha(color, 90)
        },
    );
    ui.painter().galley(
        egui::pos2(rect.min.x + 20.0, rect.center().y - galley.size().y / 2.0),
        galley,
        TEXT,
    );
}

fn brand_texture(ctx: &Context) -> egui::TextureHandle {
    let id = egui::Id::new("zc_brand_mark");
    if let Some(h) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return h;
    }
    let img = image::load_from_memory(include_bytes!("../../../assets/icon.png"))
        .map(|i| i.to_rgba8())
        .unwrap_or_else(|_| image::RgbaImage::new(1, 1));
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    let handle = ctx.load_texture("zc_brand_mark", color, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, handle.clone()));
    handle
}

fn brand_mark(ui: &mut Ui) {
    brand_mark_sized(ui, 24.0);
}

fn brand_mark_sized(ui: &mut Ui, size: f32) {
    let tex = brand_texture(ui.ctx());
    ui.add(egui::Image::new(&tex).fit_to_exact_size(vec2(size, size)));
}

/// Opens a folder in the platform file manager.
pub fn open_in_file_manager(path: &std::path::Path) -> Result<(), String> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}
