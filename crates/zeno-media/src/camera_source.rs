//! Windows Media Foundation camera and capture card input source.

use crate::error::SourceError;
use crate::source::{Source, SourceKind, VideoFrame};
use crate::texture_buffer::DoubleBufferedTexture;
use wgpu::{Device, Queue};
use zeno_core::SourceId;
use zeno_platform::{enumerate_camera_devices, CameraDeviceInfo, CameraFormat, MfCameraSession};

/// Device id used when no camera is available.
const NO_CAMERA_ID: &str = "zeno-no-camera";
/// How long a camera may take to deliver its first frame before "No signal" is shown.
const SIGNAL_GRACE_SECONDS: f64 = 2.0;

/// Live webcam or capture card video source.
pub struct CameraCaptureSource {
    id: SourceId,
    name: String,
    device_id: String,
    format: CameraFormat,
    active: bool,
    healthy: bool,
    offline_rendered: bool,
    last_frame_time: f64,
    last_frame_seq: u64,
    started_at: Option<f64>,
    texture_buffer: DoubleBufferedTexture,
    mf_session: Option<MfCameraSession>,
}

impl CameraCaptureSource {
    /// Create a new camera capture source.
    pub fn new(device_info: &CameraDeviceInfo, format: Option<CameraFormat>) -> Self {
        let fmt = format.unwrap_or_else(|| {
            device_info
                .formats
                .first()
                .cloned()
                .unwrap_or(CameraFormat {
                    width: 1920,
                    height: 1080,
                    frame_rate: 60.0,
                    format_name: "NV12".to_string(),
                })
        });

        Self {
            id: SourceId::new(),
            name: device_info.name.clone(),
            device_id: device_info.id.clone(),
            format: fmt,
            active: false,
            healthy: true,
            offline_rendered: false,
            last_frame_time: -1.0,
            last_frame_seq: 0,
            started_at: None,
            texture_buffer: DoubleBufferedTexture::with_format(wgpu::TextureFormat::Bgra8UnormSrgb),
            mf_session: None,
        }
    }

    /// Set explicit source ID.
    pub fn with_id(mut self, id: SourceId) -> Self {
        self.id = id;
        self
    }

    /// Finds camera by name or ID, or falls back to the first camera (or none).
    pub fn from_name_or_id(name_or_id: &str) -> Self {
        let cameras = enumerate_camera_devices();
        if let Some(cam) = cameras
            .into_iter()
            .find(|c| c.name == name_or_id || c.id == name_or_id)
        {
            Self::new(&cam, None)
        } else {
            Self::default_or_fallback()
        }
    }

    /// Selects the first available camera, or a "no camera" placeholder source.
    pub fn default_or_fallback() -> Self {
        let cameras = enumerate_camera_devices();
        if let Some(cam) = cameras.into_iter().next() {
            Self::new(&cam, None)
        } else {
            // No camera connected: the source shows a "no camera" slate until one is chosen.
            Self {
                id: SourceId::new(),
                name: "No camera".to_string(),
                device_id: NO_CAMERA_ID.to_string(),
                format: CameraFormat {
                    width: 1920,
                    height: 1080,
                    frame_rate: 60.0,
                    format_name: "RGBA".to_string(),
                },
                active: false,
                healthy: true,
                offline_rendered: false,
                last_frame_time: -1.0,
                last_frame_seq: 0,
                started_at: None,
                texture_buffer: DoubleBufferedTexture::with_format(
                    wgpu::TextureFormat::Bgra8UnormSrgb,
                ),
                mf_session: None,
            }
        }
    }

    /// Sets whether the camera device is healthy/connected.
    pub fn set_healthy(&mut self, healthy: bool) {
        if self.healthy != healthy {
            self.healthy = healthy;
            self.offline_rendered = false;
        }
    }

    /// Returns the active format configuration.
    pub fn format(&self) -> &CameraFormat {
        &self.format
    }

    /// Returns the camera device identifier.
    pub fn device_id(&self) -> &str {
        &self.device_id
    }
}

