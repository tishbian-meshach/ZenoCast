//! Formatted static and data-bound text source for broadcast overlays.

use crate::error::SourceError;
use crate::source::{Source, SourceKind, SourceProperties, VideoFrame};
use crate::texture_buffer::DoubleBufferedTexture;
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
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
        let (w, h) = (self.width as usize, self.height as usize);
        self.raw_buffer.clear();
        self.raw_buffer.resize(w * h * 4, 0);
        if self.text.trim().is_empty() {
            return;
        }

        let font = font_for(&self.font_family);
        let lines: Vec<&str> = self.text.lines().collect();
        let measure = |px: f32| -> (Vec<f32>, f32, f32) {
            let sf = font.as_scaled(PxScale::from(px));
            let widths = lines.iter().map(|l| line_width(&sf, l)).collect();
            let line_h = sf.height() + sf.line_gap();
            (widths, line_h, sf.ascent())
        };

        let margin = (self.font_size * 0.15).clamp(2.0, 24.0);
        let avail_w = (w as f32 - 2.0 * margin).max(1.0);
        let avail_h = (h as f32 - 2.0 * margin).max(1.0);
        let mut px = self.font_size;
        let (widths, line_h, _) = measure(px);
        let widest = widths.iter().copied().fold(0.0_f32, f32::max);
        let total_h = line_h * lines.len() as f32;
        let fit = (avail_w / widest.max(1.0))
            .min(avail_h / total_h.max(1.0))
            .min(1.0);
        if fit < 1.0 {
            px *= fit;
        }
        let (widths, line_h, ascent) = measure(px);
        let sf = font.as_scaled(PxScale::from(px));
        let total_h = line_h * lines.len() as f32;

        let color = [
            (self.color_rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.color_rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.color_rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        ];
        let alpha = self.color_rgba[3].clamp(0.0, 1.0);

        let mut baseline = (h as f32 - total_h) / 2.0 + ascent;
        for (line, lw) in lines.iter().zip(widths) {
            let mut x = match self.align {
                TextAlign::Left => margin,
                TextAlign::Center => (w as f32 - lw) / 2.0,
                TextAlign::Right => w as f32 - margin - lw,
            };
            let mut prev: Option<ab_glyph::GlyphId> = None;
            for ch in line.chars() {
                let gid = sf.glyph_id(ch);
                if let Some(p) = prev {
                    x += sf.kern(p, gid);
                }
                let glyph = gid.with_scale_and_position(px, ab_glyph::point(x, baseline));
                x += sf.h_advance(gid);
                prev = Some(gid);
                let Some(outlined) = font.outline_glyph(glyph) else {
                    continue;
                };
                let bounds = outlined.px_bounds();
                let buf = &mut self.raw_buffer;
                outlined.draw(|gx, gy, cov| {
                    let px_x = bounds.min.x as i32 + gx as i32;
                    let px_y = bounds.min.y as i32 + gy as i32;
                    if px_x < 0 || px_y < 0 || px_x as usize >= w || px_y as usize >= h {
                        return;
                    }
                    let o = (px_y as usize * w + px_x as usize) * 4;
                    let a = (cov.clamp(0.0, 1.0) * alpha * 255.0).round() as u8;
                    if a > buf[o + 3] {
                        buf[o] = color[0];
                        buf[o + 1] = color[1];
                        buf[o + 2] = color[2];
                        buf[o + 3] = a;
                    }
                });
            }
            baseline += line_h;
        }
    }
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

/// Typeface used when none (or an unknown one) is requested.
pub const DEFAULT_FONT: &str = "Inter Display Bold";

/// Bundled typefaces available to text sources (SIL Open Font License, see assets/fonts).
pub const FONT_FAMILIES: &[&str] = &[
    "Inter",
    "Inter Medium",
    "Inter SemiBold",
    "Inter Display Bold",
    "Inter Display Black",
];

fn font_for(family: &str) -> FontRef<'static> {
    let bytes: &'static [u8] = match family {
        "Inter" => include_bytes!("../../../assets/fonts/Inter-Regular.ttf"),
        "Inter Medium" => include_bytes!("../../../assets/fonts/Inter-Medium.ttf"),
        "Inter SemiBold" => include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf"),
        "Inter Display Black" => include_bytes!("../../../assets/fonts/InterDisplay-Black.ttf"),
        _ => include_bytes!("../../../assets/fonts/InterDisplay-Bold.ttf"),
    };
    FontRef::try_from_slice(bytes).expect("bundled font is valid")
}

fn line_width<F: Font, SF: ScaleFont<F>>(sf: &SF, line: &str) -> f32 {
    let mut width = 0.0;
    let mut prev = None;
    for ch in line.chars() {
        let gid = sf.glyph_id(ch);
        if let Some(p) = prev {
            width += sf.kern(p, gid);
        }
        width += sf.h_advance(gid);
        prev = Some(gid);
    }
    width
}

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
