# Zenocast

A live production studio with a motion-graphics editor built in. Switch scenes, mix audio,
record and stream like you would in OBS, and edit your on-air graphics in the same app:
what you change in the Overlay Editor is what goes on air, with no export step.

## What it does

**Studio**
- Scenes and sources: display, window and camera capture (Windows), media files (video,
  images, GIFs), text, colour, motion graphics, microphone and desktop audio.
- Program monitor, or Studio Mode with Preview / Program, CUT, AUTO and a T-bar.
  Transitions: Cut, Fade, Dip to Black, Slide, Wipe, Zoom.
- On-canvas transform gizmo, double-click to edit text in place, layer ordering, blend modes,
  undo/redo.
- Per-source filters: video (colour correction, chroma key, blur, sharpen, crop/pad, mask)
  in the compositor and audio (gain, noise gate, compressor, limiter, 3-band EQ, noise
  suppression) in the live audio engine.
- Audio mixer with real capture (cpal: WASAPI incl. desktop loopback on Windows, ALSA /
  PulseAudio / PipeWire monitors on Linux), live peak meters, faders and mute. Audio follows
  the scene on program.

**Output**
- Recording to MKV / MP4 / MOV / FLV / TS and streaming to YouTube, Twitch, Kick, Facebook
  or any RTMP(S)/SRT server, through a supervised FFmpeg process per output.
- Encoders: x264/x265, NVENC, AMF, Quick Sync (auto-detected), CBR / VBR / CQP.
- Live encoder telemetry (bitrate, fps, dropped frames, speed) and clear errors when
  something fails. Stream keys are stored per machine, never in project files (Windows
  Credential Manager on Windows, an owner-only preferences file elsewhere).

**Overlay Editor** (After Effects-style)
- Tools (selection, hand, zoom, text, rectangle, ellipse), Project panel with compositions,
  viewer, Character and Align panels, and a Timeline: layer switches, labels, parenting,
  duration bars, twirl-down Transform and Source Text with stopwatches, keyframe navigation,
  Linear / Easy Ease / Hold, work area and a graph editor. Text is edited in place on the
  canvas. The canvas shows the actual GPU render that a **Motion Graphics** source puts on air.
- Opens After Effects `.aep` projects (compositions, solids, nulls, text, transforms with
  keyframes and easing, parenting, in/out points); shape contents, precomp and footage
  pixels, cameras, lights, effects and expressions are reported, not imported. Saves `.arx`
  graphics (14 esports templates included); imports Lottie and PSD.

**Control Room**
- Live Program monitor, scene tiles for one-click switching, Go Live / Record, and a live
  data editor. Text sources can show live data with `{placeholders}` (for example
  `{match.team1.score}`) and update on air instantly.
- **Control deck**: build the controls the show needs: counters, text fields, toggles,
  set-value buttons, count-down / count-up timers, scene buttons, show / hide buttons and
  streaming actions, each with its own hotkey and colour, saved with the show.
- **Graphics**: Play In / Play Out cue the overlay (In range, held Loop, Out range), also from
  shortcuts and the API.
- **Spreadsheet feed**: link an Excel or CSV file (key / value columns) and it updates live
  data whenever it is saved ([docs/SHEETS.md](docs/SHEETS.md)).
- Remote control HTTP + WebSocket API for Stream Deck, Companion and scripts, token-protected
  and closed to web pages ([docs/API.md](docs/API.md)).

**Licensing**
- Ed25519-signed license keys and device certificates, online activation with heartbeat or
  offline activation files; recording and streaming need an active license
  ([docs/LICENSE_API.md](docs/LICENSE_API.md)).

**Quality of life**
- A ready-made starter show, autosave with crash recovery, unsaved-changes and
  quit-while-live confirmations, toasts for everything that happens in the background, and
  "no signal" slates that explain why a source has no picture.

## Requirements

- Windows 10/11 x64 (full feature set) or Linux (everything except screen, window and camera
  capture).
- [FFmpeg](https://ffmpeg.org) with `ffprobe` on `PATH` (or next to the executable, or set
  `ZENOCAST_FFMPEG` / `ZENOCAST_FFPROBE`) for recording, streaming and video playback.

## Building

See [docs/SETUP.md](docs/SETUP.md). In short: `cargo run -p zeno-app --release`.

## Workspace

| Crate | Purpose |
| --- | --- |
| `zeno-core` | Primitive types, maths, time, `Property<T>` |
| `zeno-engine` | Motion-graphics model, evaluation and GPU renderer (incl. text) |
| `zeno-format` | `.arx` container format and migrations |
| `zeno-import` | PSD and Lottie importers |
| `zeno-script` | Sandboxed Rhai expressions |
| `zeno-data` | Live data store, rosters, spreadsheet bindings |
| `zeno-media` | Sources (capture, media, text, colour) and "no signal" slates |
| `zeno-audio` | Audio capture/mixing engine, meters, DSP filters |
| `zeno-compositor` | GPU scene compositor, transitions, filters |
| `zeno-output` | FFmpeg output sessions, GPU readback, encoders |
| `zeno-control` | Remote control HTTP/WebSocket API |
| `zeno-platform` | Windows capture backend (portable fallback elsewhere), FFmpeg discovery |
| `zeno-license` | License verification, activation and heartbeat client |
| `zeno-ui-hot` / `zeno-ui` | The studio UI |
| `zeno-app` | Desktop executable |
| `zeno-cli` | Headless rendering / validation tool |
