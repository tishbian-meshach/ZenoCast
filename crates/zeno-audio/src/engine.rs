//! Real-time audio capture and mixing.
//!
//! The [`AudioEngine`] owns one capture stream per audio source (microphones, line inputs,
//! and desktop audio via loopback where the platform supports it), converts everything to
//! 48 kHz interleaved stereo `f32`, and mixes it on a dedicated thread every 10 ms with
//! per-channel gain/mute, a master bus, and peak metering. Mixed audio is collected in a
//! bounded buffer that the studio drains once per frame and feeds to its encoders.
//!
//! cpal streams are not `Send` on every platform, so they live on the engine thread and are
//! created/destroyed through a command channel.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;
use tracing::{info, warn};

/// Engine sample rate (Hz).
pub const ENGINE_RATE: u32 = 48_000;
/// Engine channel count (interleaved stereo).
pub const ENGINE_CHANNELS: usize = 2;
const TICK: Duration = Duration::from_millis(10);
/// Per-channel buffering above which old audio is dropped to bound latency/drift.
const MAX_CHANNEL_LATENCY_FRAMES: usize = (ENGINE_RATE as usize) / 5; // 200 ms
/// Mixed audio kept for the consumer (1 s).
const MAX_MIXED_FRAMES: usize = ENGINE_RATE as usize;

/// What a capture channel listens to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureKind {
    /// A microphone / line input. Empty name = system default input.
    Input(String),
    /// Desktop audio (what you hear). Empty name = default output device.
    Loopback(String),
    /// Samples pushed by code (media playback, tests).
    Manual,
}

/// Lock-free `f32` cell.
#[derive(Debug, Default)]
struct AtomicF32(AtomicU32);

impl AtomicF32 {
    fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Ordering::Relaxed);
    }
}

/// Shared state of one capture channel.
struct Channel {
    /// Pre-fader DSP chain and the definition it was built from (rebuilt on change).
    filters: Mutex<(zeno_core::FilterChain, Vec<Box<dyn crate::filters::AudioFilter>>)>,
    gain: AtomicF32,
    muted: AtomicBool,
    /// Peak of the last mix tick, post-gain (linear).
    peak: AtomicF32,
    buffer: Mutex<VecDeque<f32>>,
    status: Mutex<Option<String>>,
}

impl Channel {
    fn new(gain: f32, muted: bool) -> Self {
        Self {
            filters: Mutex::new((zeno_core::FilterChain::default(), Vec::new())),
            gain: AtomicF32::new(gain),
            muted: AtomicBool::new(muted),
            peak: AtomicF32::new(0.0),
            buffer: Mutex::new(VecDeque::new()),
            status: Mutex::new(None),
        }
    }

    fn push(&self, stereo: &[f32]) {
        let mut b = self.buffer.lock();
        b.extend(stereo.iter().copied());
        let max = MAX_CHANNEL_LATENCY_FRAMES * ENGINE_CHANNELS;
        if b.len() > max {
            // Keep the newest half of the window: drift/backlog correction.
            let excess = b.len() - max / 2;
            b.drain(..excess);
        }
    }
}

struct Shared {
    channels: Mutex<HashMap<String, Arc<Channel>>>,
    master_gain: AtomicF32,
    master_muted: AtomicBool,
    master_peak: [AtomicF32; 2],
    mixed: Mutex<VecDeque<f32>>,
    running: AtomicBool,
}

enum Command {
    Add {
        id: String,
        kind: CaptureKind,
        channel: Arc<Channel>,
    },
    Remove(String),
}

/// The studio's audio engine.
pub struct AudioEngine {
    shared: Arc<Shared>,
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    /// Starts the engine thread.
    pub fn new() -> Self {
        Self::build(true)
    }

    /// An engine without the real-time thread: nothing is captured or mixed until
    /// [`mix_now`](Self::mix_now) is called (offline rendering, tests).
    pub fn new_offline() -> Self {
        Self::build(false)
    }

