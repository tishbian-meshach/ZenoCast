//! Modal dialog presenting an import summary report for PSD and Lottie assets.

use egui::{Align, Layout, RichText, ScrollArea, Window};
use zeno_import::report::ImportReport;

use crate::theme::{ACCENT, AMBER_WARN, GRID_UNIT, RED_LIVE, TEXT, TEXT_MUTED};

/// State for the Import Report modal dialog.
#[derive(Debug, Clone, Default)]
pub struct ImportReportDialog {
    /// Whether the dialog is currently visible.
    pub is_open: bool,
    /// The report being viewed.
    pub report: Option<ImportReport>,
}

impl ImportReportDialog {
    /// Opens the dialog with the provided report.
    pub fn open(&mut self, report: ImportReport) {
        self.report = Some(report);
        self.is_open = true;
    }

    /// Closes the dialog.
    pub fn close(&mut self) {
        self.is_open = false;
        self.report = None;
    }

    /// Renders the modal window if `is_open`. Returns `true` if accepted/confirmed.
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        if !self.is_open {
            return false;
        }

        let mut accepted = false;
        let mut close_requested = false;

        if let Some(report) = &self.report {
            crate::chrome::modal_backdrop(ctx);
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                close_requested = true;
            }
            Window::new("Import report")
            // Above the modal backdrop, which would otherwise take focus and clicks.
            .order(egui::Order::Foreground)
                .id(egui::Id::new("zc_import_report"))
                .collapsible(false)
                .resizable(false)
                .title_bar(false)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .min_width(520.0)
                .max_width(520.0)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new("Import report")
                            .font(crate::theme::strong(17.0))
                            .color(TEXT),
                    );
                    ui.spacing_mut().item_spacing = egui::vec2(GRID_UNIT, GRID_UNIT);

                    // Header: File name and importer badge
                    ui.horizontal(|ui| {
                                                ui.label(RichText::new(&report.file_name).font(crate::theme::strong(15.0)).color(TEXT));
                        ui.label(
                            RichText::new(&report.importer)
                                .color(TEXT_MUTED)
                                .size(12.0),
                        );
                    });

                    ui.separator();

                    // Summary statistics
                    ui.horizontal(|ui| {
                        let status_color = if report.success && !report.has_issues() {
                            TEXT
                        } else if report.success {
                            AMBER_WARN
                        } else {
                            RED_LIVE
                        };

                        let status_text = if report.success && !report.has_issues() {
                            "Imported cleanly"
                        } else if report.success {
                            "Imported with warnings"
                        } else {
                            "Import failed"
                        };

                        ui.label(RichText::new(status_text).color(status_color).strong());
                        ui.separator();
                        ui.label(
                            RichText::new(format!("Layers: {}", report.imported_layers))
                                .color(TEXT),
                        );
                        ui.label(
                            RichText::new(format!("Groups: {}", report.groups_count))
                                .color(TEXT_MUTED),
                        );
                        ui.label(
                            RichText::new(format!("Bindings: {}", report.bindings_created.len()))
                                .color(ACCENT),
                        );
                    });

                    // Scrollable report details
                    ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                        if !report.bindings_created.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new("Data bindings created").color(ACCENT).strong());
                            for (layer_name, path) in &report.bindings_created {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(layer_name.to_string()).color(TEXT));
                                    ui.label(RichText::new(path.to_string()).color(TEXT_MUTED));
                                });
                            }
                        }

                        if !report.unsupported_features.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new("Unsupported or substituted").color(AMBER_WARN).strong());
                            for feature in &report.unsupported_features {
                                ui.label(RichText::new(feature.to_string()).color(AMBER_WARN));
                            }
                        }

                        if !report.warnings.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new("Warnings").color(TEXT_MUTED).strong());
                            for warn in &report.warnings {
                                ui.label(RichText::new(warn.to_string()).color(TEXT_MUTED));
                            }
                        }

                        if !report.has_issues() && report.bindings_created.is_empty() {
                            ui.add_space(8.0);
                            ui.label(RichText::new("Shapes, transforms and timing imported with no warnings.").color(TEXT));
                        }
                    });

                    ui.separator();

                    // Footer action buttons
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::button::Button::new("Done").primary().show(ui).clicked()
                        {
                            accepted = true;
                            close_requested = true;
                        }
                    });
                });
        }

        if close_requested {
            self.close();
        }

        accepted
    }
}
