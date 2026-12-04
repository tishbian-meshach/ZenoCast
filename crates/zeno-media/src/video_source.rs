//! Video file playback via an FFmpeg decoder running on its own thread.
//!
//! The decoder streams RGBA frames at the file's native size (capped to 1920 px wide) and at
//! real-time pace into a shared slot; `update` only uploads a frame when a new one has
//! arrived, so a slow or stalled decoder can never block the UI or compositor. Missing files
//! or a missing FFmpeg show an explanatory slate instead of fake content.

use std::io::Read;
use std::path::Path;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use tracing::{info, warn};
use wgpu::{Device, Queue};
use zeno_core::SourceId;

use crate::error::SourceError;
use crate::source::{Source, SourceKind, SourceProperties, VideoFrame};
use crate::texture_buffer::DoubleBufferedTexture;

/// Widest frame the decoder produces; larger media is scaled down preserving aspect.
const MAX_DECODE_WIDTH: u32 = 1920;

struct Decoder {
    stop: Arc<AtomicBool>,
    child: Arc<Mutex<Option<Child>>>,
    latest: Arc<Mutex<Option<Arc<Vec<u8>>>>>,
    seq: Arc<AtomicU64>,
    finished: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Decoder {
    fn spawn(ffmpeg: String, path: String, width: u32, height: u32, looping: bool) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        let latest = Arc::new(Mutex::new(None));
        let seq = Arc::new(AtomicU64::new(0));
        let finished = Arc::new(AtomicBool::new(false));

        let (t_stop, t_child, t_latest, t_seq, t_finished) = (
            stop.clone(),
            child.clone(),
            latest.clone(),
            seq.clone(),
            finished.clone(),
        );
        let thread = std::thread::Builder::new()
            .name("zc-video-decoder".into())
            .spawn(move || {
                let scale = format!("scale={width}:{height}:flags=bilinear");
                let spawned = zeno_platform::hidden_command(&ffmpeg)
                    .args([
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-nostdin",
                        "-re",
                        "-stream_loop",
                        if looping { "-1" } else { "0" },
                        // Local files only: a project must not make FFmpeg fetch URLs
                        // or read other files through playlists / concat.
                        "-protocol_whitelist",
                        "file",
                        "-i",
                        &path,
                        "-an",
                        "-vf",
                        &scale,
                        "-f",
                        "rawvideo",
                        "-pix_fmt",
                        "rgba",
                        "pipe:1",
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn();
                let mut proc = match spawned {
                    Ok(p) => p,
                    Err(e) => {
                        warn!("Video decoder failed to start: {}", e);
                        t_finished.store(true, Ordering::SeqCst);
                        return;
                    }
                };
                let Some(mut stdout) = proc.stdout.take() else {
                    t_finished.store(true, Ordering::SeqCst);
                    return;
                };
                *t_child.lock() = Some(proc);

                let frame_len = (width * height * 4) as usize;
                while !t_stop.load(Ordering::SeqCst) {
                    let mut buf = vec![0u8; frame_len];
                    if stdout.read_exact(&mut buf).is_err() {
                        break;
                    }
                    *t_latest.lock() = Some(Arc::new(buf));
                    t_seq.fetch_add(1, Ordering::Release);
                }
                t_finished.store(true, Ordering::SeqCst);
                if let Some(mut p) = t_child.lock().take() {
                    let _ = p.kill();
                    let _ = p.wait();
                }
            })
            .ok();

        Self {
            stop,
            child,
            latest,
            seq,
            finished,
            thread,
        }
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(mut p) = self.child.lock().take() {
            let _ = p.kill();
            let _ = p.wait();
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Video file media playback source.
pub struct VideoSource {
    id: SourceId,
    name: String,
    file_path: String,
    looping: bool,
    duration_seconds: f64,
    width: u32,
    height: u32,
    active: bool,
    healthy: bool,
    started_at: Option<f64>,
    last_seq: u64,
    slate_shown: bool,
    decoder: Option<Decoder>,
    texture_buffer: DoubleBufferedTexture,
}

impl VideoSource {
    /// Creates a video source for `file_path` (decoding starts with [`Source::start`]).
    pub fn new(name: impl Into<String>, file_path: impl Into<String>) -> Self {
        Self {
            id: SourceId::new(),
            name: name.into(),
            file_path: file_path.into(),
            looping: true,
            duration_seconds: 0.0,
            width: 1280,
            height: 720,
            active: false,
            healthy: false,
            started_at: None,
            last_seq: 0,
            slate_shown: false,
            decoder: None,
            texture_buffer: DoubleBufferedTexture::new(),
        }
    }

    /// Set explicit source ID.
    pub fn with_id(mut self, id: SourceId) -> Self {
        self.id = id;
        self
    }

    /// Sets whether playback loops.
    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    /// Returns `true` if looping is enabled.
    pub fn is_looping(&self) -> bool {
        self.looping
    }

    /// Returns `true` while frames are being decoded.
    pub fn is_playing(&self) -> bool {
        self.decoder
            .as_ref()
            .map(|d| !d.finished.load(Ordering::SeqCst))
            .unwrap_or(false)
    }

    /// Media duration in seconds (0 when unknown).
    pub fn duration(&self) -> f64 {
        self.duration_seconds
    }

    /// Restarts playback from the beginning.
    pub fn restart(&mut self) {
        if self.active {
            self.open();
        }
    }

    fn open(&mut self) {
        if let Some(mut d) = self.decoder.take() {
            d.shutdown();
        }
        self.slate_shown = false;
        self.last_seq = 0;
        self.healthy = false;
        if self.file_path.trim().is_empty() || !Path::new(&self.file_path).exists() {
            return;
        }
        let Some(ffmpeg) = zeno_platform::find_ffmpeg() else {
            return;
        };
        if let Some(info) = zeno_platform::probe_media(&self.file_path) {
            let (mut w, mut h) = (info.width, info.height);
            if w > MAX_DECODE_WIDTH {
                h = (h as f32 * MAX_DECODE_WIDTH as f32 / w as f32) as u32;
                w = MAX_DECODE_WIDTH;
            }
            self.width = w.max(2) & !1;
            self.height = h.max(2) & !1;
            self.duration_seconds = info.duration_seconds.unwrap_or(0.0);
        }
        info!(
            "Playing '{}' at {}x{}",
            self.file_path, self.width, self.height
        );
        self.decoder = Some(Decoder::spawn(
            ffmpeg,
            self.file_path.clone(),
            self.width,
            self.height,
            self.looping,
        ));
        self.healthy = true;
    }

    fn slate_reason(&self) -> (&'static str, String) {
        if self.file_path.trim().is_empty() {
            (
                "No media selected",
                "Choose a file in the source properties".into(),
            )
        } else if !Path::new(&self.file_path).exists() {
            (
                "Media not found",
                Path::new(&self.file_path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| self.file_path.clone()),
            )
        } else if zeno_platform::find_ffmpeg().is_none() {
            (
                "FFmpeg required",
                "Install FFmpeg to play video files".into(),
            )
        } else {
            ("Cannot play media", "The file could not be decoded".into())
        }
    }
}

impl Source for VideoSource {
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
        SourceKind::MediaFile
    }

    fn is_active(&self) -> bool {
        self.active
    }

    fn is_healthy(&self) -> bool {
        self.active && self.healthy
    }

    fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn properties(&self) -> SourceProperties {
        SourceProperties::Video {
            path: self.file_path.clone(),
            looping: self.looping,
        }
    }

    fn update_properties(
        &mut self,
        properties: &SourceProperties,
        _device: &Device,
        _queue: &Queue,
    ) -> Result<(), SourceError> {
        if let SourceProperties::Video { path, looping } = properties {
            self.file_path = path.clone();
            self.looping = *looping;
            if self.active {
                self.open();
            }
            Ok(())
        } else {
            Err(SourceError::InvalidProperties(
                "Expected Video properties".to_string(),
            ))
        }
    }

    fn start(&mut self, _device: &Device, _queue: &Queue) -> Result<(), SourceError> {
        self.active = true;
        self.started_at = None;
        self.open();
        Ok(())
    }

    fn stop(&mut self) {
        self.active = false;
        if let Some(mut d) = self.decoder.take() {
            d.shutdown();
        }
    }

    fn get_frame(&mut self) -> Option<&VideoFrame> {
        self.texture_buffer.current_frame()
    }

    fn update(&mut self, device: &Device, queue: &Queue, current_time: f64) {
        if !self.active {
            return;
        }
        let started = *self.started_at.get_or_insert(current_time);
        if let Some(dec) = &self.decoder {
            let seq = dec.seq.load(Ordering::Acquire);
            if seq != self.last_seq {
                if let Some(frame) = dec.latest.lock().clone() {
                    self.texture_buffer.upload(
                        device,
                        queue,
                        self.width,
                        self.height,
                        &frame,
                        current_time,
                    );
                    self.last_seq = seq;
                    self.slate_shown = false;
                }
                return;
            }
            // Give the decoder a moment before declaring the file unplayable.
            let failed = dec.finished.load(Ordering::SeqCst) && self.last_seq == 0;
            if !failed && (self.last_seq > 0 || current_time - started < 3.0) {
                return;
            }
        }
        if !self.slate_shown {
            let (title, detail) = self.slate_reason();
            let slate = crate::slate::render_slate(self.width, self.height, title, &detail, false);
            self.texture_buffer.upload(
                device,
                queue,
                self.width,
                self.height,
                &slate,
                current_time,
            );
            self.slate_shown = true;
            self.healthy = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_reported_not_faked() {
        let v = VideoSource::new("clip", "/definitely/not/here.mp4");
        assert_eq!(v.slate_reason().0, "Media not found");
        let v = VideoSource::new("clip", "");
        assert_eq!(v.slate_reason().0, "No media selected");
    }

    #[test]
    fn decodes_a_generated_clip() {
        let Some(ffmpeg) = zeno_platform::find_ffmpeg() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.mp4");
        let ok = zeno_platform::hidden_command(&ffmpeg)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=320x180:rate=30",
                "-t",
                "1",
                "-pix_fmt",
                "yuv420p",
                "-y",
            ])
            .arg(&clip)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok || zeno_platform::find_ffprobe().is_none() {
            return;
        }
        let mut v = VideoSource::new("clip", clip.to_string_lossy());
        v.active = true;
        v.open();
        assert_eq!(v.dimensions(), (320, 180));
        let dec = v.decoder.as_ref().unwrap();
        let t0 = std::time::Instant::now();
        while dec.seq.load(Ordering::Acquire) < 3 && t0.elapsed().as_secs() < 5 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            dec.seq.load(Ordering::Acquire) >= 3,
            "decoder produced no frames"
        );
        assert_eq!(dec.latest.lock().as_ref().unwrap().len(), 320 * 180 * 4);
        v.stop();
    }
}