    fn build(realtime: bool) -> Self {
        let shared = Arc::new(Shared {
            channels: Mutex::new(HashMap::new()),
            master_gain: AtomicF32::new(1.0),
            master_muted: AtomicBool::new(false),
            master_peak: [AtomicF32::new(0.0), AtomicF32::new(0.0)],
            mixed: Mutex::new(VecDeque::new()),
            running: AtomicBool::new(true),
        });
        let (tx, rx) = channel();
        let thread_shared = shared.clone();
        let thread = if realtime {
            std::thread::Builder::new()
                .name("zc-audio-engine".into())
                .spawn(move || engine_thread(thread_shared, rx))
                .ok()
        } else {
            drop((thread_shared, rx));
            None
        };
        Self {
            shared,
            commands: tx,
            thread,
        }
    }

    /// Adds (or replaces) a capture channel.
    pub fn set_channel(&self, id: &str, kind: CaptureKind, gain: f32, muted: bool) {
        let channel = Arc::new(Channel::new(gain, muted));
        self.shared
            .channels
            .lock()
            .insert(id.to_string(), channel.clone());
        let _ = self.commands.send(Command::Add {
            id: id.to_string(),
            kind,
            channel,
        });
    }

    /// Sets a channel's audio filters (gain, gate, compressor, limiter, EQ, noise
    /// suppression). Cheap to call every frame: the chain is only rebuilt when it changes.
    pub fn set_filters(&self, id: &str, chain: &zeno_core::FilterChain) {
        if let Some(c) = self.shared.channels.lock().get(id) {
            let mut f = c.filters.lock();
            if f.0 != *chain {
                *f = (chain.clone(), crate::filters::build_chain(chain));
            }
        }
    }

    /// Removes a capture channel and closes its device stream.
    pub fn remove_channel(&self, id: &str) {
        self.shared.channels.lock().remove(id);
        let _ = self.commands.send(Command::Remove(id.to_string()));
    }

    /// Removes every channel.
    pub fn clear(&self) {
        let ids: Vec<String> = self.shared.channels.lock().keys().cloned().collect();
        for id in ids {
            self.remove_channel(&id);
        }
    }

    /// IDs of all channels.
    pub fn channel_ids(&self) -> Vec<String> {
        self.shared.channels.lock().keys().cloned().collect()
    }

    /// Sets a channel's linear gain and mute state.
    pub fn set_gain(&self, id: &str, gain: f32, muted: bool) {
        if let Some(c) = self.shared.channels.lock().get(id) {
            c.gain.set(gain.max(0.0));
            c.muted.store(muted, Ordering::Relaxed);
        }
    }

    /// Sets the master bus gain and mute state.
    pub fn set_master(&self, gain: f32, muted: bool) {
        self.shared.master_gain.set(gain.max(0.0));
        self.shared.master_muted.store(muted, Ordering::Relaxed);
    }

    /// Feeds 48 kHz interleaved stereo samples into a [`CaptureKind::Manual`] channel.
    pub fn push_samples(&self, id: &str, stereo: &[f32]) {
        if let Some(c) = self.shared.channels.lock().get(id) {
            c.push(stereo);
        }
    }

    /// Latest post-fader peak of a channel (linear, 0..1+).
    pub fn channel_peak(&self, id: &str) -> f32 {
        self.shared
            .channels
            .lock()
            .get(id)
            .map(|c| c.peak.get())
            .unwrap_or(0.0)
    }

    /// Device error for a channel, if its stream could not be opened.
    pub fn channel_status(&self, id: &str) -> Option<String> {
        self.shared
            .channels
            .lock()
            .get(id)
            .and_then(|c| c.status.lock().clone())
    }

    /// Latest master peaks (left, right), linear.
    pub fn master_peaks(&self) -> [f32; 2] {
        [
            self.shared.master_peak[0].get(),
            self.shared.master_peak[1].get(),
        ]
    }

    /// Takes all mixed audio produced since the last call (48 kHz interleaved stereo).
    pub fn take_mixed(&self) -> Vec<f32> {
        self.shared.mixed.lock().drain(..).collect()
    }

