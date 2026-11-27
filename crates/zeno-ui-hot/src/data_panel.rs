//! Control Room: a production desk for live shows.
//!
//! One-click scene tiles (wired to the real project scenes and transitions), on-air controls,
//! a match scoreboard, output status, and an editor for the live data store that text
//! sources and the remote control API read from. Text sources containing
//! `{match.team1.score}` style placeholders update on air as soon as a value changes here.

use egui::{vec2, Align, Align2, CornerRadius, Frame, Layout, Margin, RichText, Sense, Stroke, Ui};

use crate::app::ZenocastApp;
use crate::button::Button;
use crate::icon::{paint_lucide_icon, IconButton, IconKind};
use crate::theme::{
    self, strong, text_field, ACCENT, BORDER, GREEN_OK, RED_LIVE, SURFACE_1, SURFACE_2, SURFACE_3,
    TEXT, TEXT_FAINT, TEXT_MUTED,
};

/// UI state for the Control Room.
#[derive(Debug, Default)]
pub struct DataPanelState {
    /// Key being added in the live data editor.
    pub new_key: String,
    /// Value being added in the live data editor.
    pub new_value: String,
    /// Filter for the live data list.
    pub filter: String,
    /// In-progress edits of existing values, keyed by path.
    pub edits: std::collections::HashMap<String, String>,
    /// Spreadsheet feed runtime state.
    pub feed: crate::data_feed::FeedState,
}

/// Data keys used by the scoreboard.
pub const TEAM1_NAME: &str = "match.team1.name";
pub const TEAM2_NAME: &str = "match.team2.name";
pub const TEAM1_SCORE: &str = "match.team1.score";
pub const TEAM2_SCORE: &str = "match.team2.score";
pub const MATCH_TITLE: &str = "match.title";

const GAP: f32 = 12.0;

/// Parses operator input: integers stay numeric so `+1` buttons and APIs keep working.
fn parse_value(raw: String) -> zeno_data::DataValue {
    raw.trim()
        .parse::<i64>()
        .map(zeno_data::DataValue::from)
        .unwrap_or_else(|_| zeno_data::DataValue::from(raw))
}

/// A bordered panel used for every Control Room block.
fn panel() -> Frame {
    Frame::new()
        .fill(SURFACE_1)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
}

/// Section heading with optional trailing content.
fn heading(ui: &mut Ui, title: &str, trailing: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        theme::section_label(ui, title);
        ui.with_layout(Layout::right_to_left(Align::Center), trailing);
    });
    ui.add_space(8.0);
}

fn info_hint(ui: &mut Ui, text: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    paint_lucide_icon(
        ui.painter(),
        IconKind::Info,
        r,
        Stroke::new(1.5_f32, if resp.hovered() { TEXT } else { TEXT_FAINT }),
    );
    resp.on_hover_text(text);
}

fn status_dot(ui: &mut Ui, color: egui::Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, color);
}

