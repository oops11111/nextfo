//! Window state marks and branded 16×16 tray icons. Both use the same
//! shapes and palette, with distinct pixel-aligned marks for the tray.
//!
//! Shapes follow the spec: hollow circle (石灰), notched ring (钢蓝), solid
//! shield (青绿), octagon with a bar (赭红), and the warning triangle (amber,
//! only while the unlock overlay is open).

use crate::model::{palette, Rgb, Shape};

/// Tray icon size in pixels.
pub const TRAY_SIZE: u32 = 16;

/// All five shapes, in spec order.
pub const ALL_SHAPES: [Shape; 5] = [
    Shape::HollowCircle,
    Shape::NotchedRing,
    Shape::SolidShield,
    Shape::OctagonBar,
    Shape::WarningTriangle,
];

/// Subsamples per pixel side (4×4 = 16 samples per pixel).
const SS: u32 = 4;

/// What a sample point hits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    None,
    Fill,
    Detail,
}

/// Classifies a point in [-1, 1]² (y up).
fn hit(shape: Shape, x: f32, y: f32) -> Hit {
    let r = (x * x + y * y).sqrt();
    match shape {
        Shape::HollowCircle => {
            if (0.58..=0.94).contains(&r) {
                Hit::Fill
            } else {
                Hit::None
            }
        }
        Shape::NotchedRing => {
            // Ring with a gap at the top right (from 30° to 90°).
            let angle = y.atan2(x).to_degrees();
            if (0.58..=0.94).contains(&r) && !(30.0..=90.0).contains(&angle) {
                Hit::Fill
            } else {
                Hit::None
            }
        }
        Shape::SolidShield => {
            // Flat top, straight sides down to y = 0, then a curved point.
            let top = 0.88;
            let half = 0.78;
            if y > top || y < -0.96 {
                return Hit::None;
            }
            let w = if y >= 0.0 {
                half
            } else {
                half * (1.0 - (y / 0.96).powi(2)).max(0.0).sqrt()
            };
            if x.abs() <= w {
                Hit::Fill
            } else {
                Hit::None
            }
        }
        Shape::OctagonBar => {
            // Regular octagon (apothem 0.9) with a white horizontal bar.
            let a = 0.9;
            let inside =
                x.abs() <= a && y.abs() <= a && x.abs() + y.abs() <= a * std::f32::consts::SQRT_2;
            if !inside {
                Hit::None
            } else if y.abs() <= 0.17 && x.abs() <= 0.56 {
                Hit::Detail
            } else {
                Hit::Fill
            }
        }
        Shape::WarningTriangle => {
            // Upward triangle with a white exclamation mark.
            let (ax, ay, bx, by, cx, cy) = (0.0, 0.92, -0.98, -0.82, 0.98, -0.82);
            let s =
                |px: f32, py: f32, qx: f32, qy: f32| (x - qx) * (py - qy) - (px - qx) * (y - qy);
            let d1 = s(ax, ay, bx, by);
            let d2 = s(bx, by, cx, cy);
            let d3 = s(cx, cy, ax, ay);
            let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
            let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
            if neg && pos {
                Hit::None
            } else if x.abs() <= 0.11
                && ((-0.22..=0.46).contains(&y) || (-0.62..=-0.40).contains(&y))
            {
                Hit::Detail
            } else {
                Hit::Fill
            }
        }
    }
}

/// Straight (non-premultiplied) RGBA pixels, `size × size`, row by row from
/// the top.
pub fn render(shape: Shape, size: u32) -> Vec<u8> {
    let fill = shape.color();
    let detail: Rgb = palette::WHITE;
    let n = size.max(1);
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    let samples = (SS * SS) as f32;
    for py in 0..n {
        for px in 0..n {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let fx = (px as f32 + (sx as f32 + 0.5) / SS as f32) / n as f32;
                    let fy = (py as f32 + (sy as f32 + 0.5) / SS as f32) / n as f32;
                    let x = fx * 2.0 - 1.0;
                    let y = 1.0 - fy * 2.0;
                    let c = match hit(shape, x, y) {
                        Hit::None => continue,
                        Hit::Fill => fill,
                        Hit::Detail => detail,
                    };
                    r += c.0 as f32;
                    g += c.1 as f32;
                    b += c.2 as f32;
                    a += 1.0;
                }
            }
            if a == 0.0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                out.push((r / a).round() as u8);
                out.push((g / a).round() as u8);
                out.push((b / a).round() as u8);
                out.push((a / samples * 255.0).round() as u8);
            }
        }
    }
    out
}

