//! Control deck: the operator's own buttons in the Control Room.
//!
//! Each control drives something live: a live-data value shown on air through
//! `{placeholders}` (counter, text, toggle, set value, timer), a scene, a source's
//! visibility, or any streaming / scene action. Controls are saved with the show and can
//! carry their own hotkey and colour.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use egui::{vec2, Align, Align2, CornerRadius, Layout, RichText, Sense, Stroke, Ui};
use serde::{Deserialize, Serialize};

use crate::app::ZenocastApp;
use crate::button::Button;
use crate::hotkey_registry::{ActionCategory, ActionId, KeyCombo, MASTER_ACTION_DEFINITIONS};
use crate::icon::{paint_lucide_icon, IconButton, IconKind};
use crate::theme::{
    self, strong, text_field, ACCENT, BORDER, BORDER_STRONG, RED_LIVE, SURFACE_1,
    SURFACE_2, TEXT, TEXT_FAINT, TEXT_MUTED,
};

/// One control on the deck.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckControl {
    pub id: String,
    pub label: String,
    pub kind: ControlKind,
    /// Key combo text (`KeyCombo::format_text`), active in the Control Room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<String>,
    /// 0 = none, otherwise an index into the label colours.
    #[serde(default)]
    pub color: u8,
    /// Spans two columns.
    #[serde(default)]
    pub wide: bool,
}

/// What a control does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlKind {
    /// Number with − / + (scores, rounds, counts).
    Counter {
        key: String,
        #[serde(default = "one")]
        step: i64,
        /// Lowest allowed value (`Some(0)` keeps scores from going negative).
        #[serde(default)]
        min: Option<i64>,
    },
    /// Free text (names, titles, captions).
    Text { key: String },
    /// Switches a value between two states.
    Toggle { key: String, on: String, off: String },
    /// Writes a fixed value (e.g. "Half time", a player name).
    SetValue { key: String, value: String },
    /// Count-down or count-up clock written as `m:ss`.
    Timer {
        key: String,
        seconds: u32,
        count_down: bool,
    },
    /// Takes a scene live.
    Scene { scene_id: String },
    /// Shows or hides a source.
    Source { source_id: String },
    /// Runs a streaming / scene action.
    Action { action: String },
}

fn one() -> i64 {
    1
}

/// Control types offered in the editor, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindTag {
    Counter,
    Text,
    Toggle,
    SetValue,
    Timer,
    Scene,
    Source,
    Action,
}

impl KindTag {
    pub const ALL: [KindTag; 8] = [
        KindTag::Counter,
        KindTag::Text,
        KindTag::Toggle,
        KindTag::SetValue,
        KindTag::Timer,
        KindTag::Scene,
        KindTag::Source,
        KindTag::Action,
    ];

    pub fn label(self) -> &'static str {
        match self {
            KindTag::Counter => "Counter",
            KindTag::Text => "Text",
            KindTag::Toggle => "Toggle",
            KindTag::SetValue => "Set value",
            KindTag::Timer => "Timer",
            KindTag::Scene => "Scene",
            KindTag::Source => "Show / hide",
            KindTag::Action => "Action",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            KindTag::Counter => "A number with − and + buttons: scores, rounds, kills.",
            KindTag::Text => "Text you type live: names, titles, captions.",
            KindTag::Toggle => "Flips a value between two states, e.g. LIVE / REPLAY.",
            KindTag::SetValue => "One button that writes a fixed value.",
            KindTag::Timer => "A clock that counts down or up and shows on air.",
            KindTag::Scene => "Takes a scene live.",
            KindTag::Source => "Shows or hides one source.",
            KindTag::Action => "Starts the stream, records, cuts, plays a graphic…",
        }
    }

    fn icon(self) -> IconKind {
        match self {
            KindTag::Counter => IconKind::Plus,
            KindTag::Text => IconKind::Type,
            KindTag::Toggle => IconKind::ArrowRightLeft,
            KindTag::SetValue => IconKind::Zap,
            KindTag::Timer => IconKind::Timer,
            KindTag::Scene => IconKind::Clapperboard,
            KindTag::Source => IconKind::Eye,
            KindTag::Action => IconKind::Radio,
        }
    }

    /// A fresh control kind of this type.
    pub fn new_kind(self) -> ControlKind {
        match self {
            KindTag::Counter => ControlKind::Counter {
                key: String::new(),
                step: 1,
                min: Some(0),
            },
            KindTag::Text => ControlKind::Text { key: String::new() },
            KindTag::Toggle => ControlKind::Toggle {
                key: String::new(),
                on: "On".into(),
                off: "Off".into(),
            },
            KindTag::SetValue => ControlKind::SetValue {
                key: String::new(),
                value: String::new(),
            },
            KindTag::Timer => ControlKind::Timer {
                key: "show.timer".into(),
                seconds: 300,
                count_down: true,
            },
            KindTag::Scene => ControlKind::Scene {
                scene_id: String::new(),
            },
            KindTag::Source => ControlKind::Source {
                source_id: String::new(),
            },
            KindTag::Action => ControlKind::Action {
                action: ActionId::AutoTransition.as_str().into(),
            },
        }
    }
}

impl ControlKind {
    pub fn tag(&self) -> KindTag {
        match self {
            ControlKind::Counter { .. } => KindTag::Counter,
            ControlKind::Text { .. } => KindTag::Text,
            ControlKind::Toggle { .. } => KindTag::Toggle,
            ControlKind::SetValue { .. } => KindTag::SetValue,
            ControlKind::Timer { .. } => KindTag::Timer,
            ControlKind::Scene { .. } => KindTag::Scene,
            ControlKind::Source { .. } => KindTag::Source,
            ControlKind::Action { .. } => KindTag::Action,
        }
    }

