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

/// Splits text into lines (paragraphs on `\n`, word-wrapped at `max_width`), each with the
/// char index in `text` where it starts. A space consumed by wrapping belongs to no line.
fn wrap_lines<F: Font, SF: ScaleFont<F>>(
    sf: &SF,
    text: &str,
    spacing: f32,
    max_width: Option<f32>,
) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut para_start = 0usize;
    for para in text.split('\n') {
        let para_len = para.chars().count();
        match max_width.filter(|m| *m > 0.0) {
            None => out.push((para.to_string(), para_start)),
            Some(max) => {
                let mut line = String::new();
                let mut line_start = para_start;
                let mut word_start = para_start;
                for word in para.split(' ') {
                    let candidate = if line.is_empty() {
                        word.to_string()
                    } else {
                        format!("{line} {word}")
                    };
                    if !line.is_empty() && line_width(sf, &candidate, spacing) > max {
                        out.push((std::mem::take(&mut line), line_start));
                        line = word.to_string();
                        line_start = word_start;
                    } else {
                        line = candidate;
                    }
                    word_start += word.chars().count() + 1;
                }
                out.push((line, line_start));
            }
        }
        para_start += para_len + 1;
    }
    out
}

/// Start x of each char of `line` plus its end x, relative to the line start.
fn line_xs<F: Font, SF: ScaleFont<F>>(sf: &SF, line: &str, spacing: f32) -> Vec<f32> {
    let mut xs = Vec::with_capacity(line.len() + 1);
    let mut x = 0.0;
    let mut prev: Option<GlyphId> = None;
    for ch in line.chars() {
        let gid = sf.glyph_id(ch);
        if let Some(p) = prev {
            x += sf.kern(p, gid) + spacing;
        }
        xs.push(x);
        x += sf.h_advance(gid);
        prev = Some(gid);
    }
    xs.push(x);
    xs
}

/// A rasterised block of text (straight-alpha RGBA8).
#[derive(Debug, Clone, PartialEq)]
pub struct TextBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Where laid-out text sits inside its bitmap; shared by drawing and caret mapping so the
/// caret always lands on the drawn glyphs.
struct Placement {
    lines: Vec<(String, usize)>,
    px: f32,
    block_left: f32,
    block_width: f32,
    origin_y: f32,
    w: usize,
    h: usize,
}