pub(crate) const BRAND_SIZE: u32 = 64;
pub(crate) const BRAND: &[u8; (BRAND_SIZE * BRAND_SIZE * 4) as usize] =
    include_bytes!("../assets/nextfo.rgba");
const TILE: u32 = 13;

// Area filter in integer subpixels. A source pixel spans TILE units and
// a destination pixel spans BRAND_SIZE units on each axis. Accumulate
// premultiplied colour, returning straight RGBA for the platform icon API.
fn tile_pixel(src: &[u8], x: u32, y: u32) -> [u8; 4] {
    let (left, top) = (x * BRAND_SIZE, y * BRAND_SIZE);
    let (right, bottom) = (left + BRAND_SIZE, top + BRAND_SIZE);
    let mut rgb = [0u32; 3];
    let mut alpha = 0;
    for sy in top / TILE..bottom.div_ceil(TILE) {
        let h = bottom.min((sy + 1) * TILE) - top.max(sy * TILE);
        for sx in left / TILE..right.div_ceil(TILE) {
            let w = right.min((sx + 1) * TILE) - left.max(sx * TILE);
            let i = ((sy * BRAND_SIZE + sx) * 4) as usize;
            let weight = w * h * u32::from(src[i + 3]);
            alpha += weight;
            for c in 0..3 {
                rgb[c] += weight * u32::from(src[i + c]);
            }
        }
    }
    let area = BRAND_SIZE * BRAND_SIZE;
    let a = ((alpha + area / 2) / area) as u8;
    if a == 0 {
        return [0; 4];
    }
    let [r, g, b] = rgb.map(|v| ((v + alpha / 2) / alpha) as u8);
    [r, g, b, a]
}

// Pixel-aligned 5×5 silhouettes leave a dark one-pixel keyline. At this
// scale direct reduction of the window raster loses the gap and white bar.
fn badge(shape: Shape, x: u32, y: u32) -> Option<Rgb> {
    let rows = match shape {
        Shape::HollowCircle => [0b01110, 0b10001, 0b10001, 0b10001, 0b01110],
        Shape::NotchedRing => [0b01100, 0b10000, 0b10001, 0b10001, 0b01110],
        Shape::SolidShield => [0b11111, 0b11111, 0b11111, 0b01110, 0b00100],
        Shape::OctagonBar => [0b01110, 0b11111, 0b11111, 0b11111, 0b01110],
        Shape::WarningTriangle => [0b00100, 0b01110, 0b01110, 0b11111, 0b11111],
    };
    if matches!(x, 0 | 6) && matches!(y, 0 | 6) {
        return None;
    }
    Some(match (shape, x, y) {
        (Shape::OctagonBar, 2..=4, 3) | (Shape::WarningTriangle, 3, 2 | 3 | 5) => palette::WHITE,
        (_, 1..=5, 1..=5) if rows[(y - 1) as usize] & (1 << (5 - x)) != 0 => shape.color(),
        _ => palette::PAPER,
    })
}

