//! Project management, serialization (.arxproj), 30s autosave, and crash recovery.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::settings::StudioSettings;

/// Project error enumeration.
#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("Project file corrupt or unsupported version: {0}")]
    InvalidFormat(String),
}

/// Source type tag for UI reconstruction.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SourceKind {
    DisplayCapture,
    WindowCapture,
    CameraFeed,
    MediaFile,
    Image,
    Color,
    Text,
    AudioInput,
    AudioOutput,
    ArxOverlay,
    Browser,
}

/// Scaling filter for source texture sampling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ScaleFilter {
    #[default]
    Bilinear,
    Point,
    Bicubic,
    Lanczos,
}

/// Blending method for color space math.
pub use zeno_core::BlendingMethod;

/// Preview monitor scaling mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PreviewScalingMode {
    #[default]
    ScaleToWindow,
    Canvas1To1,
    Output1To1,
}

/// Serialized source item in a scene.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceDefinition {
    pub id: String,
    /// Reference to underlying backend source in SourceRegistry.
    /// If None, defaults to `id` for backwards compatibility.
    #[serde(default)]
    pub source_id: Option<String>,
    pub name: String,
    pub kind: SourceKind,
    pub target: String,
    pub visible: bool,
    pub locked: bool,
    pub volume: f32,
    pub muted: bool,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub rotation: f32,
    #[serde(default)]
    pub blend_mode: zeno_engine::BlendMode,
    #[serde(default)]
    pub scale_filter: ScaleFilter,
    #[serde(default)]
    pub blend_method: BlendingMethod,
    #[serde(default)]
    pub show_transition: Option<String>,
    #[serde(default)]
    pub hide_transition: Option<String>,
    #[serde(default)]
    pub filters: zeno_core::FilterChain,
    /// Kind-specific backend configuration (colour, text, media path, URL…).
    #[serde(default)]
    pub settings: SourceSettings,
}

/// Kind-specific configuration persisted with each source so it can be rebuilt on load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourceSettings {
    /// Fill colour (Color) or text colour (Text), linear RGBA.
    pub color: [f32; 4],
    /// Text content for Text sources.
    pub text: String,
    /// Font size in pixels for Text sources.
    pub font_size: f32,
    /// Media / image file path.
    pub file_path: String,
    /// Browser source URL.
    pub url: String,
    /// Loop media playback.
    pub looping: bool,
    /// Draw the mouse cursor into display/window captures.
    pub capture_cursor: bool,
    /// Typeface for Text sources (one of `zeno_media::FONT_FAMILIES`).
    pub font_family: String,
    /// Horizontal alignment for Text sources: "left", "center" or "right".
    pub text_align: String,
}

impl Default for SourceSettings {
    fn default() -> Self {
        Self {
            color: [1.0, 1.0, 1.0, 1.0],
            text: String::new(),
            font_size: 64.0,
            file_path: String::new(),
            url: String::new(),
            looping: true,
            capture_cursor: true,
            font_family: zeno_media::DEFAULT_FONT.to_string(),
            text_align: "center".to_string(),
        }
    }
}

impl SourceDefinition {
    /// Returns the underlying SourceId string in SourceRegistry.
    pub fn underlying_source_id(&self) -> &str {
        self.source_id.as_deref().unwrap_or(&self.id)
    }
}

impl Default for SourceDefinition {
    fn default() -> Self {
        Self {
            id: String::new(),
            source_id: None,
            name: String::new(),
            kind: SourceKind::DisplayCapture,
            target: String::new(),
            visible: true,
            locked: false,
            volume: 1.0,
            muted: false,
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
            rotation: 0.0,
            blend_mode: zeno_engine::BlendMode::Normal,
            scale_filter: ScaleFilter::Bilinear,
            blend_method: BlendingMethod::Linear,
            show_transition: None,
            hide_transition: None,
            filters: zeno_core::FilterChain::default(),
            settings: SourceSettings::default(),
        }
    }
}

/// Serialized scene containing ordered source items.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneDefinition {
    pub id: String,
    pub name: String,
    pub sources: Vec<SourceDefinition>,
}

