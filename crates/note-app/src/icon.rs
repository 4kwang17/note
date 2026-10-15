//! The app icon, drawn in code: a white page with a folded corner and lines of text on a
//! charcoal rounded square (macOS proportions).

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
    // Background: the macOS icon grid leaves ~10% margin around an 80% squircle-ish square.
    let (c, half, radius) = (s / 2.0, s * 0.40, s * 0.09);
    // Page.
    let (pw, ph) = (s * 0.23, s * 0.29);
    let (pcx, pcy) = (c, c + s * 0.005);
    let fold = s * 0.075;
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let px = img.get_pixel_mut(x, y);
            // Background with a soft vertical gradient.
            let bg = coverage(rounded_rect_sdf(fx, fy, c, c, half, half, radius));
            let t = ((fy - (c - half)) / (2.0 * half)).clamp(0.0, 1.0);
            let shade = (52.0 - 24.0 * t) as u8;
            blend(px, [shade, shade, shade + 2], bg);
            // Page with its top-right corner folded down.
            let (right, top) = (pcx + pw, pcy - ph);
            let page = coverage(rounded_rect_sdf(fx, fy, pcx, pcy, pw, ph, s * 0.02));
            // Distance past the fold's diagonal, from (right - fold, top) to (right, top + fold).
            let beyond = ((fx - right) - (fy - top) + fold) * std::f32::consts::FRAC_1_SQRT_2;
            blend(px, [250, 250, 248], page * coverage(beyond));
            // The flap: the triangle just inside the diagonal.
            let flap = fx >= right - fold && fy <= top + fold && (fx - right + fold) <= (fy - top);
            if flap {
                blend(px, [214, 214, 208], coverage(-beyond - 0.5).max(0.0) * bg);
            }
            // Lines of text, the first one accented.
            let lines = [(-0.13, 0.30, [37, 99, 235]), (-0.04, 0.34, [60, 60, 60]), (0.05, 0.34, [60, 60, 60]), (0.14, 0.22, [60, 60, 60])];
            for (dy, len, color) in lines {
                let lcy = pcy + s * dy;
                let lcx = pcx - pw * 0.62 + s * len / 2.0;
                let d = rounded_rect_sdf(fx, fy, lcx, lcy, s * len / 2.0, s * 0.012, s * 0.012);
                blend(px, color, coverage(d));
            }
        }
    }
    img
}

/// The window icon.
pub fn icon_data() -> egui::IconData {
    let img = render(256);
    egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() }
}

#[cfg(test)]
mod tests {
    #[test]
    fn renders_opaque_centre_and_transparent_corners() {
        let img = super::render(64);
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        assert_eq!(img.get_pixel(32, 32)[3], 255);
    }
}