/// Draws the placed lines into `buf`.
fn draw_lines(buf: &mut [u8], font: &FontRef<'static>, style: &TextStyle, pl: &Placement) {
    let (w, h, px) = (pl.w, pl.h, pl.px);
    let sf = font.as_scaled(em_scale(font, px));
    let line_h = (sf.height() + sf.line_gap()) * style.line_height.max(0.1);
    let color = [
        (style.color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (style.color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (style.color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    ];
    let alpha = style.color[3].clamp(0.0, 1.0);
    let spacing = style.letter_spacing * px / style.size_px.max(1.0);

    let mut baseline = pl.origin_y + sf.ascent();
    for (line, _) in &pl.lines {
        let xs = line_xs(&sf, line, spacing);
        let left = align_left(style.align, pl.block_left, pl.block_width, xs[xs.len() - 1]);
        for (i, ch) in line.chars().enumerate() {
            let gid = sf.glyph_id(ch);
            let glyph =
                gid.with_scale_and_position(sf.scale(), ab_glyph::point(left + xs[i], baseline));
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

fn align_left(align: Align, block_left: f32, block_width: f32, line_w: f32) -> f32 {
    match align {
        Align::Left => block_left,
        Align::Center => block_left + (block_width - line_w) / 2.0,
        Align::Right => block_left + block_width - line_w,
    }
}

fn place_block(text: &str, style: &TextStyle) -> Placement {
    let font = font_for(style.family, style.weight);
    let px = style.size_px.clamp(1.0, 1000.0);
    let sf = font.as_scaled(em_scale(&font, px));
    let spacing = style.letter_spacing;
    let lines = wrap_lines(&sf, text, spacing, style.max_width);
    let line_h = (sf.height() + sf.line_gap()) * style.line_height.max(0.1);
    let widest = lines
        .iter()
        .map(|(l, _)| line_width(&sf, l, spacing))
        .fold(0.0_f32, f32::max);
    let block_w = style.max_width.unwrap_or(widest).max(widest);
    let pad = (px * 0.1).ceil().max(2.0);
    let w = (block_w + pad * 2.0).ceil().max(2.0) as usize;
    let h = (line_h * lines.len() as f32 + pad * 2.0).ceil().max(2.0) as usize;
    Placement {
        lines,
        px,
        block_left: pad,
        block_width: block_w,
        origin_y: pad,
        w,
        h,
    }
}

fn place_in_box(text: &str, style: &TextStyle, width: u32, height: u32) -> Placement {
    let (w, h) = (width.max(1) as usize, height.max(1) as usize);
    let font = font_for(style.family, style.weight);
    let lines: Vec<(String, usize)> = {
        let mut start = 0;
        text.split('\n')
            .map(|l| {
                let item = (l.to_string(), start);
                start += l.chars().count() + 1;
                item
            })
            .collect()
    };
    let measure = |px: f32| {
        let sf = font.as_scaled(em_scale(&font, px));
        let spacing = style.letter_spacing * px / style.size_px.max(1.0);
        let widest = lines
            .iter()
            .map(|(l, _)| line_width(&sf, l, spacing))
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
    Placement {
        lines,
        px,
        block_left: margin,
        block_width: w as f32 - 2.0 * margin,
        origin_y: (h as f32 - block_h) / 2.0,
        w,
        h,
    }
}

/// Size in pixels of the bitmap [`rasterize_block`] would produce (layout only).
pub fn measure_block(text: &str, style: &TextStyle) -> (f32, f32) {
    let l = place_block(text, style);
    (l.w as f32, l.h as f32)
}

/// Rasterises text into a tightly sized bitmap (used for motion-graphics layers).
pub fn rasterize_block(text: &str, style: &TextStyle) -> TextBitmap {
    let font = font_for(style.family, style.weight);
    let pl = place_block(text, style);
    let mut rgba = vec![0u8; pl.w * pl.h * 4];
    draw_lines(&mut rgba, &font, style, &pl);
    TextBitmap {
        width: pl.w as u32,
        height: pl.h as u32,
        rgba,
    }
}

/// Rasterises text inside a fixed `width`×`height` box, centred vertically and shrunk to
/// fit when it would overflow (used for broadcast text sources).
pub fn rasterize_in_box(text: &str, style: &TextStyle, width: u32, height: u32) -> TextBitmap {
    let pl = place_in_box(text, style, width, height);
    let mut rgba = vec![0u8; pl.w * pl.h * 4];
    if !text.trim().is_empty() {
        draw_lines(&mut rgba, &font_for(style.family, style.weight), style, &pl);
    }
    TextBitmap {
        width: pl.w as u32,
        height: pl.h as u32,
        rgba,
    }
}

/// One laid-out line for caret placement (bitmap pixel coordinates).
#[derive(Debug, Clone, PartialEq)]
pub struct CaretLine {
    /// Char index in the text where the line starts.
    pub start: usize,
    /// X of the caret before each char of the line, plus the line end (`len + 1` values).
    pub xs: Vec<f32>,
    /// Top of the line box and its height.
    pub top: f32,
    pub height: f32,
}

/// Caret geometry of a text exactly as the rasteriser draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct CaretMap {
    pub lines: Vec<CaretLine>,
    /// Bitmap size the coordinates refer to.
    pub width: f32,
    pub height: f32,
}

impl CaretMap {
    /// Line holding caret position `index` (a char boundary 0..=len).
    pub fn line_of(&self, index: usize) -> usize {
        let mut best = 0;
        for (i, l) in self.lines.iter().enumerate() {
            if index >= l.start {
                best = i;
            }
        }
        best
    }

    /// Caret rectangle `(x, top, height)` for `index`.
    pub fn caret(&self, index: usize) -> (f32, f32, f32) {
        let Some(line) = self.lines.get(self.line_of(index)) else {
            return (0.0, 0.0, self.height);
        };
        let col = index.saturating_sub(line.start).min(line.xs.len() - 1);
        (line.xs[col], line.top, line.height)
    }

    /// Nearest caret position to a point.
    pub fn hit(&self, x: f32, y: f32) -> usize {
        let Some((li, line)) = self.lines.iter().enumerate().min_by(|a, b| {
            let d = |l: &CaretLine| {
                if y < l.top {
                    l.top - y
                } else if y > l.top + l.height {
                    y - l.top - l.height
                } else {
                    0.0
                }
            };
            d(a.1).total_cmp(&d(b.1))
        }) else {
            return 0;
        };
        let _ = li;
        let col = line
            .xs
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
            .map(|(i, _)| i)
            .unwrap_or(0);
        line.start + col
    }

    /// Caret position on the line above (`dir < 0`) or below at the same x.
    pub fn vertical(&self, index: usize, dir: i32) -> usize {
        let li = self.line_of(index) as i32 + dir;
        if li < 0 {
            return 0;
        }
        let Some(target) = self.lines.get(li as usize) else {
            return self
                .lines
                .last()
                .map(|l| l.start + l.xs.len() - 1)
                .unwrap_or(index);
        };
        let (x, _, _) = self.caret(index);
        let col = target
            .xs
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
            .map(|(i, _)| i)
            .unwrap_or(0);
        target.start + col
    }
}

fn caret_map(style: &TextStyle, pl: &Placement) -> CaretMap {
    let font = font_for(style.family, style.weight);
    let sf = font.as_scaled(em_scale(&font, pl.px));
    let line_h = (sf.height() + sf.line_gap()) * style.line_height.max(0.1);
    let spacing = style.letter_spacing * pl.px / style.size_px.max(1.0);
    let lines = pl
        .lines
        .iter()
        .enumerate()
        .map(|(i, (line, start))| {
            let xs = line_xs(&sf, line, spacing);
            let left = align_left(style.align, pl.block_left, pl.block_width, xs[xs.len() - 1]);
            CaretLine {
                start: *start,
                xs: xs.into_iter().map(|x| x + left).collect(),
                top: pl.origin_y + i as f32 * line_h,
                height: sf.height(),
            }
        })
        .collect();
    CaretMap {
        lines,
        width: pl.w as f32,
        height: pl.h as f32,
    }
}

/// Caret geometry matching [`rasterize_block`].
pub fn caret_map_block(text: &str, style: &TextStyle) -> CaretMap {
    caret_map(style, &place_block(text, style))
}

/// Caret geometry matching [`rasterize_in_box`].
pub fn caret_map_in_box(text: &str, style: &TextStyle, width: u32, height: u32) -> CaretMap {
    caret_map(style, &place_in_box(text, style, width, height))
}

#[cfg(test)]
mod tests {

    #[test]
    fn caret_map_follows_drawn_glyphs() {
        let style = TextStyle {
            size_px: 40.0,
            align: Align::Center,
            ..TextStyle::default()
        };
        let text = "Hello\nWorld!";
        let map = caret_map_in_box(text, &style, 600, 200);
        assert_eq!(map.lines.len(), 2);
        assert_eq!(map.lines[1].start, 6);
        // Positions increase along a line and every index round-trips through hit().
        for i in 0..=text.chars().count() {
            let (x, top, h) = map.caret(i);
            assert_eq!(map.hit(x, top + h / 2.0), i, "index {i}");
        }
        // The first caret sits at the left edge of the drawn ink of line 1.
        let bmp = rasterize_in_box(text, &style, 600, 200);
        let (x0, top, h) = map.caret(0);
        let ink_left = (0..600)
            .find(|&x| (top as usize..(top + h) as usize).any(|y| bmp.rgba[(y * 600 + x) * 4 + 3] > 40))
            .unwrap() as f32;
        assert!((ink_left - x0).abs() < 6.0, "caret {x0} vs ink {ink_left}");
        // Up/down keep the column.
        assert_eq!(map.vertical(2, 1), map.hit(map.caret(2).0, map.lines[1].top + 1.0));
    }

    #[test]
    fn wrapped_block_maps_every_char() {
        let style = TextStyle {
            max_width: Some(150.0),
            ..TextStyle::default()
        };
        let text = "one two three four";
        let map = caret_map_block(text, &style);
        assert!(map.lines.len() > 1);
        let (w, h) = measure_block(text, &style);
        assert_eq!((map.width, map.height), (w, h));
    }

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
