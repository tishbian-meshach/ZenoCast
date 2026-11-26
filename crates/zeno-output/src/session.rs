//! Live output sessions: one supervised FFmpeg process per recording or stream.
//!
//! Each [`OutputSession`] owns an FFmpeg child process and a small set of worker threads:
//!
//! * **video writer**: paces composited RGBA frames into FFmpeg's stdin at the configured
//!   frame rate. The latest frame is re-sent when the compositor is slower than the output
//!   rate, so the encoded timeline always tracks wall-clock time.
//! * **audio writer**: streams interleaved `f32` PCM over a loopback socket, padding with
//!   silence whenever the mixer has not produced enough samples. Audio is paced by the same
//!   clock as video, which keeps A/V in sync without timestamps on the raw inputs.
//! * **progress reader**: parses FFmpeg's `-progress` feed for real encoder telemetry
//!   (encoded fps, bitrate, output time, drops).
//! * **stderr reader**: keeps the last lines of FFmpeg diagnostics so failures can be
//!   surfaced to the user verbatim.
//! * **supervisor**: owns the child, detects unexpected exits and finalises shutdown.
//!
//! Nothing here blocks the caller: `start` returns once the process is spawned and
//! `stop` only signals the workers. Poll [`OutputSession::state`] to follow progress.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tracing::{info, warn};

use crate::encoder::{create_hidden_command, AudioEncoderSettings, EncoderKind, RateControl};
use crate::error::{OutputError, OutputResult};

/// How long FFmpeg may take to connect to the audio socket before the session fails.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a stopping session may take to finalise its container before being killed.
const FINALIZE_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum backlog the video writer will catch up on by duplicating frames.
const MAX_CATCH_UP: Duration = Duration::from_secs(2);
/// Sample rate of PCM passed to [`OutputSession::submit_audio`].
pub const INPUT_AUDIO_RATE: u32 = 48_000;
/// Channel count of PCM passed to [`OutputSession::submit_audio`] (interleaved).
pub const INPUT_AUDIO_CHANNELS: usize = 2;
/// Number of FFmpeg diagnostic lines retained for error reporting.
const STDERR_TAIL: usize = 12;

/// What a session produces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputTarget {
    /// Local recording written to this file. The container is chosen from the extension
    /// (`.mkv`, `.mp4`, `.mov`, `.flv`, `.ts`); MP4/MOV are written fragmented so an
    /// interrupted recording stays playable.
    File(PathBuf),
    /// Live stream to an `rtmp://`, `rtmps://` or `srt://` endpoint. `null` discards output
    /// (useful for encoder benchmarking).
    Stream(String),
}

impl OutputTarget {
    /// Human-readable target description that never reveals a stream key.
    pub fn display_redacted(&self) -> String {
        match self {
            Self::File(p) => p.display().to_string(),
            Self::Stream(url) => redact_stream_url(url),
        }
    }
}

/// Removes the stream key (last path segment and query string) from an ingest URL.
pub fn redact_stream_url(url: &str) -> String {
    let without_query = url.split('?').next().unwrap_or(url);
    match without_query.rfind('/') {
        Some(idx) if idx > without_query.find("://").map(|i| i + 2).unwrap_or(0) => {
            format!("{}/••••", &without_query[..idx])
        }
        _ => without_query.to_string(),
    }
}

/// Complete description of an output session.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub target: OutputTarget,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub encoder: EncoderKind,
    pub rate_control: RateControl,
    pub video_bitrate_kbps: u32,
    pub keyframe_interval_seconds: u32,
    pub audio: AudioEncoderSettings,
}

/// Lifecycle of a session.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionState {
    /// Process spawned, waiting for FFmpeg to open its inputs and outputs.
    Starting,
    /// FFmpeg is encoding (at least one progress report received).
    Running,
    /// Stop requested; FFmpeg is flushing and finalising the container.
    Stopping,
    /// Finished cleanly.
    Stopped,
    /// FFmpeg exited unexpectedly or could not start. Contains a user-facing reason.
    Failed(String),
}