    /// The live-data key the control writes, if any.
    pub fn data_key(&self) -> Option<&str> {
        match self {
            ControlKind::Counter { key, .. }
            | ControlKind::Text { key }
            | ControlKind::Toggle { key, .. }
            | ControlKind::SetValue { key, .. }
            | ControlKind::Timer { key, .. } => Some(key),
            _ => None,
        }
    }

    fn data_key_mut(&mut self) -> Option<&mut String> {
        match self {
            ControlKind::Counter { key, .. }
            | ControlKind::Text { key }
            | ControlKind::Toggle { key, .. }
            | ControlKind::SetValue { key, .. }
            | ControlKind::Timer { key, .. } => Some(key),
            _ => None,
        }
    }
}

/// Actions that make sense on a live deck (output, scenes, transitions, graphics).
pub fn deck_actions() -> impl Iterator<Item = &'static crate::hotkey_registry::ActionMetadata> {
    MASTER_ACTION_DEFINITIONS.iter().filter(|m| {
        matches!(
            m.category,
            ActionCategory::StreamingAndOutput | ActionCategory::SceneAndTransition
        )
    })
}

fn action_name(key: &str) -> String {
    MASTER_ACTION_DEFINITIONS
        .iter()
        .find(|m| m.id.as_str() == key)
        .map(|m| m.name.to_string())
        .unwrap_or_else(|| "Unknown action".into())
}

fn new_id() -> String {
    format!("ctl_{}", uuid::Uuid::new_v4().simple())
}

fn control(label: &str, kind: ControlKind, wide: bool) -> DeckControl {
    DeckControl {
        id: new_id(),
        label: label.into(),
        kind,
        hotkey: None,
        color: 0,
        wide,
    }
}

/// Deck of a new show: the match scoreboard as editable controls.
pub fn scoreboard_preset() -> Vec<DeckControl> {
    vec![
        control(
            "Match title",
            ControlKind::Text {
                key: "match.title".into(),
            },
            true,
        ),
        control(
            "Home team",
            ControlKind::Text {
                key: "match.team1.name".into(),
            },
            false,
        ),
        control(
            "Away team",
            ControlKind::Text {
                key: "match.team2.name".into(),
            },
            false,
        ),
        control(
            "Home score",
            ControlKind::Counter {
                key: "match.team1.score".into(),
                step: 1,
                min: Some(0),
            },
            false,
        ),
        control(
            "Away score",
            ControlKind::Counter {
                key: "match.team2.score".into(),
                step: 1,
                min: Some(0),
            },
            false,
        ),
    ]
}

/// Running state of a timer control.
#[derive(Debug, Clone, Default)]
pub struct TimerRun {
    since: Option<Instant>,
    elapsed: Duration,
}

impl TimerRun {
    pub fn running(&self) -> bool {
        self.since.is_some()
    }

    fn elapsed(&self) -> Duration {
        self.elapsed + self.since.map(|s| s.elapsed()).unwrap_or_default()
    }

    fn toggle(&mut self) {
        match self.since.take() {
            Some(s) => self.elapsed += s.elapsed(),
            None => self.since = Some(Instant::now()),
        }
    }
}

