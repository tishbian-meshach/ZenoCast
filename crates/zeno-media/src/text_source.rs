//! Formatted static and data-bound text source for broadcast overlays.

use crate::error::SourceError;
use crate::source::{Source, SourceKind, SourceProperties, VideoFrame};
use crate::texture_buffer::DoubleBufferedTexture;
use wgpu::{Device, Queue};
use zeno_core::SourceId;

/// Formatted text rendering source.
pub struct TextSource {
    id: SourceId,
    name: String,
    text: String,
    font_size: f32,
    color_rgba: [f32; 4],
    font_family: String,
    align: TextAlign,
    width: u32,
    height: u32,
    active: bool,
    dirty: bool,
    texture_buffer: DoubleBufferedTexture,
    raw_buffer: Vec<u8>,
}

impl TextSource {
    /// Creates a new text source with given string and styling.
    pub fn new(
        name: impl Into<String>,
        text: impl Into<String>,
        font_size: f32,
        color_rgba: [f32; 4],
        width: u32,
        height: u32,
    ) -> Self {
        Self {
            id: SourceId::new(),
            name: name.into(),
            text: text.into(),
            font_size: font_size.clamp(6.0, 400.0),
            color_rgba,
            font_family: DEFAULT_FONT.to_string(),
            align: TextAlign::Center,
            width: width.max(64),
            height: height.max(32),
            active: false,
            dirty: true,
            texture_buffer: DoubleBufferedTexture::new(),
            raw_buffer: Vec::new(),
        }
    }

    /// Set explicit source ID.
    pub fn with_id(mut self, id: SourceId) -> Self {
        self.id = id;
        self
    }

    /// Selects the typeface (see [`FONT_FAMILIES`]). Unknown names fall back to the default.
    pub fn with_font(mut self, family: impl Into<String>) -> Self {
        self.font_family = family.into();
        self.dirty = true;
        self
    }

    /// Sets horizontal alignment inside the source box.
    pub fn with_align(mut self, align: TextAlign) -> Self {
        self.align = align;
        self.dirty = true;
        self
    }

    /// Rasterises the current text and returns the straight-alpha RGBA pixels.
    pub fn rasterize_to_vec(&mut self) -> Vec<u8> {
        self.rasterize_text();
        std::mem::take(&mut self.raw_buffer)
    }

    /// Update text content.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.dirty = true;
    }

    /// Current text content.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Rasterises the text with anti-aliased glyphs, shrinking it to fit the box if needed.
    fn rasterize_text(&mut self) {
        let style = text_style(&self.font_family, self.font_size, self.color_rgba, self.align);
        self.raw_buffer =
            zeno_engine::render::fonts::rasterize_in_box(&self.text, &style, self.width, self.height)
                .rgba;
    }
}

fn text_style(
    family: &str,
    font_size: f32,
    color: [f32; 4],
    align: TextAlign,
) -> zeno_engine::render::fonts::TextStyle<'_> {
    use zeno_engine::render::fonts::{Align, TextStyle};
    TextStyle {
        family,
        weight: 400,
        size_px: font_size.clamp(6.0, 400.0),
        color,
        align: match align {
            TextAlign::Left => Align::Left,
            TextAlign::Center => Align::Center,
            TextAlign::Right => Align::Right,
        },
        ..TextStyle::default()
    }
}

/// Caret geometry of a text source's bitmap (same layout as it renders), for in-place
/// editing. Coordinates are bitmap pixels of a `width`×`height` source.
pub fn text_caret_map(
    text: &str,
    family: &str,
    font_size: f32,
    align: TextAlign,
    width: u32,
    height: u32,
) -> zeno_engine::render::fonts::CaretMap {
    let style = text_style(family, font_size, [1.0; 4], align);
    zeno_engine::render::fonts::caret_map_in_box(text, &style, width.max(64), height.max(32))
}

/// Horizontal text alignment inside a text source's box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