impl SessionState {
    /// `true` while the session holds an FFmpeg process.
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Starting | Self::Running | Self::Stopping)
    }
}

/// Live telemetry for a session. All values come from FFmpeg or the writer threads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionStats {
    /// Frames accepted by the encoder.
    pub encoded_frames: u64,
    /// Encoder throughput as reported by FFmpeg.
    pub encode_fps: f32,
    /// Output bitrate as reported by FFmpeg (kbit/s).
    pub bitrate_kbps: f32,
    /// Bytes written to the output so far.
    pub output_bytes: u64,
    /// Media time encoded so far.
    pub output_seconds: f64,
    /// Encoding speed relative to real time (1.0 = keeping up).
    pub speed: f32,
    /// Frames FFmpeg dropped plus frames the writer had to skip because the encoder stalled.
    pub dropped_frames: u64,
    /// Frames written into the encoder pipe.
    pub submitted_frames: u64,
}

impl SessionStats {
    /// Dropped frames as a percentage of all frames that should have been produced.
    pub fn dropped_percent(&self) -> f32 {
        let total = self.submitted_frames + self.dropped_frames;
        if total == 0 {
            0.0
        } else {
            self.dropped_frames as f32 * 100.0 / total as f32
        }
    }
}

struct Shared {
    config: SessionConfig,
    state: Mutex<SessionState>,
    stop: AtomicBool,
    latest_frame: Mutex<Option<Arc<Vec<u8>>>>,
    audio_queue: Mutex<VecDeque<f32>>,
    stats: Mutex<SessionStats>,
    skipped_frames: AtomicU64,
    submitted_frames: AtomicU64,
    stderr_tail: Mutex<VecDeque<String>>,
}

impl Shared {
    fn fail(&self, reason: String) {
        let mut state = self.state.lock();
        if state.is_active() && *state != SessionState::Stopping {
            warn!("Output session failed: {}", reason);
            *state = SessionState::Failed(reason);
        }
        self.stop.store(true, Ordering::SeqCst);
    }

    fn failure_reason(&self, fallback: &str) -> String {
        let tail = self.stderr_tail.lock();
        // Prefer the most specific FFmpeg line: the last one that is not a generic summary.
        let detail = tail
            .iter()
            .rev()
            .find(|l| !l.contains("Conversion failed") && !l.trim().is_empty())
            .cloned();
        match detail {
            Some(line) => format!("{fallback}: {line}"),
            None => fallback.to_string(),
        }
    }
}

/// A running recording or stream.
pub struct OutputSession {
    shared: Arc<Shared>,
    started_at: Instant,
}

