//! Bundled typefaces and anti-aliased text rasterisation shared by overlays and text sources.
//!
//! Fonts are the Inter family (SIL Open Font License 1.1, see `assets/fonts`), compiled into
//! the binary so graphics look identical on every machine.

use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont};

/// Typeface used when none (or an unknown one) is requested.
pub const DEFAULT_FONT: &str = "Inter Display Bold";

/// Bundled typefaces, lightest to heaviest.
pub const FONT_FAMILIES: &[&str] = &[
    "Inter",
    "Inter Medium",
    "Inter SemiBold",
    "Inter Display Bold",
    "Inter Display Black",
];

const REGULAR: &[u8] = include_bytes!("../../../../assets/fonts/Inter-Regular.ttf");
const MEDIUM: &[u8] = include_bytes!("../../../../assets/fonts/Inter-Medium.ttf");
const SEMIBOLD: &[u8] = include_bytes!("../../../../assets/fonts/Inter-SemiBold.ttf");
const BOLD: &[u8] = include_bytes!("../../../../assets/fonts/InterDisplay-Bold.ttf");
const BLACK: &[u8] = include_bytes!("../../../../assets/fonts/InterDisplay-Black.ttf");

/// Resolves a family name (and optional CSS-style weight) to a bundled face.
///
/// Exact family names from [`FONT_FAMILIES`] win; otherwise the weight picks the face, so
/// overlay layers saying `"Inter"` + `700` get the bold cut.
pub fn font_for(family: &str, weight: u16) -> FontRef<'static> {
    let bytes = match family {
        "Inter Medium" => MEDIUM,
        "Inter SemiBold" => SEMIBOLD,
        "Inter Display Bold" | "Inter Bold" => BOLD,
        "Inter Display Black" | "Inter Black" => BLACK,
        "Inter Regular" => REGULAR,
        _ => match weight {
            0..=449 => REGULAR,
            450..=549 => MEDIUM,
            550..=649 => SEMIBOLD,
            650..=799 => BOLD,
            _ => BLACK,
        },
    };
    FontRef::try_from_slice(bytes).expect("bundled font is valid")
}

/// Scale for a font size given in em pixels (CSS / egui convention). `PxScale` alone sets
/// the ascent-to-descent height, which renders Inter about 20% smaller than requested.
pub fn em_scale(font: &FontRef<'static>, em_px: f32) -> PxScale {
    let upem = font.units_per_em().unwrap_or(1000.0).max(1.0);
    PxScale::from(em_px * font.height_unscaled() / upem)
}

/// Horizontal alignment of lines within a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// Text appearance and layout parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle<'a> {
    pub family: &'a str,
    pub weight: u16,
    pub size_px: f32,
    /// Straight-alpha RGBA, 0..1.
    pub color: [f32; 4],
    pub align: Align,
    pub letter_spacing: f32,
    pub line_height: f32,
    /// Wrap words to this width (pixels).
    pub max_width: Option<f32>,
}

impl Default for TextStyle<'_> {
    fn default() -> Self {
        Self {
            family: DEFAULT_FONT,
            weight: 400,
            size_px: 48.0,
            color: [1.0; 4],
            align: Align::Left,
            letter_spacing: 0.0,
            line_height: 1.0,
            max_width: None,
        }
    }
}

fn line_width<F: Font, SF: ScaleFont<F>>(sf: &SF, line: &str, spacing: f32) -> f32 {
    let mut w = 0.0;
    let mut prev: Option<GlyphId> = None;
    for ch in line.chars() {
        let gid = sf.glyph_id(ch);
        if let Some(p) = prev {
            w += sf.kern(p, gid) + spacing;
        }
        w += sf.h_advance(gid);
        prev = Some(gid);
    }
    w
}

fn wrap_lines<F: Font, SF: ScaleFont<F>>(
    sf: &SF,
    text: &str,
    spacing: f32,
    max_width: Option<f32>,
) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let Some(max) = max_width.filter(|m| *m > 0.0) else {
            out.push(para.to_string());
            continue;
        };
        let mut line = String::new();
        for word in para.split(' ') {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && line_width(sf, &candidate, spacing) > max {
                out.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        out.push(line);
    }
    out
}