/// Root Zenocast broadcast production project (`.arxproj`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub format_version: u32,
    pub name: String,
    pub scenes: Vec<SceneDefinition>,
    pub active_scene_id: Option<String>,
    pub preview_scene_id: Option<String>,
    pub settings: StudioSettings,
    pub last_modified: u64,
    /// Live data values (scoreboard, titles…) saved with the show.
    #[serde(default)]
    pub live_data: std::collections::BTreeMap<String, serde_json::Value>,
    /// Spreadsheet (CSV / XLSX) that feeds live data: column A key, column B value.
    #[serde(default)]
    pub data_feed: Option<String>,
    /// Operator controls of the Control Room. Shows saved before the deck existed get the
    /// scoreboard they used to have.
    #[serde(default = "crate::control_deck::scoreboard_preset")]
    pub deck: Vec<crate::control_deck::DeckControl>,
    #[serde(skip, default)]
    pub preview_working_sources: Option<(String, Vec<SourceDefinition>)>,
}

/// Builds a source definition for the starter project.
#[allow(clippy::too_many_arguments)]
fn starter_source(
    id: &str,
    name: &str,
    kind: SourceKind,
    target: &str,
    (x, y, w, h): (f32, f32, f32, f32),
    settings: SourceSettings,
) -> SourceDefinition {
    SourceDefinition {
        id: id.into(),
        name: name.into(),
        kind,
        target: target.into(),
        x,
        y,
        width: w,
        height: h,
        settings,
        ..Default::default()
    }
}

impl Project {
    /// A ready-to-use show for new users: Starting Soon, Live (screen + camera + data-bound
    /// scoreboard + audio) and Be Right Back, all at 1920×1080.
    pub fn starter() -> Self {
        let bg = [0.035, 0.04, 0.07, 1.0];
        let accent = [0.43, 0.45, 0.96, 1.0];
        let white = [0.96, 0.97, 0.98, 1.0];
        let muted = [0.62, 0.65, 0.72, 1.0];
        let text = |t: &str, size: f32, color: [f32; 4], font: &str| SourceSettings {
            text: t.into(),
            font_size: size,
            color,
            font_family: font.into(),
            ..Default::default()
        };
        let color = |c: [f32; 4]| SourceSettings {
            color: c,
            ..Default::default()
        };

        let starting = SceneDefinition {
            id: "scene_starting".into(),
            name: "Starting Soon".into(),
            sources: vec![
                starter_source(
                    "starting_bg",
                    "Background",
                    SourceKind::Color,
                    "",
                    (0.0, 0.0, 1920.0, 1080.0),
                    color(bg),
                ),
                starter_source(
                    "starting_bar",
                    "Accent Bar",
                    SourceKind::Color,
                    "",
                    (900.0, 590.0, 120.0, 6.0),
                    color(accent),
                ),
                starter_source(
                    "starting_title",
                    "Title",
                    SourceKind::Text,
                    "",
                    (160.0, 380.0, 1600.0, 200.0),
                    text("STARTING SOON", 150.0, white, "Inter Display Black"),
                ),
                starter_source(
                    "starting_subtitle",
                    "Subtitle",
                    SourceKind::Text,
                    "",
                    (260.0, 620.0, 1400.0, 80.0),
                    text("{match.title}", 40.0, muted, "Inter Medium"),
                ),
            ],
        };

        let live = SceneDefinition {
            id: "scene_live".into(),
            name: "Live".into(),
            sources: vec![
                starter_source("live_display", "Screen", SourceKind::DisplayCapture, "Display 1", (0.0, 0.0, 1920.0, 1080.0), SourceSettings::default()),
                starter_source("live_cam", "Camera", SourceKind::CameraFeed, "", (1400.0, 760.0, 480.0, 270.0), SourceSettings::default()),
                starter_source("score_bg", "Scoreboard Plate", SourceKind::Color, "", (560.0, 28.0, 800.0, 72.0), color([0.02, 0.02, 0.04, 0.82])),
                starter_source(
                    "score_text",
                    "Scoreboard",
                    SourceKind::Text,
                    "",
                    (560.0, 28.0, 800.0, 72.0),
                    text(
                        "{match.team1.name}   {match.team1.score} : {match.team2.score}   {match.team2.name}",
                        40.0,
                        white,
                        "Inter SemiBold",
                    ),
                ),
                starter_source("live_mic", "Microphone", SourceKind::AudioInput, "", (0.0, 0.0, 0.0, 0.0), SourceSettings::default()),
                starter_source("live_desktop", "Desktop Audio", SourceKind::AudioOutput, "", (0.0, 0.0, 0.0, 0.0), SourceSettings::default()),
            ],
        };

        let brb = SceneDefinition {
            id: "scene_brb".into(),
            name: "Be Right Back".into(),
            sources: vec![
                starter_source("brb_bg", "Background", SourceKind::Color, "", (0.0, 0.0, 1920.0, 1080.0), color(bg)),
                starter_source(
                    "brb_title",
                    "Title",
                    SourceKind::Text,
                    "",
                    (160.0, 400.0, 1600.0, 200.0),
                    text("BE RIGHT BACK", 150.0, white, "Inter Display Black"),
                ),
                starter_source(
                    "brb_score",
                    "Score",
                    SourceKind::Text,
                    "",
                    (360.0, 620.0, 1200.0, 80.0),
                    text("{match.team1.name}  {match.team1.score} : {match.team2.score}  {match.team2.name}", 40.0, muted, "Inter Medium"),
                ),
            ],
        };

        let mut live_data = std::collections::BTreeMap::new();
        live_data.insert(
            "match.title".into(),
            serde_json::json!("Grand Final · Best of 3"),
        );
        live_data.insert("match.team1.name".into(), serde_json::json!("Home"));
        live_data.insert("match.team2.name".into(), serde_json::json!("Away"));
        live_data.insert("match.team1.score".into(), serde_json::json!(0));
        live_data.insert("match.team2.score".into(), serde_json::json!(0));

        Self {
            name: "My Show".into(),
            scenes: vec![starting, live, brb],
            active_scene_id: Some("scene_starting".into()),
            preview_scene_id: Some("scene_starting".into()),
            live_data,
            ..Self::default()
        }
    }
}

