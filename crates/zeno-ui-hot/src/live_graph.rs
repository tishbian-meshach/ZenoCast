//! Builds the live source graph (backends + compositor scenes) from the project model.
//!
//! The project file is the single source of truth: every source definition carries enough
//! configuration to recreate its backend, so loading a project, starting a new one, or
//! launching the app all go through [`ZenocastApp::rebuild_live_graph`].

use std::collections::HashSet;

use zeno_compositor::{Scene, SceneItem, SceneItemSource};
use zeno_media::{
    AudioCaptureSource, BrowserSource, CameraCaptureSource, ColorSource, DisplayCaptureSource,
    ImageSource, Source, TextSource, VideoSource, WindowCaptureSource,
};

use crate::app::{string_to_scene_id, string_to_source_id, ZenocastApp};
use crate::project::{BlendingMethod, SourceDefinition, SourceKind, SourceSettings};

/// File extensions decoded as video by the media source.
pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "mkv", "webm", "avi", "flv", "ts", "m4v"];

/// Returns `true` when `path` looks like a video file (as opposed to a still image).
pub fn is_video_path(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| VIDEO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Parses the display index from a `"Display N"` target (1-based in the UI).
pub fn display_index(target: &str) -> usize {
    target
        .strip_prefix("Display ")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .map(|n| n.saturating_sub(1))
        .unwrap_or(0)
}

/// Parses a legacy `"rgba(r,g,b,a)"` colour target.
fn parse_rgba(target: &str) -> Option<[f32; 4]> {
    let inner = target.trim().strip_prefix("rgba(")?.strip_suffix(')')?;
    let v: Vec<f32> = inner
        .split(',')
        .filter_map(|p| p.trim().parse().ok())
        .collect();
    (v.len() == 4).then(|| [v[0], v[1], v[2], v[3]])
}

/// The source's settings, filling gaps from the legacy `target` field of older projects.
pub fn effective_settings(def: &SourceDefinition) -> SourceSettings {
    let mut st = def.settings.clone();
    match def.kind {
        SourceKind::Image | SourceKind::MediaFile if st.file_path.is_empty() => {
            st.file_path = def.target.clone();
        }
        SourceKind::Text if st.text.is_empty() => st.text = def.target.clone(),
        SourceKind::Browser if st.url.is_empty() => st.url = def.target.clone(),
        SourceKind::Color if st.color == SourceSettings::default().color => {
            if let Some(c) = parse_rgba(&def.target) {
                st.color = c;
            }
        }
        _ => {}
    }
    st
}

/// Creates the backend for a source definition (not yet started).
pub fn build_source_backend(def: &SourceDefinition) -> Box<dyn Source> {
    let mut backend = build_backend_inner(def);
    backend.set_name(def.name.clone());
    backend
}

fn build_backend_inner(def: &SourceDefinition) -> Box<dyn Source> {
    let id = string_to_source_id(def.underlying_source_id());
    let w = def.width.max(1.0) as u32;
    let h = def.height.max(1.0) as u32;
    let st = &effective_settings(def);
    match def.kind {
        SourceKind::Color => Box::new(ColorSource::new(&def.name, st.color, w, h).with_id(id)),
        SourceKind::DisplayCapture => {
            let mut disp = DisplayCaptureSource::from_index(display_index(&def.target))
                .or_else(|_| DisplayCaptureSource::primary())
                .unwrap_or_else(|_| DisplayCaptureSource::default_or_fallback());
            disp.set_name(def.name.clone());
            disp.set_capture_cursor(st.capture_cursor);
            Box::new(disp.with_id(id))
        }
        SourceKind::WindowCapture => {
            let mut win = if def.target.is_empty() || def.target == "Select Window..." {
                WindowCaptureSource::default_or_fallback()
            } else {
                WindowCaptureSource::from_title(&def.target)
            };
            win.set_name(def.name.clone());
            win.set_capture_cursor(st.capture_cursor);
            Box::new(win.with_id(id))
        }
        SourceKind::CameraFeed => {
            let cam = if def.target.is_empty() {
                CameraCaptureSource::default_or_fallback()
            } else {
                CameraCaptureSource::from_name_or_id(&def.target)
            };
            Box::new(cam.with_id(id))
        }
        SourceKind::Text => Box::new(
            TextSource::new(&def.name, &st.text, st.font_size, st.color, w, h)
                .with_font(&st.font_family)
                .with_align(zeno_media::TextAlign::parse(&st.text_align))
                .with_id(id),
        ),
        SourceKind::Image => Box::new(ImageSource::new(&def.name, &st.file_path).with_id(id)),
        SourceKind::MediaFile => {
            if is_video_path(&st.file_path) {
                let mut vid = VideoSource::new(&def.name, &st.file_path).with_id(id);
                vid.set_looping(st.looping);
                Box::new(vid)
            } else {
                Box::new(ImageSource::new(&def.name, &st.file_path).with_id(id))
            }
        }
        SourceKind::AudioInput => {
            let mut aud = AudioCaptureSource::new_input(&def.name, &def.target).with_id(id);
            aud.set_volume(def.volume);
            aud.set_muted(def.muted);
            Box::new(aud)
        }
        SourceKind::AudioOutput => {
            let mut aud = AudioCaptureSource::new_output(&def.name, &def.target).with_id(id);
            aud.set_volume(def.volume);
            aud.set_muted(def.muted);
            Box::new(aud)
        }
        SourceKind::Browser => Box::new(BrowserSource::new(&st.url, w, h).with_id(id)),
        SourceKind::ArxOverlay => {
            Box::new(ColorSource::new(&def.name, [0.0, 0.0, 0.0, 0.0], w, h).with_id(id))
        }
    }
}

/// Creates the compositor item for a source definition on a canvas of the given size.
pub fn scene_item_for(def: &SourceDefinition, canvas_w: f32, canvas_h: f32) -> SceneItem {
    let src_id = string_to_source_id(def.underlying_source_id());
    let mut item = SceneItem::new(&def.name, SceneItemSource::Source(src_id))
        .with_position(def.x + def.width / 2.0, def.y + def.height / 2.0)
        .with_scale(def.width / canvas_w, def.height / canvas_h);
    item.id = string_to_source_id(&def.id).0;
    item.transform.rotation_degrees = def.rotation;
    item.visible = def.visible;
    item.locked = def.locked;
    item.blend_mode = def.blend_mode;
    item.blending_method = match def.blend_method {
        BlendingMethod::Linear => zeno_core::BlendingMethod::Linear,
        BlendingMethod::SrgbOff => zeno_core::BlendingMethod::SrgbOff,
    };
    item.filters = def.filters.clone();
    item
}

/// Replaces `{data.path}` placeholders with live values. Unknown keys are left as-is so the
/// operator can see what is missing; `{{` and `}}` produce literal braces.
pub fn resolve_template(template: &str, store: &zeno_data::DataStore) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(stripped) = after.strip_prefix('{') {
            out.push('{');
            rest = stripped;
            continue;
        }
        match after.find('}') {
            Some(end) => {
                let key = after[..end].trim();
                match store.get(key) {
                    Some(v) if !key.is_empty() => out.push_str(&v.to_display_string()),
                    _ => {
                        out.push('{');
                        out.push_str(&after[..end]);
                        out.push('}');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(&rest.replace("}}", "}"));
    out
}

impl ZenocastApp {
    /// Pushes resolved `{placeholder}` text into data-bound Text sources when values change.
    pub fn tick_text_bindings(&mut self) {
        let (Some(device), Some(queue)) = (self.wgpu_device.clone(), self.wgpu_queue.clone())
        else {
            return;
        };
        let bound: Vec<(String, SourceDefinition)> = self
            .project
            .scenes
            .iter()
            .flat_map(|s| &s.sources)
            .filter(|d| d.kind == SourceKind::Text && d.settings.text.contains('{'))
            .map(|d| (d.underlying_source_id().to_string(), d.clone()))
            .collect();
        for (id, def) in bound {
            let text = resolve_template(&def.settings.text, &self.data_store);
            if self.text_binding_cache.get(&id) == Some(&text) {
                continue;
            }
            let props = zeno_media::SourceProperties::Text {
                text: text.clone(),
                font_family: def.settings.font_family.clone(),
                font_size: def.settings.font_size,
                color: def.settings.color,
            };
            if let Some(src) = self
                .source_registry
                .write()
                .get_mut(string_to_source_id(&id))
            {
                let _ = src.update_properties(&props, &device, &queue);
            }
            self.text_binding_cache.insert(id, text);
        }
    }

    /// Brings backends and compositor scenes in line with the project without restarting
    /// sources that are still in use (used after undo/redo and bulk edits).
    pub fn reconcile_live_graph(&mut self) {
        let mut wanted: HashSet<String> = HashSet::new();
        let mut to_create: Vec<SourceDefinition> = Vec::new();
        {
            let registry = self.source_registry.read();
            for def in self.project.scenes.iter().flat_map(|s| &s.sources) {
                let id = def.underlying_source_id().to_string();
                if wanted.insert(id.clone()) && !registry.contains(string_to_source_id(&id)) {
                    to_create.push(def.clone());
                }
            }
        }
        let wanted_ids: HashSet<_> = wanted.iter().map(|id| string_to_source_id(id)).collect();
        {
            let mut registry = self.source_registry.write();
            let stale: Vec<_> = registry
                .list()
                .into_iter()
                .map(|(id, ..)| id)
                // Registry ids are derived from the project's string ids, so compare in
                // that form (comparing `id.to_string()` treated every source as stale).
                .filter(|id| !wanted_ids.contains(id))
                .collect();
            for id in stale {
                if let Some(mut src) = registry.force_unregister(id) {
                    src.stop();
                }
            }
            for def in to_create {
                let mut backend = build_source_backend(&def);
                if let (Some(dev), Some(q)) = (&self.wgpu_device, &self.wgpu_queue) {
                    let _ = backend.start(dev, q);
                }
                registry.register(backend);
            }
        }
        self.text_binding_cache.clear();

        if let Some(ref mut comp) = *self.compositor.write() {
            comp.clear_scenes();
            let (cw, ch) = (comp.width() as f32, comp.height() as f32);
            for scene_def in &self.project.scenes {
                let mut scene = Scene::new(&scene_def.name);
                scene.id = string_to_scene_id(&scene_def.id);
                for def in &scene_def.sources {
                    scene.add_item(scene_item_for(def, cw, ch));
                }
                comp.add_scene(scene);
            }
            if let Some(ref act) = self.project.active_scene_id {
                comp.set_program(string_to_scene_id(act));
            }
            let preview = self
                .project
                .preview_scene_id
                .clone()
                .or_else(|| self.project.active_scene_id.clone());
            if let Some(prev) = preview {
                comp.preview_working_scene = None;
                comp.set_preview(string_to_scene_id(&prev));
                // Keep un-committed Studio Mode edits visible in the preview.
                if let Some((ref wid, ref sources)) = self.project.preview_working_sources {
                    if *wid == prev {
                        if let Some(working) = comp.preview_working_scene_mut() {
                            working.items =
                                sources.iter().map(|d| scene_item_for(d, cw, ch)).collect();
                        }
                    }
                }
            }
        }
    }

    /// Copies the live data store into the project (so it is saved with the show).
    pub fn capture_live_data(&mut self) {
        self.project.live_data = self.data_store.to_snapshot().values.into_iter().collect();
    }

    /// Recreates every source backend and compositor scene from `self.project`, and loads
    /// the project's saved live data into the data store.
    pub fn rebuild_live_graph(&mut self) {
        self.text_binding_cache.clear();
        self.data_store.clear();
        for (key, value) in &self.project.live_data {
            self.data_store
                .set(key.clone(), zeno_data::DataValue::from_json(value));
        }
        let mut registry = self.source_registry.write();
        registry.clear();

        let mut seen = HashSet::new();
        for def in self.project.scenes.iter().flat_map(|s| &s.sources) {
            let underlying = def.underlying_source_id().to_string();
            if !seen.insert(underlying) {
                continue;
            }
            let mut backend = build_source_backend(def);
            if let (Some(dev), Some(q)) = (&self.wgpu_device, &self.wgpu_queue) {
                if let Err(e) = backend.start(dev, q) {
                    tracing::warn!("Source '{}' failed to start: {}", def.name, e);
                }
            }
            registry.register(backend);
        }
        drop(registry);

        if let Some(ref mut comp) = *self.compositor.write() {
            comp.clear_scenes();
            let (cw, ch) = (comp.width() as f32, comp.height() as f32);
            for scene_def in &self.project.scenes {
                let mut scene = Scene::new(&scene_def.name);
                scene.id = string_to_scene_id(&scene_def.id);
                for def in &scene_def.sources {
                    scene.add_item(scene_item_for(def, cw, ch));
                }
                comp.add_scene(scene);
            }
            if let Some(ref act) = self.project.active_scene_id {
                comp.set_program(string_to_scene_id(act));
            }
            if let Some(ref prev) = self
                .project
                .preview_scene_id
                .clone()
                .or_else(|| self.project.active_scene_id.clone())
            {
                comp.preview_working_scene = None;
                comp.set_preview(string_to_scene_id(prev));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_targets_are_one_based() {
        assert_eq!(display_index("Display 1"), 0);
        assert_eq!(display_index("Display 3"), 2);
        assert_eq!(display_index("garbage"), 0);
    }

    #[test]
    fn legacy_targets_fill_settings() {
        let def = SourceDefinition {
            kind: SourceKind::Color,
            target: "rgba(0.10,0.20,0.30,1.00)".into(),
            ..Default::default()
        };
        assert_eq!(effective_settings(&def).color, [0.1, 0.2, 0.3, 1.0]);
    }

    #[test]
    fn templates_resolve_live_data() {
        let store = zeno_data::DataStore::new();
        store.set("match.team1.score", 3_i64);
        store.set("match.team1.name", "Fnatic");
        assert_eq!(
            resolve_template("{match.team1.name} {match.team1.score}", &store),
            "Fnatic 3"
        );
        assert_eq!(resolve_template("{missing.key}!", &store), "{missing.key}!");
        assert_eq!(resolve_template("{{literal}}", &store), "{literal}");
        assert_eq!(resolve_template("open {brace", &store), "open {brace");
    }

    #[test]
    fn video_detection() {
        assert!(is_video_path("/a/b/clip.MP4"));
        assert!(!is_video_path("logo.png"));
    }
}
