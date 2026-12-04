//! Studio output controller: owns the recording and streaming sessions, feeds them the
//! program frame, and reports lifecycle events back to the UI.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use zeno_output::encoder::{AudioEncoderSettings, EncoderKind, EncoderProbe, RateControl};
use zeno_output::readback::FrameReadback;
use zeno_output::{
    timestamped_recording_path, OutputSession, OutputTarget, SessionConfig, SessionState,
    SessionStats,
};

use crate::settings::StudioSettings;

/// Label used in settings for automatic encoder selection.
pub const ENCODER_AUTO: &str = "Auto (best available)";

/// Encoders offered in settings, in display order.
pub const ENCODER_CHOICES: &[EncoderKind] = &[
    EncoderKind::NvencH264,
    EncoderKind::AmfH264,
    EncoderKind::QsvH264,
    EncoderKind::X264,
    EncoderKind::NvencHevc,
    EncoderKind::AmfHevc,
    EncoderKind::QsvHevc,
    EncoderKind::X265,
];

/// Which output an event refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputKind {
    Recording,
    Streaming,
}

impl OutputKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Recording => "Recording",
            Self::Streaming => "Stream",
        }
    }
}

/// Something the operator should be told about.
#[derive(Debug, Clone, PartialEq)]
pub enum OutputEvent {
    Started(OutputKind),
    Failed(OutputKind, String),
    /// A recording finished and was finalised at this path.
    Saved(PathBuf),
    /// A stream ended cleanly.
    StreamEnded,
}

/// Starts the (cached) hardware encoder probe on a background thread.
pub fn warm_encoder_probe() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("zc-encoder-probe".into())
            .spawn(|| {
                let found = EncoderProbe::probe_available_encoders();
                tracing::info!("Available encoders: {:?}", found);
            });
    });
}

/// Resolves the encoder setting string into a concrete encoder.
pub fn resolve_encoder(setting: &str) -> EncoderKind {
    if let Some(kind) = ENCODER_CHOICES
        .iter()
        .copied()
        .find(|k| k.display_name() == setting || k.ffmpeg_codec_name() == setting)
    {
        return kind;
    }
    // "Auto" (and any legacy free-form value): best probed H.264 encoder.
    EncoderProbe::auto_select_best_h264().0
}

fn resolve_rate_control(setting: &str) -> RateControl {
    match setting.to_ascii_uppercase().as_str() {
        "VBR" => RateControl::Vbr,
        "CQP" | "CRF" => RateControl::Cqp,
        _ => RateControl::Cbr,
    }
}

/// Default folder for new recordings: the user's Videos folder, else the home directory.
pub fn default_recording_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let videos = home.join("Videos");
    if videos.is_dir() {
        videos.join("Zenocast")
    } else {
        home.join("Zenocast Recordings")
    }
}

/// Resolves the configured recording folder to an absolute path.
pub fn recording_dir(settings: &StudioSettings) -> PathBuf {
    let configured = settings.output.record_directory.trim();
    if configured.is_empty() || configured == "recordings" {
        return default_recording_dir();
    }
    let p = PathBuf::from(configured);
    if p.is_absolute() {
        p
    } else {
        default_recording_dir().join(p)
    }
}

/// The full stream ingest URL (server + key), with errors that point to where to fix it.
pub fn stream_ingest_url(settings: &StudioSettings) -> Result<String, String> {
    stream_ingest_url_for(&settings.output).map_err(|e| format!("{e}: open Settings → Stream"))
}

/// Validates server + key and returns the ingest URL; errors are short status messages.
pub fn stream_ingest_url_for(output: &crate::settings::OutputSettings) -> Result<String, String> {
    let server = output.stream_url.trim().trim_end_matches('/');
    let key = output.stream_key.trim();
    if server.is_empty() {
        return Err("Stream server missing".into());
    }
    if !(server.starts_with("rtmp://")
        || server.starts_with("rtmps://")
        || server.starts_with("srt://"))
    {
        return Err("Server must start with rtmp://, rtmps:// or srt://".into());
    }
    if server.starts_with("srt://") {
        return Ok(server.to_string());
    }
    if key.is_empty() {
        return Err("Stream key missing".into());
    }
    Ok(format!("{server}/{key}"))
}

/// Owns the live outputs.
#[derive(Default)]
pub struct StudioOutputs {
    recording: Option<OutputSession>,
    streaming: Option<OutputSession>,
    /// Sessions that were asked to stop and are finalising.
    finishing: Vec<(OutputKind, OutputSession)>,
    readback: Option<FrameReadback>,
    last_recording: Option<PathBuf>,
    /// Text burned into every output frame (Trial licenses), rasterised once.
    watermark: Option<(String, zeno_engine::render::fonts::TextBitmap)>,
}

