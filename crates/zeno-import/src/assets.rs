//! Pixels and ids shared by the importers.

use std::io::Cursor;

use uuid::Uuid;
use zeno_core::{AssetId, LayerId, Vec3};
use zeno_engine::{AssetKind, AssetRef, TextAlignment, TextContent};

/// An image an importer produced (a Photoshop layer, an After Effects footage file), ready to be
/// stored with the composition: `bytes` is an encoded image file (PNG, JPEG, ...).
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedAsset {
    pub id: AssetId,
    /// Path inside the `.arx` (`assets/<name>`).
    pub path: String,
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl ImportedAsset {
    /// The composition's reference to this asset.
    pub fn asset_ref(&self) -> AssetRef {
        AssetRef {
            id: self.id,
            path: self.path.clone(),
            kind: AssetKind::Image,
            size_bytes: self.bytes.len() as u64,
            sha256: format!("{:032x}", fnv128(&self.bytes)),
        }
    }

    /// Encodes straight-alpha RGBA8 pixels as PNG.
    pub(crate) fn from_rgba(key: &str, name: &str, width: u32, height: u32, rgba: &[u8]) -> Option<Self> {
        use image::ImageEncoder;
        use image::codecs::png::{CompressionType, FilterType, PngEncoder};
        if width == 0 || height == 0 || rgba.len() != width as usize * height as usize * 4 {
            return None;
        }
        let mut bytes = Vec::new();
        PngEncoder::new_with_quality(Cursor::new(&mut bytes), CompressionType::Fast, FilterType::Adaptive)
            .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
            .ok()?;
        Some(Self { id: AssetId(stable_uuid(key)), path: format!("assets/{}.png", file_stem(name, key)), bytes, width, height })
    }

    /// Keeps an image file as it is when it decodes (PNG, JPEG, GIF, WebP).
    pub(crate) fn from_file(key: &str, file_name: &str, bytes: Vec<u8>) -> Option<Self> {
        let (width, height) = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
        let ext = file_name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_else(|| "png".into());
        let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
        Some(Self { id: AssetId(stable_uuid(key)), path: format!("assets/{}.{ext}", file_stem(stem, key)), bytes, width, height })
    }
}

/// A file name made of safe characters, unique per key.
fn file_stem(name: &str, key: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(48)
        .collect();
    format!("{}-{:08x}", if clean.is_empty() { "layer" } else { &clean }, fnv128(key.as_bytes()) as u32)
}

fn fnv128(bytes: &[u8]) -> u128 {
    const PRIME: u128 = 0x0000000001000000000000000000013B;
    let mut h: u128 = 0x6c62272e07bb014262b821756295c58d;
    for b in bytes {
        h ^= u128::from(*b);
        h = h.wrapping_mul(PRIME);
    }
    h
}

/// A UUID derived from `key`, so a file imported again gets the same ids (live-linked sources
/// keep the selection and the operator's edits across a reload).
pub fn stable_uuid(key: &str) -> Uuid {
    uuid::Builder::from_custom_bytes(fnv128(key.as_bytes()).to_be_bytes()).into_uuid()
}

pub(crate) fn stable_layer_id(key: &str) -> LayerId {
    LayerId(stable_uuid(key))
}

/// Offset from the top-left of our padded text block to the point After Effects and Photoshop
/// call the text origin: the first line's baseline at the justification point.
pub(crate) fn text_origin(tc: &TextContent) -> Vec3 {
    let style = zeno_engine::render::text_raster::style_for(tc);
    let map = zeno_engine::render::fonts::caret_map_block(tc.text.fallback_value(), &style);
    let Some(line) = map.lines.first() else { return Vec3::ZERO };
    let (x0, x1) = (line.xs[0], line.xs[line.xs.len() - 1]);
    let ox = match tc.alignment {
        TextAlignment::Center => (x0 + x1) / 2.0,
        TextAlignment::Right => x1,
        _ => x0,
    };
    Vec3::new(ox, line.top + line.height * 0.78, 0.0)
}

/// Bundled face closest to a PostScript font name.
pub(crate) fn family_for(ps: Option<&str>) -> String {
    let n = ps.unwrap_or("").to_ascii_lowercase();
    if n.contains("black") || n.contains("heavy") {
        "Inter Display Black"
    } else if n.contains("bold") {
        "Inter Display Bold"
    } else if n.contains("semibold") || n.contains("demi") {
        "Inter SemiBold"
    } else if n.contains("medium") {
        "Inter Medium"
    } else {
        "Inter"
    }
    .to_string()
}