impl OutputSession {
    /// Spawns FFmpeg and the worker threads. Returns immediately.
    pub fn start(config: SessionConfig) -> OutputResult<Self> {
        if config.width == 0 || config.height == 0 || config.fps == 0 {
            return Err(OutputError::InvalidParameters(
                "Output resolution and frame rate must be non-zero".into(),
            ));
        }
        if config.width % 2 != 0 || config.height % 2 != 0 {
            return Err(OutputError::InvalidParameters(format!(
                "Output resolution {}x{} must have even dimensions for 4:2:0 encoding",
                config.width, config.height
            )));
        }
        let ffmpeg = find_ffmpeg().ok_or_else(|| {
            OutputError::FfmpegNotFound(
                "Install FFmpeg and make sure `ffmpeg` is on your PATH".into(),
            )
        })?;

        if let OutputTarget::File(path) = &config.target {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).map_err(|e| {
                    OutputError::InvalidParameters(format!(
                        "Cannot create recording folder '{}': {}",
                        parent.display(),
                        e
                    ))
                })?;
            }
        }

        let audio_listener = TcpListener::bind("127.0.0.1:0")?;
        audio_listener.set_nonblocking(true)?;
        let audio_port = audio_listener.local_addr()?.port();

        let mut cmd = create_hidden_command(&ffmpeg);
        cmd.args(build_ffmpeg_args(&config, audio_port));
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        info!(
            "Starting output to {} ({}x{}@{} {})",
            config.target.display_redacted(),
            config.width,
            config.height,
            config.fps,
            config.encoder.ffmpeg_codec_name()
        );

        let mut child = cmd.spawn().map_err(|e| OutputError::EncoderFailed {
            encoder: config.encoder.ffmpeg_codec_name().into(),
            details: format!("could not launch FFmpeg: {e}"),
        })?;

        let stdin = child.stdin.take().expect("stdin was configured as piped");
        let stdout = child.stdout.take().expect("stdout was configured as piped");
        let stderr = child.stderr.take().expect("stderr was configured as piped");

        let shared = Arc::new(Shared {
            config,
            state: Mutex::new(SessionState::Starting),
            stop: AtomicBool::new(false),
            latest_frame: Mutex::new(None),
            audio_queue: Mutex::new(VecDeque::new()),
            stats: Mutex::new(SessionStats::default()),
            skipped_frames: AtomicU64::new(0),
            submitted_frames: AtomicU64::new(0),
            stderr_tail: Mutex::new(VecDeque::new()),
        });

        // The shared clock both writers pace against. It starts once FFmpeg has connected
        // to the audio socket, i.e. once it is actually consuming inputs.
        let epoch: Arc<OnceLock<Instant>> = Arc::new(OnceLock::new());

        spawn_named("zc-out-stderr", {
            let shared = shared.clone();
            move || stderr_reader(stderr, &shared)
        });
        spawn_named("zc-out-progress", {
            let shared = shared.clone();
            move || progress_reader(stdout, &shared)
        });
        spawn_named("zc-out-audio", {
            let shared = shared.clone();
            let epoch = epoch.clone();
            move || audio_writer(audio_listener, &shared, &epoch)
        });
        spawn_named("zc-out-video", {
            let shared = shared.clone();
            let epoch = epoch.clone();
            move || video_writer(stdin, &shared, &epoch)
        });
        spawn_named("zc-out-supervisor", {
            let shared = shared.clone();
            move || supervisor(child, &shared)
        });

        Ok(Self {
            shared,
            started_at: Instant::now(),
        })
    }

    /// Publishes the most recent composited frame (tightly packed RGBA8, `width*height*4`).
    /// Frames with a mismatched size are ignored.
    pub fn submit_video_frame(&self, rgba: Arc<Vec<u8>>) {
        let cfg = &self.shared.config;
        if rgba.len() == (cfg.width * cfg.height * 4) as usize {
            *self.shared.latest_frame.lock() = Some(rgba);
        }
    }

    /// Queues interleaved stereo `f32` samples at [`INPUT_AUDIO_RATE`]. FFmpeg converts them
    /// to the configured output rate and channel layout.
    pub fn submit_audio(&self, samples: &[f32]) {
        let max = INPUT_AUDIO_RATE as usize * INPUT_AUDIO_CHANNELS; // 1 s of headroom
        let mut q = self.shared.audio_queue.lock();
        q.extend(samples.iter().copied());
        if q.len() > max {
            let excess = q.len() - max;
            q.drain(..excess);
        }
    }

    /// Requests a graceful stop. FFmpeg flushes and finalises the file in the background.
    pub fn stop(&self) {
        {
            let mut state = self.shared.state.lock();
            if matches!(*state, SessionState::Starting | SessionState::Running) {
                *state = SessionState::Stopping;
            }
        }
        self.shared.stop.store(true, Ordering::SeqCst);
    }

    /// Current lifecycle state.
    pub fn state(&self) -> SessionState {
        self.shared.state.lock().clone()
    }

    /// Live telemetry snapshot.
    pub fn stats(&self) -> SessionStats {
        let mut s = self.shared.stats.lock().clone();
        s.submitted_frames = self.shared.submitted_frames.load(Ordering::Relaxed);
        s.dropped_frames += self.shared.skipped_frames.load(Ordering::Relaxed);
        s
    }

    /// Wall-clock time since the session was started.
    pub fn elapsed(&self) -> Duration {
        self.started_at.elapsed()
    }

    /// The configuration this session was started with.
    pub fn config(&self) -> &SessionConfig {
        &self.shared.config
    }

    /// The recording file, if this session writes one.
    pub fn file_path(&self) -> Option<&Path> {
        match &self.shared.config.target {
            OutputTarget::File(p) => Some(p),
            OutputTarget::Stream(_) => None,
        }
    }
}

