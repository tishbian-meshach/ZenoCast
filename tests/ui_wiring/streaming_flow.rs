//! Streaming must refuse to start without a destination and report failures honestly.

use std::time::{Duration, Instant};
use zeno_ui::ZenocastApp;

#[test]
pub fn test_streaming_requires_a_stream_key() {
    let mut app = ZenocastApp::new_headless();
    // Recording and streaming need a license; tests use a throwaway authority.
    app.license_client = std::sync::Arc::new(zeno_license::LicenseClient::new_mock_valid());
    app.project.settings.output.stream_key.clear();
    app.toggle_streaming();
    assert!(!app.is_streaming, "Streaming without a key must not start");
    let toast = app.toasts.latest().expect("operator must be told why");
    assert!(toast.body.as_deref().unwrap_or("").contains("Stream key"));
}

#[test]
pub fn test_unreachable_server_surfaces_an_error() {
    if zeno_output::find_ffmpeg().is_none() {
        return;
    }
    let ctx = egui::Context::default();
    let mut app = ZenocastApp::new_headless();
    // Recording and streaming need a license; tests use a throwaway authority.
    app.license_client = std::sync::Arc::new(zeno_license::LicenseClient::new_mock_valid());
    app.project.settings.output.stream_url = "rtmp://127.0.0.1:9/live".into();
    app.project.settings.output.stream_key = "secret-key".into();
    app.project.settings.output.encoder_kind = "libx264".into();
    app.project.settings.video.output_width = 320;
    app.project.settings.video.output_height = 180;

    app.toggle_streaming();
    assert!(app.is_streaming, "Session should start connecting");

    let t0 = Instant::now();
    while app.is_streaming && t0.elapsed() < Duration::from_secs(15) {
        app.tick_engine(&ctx);
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!app.is_streaming, "A dead server must end the stream");
    let toast = app.toasts.latest().expect("failure must be reported");
    assert!(!toast
        .body
        .clone()
        .unwrap_or_default()
        .contains("secret-key"));
}
