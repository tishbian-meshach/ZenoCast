//! Adobe Photoshop (`.psd` / `.psb`) import, on craft-psd (MIT OR Apache-2.0, vendored).
//!
//! Every pixel layer becomes an image layer with its real pixels (the user mask applied), groups
//! become parents (their opacity and visibility carry to the children), type layers become
//! editable text at the same origin, solid colour fill layers become rectangles. Layer and asset
//! ids are derived from the file key and Photoshop's layer id, so importing the same document
//! again (a live-linked source after a save in Photoshop) gives the same ids.
//!
//! A text layer named `bind:<path>` shows `{<path>}`, bound to that data field.
//!
//! Reported, not applied: adjustment layers, layer styles, clipping masks, blend modes we do
//! not have, vector masks.

use std::collections::HashMap;

use craft_psd::{BlendMode as PsdBlend, LayerNode, PsdFile};
use zeno_core::{Color, LayerId, Property, Vec2, Vec3};
use zeno_engine::{BlendMode, Composition, Fill, Layer, LayerContent, ShapeContent, ShapeGeometry, TextAlignment, TextContent};

use crate::assets::{ImportedAsset, family_for, stable_layer_id, text_origin};
use crate::error::ImportError;
use crate::report::ImportReport;

/// Hard limit for untrusted files.
const MAX_FILE: usize = 2 * 1024 * 1024 * 1024;
const MAX_DEPTH: usize = 64;

/// A converted document.
pub struct PsdImport {
    pub composition: Composition,
    pub report: ImportReport,
    /// The pixels of the image layers, referenced by `composition.assets`.
    pub assets: Vec<ImportedAsset>,
}

/// Photoshop importer.
pub struct PsdImporter;

impl PsdImporter {
    /// Converts a document. `key` identifies the file (its path) and seeds the stable ids.
    pub fn import(bytes: &[u8], key: &str) -> Result<PsdImport, ImportError> {
        if bytes.len() > MAX_FILE {
            return Err(ImportError::MalformedLayer("The file is too large".into()));
        }
        if !bytes.starts_with(b"8BPS") {
            return Err(ImportError::InvalidSignature("Not a Photoshop document (.psd)".into()));
        }
        let file = PsdFile::from_bytes(bytes).map_err(|e| ImportError::MalformedLayer(e.to_string()))?;
        let name = key.rsplit(['/', '\\']).next().unwrap_or(key);
        let (width, height) = (file.header.width.clamp(1, 16384), file.header.height.clamp(1, 16384));
        let mut cx = Cx {
            file: &file,
            key,
            report: ImportReport::new(name, "PSD"),
            assets: Vec::new(),
            layers: Vec::new(),
            counts: HashMap::new(),
            used_keys: HashMap::new(),
        };
        let tree = file.layer_tree_max_depth(MAX_DEPTH);
        if tree.is_empty() {
            // A flat document: its composite is the only layer.
            cx.flat(width, height);
        }
        for node in &tree {
            cx.node(node, None, true);
        }
        let mut comp = Composition::new(width, height, 30.0, 10.0);
        // Children were pushed bottom first, which is our order.
        comp.layers = std::mem::take(&mut cx.layers);
        comp.assets = cx.assets.iter().map(ImportedAsset::asset_ref).collect();
        let mut report = cx.report;
        let mut counts: Vec<_> = cx.counts.into_iter().collect();
        counts.sort();
        for (what, n) in counts {
            report.add_unsupported(format!("{n} {what}"));
        }
        report.success = true;
        Ok(PsdImport { composition: comp, report, assets: cx.assets })
    }
}

struct Cx<'a> {
    file: &'a PsdFile,
    key: &'a str,
    report: ImportReport,
    assets: Vec<ImportedAsset>,
    layers: Vec<Layer>,
    counts: HashMap<&'static str, usize>,
    /// Layers without a Photoshop id are keyed by name; repeated names get a counter.
    used_keys: HashMap<String, usize>,
}

