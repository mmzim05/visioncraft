//! Edge learning for classification: a few pictures per class are enough.
//!
//! The feature extractor is fixed and has no learned weights: the picture is cut to grey, shrunk
//! to a small square with an area filter, and normalised (mean zero, unit spread) so a change of
//! overall brightness or contrast does not count; a 16-bin histogram of the grey levels is added
//! so classes that differ only in tone are told apart, and a histogram of the steps between neighbouring pixels (the texture: smooth paper or a busy board). The head is one prototype per class: the
//! mean of the features of its pictures. A picture goes to the class with the nearest prototype.
//!
//! Fitting takes milliseconds and happens in the studio. The result is a [`Model`]: a readable
//! JSON header (task, mode, version, classes, how many pictures each class had and the hashes of
//! those pictures) that also carries the prototypes. [`Model::to_text`] writes it as text, so it
//! can sit in a parameter of the node and travel in the package with the program.
//!
//! This is the Edge mode of the classify node (see `docs/DESIGN.md`). The Deep mode needs a
//! trained network and is a separate model.

use base64::Engine;
use image::GrayImage;
use image::imageops::FilterType;
use serde::{Deserialize, Serialize};

/// The side of the shrunk picture.
const SIDE: u32 = 24;
/// The number of grey-level bins.
const BINS: usize = 16;
/// The number of bins of the histogram of local contrast (how strong the edges are).
const EDGE_BINS: usize = 12;
/// How much the histogram counts against the shape, so neither side drowns the other.
const HISTOGRAM_WEIGHT: f32 = 4.0;
/// The version of the feature extractor. A model made with another version is refused.
pub const EXTRACTOR_VERSION: u32 = 1;

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum ClassifyError {
    /// There is nothing to learn from.
    #[error("{0}")]
    Training(String),
    /// The model text is not a model this version reads.
    #[error("the model cannot be read: {0}")]
    Model(String),
}

/// One class of a model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Class {
    /// The class name.
    pub name: String,
    /// How many pictures it was fitted from.
    pub samples: usize,
    /// The hashes of those pictures (SHA-256, hex), when they came from a library.
    pub lineage: Vec<String>,
    /// The prototype: the mean features.
    pub prototype: Vec<f32>,
}

/// A fitted classifier.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// Always `classify`.
    pub task: String,
    /// Always `edge`.
    pub mode: String,
    /// The version of the feature extractor.
    pub extractor: u32,
    /// The classes.
    pub classes: Vec<Class>,
}

/// What a picture was classified as.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    /// The name of the nearest class.
    pub class: String,
    /// How clearly it is that class, from 0 (as near to another class) to 1 (only that class is
    /// near).
    pub confidence: f64,
    /// The distance to every class, in the order of the model's classes.
    pub distances: Vec<f64>,
}

/// The features of a picture.
fn features(picture: &GrayImage) -> Vec<f32> {
    let small = image::imageops::resize(picture, SIDE, SIDE, FilterType::Triangle);
    let values: Vec<f32> = small.pixels().map(|pixel| f32::from(pixel.0[0])).collect();
    let mean = values.iter().sum::<f32>() / values.len() as f32;
    let spread = (values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / values.len() as f32)
        .sqrt()
        .max(1.0);
    // Divided by the side so the shape, which has hundreds of numbers, weighs about as much as
    // each histogram.
    let mut out: Vec<f32> = values
        .iter()
        .map(|v| (v - mean) / spread / SIDE as f32)
        .collect();
    let mut bins = [0.0_f32; BINS];
    for pixel in picture.pixels() {
        bins[usize::from(pixel.0[0]) * BINS / 256] += 1.0;
    }
    let total = picture.pixels().len().max(1) as f32;
    out.extend(bins.iter().map(|count| HISTOGRAM_WEIGHT * count / total));
    // Texture: how strong the steps between neighbouring pixels are, in bins that double.
    let mut steps = [0.0_f32; EDGE_BINS];
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let raw = picture.as_raw();
    let mut counted = 0.0_f32;
    for y in 0..height.saturating_sub(1) {
        for x in 0..width.saturating_sub(1) {
            let here = i32::from(raw[y * width + x]);
            let step = (i32::from(raw[y * width + x + 1]) - here)
                .abs()
                .max((i32::from(raw[(y + 1) * width + x]) - here).abs());
            let bin = (32 - (step as u32).leading_zeros()) as usize;
            steps[bin.min(EDGE_BINS - 1)] += 1.0;
            counted += 1.0;
        }
    }
    out.extend(
        steps
            .iter()
            .map(|count| HISTOGRAM_WEIGHT * count / counted.max(1.0)),
    );
    out
}

fn distance(a: &[f32], b: &[f32]) -> f64 {
    let sum: f32 = a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum();
    f64::from(sum).sqrt()
}

/// One class to learn from: its name and its pictures, each with an optional hash for the lineage.
pub struct Examples<'a> {
    /// The class name.
    pub name: &'a str,
    /// The pictures, each with the hash it has in the library (hex), if any.
    pub pictures: Vec<(GrayImage, Option<String>)>,
}

/// How a model did on pictures it was not fitted from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Validation {
    /// Per class: its name, the pictures held out and how many of them were right.
    pub per_class: Vec<(String, usize, usize)>,
    /// The held-out pictures that were classified wrong: the class they belong to, their hash in
    /// the library (when they have one) and the class they were taken for.
    pub wrong: Vec<(String, Option<String>, String)>,
}

impl Validation {
    /// All the pictures held out.
    #[must_use]
    pub fn held_out(&self) -> usize {
        self.per_class.iter().map(|(_, held, _)| held).sum()
    }

