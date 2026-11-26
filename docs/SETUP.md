# Development setup

Zenocast is a Rust workspace (stable toolchain). It builds natively on Windows 10/11 and
Linux. Screen, window and camera capture are Windows-only; everything else works on both.

## Runtime dependency: FFmpeg

Recording, streaming and video playback call the `ffmpeg` and `ffprobe` executables. Install
FFmpeg and make sure both are on `PATH`, or place them next to `zenocast(.exe)`, or point
`ZENOCAST_FFMPEG` / `ZENOCAST_FFPROBE` at them. No FFmpeg development libraries are needed.

## Windows

```powershell
winget install --id Rustlang.Rustup -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Gyan.FFmpeg -e
rustup default stable
rustup component add clippy rustfmt
```

## Linux (Debian/Ubuntu)

```bash
curl https://sh.rustup.rs -sSf | sh
sudo apt install build-essential pkg-config libasound2-dev libgtk-3-dev ffmpeg \
                 libxkbcommon-dev libwayland-dev
```

`libasound2-dev` is needed by the audio engine (cpal) and `libgtk-3-dev` by native file
dialogs. Desktop audio capture uses a PulseAudio/PipeWire "monitor" input.

## Build, run, test

```bash
cargo run -p zeno-app            # debug build of the studio
cargo run -p zeno-app --release  # optimised build
cargo fmt --all -- --check
cargo clippy --workspace --all-targets
cargo test --workspace
```

Tests that need a GPU fall back to a software rasteriser; real-time frame-budget assertions
are skipped there. Tests that need FFmpeg are skipped when it is not installed.

User preferences (stream key, remote API settings, last project) live in
`%APPDATA%\Zenocast` on Windows and `~/.zenocast` elsewhere (override with
`ZENOCAST_CONFIG_DIR`). Recordings default to `Videos/Zenocast`.
