//! "No signal" slates shown when a source cannot produce pictures (device missing, file not
//! found, permission denied, unsupported platform).
//!
//! A slate is a calm dark card with a title and an explanation, rendered once with the same
//! typeface as text sources. It makes problems visible in the monitors without pretending
//! to be real content.

use crate::text_source::TextSource;

const BG: [u8; 3] = [0x16, 0x17, 0x1B];
const STRIPE: [u8; 3] = [0x1B, 0x1C, 0x21];

/// Renders a `width`×`height` slate. `bgra` selects channel order for BGRA textures.
pub fn render_slate(width: u32, height: u32, title: &str, detail: &str, bgra: bool) -> Vec<u8> {
    let (w, h) = (width.max(2) as usize, height.max(2) as usize);
    let mut buf = vec![0u8; w * h * 4];

    // Background with subtle diagonal stripes so the slate is recognisable at a glance.
    let stripe = (w.min(h) / 24).max(6);
    for y in 0..h {
        for x in 0..w {
            let c = if ((x + y) / stripe) % 2 == 0 {
                BG
            } else {
                STRIPE
            };
            let o = (y * w + x) * 4;
            buf[o..o + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }

    let title_size = (h as f32 * 0.075).clamp(14.0, 72.0);
    let detail_size = (title_size * 0.5).clamp(10.0, 32.0);
    let block_w = (w as f32 * 0.86) as u32;
    let title_h = (title_size * 1.6) as u32;
    let detail_h = (detail_size * 3.4) as u32;
    let total = title_h + detail_h;
    let top = (h as u32).saturating_sub(total) / 2;

    let overlay =
        |buf: &mut [u8], text: &str, size: f32, color: [f32; 4], font: &str, y0: u32, bh: u32| {
            if text.is_empty() || bh == 0 {
                return;
            }
            let mut t = TextSource::new("slate", text, size, color, block_w.max(64), bh.max(32))
                .with_font(font);
            let rgba = t.rasterize_to_vec();
            let (tw, th) = (block_w.max(64) as usize, bh.max(32) as usize);
            let x0 = (w.saturating_sub(tw)) / 2;
            for ty in 0..th {
                let y = y0 as usize + ty;
                if y >= h {
                    break;
                }
                for tx in 0..tw {
                    let x = x0 + tx;
                    if x >= w {
                        break;
                    }
                    let s = (ty * tw + tx) * 4;
                    let a = rgba[s + 3] as u32;
                    if a == 0 {
                        continue;
                    }
                    let o = (y * w + x) * 4;
                    for k in 0..3 {
                        buf[o + k] =
                            ((rgba[s + k] as u32 * a + buf[o + k] as u32 * (255 - a)) / 255) as u8;
                    }
                }
            }
        };
    overlay(
        &mut buf,
        title,
        title_size,
        [0.90, 0.91, 0.93, 1.0],
        "Inter SemiBold",
        top,
        title_h,
    );
    overlay(
        &mut buf,
        detail,
        detail_size,
        [0.55, 0.57, 0.61, 1.0],
        "Inter",
        top + title_h,
        detail_h,
    );

    if bgra {
        for px in buf.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slate_is_opaque_and_has_text() {
        let s = render_slate(640, 360, "No signal", "Camera not connected", false);
        assert_eq!(s.len(), 640 * 360 * 4);
        assert!(s.chunks_exact(4).all(|p| p[3] == 255));
        // Text pixels are much brighter than the background.
        assert!(s.chunks_exact(4).filter(|p| p[0] > 150).count() > 200);
    }
}
