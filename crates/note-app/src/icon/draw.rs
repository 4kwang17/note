//! Draws the app icon. Kept free of egui so `build.rs` can include it to make the Windows
//! `.ico`.

use image::{Rgba, RgbaImage};

/// Signed distance from `(x, y)` to a rounded rectangle centred at `(cx, cy)`.
fn rounded_rect_sdf(x: f32, y: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (x - cx).abs() - (hw - r);
    let qy = (y - cy).abs() - (hh - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

fn coverage(d: f32) -> f32 {
    (0.5 - d).clamp(0.0, 1.0)
}

fn blend(px: &mut Rgba<u8>, color: [u8; 3], alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    let a = alpha.clamp(0.0, 1.0);
    let base_a = px[3] as f32 / 255.0;
    let out_a = a + base_a * (1.0 - a);
    for i in 0..3 {
        let c = color[i] as f32 * a + px[i] as f32 * base_a * (1.0 - a);
        px[i] = if out_a > 0.0 { (c / out_a).round() as u8 } else { 0 };
    }
    px[3] = (out_a * 255.0).round() as u8;
}

/// The icon at `size`×`size` pixels.
pub fn render(size: u32) -> RgbaImage {
    let s = size as f32;
    let mut img = RgbaImage::from_pixel(size, size, Rgba([0, 0, 0, 0]));
    let (dark, paper, halo) = ([60, 60, 62], [242, 242, 242], [250, 250, 250]);
    // The page, its top-right corner cut off, on a transparent background like a file icon.
    let (left, right, top, bottom) = (s * 0.205, s * 0.865, s * 0.12, s * 0.895);
    let (pcx, pcy, pw, ph) = ((left + right) / 2.0, (top + bottom) / 2.0, (right - left) / 2.0, (bottom - top) / 2.0);
    let cut = s * 0.24;
    let outline = (s * 0.055).max(1.0);
    // A light rim around everything keeps the dark parts apart on dark taskbars, and the badge
    // apart from the page.
    let rim = (s * 0.045).max(1.0);
    let (ccx, ccy, cr) = (s * 0.26, s * 0.725, s * 0.195);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let px = img.get_pixel_mut(x, y);
            // Distance past the cut's diagonal, from (right - cut, top) to (right, top + cut).
            let beyond = ((fx - right) - (fy - top) + cut) * std::f32::consts::FRAC_1_SQRT_2;
            let page_d = rounded_rect_sdf(fx, fy, pcx, pcy, pw, ph, s * 0.02).max(beyond);
            let circle_d = ((fx - ccx).powi(2) + (fy - ccy).powi(2)).sqrt() - cr;
            blend(px, halo, coverage(page_d.min(circle_d) - rim));
            blend(px, dark, coverage(page_d));
            blend(px, paper, coverage(page_d + outline));
            // Lines of text: a short heading, then two lines the badge partly covers.
            for (lcy, len) in [(0.355, 0.165), (0.50, 0.35), (0.645, 0.35)] {
                let half_len = s * len / 2.0;
                let d = rounded_rect_sdf(fx, fy, s * 0.335 + half_len, s * lcy, half_len, s * 0.028, s * 0.006);
                blend(px, dark, coverage(d));
            }
            // The round badge at the bottom left.
            blend(px, halo, coverage(circle_d - rim));
            blend(px, dark, coverage(circle_d));
        }
    }
    img
}