impl Cx<'_> {
    fn lose(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }

    fn layer_key(&mut self, index: usize) -> String {
        let rec = &self.file.layers()[index];
        let base = match rec.layer_id() {
            Some(id) => format!("{}#{id}", self.key),
            None => format!("{}#{}", self.key, rec.name()),
        };
        let n = self.used_keys.entry(base.clone()).or_default();
        *n += 1;
        if *n == 1 { base } else { format!("{base}~{n}") }
    }

    fn flat(&mut self, width: u32, height: u32) {
        let Ok(img) = self.file.composite_rgba8() else {
            self.report.add_warning("The document has no layers and its composite could not be read");
            return;
        };
        let key = format!("{}#composite", self.key);
        if let Some(asset) = ImportedAsset::from_rgba(&key, "Background", img.width, img.height, &img.data) {
            let mut layer = Layer::new(stable_layer_id(&key), "Background", LayerContent::Image { asset: asset.id });
            layer.transform.anchor_point = Property::constant(Vec3::new(width as f32 / 2.0, height as f32 / 2.0, 0.0));
            layer.transform.position = Property::constant(Vec3::new(width as f32 / 2.0, height as f32 / 2.0, 0.0));
            self.assets.push(asset);
            self.layers.push(layer);
            self.report.imported_layers += 1;
        }
    }

    fn node(&mut self, node: &LayerNode, parent: Option<LayerId>, parent_visible: bool) {
        let index = node.index();
        let Some(rec) = self.file.layers().get(index) else { return };
        let name = rec.name();
        let key = self.layer_key(index);
        let id = stable_layer_id(&key);
        let visible = parent_visible && rec.is_visible();
        let blend = self.blend(rec.blend_mode);
        if rec.clipping != 0 {
            self.lose("clipping masks ignored (the layer is shown unclipped)");
        }
        if rec.block(b"lfx2").is_some() || rec.block(b"lrFX").is_some() {
            self.lose("layer styles (shadow, stroke, glow, ...) not applied");
        }
        if rec.block(b"vmsk").is_some() || rec.block(b"vsms").is_some() {
            self.lose("vector masks ignored");
        }

        if node.is_group() {
            let mut group = Layer::new(id, name, LayerContent::Null);
            group.parent = parent;
            group.visible = visible;
            group.transform.position = Property::constant(Vec3::ZERO);
            group.transform.anchor_point = Property::constant(Vec3::ZERO);
            group.transform.opacity_percent = Property::constant(f32::from(rec.opacity) / 2.55);
            self.layers.push(group);
            self.report.groups_count += 1;
            self.report.imported_layers += 1;
            for child in node.children() {
                self.node(child, Some(id), visible);
            }
            return;
        }

        let opacity = f32::from(rec.opacity) / 2.55;
        let fill = f32::from(rec.fill_opacity()) / 255.0;
        let content = if let Some(tl) = rec.type_layer() {
            let (c, p, a) = self.text(&name, &tl);
            Some((c, p, a, opacity * fill))
        } else if let Some([r, g, b]) = rec.solid_color() {
            let (w, h) = (self.file.header.width as f32, self.file.header.height as f32);
            let centre = Vec3::new(w / 2.0, h / 2.0, 0.0);
            let shape = LayerContent::Shape(ShapeContent {
                geometry: ShapeGeometry::Rectangle { size: Property::constant(Vec2::new(w, h)) },
                fill: Some(Fill::Solid(Property::constant(Color::rgba(r as f32, g as f32, b as f32, 1.0)))),
                stroke: None,
            });
            Some((shape, centre, centre, opacity * fill))
        } else if rec.adjustment().is_some() || is_adjustment(rec) {
            self.lose("adjustment layers ignored");
            None
        } else {
            // The fill opacity is baked into the pixels.
            self.pixels(index, &key, &name).map(|(c, p, a)| (c, p, a, opacity))
        };
        let Some((content, position, anchor, opacity)) = content else { return };
        let mut layer = Layer::new(id, name, content);
        layer.parent = parent;
        layer.visible = visible;
        layer.blend_mode = blend;
        layer.transform.position = Property::constant(position);
        layer.transform.anchor_point = Property::constant(anchor);
        layer.transform.opacity_percent = Property::constant(opacity);
        self.layers.push(layer);
        self.report.imported_layers += 1;
    }

    /// The layer's pixels with its user mask and fill opacity applied: (content, position, anchor).
    fn pixels(&mut self, index: usize, key: &str, name: &str) -> Option<(LayerContent, Vec3, Vec3)> {
        let layer = self.file.layer(index)?;
        if layer.record.rect.is_empty() {
            return None;
        }
        let mut img = match layer.rgba8() {
            Ok(img) => img,
            Err(e) => {
                self.report.add_warning(format!("Layer '{name}': pixels not readable ({e})"));
                return None;
            }
        };
        let mask_enabled = layer.record.layer_mask().is_none_or(|m| !m.disabled());
        if let (true, Some(Ok(mask))) = (mask_enabled, layer.user_mask()) {
            apply_mask(&mut img, &mask);
        }
        let fill = layer.record.fill_opacity();
        if fill < 255 {
            for px in img.data.chunks_exact_mut(4) {
                px[3] = ((u16::from(px[3]) * u16::from(fill) + 127) / 255) as u8;
            }
        }
        let asset = ImportedAsset::from_rgba(key, name, img.width, img.height, &img.data)?;
        let (w, h) = (img.width as f32, img.height as f32);
        let content = LayerContent::Image { asset: asset.id };
        self.assets.push(asset);
        Some((content, Vec3::new(img.left as f32 + w / 2.0, img.top as f32 + h / 2.0, 0.0), Vec3::new(w / 2.0, h / 2.0, 0.0)))
    }

    fn text(&mut self, name: &str, tl: &craft_psd::text::TypeLayer) -> (LayerContent, Vec3, Vec3) {
        let s = &tl.style;
        let [xx, xy, yx, yy, tx, ty] = tl.transform;
        // The font size is stored before the layer's transform scale.
        let scale = (xx * yy - xy * yx).abs().sqrt().clamp(0.01, 100.0);
        if xy.abs() > 1e-6 || yx.abs() > 1e-6 {
            self.lose("rotated or skewed type layers placed without their rotation");
        }
        let text = match name.strip_prefix("bind:").map(str::trim) {
            Some(path) if !path.is_empty() => {
                self.report.add_binding(name, path);
                format!("{{{path}}}")
            }
            _ => tl.text.clone(),
        };
        let mut tc = TextContent { text: Property::constant(text), font_family: family_for(s.font.as_deref()), ..TextContent::default() };
        if let Some(size) = s.size {
            tc.font_size = Property::constant((size * scale).clamp(1.0, 1000.0) as f32);
        }
        if let Some([r, g, b]) = s.color {
            tc.color = Property::constant(Color::rgba(r as f32, g as f32, b as f32, 1.0));
        }
        tc.alignment = match s.justification {
            Some(1) => TextAlignment::Right,
            Some(2) => TextAlignment::Center,
            _ => TextAlignment::Left,
        };
        if s.box_text {
            self.lose("paragraph text boxes imported as point text");
        }
        let anchor = text_origin(&tc);
        (LayerContent::Text(tc), Vec3::new(tx as f32, ty as f32, 0.0), anchor)
    }

    fn blend(&mut self, mode: PsdBlend) -> BlendMode {
        match mode {
            PsdBlend::Normal | PsdBlend::PassThrough => BlendMode::Normal,
            PsdBlend::Multiply => BlendMode::Multiply,
            PsdBlend::Screen => BlendMode::Screen,
            PsdBlend::Overlay => BlendMode::Overlay,
            PsdBlend::Darken => BlendMode::Darken,
            PsdBlend::Lighten => BlendMode::Lighten,
            PsdBlend::ColorDodge => BlendMode::ColorDodge,
            PsdBlend::ColorBurn => BlendMode::ColorBurn,
            PsdBlend::HardLight => BlendMode::HardLight,
            PsdBlend::SoftLight => BlendMode::SoftLight,
            PsdBlend::Difference => BlendMode::Difference,
            PsdBlend::Exclusion => BlendMode::Exclusion,
            PsdBlend::LinearDodge => BlendMode::Add,
            PsdBlend::Subtract => BlendMode::Subtract,
            _ => {
                self.lose("layers with a blend mode we do not have drawn as Normal");
                BlendMode::Normal
            }
        }
    }
}