    /// Mixes one block of `frames` frames immediately (used by tests and offline rendering).
    pub fn mix_now(&self, frames: usize) -> Vec<f32> {
        mix_block(&self.shared, frames)
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.shared.running.store(false, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Converts a linear amplitude to dBFS (clamped at -60).
pub fn linear_to_db(v: f32) -> f32 {
    if v <= 0.001 {
        -60.0
    } else {
        (20.0 * v.log10()).max(-60.0)
    }
}

fn mix_block(shared: &Shared, frames: usize) -> Vec<f32> {
    let n = frames * ENGINE_CHANNELS;
    let mut out = vec![0.0f32; n];
    let channels: Vec<Arc<Channel>> = shared.channels.lock().values().cloned().collect();
    for ch in channels {
        let gain = if ch.muted.load(Ordering::Relaxed) {
            0.0
        } else {
            ch.gain.get()
        };
        let mut peak = 0.0f32;
        let mut block: Vec<f32> = {
            let mut buf = ch.buffer.lock();
            let take = n.min(buf.len() - buf.len() % ENGINE_CHANNELS);
            buf.drain(..take).collect()
        };
        // Filters run pre-fader, in chain order.
        for f in ch.filters.lock().1.iter_mut() {
            if f.is_enabled() {
                f.process(&mut block, ENGINE_RATE);
            }
        }
        for (o, s) in out.iter_mut().zip(block) {
            let v = s * gain;
            peak = peak.max(v.abs());
            *o += v;
        }
        // Meters fall back smoothly instead of flickering to zero between blocks.
        let prev = ch.peak.get();
        ch.peak.set(peak.max(prev * 0.85));
    }

    let master = if shared.master_muted.load(Ordering::Relaxed) {
        0.0
    } else {
        shared.master_gain.get()
    };
    let mut peaks = [0.0f32; 2];
    for (i, s) in out.iter_mut().enumerate() {
        // Hard limit at full scale so overs never wrap in the encoder.
        *s = (*s * master).clamp(-1.0, 1.0);
        peaks[i % 2] = peaks[i % 2].max(s.abs());
    }
    for (slot, p) in shared.master_peak.iter().zip(peaks) {
        let prev = slot.get();
        slot.set(p.max(prev * 0.85));
    }
    out
}

fn engine_thread(shared: Arc<Shared>, rx: Receiver<Command>) {
    let mut streams: HashMap<String, cpal::Stream> = HashMap::new();
    let start = Instant::now();
    let mut mixed_frames: u64 = 0;

    while shared.running.load(Ordering::SeqCst) {
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                Command::Add { id, kind, channel } => {
                    streams.remove(&id);
                    match open_stream(&kind, channel.clone()) {
                        Ok(Some(stream)) => {
                            *channel.status.lock() = None;
                            streams.insert(id, stream);
                        }
                        Ok(None) => {}
                        Err(e) => {
                            warn!("Audio source '{}' unavailable: {}", id, e);
                            *channel.status.lock() = Some(e);
                        }
                    }
                }
                Command::Remove(id) => {
                    streams.remove(&id);
                }
            }
        }

        let due = (start.elapsed().as_secs_f64() * ENGINE_RATE as f64) as u64;
        if due > mixed_frames {
            let frames = (due - mixed_frames).min(ENGINE_RATE as u64) as usize;
            let block = mix_block(&shared, frames);
            mixed_frames += frames as u64;
            let mut mixed = shared.mixed.lock();
            mixed.extend(block);
            let max = MAX_MIXED_FRAMES * ENGINE_CHANNELS;
            if mixed.len() > max {
                let excess = mixed.len() - max;
                mixed.drain(..excess);
            }
        }
        std::thread::sleep(TICK);
    }
}

/// Converts device frames (any channel count, any rate) to 48 kHz stereo.
struct Converter {
    in_channels: usize,
    ratio: f64,
    pos: f64,
    last: [f32; 2],
}

impl Converter {
    fn new(in_channels: usize, in_rate: u32) -> Self {
        Self {
            in_channels: in_channels.max(1),
            ratio: in_rate as f64 / ENGINE_RATE as f64,
            pos: 0.0,
            last: [0.0; 2],
        }
    }

    fn stereo_frame(&self, frame: &[f32]) -> [f32; 2] {
        match self.in_channels {
            1 => [frame[0], frame[0]],
            _ => [frame[0], frame[1]],
        }
    }

