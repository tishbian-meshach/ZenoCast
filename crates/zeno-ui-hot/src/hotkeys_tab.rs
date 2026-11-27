//! Settings → Hotkeys: application shortcuts, per-scene and per-source bindings.

use egui::{vec2, Align, Align2, CornerRadius, Layout, RichText, Sense, Stroke, Ui};

use crate::app::ZenocastApp;
use crate::hotkey_registry::{ActionCategory, RebindTarget, MASTER_ACTION_DEFINITIONS};
use crate::icon::{paint_lucide_icon, IconButton, IconKind};
use crate::project::SourceKind;
use crate::theme::{
    self, strong, text_field, ACCENT, AMBER_WARN, BORDER, TEXT, TEXT_FAINT, TEXT_MUTED,
};

const CHIP_W: f32 = 150.0;

/// What the operator did on a row.
enum RowEvent {
    Rebind(RebindTarget),
    Clear(RebindTarget),
    Global(RebindTarget, bool),
}

/// One shortcut row: name, key chip, clear button and optional Global switch.
fn shortcut_row(
    ui: &mut Ui,
    name: &str,
    description: &str,
    target: RebindTarget,
    combo: &str,
    rebinding: bool,
    global: Option<bool>,
    events: &mut Vec<RowEvent>,
) {
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        let name_w = ui.available_width() - CHIP_W - 28.0 - 90.0;
        let (r, resp) = ui.allocate_exact_size(vec2(name_w.max(120.0), 30.0), Sense::hover());
        ui.painter().text(
            r.left_center(),
            Align2::LEFT_CENTER,
            name,
            egui::FontId::proportional(13.0),
            TEXT,
        );
        if !description.is_empty() {
            resp.on_hover_text(description);
        }

        // Key chip.
        let (chip, chip_resp) = ui.allocate_exact_size(vec2(CHIP_W, 28.0), Sense::click());
        let hovered = chip_resp.hovered();
        ui.painter().rect(
            chip,
            CornerRadius::same(6),
            if rebinding {
                theme::ACCENT_SOFT
            } else {
                theme::INPUT_BG
            },
            Stroke::new(
                1.0_f32,
                if rebinding {
                    ACCENT
                } else if hovered {
                    theme::BORDER_STRONG
                } else {
                    BORDER
                },
            ),
            egui::StrokeKind::Inside,
        );
        let (text, color) = if rebinding {
            ("Press keys…".to_string(), ACCENT)
        } else if combo.is_empty() {
            ("Not set".to_string(), TEXT_FAINT)
        } else {
            (combo.to_string(), TEXT)
        };
        ui.painter().text(
            chip.center(),
            Align2::CENTER_CENTER,
            text,
            if combo.is_empty() || rebinding {
                egui::FontId::proportional(12.5)
            } else {
                strong(12.5)
            },
            color,
        );
        if chip_resp
            .on_hover_text("Click, then press the new shortcut")
            .clicked()
        {
            events.push(RowEvent::Rebind(target.clone()));
        }

        // Clear (reserved space keeps columns aligned).
        if !combo.is_empty() {
            if IconButton::new(IconKind::X)
                .ghost(true)
                .size(vec2(24.0, 24.0))
                .tooltip("Remove shortcut")
                .show(ui)
                .clicked()
            {
                events.push(RowEvent::Clear(target.clone()));
            }
        } else {
            ui.add_space(24.0 + ui.spacing().item_spacing.x);
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(is_global) = global {
                if crate::dock::toggle_switch(ui, is_global)
                    .on_hover_text("Global: works even when Zenocast is in the background")
                    .clicked()
                {
                    events.push(RowEvent::Global(target.clone(), !is_global));
                }
            }
        });
    });
}

fn card_section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        theme::section_label(ui, title);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new("GLOBAL").font(strong(10.0)).color(TEXT_FAINT));
        });
    });
    ui.add_space(4.0);
    theme::card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        body(ui);
    });
    ui.add_space(8.0);
}