/// Clock text: `m:ss`, or `h:mm:ss` from one hour.
pub fn clock_text(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

/// Seconds shown by a timer, and whether a count-down has finished.
fn timer_secs(seconds: u32, count_down: bool, run: &TimerRun) -> (u64, bool) {
    let el = run.elapsed();
    if count_down {
        let total = Duration::from_secs(seconds as u64);
        let left = total.saturating_sub(el);
        // Round up so 4:59.2 shows 5:00 → 4:59 one second after start, as a clock does.
        let s = left.as_secs() + u64::from(left.subsec_nanos() > 0);
        (s, left.is_zero())
    } else {
        (el.as_secs(), false)
    }
}

/// Control being created or edited.
#[derive(Debug, Clone)]
pub struct DeckEditor {
    pub control: DeckControl,
    /// Index of the control being edited; `None` when adding.
    pub index: Option<usize>,
    pub capturing_hotkey: bool,
}

/// Runtime state of the deck.
#[derive(Debug, Default)]
pub struct DeckState {
    pub arranging: bool,
    pub editor: Option<DeckEditor>,
    pub timers: HashMap<String, TimerRun>,
}

const TILE_H: f32 = 124.0;
const GAP: f32 = 12.0;

/// What a click on a tile does.
enum TileAction {
    Activate,
    Step(i64),
    Set(zeno_data::DataValue),
    ResetTimer,
    Edit,
    Duplicate,
    Delete,
    Move(isize),
}

fn parse_value(raw: &str) -> zeno_data::DataValue {
    raw.trim()
        .parse::<i64>()
        .map(zeno_data::DataValue::from)
        .unwrap_or_else(|_| zeno_data::DataValue::from(raw.to_string()))
}

impl ZenocastApp {
    fn deck_value(&self, key: &str) -> Option<zeno_data::DataValue> {
        self.data_store.get(key)
    }

    /// Writes running timers into live data; called every frame from any mode so clocks keep
    /// ticking on air while the operator works elsewhere.
    pub fn tick_deck_timers(&mut self, ctx: &egui::Context) {
        let mut any_running = false;
        for c in &self.project.deck {
            let ControlKind::Timer {
                key,
                seconds,
                count_down,
            } = &c.kind
            else {
                continue;
            };
            let Some(run) = self.data_panel_state.deck.timers.get_mut(&c.id) else {
                continue;
            };
            let (secs, finished) = timer_secs(*seconds, *count_down, run);
            if finished && run.running() {
                run.toggle();
            }
            any_running |= run.running();
            let text = clock_text(secs);
            if self.data_store.get(key).map(|v| v.to_display_string()) != Some(text.clone()) {
                self.data_store.set(key.clone(), text);
            }
        }
        if any_running {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// Runs a control's main action (click on a button tile, or its hotkey).
    pub fn activate_deck_control(&mut self, index: usize) {
        let Some(c) = self.project.deck.get(index).cloned() else {
            return;
        };
        match &c.kind {
            ControlKind::Counter { .. } => self.step_counter(&c, 1),
            ControlKind::Text { .. } => {}
            ControlKind::Toggle { key, on, off } => {
                let now = self.deck_value(key).map(|v| v.to_display_string());
                let next = if now.as_deref() == Some(on.as_str()) {
                    off
                } else {
                    on
                };
                self.data_store.set(key.clone(), parse_value(next));
            }
            ControlKind::SetValue { key, value } => {
                self.data_store.set(key.clone(), parse_value(value));
            }
            ControlKind::Timer { .. } => {
                self.data_panel_state
                    .deck
                    .timers
                    .entry(c.id.clone())
                    .or_default()
                    .toggle();
            }
            ControlKind::Scene { scene_id } => self.take_scene_live(scene_id),
            ControlKind::Source { source_id } => self.toggle_source_visibility(source_id),
            ControlKind::Action { action } => {
                if let Some(id) = ActionId::from_key(action) {
                    self.dispatch_action(id);
                }
            }
        }
    }

    fn step_counter(&mut self, c: &DeckControl, dir: i64) {
        if let ControlKind::Counter { key, step, min } = &c.kind {
            let now = self.deck_value(key).and_then(|v| v.as_i64()).unwrap_or(0);
            let mut next = now + step * dir;
            if let Some(m) = min {
                next = next.max(*m);
            }
            self.data_store.set(key.clone(), next);
        }
    }

    /// Deck hotkeys; only while the Control Room is shown and nothing else wants the keys.
    fn deck_hotkeys(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() || self.data_panel_state.deck.editor.is_some() {
            return;
        }
        let combos: Vec<(usize, KeyCombo)> = self
            .project
            .deck
            .iter()
            .enumerate()
            .filter_map(|(i, c)| Some((i, KeyCombo::parse(c.hotkey.as_deref()?)?)))
            .collect();
        let hit: Vec<usize> = ctx.input(|i| {
            combos
                .iter()
                .filter(|(_, k)| k.matches(i))
                .map(|(i, _)| *i)
                .collect()
        });
        for i in hit {
            self.activate_deck_control(i);
        }
    }

    /// Draws the deck section.
    pub fn control_room_deck(&mut self, ui: &mut Ui, width: f32) {
        self.deck_hotkeys(ui.ctx());
        let arranging = self.data_panel_state.deck.arranging;

        ui.horizontal(|ui| {
            theme::section_label(ui, "Controls");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.menu_button(RichText::new("Add control").color(ACCENT), |ui| {
                    ui.set_min_width(220.0);
                    if ui.button("New control…").clicked() {
                        self.data_panel_state.deck.editor = Some(DeckEditor {
                            control: control("", KindTag::Counter.new_kind(), false),
                            index: None,
                            capturing_hotkey: false,
                        });
                        ui.close_menu();
                    }
                    ui.separator();
                    ui.label(RichText::new("Presets").size(11.0).color(TEXT_FAINT));
                    if ui.button("Scoreboard (two teams)").clicked() {
                        self.add_scoreboard_preset();
                        ui.close_menu();
                    }
                    if ui.button("Countdown timer").clicked() {
                        self.project.deck.push(control(
                            "Countdown",
                            KindTag::Timer.new_kind(),
                            false,
                        ));
                        ui.close_menu();
                    }
                    if ui.button("A button for every scene").clicked() {
                        let scenes: Vec<(String, String)> = self
                            .project
                            .scenes
                            .iter()
                            .map(|s| (s.id.clone(), s.name.clone()))
                            .collect();
                        for (id, name) in scenes {
                            self.project.deck.push(control(
                                &name,
                                ControlKind::Scene { scene_id: id },
                                false,
                            ));
                        }
                        ui.close_menu();
                    }
                });
                if !self.project.deck.is_empty()
                    && Button::new(if arranging { "Done" } else { "Arrange" })
                        .variant(if arranging {
                            crate::button::ButtonVariant::Primary
                        } else {
                            crate::button::ButtonVariant::Ghost
                        })
                        .height(26.0)
                        .tooltip("Reorder, edit and remove controls")
                        .show(ui)
                        .clicked()
                {
                    self.data_panel_state.deck.arranging = !arranging;
                }
            });
        });
        ui.add_space(8.0);

        if self.project.deck.is_empty() {
            self.deck_empty_state(ui, width);
        } else {
            self.deck_grid(ui, width, arranging);
        }
        self.deck_editor_window(ui.ctx());
    }

    fn add_scoreboard_preset(&mut self) {
        for (k, v) in [
            ("match.title", zeno_data::DataValue::from("Match")),
            ("match.team1.name", zeno_data::DataValue::from("Home")),
            ("match.team2.name", zeno_data::DataValue::from("Away")),
            ("match.team1.score", zeno_data::DataValue::from(0_i64)),
            ("match.team2.score", zeno_data::DataValue::from(0_i64)),
        ] {
            if self.data_store.get(k).is_none() {
                self.data_store.set(k, v);
            }
        }
        self.project.deck.extend(scoreboard_preset());
    }

    fn deck_empty_state(&mut self, ui: &mut Ui, width: f32) {
        let (rect, _) = ui.allocate_exact_size(vec2(width, 120.0), Sense::hover());
        let p = ui.painter();
        p.rect(
            rect,
            CornerRadius::same(10),
            SURFACE_1,
            Stroke::new(1.0_f32, BORDER),
            egui::StrokeKind::Inside,
        );
        p.text(
            rect.center() - vec2(0.0, 14.0),
            Align2::CENTER_CENTER,
            "Build the buttons you need for this show",
            strong(14.0),
            TEXT,
        );
        p.text(
            rect.center() + vec2(0.0, 12.0),
            Align2::CENTER_CENTER,
            "Scores, names, timers, scene and graphic buttons, each with its own hotkey. Use Add control.",
            egui::FontId::proportional(12.5),
            TEXT_MUTED,
        );
    }

    fn deck_grid(&mut self, ui: &mut Ui, width: f32, arranging: bool) {
        let cols = ((width + GAP) / (240.0 + GAP)).floor().clamp(1.0, 6.0) as usize;
        let unit = (width - GAP * (cols as f32 - 1.0)) / cols as f32;

        // Pack controls into rows; wide tiles take two columns when there is room.
        let mut rows: Vec<Vec<(usize, usize)>> = vec![Vec::new()];
        let mut used = 0;
        for (i, c) in self.project.deck.iter().enumerate() {
            let span = if c.wide && cols > 1 { 2 } else { 1 };
            if used + span > cols {
                rows.push(Vec::new());
                used = 0;
            }
            rows.last_mut().unwrap_or(&mut Vec::new()).push((i, span));
            used += span;
        }

        let mut actions: Vec<(usize, TileAction)> = Vec::new();
        for row in rows.iter().filter(|r| !r.is_empty()) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for &(i, span) in row {
                    let w = unit * span as f32 + GAP * (span as f32 - 1.0);
                    if let Some(a) = self.deck_tile(ui, i, vec2(w, TILE_H), arranging) {
                        actions.push((i, a));
                    }
                }
            });
            ui.add_space(GAP);
        }

        for (i, a) in actions {
            let Some(c) = self.project.deck.get(i).cloned() else {
                continue;
            };
            match a {
                TileAction::Activate => self.activate_deck_control(i),
                TileAction::Step(d) => self.step_counter(&c, d),
                TileAction::Set(v) => {
                    if let Some(k) = c.kind.data_key() {
                        self.data_store.set(k.to_string(), v);
                    }
                }
                TileAction::ResetTimer => {
                    self.data_panel_state.deck.timers.remove(&c.id);
                    self.data_panel_state
                        .deck
                        .timers
                        .insert(c.id.clone(), TimerRun::default());
                }
                TileAction::Edit => {
                    self.data_panel_state.deck.editor = Some(DeckEditor {
                        control: c,
                        index: Some(i),
                        capturing_hotkey: false,
                    });
                }
                TileAction::Duplicate => {
                    let mut copy = c;
                    copy.id = new_id();
                    copy.hotkey = None;
                    self.project.deck.insert(i + 1, copy);
                }
                TileAction::Delete => {
                    self.project.deck.remove(i);
                    if self.project.deck.is_empty() {
                        self.data_panel_state.deck.arranging = false;
                    }
                }
                TileAction::Move(d) => {
                    let j = i as isize + d;
                    if j >= 0 && (j as usize) < self.project.deck.len() {
                        self.project.deck.swap(i, j as usize);
                    }
                }
            }
        }
    }

    /// Draws one tile; returns what the operator did with it.
    fn deck_tile(&mut self, ui: &mut Ui, index: usize, size: egui::Vec2, arranging: bool) -> Option<TileAction> {
        let c = self.project.deck[index].clone();
        let (rect, bg) = ui.allocate_exact_size(size, Sense::click());
        let mut action = None;

        // State used for the frame colour.
        let on_air = match &c.kind {
            ControlKind::Scene { scene_id } => {
                self.project.active_scene_id.as_deref() == Some(scene_id.as_str())
            }
            _ => false,
        };
        let stroke = if on_air {
            Stroke::new(1.5_f32, RED_LIVE)
        } else if bg.hovered() && !arranging {
            Stroke::new(1.0_f32, BORDER_STRONG)
        } else {
            Stroke::new(1.0_f32, BORDER)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(10),
            SURFACE_1,
            stroke,
            egui::StrokeKind::Inside,
        );
        if c.color > 0 {
            let bar = egui::Rect::from_min_size(rect.min + vec2(0.0, 12.0), vec2(3.0, 22.0));
            ui.painter()
                .rect_filled(bar, CornerRadius::same(2), theme::label_color(c.color - 1));
        }

        let inner = rect.shrink2(vec2(14.0, 12.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::Min)),
        );
        let ui = &mut child;

        // Header: label, hotkey chip.
        ui.horizontal(|ui| {
            ui.set_width(inner.width());
            let title = if c.label.trim().is_empty() {
                c.kind.tag().label().to_string()
            } else {
                c.label.clone()
            };
            ui.add(
                egui::Label::new(RichText::new(title).font(strong(13.0)).color(TEXT_MUTED))
                    .truncate(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(k) = &c.hotkey {
                    let g = ui.painter().layout_no_wrap(
                        k.clone(),
                        egui::FontId::monospace(10.5),
                        TEXT_MUTED,
                    );
                    let (r, _) = ui.allocate_exact_size(g.size() + vec2(10.0, 6.0), Sense::hover());
                    ui.painter().rect(
                        r,
                        CornerRadius::same(4),
                        SURFACE_2,
                        Stroke::new(1.0_f32, BORDER),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().galley(r.min + vec2(5.0, 3.0), g, TEXT_MUTED);
                }
                if on_air {
                    theme::badge(ui, "ON AIR", TEXT, RED_LIVE);
                }
            });
        });
        ui.add_space(6.0);

        if arranging {
            ui.label(
                RichText::new(self.deck_summary(&c))
                    .size(12.0)
                    .color(TEXT_FAINT),
            );
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                ui.horizontal(|ui| {
                    if Button::new("Edit").secondary().height(28.0).show(ui).clicked() {
                        action = Some(TileAction::Edit);
                    }
                    if IconButton::new(IconKind::ChevronUp)
                        .tooltip("Move earlier")
                        .enabled(index > 0)
                        .show(ui)
                        .clicked()
                    {
                        action = Some(TileAction::Move(-1));
                    }
                    if IconButton::new(IconKind::ChevronDown)
                        .tooltip("Move later")
                        .enabled(index + 1 < self.project.deck.len())
                        .show(ui)
                        .clicked()
                    {
                        action = Some(TileAction::Move(1));
                    }
                    if IconButton::new(IconKind::Copy)
                        .ghost(true)
                        .tooltip("Duplicate")
                        .show(ui)
                        .clicked()
                    {
                        action = Some(TileAction::Duplicate);
                    }
                    if IconButton::new(IconKind::Trash)
                        .ghost(true)
                        .tooltip("Remove")
                        .show(ui)
                        .clicked()
                    {
                        action = Some(TileAction::Delete);
                    }
                });
            });
        } else if let Some(a) = self.deck_tile_body(ui, &c, inner.width()) {
            action = Some(a);
        }

        if !arranging {
            bg.context_menu(|ui| {
                if ui.button("Edit control…").clicked() {
                    action = Some(TileAction::Edit);
                    ui.close_menu();
                }
                if ui.button("Duplicate").clicked() {
                    action = Some(TileAction::Duplicate);
                    ui.close_menu();
                }
                if ui.button("Remove").clicked() {
                    action = Some(TileAction::Delete);
                    ui.close_menu();
                }
            });
        }
        action
    }

    fn deck_summary(&self, c: &DeckControl) -> String {
        let kind = c.kind.tag().label();
        match &c.kind {
            ControlKind::Scene { scene_id } => format!("{kind} · {}", self.scene_label(scene_id)),
            ControlKind::Source { source_id } => {
                format!("{kind} · {}", self.source_label(source_id))
            }
            ControlKind::Action { action } => format!("{kind} · {}", action_name(action)),
            k => format!("{kind} · {{{}}}", k.data_key().unwrap_or_default()),
        }
    }

    fn scene_label(&self, id: &str) -> String {
        self.project
            .scenes
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Missing scene".into())
    }

    fn source_label(&self, id: &str) -> String {
        self.project
            .scenes
            .iter()
            .find_map(|sc| {
                sc.sources
                    .iter()
                    .find(|s| s.id == id)
                    .map(|s| format!("{} › {}", sc.name, s.name))
            })
            .unwrap_or_else(|| "Missing source".into())
    }

    fn source_visible(&self, id: &str) -> Option<bool> {
        self.project
            .scenes
            .iter()
            .flat_map(|sc| &sc.sources)
            .find(|s| s.id == id)
            .map(|s| s.visible)
    }

    fn deck_tile_body(&mut self, ui: &mut Ui, c: &DeckControl, w: f32) -> Option<TileAction> {
        let mut action = None;
        let big = |ui: &mut Ui, text: String, selected: bool, w: f32| {
            Button::new(RichText::new(text).font(strong(15.0)))
                .variant(if selected {
                    crate::button::ButtonVariant::Primary
                } else {
                    crate::button::ButtonVariant::Secondary
                })
                .width(w)
                .height(52.0)
                .show(ui)
        };
        match &c.kind {
            ControlKind::Counter { key, min, .. } => {
                let n = self.deck_value(key).and_then(|v| v.as_i64()).unwrap_or(0);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let btn = 44.0;
                    let num_w = (w - btn * 2.0 - 16.0).max(40.0);
                    if IconButton::new(IconKind::Minus)
                        .size(vec2(btn, btn))
                        .icon_size(vec2(18.0, 18.0))
                        .enabled(min.is_none_or(|m| n > m))
                        .show(ui)
                        .clicked()
                    {
                        action = Some(TileAction::Step(-1));
                    }
                    ui.add_sized(
                        vec2(num_w, btn),
                        egui::Label::new(RichText::new(n.to_string()).font(strong(40.0)).color(TEXT)),
                    );
                    if IconButton::new(IconKind::Plus)
                        .size(vec2(btn, btn))
                        .icon_size(vec2(18.0, 18.0))
                        .color(ACCENT)
                        .show(ui)
                        .clicked()
                    {
                        action = Some(TileAction::Step(1));
                    }
                });
            }
            ControlKind::Text { key } => {
                let mut text = self
                    .deck_value(key)
                    .map(|v| v.to_display_string())
                    .unwrap_or_default();
                ui.add_space(8.0);
                let r = ui.add(
                    text_field(&mut text, w)
                        .font(strong(17.0))
                        .hint_text(format!("{{{key}}}"))
                        .min_size(vec2(w, 44.0))
                        .vertical_align(Align::Center),
                );
                if r.changed() {
                    action = Some(TileAction::Set(zeno_data::DataValue::from(text)));
                }
            }
            ControlKind::Toggle { key, on, .. } => {
                let now = self
                    .deck_value(key)
                    .map(|v| v.to_display_string())
                    .unwrap_or_default();
                let is_on = &now == on;
                ui.add_space(4.0);
                let shown = if now.is_empty() { "—".to_string() } else { now };
                if big(ui, shown, is_on, w).clicked() {
                    action = Some(TileAction::Activate);
                }
            }
            ControlKind::SetValue { key, value } => {
                let active = self
                    .deck_value(key)
                    .is_some_and(|v| v.to_display_string() == *value);
                ui.add_space(4.0);
                let shown = if value.is_empty() { "(empty)".to_string() } else { value.clone() };
                if big(ui, shown, active, w).clicked() {
                    action = Some(TileAction::Activate);
                }
            }
            ControlKind::Timer {
                seconds,
                count_down,
                ..
            } => {
                let run = self
                    .data_panel_state
                    .deck
                    .timers
                    .get(&c.id)
                    .cloned()
                    .unwrap_or_default();
                let (secs, finished) = timer_secs(*seconds, *count_down, &run);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        vec2((w - 96.0).max(60.0), 52.0),
                        egui::Label::new(
                            RichText::new(clock_text(secs))
                                .font(strong(38.0))
                                .color(if finished { RED_LIVE } else { TEXT }),
                        ),
                    );
                    if IconButton::new(if run.running() {
                        IconKind::Pause
                    } else {
                        IconKind::Play
                    })
                    .size(vec2(40.0, 40.0))
                    .color(ACCENT)
                    .tooltip(if run.running() { "Pause" } else { "Start" })
                    .enabled(!finished || run.running())
                    .show(ui)
                    .clicked()
                    {
                        action = Some(TileAction::Activate);
                    }
                    if IconButton::new(IconKind::RotateCcw)
                        .size(vec2(40.0, 40.0))
                        .tooltip("Reset")
                        .show(ui)
                        .clicked()
                    {
                        action = Some(TileAction::ResetTimer);
                    }
                });
            }
            ControlKind::Scene { scene_id } => {
                let on_air = self.project.active_scene_id.as_deref() == Some(scene_id.as_str());
                ui.add_space(4.0);
                let r = big(ui, self.scene_label(scene_id), on_air, w);
                if r.clicked() && !on_air {
                    action = Some(TileAction::Activate);
                }
            }
            ControlKind::Source { source_id } => {
                let vis = self.source_visible(source_id);
                ui.add_space(4.0);
                let text = match vis {
                    Some(true) => "Showing",
                    Some(false) => "Hidden",
                    None => "Missing source",
                };
                let r = big(ui, text.to_string(), vis == Some(true), w);
                if r.clicked() && vis.is_some() {
                    action = Some(TileAction::Activate);
                }
                r.on_hover_text(self.source_label(source_id));
            }
            ControlKind::Action { action: a } => {
                ui.add_space(4.0);
                if big(ui, action_name(a), false, w).clicked() {
                    action = Some(TileAction::Activate);
                }
            }
        }
        action
    }

    /// Modal that creates or edits a control.
    fn deck_editor_window(&mut self, ctx: &egui::Context) {
        let Some(mut ed) = self.data_panel_state.deck.editor.take() else {
            return;
        };
        let mut open = true;
        let mut save = false;
        let mut delete = false;
        let mut cancel = false;

        // Capture the hotkey before any widget sees the key.
        if ed.capturing_hotkey {
            let (esc, combo) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), KeyCombo::detect_pressed(i)));
            if esc {
                ed.capturing_hotkey = false;
            } else if let Some(k) = combo {
                ed.control.hotkey = Some(k.format_text());
                ed.capturing_hotkey = false;
            }
        } else if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }

        let keys: Vec<String> = {
            let mut k: Vec<String> = self.data_store.to_snapshot().values.keys().cloned().collect();
            k.sort();
            k
        };
        let scenes: Vec<(String, String)> = self
            .project
            .scenes
            .iter()
            .map(|s| (s.id.clone(), s.name.clone()))
            .collect();
        let sources: Vec<(String, String)> = self
            .project
            .scenes
            .iter()
            .flat_map(|sc| {
                sc.sources
                    .iter()
                    .map(move |s| (s.id.clone(), format!("{} › {}", sc.name, s.name)))
            })
            .collect();
        let conflict = ed
            .control
            .hotkey
            .as_deref()
            .and_then(|h| self.deck_hotkey_conflict(h, &ed.control.id));

        let title = if ed.index.is_some() { "Edit control" } else { "New control" };
        egui::Window::new(title)
            .id(egui::Id::new("deck_control_editor"))
            .open(&mut open)
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .default_width(460.0)
            .show(ctx, |ui| {
                ui.set_width(460.0);
                ui.spacing_mut().item_spacing.y = 8.0;

                field_label(ui, "Type");
                let tag = ed.control.kind.tag();
                ui.horizontal_wrapped(|ui| {
                    for t in KindTag::ALL {
                        let sel = t == tag;
                        let r = ui.add(
                            egui::Button::new(t.label())
                                .selected(sel)
                                .min_size(vec2(104.0, 30.0)),
                        );
                        if r.clicked() && !sel {
                            let old_key = ed.control.kind.data_key().map(str::to_string);
                            ed.control.kind = t.new_kind();
                            if let (Some(k), Some(slot)) = (old_key, ed.control.kind.data_key_mut()) {
                                if !k.is_empty() {
                                    *slot = k;
                                }
                            }
                        }
                    }
                });
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_lucide_icon(ui.painter(), ed.control.kind.tag().icon(), r, Stroke::new(1.5_f32, TEXT_FAINT));
                ui.painter().text(
                    r.right_center() + vec2(8.0, 0.0),
                    Align2::LEFT_CENTER,
                    ed.control.kind.tag().hint(),
                    egui::FontId::proportional(12.0),
                    TEXT_MUTED,
                );
                ui.add_space(4.0);

                field_label(ui, "Label");
                ui.add(text_field(&mut ed.control.label, 460.0).hint_text(ed.control.kind.tag().label()));

                match &mut ed.control.kind {
                    ControlKind::Counter { key, step, min } => {
                        key_field(ui, key, &keys);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Step").color(TEXT_MUTED));
                            ui.add(egui::DragValue::new(step).range(1..=1000));
                            ui.add_space(16.0);
                            let mut floor = min.is_some();
                            if ui.checkbox(&mut floor, "Never below 0").changed() {
                                *min = floor.then_some(0);
                            }
                        });
                    }
                    ControlKind::Text { key } => key_field(ui, key, &keys),
                    ControlKind::Toggle { key, on, off } => {
                        key_field(ui, key, &keys);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("On").color(TEXT_MUTED));
                            ui.add(text_field(on, 180.0));
                            ui.label(RichText::new("Off").color(TEXT_MUTED));
                            ui.add(text_field(off, 180.0));
                        });
                    }
                    ControlKind::SetValue { key, value } => {
                        key_field(ui, key, &keys);
                        field_label(ui, "Value");
                        ui.add(text_field(value, 460.0));
                    }
                    ControlKind::Timer {
                        key,
                        seconds,
                        count_down,
                    } => {
                        key_field(ui, key, &keys);
                        ui.horizontal(|ui| {
                            ui.radio_value(count_down, true, "Count down from");
                            ui.radio_value(count_down, false, "Count up");
                        });
                        if *count_down {
                            ui.horizontal(|ui| {
                                let mut m = *seconds / 60;
                                let mut s = *seconds % 60;
                                let a = ui.add(egui::DragValue::new(&mut m).range(0..=599).suffix(" min"));
                                let b = ui.add(egui::DragValue::new(&mut s).range(0..=59).suffix(" s"));
                                if a.changed() || b.changed() {
                                    *seconds = m * 60 + s;
                                }
                            });
                        }
                    }
                    ControlKind::Scene { scene_id } => {
                        field_label(ui, "Scene");
                        let shown = scenes
                            .iter()
                            .find(|(id, _)| id == scene_id)
                            .map(|(_, n)| n.clone())
                            .unwrap_or_else(|| "Choose a scene".into());
                        egui::ComboBox::from_id_salt("deck_scene")
                            .width(460.0)
                            .selected_text(shown)
                            .show_ui(ui, |ui| {
                                for (id, name) in &scenes {
                                    ui.selectable_value(scene_id, id.clone(), name);
                                }
                            });
                    }
                    ControlKind::Source { source_id } => {
                        field_label(ui, "Source");
                        let shown = sources
                            .iter()
                            .find(|(id, _)| id == source_id)
                            .map(|(_, n)| n.clone())
                            .unwrap_or_else(|| "Choose a source".into());
                        egui::ComboBox::from_id_salt("deck_source")
                            .width(460.0)
                            .selected_text(shown)
                            .show_ui(ui, |ui| {
                                for (id, name) in &sources {
                                    ui.selectable_value(source_id, id.clone(), name);
                                }
                            });
                    }
                    ControlKind::Action { action } => {
                        field_label(ui, "Action");
                        egui::ComboBox::from_id_salt("deck_action")
                            .width(460.0)
                            .selected_text(action_name(action))
                            .show_ui(ui, |ui| {
                                for m in deck_actions() {
                                    ui.selectable_value(action, m.id.as_str().to_string(), m.name)
                                        .on_hover_text(m.description);
                                }
                            });
                    }
                }
                if let Some(k) = ed.control.kind.data_key().filter(|k| !k.is_empty()) {
                    ui.label(
                        RichText::new(format!("Show it on air with {{{k}}} in any Text source."))
                            .size(12.0)
                            .color(TEXT_FAINT),
                    );
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        field_label(ui, "Hotkey");
                        ui.horizontal(|ui| {
                            let text = if ed.capturing_hotkey {
                                "Press a key…".to_string()
                            } else {
                                ed.control.hotkey.clone().unwrap_or_else(|| "None".into())
                            };
                            let r = ui.add(
                                egui::Button::new(RichText::new(text).monospace())
                                    .selected(ed.capturing_hotkey)
                                    .min_size(vec2(150.0, 30.0)),
                            );
                            if r.clicked() {
                                ed.capturing_hotkey = !ed.capturing_hotkey;
                            }
                            r.on_hover_text("Click, then press the key (Esc cancels). Works in the Control Room.");
                            if ed.control.hotkey.is_some()
                                && IconButton::new(IconKind::X)
                                    .ghost(true)
                                    .tooltip("Clear hotkey")
                                    .show(ui)
                                    .clicked()
                            {
                                ed.control.hotkey = None;
                            }
                        });
                    });
                    ui.add_space(20.0);
                    ui.vertical(|ui| {
                        field_label(ui, "Size");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut ed.control.wide, false, "Normal");
                            ui.selectable_value(&mut ed.control.wide, true, "Wide");
                        });
                    });
                });
                if let Some(c) = &conflict {
                    ui.label(
                        RichText::new(format!("Also used by {c}; both will run."))
                            .size(12.0)
                            .color(theme::AMBER_WARN),
                    );
                }

                field_label(ui, "Colour");
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for i in 0..=8u8 {
                        let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                        let p = ui.painter();
                        if i == 0 {
                            p.circle_stroke(r.center(), 8.0, Stroke::new(1.5_f32, TEXT_FAINT));
                            p.line_segment(
                                [r.center() + vec2(-5.0, 5.0), r.center() + vec2(5.0, -5.0)],
                                Stroke::new(1.5_f32, TEXT_FAINT),
                            );
                        } else {
                            p.circle_filled(r.center(), 8.0, theme::label_color(i - 1));
                        }
                        if ed.control.color == i {
                            p.circle_stroke(r.center(), 10.5, Stroke::new(1.5_f32, TEXT));
                        }
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            ed.control.color = i;
                        }
                    }
                });

                ui.add_space(10.0);
                let valid = match &ed.control.kind {
                    ControlKind::Scene { scene_id } => scenes.iter().any(|(id, _)| id == scene_id),
                    ControlKind::Source { source_id } => sources.iter().any(|(id, _)| id == source_id),
                    ControlKind::Action { action } => ActionId::from_key(action).is_some(),
                    k => k.data_key().is_some_and(|k| !k.trim().is_empty()),
                };
                ui.horizontal(|ui| {
                    if ed.index.is_some()
                        && Button::new("Remove").danger().height(30.0).show(ui).clicked()
                    {
                        delete = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if Button::new(if ed.index.is_some() { "Save" } else { "Add" })
                            .primary()
                            .enabled(valid)
                            .height(30.0)
                            .show(ui)
                            .clicked()
                        {
                            save = true;
                        }
                        if Button::new("Cancel").ghost().height(30.0).show(ui).clicked() {
                            cancel = true;
                        }
                    });
                });
            });

        if save {
            if let Some(k) = ed.control.kind.data_key_mut() {
                *k = k.trim().to_string();
            }
            ed.control.label = ed.control.label.trim().to_string();
            if let Some(key) = ed.control.kind.data_key().map(str::to_string) {
                if self.data_store.get(&key).is_none() {
                    let initial = match &ed.control.kind {
                        ControlKind::Counter { .. } => Some(zeno_data::DataValue::from(0_i64)),
                        ControlKind::Toggle { off, .. } => Some(parse_value(off)),
                        _ => None,
                    };
                    if let Some(v) = initial {
                        self.data_store.set(key, v);
                    }
                }
            }
            match ed.index {
                Some(i) if i < self.project.deck.len() => self.project.deck[i] = ed.control,
                _ => self.project.deck.push(ed.control),
            }
        } else if delete {
            if let Some(i) = ed.index.filter(|i| *i < self.project.deck.len()) {
                let removed = self.project.deck.remove(i);
                self.data_panel_state.deck.timers.remove(&removed.id);
            }
        } else if open && !cancel {
            self.data_panel_state.deck.editor = Some(ed);
        }
    }

    /// Names what else answers to `combo`: another deck control or a studio shortcut.
    fn deck_hotkey_conflict(&self, combo: &str, own_id: &str) -> Option<String> {
        let k = KeyCombo::parse(combo)?;
        if let Some(c) = self
            .project
            .deck
            .iter()
            .find(|c| c.id != own_id && c.hotkey.as_deref().and_then(KeyCombo::parse) == Some(k.clone()))
        {
            return Some(format!("the control \"{}\"", c.label));
        }
        MASTER_ACTION_DEFINITIONS
            .iter()
            .find(|m| self.project.settings.hotkeys.registry.get_combo(m.id) == Some(k.clone()))
            .map(|m| format!("the shortcut \"{}\"", m.name))
    }
}