    /// How many of them were classified right.
    #[must_use]
    pub fn correct(&self) -> usize {
        self.per_class.iter().map(|(_, _, right)| right).sum()
    }
}

/// Fits a model on all the pictures, and checks it first on a split: in each class every fifth
/// picture is held out of a first fit, which is then asked about those pictures. The answer is
/// `None` when a class has fewer than five pictures, since there is nothing to hold out.
///
/// # Errors
///
/// As [`train`].
pub fn train_validated(
    classes: &[Examples<'_>],
) -> Result<(Model, Option<Validation>), ClassifyError> {
    let model = train(classes)?;
    if classes.iter().any(|class| class.pictures.len() < 5) {
        return Ok((model, None));
    }
    let kept: Vec<Examples<'_>> = classes
        .iter()
        .map(|class| Examples {
            name: class.name,
            pictures: class
                .pictures
                .iter()
                .enumerate()
                .filter(|(index, _)| index % 5 != 4)
                .map(|(_, picture)| picture.clone())
                .collect(),
        })
        .collect();
    let first = train(&kept)?;
    let mut wrong = Vec::new();
    let per_class = classes
        .iter()
        .map(|class| {
            let (mut held, mut right) = (0, 0);
            for (_, (picture, hash)) in class
                .pictures
                .iter()
                .enumerate()
                .filter(|(index, _)| index % 5 == 4)
            {
                held += 1;
                let taken_for = first.classify(picture).class;
                if taken_for == class.name {
                    right += 1;
                } else {
                    wrong.push((class.name.to_owned(), hash.clone(), taken_for));
                }
            }
            (class.name.to_owned(), held, right)
        })
        .collect();
    Ok((model, Some(Validation { per_class, wrong })))
}

/// Fits a model.
///
/// # Errors
///
/// Fewer than two classes, a class with no pictures, a repeated or empty class name.
pub fn train(classes: &[Examples<'_>]) -> Result<Model, ClassifyError> {
    if classes.len() < 2 {
        return Err(ClassifyError::Training(
            "a classifier needs at least two classes".to_owned(),
        ));
    }
    let mut fitted: Vec<Class> = Vec::new();
    for class in classes {
        if class.name.trim().is_empty() {
            return Err(ClassifyError::Training(
                "a class name cannot be empty".to_owned(),
            ));
        }
        if fitted.iter().any(|done| done.name == class.name) {
            return Err(ClassifyError::Training(format!(
                "the class '{}' is given twice",
                class.name
            )));
        }
        if class.pictures.is_empty() {
            return Err(ClassifyError::Training(format!(
                "the class '{}' has no pictures",
                class.name
            )));
        }
        let all: Vec<Vec<f32>> = class
            .pictures
            .iter()
            .map(|(picture, _)| features(picture))
            .collect();
        let mut prototype = vec![0.0_f32; all[0].len()];
        for one in &all {
            for (sum, value) in prototype.iter_mut().zip(one) {
                *sum += value / all.len() as f32;
            }
        }
        fitted.push(Class {
            name: class.name.to_owned(),
            samples: all.len(),
            lineage: class
                .pictures
                .iter()
                .filter_map(|(_, hash)| hash.clone())
                .collect(),
            prototype,
        });
    }
    Ok(Model {
        task: "classify".to_owned(),
        mode: "edge".to_owned(),
        extractor: EXTRACTOR_VERSION,
        classes: fitted,
    })
}

impl Model {
    /// Classifies a picture.
    #[must_use]
    pub fn classify(&self, picture: &GrayImage) -> Verdict {
        let wanted = features(picture);
        let distances: Vec<f64> = self
            .classes
            .iter()
            .map(|class| distance(&class.prototype, &wanted))
            .collect();
        let mut order: Vec<usize> = (0..distances.len()).collect();
        order.sort_by(|a, b| distances[*a].total_cmp(&distances[*b]));
        let best = order[0];
        let confidence = match order.get(1) {
            Some(second) => {
                let (near, far) = (distances[best], distances[*second]);
                if far <= 0.0 { 0.0 } else { 1.0 - near / far }
            }
            None => 1.0,
        };
        Verdict {
            class: self.classes[best].name.clone(),
            confidence,
            distances,
        }
    }

    /// The model as text: base64 of its JSON, so it fits a text parameter.
    ///
    /// # Panics
    ///
    /// Never in practice: the model is plain data.
    #[must_use]
    pub fn to_text(&self) -> String {
        let json = serde_json::to_vec(self).unwrap_or_default();
        base64::engine::general_purpose::STANDARD.encode(json)
    }

    /// The model written by [`Model::to_text`].
    ///
    /// # Errors
    ///
    /// The text is not a model, or it was made with another feature extractor.
    pub fn from_text(text: &str) -> Result<Self, ClassifyError> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(text.trim())
            .map_err(|error| ClassifyError::Model(error.to_string()))?;
        let model: Self = serde_json::from_slice(&bytes)
            .map_err(|error| ClassifyError::Model(error.to_string()))?;
        if model.task != "classify" || model.mode != "edge" {
            return Err(ClassifyError::Model(format!(
                "this is a {} model in {} mode",
                model.task, model.mode
            )));
        }
        if model.extractor != EXTRACTOR_VERSION {
            return Err(ClassifyError::Model(format!(
                "it was made with feature extractor {}, this version has {EXTRACTOR_VERSION}",
                model.extractor
            )));
        }
        let length = SIDE as usize * SIDE as usize + BINS + EDGE_BINS;
        if model.classes.len() < 2
            || model
                .classes
                .iter()
                .any(|class| class.prototype.len() != length)
        {
            return Err(ClassifyError::Model(
                "the classes or their prototypes are not valid".to_owned(),
            ));
        }
        Ok(model)
    }
}