    /// Linear-interpolating resampler; good enough for monitoring and speech/music capture.
    fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let frames: Vec<[f32; 2]> = input
            .chunks_exact(self.in_channels)
            .map(|f| self.stereo_frame(f))
            .collect();
        if frames.is_empty() {
            return;
        }
        if (self.ratio - 1.0).abs() < 1e-9 {
            for f in &frames {
                out.extend_from_slice(f);
            }
            self.last = *frames.last().unwrap_or(&self.last);
            return;
        }
        // Output position `pos` interpolates between input frames `i - 1` and `i`
        // (`i - 1` is the last frame of the previous block when `i == 0`).
        while self.pos < frames.len() as f64 {
            let i = self.pos.floor() as usize;
            let t = (self.pos - i as f64) as f32;
            let a = if i == 0 { self.last } else { frames[i - 1] };
            let b = frames[i];
            out.push(a[0] + (b[0] - a[0]) * t);
            out.push(a[1] + (b[1] - a[1]) * t);
            self.pos += self.ratio;
        }
        self.pos -= frames.len() as f64;
        self.last = *frames.last().unwrap_or(&self.last);
    }
}

fn find_device(kind: &CaptureKind) -> Result<(cpal::Device, cpal::SupportedStreamConfig), String> {
    let host = cpal::default_host();
    match kind {
        CaptureKind::Input(name) => {
            let device = if name.is_empty() || name.eq_ignore_ascii_case("default") {
                host.default_input_device()
            } else {
                host.input_devices()
                    .map_err(|e| e.to_string())?
                    .find(|d| d.name().map(|n| &n == name).unwrap_or(false))
            }
            .ok_or_else(|| format!("Input device '{}' not found", display_name(name)))?;
            let cfg = device.default_input_config().map_err(|e| e.to_string())?;
            Ok((device, cfg))
        }
        CaptureKind::Loopback(name) => {
            // Windows: WASAPI loopback on an output device. Linux/PulseAudio/PipeWire: a
            // "monitor" input. Other hosts: unsupported.
            if cfg!(windows) {
                let device = if name.is_empty() || name.eq_ignore_ascii_case("default") {
                    host.default_output_device()
                } else {
                    host.output_devices()
                        .map_err(|e| e.to_string())?
                        .find(|d| d.name().map(|n| &n == name).unwrap_or(false))
                }
                .ok_or_else(|| format!("Output device '{}' not found", display_name(name)))?;
                let cfg = device.default_output_config().map_err(|e| e.to_string())?;
                Ok((device, cfg))
            } else {
                let device = host
                    .input_devices()
                    .map_err(|e| e.to_string())?
                    .find(|d| {
                        d.name()
                            .map(|n| {
                                let n = n.to_lowercase();
                                n.contains("monitor")
                                    && (name.is_empty() || n.contains(&name.to_lowercase()))
                            })
                            .unwrap_or(false)
                    })
                    .ok_or_else(|| {
                        "Desktop audio capture needs a 'monitor' input (PulseAudio/PipeWire)"
                            .to_string()
                    })?;
                let cfg = device.default_input_config().map_err(|e| e.to_string())?;
                Ok((device, cfg))
            }
        }
        CaptureKind::Manual => Err("manual channel".into()),
    }
}

fn display_name(name: &str) -> &str {
    if name.is_empty() {
        "default"
    } else {
        name
    }
}