impl Default for Project {
    fn default() -> Self {
        let default_scene_1 = SceneDefinition {
            id: "scene_gameplay".into(),
            name: "Gameplay Main".into(),
            sources: vec![
                SourceDefinition {
                    id: "src_display".into(),
                    name: "Main Display (WGC)".into(),
                    kind: SourceKind::DisplayCapture,
                    target: "Display 1".into(),
                    visible: true,
                    locked: false,
                    volume: 1.0,
                    muted: false,
                    x: 0.0,
                    y: 0.0,
                    width: 1920.0,
                    height: 1080.0,
                    rotation: 0.0,
                    ..Default::default()
                },
                SourceDefinition {
                    id: "src_cam".into(),
                    name: "Player Cam".into(),
                    kind: SourceKind::CameraFeed,
                    target: "Media Foundation Cam 0".into(),
                    visible: true,
                    locked: false,
                    volume: 1.0,
                    muted: false,
                    x: 1440.0,
                    y: 810.0,
                    width: 480.0,
                    height: 270.0,
                    rotation: 0.0,
                    ..Default::default()
                },
            ],
        };

        let default_scene_2 = SceneDefinition {
            id: "scene_brb".into(),
            name: "Be Right Back".into(),
            sources: vec![SourceDefinition {
                id: "src_brb_overlay".into(),
                name: "BRB Lower-Third".into(),
                kind: SourceKind::ArxOverlay,
                target: "templates/esports/brb.arx".into(),
                visible: true,
                locked: true,
                volume: 1.0,
                muted: false,
                x: 0.0,
                y: 0.0,
                width: 1920.0,
                height: 1080.0,
                rotation: 0.0,
                ..Default::default()
            }],
        };

        Self {
            format_version: 1,
            name: "Untitled Broadcast".into(),
            scenes: vec![default_scene_1, default_scene_2],
            active_scene_id: Some("scene_gameplay".into()),
            preview_scene_id: Some("scene_brb".into()),
            settings: StudioSettings::default(),
            last_modified: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            live_data: Default::default(),
            data_feed: None,
            deck: crate::control_deck::scoreboard_preset(),
            preview_working_sources: None,
        }
    }
}

impl Project {
    /// Resolves which scene ID is currently editable:
    /// In Studio Mode: Preview scene (`preview_scene_id`).
    /// In Normal Mode: Program / Live scene (`active_scene_id`).
    pub fn editable_scene_id(&self, studio_mode: bool) -> Option<String> {
        if studio_mode {
            self.preview_scene_id.clone()
        } else {
            self.active_scene_id.clone()
        }
    }

    /// Resolves the sources for the currently editable scene:
    /// In Studio Mode: Preview working sources.
    /// In Normal Mode: Program scene sources from `self.scenes`.
    pub fn editable_sources(&self, studio_mode: bool) -> Vec<SourceDefinition> {
        if studio_mode {
            self.preview_sources()
        } else {
            if let Some(ref act_id) = self.active_scene_id {
                if let Some(sc) = self.scenes.iter().find(|s| &s.id == act_id) {
                    return sc.sources.clone();
                }
            }
            self.preview_sources()
        }
    }

