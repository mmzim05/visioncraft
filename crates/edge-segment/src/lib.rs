//! Edge learning for segmentation: which pixels are the thing and which are background.
//!
//! Every pixel gets four fixed features: its grey level, the mean and the spread of the grey
//! levels in the 7 by 7 window around it, and the strength of the step to its neighbours. The
//! head is two Gaussians with independent features, one for the pixels the user marked as the
//! thing and one for the rest, fitted from a few pictures with masks. A pixel goes to the class
//! with the higher likelihood. No weights are learned beyond those means and variances, so a
//! fit takes milliseconds in the studio and the model fits in a text parameter.
//!
//! This is the Edge mode of the segment node. The Deep mode needs a trained network.

use base64::Engine;
pub use holdout::Holdout;
use image::{GrayImage, Luma};
use serde::{Deserialize, Serialize};

/// The version of the feature extractor. A model made with another version is refused.
pub const EXTRACTOR_VERSION: u32 = 1;
/// Half the side of the window the local features look at.
const HALF: i64 = 3;
/// The number of features of a pixel.
const FEATURES: usize = 4;

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum SegmentError {
    /// There is nothing usable to learn from.
    #[error("{0}")]
    Training(String),
    /// The model text is not a model this version reads.
    #[error("the model cannot be read: {0}")]
    Model(String),
}

/// A Gaussian with independent features.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gaussian {
    /// The mean of each feature.
    pub mean: [f64; FEATURES],
    /// The variance of each feature, never zero.
    pub variance: [f64; FEATURES],
}

/// A fitted segmenter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// Always `segment`.
    pub task: String,
    /// Always `edge`.
    pub mode: String,
    /// The version of the feature extractor.
    pub extractor: u32,
    /// The pixels of the thing.
    pub thing: Gaussian,
    /// The other pixels.
    pub background: Gaussian,
    /// How many pixels each side was fitted from, `(thing, background)`.
    pub samples: (u64, u64),
}

/// The features of every pixel, row by row.
fn features(picture: &GrayImage) -> Vec<[f64; FEATURES]> {
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let at = |x: usize, y: usize| f64::from(picture.as_raw()[y * width + x]);
    // Prefix sums of the grey level and of its square, for the window mean and spread.
    let stride = width + 1;
    let mut sum = vec![0.0_f64; stride * (height + 1)];
    let mut square = vec![0.0_f64; stride * (height + 1)];
    for y in 0..height {
        for x in 0..width {
            let value = at(x, y);
            let index = (y + 1) * stride + x + 1;
            sum[index] = value + sum[index - 1] + sum[index - stride] - sum[index - stride - 1];
            square[index] = value * value + square[index - 1] + square[index - stride]
                - square[index - stride - 1];
        }
    }
    let window = |table: &[f64], x: usize, y: usize| {
        let (x0, y0) = (
            (x as i64 - HALF).max(0) as usize,
            (y as i64 - HALF).max(0) as usize,
        );
        let (x1, y1) = (
            (x as i64 + HALF + 1).min(width as i64) as usize,
            (y as i64 + HALF + 1).min(height as i64) as usize,
        );
        let total = table[y1 * stride + x1] - table[y0 * stride + x1] - table[y1 * stride + x0]
            + table[y0 * stride + x0];
        (total, ((x1 - x0) * (y1 - y0)) as f64)
    };
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let (total, count) = window(&sum, x, y);
            let (total_square, _) = window(&square, x, y);
            let mean = total / count;
            let spread = (total_square / count - mean * mean).max(0.0).sqrt();
            let here = at(x, y);
            let step = (at((x + 1).min(width - 1), y) - here)
                .abs()
                .max((at(x, (y + 1).min(height - 1)) - here).abs());
            out.push([here, mean, spread, step]);
        }
    }
    out
}

fn fit(rows: &[[f64; FEATURES]]) -> Gaussian {
    let count = rows.len() as f64;
    let mut mean = [0.0; FEATURES];
    for row in rows {
        for (sum, value) in mean.iter_mut().zip(row) {
            *sum += value / count;
        }
    }
    let mut variance = [0.0; FEATURES];
    for row in rows {
        for ((sum, value), centre) in variance.iter_mut().zip(row).zip(&mean) {
            *sum += (value - centre).powi(2) / count;
        }
    }
    // A floor, so a feature that never changes in the examples does not rule out everything.
    Gaussian {
        mean,
        variance: variance.map(|v| v.max(1.0)),
    }
}

fn log_likelihood(gaussian: &Gaussian, row: &[f64; FEATURES]) -> f64 {
    (0..FEATURES)
        .map(|i| {
            let (m, v) = (gaussian.mean[i], gaussian.variance[i]);
            -0.5 * ((row[i] - m).powi(2) / v + v.ln())
        })
        .sum()
}