impl ZenocastApp {
    /// Renders Settings → Hotkeys.
    pub fn render_hotkeys_settings_tab(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new(
                "Click a shortcut, then press the keys you want. Global shortcuts also work \
                 while another app has focus.",
            )
            .color(TEXT_MUTED),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            paint_lucide_icon(
                ui.painter(),
                IconKind::Search,
                r,
                Stroke::new(1.5_f32, TEXT_FAINT),
            );
            ui.add(
                text_field(&mut self.hotkey_search_filter, 300.0)
                    .hint_text("Search actions or keys"),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if crate::button::Button::new("Reset all")
                    .secondary()
                    .tooltip("Restore every shortcut to its default")
                    .show(ui)
                    .clicked()
                {
                    self.project.settings.hotkeys.registry.reset_to_defaults();
                    self.sync_global_hotkeys();
                }
            });
        });
        ui.add_space(8.0);

        let conflicts = self.project.settings.hotkeys.registry.find_conflicts();
        if !conflicts.is_empty() {
            egui::Frame::new()
                .fill(theme::with_alpha(AMBER_WARN, 24))
                .stroke(Stroke::new(1.0_f32, theme::with_alpha(AMBER_WARN, 120)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for c in &conflicts {
                        ui.label(
                            RichText::new(format!(
                                "{} is used by {}",
                                c.combo,
                                c.action_names.join(" and ")
                            ))
                            .color(AMBER_WARN),
                        );
                    }
                });
            ui.add_space(8.0);
        }

        let query = self.hotkey_search_filter.trim().to_lowercase();
        let matches = |name: &str, combo: &str| {
            query.is_empty()
                || name.to_lowercase().contains(&query)
                || combo.to_lowercase().contains(&query)
        };
        let mut events = Vec::new();
        let rebinding = self.rebinding_target.clone();
        let registry = &self.project.settings.hotkeys.registry;

        for cat in [
            ActionCategory::StreamingAndOutput,
            ActionCategory::SceneAndTransition,
            ActionCategory::LiveStudioEditing,
            ActionCategory::OverlayEditor,
            ActionCategory::WindowAndModes,
        ] {
            let rows: Vec<_> = MASTER_ACTION_DEFINITIONS
                .iter()
                .filter(|m| m.category == cat)
                .map(|m| (m, registry.accelerator_text(m.id)))
                .filter(|(m, combo)| matches(m.name, combo))
                .collect();
            if rows.is_empty() {
                continue;
            }
            card_section(ui, cat.title(), |ui| {
                for (meta, combo) in rows {
                    let target = RebindTarget::Action(meta.id);
                    shortcut_row(
                        ui,
                        meta.name,
                        meta.description,
                        target.clone(),
                        &combo,
                        rebinding.as_ref() == Some(&target),
                        meta.global_eligible.then(|| registry.is_global(meta.id)),
                        &mut events,
                    );
                }
            });
        }

        // Per-scene shortcuts.
        let scene_rows: Vec<(String, RebindTarget, String, bool)> = self
            .project
            .scenes
            .iter()
            .flat_map(|s| {
                let hk = registry
                    .scene_hotkeys
                    .get(&s.id)
                    .cloned()
                    .unwrap_or_default();
                [
                    (
                        format!("Switch to {}", s.name),
                        RebindTarget::SceneSwitch(s.id.clone()),
                        hk.switch_to_global,
                    ),
                    (
                        format!("Back from {}", s.name),
                        RebindTarget::SceneSwitchBack(s.id.clone()),
                        hk.switch_back_global,
                    ),
                ]
            })
            .map(|(name, t, g)| {
                let combo = registry.get_target_combo_str(&t);
                (name, t, combo, g)
            })
            .filter(|(name, _, combo, _)| matches(name, combo))
            .collect();
        if !scene_rows.is_empty() {
            card_section(ui, "Scenes", |ui| {
                for (name, target, combo, global) in scene_rows {
                    let active = rebinding.as_ref() == Some(&target);
                    shortcut_row(
                        ui,
                        &name,
                        "",
                        target,
                        &combo,
                        active,
                        Some(global),
                        &mut events,
                    );
                }
            });
        }

        // Per-source shortcuts.
        let mut seen = std::collections::HashSet::new();
        let mut source_rows: Vec<(String, RebindTarget, String, bool)> = Vec::new();
        for def in self.project.scenes.iter().flat_map(|s| &s.sources) {
            if !seen.insert(def.id.clone()) {
                continue;
            }
            let hk = registry
                .source_hotkeys
                .get(&def.id)
                .cloned()
                .unwrap_or_default();
            let audio = matches!(def.kind, SourceKind::AudioInput | SourceKind::AudioOutput);
            let mut add = |label: &str, t: RebindTarget, g: bool| {
                let name = format!("{}: {}", def.name, label);
                let combo = registry.get_target_combo_str(&t);
                if matches(&name, &combo) {
                    source_rows.push((name, t, combo, g));
                }
            };
            if audio {
                add(
                    "mute",
                    RebindTarget::SourceMute(def.id.clone()),
                    hk.mute_global,
                );
                add(
                    "push to talk",
                    RebindTarget::SourcePushToTalk(def.id.clone()),
                    hk.push_to_talk_global,
                );
                add(
                    "push to mute",
                    RebindTarget::SourcePushToMute(def.id.clone()),
                    hk.push_to_mute_global,
                );
            } else {
                add(
                    "show / hide",
                    RebindTarget::SourceShowHide(def.id.clone()),
                    hk.show_hide_global,
                );
            }
        }
        if !source_rows.is_empty() {
            card_section(ui, "Sources", |ui| {
                for (name, target, combo, global) in source_rows {
                    let active = rebinding.as_ref() == Some(&target);
                    shortcut_row(
                        ui,
                        &name,
                        "",
                        target,
                        &combo,
                        active,
                        Some(global),
                        &mut events,
                    );
                }
            });
        }

        let mut resync = false;
        for ev in events {
            match ev {
                RowEvent::Rebind(t) => self.rebinding_target = Some(t),
                RowEvent::Clear(t) => {
                    self.project.settings.hotkeys.registry.clear_target(&t);
                    resync = true;
                }
                RowEvent::Global(t, on) => {
                    let reg = &mut self.project.settings.hotkeys.registry;
                    match &t {
                        RebindTarget::Action(id) => reg.set_global(*id, on),
                        RebindTarget::SceneSwitch(id) => {
                            reg.scene_hotkeys
                                .entry(id.clone())
                                .or_default()
                                .switch_to_global = on
                        }
                        RebindTarget::SceneSwitchBack(id) => {
                            reg.scene_hotkeys
                                .entry(id.clone())
                                .or_default()
                                .switch_back_global = on
                        }
                        RebindTarget::SourceMute(id) => {
                            reg.source_hotkeys
                                .entry(id.clone())
                                .or_default()
                                .mute_global = on
                        }
                        RebindTarget::SourcePushToMute(id) => {
                            reg.source_hotkeys
                                .entry(id.clone())
                                .or_default()
                                .push_to_mute_global = on
                        }
                        RebindTarget::SourcePushToTalk(id) => {
                            reg.source_hotkeys
                                .entry(id.clone())
                                .or_default()
                                .push_to_talk_global = on
                        }
                        RebindTarget::SourceShowHide(id) => {
                            reg.source_hotkeys
                                .entry(id.clone())
                                .or_default()
                                .show_hide_global = on
                        }
                    }
                    resync = true;
                }
            }
        }
        if resync {
            self.sync_global_hotkeys();
        }
    }
}
