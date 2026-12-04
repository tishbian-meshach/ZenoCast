//! Bridges the remote-control API to the studio: runs the server, executes queued commands
//! through the normal UI code paths, and publishes the real studio state back.

use zeno_control::{ControlCommand, ControlServer, ControlState};

use crate::app::ZenocastApp;

impl ZenocastApp {
    /// (Re)starts the control server according to the current preferences.
    pub fn restart_control_server(&mut self) {
        if let Some(mut server) = self.control_server.take() {
            server.stop();
        }
        if !self.prefs.remote_api_enabled {
            return;
        }
        let licensed = match self.license_client.get_state(zeno_license::now_secs()) {
            zeno_license::LicenseState::Valid { certificate }
            | zeno_license::LicenseState::GracePeriod { certificate, .. } => {
                certificate.has_feature(zeno_license::features::FEATURE_CONTROL_API)
            }
            zeno_license::LicenseState::Restricted { .. } => false,
        };
        if !licensed {
            tracing::info!("Remote control API needs an active license with the Control API");
            return;
        }
        let state = ControlState {
            store: self.data_store.clone(),
            ..(*self.control_state).clone()
        }
        .with_auth_token(self.prefs.remote_api_token.clone());
        let addr = format!("127.0.0.1:{}", self.prefs.remote_api_port);
        match ControlServer::bind(&addr, state) {
            Ok(server) => self.control_server = Some(server),
            Err(e) => {
                tracing::warn!("Remote control API unavailable on {}: {}", addr, e);
                self.toasts.warn(
                    "Remote control API is off",
                    Some(format!(
                        "Port {} is unavailable: {}",
                        self.prefs.remote_api_port, e
                    )),
                );
            }
        }
    }

    /// Executes queued API commands and publishes the studio state. Called once per frame.
    pub fn tick_remote(&mut self) {
        for cmd in self.control_state.drain_commands() {
            match cmd {
                ControlCommand::SwitchScene(name) => {
                    let id = self
                        .project
                        .scenes
                        .iter()
                        .find(|s| s.name == name)
                        .map(|s| s.id.clone());
                    if let Some(id) = id {
                        self.take_scene_live(&id);
                    }
                }
                ControlCommand::Cut => self.execute_cut(),
                ControlCommand::Auto => self.execute_auto(),
                ControlCommand::StartStream if !self.is_streaming => self.toggle_streaming(),
                ControlCommand::StopStream if self.is_streaming => self.toggle_streaming(),
                ControlCommand::StartRecord if !self.is_recording => self.toggle_recording(),
                ControlCommand::StopRecord if self.is_recording => self.toggle_recording(),
                ControlCommand::OverlayTrigger { overlay_id, action } => {
                    // There is one overlay (the Overlay Editor composition); the id is kept
                    // in live data so scripts can tell their own triggers apart.
                    tracing::info!("Overlay trigger '{}' → {}", overlay_id, action);
                    match action.as_str() {
                        "play_in" | "in" | "show" => self.overlay_play_in(),
                        "play_out" | "out" | "hide" => self.overlay_play_out(),
                        "toggle" => match self.overlay_phase() {
                            Some(zeno_core::LifecyclePhase::In)
                            | Some(zeno_core::LifecyclePhase::Loop) => self.overlay_play_out(),
                            _ => self.overlay_play_in(),
                        },
                        other => tracing::warn!("Unknown overlay action '{}'", other),
                    }
                    self.data_store
                        .set(format!("overlays.{overlay_id}.last_action"), action);
                }
                _ => {}
            }
        }

        let program = self
            .project
            .active_scene_id
            .as_ref()
            .and_then(|id| self.project.scenes.iter().find(|s| &s.id == id))
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let scenes = self.project.scenes.iter().map(|s| s.name.clone()).collect();
        self.control_state
            .publish(&program, scenes, self.is_streaming, self.is_recording);
    }

    /// Puts a scene on program: with the active transition in Studio Mode, directly otherwise.
    pub fn take_scene_live(&mut self, scene_id: &str) {
        if self.project.active_scene_id.as_deref() == Some(scene_id) {
            return;
        }
        if self.studio_mode {
            self.project.preview_scene_id = Some(scene_id.to_string());
            self.selected_scene_id = Some(scene_id.to_string());
            if let Some(ref mut comp) = *self.compositor.write() {
                comp.set_preview(crate::app::string_to_scene_id(scene_id));
            }
            self.execute_auto();
        } else {
            self.switch_to_scene_direct(scene_id);
        }
    }

    /// Changes the program canvas size / frame rate, rescaling every source to keep the layout.
    pub fn apply_canvas_settings(&mut self, width: u32, height: u32, fps: f32) {
        if self.is_streaming || self.is_recording {
            self.toasts
                .warn("Stop all outputs before changing the canvas", None);
            return;
        }
        let v = &mut self.project.settings.video;
        let (sx, sy) = (
            width as f32 / v.output_width.max(1) as f32,
            height as f32 / v.output_height.max(1) as f32,
        );
        v.base_width = width;
        v.base_height = height;
        v.output_width = width;
        v.output_height = height;
        v.fps = fps;
        for def in self
            .project
            .scenes
            .iter_mut()
            .flat_map(|s| s.sources.iter_mut())
        {
            def.x *= sx;
            def.y *= sy;
            def.width *= sx;
            def.height *= sy;
        }
        self.project.preview_working_sources = None;
        self.recreate_compositor();
        self.toasts
            .success(format!("Canvas set to {width}×{height} @ {fps} fps"), None);
    }

    /// Rebuilds the compositor at the configured canvas size and re-registers the monitors.
    pub fn recreate_compositor(&mut self) {
        let (Some(rs), Some(dev), Some(q)) = (
            self.render_state.clone(),
            self.wgpu_device.clone(),
            self.wgpu_queue.clone(),
        ) else {
            self.rebuild_live_graph();
            return;
        };
        let v = &self.project.settings.video;
        let mut comp = zeno_compositor::SceneCompositor::new(
            dev.clone(),
            q,
            v.output_width,
            v.output_height,
            v.fps,
        );
        comp.set_mode(if self.studio_mode {
            zeno_compositor::StudioMode::Studio
        } else {
            zeno_compositor::StudioMode::Direct
        });
        {
            let mut renderer = rs.renderer.write();
            for id in [
                self.preview_texture_id.take(),
                self.program_texture_id.take(),
            ]
            .into_iter()
            .flatten()
            {
                renderer.free_texture(&id);
            }
            self.preview_texture_id = Some(renderer.register_native_texture(
                &dev,
                comp.preview_view(),
                wgpu::FilterMode::Linear,
            ));
            self.program_texture_id = Some(renderer.register_native_texture(
                &dev,
                comp.program_view(),
                wgpu::FilterMode::Linear,
            ));
        }
        *self.compositor.write() = Some(comp);
        self.rebuild_live_graph();
    }
}
