//! Portable fallback backend used on non-Windows hosts.
//!
//! Zenocast's capture stack is built on Windows Graphics Capture and Media Foundation.
//! On other operating systems the studio still runs (editor, compositor, data, control API,
//! file/colour/image/text sources), but OS capture sources report themselves as unavailable
//! instead of failing to build.

use crate::types::{CameraDeviceInfo, CapturedFrame, DisplayInfo, WindowInfo};
use std::sync::Arc;

const UNSUPPORTED: &str = "Screen, window and camera capture require Windows 10/11";

/// No physical displays are enumerable without a native backend.
pub fn enumerate_displays() -> Vec<DisplayInfo> {
    Vec::new()
}

/// No top-level windows are enumerable without a native backend.
pub fn enumerate_windows() -> Vec<WindowInfo> {
    Vec::new()
}

/// No camera devices are enumerable without a native backend.
pub fn enumerate_camera_devices() -> Vec<CameraDeviceInfo> {
    Vec::new()
}

/// GDI-style window grab; unavailable on this platform.
pub fn capture_window_raw(
    _hwnd: isize,
    _capture_cursor: bool,
    _out_width: &mut u32,
    _out_height: &mut u32,
    _out_rgba: &mut Vec<u8>,
) -> Result<(), String> {
    Err(UNSUPPORTED.to_string())
}

/// GDI-style display grab; unavailable on this platform.
pub fn capture_display_raw(
    _x: i32,
    _y: i32,
    _width: u32,
    _height: u32,
    _capture_cursor: bool,
    _out_rgba: &mut Vec<u8>,
) -> Result<(), String> {
    Err(UNSUPPORTED.to_string())
}

/// Hardware capture session placeholder; construction always fails on this platform.
pub struct WgcCaptureSession {
    target_handle: isize,
}

impl WgcCaptureSession {
    pub fn new(hwnd: isize, capture_cursor: bool) -> Result<Self, String> {
        Self::for_window(hwnd, capture_cursor)
    }

    pub fn for_window(_hwnd: isize, _capture_cursor: bool) -> Result<Self, String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn for_monitor(_hmonitor: isize, _capture_cursor: bool) -> Result<Self, String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn get_latest_frame(&self) -> Option<Arc<CapturedFrame>> {
        None
    }

    pub fn hwnd(&self) -> isize {
        self.target_handle
    }

    pub fn target_handle(&self) -> isize {
        self.target_handle
    }

    pub fn stop(&mut self) {}
}

/// Camera session placeholder: constructs successfully but reports the platform error,
/// mirroring how the Windows backend surfaces a missing device.
pub struct MfCameraSession {
    device_id: String,
}

impl MfCameraSession {
    pub fn new(
        device_id_or_name: &str,
        _target_width: u32,
        _target_height: u32,
        _target_format: &str,
    ) -> Result<Self, String> {
        Ok(Self {
            device_id: device_id_or_name.to_string(),
        })
    }

    pub fn get_latest_frame(&self) -> Option<Arc<CapturedFrame>> {
        None
    }

    pub fn is_permission_denied(&self) -> bool {
        false
    }

    pub fn error_message(&self) -> Option<String> {
        Some(UNSUPPORTED.to_string())
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn stop(&mut self) {}
}
