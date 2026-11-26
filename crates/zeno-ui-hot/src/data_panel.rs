//! Control Room: a production desk for live shows.
//!
//! Big one-click scene tiles (wired to the real project scenes and transitions), on-air
//! controls, a match scoreboard, and an editor for the live data store that text sources
//! and the remote control API read from. Text sources containing `{match.team1.score}`
//! style placeholders update on air as soon as a value changes here.

use egui::{vec2, Align, Align2, CornerRadius, Layout, RichText, Sense, Stroke, Ui};

use crate::app::ZenocastApp;
use crate::icon::IconKind;
use crate::theme::{
    self, strong, BORDER, GREEN_OK, RED_LIVE, SURFACE_2, SURFACE_3, TEXT, TEXT_FAINT, TEXT_MUTED,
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
}

/// Data keys used by the scoreboard.
pub const TEAM1_NAME: &str = "match.team1.name";
pub const TEAM2_NAME: &str = "match.team2.name";
pub const TEAM1_SCORE: &str = "match.team1.score";
pub const TEAM2_SCORE: &str = "match.team2.score";

/// Parses operator input: integers stay numeric so `+1` buttons and APIs keep working.
fn parse_value(raw: String) -> zeno_data::DataValue {
    raw.trim()
        .parse::<i64>()
        .map(zeno_data::DataValue::from)
        .unwrap_or_else(|_| zeno_data::DataValue::from(raw))
}

