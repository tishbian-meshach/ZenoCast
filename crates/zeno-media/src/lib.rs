//! # zeno-media
//!
//! Live video and frame capture sources: Windows Graphics Capture, Media Foundation cameras,
//! and physical monitor/window ingest pipelines.

pub mod audio_source;
pub mod browser_source;
pub mod camera_source;
pub mod color_source;
pub mod device_manager;
pub mod display_source;
pub mod error;
pub mod image_source;
pub mod ndi;
pub mod registry;
pub mod slate;
pub mod source;
pub mod spout;
pub mod text_source;
pub mod texture_buffer;
pub mod video_source;
pub mod window_source;

// Re-exports
pub use audio_source::AudioCaptureSource;
pub use browser_source::BrowserSource;
pub use camera_source::CameraCaptureSource;
pub use color_source::ColorSource;
pub use device_manager::{DeviceManager, HotplugEvent};
pub use display_source::DisplayCaptureSource;
pub use error::SourceError;
pub use image_source::ImageSource;
pub use ndi::NdiSource;
pub use registry::{create_source_from_properties, SourceRegistry};
pub use source::{Source, SourceKind, SourceProperties, VideoFrame};
pub use spout::SpoutSource;
pub use text_source::{text_caret_map, TextAlign, TextSource, DEFAULT_FONT, FONT_FAMILIES};
pub use texture_buffer::DoubleBufferedTexture;
pub use video_source::VideoSource;
pub use window_source::WindowCaptureSource;

// Platform re-exports
pub use zeno_platform::{CameraDeviceInfo, CameraFormat, DisplayInfo, WindowInfo};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn test_device_enumeration() {
        let manager = DeviceManager::new();
        let displays = manager.list_displays();
        let windows = manager.list_windows();
        let cameras = manager.list_cameras();

        println!(
            "Enumerated: {} displays, {} windows, {} cameras",
            displays.len(),
            windows.len(),
            cameras.len()
        );

        // On any graphical Windows system, at least one display exists
        assert!(
            !displays.is_empty(),
            "Expected at least 1 connected display"
        );
    }

    #[test]
    fn test_hotplug_polling() {
        let mut manager = DeviceManager::new();
        let events = manager.poll_hotplug_events();
        // Since no physical device connected in 1 millisecond, initial events list is empty
        assert!(events.is_empty());
    }

    #[test]
    fn test_camera_without_device_shows_a_static_slate() {
        use pollster::FutureExt;
        use zeno_engine::GpuContext;

        let gpu = GpuContext::init_headless()
            .block_on()
            .expect("Headless GPU context initialization");

        let mut source = CameraCaptureSource::default_or_fallback();
        assert_eq!(source.kind(), SourceKind::CameraCapture);
        assert!(!source.is_active());
        let (expected_w, expected_h) = source.dimensions();
        assert!(expected_w > 0 && expected_h > 0);

        source
            .start(&gpu.device, &gpu.queue)
            .expect("Start camera source");
        assert!(source.is_active());

        // Update frame at t = 0.0s
        source.update(&gpu.device, &gpu.queue, 0.0);
        let frame1 = source.get_frame().expect("Frame ready at t=0.0");
        assert_eq!(frame1.width, expected_w);
        assert_eq!(frame1.height, expected_h);
        assert_eq!(frame1.timestamp_seconds, 0.0);

        // The slate is uploaded once, not re-rendered every frame.
        let next_t = 1.0 / (source.format().frame_rate as f64) + 0.01;
        source.update(&gpu.device, &gpu.queue, next_t);
        let frame2 = source.get_frame().expect("Frame still available");
        assert_eq!(frame2.timestamp_seconds, 0.0);

        source.stop();
        assert!(!source.is_active());
    }

    #[test]
    fn test_window_source_properties() {
        let mut window_source = WindowCaptureSource::new(0x1234, "Visual Studio Code");
        assert_eq!(window_source.name(), "Visual Studio Code");
        assert_eq!(window_source.hwnd(), 0x1234);
        assert_eq!(window_source.kind(), SourceKind::WindowCapture);

        window_source.set_capture_cursor(false);
        window_source.set_borderless(true);
        window_source.set_target_fps(60.0);
    }

    #[test]
    #[cfg(windows)]
    fn test_display_source_primary_initialization() {
        let display_res = DisplayCaptureSource::primary();
        assert!(
            display_res.is_ok(),
            "Primary display should be detected on Windows"
        );
        let display = display_res.unwrap();
        assert_eq!(display.kind(), SourceKind::DisplayCapture);
        let (w, h) = display.dimensions();
        assert!(w > 0 && h > 0);
    }

    #[test]
    fn test_color_source_and_registry() {
        use pollster::FutureExt;
        use zeno_engine::GpuContext;

        let gpu = GpuContext::init_headless()
            .block_on()
            .expect("Headless GPU context initialization");

        let mut registry = SourceRegistry::new();
        assert!(registry.is_empty());

        let mut color_source = ColorSource::new("Test Red", [1.0, 0.0, 0.0, 1.0], 1920, 1080);
        assert_eq!(color_source.kind(), SourceKind::Color);
        color_source.start(&gpu.device, &gpu.queue).unwrap();
        assert!(color_source.is_active());
        assert!(color_source.is_healthy());

        let id = registry.register(Box::new(color_source));
        assert_eq!(registry.count(), 1);
        assert!(registry.contains(id));

        let views = registry.get_all_frame_views();
        assert_eq!(views.len(), 1);
        assert!(views.contains_key(&id));

        // Live properties update
        let src = registry.get_mut(id).unwrap();
        src.update_properties(
            &SourceProperties::Color {
                color: [0.0, 1.0, 0.0, 1.0],
                width: 1280,
                height: 720,
            },
            &gpu.device,
            &gpu.queue,
        )
        .unwrap();
        assert_eq!(src.dimensions(), (1280, 720));

        let removed = registry.unregister(id);
        assert!(removed.is_some());
        assert!(!removed.unwrap().is_active());
        assert!(registry.is_empty());
    }
}
