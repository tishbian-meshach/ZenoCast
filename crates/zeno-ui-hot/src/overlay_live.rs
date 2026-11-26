//! Puts the Overlay Editor's composition on air.
//!
//! Every "Motion Graphics" (ArxOverlay) source shows the composition being edited in the
//! Overlay Editor, rendered on the GPU each frame at the editor's playhead. Moving a layer,
//! changing text or scrubbing the timeline in the editor changes the program output
//! immediately: there is no export step.

use std::sync::Arc;

use zeno_engine::ZenoRenderer;

use crate::app::{string_to_source_id, ZenocastApp};
use crate::project::SourceKind;

/// GPU resources for rendering the overlay composition.
#[derive(Default)]
pub struct OverlayLive {
    renderer: Option<ZenoRenderer>,
    target: Option<(wgpu::Texture, Arc<wgpu::TextureView>, u32, u32)>,
    /// The render registered with egui, for the Overlay Editor canvas.
    pub texture_id: Option<egui::TextureId>,
}

impl ZenocastApp {
    /// Advances the overlay editor's playhead while playing.
    pub fn tick_overlay_clock(&mut self, dt: f64) {
        let clock = &mut self.overlay_editor.clock;
        if clock.is_playing() {
            let t = clock.time();
            clock.set_time(t + dt);
        }
    }

    /// Renders the overlay composition and returns the source ids that should display it.
    pub fn render_overlay_sources(&mut self) -> Vec<(zeno_core::SourceId, Arc<wgpu::TextureView>)> {
        let ids: Vec<String> = self
            .project
            .scenes
            .iter()
            .flat_map(|s| &s.sources)
            .filter(|d| d.kind == SourceKind::ArxOverlay)
            .map(|d| d.underlying_source_id().to_string())
            .collect();
        let editing = self.app_mode == crate::app::AppMode::EditOverlay;
        if ids.is_empty() && !editing {
            return Vec::new();
        }
        let (Some(device), Some(queue)) = (self.wgpu_device.clone(), self.wgpu_queue.clone())
        else {
            return Vec::new();
        };
        let comp = &self.overlay_editor.composition;
        let (w, h) = (comp.width.max(2), comp.height.max(2));

        let live = &mut self.overlay_live;
        let renderer = live.renderer.get_or_insert_with(|| {
            ZenoRenderer::new(&device, &queue, wgpu::TextureFormat::Rgba8UnormSrgb)
        });
        if live.target.as_ref().map(|t| (t.2, t.3)) != Some((w, h)) {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("OverlayLiveTarget"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = Arc::new(texture.create_view(&wgpu::TextureViewDescriptor::default()));
            if let Some(rs) = &self.render_state {
                let mut renderer = rs.renderer.write();
                if let Some(old) = live.texture_id.take() {
                    renderer.free_texture(&old);
                }
                live.texture_id = Some(renderer.register_native_texture(
                    &device,
                    &view,
                    wgpu::FilterMode::Linear,
                ));
            }
            live.target = Some((texture, view, w, h));
        }
        let Some((_, view, _, _)) = live.target.as_ref() else {
            return Vec::new();
        };
        renderer.render_composition(
            &device,
            &queue,
            comp,
            self.overlay_editor.clock.time(),
            view,
            w,
            h,
        );
        ids.into_iter()
            .map(|id| (string_to_source_id(&id), view.clone()))
            .collect()
    }
}