impl ZenocastApp {
    /// Draws the Control Room mode.
    pub fn draw_control_room(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(24, 20))
                    .show(ui, |ui| {
                        let total = ui.available_width();
                        let right_w = 340.0_f32.min(total * 0.34);
                        let left_w = (total - right_w - 24.0).max(320.0);
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui_with_layout(
                                vec2(left_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(left_w);
                                    self.control_room_header(ui);
                                    ui.add_space(18.0);
                                    self.control_room_scenes(ui);
                                    ui.add_space(18.0);
                                    self.control_room_scoreboard(ui);
                                },
                            );
                            ui.add_space(24.0);
                            ui.allocate_ui_with_layout(
                                vec2(right_w, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(right_w);
                                    self.control_room_data(ui);
                                },
                            );
                        });
                    });
            });
    }

    fn control_room_header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("Control Room").font(strong(20.0)).color(TEXT));
                let program = self
                    .project
                    .active_scene_id
                    .as_ref()
                    .and_then(|id| self.project.scenes.iter().find(|s| &s.id == id))
                    .map(|s| s.name.clone())
                    .unwrap_or_else(|| "—".into());
                ui.label(RichText::new(format!("On program: {program}")).color(TEXT_MUTED));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let live_label = match self.outputs.streaming_elapsed() {
                    Some(t) => format!("End Stream  {}", crate::outputs::format_hms(t)),
                    None => "Go Live".into(),
                };
                let live = crate::button::Button::new(live_label)
                    .icon(IconKind::Radio)
                    .height(38.0);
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
                let rec = crate::button::Button::new(rec_label)
                    .icon(IconKind::Record)
                    .height(38.0);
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

    fn control_room_scenes(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            theme::section_label(ui, "Scenes");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(if self.studio_mode {
                        format!("Click to take live with {}", self.active_transition_kind)
                    } else {
                        "Click to switch instantly".to_string()
                    })
                    .size(11.5)
                    .color(TEXT_FAINT),
                );
            });
        });
        ui.add_space(6.0);

        let tile_w = 200.0;
        let tile_h = 92.0;
        let cols = ((ui.available_width() + 10.0) / (tile_w + 10.0))
            .floor()
            .max(1.0) as usize;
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
                ui.spacing_mut().item_spacing.x = 10.0;
                for (index, id, name, count) in row {
                    let on_program = self.project.active_scene_id.as_deref() == Some(id.as_str());
                    let on_preview = self.studio_mode
                        && self.project.preview_scene_id.as_deref() == Some(id.as_str())
                        && !on_program;
                    let (rect, resp) = ui.allocate_exact_size(vec2(tile_w, tile_h), Sense::click());
                    let fill = if on_program {
                        theme::with_alpha(RED_LIVE, 36)
                    } else if resp.hovered() {
                        SURFACE_3
                    } else {
                        SURFACE_2
                    };
                    let stroke = if on_program {
                        Stroke::new(2.0_f32, RED_LIVE)
                    } else if on_preview {
                        Stroke::new(2.0_f32, GREEN_OK)
                    } else {
                        Stroke::new(1.0_f32, BORDER)
                    };
                    ui.painter().rect(
                        rect,
                        CornerRadius::same(10),
                        fill,
                        stroke,
                        egui::StrokeKind::Inside,
                    );
                    let p = ui.painter();
                    p.text(
                        rect.left_top() + vec2(14.0, 14.0),
                        Align2::LEFT_TOP,
                        format!("{}", index + 1),
                        strong(11.0),
                        TEXT_FAINT,
                    );
                    p.text(
                        rect.left_center() + vec2(14.0, 4.0),
                        Align2::LEFT_CENTER,
                        name,
                        strong(15.0),
                        TEXT,
                    );
                    p.text(
                        rect.left_bottom() + vec2(14.0, -12.0),
                        Align2::LEFT_BOTTOM,
                        format!("{count} source{}", if *count == 1 { "" } else { "s" }),
                        egui::FontId::proportional(11.5),
                        TEXT_MUTED,
                    );
                    if on_program || on_preview {
                        let (label, color) = if on_program {
                            ("ON AIR", RED_LIVE)
                        } else {
                            ("PREVIEW", GREEN_OK)
                        };
                        let galley = p.layout_no_wrap(label.into(), strong(10.0), TEXT);
                        let br = egui::Rect::from_min_size(
                            egui::pos2(rect.max.x - galley.size().x - 26.0, rect.min.y + 12.0),
                            galley.size() + vec2(14.0, 6.0),
                        );
                        p.rect_filled(br, CornerRadius::same(9), color);
                        p.galley(br.min + vec2(7.0, 3.0), galley, TEXT);
                    }
                    if resp.clicked() {
                        take = Some(id.clone());
                    }
                }
            });
            ui.add_space(10.0);
        }
        if let Some(id) = take {
            self.take_scene_live(&id);
        }
    }

    fn control_room_scoreboard(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            theme::section_label(ui, "Scoreboard");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Reset scores").clicked() {
                    self.data_store.set(TEAM1_SCORE, 0_i64);
                    self.data_store.set(TEAM2_SCORE, 0_i64);
                }
                if ui.small_button("Swap sides").clicked() {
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
                if ui.small_button("Load sample match").clicked() {
                    let roster = zeno_data::RosterManager::new();
                    roster.sync_to_data_store(&roster.default_match(), &self.data_store);
                    self.toasts.info("Sample match loaded into live data");
                }
            });
        });
        ui.add_space(6.0);
        let card_w = ((ui.available_width() - 12.0) / 2.0).max(200.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for (name_key, score_key, fallback) in [
                (TEAM1_NAME, TEAM1_SCORE, "Home"),
                (TEAM2_NAME, TEAM2_SCORE, "Away"),
            ] {
                let inner = card_w - 22.0;
                theme::card().show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(inner);
                        let mut name = self
                            .data_store
                            .get(name_key)
                            .map(|v| v.to_display_string())
                            .unwrap_or_else(|| fallback.to_string());
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut name)
                                    .font(strong(15.0))
                                    .desired_width(inner),
                            )
                            .changed()
                        {
                            self.data_store.set(name_key, name);
                        }
                        ui.add_space(10.0);
                        let score = self
                            .data_store
                            .get(score_key)
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0);
                        ui.horizontal(|ui| {
                            if crate::button::Button::new("−1")
                                .secondary()
                                .width(48.0)
                                .height(48.0)
                                .enabled(score > 0)
                                .show(ui)
                                .clicked()
                            {
                                self.data_store.set(score_key, (score - 1).max(0));
                            }
                            ui.add_sized(
                                vec2((inner - 2.0 * 48.0 - 24.0).max(40.0), 48.0),
                                egui::Label::new(
                                    RichText::new(score.to_string())
                                        .font(strong(40.0))
                                        .color(TEXT),
                                ),
                            );
                            if crate::button::Button::new("+1")
                                .primary()
                                .width(48.0)
                                .height(48.0)
                                .show(ui)
                                .clicked()
                            {
                                self.data_store.set(score_key, score + 1);
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("{{{score_key}}}"))
                                .monospace()
                                .size(11.0)
                                .color(TEXT_FAINT),
                        )
                        .on_hover_text("Use this placeholder in a Text source to show the score");
                    });
                });
            }
        });
    }

    fn control_room_data(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Live data");
        ui.add_space(6.0);
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(
                    "Values here drive {placeholders} in Text sources and can be read and \
                     written through the remote control API.",
                )
                .size(11.5)
                .color(TEXT_MUTED),
            );
            ui.add_space(8.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.data_panel_state.filter)
                    .hint_text("Filter keys…")
                    .desired_width(ui.available_width()),
            );
            ui.add_space(6.0);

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

            {
                if entries.is_empty() {
                    ui.add_space(12.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("No live data yet").color(TEXT_FAINT));
                    });
                    ui.add_space(12.0);
                }
                for (key, value) in entries {
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            vec2(150.0, 22.0),
                            egui::Label::new(
                                RichText::new(&key).monospace().size(11.0).color(TEXT_MUTED),
                            )
                            .truncate(),
                        )
                        .on_hover_text(format!("{{{key}}}"));
                        let edit = self
                            .data_panel_state
                            .edits
                            .entry(key.clone())
                            .or_insert_with(|| value.clone());
                        let resp =
                            ui.add(egui::TextEdit::singleline(edit).desired_width(f32::INFINITY));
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
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.data_panel_state.new_key)
                        .hint_text("new.key")
                        .desired_width(((ui.available_width() - 70.0) * 0.5).max(60.0)),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.data_panel_state.new_value)
                        .hint_text("value")
                        .desired_width((ui.available_width() - 60.0).max(50.0)),
                );
                let key = self.data_panel_state.new_key.trim().to_string();
                if ui
                    .add_enabled(!key.is_empty(), egui::Button::new("Add"))
                    .clicked()
                {
                    let raw = std::mem::take(&mut self.data_panel_state.new_value);
                    self.data_store.set(key, parse_value(raw));
                    self.data_panel_state.new_key.clear();
                }
            });
        });

        ui.add_space(16.0);
        theme::section_label(ui, "Remote control");
        ui.add_space(6.0);
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            match self.remote_api_address() {
                Some(addr) => {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.0, GREEN_OK);
                        ui.label(RichText::new(format!("http://{addr}")).color(TEXT));
                    });
                    ui.label(
                        RichText::new(
                            "Stream Deck, Companion and scripts can switch scenes, start \
                             outputs and update live data.",
                        )
                        .size(11.5)
                        .color(TEXT_MUTED),
                    );
                }
                None => {
                    ui.label(RichText::new("API is off").color(TEXT_MUTED));
                }
            }
            if ui.link("Configure…").clicked() {
                self.show_settings = true;
                self.settings_tab = crate::app::SettingsTab::Remote;
            }
        });
    }
}