/// A rasterised block of text (straight-alpha RGBA8).
#[derive(Debug, Clone, PartialEq)]
pub struct TextBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Draws laid-out lines into `buf` (`w`×`h`), starting at `origin_y` (top of first line).
#[allow(clippy::too_many_arguments)]
fn draw_lines(
    buf: &mut [u8],
    w: usize,
    h: usize,
    font: &FontRef<'static>,
    style: &TextStyle,
    lines: &[String],
    px: f32,
    block_left: f32,
    block_width: f32,
    origin_y: f32,
) {
    let sf = font.as_scaled(em_scale(&font, px));
    let line_h = (sf.height() + sf.line_gap()) * style.line_height.max(0.1);
    let color = [
        (style.color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (style.color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (style.color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    ];
    let alpha = style.color[3].clamp(0.0, 1.0);
    let spacing = style.letter_spacing * px / style.size_px.max(1.0);

    let mut baseline = origin_y + sf.ascent();
    for line in lines {
        let lw = line_width(&sf, line, spacing);
        let mut x = match style.align {
            Align::Left => block_left,
            Align::Center => block_left + (block_width - lw) / 2.0,
            Align::Right => block_left + block_width - lw,
        };
        let mut prev: Option<GlyphId> = None;
        for ch in line.chars() {
            let gid = sf.glyph_id(ch);
            if let Some(p) = prev {
                x += sf.kern(p, gid) + spacing;
            }
            let glyph = gid.with_scale_and_position(sf.scale(), ab_glyph::point(x, baseline));
            x += sf.h_advance(gid);
            prev = Some(gid);
            let Some(outlined) = font.outline_glyph(glyph) else {
                continue;
            };
            let b = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px_x = b.min.x as i32 + gx as i32;
                let px_y = b.min.y as i32 + gy as i32;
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

struct BlockLayout {
    lines: Vec<String>,
    px: f32,
    pad: f32,
    block_w: f32,
    w: usize,
    h: usize,
}

fn layout_block(text: &str, style: &TextStyle) -> BlockLayout {
    let font = font_for(style.family, style.weight);
    let px = style.size_px.clamp(1.0, 1000.0);
    let sf = font.as_scaled(em_scale(&font, px));
    let spacing = style.letter_spacing;
    let lines = wrap_lines(&sf, text, spacing, style.max_width);
    let line_h = (sf.height() + sf.line_gap()) * style.line_height.max(0.1);
    let widest = lines
        .iter()
        .map(|l| line_width(&sf, l, spacing))
        .fold(0.0_f32, f32::max);
    let block_w = style.max_width.unwrap_or(widest).max(widest);
    let pad = (px * 0.1).ceil().max(2.0);
    let w = (block_w + pad * 2.0).ceil().max(2.0) as usize;
    let h = (line_h * lines.len() as f32 + pad * 2.0).ceil().max(2.0) as usize;
    BlockLayout {
        lines,
        px,
        pad,
        block_w,
        w,
        h,
    }
}

/// Size in pixels of the bitmap [`rasterize_block`] would produce (layout only).
pub fn measure_block(text: &str, style: &TextStyle) -> (f32, f32) {
    let l = layout_block(text, style);
    (l.w as f32, l.h as f32)
}

/// Rasterises text into a tightly sized bitmap (used for motion-graphics layers).
pub fn rasterize_block(text: &str, style: &TextStyle) -> TextBitmap {
    let font = font_for(style.family, style.weight);
    let BlockLayout {
        lines,
        px,
        pad,
        block_w,
        w,
        h,
    } = layout_block(text, style);
    let mut rgba = vec![0u8; w * h * 4];
    draw_lines(&mut rgba, w, h, &font, style, &lines, px, pad, block_w, pad);
    TextBitmap {
        width: w as u32,
        height: h as u32,
        rgba,
    }
}

/// Rasterises text inside a fixed `width`×`height` box, centred vertically and shrunk to
/// fit when it would overflow (used for broadcast text sources).
pub fn rasterize_in_box(text: &str, style: &TextStyle, width: u32, height: u32) -> TextBitmap {
    let (w, h) = (width.max(1) as usize, height.max(1) as usize);
    let mut rgba = vec![0u8; w * h * 4];
    if text.trim().is_empty() {
        return TextBitmap {
            width,
            height,
            rgba,
        };
    }
    let font = font_for(style.family, style.weight);
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    let measure = |px: f32| {
        let sf = font.as_scaled(em_scale(&font, px));
        let spacing = style.letter_spacing * px / style.size_px.max(1.0);
        let widest = lines
            .iter()
            .map(|l| line_width(&sf, l, spacing))
            .fold(0.0_f32, f32::max);
        let line_h = (sf.height() + sf.line_gap()) * style.line_height.max(0.1);
        (widest, line_h * lines.len() as f32)
    };
    let margin = (style.size_px * 0.15).clamp(2.0, 24.0);
    let avail_w = (w as f32 - 2.0 * margin).max(1.0);
    let avail_h = (h as f32 - 2.0 * margin).max(1.0);
    let mut px = style.size_px.clamp(1.0, 1000.0);
    let (bw, bh) = measure(px);
    let fit = (avail_w / bw.max(1.0)).min(avail_h / bh.max(1.0)).min(1.0);
    if fit < 1.0 {
        px *= fit;
    }
    let (_, block_h) = measure(px);
    let origin_y = (h as f32 - block_h) / 2.0;
    draw_lines(
        &mut rgba,
        w,
        h,
        &font,
        style,
        &lines,
        px,
        margin,
        w as f32 - 2.0 * margin,
        origin_y,
    );
    TextBitmap {
        width,
        height,
        rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(b: &TextBitmap) -> (usize, usize, usize) {
        let w = b.width as usize;
        let (mut n, mut min_x, mut max_x) = (0, usize::MAX, 0);
        for (i, p) in b.rgba.chunks_exact(4).enumerate() {
            if p[3] > 0 {
                n += 1;
                min_x = min_x.min(i % w);
                max_x = max_x.max(i % w);
            }
        }
        (n, min_x, max_x)
    }

    #[test]
    fn block_is_tight_and_antialiased() {
        let b = rasterize_block("Zenocast", &TextStyle::default());
        assert!(b.width > 150 && b.width < 400, "{}", b.width);
        assert!(b.height > 40 && b.height < 90, "{}", b.height);
        assert!(b.rgba.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
    }

    #[test]
    fn wraps_at_max_width() {
        let style = TextStyle {
            max_width: Some(200.0),
            ..TextStyle::default()
        };
        let one = rasterize_block("one two three four five", &TextStyle::default());
        let wrapped = rasterize_block("one two three four five", &style);
        assert!(wrapped.height > one.height * 2);
        assert!(wrapped.width < one.width);
    }

    #[test]
    fn box_text_shrinks_and_aligns() {
        let long = "A very long headline that would never fit in this box";
        let b = rasterize_in_box(
            long,
            &TextStyle {
                size_px: 120.0,
                align: Align::Center,
                ..TextStyle::default()
            },
            300,
            80,
        );
        let (n, min_x, max_x) = bounds(&b);
        assert!(n > 100 && min_x > 0 && max_x < 299);
    }

    #[test]
    fn weight_selects_faces() {
        let thin = rasterize_block(
            "Weight",
            &TextStyle {
                family: "Inter",
                weight: 400,
                ..TextStyle::default()
            },
        );
        let bold = rasterize_block(
            "Weight",
            &TextStyle {
                family: "Inter",
                weight: 900,
                ..TextStyle::default()
            },
        );
        let ink = |b: &TextBitmap| b.rgba.chunks_exact(4).map(|p| p[3] as u64).sum::<u64>();
        assert!(ink(&bold) > ink(&thin));
    }
}
