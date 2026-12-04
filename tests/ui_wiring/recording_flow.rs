//! Drives a real local recording through the studio controller and FFmpeg.

use std::time::{Duration, Instant};
use tempfile::tempdir;
use zeno_ui::ZenocastApp;

fn pump(app: &mut ZenocastApp, ctx: &egui::Context, dur: Duration) {
    let t0 = Instant::now();
    while t0.elapsed() < dur {
        app.tick_engine(ctx);
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
pub fn test_start_stop_local_recording_creates_valid_file_on_disk() {
    if zeno_output::find_ffmpeg().is_none() {
        eprintln!("ffmpeg not installed; skipping");
        return;
    }
    let temp_dir = tempdir().expect("Temporary directory for recording test");
    let ctx = egui::Context::default();

    let mut app = ZenocastApp::new_headless();
    // Recording and streaming need a license; tests use a throwaway authority.
    app.license_client = std::sync::Arc::new(zeno_license::LicenseClient::new_mock_valid());
    app.project.settings.output.record_directory = temp_dir.path().to_string_lossy().into();
    app.project.settings.output.encoder_kind = "libx264".into();
    app.project.settings.video.output_width = 640;
    app.project.settings.video.output_height = 360;
    app.project.settings.video.fps = 30.0;

    assert!(!app.is_recording);
    app.toggle_recording();
    assert!(app.is_recording, "App must transition to recording state");

    pump(&mut app, &ctx, Duration::from_millis(1500));
    assert!(app.is_recording, "Recording must still be running");

    app.toggle_recording();
    assert!(!app.is_recording, "App must transition back to idle state");

    // Finalisation happens in the background; wait for the "saved" event.
    let t0 = Instant::now();
    while app.outputs.is_finalizing() && t0.elapsed() < Duration::from_secs(30) {
        pump(&mut app, &ctx, Duration::from_millis(50));
    }
    let path = app
        .outputs
        .last_recording()
        .cloned()
        .expect("A finished recording path must be reported");
    assert!(path.starts_with(temp_dir.path()));
    let size = std::fs::metadata(&path).expect("recording exists").len();
    assert!(size > 1000, "Recorded file is too small ({size} bytes)");
}
