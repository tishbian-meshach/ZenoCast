//! Studio Settings window: video canvas, audio, recording/encoding, stream destination,
//! hotkeys, remote control API and licensing.

use egui::{vec2, Align, Align2, Context, CornerRadius, Layout, RichText, Sense, Ui};

use crate::app::{SettingsTab, ZenocastApp};
use crate::icon::IconKind;
use crate::outputs::{ENCODER_AUTO, ENCODER_CHOICES};
use crate::theme::{
    self, strong, ACCENT_SOFT, AMBER_WARN, GREEN_OK, RED_LIVE, SURFACE_0, SURFACE_3, TEXT,
    TEXT_FAINT, TEXT_MUTED,
};

/// Canvas presets offered in the Video tab.
const RESOLUTIONS: &[(u32, u32, &str)] = &[
    (1920, 1080, "1080p  ·  1920 × 1080"),
    (1280, 720, "720p  ·  1280 × 720"),
    (2560, 1440, "1440p  ·  2560 × 1440"),
    (3840, 2160, "4K  ·  3840 × 2160"),
    (1080, 1920, "Vertical  ·  1080 × 1920"),
];
const FRAME_RATES: &[f32] = &[24.0, 25.0, 30.0, 50.0, 60.0];

/// Streaming services with their primary ingest servers.
pub const STREAM_SERVICES: &[(&str, &str)] = &[
    ("YouTube Live", "rtmp://a.rtmp.youtube.com/live2"),
    ("Twitch", "rtmp://live.twitch.tv/app"),
    (
        "Kick",
        "rtmps://fa723fc1b171.global-contribute.live-video.net/app",
    ),
    ("Facebook Live", "rtmps://live-api-s.facebook.com:443/rtmp"),
    ("Custom RTMP / SRT", ""),
];

/// Transient UI state for the settings window.
#[derive(Default)]
pub struct SettingsUiState {
    pub show_key: bool,
    pending_width: Option<(u32, u32, f32)>,
    folder_pick: Option<std::sync::mpsc::Receiver<Option<std::path::PathBuf>>>,
}

/// Width of the label column in settings forms.
const LABEL_W: f32 = 170.0;
/// Width of every control (combo boxes, text fields, sliders) in settings forms.
const CONTROL_W: f32 = 300.0;

/// One form row: a fixed-width label column (with an optional hint underneath) and the
/// control, vertically centred.
fn form_row(ui: &mut Ui, label: &str, hint: Option<&str>, add: impl FnOnce(&mut Ui)) {
    let row_h = if hint.is_some() { 44.0 } else { 34.0 };
    ui.horizontal(|ui| {
        ui.set_min_height(row_h);
        let (rect, _) = ui.allocate_exact_size(vec2(LABEL_W, row_h), Sense::hover());
        let p = ui.painter();
        match hint {
            Some(h) => {
                p.text(
                    egui::pos2(rect.min.x, rect.center().y - 8.0),
                    Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(13.0),
                    TEXT,
                );
                let g = p.layout(
                    h.to_string(),
                    egui::FontId::proportional(11.0),
                    TEXT_FAINT,
                    LABEL_W - 12.0,
                );
                let first = g.rows.first().map(|r| r.text()).unwrap_or_default();
                let more = g.rows.len() > 1;
                let shown = if more {
                    format!("{}…", first.trim_end())
                } else {
                    first
                };
                p.text(
                    egui::pos2(rect.min.x, rect.center().y + 9.0),
                    Align2::LEFT_CENTER,
                    shown,
                    egui::FontId::proportional(11.0),
                    TEXT_FAINT,
                );
            }
            None => {
                p.text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(13.0),
                    TEXT,
                );
            }
        }
        if let Some(h) = hint {
            ui.interact(rect, ui.id().with(label), Sense::hover())
                .on_hover_text(h);
        }
        ui.spacing_mut().slider_width = CONTROL_W - 92.0;
        add(ui);
    });
    ui.add_space(2.0);
}

fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.add_space(4.0);
    theme::section_label(ui, title);
    ui.add_space(4.0);
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        body(ui);
    });
    ui.add_space(10.0);
}

impl ZenocastApp {
    /// Draws the Settings window when open.
    pub fn draw_settings_window(&mut self, ctx: &Context) {
        if !self.show_settings {
            return;
        }
        self.poll_settings_folder_pick();
        crate::chrome::modal_backdrop(ctx);
        let mut open = true;
        egui::Window::new("Settings")
            // Above the modal backdrop, which would otherwise take focus and clicks.
            .order(egui::Order::Foreground)
            .id(egui::Id::new("zc_settings"))
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .fixed_size(vec2(860.0, 600.0))
            .frame(
                egui::Frame::window(&ctx.style())
                    .inner_margin(egui::Margin::ZERO)
                    .fill(theme::SURFACE_1),
            )
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    self.settings_nav(ui, &mut open);
                    ui.vertical(|ui| {
                        ui.set_width(860.0 - 200.0);
                        ui.set_height(600.0);
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(24, 18))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(tab_title(self.settings_tab))
                                            .font(strong(18.0))
                                            .color(TEXT),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if crate::icon::IconButton::new(IconKind::X)
                                            .ghost(true)
                                            .tooltip("Close (Esc)")
                                            .show(ui)
                                            .clicked()
                                        {
                                            open = false;
                                        }
                                    });
                                });
                                ui.add_space(10.0);
                                egui::ScrollArea::vertical()
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| match self.settings_tab {
                                        SettingsTab::Video => self.settings_video(ui),
                                        SettingsTab::Audio => self.settings_audio(ui),
                                        SettingsTab::Output => self.settings_output(ui),
                                        SettingsTab::Stream => self.settings_stream(ui),
                                        SettingsTab::Hotkeys => {
                                            self.render_hotkeys_settings_tab(ui)
                                        }
                                        SettingsTab::Remote => self.settings_remote(ui),
                                        SettingsTab::Licensing => self.settings_license(ui),
                                    });
                            });
                    });
                });
            });
        if !open {
            self.show_settings = false;
            self.rebinding_target = None;
        }
    }

    fn settings_nav(&mut self, ui: &mut Ui, _open: &mut bool) {
        let (rect, _) = ui.allocate_exact_size(vec2(200.0, 600.0), Sense::hover());
        ui.painter().rect_filled(
            rect,
            CornerRadius {
                nw: 10,
                sw: 10,
                ne: 0,
                se: 0,
            },
            SURFACE_0,
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(10.0, 16.0)))
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut child;
        ui.add_space(2.0);
        ui.label(
            RichText::new("Settings")
                .font(strong(13.0))
                .color(TEXT_MUTED),
        );
        ui.add_space(12.0);
        let tabs = [
            (SettingsTab::Video, IconKind::Monitor, "Video"),
            (SettingsTab::Audio, IconKind::Volume2, "Audio"),
            (SettingsTab::Output, IconKind::Record, "Recording"),
            (SettingsTab::Stream, IconKind::Radio, "Stream"),
            (SettingsTab::Hotkeys, IconKind::Keyboard, "Hotkeys"),
            (SettingsTab::Remote, IconKind::Plug, "Remote Control"),
            (SettingsTab::Licensing, IconKind::Key, "License"),
        ];
        for (tab, icon, label) in tabs {
            let (r, resp) = ui.allocate_exact_size(vec2(180.0, 32.0), Sense::click());
            let active = self.settings_tab == tab;
            if active {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(6), ACCENT_SOFT);
            } else if resp.hovered() {
                ui.painter()
                    .rect_filled(r, CornerRadius::same(6), SURFACE_3);
            }
            let color = if active { TEXT } else { TEXT_MUTED };
            crate::icon::paint_lucide_icon(
                ui.painter(),
                icon,
                egui::Rect::from_center_size(
                    egui::pos2(r.min.x + 18.0, r.center().y),
                    vec2(16.0, 16.0),
                ),
                egui::Stroke::new(1.5_f32, color),
            );
            ui.painter().text(
                egui::pos2(r.min.x + 36.0, r.center().y),
                Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(13.0),
                color,
            );
            if resp.clicked() {
                self.settings_tab = tab;
                self.rebinding_target = None;
            }
            ui.add_space(2.0);
        }
    }

    fn settings_video(&mut self, ui: &mut Ui) {
        let live = self.is_streaming || self.is_recording;
        let v = self.project.settings.video.clone();
        let mut pending =
            self.settings_ui
                .pending_width
                .unwrap_or((v.output_width, v.output_height, v.fps));

        section(ui, "Canvas", |ui| {
            form_row(ui, "Resolution", Some("Size of the program output"), |ui| {
                let current = RESOLUTIONS
                    .iter()
                    .find(|(w, h, _)| *w == pending.0 && *h == pending.1)
                    .map(|r| r.2.to_string())
                    .unwrap_or_else(|| format!("Custom  ·  {} × {}", pending.0, pending.1));
                egui::ComboBox::from_id_salt("zc_res")
                    .width(CONTROL_W)
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for (w, h, label) in RESOLUTIONS {
                            if ui
                                .selectable_label(pending.0 == *w && pending.1 == *h, *label)
                                .clicked()
                            {
                                pending.0 = *w;
                                pending.1 = *h;
                            }
                        }
                    });
            });
            form_row(ui, "Frame rate", None, |ui| {
                egui::ComboBox::from_id_salt("zc_fps")
                    .width(CONTROL_W)
                    .selected_text(format!("{} fps", pending.2))
                    .show_ui(ui, |ui| {
                        for f in FRAME_RATES {
                            if ui
                                .selectable_label(pending.2 == *f, format!("{f} fps"))
                                .clicked()
                            {
                                pending.2 = *f;
                            }
                        }
                    });
            });
        });

        let changed = (pending.0, pending.1, pending.2) != (v.output_width, v.output_height, v.fps);
        self.settings_ui.pending_width = changed.then_some(pending);
        if changed {
            ui.horizontal(|ui| {
                if live {
                    ui.label(
                        RichText::new("Stop streaming and recording to change the canvas.")
                            .color(AMBER_WARN),
                    );
                } else {
                    ui.label(
                        RichText::new("Sources are rescaled to keep their layout.")
                            .color(TEXT_MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::button::Button::new("Apply")
                            .primary()
                            .show(ui)
                            .clicked()
                        {
                            self.apply_canvas_settings(pending.0, pending.1, pending.2);
                            self.settings_ui.pending_width = None;
                        }
                        if crate::button::Button::new("Revert")
                            .secondary()
                            .show(ui)
                            .clicked()
                        {
                            self.settings_ui.pending_width = None;
                        }
                    });
                }
            });
        }
    }

    fn settings_audio(&mut self, ui: &mut Ui) {
        let a = &mut self.project.settings.audio;
        section(ui, "Output audio", |ui| {
            form_row(ui, "Sample rate", None, |ui| {
                egui::ComboBox::from_id_salt("zc_sr")
                    .width(CONTROL_W)
                    .selected_text(format!("{} kHz", a.sample_rate as f32 / 1000.0))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut a.sample_rate, 44_100, "44.1 kHz");
                        ui.selectable_value(&mut a.sample_rate, 48_000, "48 kHz");
                    });
            });
            form_row(ui, "Channels", None, |ui| {
                egui::ComboBox::from_id_salt("zc_ch")
                    .width(CONTROL_W)
                    .selected_text(if a.channels == 1 { "Mono" } else { "Stereo" })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut a.channels, 1, "Mono");
                        ui.selectable_value(&mut a.channels, 2, "Stereo");
                    });
            });
            form_row(ui, "AAC bitrate", None, |ui| {
                egui::ComboBox::from_id_salt("zc_ab")
                    .width(CONTROL_W)
                    .selected_text(format!("{} kb/s", a.bitrate_kbps))
                    .show_ui(ui, |ui| {
                        for b in [96, 128, 160, 192, 256, 320] {
                            ui.selectable_value(&mut a.bitrate_kbps, b, format!("{b} kb/s"));
                        }
                    });
            });
        });
    }

    fn settings_output(&mut self, ui: &mut Ui) {
        let live = self.is_streaming || self.is_recording;
        let dir = crate::outputs::recording_dir(&self.project.settings);
        let picking = self.settings_ui.folder_pick.is_some();
        let mut browse = false;
        let mut reveal = false;
        {
            let o = &mut self.project.settings.output;
            section(ui, "Recording", |ui| {
                form_row(
                    ui,
                    "Folder",
                    Some("Where recordings and screenshots are saved"),
                    |ui| {
                        egui::Frame::new()
                            .fill(theme::INPUT_BG)
                            .stroke(egui::Stroke::new(1.0_f32, theme::BORDER_STRONG))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 0))
                            .show(ui, |ui| {
                                ui.set_width(CONTROL_W - 16.0);
                                ui.set_height(28.0);
                                ui.horizontal_centered(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(dir.display().to_string())
                                                .color(TEXT),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(dir.display().to_string());
                                });
                            });
                        if crate::button::Button::new("Change…")
                            .secondary()
                            .enabled(!picking)
                            .show(ui)
                            .clicked()
                        {
                            browse = true;
                        }
                        if crate::icon::IconButton::new(IconKind::FolderOpen)
                            .ghost(true)
                            .size(vec2(30.0, 30.0))
                            .tooltip("Show in file manager")
                            .show(ui)
                            .clicked()
                        {
                            reveal = true;
                        }
                    },
                );
                form_row(
                    ui,
                    "Format",
                    Some("MKV survives crashes; MP4 is written fragmented so it does too"),
                    |ui| {
                        egui::ComboBox::from_id_salt("zc_fmt")
                            .width(CONTROL_W)
                            .selected_text(o.record_format.clone())
                            .show_ui(ui, |ui| {
                                for f in ["MKV", "MP4", "MOV", "FLV", "TS"] {
                                    ui.selectable_value(&mut o.record_format, f.to_string(), f);
                                }
                            });
                    },
                );
            });

            section(ui, "Encoder", |ui| {
                ui.add_enabled_ui(!live, |ui| {
                    form_row(ui, "Video encoder", None, |ui| {
                        let current = if ENCODER_CHOICES
                            .iter()
                            .any(|k| k.display_name() == o.encoder_kind)
                        {
                            o.encoder_kind.clone()
                        } else {
                            ENCODER_AUTO.to_string()
                        };
                        egui::ComboBox::from_id_salt("zc_enc")
                            .width(CONTROL_W)
                            .selected_text(current)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut o.encoder_kind,
                                    ENCODER_AUTO.to_string(),
                                    ENCODER_AUTO,
                                );
                                for k in ENCODER_CHOICES {
                                    ui.selectable_value(
                                        &mut o.encoder_kind,
                                        k.display_name().to_string(),
                                        k.display_name(),
                                    );
                                }
                            });
                    });
                    form_row(ui, "Rate control", None, |ui| {
                        egui::ComboBox::from_id_salt("zc_rc")
                            .width(CONTROL_W)
                            .selected_text(o.rate_control.clone())
                            .show_ui(ui, |ui| {
                                for r in ["CBR", "VBR", "CQP"] {
                                    ui.selectable_value(&mut o.rate_control, r.to_string(), r);
                                }
                            });
                    });
                    form_row(
                        ui,
                        "Video bitrate",
                        Some("Typical: 6000 kb/s for 1080p60 streaming"),
                        |ui| {
                            ui.add(
                                egui::Slider::new(&mut o.video_bitrate_kbps, 1000..=50_000)
                                    .logarithmic(true)
                                    .suffix(" kb/s"),
                            );
                        },
                    );
                    form_row(ui, "Keyframe interval", None, |ui| {
                        ui.add(
                            egui::Slider::new(&mut o.keyframe_interval_seconds, 1.0..=10.0)
                                .step_by(1.0)
                                .suffix(" s"),
                        );
                    });
                });
                if live {
                    ui.label(
                        RichText::new("Encoder settings apply to the next recording or stream.")
                            .color(TEXT_FAINT),
                    );
                }
                if zeno_output::find_ffmpeg().is_none() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "FFmpeg was not found. Install it and make sure `ffmpeg` is on PATH, \
                             or set ZENOCAST_FFMPEG to its full path.",
                        )
                        .color(AMBER_WARN),
                    );
                }
            });
        }
        if browse {
            let (tx, rx) = std::sync::mpsc::channel();
            let start = dir.clone();
            let _ = std::thread::Builder::new()
                .name("zc-folder-dialog".into())
                .spawn(move || {
                    let _ = tx.send(rfd::FileDialog::new().set_directory(start).pick_folder());
                });
            self.settings_ui.folder_pick = Some(rx);
        }
        if reveal {
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = crate::chrome::open_in_file_manager(&dir) {
                self.toasts.error("Could not open the folder", Some(e));
            }
        }
    }

    fn poll_settings_folder_pick(&mut self) {
        if let Some(rx) = &self.settings_ui.folder_pick {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.project.settings.output.record_directory =
                        path.to_string_lossy().into_owned();
                    self.settings_ui.folder_pick = None;
                }
                Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.settings_ui.folder_pick = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
    }

    fn settings_stream(&mut self, ui: &mut Ui) {
        let mut key_changed = false;
        let o = &mut self.project.settings.output;
        let show_key = &mut self.settings_ui.show_key;
        section(ui, "Destination", |ui| {
            form_row(ui, "Service", None, |ui| {
                egui::ComboBox::from_id_salt("zc_svc")
                    .width(CONTROL_W)
                    .selected_text(o.stream_service.clone())
                    .show_ui(ui, |ui| {
                        for (name, url) in STREAM_SERVICES {
                            if ui
                                .selectable_label(o.stream_service == *name, *name)
                                .clicked()
                            {
                                o.stream_service = name.to_string();
                                if !url.is_empty() {
                                    o.stream_url = url.to_string();
                                }
                            }
                        }
                    });
            });
            form_row(
                ui,
                "Server",
                Some("rtmp://, rtmps:// or srt:// ingest URL"),
                |ui| {
                    ui.add(
                        theme::text_field(&mut o.stream_url, CONTROL_W)
                            .desired_width(CONTROL_W)
                            .hint_text("rtmp://…"),
                    );
                },
            );
            form_row(
                ui,
                "Stream key",
                Some("Stored on this computer only, never in project files"),
                |ui| {
                    key_changed |= ui
                        .add(
                            theme::text_field(&mut o.stream_key, CONTROL_W - 64.0)
                                .password(!*show_key)
                                .desired_width(CONTROL_W - 64.0)
                                .hint_text("Paste from your service dashboard"),
                        )
                        .changed();
                    if ui.button(if *show_key { "Hide" } else { "Show" }).clicked() {
                        *show_key = !*show_key;
                    }
                },
            );
        });
        if key_changed {
            self.prefs.stream_key = self.project.settings.output.stream_key.clone();
            self.prefs.save();
        }
    }

    fn settings_remote(&mut self, ui: &mut Ui) {
        let mut restart = false;
        let running = self.remote_api_address();
        let prefs = &mut self.prefs;
        section(ui, "Remote control API", |ui| {
            ui.label(
                RichText::new(
                    "Control scenes, recording, streaming and live data from Stream Deck, \
                     Bitfocus Companion or your own scripts over HTTP and WebSocket.",
                )
                .color(TEXT_MUTED),
            );
            ui.add_space(8.0);
            form_row(ui, "Enabled", None, |ui| {
                if crate::dock::toggle_switch(ui, prefs.remote_api_enabled).clicked() {
                    prefs.remote_api_enabled = !prefs.remote_api_enabled;
                    restart = true;
                }
            });
            form_row(ui, "Port", Some("Bound to 127.0.0.1 only"), |ui| {
                restart |= ui
                    .add(egui::DragValue::new(&mut prefs.remote_api_port).range(1024..=65535))
                    .lost_focus();
            });
            form_row(
                ui,
                "Access token",
                Some("Clients send 'Authorization: Bearer <token>'"),
                |ui| {
                    let shown = format!("{}…", &prefs.remote_api_token.chars().take(8).collect::<String>());
                    ui.label(RichText::new(shown).monospace().color(TEXT_MUTED));
                    if crate::icon::IconButton::new(IconKind::Copy)
                        .ghost(true)
                        .tooltip("Copy the token")
                        .show(ui)
                        .clicked()
                    {
                        ui.ctx().copy_text(prefs.remote_api_token.clone());
                    }
                    if crate::button::Button::new("Regenerate")
                        .secondary()
                        .tooltip("Issue a new token; connected tools must be updated")
                        .show(ui)
                        .clicked()
                    {
                        prefs.remote_api_token = crate::preferences::generate_token();
                        restart = true;
                    }
                },
            );
            form_row(ui, "Status", None, |ui| match &running {
                Some(addr) => {
                    ui.label(RichText::new(format!("Listening on http://{addr}")).color(GREEN_OK));
                }
                None if prefs.remote_api_enabled => {
                    ui.label(
                        RichText::new("Not running (needs an active license, or the port is in use)")
                            .color(RED_LIVE),
                    );
                }
                None => {
                    ui.label(RichText::new("Off").color(TEXT_MUTED));
                }
            });
        });
        if let Some(addr) = &running {
            section(ui, "Try it", |ui| {
                let auth = format!("-H 'Authorization: Bearer {}'", prefs.remote_api_token);
                let json = "-H 'Content-Type: application/json'";
                let examples = [
                    format!("curl {auth} http://{addr}/api/v1/status"),
                    format!(
                        "curl {auth} {json} -X POST http://{addr}/api/v1/scene/switch -d '{{\"scene_name\":\"Be Right Back\"}}'"
                    ),
                    format!("curl {auth} {json} -X POST http://{addr}/api/v1/record/start"),
                    format!(
                        "curl {auth} {json} -X POST http://{addr}/api/v1/data/set -d '{{\"path\":\"match.team1.score\",\"value\":2}}'"
                    ),
                ];
                for ex in examples {
                    ui.horizontal(|ui| {
                        let code_w = ui.available_width() - 34.0;
                        egui::Frame::new()
                            .fill(theme::INPUT_BG)
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                ui.set_width(code_w - 16.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&ex).monospace().size(11.5).color(TEXT),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&ex);
                            });
                        if crate::icon::IconButton::new(IconKind::Copy)
                            .ghost(true)
                            .tooltip("Copy")
                            .show(ui)
                            .clicked()
                        {
                            ui.ctx().copy_text(ex.clone());
                        }
                    });
                    ui.add_space(4.0);
                }
            });
        }
        if restart {
            self.prefs.save();
            self.restart_control_server();
        }
    }

    fn settings_license(&mut self, ui: &mut Ui) {
        use zeno_license::LicenseState;
        let now = zeno_license::now_secs();
        let state = self.license_client.get_state(now);
        let cert = self.license_client.certificate();
        section(ui, "This device", |ui| {
            form_row(ui, "Status", None, |ui| match &state {
                LicenseState::Valid { certificate } => {
                    ui.label(
                        RichText::new(format!("Active · {}", certificate.edition.display_name()))
                            .color(GREEN_OK),
                    );
                }
                LicenseState::GracePeriod {
                    offline_since_sec, ..
                } => {
                    let days = now.saturating_sub(*offline_since_sec) / 86_400;
                    ui.label(
                        RichText::new(format!(
                            "Offline · reconnect within {} days",
                            14u64.saturating_sub(days)
                        ))
                        .color(AMBER_WARN),
                    );
                }
                LicenseState::Restricted { reason } => {
                    ui.label(RichText::new(reason.message()).color(RED_LIVE));
                }
            });
            if let Some(c) = &cert {
                form_row(ui, "Licensed to", None, |ui| {
                    ui.label(RichText::new(&c.customer_id).color(TEXT));
                });
                form_row(ui, "Expires", None, |ui| {
                    let text = match c.expires_at {
                        None => "Never".to_string(),
                        Some(t) => {
                            let days = t.saturating_sub(now) / 86_400;
                            format!("in {days} days")
                        }
                    };
                    ui.label(RichText::new(text).color(TEXT));
                });
            }
            form_row(
                ui,
                "Device ID",
                Some("Send this to support for an offline activation file"),
                |ui| {
                    let fp = self.license_client.device_fingerprint();
                    ui.label(
                        RichText::new(format!("{}…", &fp[..16]))
                            .monospace()
                            .color(TEXT_MUTED),
                    );
                    if crate::icon::IconButton::new(IconKind::Copy)
                        .ghost(true)
                        .tooltip("Copy the full device ID")
                        .show(ui)
                        .clicked()
                    {
                        ui.ctx().copy_text(fp);
                        self.toasts.info("Device ID copied");
                    }
                },
            );
        });

        if cert.is_none() {
            section(ui, "Activate", |ui| {
                form_row(ui, "License key", None, |ui| {
                    ui.add(
                        crate::theme::text_field(&mut self.license_key_input, CONTROL_W)
                            .hint_text("XXXXX-XXXXX-XXXXX-…"),
                    );
                });
                form_row(ui, "", None, |ui| {
                    let online = self.license_client.online_activation_available();
                    if crate::button::Button::new("Activate")
                        .primary()
                        .enabled(online && !self.license_key_input.trim().is_empty())
                        .tooltip(if online {
                            "Activate this machine online"
                        } else {
                            "This build has no license server; use an activation file"
                        })
                        .show(ui)
                        .clicked()
                    {
                        match self
                            .license_client
                            .activate(&self.license_key_input, zeno_license::now_secs())
                        {
                            Ok(()) => {
                                self.license_key_input.clear();
                                self.toasts.success("Zenocast is activated", None);
                            }
                            Err(e) => self.toasts.error("Activation failed", Some(e)),
                        }
                    }
                    if crate::button::Button::new("Import activation file…")
                        .secondary()
                        .show(ui)
                        .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Activation file", &["json", "zcact"])
                            .pick_file()
                        {
                            let result = std::fs::read_to_string(&path)
                                .map_err(|e| e.to_string())
                                .and_then(|text| {
                                    self.license_client
                                        .import_certificate(&text, zeno_license::now_secs())
                                });
                            match result {
                                Ok(()) => self.toasts.success("Zenocast is activated", None),
                                Err(e) => self.toasts.error("Activation failed", Some(e)),
                            }
                        }
                    }
                });
            });
        } else {
            section(ui, "Seat", |ui| {
                form_row(
                    ui,
                    "Move to another machine",
                    Some("Frees this seat so the key can activate elsewhere"),
                    |ui| {
                        if crate::button::Button::new("Deactivate this device")
                            .secondary()
                            .show(ui)
                            .clicked()
                        {
                            match self.license_client.deactivate() {
                                Ok(()) => self.toasts.info("This device was deactivated"),
                                Err(e) => self.toasts.warn(
                                    "Deactivated locally",
                                    Some(format!("The server was not updated: {e}")),
                                ),
                            }
                        }
                    },
                );
            });
        }
    }
}

fn tab_title(tab: SettingsTab) -> &'static str {
    match tab {
        SettingsTab::Video => "Video",
        SettingsTab::Audio => "Audio",
        SettingsTab::Output => "Recording",
        SettingsTab::Stream => "Stream",
        SettingsTab::Hotkeys => "Hotkeys",
        SettingsTab::Remote => "Remote Control",
        SettingsTab::Licensing => "License",
    }
}