impl TextAlign {
    /// Parses `"left" | "center" | "right"` (case-insensitive), defaulting to centre.
    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Center,
        }
    }
}

pub use zeno_engine::render::fonts::{DEFAULT_FONT, FONT_FAMILIES};

impl Source for TextSource {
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
        SourceKind::Text
    }

    fn is_active(&self) -> bool {
        self.active
    }

    fn is_healthy(&self) -> bool {
        self.active && !self.text.is_empty()
    }

    fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn properties(&self) -> SourceProperties {
        SourceProperties::Text {
            text: self.text.clone(),
            font_family: self.font_family.clone(),
            font_size: self.font_size,
            color: self.color_rgba,
        }
    }

    fn update_properties(
        &mut self,
        properties: &SourceProperties,
        device: &Device,
        queue: &Queue,
    ) -> Result<(), SourceError> {
        if let SourceProperties::Text {
            text,
            font_family,
            font_size,
            color,
        } = properties
        {
            self.font_family = font_family.clone();
            self.text = text.clone();
            self.font_size = *font_size;
            self.color_rgba = *color;
            self.dirty = true;
            self.rasterize_text();
            self.texture_buffer.upload(
                device,
                queue,
                self.width,
                self.height,
                &self.raw_buffer,
                0.0,
            );
            self.dirty = false;
            Ok(())
        } else {
            Err(SourceError::InvalidProperties(
                "Expected Text properties".to_string(),
            ))
        }
    }

    fn start(&mut self, device: &Device, queue: &Queue) -> Result<(), SourceError> {
        self.active = true;
        self.dirty = true;
        self.rasterize_text();
        self.texture_buffer.upload(
            device,
            queue,
            self.width,
            self.height,
            &self.raw_buffer,
            0.0,
        );
        self.dirty = false;
        Ok(())
    }

    fn stop(&mut self) {
        self.active = false;
    }

    fn get_frame(&mut self) -> Option<&VideoFrame> {
        self.texture_buffer.current_frame()
    }

    fn update(&mut self, device: &Device, queue: &Queue, current_time: f64) {
        if !self.active {
            return;
        }

        if self.dirty {
            self.rasterize_text();
            self.texture_buffer.upload(
                device,
                queue,
                self.width,
                self.height,
                &self.raw_buffer,
                current_time,
            );
            self.dirty = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coverage(src: &TextSource) -> (usize, usize, usize) {
        let w = src.width as usize;
        let (mut count, mut min_x, mut max_x) = (0, usize::MAX, 0);
        for (i, px) in src.raw_buffer.chunks_exact(4).enumerate() {
            if px[3] > 0 {
                count += 1;
                min_x = min_x.min(i % w);
                max_x = max_x.max(i % w);
            }
        }
        (count, min_x, max_x)
    }

    #[test]
    fn renders_antialiased_glyphs() {
        let mut t = TextSource::new("t", "Zenocast", 48.0, [1.0; 4], 400, 100);
        t.rasterize_text();
        let (count, _, _) = coverage(&t);
        assert!(count > 500, "expected glyph pixels, got {count}");
        // Anti-aliasing produces partial coverage values.
        assert!(t.raw_buffer.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
    }

    #[test]
    fn shrinks_long_text_to_fit_and_aligns() {
        let long = "A very long headline that would never fit in this box";
        let mut t = TextSource::new("t", long, 120.0, [1.0; 4], 300, 80);
        t.rasterize_text();
        let (_, min_x, max_x) = coverage(&t);
        assert!(min_x > 0 && max_x < 299, "text must stay inside the box");

        let mut left =
            TextSource::new("t", "Hi", 40.0, [1.0; 4], 400, 80).with_align(TextAlign::Left);
        left.rasterize_text();
        let (_, lx, _) = coverage(&left);
        assert!(
            lx < 40,
            "left-aligned text starts near the left edge ({lx})"
        );
    }
}
