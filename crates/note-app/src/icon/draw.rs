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
    // The page fills the square, like a file icon, on a transparent background.
    let (pw, ph) = (s * 0.32, s * 0.42);
    let (pcx, pcy) = (s / 2.0, s / 2.0);
    let (right, top) = (pcx + pw, pcy - ph);
    let fold = s * 0.13;
    // A thin light outline keeps the black page visible on dark taskbars and docks.
    let edge = (s * 0.02).max(1.0);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let px = img.get_pixel_mut(x, y);
            let page_d = rounded_rect_sdf(fx, fy, pcx, pcy, pw, ph, s * 0.04);
            // Distance past the fold's diagonal, from (right - fold, top) to (right, top + fold).
            let beyond = ((fx - right) - (fy - top) + fold) * std::f32::consts::FRAC_1_SQRT_2;
            blend(px, [236, 236, 238], coverage(page_d - edge) * coverage(beyond - edge));
            // The page, its top-right corner folded down.
            let page = coverage(page_d);
            blend(px, [22, 22, 24], page * coverage(beyond));
            // The flap: the triangle just inside the diagonal.
            let flap = fx >= right - fold && fy <= top + fold && (fx - right + fold) <= (fy - top);
            if flap {
                blend(px, [120, 120, 124], page * coverage(beyond));
            }
            // Lines of text, the first one brightest.
            let lines = [(-0.30, 1.0, [255, 255, 255]), (-0.05, 1.2, [200, 200, 202]), (0.20, 1.2, [200, 200, 202]), (0.45, 0.75, [200, 200, 202])];
            for (dy, len, color) in lines {
                let (half_len, lcy) = (pw * len / 2.0, pcy + ph * dy);
                let lcx = pcx - pw * 0.6 + half_len;
                let d = rounded_rect_sdf(fx, fy, lcx, lcy, half_len, s * 0.022, s * 0.022);
                blend(px, color, coverage(d));
            }
        }
    }
    img
}
