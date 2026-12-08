//! Otsu's threshold from a histogram.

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
    fn a_flat_picture_has_level_zero() {
        let mut histogram = [0_u32; 256];
        histogram[90] = 100;
        assert_eq!(otsu_from_histogram(&histogram), 0);
    }
}