    /// Gets a mutable reference to the sources of the currently editable scene:
    /// In Studio Mode: Preview working copy (`preview_working_sources`).
    /// In Normal Mode: Directly modifies the active scene's sources in `self.scenes`.
    pub fn editable_sources_mut(
        &mut self,
        studio_mode: bool,
    ) -> Option<&mut Vec<SourceDefinition>> {
        if studio_mode {
            self.preview_working_sources_mut()
        } else {
            let act_id = self.active_scene_id.clone()?;
            self.scenes
                .iter_mut()
                .find(|s| s.id == act_id)
                .map(|s| &mut s.sources)
        }
    }

    /// Returns the active sources for Preview (working copy if present, else cloned from scene).
    pub fn preview_sources(&self) -> Vec<SourceDefinition> {
        if let Some(ref prev_id) = self.preview_scene_id {
            if let Some((ref w_id, ref sources)) = self.preview_working_sources {
                if w_id == prev_id {
                    return sources.clone();
                }
            }
            if let Some(sc) = self.scenes.iter().find(|s| &s.id == prev_id) {
                return sc.sources.clone();
            }
        }
        Vec::new()
    }

    /// Gets a mutable reference to the preview working sources, initializing from saved scene if needed.
    pub fn preview_working_sources_mut(&mut self) -> Option<&mut Vec<SourceDefinition>> {
        let prev_id = self.preview_scene_id.clone()?;
        let needs_init = match self.preview_working_sources {
            Some((ref id, _)) => id != &prev_id,
            None => true,
        };
        if needs_init {
            let sources = self
                .scenes
                .iter()
                .find(|s| s.id == prev_id)
                .map(|s| s.sources.clone())
                .unwrap_or_default();
            self.preview_working_sources = Some((prev_id, sources));
        }
        self.preview_working_sources.as_mut().map(|(_, s)| s)
    }

    /// Commits preview working sources into the saved scene.
    pub fn commit_preview_working_sources(&mut self) {
        if let Some((ref prev_id, ref sources)) = self.preview_working_sources {
            if let Some(sc) = self.scenes.iter_mut().find(|s| &s.id == prev_id) {
                sc.sources = sources.clone();
            }
        }
    }

    /// Saves the project to disk as pretty JSON.
    pub fn save_to_file(&mut self, path: &Path) -> Result<(), ProjectError> {
        self.commit_preview_working_sources();
        self.last_modified = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json)?;
        Ok(())
    }

    /// Loads and parses an existing `.arxproj` from disk.
    pub fn load_from_file(path: &Path) -> Result<Self, ProjectError> {
        let content = fs::read_to_string(path)?;
        let project: Self = serde_json::from_str(&content)?;

        if project.format_version == 0 || project.format_version > 1 {
            return Err(ProjectError::InvalidFormat(format!(
                "Unsupported project format version: {}",
                project.format_version
            )));
        }

        Ok(project)
    }
}

/// Periodic 30-second background autosaver and crash restorer.
pub struct Autosaver {
    last_save: Instant,
    autosave_path: PathBuf,
    interval: Duration,
}

impl Autosaver {
    /// Initializes autosaver targeting the designated directory.
    pub fn new(directory: &Path) -> Self {
        Self {
            last_save: Instant::now(),
            autosave_path: directory.join(".autosave.arxproj"),
            interval: Duration::from_secs(30),
        }
    }

    /// Changes the autosave interval (tests).
    pub fn with_interval(mut self, interval: Duration) -> Self {
        self.interval = interval;
        self
    }

    /// Saves the project every 30 seconds; returns `true` when an autosave was written.
    pub fn check_and_save(&mut self, project: &mut Project) -> bool {
        if self.last_save.elapsed() < self.interval {
            return false;
        }
        self.last_save = Instant::now();
        let result = match self.autosave_path.parent() {
            Some(dir) => fs::create_dir_all(dir).map_err(|e| e.to_string()),
            None => Ok(()),
        }
        .and_then(|_| {
            project
                .save_to_file(&self.autosave_path)
                .map_err(|e| e.to_string())
        });
        match result {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("Autosave failed: {e}");
                false
            }
        }
    }

    /// Checks if a previous crash recovery file is present on disk.
    pub fn check_crash_recovery(directory: &Path) -> Option<PathBuf> {
        let recovery = directory.join(".autosave.arxproj");
        if recovery.exists() {
            Some(recovery)
        } else {
            None
        }
    }

    /// Cleans up the autosave marker upon normal exit.
    pub fn clear_crash_recovery(directory: &Path) {
        let recovery = directory.join(".autosave.arxproj");
        let _ = fs::remove_file(recovery);
    }
}
