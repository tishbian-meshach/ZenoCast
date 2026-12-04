//! Keeps the audio engine in sync with the project and routes the mix to the outputs.
//!
//! Audio sources are audible when they are visible in the scene on program, mirroring how
//! a vision mixer follows audio with video. Volume and mute come straight from the source
//! definitions edited in the mixer.

use std::collections::HashMap;

use zeno_audio::CaptureKind;

use crate::app::ZenocastApp;
use crate::project::{SourceDefinition, SourceKind};

/// Placeholder device names that mean "use the system default".
fn normalize_device(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("default")
        || trimmed.eq_ignore_ascii_case("Default Audio Endpoint")
    {
        String::new()
    } else {
        trimmed.to_string()
    }
}

/// Capture kind for an audio source definition, if it is one.
pub fn capture_kind(def: &SourceDefinition) -> Option<CaptureKind> {
    match def.kind {
        SourceKind::AudioInput => Some(CaptureKind::Input(normalize_device(&def.target))),
        SourceKind::AudioOutput => Some(CaptureKind::Loopback(normalize_device(&def.target))),
        _ => None,
    }
}

impl ZenocastApp {
    /// Syncs capture channels, gains and the master bus; forwards mixed audio to outputs.
    pub fn tick_audio(&mut self) {
        let program = self.project.active_scene_id.clone();
        let mut desired: HashMap<String, (CaptureKind, f32, bool)> = HashMap::new();
        let mut chains: HashMap<String, zeno_core::FilterChain> = HashMap::new();
        for scene in &self.project.scenes {
            let on_program = program.as_deref() == Some(scene.id.as_str());
            for def in &scene.sources {
                let Some(kind) = capture_kind(def) else {
                    continue;
                };
                let id = def.underlying_source_id().to_string();
                if !def.filters.is_empty() || !chains.contains_key(&id) {
                    chains.insert(id.clone(), def.filters.clone());
                }
                let audible = on_program && def.visible;
                let entry = desired
                    .entry(id)
                    .or_insert((kind, def.volume, def.muted || !audible));
                if audible {
                    entry.1 = def.volume;
                    entry.2 = def.muted;
                }
            }
        }

        // Open/replace/close device streams only when something actually changed.
        self.audio_channels.retain(|id, kind| {
            let keep = desired.get(id).map(|d| &d.0) == Some(kind);
            if !keep {
                self.audio.remove_channel(id);
            }
            keep
        });
        for (id, (kind, gain, muted)) in &desired {
            if !self.audio_channels.contains_key(id) {
                self.audio.set_channel(id, kind.clone(), *gain, *muted);
                self.audio_channels.insert(id.clone(), kind.clone());
            } else {
                self.audio.set_gain(id, *gain, *muted);
            }
            if let Some(chain) = chains.get(id) {
                self.audio.set_filters(id, chain);
            }
        }
        self.audio.set_master(self.master_volume, self.master_muted);

        let mixed = self.audio.take_mixed();
        if !mixed.is_empty() && self.outputs.wants_frames() {
            self.outputs.submit_audio(&mixed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_device_names_are_normalized() {
        assert_eq!(normalize_device("Default Audio Endpoint"), "");
        assert_eq!(normalize_device("  USB Mic "), "USB Mic");
    }

    #[test]
    fn only_program_scene_audio_is_audible() {
        let mut app = ZenocastApp::new_headless();
        let program = app.project.active_scene_id.clone().unwrap();
        let other = app
            .project
            .scenes
            .iter()
            .find(|s| s.id != program)
            .map(|s| s.id.clone())
            .unwrap();
        for (scene_id, src_id) in [(&program, "mic_live"), (&other, "mic_off")] {
            let scene = app
                .project
                .scenes
                .iter_mut()
                .find(|s| &s.id == scene_id)
                .unwrap();
            scene.sources.push(SourceDefinition {
                id: src_id.into(),
                name: src_id.into(),
                kind: SourceKind::AudioInput,
                volume: 0.5,
                ..Default::default()
            });
        }
        app.tick_audio();
        assert_eq!(app.audio_channels.len(), 2);
        app.audio.push_samples("mic_live", &[1.0; 96]);
        app.audio.push_samples("mic_off", &[1.0; 96]);
        let out = app.audio.mix_now(48);
        assert!(
            out.iter().all(|s| (*s - 0.5).abs() < 1e-6),
            "{:?}",
            &out[..4]
        );
    }
}
