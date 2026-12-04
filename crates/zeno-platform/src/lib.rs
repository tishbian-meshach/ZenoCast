//! # zeno-platform
//!
//! Platform abstractions, COM wrappers, and isolated unsafe FFI logic.
//!
//! In accordance with the project rules, `unsafe` is strictly quarantined to this crate
//! and direct FFI interfaces. Every unsafe block includes a dedicated `// SAFETY:` rationale.
//!
//! The native backend targets Windows 10/11. Other hosts get a portable fallback so the rest
//! of the studio (editor, compositor, data layer, control API) builds and runs everywhere.

pub mod credentials;
pub mod process;
pub mod types;

#[cfg(windows)]
mod win;
#[cfg(windows)]
use win as backend;

#[cfg(not(windows))]
mod fallback;
#[cfg(not(windows))]
use fallback as backend;

pub use backend::{
    capture_display_raw, capture_window_raw, enumerate_camera_devices, enumerate_displays,
    enumerate_windows, MfCameraSession, WgcCaptureSession,
};
pub use credentials::PlatformCredentialManager;
pub use process::{find_ffmpeg, find_ffprobe, hidden_command, probe_media, MediaInfo};
pub use types::{
    nv12_to_bgra, yuy2_to_bgra, CameraDeviceInfo, CameraFormat, CapturedFrame, DisplayInfo,
    WindowInfo,
};

/// `true` when OS-level screen, window and camera capture is available on this build.
pub const NATIVE_CAPTURE: bool = cfg!(windows);

/// Sets the Windows taskbar identity so the running app groups with its shortcut and icon.
#[cfg(windows)]
pub fn set_app_user_model_id(id: &str) {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = std::ffi::OsStr::new(id)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    #[link(name = "shell32")]
    extern "system" {
        fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
    }
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call; the function
    // copies it.
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
    }
}