impl Drop for OutputSession {
    fn drop(&mut self) {
        // Never leave an orphaned encoder behind; the supervisor finalises the file.
        self.stop();
    }
}

fn spawn_named(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = thread::Builder::new().name(name.to_string()).spawn(f) {
        warn!("Failed to spawn output worker '{}': {}", name, e);
    }
}

/// Locates FFmpeg once per process: `ZENOCAST_FFMPEG`, then PATH, then common install dirs.
pub fn find_ffmpeg() -> Option<String> {
    static FOUND: OnceLock<Option<String>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let mut candidates: Vec<String> = Vec::new();
            if let Ok(explicit) = std::env::var("ZENOCAST_FFMPEG") {
                candidates.push(explicit);
            }
            candidates.push("ffmpeg".into());
            if let Ok(exe) = std::env::current_exe() {
                if let Some(dir) = exe.parent() {
                    let bundled = dir.join(if cfg!(windows) {
                        "ffmpeg.exe"
                    } else {
                        "ffmpeg"
                    });
                    candidates.push(bundled.to_string_lossy().into_owned());
                }
            }
            #[cfg(windows)]
            candidates.push(r"C:\ffmpeg\bin\ffmpeg.exe".into());
            #[cfg(target_os = "macos")]
            candidates.extend([
                "/opt/homebrew/bin/ffmpeg".into(),
                "/usr/local/bin/ffmpeg".into(),
            ]);

            candidates.into_iter().find(|c| {
                create_hidden_command(c)
                    .arg("-version")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            })
        })
        .clone()
}

