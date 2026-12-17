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
}