impl ZenocastApp {
    /// Draws the Control Room mode.
    pub fn draw_control_room(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(28, 24))
                    .show(ui, |ui| {
                        let total = ui.available_width();
                        let side_w = (total * 0.27).clamp(300.0, 380.0);
                        let main_w = (total - side_w - 20.0).max(360.0);
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui_with_layout(
                                vec2(main_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(main_w);
                                    self.control_room_header(ui);
                                    ui.add_space(22.0);
                                    self.control_room_scenes(ui, main_w);
                                    ui.add_space(22.0);
                                    self.control_room_scoreboard(ui, main_w);
                                    ui.add_space(22.0);
                                    self.control_room_graphics(ui);
                                },
                            );
                            ui.add_space(20.0);
                            ui.allocate_ui_with_layout(
                                vec2(side_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(side_w);
                                    self.control_room_output(ui);
                                    ui.add_space(14.0);
                                    self.control_room_data(ui);
                                    ui.add_space(14.0);
                                    self.control_room_feed(ui);
                                    ui.add_space(14.0);
                                    self.control_room_remote(ui);
                                },
                            );
                        });
                    });
            });
    }

    fn program_scene_name(&self) -> String {
        self.project
            .active_scene_id
            .as_ref()
            .and_then(|id| self.project.scenes.iter().find(|s| &s.id == id))
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "No scene".into())
    }

    fn control_room_header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Control Room").font(strong(22.0)).color(TEXT));
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let live = self.is_streaming || self.is_recording;
                    status_dot(ui, if live { RED_LIVE } else { TEXT_FAINT });
                    ui.label(
                        RichText::new(format!("Program  ·  {}", self.program_scene_name()))
                            .color(TEXT_MUTED),
                    );
                });
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let live_label = match self.outputs.streaming_elapsed() {
                    Some(t) => format!("End Stream  {}", crate::outputs::format_hms(t)),
                    None => "Go Live".into(),
                };
                let live = Button::new(live_label).icon(IconKind::Radio).height(38.0);
                let live = if self.is_streaming {
                    live.danger()
                } else {
                    live.primary()
                };
                if live.show(ui).clicked() {
                    self.toggle_streaming();
                }
                let rec_label = match self.outputs.recording_elapsed() {
                    Some(t) => format!("Stop  {}", crate::outputs::format_hms(t)),
                    None => "Record".into(),
                };
                let rec = Button::new(rec_label).icon(IconKind::Record).height(38.0);
                let rec = if self.is_recording {
                    rec.danger()
                } else {
                    rec.secondary()
                };
                if rec.show(ui).clicked() {
                    self.toggle_recording();
                }
            });
        });
    }

    fn control_room_scenes(&mut self, ui: &mut Ui, width: f32) {
        let hint = if self.studio_mode {
            format!(
                "Click a scene to take it live with {}",
                self.active_transition_kind
            )
        } else {
            "Click a scene to switch instantly".to_string()
        };
        heading(ui, "Scenes", |ui| {
            ui.label(RichText::new(hint).size(11.5).color(TEXT_FAINT));
        });

        let cols = (((width + GAP) / (220.0 + GAP)).floor().clamp(1.0, 6.0) as usize)
            .min(self.project.scenes.len().max(1));
        let tile_w = (width - GAP * (cols as f32 - 1.0)) / cols as f32;
        let tile_h = 104.0;
        let scenes: Vec<(usize, String, String, usize)> = self
            .project
            .scenes
            .iter()
            .enumerate()
            .map(|(i, s)| (i, s.id.clone(), s.name.clone(), s.sources.len()))
            .collect();

        let mut take: Option<String> = None;
        for row in scenes.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for (index, id, name, count) in row {
                    let on_program = self.project.active_scene_id.as_deref() == Some(id.as_str());
                    let on_preview = self.studio_mode
                        && !on_program
                        && self.project.preview_scene_id.as_deref() == Some(id.as_str());
                    let (rect, resp) = ui.allocate_exact_size(vec2(tile_w, tile_h), Sense::click());
                    let hovered = resp.hovered();
                    let (fill, stroke) = if on_program {
                        (SURFACE_2, Stroke::new(1.5_f32, RED_LIVE))
                    } else if on_preview {
                        (SURFACE_2, Stroke::new(1.5_f32, GREEN_OK))
                    } else if hovered {
                        (SURFACE_3, Stroke::new(1.0_f32, theme::BORDER_STRONG))
                    } else {
                        (SURFACE_2, Stroke::new(1.0_f32, BORDER))
                    };
                    let p = ui.painter();
                    p.rect(
                        rect,
                        CornerRadius::same(10),
                        fill,
                        stroke,
                        egui::StrokeKind::Inside,
                    );

                    // Number chip (scenes are also switchable with their number keys).
                    let chip =
                        egui::Rect::from_min_size(rect.min + vec2(14.0, 14.0), vec2(22.0, 22.0));
                    p.rect_filled(chip, CornerRadius::same(6), SURFACE_3);
                    p.text(
                        chip.center(),
                        Align2::CENTER_CENTER,
                        format!("{}", index + 1),
                        strong(11.5),
                        TEXT_MUTED,
                    );

                    if on_program || on_preview {
                        let (label, color) = if on_program {
                            ("ON AIR", RED_LIVE)
                        } else {
                            ("PREVIEW", GREEN_OK)
                        };
                        let g = p.layout_no_wrap(label.into(), strong(10.0), TEXT);
                        let pill = egui::Rect::from_min_size(
                            egui::pos2(rect.max.x - g.size().x - 30.0, rect.min.y + 14.0),
                            g.size() + vec2(16.0, 8.0),
                        );
                        p.rect_filled(pill, CornerRadius::same(11), color);
                        p.galley(pill.min + vec2(8.0, 4.0), g, TEXT);
                    } else if hovered {
                        p.text(
                            egui::pos2(rect.max.x - 14.0, rect.min.y + 25.0),
                            Align2::RIGHT_CENTER,
                            "Take live",
                            strong(11.5),
                            ACCENT,
                        );
                    }

                    p.text(
                        egui::pos2(rect.min.x + 14.0, rect.max.y - 36.0),
                        Align2::LEFT_CENTER,
                        name,
                        strong(16.0),
                        TEXT,
                    );
                    p.text(
                        egui::pos2(rect.min.x + 14.0, rect.max.y - 16.0),
                        Align2::LEFT_CENTER,
                        format!("{count} source{}", if *count == 1 { "" } else { "s" }),
                        egui::FontId::proportional(12.0),
                        TEXT_MUTED,
                    );
                    if resp.clicked() {
                        take = Some(id.clone());
                    }
                }
            });
            ui.add_space(GAP);
        }
        if let Some(id) = take {
            self.take_scene_live(&id);
        }
    }

    fn control_room_scoreboard(&mut self, ui: &mut Ui, width: f32) {
        let mut reset = false;
        let mut swap = false;
        let mut sample = false;
        heading(ui, "Match", |ui| {
            if Button::new("Load sample")
                .ghost()
                .height(26.0)
                .show(ui)
                .clicked()
            {
                sample = true;
            }
            if IconButton::new(IconKind::RotateCcw)
                .ghost(true)
                .tooltip("Reset scores to 0")
                .show(ui)
                .clicked()
            {
                reset = true;
            }
            if IconButton::new(IconKind::Swap)
                .ghost(true)
                .tooltip("Swap sides")
                .show(ui)
                .clicked()
            {
                swap = true;
            }
            info_hint(
                ui,
                "Show these on air with placeholders in any Text source, e.g. \
                 {match.team1.name} {match.team1.score} : {match.team2.score} {match.team2.name}",
            );
        });

        panel().show(ui, |ui| {
            let inner = width - 32.0;
            ui.set_width(inner);
            ui.vertical_centered(|ui| {
                let mut title = self
                    .data_store
                    .get(MATCH_TITLE)
                    .map(|v| v.to_display_string())
                    .unwrap_or_default();
                if ui
                    .add(
                        text_field(&mut title, (inner * 0.55).min(520.0))
                            .hint_text("Match title")
                            .horizontal_align(Align::Center),
                    )
                    .changed()
                {
                    self.data_store.set(MATCH_TITLE, title);
                }
            });
            ui.add_space(18.0);

            let center_w = 48.0;
            let team_w = (inner - center_w) / 2.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                self.team_column(ui, team_w, TEAM1_NAME, TEAM1_SCORE, "Home");
                ui.allocate_ui_with_layout(
                    vec2(center_w, 120.0),
                    Layout::top_down(Align::Center),
                    |ui| {
                        ui.add_space(58.0);
                        ui.label(RichText::new(":").font(strong(40.0)).color(TEXT_FAINT));
                    },
                );
                self.team_column(ui, team_w, TEAM2_NAME, TEAM2_SCORE, "Away");
            });
        });

        if reset {
            self.data_store.set(TEAM1_SCORE, 0_i64);
            self.data_store.set(TEAM2_SCORE, 0_i64);
        }
        if swap {
            for (a, b) in [(TEAM1_NAME, TEAM2_NAME), (TEAM1_SCORE, TEAM2_SCORE)] {
                let (va, vb) = (self.data_store.get(a), self.data_store.get(b));
                if let Some(v) = vb {
                    self.data_store.set(a, v);
                }
                if let Some(v) = va {
                    self.data_store.set(b, v);
                }
            }
        }
        if sample {
            let roster = zeno_data::RosterManager::new();
            roster.sync_to_data_store(&roster.default_match(), &self.data_store);
            self.toasts.info("Sample match loaded into live data");
        }
    }

    fn team_column(
        &mut self,
        ui: &mut Ui,
        w: f32,
        name_key: &str,
        score_key: &str,
        fallback: &str,
    ) {
        ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Center), |ui| {
            ui.set_width(w);
            let mut name = self
                .data_store
                .get(name_key)
                .map(|v| v.to_display_string())
                .unwrap_or_else(|| fallback.to_string());
            if ui
                .add(
                    text_field(&mut name, (w - 24.0).min(360.0))
                        .font(strong(16.0))
                        .horizontal_align(Align::Center),
                )
                .changed()
            {
                self.data_store.set(name_key, name);
            }
            ui.add_space(14.0);
            let score = self
                .data_store
                .get(score_key)
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let btn = 48.0;
            let score_w = 110.0;
            let row_w = btn * 2.0 + score_w + 24.0;
            ui.allocate_ui_with_layout(
                vec2(row_w, btn),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    if IconButton::new(IconKind::Minus)
                        .size(vec2(btn, btn))
                        .icon_size(vec2(20.0, 20.0))
                        .enabled(score > 0)
                        .tooltip("−1")
                        .show(ui)
                        .clicked()
                    {
                        self.data_store.set(score_key, (score - 1).max(0));
                    }
                    ui.add_sized(
                        vec2(score_w, btn),
                        egui::Label::new(
                            RichText::new(score.to_string())
                                .font(strong(48.0))
                                .color(TEXT),
                        ),
                    );
                    if IconButton::new(IconKind::Plus)
                        .size(vec2(btn, btn))
                        .icon_size(vec2(20.0, 20.0))
                        .color(ACCENT)
                        .tooltip("+1")
                        .show(ui)
                        .clicked()
                    {
                        self.data_store.set(score_key, score + 1);
                    }
                },
            );
        });
    }

    fn control_room_output(&mut self, ui: &mut Ui) {
        heading(ui, "Output", |_| {});
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let row = |ui: &mut Ui, label: &str, value: String, color: egui::Color32| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).color(TEXT_MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(value).color(color));
                    });
                });
            };
            row(ui, "Program", self.program_scene_name(), TEXT);
            match self.outputs.streaming_elapsed() {
                Some(t) => row(
                    ui,
                    "Stream",
                    format!("Live  {}", crate::outputs::format_hms(t)),
                    RED_LIVE,
                ),
                None => row(ui, "Stream", "Offline".into(), TEXT_FAINT),
            }
            match self.outputs.recording_elapsed() {
                Some(t) => row(ui, "Recording", crate::outputs::format_hms(t), RED_LIVE),
                None => row(ui, "Recording", "Off".into(), TEXT_FAINT),
            }
            if let Some(st) = self
                .outputs
                .streaming_stats()
                .or_else(|| self.outputs.recording_stats())
            {
                row(ui, "Bitrate", format!("{:.0} kb/s", st.bitrate_kbps), TEXT);
                row(
                    ui,
                    "Dropped",
                    format!("{:.1}%", st.dropped_percent()),
                    if st.dropped_percent() > 1.0 {
                        theme::AMBER_WARN
                    } else {
                        TEXT
                    },
                );
            }
        });
    }

    fn control_room_data(&mut self, ui: &mut Ui) {
        heading(ui, "Live data", |ui| {
            info_hint(
                ui,
                "Values here fill {placeholders} in Text sources and update on air instantly. \
                 Scripts and Stream Deck can read and write them through the remote API.",
            );
        });
        panel().show(ui, |ui| {
            let w = ui.available_width();
            ui.set_width(w);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_lucide_icon(
                    ui.painter(),
                    IconKind::Search,
                    r,
                    Stroke::new(1.5_f32, TEXT_FAINT),
                );
                ui.add(
                    text_field(&mut self.data_panel_state.filter, ui.available_width())
                        .hint_text("Filter"),
                );
            });
            ui.add_space(8.0);

            let filter = self.data_panel_state.filter.trim().to_lowercase();
            let mut entries: Vec<(String, String)> = self
                .data_store
                .to_snapshot()
                .values
                .iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        zeno_data::DataValue::from_json(v).to_display_string(),
                    )
                })
                .filter(|(k, _)| filter.is_empty() || k.to_lowercase().contains(&filter))
                .collect();
            entries.sort();

            if entries.is_empty() {
                ui.add_space(8.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No values yet").color(TEXT_FAINT));
                });
                ui.add_space(8.0);
            }
            let key_w = (w * 0.44).max(110.0);
            for (key, value) in entries {
                ui.horizontal(|ui| {
                    let (kr, kresp) = ui.allocate_exact_size(vec2(key_w, 30.0), Sense::hover());
                    let shown = if key.chars().count() > 26 {
                        format!("{}…", key.chars().take(25).collect::<String>())
                    } else {
                        key.clone()
                    };
                    ui.painter().text(
                        kr.left_center(),
                        Align2::LEFT_CENTER,
                        shown,
                        egui::FontId::proportional(12.5),
                        TEXT_MUTED,
                    );
                    kresp.on_hover_text(format!("Use {{{key}}} in a Text source"));
                    let edit = self
                        .data_panel_state
                        .edits
                        .entry(key.clone())
                        .or_insert_with(|| value.clone());
                    let resp = ui.add(text_field(edit, ui.available_width()));
                    if resp.lost_focus() {
                        let new = edit.clone();
                        self.data_panel_state.edits.remove(&key);
                        if new != value {
                            self.data_store.set(key.clone(), parse_value(new));
                        }
                    } else if !resp.has_focus() {
                        *edit = value.clone();
                    }
                });
            }

            ui.add_space(10.0);
            let (line, _) = ui.allocate_exact_size(vec2(w, 1.0), Sense::hover());
            ui.painter().rect_filled(line, CornerRadius::ZERO, BORDER);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let add_w = 30.0;
                let field_w =
                    (ui.available_width() - add_w - 2.0 * ui.spacing().item_spacing.x - 12.0) / 2.0;
                ui.add(
                    text_field(&mut self.data_panel_state.new_key, field_w).hint_text("new.key"),
                );
                ui.add(
                    text_field(&mut self.data_panel_state.new_value, field_w).hint_text("Value"),
                );
                let key = self.data_panel_state.new_key.trim().to_string();
                if IconButton::new(IconKind::Plus)
                    .size(vec2(add_w, 30.0))
                    .enabled(!key.is_empty())
                    .tooltip("Add value")
                    .show(ui)
                    .clicked()
                {
                    let raw = std::mem::take(&mut self.data_panel_state.new_value);
                    self.data_store.set(key, parse_value(raw));
                    self.data_panel_state.new_key.clear();
                }
            });
        });
    }

    fn control_room_graphics(&mut self, ui: &mut Ui) {
        use zeno_core::LifecyclePhase;
        let has_source = self
            .project
            .scenes
            .iter()
            .flat_map(|s| &s.sources)
            .any(|d| d.kind == crate::project::SourceKind::ArxOverlay);
        let phase = self.overlay_phase();
        heading(ui, "Graphics", |ui| {
            info_hint(
                ui,
                "Play In runs the overlay's In range, then holds its Loop range on air. \
                 Play Out runs the Out range and hides it. Edit the ranges on the Overlay \
                 Editor timeline.",
            );
        });
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(8), SURFACE_2);
                paint_lucide_icon(
                    ui.painter(),
                    IconKind::PenTool,
                    r.shrink(9.0),
                    Stroke::new(1.5_f32, TEXT_MUTED),
                );
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(&self.overlay_editor.name)
                            .font(strong(14.0))
                            .color(TEXT),
                    );
                    let (text, color) = match phase {
                        None => ("Follows the editor playhead", TEXT_MUTED),
                        Some(LifecyclePhase::Hidden) => ("Hidden", TEXT_MUTED),
                        Some(LifecyclePhase::In) => ("Playing in", ACCENT),
                        Some(LifecyclePhase::Loop) => ("On air", RED_LIVE),
                        Some(LifecyclePhase::Out) => ("Playing out", theme::AMBER_WARN),
                    };
                    ui.horizontal(|ui| {
                        status_dot(ui, color);
                        ui.label(RichText::new(text).size(12.5).color(color));
                    });
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let showing = matches!(
                        phase,
                        Some(LifecyclePhase::In) | Some(LifecyclePhase::Loop)
                    );
                    if Button::new("Play Out")
                        .secondary()
                        .enabled(showing)
                        .show(ui)
                        .clicked()
                    {
                        self.overlay_play_out();
                    }
                    if Button::new("Play In")
                        .primary()
                        .icon(IconKind::Play)
                        .enabled(!showing)
                        .show(ui)
                        .clicked()
                    {
                        self.overlay_play_in();
                    }
                    if phase.is_some()
                        && IconButton::new(IconKind::RotateCcw)
                            .ghost(true)
                            .tooltip("Release: follow the editor playhead again")
                            .show(ui)
                            .clicked()
                    {
                        self.overlay_release_cue();
                    }
                });
            });
            if !has_source {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(
                        "Add a Motion Graphics source to a scene to show this overlay on air.",
                    )
                    .size(12.0)
                    .color(TEXT_FAINT),
                );
            }
        });
        if matches!(phase, Some(LifecyclePhase::In) | Some(LifecyclePhase::Out)) {
            ui.ctx().request_repaint();
        }
    }

    fn control_room_feed(&mut self, ui: &mut Ui) {
        use crate::data_feed::FeedStatus;
        heading(ui, "Spreadsheet feed", |ui| {
            info_hint(
                ui,
                "Column A holds the key (for example match.team1.score), column B the value. \
                 Saving the file updates the show within a second.",
            );
        });
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            let Some(path) = self.project.data_feed.clone() else {
                ui.label(
                    RichText::new("Run scores and titles from Excel or a CSV file.")
                        .size(12.5)
                        .color(TEXT_MUTED),
                );
                ui.add_space(8.0);
                if Button::new("Link spreadsheet…")
                    .secondary()
                    .icon(IconKind::Plug)
                    .show(ui)
                    .clicked()
                {
                    self.request_link_spreadsheet();
                }
                return;
            };
            let file = std::path::Path::new(&path)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_else(|| path.clone());
            let (color, detail) = match &self.data_panel_state.feed.status {
                FeedStatus::Synced { at, values } => {
                    let secs = at.elapsed().as_secs();
                    let ago = if secs < 2 {
                        "just now".to_string()
                    } else if secs < 120 {
                        format!("{secs} s ago")
                    } else {
                        format!("{} min ago", secs / 60)
                    };
                    (
                        GREEN_OK,
                        format!(
                            "{values} value{} · updated {ago}",
                            if *values == 1 { "" } else { "s" }
                        ),
                    )
                }
                FeedStatus::Error(e) => (theme::AMBER_WARN, e.clone()),
                FeedStatus::Idle => (TEXT_FAINT, "Waiting for the first read".into()),
            };
            ui.horizontal(|ui| {
                status_dot(ui, color);
                ui.add(
                    egui::Label::new(RichText::new(&file).font(strong(13.0)).color(TEXT))
                        .truncate(),
                )
                .on_hover_text(&path);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if IconButton::new(IconKind::X)
                        .ghost(true)
                        .tooltip("Unlink (values already applied are kept)")
                        .show(ui)
                        .clicked()
                    {
                        self.unlink_data_feed();
                    }
                    if IconButton::new(IconKind::RefreshCw)
                        .ghost(true)
                        .tooltip("Read the file again now")
                        .show(ui)
                        .clicked()
                    {
                        self.data_panel_state.feed.request_sync();
                    }
                });
            });
            ui.add_space(2.0);
            ui.label(RichText::new(detail).size(12.0).color(TEXT_MUTED));
        });
        if matches!(self.data_panel_state.feed.status, FeedStatus::Synced { .. }) {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    fn control_room_remote(&mut self, ui: &mut Ui) {
        heading(ui, "Remote control", |_| {});
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            match self.remote_api_address() {
                Some(addr) => {
                    let url = format!("http://{addr}");
                    ui.horizontal(|ui| {
                        status_dot(ui, GREEN_OK);
                        ui.label(RichText::new(&url).color(TEXT));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if IconButton::new(IconKind::Copy)
                                .ghost(true)
                                .tooltip("Copy address")
                                .show(ui)
                                .clicked()
                            {
                                ui.ctx().copy_text(url.clone());
                                self.toasts.info("Address copied");
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Stream Deck, Companion and scripts can switch scenes, start outputs and update live data.")
                            .size(12.0)
                            .color(TEXT_MUTED),
                    );
                }
                None => {
                    ui.horizontal(|ui| {
                        status_dot(ui, TEXT_FAINT);
                        ui.label(RichText::new("Off").color(TEXT_MUTED));
                    });
                }
            }
            ui.add_space(6.0);
            if ui.link(RichText::new("Configure").size(12.5)).clicked() {
                self.show_settings = true;
                self.settings_tab = crate::app::SettingsTab::Remote;
            }
        });
    }
}