/// Adjustment layers whose block craft-psd does not decode.
fn is_adjustment(rec: &craft_psd::LayerRecord) -> bool {
    const KEYS: [&[u8; 4]; 20] = [
        b"brit", b"levl", b"curv", b"expA", b"vibA", b"hue ", b"hue2", b"blnc", b"blwh", b"phfl", b"mixr", b"clrL", b"nvrt", b"post", b"thrs",
        b"grdm", b"selc", b"GdFl", b"PtFl", b"CgEd",
    ];
    KEYS.iter().any(|k| rec.block(k).is_some())
}

/// Multiplies the alpha of `img` by the mask (the mask's default value outside its rectangle).
fn apply_mask(img: &mut craft_psd::RgbaImage, mask: &craft_psd::GrayImage) {
    let (w, h) = (i64::from(img.width), i64::from(img.height));
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (i64::from(img.left) + x - i64::from(mask.left), i64::from(img.top) + y - i64::from(mask.top));
            let m = if dx >= 0 && dy >= 0 && dx < i64::from(mask.width) && dy < i64::from(mask.height) {
                mask.data[(dy * i64::from(mask.width) + dx) as usize]
            } else {
                mask.default_value
            };
            if m < 255 {
                let a = &mut img.data[((y * w + x) * 4 + 3) as usize];
                *a = ((u16::from(*a) * u16::from(m) + 127) / 255) as u8;
            }
        }
    }
}
