use crate::model::TextContent;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use wgpu::{
    Device, Extent3d, Origin3d, Queue, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture,
    TextureAspect, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages,
};

/// Cached GPU texture representation of rasterized vector or text content.
pub struct CachedRasterTexture {
    /// GPU texture.
    pub texture: Texture,
    /// Width of the rasterized surface in pixels.
    pub width: u32,
    /// Height of the rasterized surface in pixels.
    pub height: u32,
}

/// Cache of pre-rasterized text and vector assets keyed by content hash.
pub struct RasterCache {
    cache: HashMap<u64, CachedRasterTexture>,
    /// Frame each entry was last used in, for eviction.
    seen: HashMap<u64, u64>,
    frame: u64,
}

impl Default for RasterCache {
    fn default() -> Self {
        Self::new()
    }
}

impl RasterCache {
    /// Create a new empty raster cache.
    pub fn new() -> Self {
        Self {
            cache: HashMap::new(),
            seen: HashMap::new(),
            frame: 0,
        }
    }

    /// Compute 64-bit content hash for text content.
    pub fn hash_text(content: &TextContent) -> u64 {
        let mut hasher = DefaultHasher::new();
        content.text.fallback_value().hash(&mut hasher);
        content.font_family.hash(&mut hasher);
        (content.font_size.fallback_value().to_bits()).hash(&mut hasher);
        content.font_weight.hash(&mut hasher);
        content.color.fallback_value().to_hex().hash(&mut hasher);
        content.alignment.hash(&mut hasher);
        content
            .letter_spacing
            .fallback_value()
            .to_bits()
            .hash(&mut hasher);
        content
            .line_height_multiplier
            .fallback_value()
            .to_bits()
            .hash(&mut hasher);
        content.word_wrap.hash(&mut hasher);
        content.max_width.map(f32::to_bits).hash(&mut hasher);
        hasher.finish()
    }

    /// Ends a frame: drops text not drawn for a few seconds (typing or animated text would
    /// otherwise keep one texture per state forever).
    pub fn end_frame(&mut self) {
        self.frame += 1;
        let oldest = self.frame.saturating_sub(240);
        self.seen.retain(|_, f| *f >= oldest);
        let seen = &self.seen;
        self.cache.retain(|k, _| seen.contains_key(k));
    }

    /// Retrieve previously cached rasterized texture by its content hash.
    pub fn get_by_hash(&self, key: u64) -> Option<&CachedRasterTexture> {
        self.cache.get(&key)
    }

    /// Retrieve or rasterize text content into a GPU texture.
    pub fn get_or_rasterize_text(
        &mut self,
        device: &Device,
        queue: &Queue,
        content: &TextContent,
    ) -> &CachedRasterTexture {
        let key = Self::hash_text(content);
        self.seen.insert(key, self.frame);
        self.cache
            .entry(key)
            .or_insert_with(|| rasterize_text_to_texture(device, queue, content))
    }
}

/// Text style for a text layer (its static/fallback values).
pub fn style_for(content: &TextContent) -> crate::render::fonts::TextStyle<'_> {
    let c = *content.color.fallback_value();
    crate::render::fonts::TextStyle {
        family: &content.font_family,
        weight: content.font_weight,
        size_px: *content.font_size.fallback_value(),
        color: [c.r, c.g, c.b, c.a],
        align: match content.alignment {
            crate::model::TextAlignment::Left => crate::render::fonts::Align::Left,
            crate::model::TextAlignment::Center => crate::render::fonts::Align::Center,
            crate::model::TextAlignment::Right => crate::render::fonts::Align::Right,
        },
        letter_spacing: *content.letter_spacing.fallback_value(),
        line_height: *content.line_height_multiplier.fallback_value(),
        max_width: if content.word_wrap {
            content.max_width
        } else {
            None
        },
    }
}

/// On-canvas size of a text layer before transform scaling.
pub fn measure_text(content: &TextContent) -> (f32, f32) {
    crate::render::fonts::measure_block(content.text.fallback_value(), &style_for(content))
}

/// Rasterizes formatted text into an anti-aliased RGBA8 GPU texture.
fn rasterize_text_to_texture(
    device: &Device,
    queue: &Queue,
    content: &TextContent,
) -> CachedRasterTexture {
    let style = style_for(content);
    let bitmap = crate::render::fonts::rasterize_block(content.text.fallback_value(), &style);
    let (width, height, pixels) = (bitmap.width, bitmap.height, bitmap.rgba);

    let texture = device.create_texture(&TextureDescriptor {
        label: Some("RasterizedTextTexture"),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8UnormSrgb,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });

    queue.write_texture(
        TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: Origin3d::ZERO,
            aspect: TextureAspect::All,
        },
        &pixels,
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * width),
            rows_per_image: Some(height),
        },
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );

    CachedRasterTexture {
        texture,
        width,
        height,
    }
}
