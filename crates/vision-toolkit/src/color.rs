//! Color models: hue, saturation and value of a pixel.

/// Hue (degrees, 0 up to 360), saturation and value (both 0 to 255) of an RGB pixel. The value
/// is the largest channel. A gray pixel has hue 0. The GPU kernel `color_threshold` computes
/// the same numbers in the same order, so the CPU reference and the GPU agree.
#[must_use]
pub fn rgb_to_hsv(red: u8, green: u8, blue: u8) -> (f32, f32, f32) {
    let (r, g, b) = (f32::from(red), f32::from(green), f32::from(blue));
    let top = r.max(g.max(b));
    let spread = top - r.min(g.min(b));
    let mut hue = 0.0;
    if spread > 0.0 {
        if top == r {
            hue = (g - b) / spread;
            if hue < 0.0 {
                hue += 6.0;
            }
        } else if top == g {
            hue = (b - r) / spread + 2.0;
        } else {
            hue = (r - g) / spread + 4.0;
        }
        hue *= 60.0;
    }
    let saturation = if top > 0.0 { spread / top * 255.0 } else { 0.0 };
    (hue, saturation, top)
}

/// CIE L*a*b* (D65 white) of an sRGB color given as 0 to 255 values, which may be fractions
/// (a mean). Distances between two Lab colors are what a person calls how different they look.
#[must_use]
pub fn rgb_to_lab(red: f64, green: f64, blue: f64) -> [f64; 3] {
    let linear = |value: f64| {
        let unit = (value / 255.0).clamp(0.0, 1.0);
        if unit <= 0.040_45 {
            unit / 12.92
        } else {
            ((unit + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (linear(red), linear(green), linear(blue));
    let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175_0 * b;
    let z = (0.019_333_9 * r + 0.119_192_0 * g + 0.950_304_1 * b) / 1.088_83;
    let lift = |t: f64| {
        if t > 216.0 / 24_389.0 {
            t.cbrt()
        } else {
            (24_389.0 / 27.0 * t + 16.0) / 116.0
        }
    };
    let (fx, fy, fz) = (lift(x), lift(y), lift(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// The CIE76 color difference (delta E) between two sRGB colors of 0 to 255 values: the straight
/// distance of their Lab colors. About 1 is the least a trained eye sees; 2 to 10 is a small
/// difference seen at a glance.
#[must_use]
pub fn delta_e(first: [f64; 3], second: [f64; 3]) -> f64 {
    let a = rgb_to_lab(first[0], first[1], first[2]);
    let b = rgb_to_lab(second[0], second[1], second[2]);
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_primary_colors_have_their_hues() {
        assert_eq!(rgb_to_hsv(255, 0, 0), (0.0, 255.0, 255.0));
        assert_eq!(rgb_to_hsv(0, 255, 0), (120.0, 255.0, 255.0));
        assert_eq!(rgb_to_hsv(0, 0, 255), (240.0, 255.0, 255.0));
        assert_eq!(rgb_to_hsv(255, 255, 0), (60.0, 255.0, 255.0));
        assert_eq!(rgb_to_hsv(255, 0, 255), (300.0, 255.0, 255.0));
    }

    #[test]
    fn gray_has_no_saturation_and_black_has_no_value() {
        assert_eq!(rgb_to_hsv(100, 100, 100), (0.0, 0.0, 100.0));
        assert_eq!(rgb_to_hsv(0, 0, 0), (0.0, 0.0, 0.0));
    }

    #[test]
    fn a_half_saturated_orange() {
        // 200, 100, 50: hue 20 degrees, saturation 150 / 200 of 255, value 200.
        let (hue, saturation, value) = rgb_to_hsv(200, 100, 50);
        assert_eq!((hue, value), (20.0, 200.0));
        assert!((saturation - 191.25).abs() < 0.001);
    }

    #[test]
    fn lab_of_known_colors() {
        // Published values for sRGB under D65.
        let close = |lab: [f64; 3], want: [f64; 3]| {
            lab.iter()
                .zip(want)
                .all(|(got, want)| (got - want).abs() < 0.05)
        };
        assert!(close(rgb_to_lab(255.0, 255.0, 255.0), [100.0, 0.0, 0.0]));
        assert!(close(rgb_to_lab(0.0, 0.0, 0.0), [0.0, 0.0, 0.0]));
        assert!(close(rgb_to_lab(255.0, 0.0, 0.0), [53.24, 80.09, 67.20]));
        assert!(close(rgb_to_lab(0.0, 255.0, 0.0), [87.73, -86.18, 83.18]));
        assert!(close(rgb_to_lab(0.0, 0.0, 255.0), [32.30, 79.19, -107.86]));
    }

    #[test]
    fn delta_e_is_zero_for_equal_colors_and_large_between_red_and_white() {
        assert_eq!(delta_e([10.0, 20.0, 30.0], [10.0, 20.0, 30.0]), 0.0);
        // sqrt((100 - 53.24)^2 + 80.09^2 + 67.20^2)
        assert!((delta_e([255.0, 0.0, 0.0], [255.0, 255.0, 255.0]) - 114.53).abs() < 0.1);
    }
}