/// Builds the complete FFmpeg command line for a session.
pub fn build_ffmpeg_args(cfg: &SessionConfig, audio_port: u16) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut push = |items: &[&str]| a.extend(items.iter().map(|s| s.to_string()));

    push(&["-hide_banner", "-nostdin", "-loglevel", "error", "-nostats"]);
    push(&["-progress", "pipe:1", "-stats_period", "1"]);
    if matches!(cfg.target, OutputTarget::File(_)) {
        push(&["-y"]);
    }

    // Input 0: raw RGBA program frames on stdin.
    let size = format!("{}x{}", cfg.width, cfg.height);
    let fps = cfg.fps.to_string();
    push(&[
        "-thread_queue_size",
        "64",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
    ]);
    push(&["-video_size", &size, "-framerate", &fps, "-i", "pipe:0"]);

    // Input 1: raw f32 PCM over loopback TCP (always 48 kHz stereo; converted on output).
    let in_sr = INPUT_AUDIO_RATE.to_string();
    let in_ch = INPUT_AUDIO_CHANNELS.to_string();
    let sr = cfg.audio.sample_rate.to_string();
    let ch = cfg.audio.channels.to_string();
    let audio_url = format!("tcp://127.0.0.1:{audio_port}");
    push(&[
        "-thread_queue_size",
        "1024",
        "-f",
        "f32le",
        "-ar",
        &in_sr,
        "-ac",
        &in_ch,
    ]);
    push(&["-i", &audio_url]);
    push(&["-map", "0:v:0", "-map", "1:a:0"]);

    // Video encoder. The compositor renders sRGB, which is what BT.709 expects.
    let gop = (cfg.fps * cfg.keyframe_interval_seconds.max(1)).to_string();
    let kbps = cfg.video_bitrate_kbps.max(100);
    let bitrate = format!("{kbps}k");
    let bufsize = format!("{}k", kbps * 2);
    let codec = cfg.encoder.ffmpeg_codec_name();
    push(&["-c:v", codec]);
    match cfg.encoder {
        EncoderKind::X264 => {
            push(&["-preset", "veryfast", "-profile:v", "high"]);
            if matches!(cfg.target, OutputTarget::Stream(_)) {
                push(&["-tune", "zerolatency"]);
            }
        }
        EncoderKind::X265 => push(&["-preset", "veryfast"]),
        EncoderKind::NvencH264 | EncoderKind::NvencHevc | EncoderKind::NvencAv1 => {
            push(&["-preset", "p4", "-tune", "ll"]);
        }
        EncoderKind::AmfH264 | EncoderKind::AmfHevc | EncoderKind::AmfAv1 => {
            push(&["-quality", "balanced"]);
        }
        EncoderKind::QsvH264 | EncoderKind::QsvHevc | EncoderKind::QsvAv1 => {
            push(&["-preset", "veryfast"]);
        }
    }
    match cfg.rate_control {
        RateControl::Cbr => {
            push(&["-b:v", &bitrate, "-minrate", &bitrate, "-maxrate", &bitrate]);
            push(&["-bufsize", &bufsize]);
        }
        RateControl::Vbr => push(&["-b:v", &bitrate, "-maxrate", &bufsize, "-bufsize", &bufsize]),
        RateControl::Cqp => match cfg.encoder {
            EncoderKind::X264 | EncoderKind::X265 => push(&["-crf", "20"]),
            EncoderKind::NvencH264 | EncoderKind::NvencHevc | EncoderKind::NvencAv1 => {
                push(&["-rc", "constqp", "-qp", "20"])
            }
            _ => push(&["-qp_i", "20", "-qp_p", "22"]),
        },
    }
    let pix_fmt = if matches!(
        cfg.encoder,
        EncoderKind::QsvH264 | EncoderKind::QsvHevc | EncoderKind::QsvAv1
    ) {
        "nv12"
    } else {
        "yuv420p"
    };
    push(&["-g", &gop, "-bf", "0", "-pix_fmt", pix_fmt]);
    push(&[
        "-colorspace",
        "bt709",
        "-color_primaries",
        "bt709",
        "-color_trc",
        "bt709",
    ]);
    push(&["-color_range", "tv", "-fps_mode", "cfr"]);

    // Audio encoder.
    let abitrate = format!("{}k", cfg.audio.bitrate_kbps.max(64));
    push(&["-c:a", "aac", "-b:a", &abitrate, "-ar", &sr, "-ac", &ch]);

    match &cfg.target {
        OutputTarget::File(path) => {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            match ext.as_str() {
                "mp4" | "mov" | "m4v" => {
                    push(&["-movflags", "+frag_keyframe+empty_moov+default_base_moof"])
                }
                "flv" => push(&["-f", "flv"]),
                "ts" => push(&["-f", "mpegts"]),
                _ => push(&["-f", "matroska"]),
            }
            a.push(path.to_string_lossy().into_owned());
        }
        OutputTarget::Stream(url) if url == "null" => {
            push(&["-f", "null", "-"]);
        }
        OutputTarget::Stream(url) => {
            if url.starts_with("srt://") {
                push(&["-f", "mpegts"]);
            } else {
                push(&["-f", "flv", "-flvflags", "no_duration_filesize"]);
            }
            a.push(url.clone());
        }
    }
    a
}

fn stderr_reader(stderr: impl Read, shared: &Shared) {
    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
        let line = line.trim().to_string();
        if line.is_empty() {
            continue;
        }
        warn!("ffmpeg: {}", redact_urls_in(&line));
        let mut tail = shared.stderr_tail.lock();
        tail.push_back(redact_urls_in(&line));
        if tail.len() > STDERR_TAIL {
            tail.pop_front();
        }
    }
}