/// The window brand with a status badge at the lower right.
pub fn tray_icon(shape: Shape) -> Vec<u8> {
    let mut pixels = vec![0; (TRAY_SIZE * TRAY_SIZE * 4) as usize];
    for y in 0..TRAY_SIZE {
        for x in 0..TRAY_SIZE {
            let mark = (x >= 9 && y >= 9)
                .then(|| badge(shape, x - 9, y - 9))
                .flatten();
            let pixel = match mark {
                Some(Rgb(r, g, b)) => [r, g, b, 255],
                None if x < TILE && y < TILE => tile_pixel(BRAND, x, y),
                None => continue,
            };
            let i = ((y * TRAY_SIZE + x) * 4) as usize;
            pixels[i..i + 4].copy_from_slice(&pixel);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(img: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2], img[i + 3]]
    }

    #[test]
    fn five_tray_icons_are_16x16_and_distinct() {
        let icons: Vec<Vec<u8>> = ALL_SHAPES.iter().map(|s| tray_icon(*s)).collect();
        for (i, a) in icons.iter().enumerate() {
            assert_eq!(a.len(), 16 * 16 * 4);
            let opaque = a.chunks(4).filter(|p| p[3] > 128).count();
            assert!(opaque > 20, "{:?} is visible", ALL_SHAPES[i]);
            assert!(
                a.chunks(4).any(|p| p[3] == 0),
                "{:?} has a transparent background",
                ALL_SHAPES[i]
            );
            for b in &icons[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn badge_is_confined_to_the_corner_of_the_same_brand() {
        let brand = tray_icon(Shape::HollowCircle);
        for shape in ALL_SHAPES {
            let icon = tray_icon(shape);
            for y in 0..16 {
                for x in 0..16 {
                    if x < 9 || y < 9 {
                        assert_eq!(px(&icon, 16, x, y), px(&brand, 16, x, y));
                    }
                }
            }
            // Bright diagonal stroke, dark tile and transparent outside area.
            assert!(px(&icon, 16, 5, 5)[0] > 180);
            assert!(px(&icon, 16, 6, 1)[0] < 80);
            assert_eq!(px(&icon, 16, 15, 0), [0; 4]);
            assert_eq!(px(&icon, 16, 0, 15), [0; 4]);
            let Rgb(r, g, b) = palette::PAPER;
            assert_eq!(px(&icon, 16, 12, 9), [r, g, b, 255]);
        }
    }

    #[test]
    fn shapes_are_told_apart_by_more_than_color() {
        let n = 32;
        let alpha_mask =
            |s: Shape| -> Vec<bool> { render(s, n).chunks(4).map(|p| p[3] > 128).collect() };
        let masks: Vec<Vec<bool>> = ALL_SHAPES.iter().map(|s| alpha_mask(*s)).collect();
        for (i, a) in masks.iter().enumerate() {
            for b in &masks[i + 1..] {
                let diff = a.iter().zip(b).filter(|(x, y)| x != y).count();
                assert!(diff > 40, "outlines differ ({diff} px)");
            }
        }
        // Hollow circle: empty centre; shield: filled centre.
        assert_eq!(px(&render(Shape::HollowCircle, n), n, 16, 16)[3], 0);
        assert_eq!(px(&render(Shape::SolidShield, n), n, 16, 16)[3], 255);
        // Notched ring: the gap at the top right is empty, the left is not.
        let ring = render(Shape::NotchedRing, n);
        assert_eq!(px(&ring, n, 21, 4)[3], 0);
        assert!(px(&ring, n, 1, 16)[3] > 128);
        // Octagon: white bar in the middle, ochre above it.
        let oct = render(Shape::OctagonBar, n);
        assert_eq!(&px(&oct, n, 16, 16)[..3], &[0xFF, 0xFF, 0xFF]);
        let Rgb(r, g, b) = palette::OCHRE_RED;
        assert_eq!(px(&oct, n, 16, 8), [r, g, b, 255]);
    }

    #[test]
    fn transparent_colours_do_not_bleed_into_area_filtered_pixels() {
        let mut src = [255, 0, 0, 0].repeat((BRAND_SIZE * BRAND_SIZE) as usize);
        assert_eq!(tile_pixel(&src, 0, 0), [0; 4]);
        src[..4].copy_from_slice(&[0, 64, 255, 255]);
        // One opaque pixel covers 13² / 64² of the first output pixel.
        assert_eq!(tile_pixel(&src, 0, 0), [0, 64, 255, 11]);
        src[16..20].copy_from_slice(&[0, 64, 255, 255]);
        assert_eq!(tile_pixel(&src, 0, 0), [0, 64, 255, 20]);
    }

    #[test]
    fn tray_badges_keep_distinct_silhouettes_and_white_details() {
        let mut masks = std::collections::HashSet::new();
        let Rgb(r, g, b) = palette::PAPER;
        for shape in ALL_SHAPES {
            let icon = tray_icon(shape);
            let mut mask = Vec::new();
            for y in 10..15 {
                for x in 10..15 {
                    mask.push(px(&icon, 16, x, y) != [r, g, b, 255]);
                }
            }
            assert!(masks.insert(mask));
        }
        for x in 11..=13 {
            assert_eq!(px(&tray_icon(Shape::OctagonBar), 16, x, 12), [255; 4]);
        }
        assert_eq!(px(&tray_icon(Shape::WarningTriangle), 16, 12, 14), [255; 4]);
        assert_eq!(
            px(&tray_icon(Shape::NotchedRing), 16, 14, 11),
            [r, g, b, 255]
        );
    }

    #[test]
    fn colors_match_the_palette() {
        for s in ALL_SHAPES {
            let img = tray_icon(s);
            let Rgb(r, g, b) = s.color();
            assert!(
                img.chunks(4).any(|p| p == [r, g, b, 255]),
                "{s:?} uses its palette colour"
            );
        }
    }
}