fn open_stream(kind: &CaptureKind, channel: Arc<Channel>) -> Result<Option<cpal::Stream>, String> {
    if matches!(kind, CaptureKind::Manual) {
        return Ok(None);
    }
    let (device, cfg) = find_device(kind)?;
    let config: cpal::StreamConfig = cfg.config();
    let conv = Arc::new(Mutex::new(Converter::new(
        config.channels as usize,
        config.sample_rate.0,
    )));
    let err_channel = channel.clone();
    let err_fn = move |e: cpal::StreamError| {
        *err_channel.status.lock() = Some(e.to_string());
    };

    macro_rules! build {
        ($t:ty, $to_f32:expr) => {{
            let channel = channel.clone();
            let conv = conv.clone();
            device.build_input_stream(
                &config,
                move |data: &[$t], _: &cpal::InputCallbackInfo| {
                    let samples: Vec<f32> = data.iter().map(|&s| $to_f32(s)).collect();
                    let mut out = Vec::with_capacity(samples.len() * 2);
                    conv.lock().process(&samples, &mut out);
                    channel.push(&out);
                },
                err_fn,
                None,
            )
        }};
    }

    let stream = match cfg.sample_format() {
        cpal::SampleFormat::F32 => build!(f32, |s: f32| s),
        cpal::SampleFormat::I16 => build!(i16, |s: i16| s as f32 / 32768.0),
        cpal::SampleFormat::U16 => build!(u16, |s: u16| (s as f32 - 32768.0) / 32768.0),
        cpal::SampleFormat::I32 => build!(i32, |s: i32| s as f32 / 2_147_483_648.0),
        other => return Err(format!("Unsupported sample format {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    info!(
        "Audio capture started: {} ({} Hz, {} ch)",
        device.name().unwrap_or_default(),
        config.sample_rate.0,
        config.channels
    );
    Ok(Some(stream))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_filters_apply_before_the_fader() {
        let engine = AudioEngine::new_offline();
        engine.set_channel("mic", CaptureKind::Input(String::new()), 1.0, false);
        let mut chain = zeno_core::FilterChain::default();
        let mut gain = zeno_core::FilterDefinition::new(zeno_core::FilterKind::Gain);
        gain.settings = zeno_core::FilterSettings::Gain { gain_db: -6.0206 };
        chain.filters.push(gain);
        engine.set_filters("mic", &chain);
        engine.push_samples("mic", &[0.5; 960]);
        let out = engine.mix_now(480);
        assert!((out[100] - 0.25).abs() < 1e-3, "-6 dB filter halves the signal: {}", out[100]);
    }

    #[test]
    fn mixes_gain_mute_and_master() {
        let engine = AudioEngine::new_offline();
        engine.set_channel("a", CaptureKind::Manual, 0.5, false);
        engine.set_channel("b", CaptureKind::Manual, 1.0, true);
        engine.push_samples("a", &[0.8; 960]);
        engine.push_samples("b", &[0.8; 960]);
        let out = engine.mix_now(480);
        assert_eq!(out.len(), 960);
        assert!(
            out.iter().all(|s| (*s - 0.4).abs() < 1e-6),
            "{:?}",
            &out[..4]
        );
        assert!((engine.channel_peak("a") - 0.4).abs() < 1e-6);

        engine.set_master(0.5, false);
        engine.push_samples("a", &[0.8; 960]);
        let out = engine.mix_now(480);
        assert!(out.iter().all(|s| (*s - 0.2).abs() < 1e-6));

        engine.set_master(1.0, true);
        engine.push_samples("a", &[0.8; 960]);
        assert!(engine.mix_now(480).iter().all(|s| *s == 0.0));
    }

    #[test]
    fn missing_samples_are_silence_and_output_is_clamped() {
        let engine = AudioEngine::new_offline();
        engine.set_channel("a", CaptureKind::Manual, 4.0, false);
        engine.push_samples("a", &[0.9; 100]);
        let out = engine.mix_now(480);
        assert_eq!(out.len(), 960);
        assert!(out[..100].iter().all(|s| *s <= 1.0 && *s > 0.99));
        assert!(out[100..].iter().all(|s| *s == 0.0));
    }

    #[test]
    fn engine_produces_realtime_audio_and_reports_missing_devices() {
        let engine = AudioEngine::new();
        engine.set_channel(
            "mic",
            CaptureKind::Input("No Such Device 123".into()),
            1.0,
            false,
        );
        std::thread::sleep(Duration::from_millis(120));
        let mixed = engine.take_mixed();
        // ~120 ms of stereo silence at 48 kHz.
        assert!(mixed.len() > 48 * 2 * 60, "got {}", mixed.len());
        assert!(engine.channel_status("mic").is_some());
    }

    #[test]
    fn converter_resamples_and_upmixes() {
        let mut c = Converter::new(1, 24_000);
        let mut out = Vec::new();
        c.process(&[0.5; 240], &mut out);
        // 240 mono frames at 24 kHz -> ~480 stereo frames at 48 kHz.
        assert!((out.len() as i64 - 960).abs() <= 4, "{}", out.len());
        assert!(out.iter().skip(4).all(|s| (*s - 0.5).abs() < 1e-6));
    }
}