fn redact_urls_in(line: &str) -> String {
    line.split(' ')
        .map(|w| {
            if w.contains("://") {
                redact_stream_url(w)
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn progress_reader(stdout: impl Read, shared: &Shared) {
    let mut pending = SessionStats::default();
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "frame" => pending.encoded_frames = value.parse().unwrap_or(0),
            "fps" => pending.encode_fps = value.parse().unwrap_or(0.0),
            "bitrate" => {
                pending.bitrate_kbps = value
                    .trim_end_matches("kbits/s")
                    .trim()
                    .parse()
                    .unwrap_or(0.0)
            }
            "total_size" => pending.output_bytes = value.parse().unwrap_or(0),
            "out_time_us" | "out_time_ms" => {
                // Both keys are microseconds in FFmpeg (out_time_ms is a historical misnomer).
                pending.output_seconds = value.parse::<f64>().unwrap_or(0.0) / 1_000_000.0
            }
            "drop_frames" => pending.dropped_frames = value.parse().unwrap_or(0),
            "speed" => pending.speed = value.trim_end_matches('x').parse().unwrap_or(0.0),
            "progress" => {
                *shared.stats.lock() = pending.clone();
                let mut state = shared.state.lock();
                if *state == SessionState::Starting {
                    *state = SessionState::Running;
                }
            }
            _ => {}
        }
    }
}

fn audio_writer(listener: TcpListener, shared: &Shared, epoch: &OnceLock<Instant>) {
    let deadline = Instant::now() + CONNECT_TIMEOUT;
    let mut stream: TcpStream = loop {
        if shared.stop.load(Ordering::SeqCst) {
            return;
        }
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() > deadline {
                    shared.fail(shared.failure_reason("FFmpeg did not start in time"));
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => {
                shared.fail(format!("Audio feed error: {e}"));
                return;
            }
        }
    };
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let start = *epoch.get_or_init(Instant::now);

    let channels = INPUT_AUDIO_CHANNELS as u64;
    let rate = INPUT_AUDIO_RATE as u64;
    let mut frames_written: u64 = 0;
    let mut buf: Vec<f32> = Vec::with_capacity(4096);

    while !shared.stop.load(Ordering::SeqCst) {
        // Keep ~20 ms ahead of the clock so FFmpeg never starves.
        let due = ((start.elapsed().as_secs_f64() + 0.02) * rate as f64) as u64;
        if due > frames_written {
            let frames = (due - frames_written).min(rate); // at most 1 s per write
            let wanted = (frames * channels) as usize;
            buf.clear();
            {
                let mut q = shared.audio_queue.lock();
                let take = wanted.min(q.len());
                buf.extend(q.drain(..take));
            }
            buf.resize(wanted, 0.0);
            if stream.write_all(bytemuck::cast_slice(&buf)).is_err() {
                if !shared.stop.load(Ordering::SeqCst) {
                    shared.fail(shared.failure_reason("Encoder closed the audio feed"));
                }
                return;
            }
            frames_written += frames;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

fn video_writer(mut stdin: ChildStdin, shared: &Shared, epoch: &OnceLock<Instant>) {
    let cfg = &shared.config;
    let frame_bytes = (cfg.width * cfg.height * 4) as usize;
    let frame_dur = Duration::from_secs_f64(1.0 / cfg.fps as f64);
    // Opaque black until the compositor provides a frame.
    let black: Arc<Vec<u8>> = Arc::new(
        std::iter::repeat_n([0u8, 0, 0, 255], frame_bytes / 4)
            .flatten()
            .collect(),
    );

    // FFmpeg reads (and probes) stdin before it connects to the audio socket, so feed
    // frames at the nominal rate until the shared clock starts.
    let mut written: u64 = 0;
    let pre_start = Instant::now();
    let start = loop {
        if shared.stop.load(Ordering::SeqCst) {
            return;
        }
        if let Some(t) = epoch.get() {
            break *t;
        }
        let frame = shared
            .latest_frame
            .lock()
            .clone()
            .unwrap_or_else(|| black.clone());
        if stdin.write_all(&frame).is_err() {
            if !shared.stop.load(Ordering::SeqCst) {
                shared.fail(shared.failure_reason("Encoder rejected the video feed"));
            }
            return;
        }
        let next = pre_start + frame_dur * (written as u32 + 1);
        written += 1;
        if let Some(wait) = next.checked_duration_since(Instant::now()) {
            thread::sleep(wait);
        }
    };
    // Frames written before the clock started belong to the probe window; the timeline
    // proper begins now.
    let mut index: u64 = 0;

    while !shared.stop.load(Ordering::SeqCst) {
        let due = (start.elapsed().as_secs_f64() * cfg.fps as f64) as u64 + 1;
        if due <= index {
            let next = start + frame_dur.mul_f64(index as f64);
            if let Some(wait) = next.checked_duration_since(Instant::now()) {
                thread::sleep(wait.min(Duration::from_millis(20)));
            }
            continue;
        }
        let backlog = due - index;
        let max_catch_up = (MAX_CATCH_UP.as_secs_f64() * cfg.fps as f64) as u64;
        if backlog > max_catch_up {
            // The encoder stalled for too long: skip ahead and account for it honestly.
            let skip = backlog - 1;
            shared.skipped_frames.fetch_add(skip, Ordering::Relaxed);
            index += skip;
        }
        let frame = shared
            .latest_frame
            .lock()
            .clone()
            .unwrap_or_else(|| black.clone());
        if stdin.write_all(&frame).is_err() {
            if !shared.stop.load(Ordering::SeqCst) {
                shared.fail(shared.failure_reason("Encoder rejected the video feed"));
            }
            return;
        }
        index += 1;
        shared.submitted_frames.fetch_add(1, Ordering::Relaxed);
    }
    // Dropping stdin signals EOF; FFmpeg flushes and finalises the container.
    drop(stdin);
}

fn supervisor(mut child: Child, shared: &Shared) {
    let mut stop_seen: Option<Instant> = None;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut state = shared.state.lock();
                match &*state {
                    SessionState::Stopping => *state = SessionState::Stopped,
                    SessionState::Failed(_) | SessionState::Stopped => {}
                    _ => {
                        drop(state);
                        let reason = if status.success() {
                            "Encoder finished unexpectedly".to_string()
                        } else {
                            shared.failure_reason(&format!("FFmpeg exited ({status})"))
                        };
                        shared.fail(reason);
                    }
                }
                info!("Output session ended ({})", status);
                return;
            }
            Ok(None) => {}
            Err(e) => {
                shared.fail(format!("Lost track of FFmpeg: {e}"));
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
        if shared.stop.load(Ordering::SeqCst) {
            let since = *stop_seen.get_or_insert_with(Instant::now);
            if since.elapsed() > FINALIZE_TIMEOUT {
                warn!("FFmpeg did not finalise in time; terminating it");
                let _ = child.kill();
                let _ = child.wait();
                let mut state = shared.state.lock();
                if *state == SessionState::Stopping {
                    *state = SessionState::Stopped;
                }
                return;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Builds `<dir>/Zenocast <YYYY-MM-DD HH-MM-SS>.<ext>` using local time when available.
pub fn timestamped_recording_path(dir: &Path, extension: &str) -> PathBuf {
    let stamp = local_timestamp();
    let mut path = dir.join(format!("Zenocast {stamp}.{extension}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("Zenocast {stamp} ({n}).{extension}"));
        n += 1;
    }
    path
}

fn local_timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, mo, d, h, mi, s) = civil_from_unix(secs + local_utc_offset_seconds());
    format!("{y:04}-{mo:02}-{d:02} {h:02}-{mi:02}-{s:02}")
}

/// Best-effort local UTC offset without pulling in a timezone database.
fn local_utc_offset_seconds() -> i64 {
    #[cfg(unix)]
    {
        if let Ok(out) = std::process::Command::new("date").arg("+%z").output() {
            let s = String::from_utf8_lossy(&out.stdout);
            let s = s.trim();
            if s.len() == 5 {
                let sign = if s.starts_with('-') { -1 } else { 1 };
                let h: i64 = s[1..3].parse().unwrap_or(0);
                let m: i64 = s[3..5].parse().unwrap_or(0);
                return sign * (h * 3600 + m * 60);
            }
        }
    }
    0
}

/// Converts a Unix timestamp to (year, month, day, hour, minute, second) in the proleptic
/// Gregorian calendar (Howard Hinnant's days-from-civil algorithm).
fn civil_from_unix(t: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = t.div_euclid(86_400);
    let rem = t.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (
        y,
        m,
        d,
        (rem / 3600) as u32,
        ((rem % 3600) / 60) as u32,
        (rem % 60) as u32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(target: OutputTarget) -> SessionConfig {
        SessionConfig {
            target,
            width: 320,
            height: 180,
            fps: 30,
            encoder: EncoderKind::X264,
            rate_control: RateControl::Cbr,
            video_bitrate_kbps: 800,
            keyframe_interval_seconds: 2,
            audio: AudioEncoderSettings {
                sample_rate: 48_000,
                channels: 2,
                bitrate_kbps: 128,
            },
        }
    }

    #[test]
    fn redacts_stream_keys() {
        assert_eq!(
            redact_stream_url("rtmp://a.rtmp.youtube.com/live2/abcd-efgh-1234"),
            "rtmp://a.rtmp.youtube.com/live2/••••"
        );
        assert_eq!(
            redact_stream_url("srt://host:9000?streamid=secret"),
            "srt://host:9000"
        );
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_from_unix(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(civil_from_unix(1_700_000_000), (2023, 11, 14, 22, 13, 20));
    }

    #[test]
    fn args_pick_container_from_extension() {
        let a = build_ffmpeg_args(&cfg(OutputTarget::File("x/out.mp4".into())), 1);
        assert!(a.iter().any(|s| s.contains("frag_keyframe")));
        let a = build_ffmpeg_args(&cfg(OutputTarget::File("x/out.mkv".into())), 1);
        assert!(a.windows(2).any(|w| w[0] == "-f" && w[1] == "matroska"));
        let a = build_ffmpeg_args(&cfg(OutputTarget::Stream("rtmp://h/app/key".into())), 1);
        assert!(a.windows(2).any(|w| w[0] == "-f" && w[1] == "flv"));
        assert!(a.iter().any(|s| s == "-tune"));
    }

    #[test]
    fn rejects_odd_resolution() {
        let mut c = cfg(OutputTarget::Stream("null".into()));
        c.width = 321;
        assert!(OutputSession::start(c).is_err());
    }

    /// End-to-end: records two seconds through a real FFmpeg and checks the file.
    #[test]
    fn records_a_playable_file() {
        if find_ffmpeg().is_none() {
            eprintln!("ffmpeg not installed; skipping");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("take.mkv");
        let session = OutputSession::start(cfg(OutputTarget::File(path.clone()))).unwrap();
        let frame = Arc::new(vec![200u8; 320 * 180 * 4]);
        let tone: Vec<f32> = (0..4800).map(|i| ((i as f32) * 0.05).sin() * 0.2).collect();
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(2) {
            session.submit_video_frame(frame.clone());
            session.submit_audio(&tone);
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(session.state(), SessionState::Running);
        session.stop();
        let t1 = Instant::now();
        while session.state().is_active() && t1.elapsed() < Duration::from_secs(10) {
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(session.state(), SessionState::Stopped);
        let meta = std::fs::metadata(&path).unwrap();
        assert!(meta.len() > 1000, "recording too small: {}", meta.len());
    }

    #[test]
    fn reports_failure_for_bad_destination() {
        if find_ffmpeg().is_none() {
            return;
        }
        let session =
            OutputSession::start(cfg(OutputTarget::Stream("rtmp://127.0.0.1:9/x/y".into())))
                .unwrap();
        let t0 = Instant::now();
        while session.state().is_active() && t0.elapsed() < Duration::from_secs(12) {
            session.submit_video_frame(Arc::new(vec![0u8; 320 * 180 * 4]));
            thread::sleep(Duration::from_millis(50));
        }
        match session.state() {
            SessionState::Failed(reason) => assert!(!reason.contains("/x/y"), "{reason}"),
            other => panic!("expected failure, got {other:?}"),
        }
    }
}
