//! Things computed from a gray-value histogram: Otsu's threshold and histogram equalization.

/// The gray level that best separates dark from light pixels (Otsu's method): the level that
/// maximises the variance between the two classes. Pixels at or below it are the dark class.
///
/// `histogram` counts the pixels of each gray value. Gives the same level as the CPU threshold
/// tool, which uses `imageproc`.
#[must_use]
pub fn otsu_from_histogram(histogram: &[u32; 256]) -> u8 {
    let total_weight: u32 = histogram.iter().sum();
    let total_sum = histogram
        .iter()
        .enumerate()
        .fold(0_f64, |sum, (level, count)| {
            sum + f64::from(level as u32 * count)
        });
    let mut background_sum = 0_f64;
    let mut background_weight = 0_u32;
    let mut largest = 0_f64;
    let mut best = 0_u8;
    for (level, count) in histogram.iter().enumerate() {
        background_weight += count;
        if background_weight == 0 {
            continue;
        }
        let foreground_weight = total_weight - background_weight;
        if foreground_weight == 0 {
            break;
        }
        background_sum += f64::from(level as u32 * count);
        let foreground_sum = total_sum - background_sum;
        let background_mean = background_sum / f64::from(background_weight);
        let foreground_mean = foreground_sum / f64::from(foreground_weight);
        let variance = f64::from(background_weight)
            * f64::from(foreground_weight)
            * (background_mean - foreground_mean).powi(2);
        if variance > largest {
            largest = variance;
            best = level as u8;
        }
    }
    best
}

/// The lookup table that equalizes a histogram: each gray value maps to its share of the
/// pixels at or below it, scaled to 0 to 255 and cut to a whole number. The same table as the
/// CPU equalize tool, which uses `imageproc`.
#[must_use]
pub fn equalize_lut(histogram: &[u32; 256]) -> [u8; 256] {
    let mut table = [0_u8; 256];
    let mut cumulative = 0_u32;
    let total: u32 = histogram.iter().sum();
    for (slot, count) in table.iter_mut().zip(histogram) {
        cumulative += count;
        let fraction = cumulative as f32 / total as f32;
        *slot = f32::min(255.0, 255.0 * fraction) as u8;
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_clusters_split_between_them() {
        let mut histogram = [0_u32; 256];
        histogram[40] = 500;
        histogram[200] = 300;
        let level = otsu_from_histogram(&histogram);
        assert!((40..200).contains(&level), "{level}");
    }

    #[test]
    fn equalizing_spreads_a_narrow_histogram() {
        let mut histogram = [0_u32; 256];
        histogram[100] = 50;
        histogram[110] = 50;
        let table = equalize_lut(&histogram);
        assert_eq!(table[100], 127);
        assert_eq!(table[110], 255);
        assert_eq!(table[0], 0);
    }

    #[test]
    fn a_flat_picture_has_level_zero() {
        let mut histogram = [0_u32; 256];
        histogram[90] = 100;
        assert_eq!(otsu_from_histogram(&histogram), 0);
    }
}
