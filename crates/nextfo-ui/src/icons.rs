//! The state marks, drawn in code (no image files): one rasterizer used for
//! the five 16×16 tray icons and the larger mark in the window.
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

/// A 16×16 tray icon.
pub fn tray_icon(shape: Shape) -> Vec<u8> {
    render(shape, TRAY_SIZE)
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
