//! Platform-neutral data types shared by every capture backend.

use std::sync::Arc;

/// A captured video frame with dimensions, pixel memory, timestamp, and sequence counter.
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    pub timestamp_seconds: f64,
    pub sequence: u64,
    pub is_bgra: bool,
}

/// Information about a detected physical monitor/display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayInfo {
    /// Native monitor handle identifier.
    pub hmonitor: isize,
    /// Friendly system device name (e.g. "\\\\.\\DISPLAY1").
    pub name: String,
    /// Monitor pixel bounds (x, y, width, height).
    pub bounds: (i32, i32, u32, u32),
    /// Whether this is the primary system monitor.
    pub is_primary: bool,
}

/// Information about an active top-level desktop window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    /// Native window handle identifier (HWND as isize).
    pub hwnd: isize,
    /// Window title bar text.
    pub title: String,
    /// Window class name (e.g. "Chrome_WidgetWin_1", "Notepad").
    pub class_name: String,
    /// Pixel position and size (x, y, width, height).
    pub bounds: (i32, i32, u32, u32),
    /// Whether the window is currently minimized.
    pub is_minimized: bool,
}

/// Media video format supported by a camera device.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraFormat {
    /// Horizontal resolution in pixels.
    pub width: u32,
    /// Vertical resolution in pixels.
    pub height: u32,
    /// Target frame rate in frames per second.
    pub frame_rate: f32,
    /// Subtype format encoding name (e.g. "NV12", "YUY2", "MJPG", "RGB32").
    pub format_name: String,
}

/// Metadata and capabilities of an attached camera or capture card.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraDeviceInfo {
    /// Device identifier / symbolic link string.
    pub id: String,
    /// Friendly user-facing device name (e.g. "Logitech BRIO", "Cam Link 4K").
    pub name: String,
    /// Supported resolution and framerate combinations.
    pub formats: Vec<CameraFormat>,
    /// Whether access is blocked by system privacy permissions.
    pub is_blocked: bool,
}

/// Converts standard BT.601 / BT.709 NV12 planar image to BGRA8.
pub fn nv12_to_bgra(nv12: &[u8], width: usize, height: usize, out_bgra: &mut [u8]) {
    let y_plane_size = width * height;
    if nv12.len() < y_plane_size + (y_plane_size / 2) || out_bgra.len() < width * height * 4 {
        return;
    }

    let y_plane = &nv12[..y_plane_size];
    let uv_plane = &nv12[y_plane_size..];

    for y in 0..height {
        let uv_row_start = (y / 2) * width;
        let y_row_start = y * width;
        let dst_row_start = y * width * 4;

        for x in 0..width {
            let y_val = y_plane[y_row_start + x] as f32;
            let uv_idx = uv_row_start + (x & !1);
            let u_val = uv_plane[uv_idx] as f32 - 128.0;
            let v_val = uv_plane[uv_idx + 1] as f32 - 128.0;

            let c = (y_val - 16.0).max(0.0) * 1.164383;
            let r = (c + 1.596027 * v_val).clamp(0.0, 255.0) as u8;
            let g = (c - 0.391762 * u_val - 0.812968 * v_val).clamp(0.0, 255.0) as u8;
            let b = (c + 2.017232 * u_val).clamp(0.0, 255.0) as u8;

            let px = dst_row_start + x * 4;
            out_bgra[px] = b;
            out_bgra[px + 1] = g;
            out_bgra[px + 2] = r;
            out_bgra[px + 3] = 255;
        }
    }
}

/// Converts YUY2 packed image (Y0 U0 Y1 V0) to BGRA8.
pub fn yuy2_to_bgra(yuy2: &[u8], width: usize, height: usize, out_bgra: &mut [u8]) {
    let expected_len = width * height * 2;
    if yuy2.len() < expected_len || out_bgra.len() < width * height * 4 {
        return;
    }

    for (chunk, out_quad) in yuy2.chunks_exact(4).zip(out_bgra.chunks_exact_mut(8)) {
        let y0 = chunk[0] as f32;
        let u = chunk[1] as f32 - 128.0;
        let y1 = chunk[2] as f32;
        let v = chunk[3] as f32 - 128.0;

        let c0 = (y0 - 16.0).max(0.0) * 1.164383;
        let r0 = (c0 + 1.596027 * v).clamp(0.0, 255.0) as u8;
        let g0 = (c0 - 0.391762 * u - 0.812968 * v).clamp(0.0, 255.0) as u8;
        let b0 = (c0 + 2.017232 * u).clamp(0.0, 255.0) as u8;

        out_quad[0] = b0;
        out_quad[1] = g0;
        out_quad[2] = r0;
        out_quad[3] = 255;

        let c1 = (y1 - 16.0).max(0.0) * 1.164383;
        let r1 = (c1 + 1.596027 * v).clamp(0.0, 255.0) as u8;
        let g1 = (c1 - 0.391762 * u - 0.812968 * v).clamp(0.0, 255.0) as u8;
        let b1 = (c1 + 2.017232 * u).clamp(0.0, 255.0) as u8;

        out_quad[4] = b1;
        out_quad[5] = g1;
        out_quad[6] = r1;
        out_quad[7] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_nv12_to_bgra_conversion_dimensions_and_channels() {
        let width = 4usize;
        let height = 4usize;
        // 4x4 NV12: Y plane = 16 bytes, UV plane = 8 bytes (total 24 bytes)
        // Set Y=235 (nominal white), U=128 (neutral), V=128 (neutral)
        let mut nv12 = vec![235u8; 16];
        nv12.extend_from_slice(&[128u8; 8]);

        let mut bgra = vec![0u8; width * height * 4];
        nv12_to_bgra(&nv12, width, height, &mut bgra);

        // Expect near-white (255, 255, 255, 255) in BGRA
        for chunk in bgra.chunks_exact(4) {
            assert!(chunk[0] >= 240, "Blue should be bright: {}", chunk[0]);
            assert!(chunk[1] >= 240, "Green should be bright: {}", chunk[1]);
            assert!(chunk[2] >= 240, "Red should be bright: {}", chunk[2]);
            assert_eq!(chunk[3], 255, "Alpha must be 255");
        }
    }

    #[test]
    fn test_yuy2_to_bgra_conversion_dimensions_and_channels() {
        let width = 4usize;
        let height = 2usize;
        // 4x2 YUY2: width * height * 2 = 16 bytes
        // Y0=235, U=128, Y1=235, V=128 -> White pixels
        let yuy2 = vec![
            235, 128, 235, 128, 235, 128, 235, 128, 235, 128, 235, 128, 235, 128, 235, 128,
        ];
        let mut bgra = vec![0u8; width * height * 4];
        yuy2_to_bgra(&yuy2, width, height, &mut bgra);

        for chunk in bgra.chunks_exact(4) {
            assert!(chunk[0] >= 240, "Blue: {}", chunk[0]);
            assert!(chunk[1] >= 240, "Green: {}", chunk[1]);
            assert!(chunk[2] >= 240, "Red: {}", chunk[2]);
            assert_eq!(chunk[3], 255);
        }
    }
}