fn field_label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(TEXT_MUTED));
}

/// Live-data key input with a list of existing keys.
fn key_field(ui: &mut Ui, key: &mut String, keys: &[String]) {
    field_label(ui, "Live data key");
    ui.horizontal(|ui| {
        ui.add(text_field(key, 410.0).hint_text("e.g. match.team1.score").font(egui::FontId::monospace(13.0)));
        egui::ComboBox::from_id_salt("deck_key_pick")
            .width(24.0)
            .selected_text("")
            .height(260.0)
            .show_ui(ui, |ui| {
                ui.set_min_width(240.0);
                if keys.is_empty() {
                    ui.label(RichText::new("No values yet").color(TEXT_FAINT));
                }
                for k in keys {
                    ui.selectable_value(key, k.clone(), RichText::new(k).monospace());
                }
            })
            .response
            .on_hover_text("Pick an existing value");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_formats() {
        assert_eq!(clock_text(0), "0:00");
        assert_eq!(clock_text(65), "1:05");
        assert_eq!(clock_text(3661), "1:01:01");
    }

    #[test]
    fn countdown_rounds_up_and_finishes() {
        let mut run = TimerRun::default();
        assert_eq!(timer_secs(300, true, &run), (300, false));
        run.elapsed = Duration::from_millis(800);
        assert_eq!(timer_secs(300, true, &run), (300, false));
        run.elapsed = Duration::from_millis(1000);
        assert_eq!(timer_secs(300, true, &run), (299, false));
        run.elapsed = Duration::from_secs(400);
        assert_eq!(timer_secs(300, true, &run), (0, true));
        assert_eq!(timer_secs(300, false, &run), (400, false));
    }

    #[test]
    fn deck_round_trips_and_defaults() {
        let deck = scoreboard_preset();
        let json = serde_json::to_string(&deck).unwrap();
        let back: Vec<DeckControl> = serde_json::from_str(&json).unwrap();
        assert_eq!(deck, back);
        let c: DeckControl = serde_json::from_str(
            r#"{"id":"a","label":"Score","kind":{"type":"counter","key":"s"}}"#,
        )
        .unwrap();
        assert_eq!(
            c.kind,
            ControlKind::Counter {
                key: "s".into(),
                step: 1,
                min: None
            }
        );
    }
}