impl StudioOutputs {
    /// Sets (or clears) the watermark burned into recorded and streamed frames.
    pub fn set_watermark(&mut self, text: Option<&str>) {
        match text {
            None => self.watermark = None,
            Some(t) if self.watermark.as_ref().is_some_and(|(w, _)| w == t) => {}
            Some(t) => {
                let style = zeno_engine::render::fonts::TextStyle {
                    family: "Inter Display Bold",
                    weight: 700,
                    size_px: 30.0,
                    color: [1.0, 1.0, 1.0, 0.8],
                    ..Default::default()
                };
                let bmp = zeno_engine::render::fonts::rasterize_block(t, &style);
                self.watermark = Some((t.to_string(), bmp));
            }
        }
    }

    fn config(settings: &StudioSettings, target: OutputTarget, dims: (u32, u32)) -> SessionConfig {
        SessionConfig {
            target,
            width: dims.0 & !1,
            height: dims.1 & !1,
            fps: settings.video.fps.round().clamp(1.0, 240.0) as u32,
            encoder: resolve_encoder(&settings.output.encoder_kind),
            rate_control: resolve_rate_control(&settings.output.rate_control),
            video_bitrate_kbps: settings.output.video_bitrate_kbps,
            keyframe_interval_seconds: settings.output.keyframe_interval_seconds.round().max(1.0)
                as u32,
            audio: AudioEncoderSettings {
                sample_rate: settings.audio.sample_rate,
                channels: settings.audio.channels,
                bitrate_kbps: settings.audio.bitrate_kbps,
            },
        }
    }

    /// Starts a new recording into the configured folder.
    pub fn start_recording(
        &mut self,
        settings: &StudioSettings,
        dims: (u32, u32),
    ) -> Result<PathBuf, String> {
        if self.is_recording() {
            return Err("Already recording".into());
        }
        let dir = recording_dir(settings);
        let ext = match settings.output.record_format.to_ascii_lowercase().as_str() {
            "mp4" => "mp4",
            "mov" => "mov",
            "flv" => "flv",
            "ts" | "mpegts" => "ts",
            _ => "mkv",
        };
        let path = timestamped_recording_path(&dir, ext);
        let session = OutputSession::start(Self::config(
            settings,
            OutputTarget::File(path.clone()),
            dims,
        ))
        .map_err(|e| e.to_string())?;
        self.recording = Some(session);
        Ok(path)
    }

    /// Starts streaming to the configured service.
    pub fn start_streaming(
        &mut self,
        settings: &StudioSettings,
        dims: (u32, u32),
    ) -> Result<(), String> {
        if self.is_streaming() {
            return Err("Already streaming".into());
        }
        let url = stream_ingest_url(settings)?;
        let session = OutputSession::start(Self::config(settings, OutputTarget::Stream(url), dims))
            .map_err(|e| e.to_string())?;
        self.streaming = Some(session);
        Ok(())
    }

    pub fn stop_recording(&mut self) {
        if let Some(s) = self.recording.take() {
            s.stop();
            self.finishing.push((OutputKind::Recording, s));
        }
    }

    pub fn stop_streaming(&mut self) {
        if let Some(s) = self.streaming.take() {
            s.stop();
            self.finishing.push((OutputKind::Streaming, s));
        }
    }

    /// Stops everything (used on exit). Waits briefly so recordings are finalised.
    pub fn shutdown(&mut self, max_wait: Duration) {
        self.stop_recording();
        self.stop_streaming();
        let deadline = std::time::Instant::now() + max_wait;
        while self.finishing.iter().any(|(_, s)| s.state().is_active())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    pub fn is_streaming(&self) -> bool {
        self.streaming.is_some()
    }

    /// `true` while a stopped recording is still being finalised.
    pub fn is_finalizing(&self) -> bool {
        !self.finishing.is_empty()
    }

    pub fn recording_state(&self) -> Option<SessionState> {
        self.recording.as_ref().map(|s| s.state())
    }

    pub fn streaming_state(&self) -> Option<SessionState> {
        self.streaming.as_ref().map(|s| s.state())
    }

    pub fn recording_stats(&self) -> Option<SessionStats> {
        self.recording.as_ref().map(|s| s.stats())
    }

    pub fn streaming_stats(&self) -> Option<SessionStats> {
        self.streaming.as_ref().map(|s| s.stats())
    }

    pub fn recording_elapsed(&self) -> Option<Duration> {
        self.recording.as_ref().map(|s| s.elapsed())
    }

    pub fn streaming_elapsed(&self) -> Option<Duration> {
        self.streaming.as_ref().map(|s| s.elapsed())
    }

    pub fn last_recording(&self) -> Option<&PathBuf> {
        self.last_recording.as_ref()
    }

    /// `true` when any session needs program frames.
    pub fn wants_frames(&self) -> bool {
        self.recording.is_some() || self.streaming.is_some()
    }

    /// Feeds mixed audio to every live session.
    pub fn submit_audio(&self, samples: &[f32]) {
        for s in self.recording.iter().chain(self.streaming.iter()) {
            s.submit_audio(samples);
        }
    }

    /// Captures the program texture and delivers finished readbacks to live sessions.
    pub fn feed_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        program: &wgpu::Texture,
    ) {
        if self.wants_frames() {
            let size = program.size();
            let dims = (size.width, size.height);
            if self.readback.as_ref().map(|r| r.dimensions()) != Some(dims) {
                self.readback = Some(FrameReadback::new(device, dims.0, dims.1));
            }
            if let Some(rb) = self.readback.as_mut() {
                rb.capture(device, queue, program);
                if let Some(mut frame) = rb.poll(device) {
                    if let Some((_, wm)) = &self.watermark {
                        let mut pixels = (*frame).clone();
                        burn_watermark(&mut pixels, dims.0, dims.1, wm);
                        frame = std::sync::Arc::new(pixels);
                    }
                    for s in self.recording.iter().chain(self.streaming.iter()) {
                        s.submit_video_frame(frame.clone());
                    }
                }
            }
        } else if self.readback.is_some() && !self.is_finalizing() {
            self.readback = None;
        }
    }

