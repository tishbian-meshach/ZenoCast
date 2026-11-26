//! Windows backend: WGC / GDI capture, Media Foundation cameras, Win32 enumeration.

mod camera;
mod capture;
mod display;
mod window;

pub use camera::{enumerate_camera_devices, MfCameraSession};
pub use capture::{capture_display_raw, capture_window_raw, WgcCaptureSession};
pub use display::enumerate_displays;
pub use window::enumerate_windows;