impl Source for CameraCaptureSource {
    fn id(&self) -> SourceId {
        self.id
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn set_name(&mut self, name: String) {
        self.name = name;
    }

    fn kind(&self) -> SourceKind {
        SourceKind::CameraCapture
    }

    fn is_active(&self) -> bool {
        self.active
    }

    fn is_healthy(&self) -> bool {
        self.active && self.healthy
    }

    fn dimensions(&self) -> (u32, u32) {
        (self.format.width, self.format.height)
    }

    fn properties(&self) -> crate::source::SourceProperties {
        crate::source::SourceProperties::Camera {
            device_name: if self.device_id.is_empty() {
                self.name.clone()
            } else {
                self.device_id.clone()
            },
            format_index: 0,
            resolution: (self.format.width, self.format.height),
        }
    }

    fn update_properties(
        &mut self,
        properties: &crate::source::SourceProperties,
        device: &Device,
        queue: &Queue,
    ) -> Result<(), SourceError> {
        if let crate::source::SourceProperties::Camera {
            device_name,
            resolution,
            ..
        } = properties
        {
            let id_changed = &self.device_id != device_name && &self.name != device_name;
            self.format.width = resolution.0;
            self.format.height = resolution.1;

            if id_changed || self.mf_session.is_none() {
                let cameras = enumerate_camera_devices();
                if let Some(cam) = cameras
                    .into_iter()
                    .find(|c| &c.name == device_name || &c.id == device_name)
                {
                    self.device_id = cam.id;
                    self.name = cam.name;
                } else {
                    self.device_id = device_name.clone();
                }
                if self.active {
                    let _ = self.start(device, queue);
                }
            }
            Ok(())
        } else {
            Err(SourceError::InvalidProperties(
                "Expected Camera properties".to_string(),
            ))
        }
    }

    fn start(&mut self, _device: &Device, _queue: &Queue) -> Result<(), SourceError> {
        self.active = true;
        self.last_frame_time = -1.0;
        self.last_frame_seq = 0;
        self.started_at = None;
        self.offline_rendered = false;

        // Initialize hardware Media Foundation camera session if targeting a hardware camera
        if self.device_id != NO_CAMERA_ID && !self.device_id.is_empty() {
            match MfCameraSession::new(
                &self.device_id,
                self.format.width,
                self.format.height,
                &self.format.format_name,
            ) {
                Ok(session) => {
                    self.mf_session = Some(session);
                    self.healthy = true;
                    tracing::info!(
                        "[CameraCaptureSource] Started MfCameraSession for device '{}'",
                        self.name
                    );
                }
                Err(e) => {
                    tracing::warn!(
                        "[CameraCaptureSource] MfCameraSession initialization failed for '{}': {}",
                        self.name,
                        e
                    );
                    self.mf_session = None;
                }
            }
        } else {
            self.mf_session = None;
        }

        Ok(())
    }

    fn stop(&mut self) {
        self.active = false;
        if let Some(mut session) = self.mf_session.take() {
            session.stop();
        }
    }

    fn get_frame(&mut self) -> Option<&VideoFrame> {
        self.texture_buffer.current_frame()
    }

    fn update(&mut self, device: &Device, queue: &Queue, current_time: f64) {
        if !self.active {
            return;
        }
        let started = *self.started_at.get_or_insert(current_time);

        let Some(session) = self.mf_session.as_ref() else {
            let detail = if zeno_platform::NATIVE_CAPTURE {
                "Connect a camera, then pick it in the source properties"
            } else {
                "Camera capture is available on Windows"
            };
            self.show_slate(device, queue, "No camera", detail, current_time);
            return;
        };

        if session.is_permission_denied() {
            self.show_slate(
                device,
                queue,
                "Camera access blocked",
                "Allow camera access in Windows Settings > Privacy > Camera",
                current_time,
            );
            return;
        }

        if let Some(frame) = session.get_latest_frame() {
            if frame.sequence != self.last_frame_seq && frame.width > 0 && frame.height > 0 {
                self.last_frame_seq = frame.sequence;
                self.healthy = true;
                self.offline_rendered = false;
                self.texture_buffer.upload(
                    device,
                    queue,
                    frame.width,
                    frame.height,
                    &frame.rgba,
                    current_time,
                );
                self.last_frame_time = current_time;
            }
            return;
        }

        if current_time - started > SIGNAL_GRACE_SECONDS {
            let detail = session
                .error_message()
                .unwrap_or_else(|| format!("{} is not sending video", self.name));
            self.show_slate(device, queue, "No signal", &detail, current_time);
        }
    }
}

impl CameraCaptureSource {
    /// Uploads an explanatory slate once (until real frames arrive again).
    fn show_slate(&mut self, device: &Device, queue: &Queue, title: &str, detail: &str, t: f64) {
        self.healthy = false;
        if self.offline_rendered {
            return;
        }
        let (w, h) = (self.format.width.max(320), self.format.height.max(180));
        let slate = crate::slate::render_slate(w, h, title, detail, true);
        self.texture_buffer.upload(device, queue, w, h, &slate, t);
        self.offline_rendered = true;
    }
}

