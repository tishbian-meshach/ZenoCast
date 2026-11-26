//! Audio input (microphone/line-in) and audio output (loopback) sources.
//!
//! Audio sources have no picture: they describe which device to capture and at what level.
//! The actual capture, mixing and metering happen in `zeno_audio::AudioEngine`.

use crate::error::SourceError;
use crate::source::{Source, SourceKind, SourceProperties, VideoFrame};
use wgpu::{Device, Queue};
use zeno_core::SourceId;

/// Audio capture source for hardware microphones, line inputs, and desktop loopbacks.
pub struct AudioCaptureSource {
    id: SourceId,
    name: String,
    device_name: String,
    is_loopback: bool,
    volume: f32,
    muted: bool,
    active: bool,
}

impl AudioCaptureSource {
    /// Creates a microphone or physical line-in audio input source.
    pub fn new_input(name: impl Into<String>, device_name: impl Into<String>) -> Self {
        Self {
            id: SourceId::new(),
            name: name.into(),
            device_name: device_name.into(),
            is_loopback: false,
            volume: 1.0,
            muted: false,
            active: false,
        }
    }

    /// Creates a system or application audio output loopback capture source.
    pub fn new_output(name: impl Into<String>, device_name: impl Into<String>) -> Self {
        Self {
            id: SourceId::new(),
            name: name.into(),
            device_name: device_name.into(),
            is_loopback: true,
            volume: 1.0,
            muted: false,
            active: false,
        }
    }

    /// Set explicit source ID.
    pub fn with_id(mut self, id: SourceId) -> Self {
        self.id = id;
        self
    }

    /// Sets audio gain volume multiplier [0.0..1.0].
    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    /// Returns audio gain volume multiplier.
    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Sets mute state.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// Returns `true` if muted.
    pub fn is_muted(&self) -> bool {
        self.muted
    }

    /// Capture device name (empty = system default).
    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    /// `true` for desktop-audio (loopback) capture.
    pub fn is_loopback(&self) -> bool {
        self.is_loopback
    }
}

impl Source for AudioCaptureSource {
    fn id(&self) -> SourceId {
        self.id
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }

    fn kind(&self) -> SourceKind {
        if self.is_loopback {
            SourceKind::AudioOutput
        } else {
            SourceKind::AudioInput
        }
    }

    fn is_active(&self) -> bool {
        self.active
    }

    fn is_healthy(&self) -> bool {
        self.active
    }

    fn dimensions(&self) -> (u32, u32) {
        (0, 0)
    }

    fn properties(&self) -> SourceProperties {
        if self.is_loopback {
            SourceProperties::AudioOutput {
                device_name: self.device_name.clone(),
                volume: self.volume,
                muted: self.muted,
            }
        } else {
            SourceProperties::AudioInput {
                device_name: self.device_name.clone(),
                volume: self.volume,
                muted: self.muted,
            }
        }
    }

    fn update_properties(
        &mut self,
        properties: &SourceProperties,
        _device: &Device,
        _queue: &Queue,
    ) -> Result<(), SourceError> {
        match properties {
            SourceProperties::AudioInput {
                device_name,
                volume,
                muted,
            } => {
                self.device_name = device_name.clone();
                self.volume = *volume;
                self.muted = *muted;
                Ok(())
            }
            SourceProperties::AudioOutput {
                device_name,
                volume,
                muted,
            } => {
                self.device_name = device_name.clone();
                self.volume = *volume;
                self.muted = *muted;
                Ok(())
            }
            _ => Err(SourceError::InvalidProperties(
                "Expected AudioInput or AudioOutput properties".to_string(),
            )),
        }
    }

    fn start(&mut self, _device: &Device, _queue: &Queue) -> Result<(), SourceError> {
        self.active = true;
        Ok(())
    }

    fn stop(&mut self) {
        self.active = false;
    }

    fn get_frame(&mut self) -> Option<&VideoFrame> {
        None
    }

    fn update(&mut self, _device: &Device, _queue: &Queue, _current_time: f64) {}
}