    /// Reaps sessions that failed or finished and reports what happened.
    pub fn poll_events(&mut self) -> Vec<OutputEvent> {
        let mut events = Vec::new();
        for (kind, slot) in [
            (OutputKind::Recording, &mut self.recording),
            (OutputKind::Streaming, &mut self.streaming),
        ] {
            if let Some(state) = slot.as_ref().map(|s| s.state()) {
                if let SessionState::Failed(reason) = state {
                    if let Some(s) = slot.take() {
                        if let Some(p) = s.file_path() {
                            // Keep partial recordings; they're still playable.
                            if p.exists() {
                                self.last_recording = Some(p.to_path_buf());
                            }
                        }
                    }
                    events.push(OutputEvent::Failed(kind, reason));
                }
            }
        }

        let mut i = 0;
        while i < self.finishing.len() {
            let state = self.finishing[i].1.state();
            if state.is_active() {
                i += 1;
                continue;
            }
            let (kind, session) = self.finishing.remove(i);
            match (kind, state) {
                (_, SessionState::Failed(reason)) => events.push(OutputEvent::Failed(kind, reason)),
                (OutputKind::Recording, _) => {
                    if let Some(p) = session.file_path() {
                        self.last_recording = Some(p.to_path_buf());
                        events.push(OutputEvent::Saved(p.to_path_buf()));
                    }
                }
                (OutputKind::Streaming, _) => events.push(OutputEvent::StreamEnded),
            }
        }
        events
    }
}

/// Formats a duration as `HH:MM:SS`.
pub fn format_hms(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ingest_url_validation() {
        let mut s = StudioSettings::default();
        s.output.stream_url = "rtmp://live.example.com/app/".into();
        assert!(stream_ingest_url(&s).is_err());
        s.output.stream_key = "abc".into();
        assert_eq!(
            stream_ingest_url(&s).unwrap(),
            "rtmp://live.example.com/app/abc"
        );
        s.output.stream_url = "http://nope".into();
        assert!(stream_ingest_url(&s).is_err());
    }

    #[test]
    fn explicit_encoder_choice_is_respected() {
        assert_eq!(resolve_encoder("libx264"), EncoderKind::X264);
        assert_eq!(
            resolve_encoder(EncoderKind::NvencH264.display_name()),
            EncoderKind::NvencH264
        );
    }
}

/// Alpha-blends a white text bitmap into the bottom-right corner of a 4-byte-per-pixel
/// frame (white is the same in RGBA and BGRA).
fn burn_watermark(
    frame: &mut [u8],
    width: u32,
    height: u32,
    wm: &zeno_engine::render::fonts::TextBitmap,
) {
    let (fw, fh) = (width as usize, height as usize);
    let (ww, wh) = (wm.width as usize, wm.height as usize);
    if frame.len() < fw * fh * 4 || ww + 24 > fw || wh + 24 > fh {
        return;
    }
    let (ox, oy) = (fw - ww - 24, fh - wh - 24);
    for y in 0..wh {
        for x in 0..ww {
            let s = (y * ww + x) * 4;
            let a = wm.rgba[s + 3] as u32;
            if a == 0 {
                continue;
            }
            let d = ((oy + y) * fw + ox + x) * 4;
            for c in 0..3 {
                let src = wm.rgba[s + c] as u32;
                let dst = frame[d + c] as u32;
                frame[d + c] = ((src * a + dst * (255 - a)) / 255) as u8;
            }
        }
    }
}