/// Fits a model from pictures and masks of the same size. A mask pixel above 127 is the thing.
///
/// # Errors
///
/// No pictures, a mask of another size, or a side with no pixels.
pub fn train(examples: &[(GrayImage, GrayImage)]) -> Result<Model, SegmentError> {
    let (mut thing, mut background) = (Vec::new(), Vec::new());
    for (picture, mask) in examples {
        if picture.dimensions() != mask.dimensions() {
            return Err(SegmentError::Training(
                "a mask has another size than its picture".to_owned(),
            ));
        }
        for (row, label) in features(picture).into_iter().zip(mask.pixels()) {
            if label.0[0] > 127 {
                thing.push(row);
            } else {
                background.push(row);
            }
        }
    }
    if thing.is_empty() || background.is_empty() {
        return Err(SegmentError::Training(
            "the masks need pixels of the thing and pixels of the background".to_owned(),
        ));
    }
    Ok(Model {
        task: "segment".to_owned(),
        mode: "edge".to_owned(),
        extractor: EXTRACTOR_VERSION,
        samples: (thing.len() as u64, background.len() as u64),
        thing: fit(&thing),
        background: fit(&background),
    })
}

/// One example that was held out, and what the first fit found in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Checked {
    /// Which example it is, by index.
    pub example: usize,
    /// The mask that was found: 255 where the thing is, 0 elsewhere.
    pub found: GrayImage,
    /// Overlap of the found thing with the marked thing in this picture, 0 to 1.
    pub overlap: f64,
}

/// How a model did on pictures it was not fitted from.
#[derive(Clone, Debug, PartialEq)]
pub struct Validation {
    /// Every example held out, in the order they were given.
    pub checked: Vec<Checked>,
    /// The share of pixels with the right label, 0 to 1.
    pub accuracy: f64,
    /// Overlap of the found thing with the marked thing (intersection over union), 0 to 1.
    pub overlap: f64,
}

/// Fits a model on all the examples, and checks it first on a split: the examples `holdout` draws
/// are held out of a first fit, which is then asked about them. `None` when there are too few
/// examples to hold one out, or the rest has no pixels of one side.
///
/// # Errors
///
/// As [`train`].
pub fn train_validated(
    examples: &[(GrayImage, GrayImage)],
    holdout: Holdout,
) -> Result<(Model, Option<Validation>), SegmentError> {
    let model = train(examples)?;
    let Some(split) = holdout.split(examples.len()) else {
        return Ok((model, None));
    };
    let kept: Vec<(GrayImage, GrayImage)> = split
        .fitted
        .iter()
        .map(|&index| examples[index].clone())
        .collect();
    let Ok(first) = train(&kept) else {
        return Ok((model, None));
    };
    // A share of nothing is whole: no thing marked and none found is a perfect answer.
    let ratio = |part: u64, whole: u64| {
        if whole == 0 {
            1.0
        } else {
            part as f64 / whole as f64
        }
    };
    let (mut same, mut all, mut both, mut either) = (0u64, 0u64, 0u64, 0u64);
    let mut checked = Vec::with_capacity(split.held.len());
    for &index in &split.held {
        let (picture, truth) = &examples[index];
        let found = first.segment(picture);
        let (mut both_here, mut either_here) = (0u64, 0u64);
        for (a, b) in found.pixels().zip(truth.pixels()) {
            let (a, b) = (a.0[0] > 127, b.0[0] > 127);
            all += 1;
            same += u64::from(a == b);
            both_here += u64::from(a && b);
            either_here += u64::from(a || b);
        }
        both += both_here;
        either += either_here;
        checked.push(Checked {
            example: index,
            found,
            overlap: ratio(both_here, either_here),
        });
    }
    Ok((
        model,
        Some(Validation {
            checked,
            accuracy: ratio(same, all),
            overlap: ratio(both, either),
        }),
    ))
}

impl Model {
    /// The mask of a picture: 255 where the pixel is the thing, 0 elsewhere.
    #[must_use]
    pub fn segment(&self, picture: &GrayImage) -> GrayImage {
        let rows = features(picture);
        GrayImage::from_fn(picture.width(), picture.height(), |x, y| {
            let row = &rows[y as usize * picture.width() as usize + x as usize];
            let is_thing = log_likelihood(&self.thing, row) > log_likelihood(&self.background, row);
            Luma([if is_thing { 255 } else { 0 }])
        })
    }

    /// The model as text: base64 of its JSON, so it fits a text parameter.
    #[must_use]
    pub fn to_text(&self) -> String {
        base64::engine::general_purpose::STANDARD
            .encode(serde_json::to_vec(self).unwrap_or_default())
    }

    /// The model written by [`Model::to_text`].
    ///
    /// # Errors
    ///
    /// The text is not a model, or it was made with another feature extractor.
    pub fn from_text(text: &str) -> Result<Self, SegmentError> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .map_err(|error| SegmentError::Model(error.to_string()))?;
        let model: Self = serde_json::from_slice(&bytes)
            .map_err(|error| SegmentError::Model(error.to_string()))?;
        if model.task != "segment" || model.mode != "edge" {
            return Err(SegmentError::Model(format!(
                "this is a {} model in {} mode",
                model.task, model.mode
            )));
        }
        if model.extractor != EXTRACTOR_VERSION {
            return Err(SegmentError::Model(format!(
                "it was made with feature extractor {}, this version has {EXTRACTOR_VERSION}",
                model.extractor
            )));
        }
        Ok(model)
    }
}
