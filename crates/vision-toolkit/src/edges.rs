use image::GrayImage;
use rayon::prelude::*;
use tool_api::{ParamSpec, Params, Point, Rect, Region, ToolError};

/// Which brightness steps count as edges, looking along the scan direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Polarity {
    /// Dark to bright and bright to dark.
    Any,
    /// Dark to bright.
    Rising,
    /// Bright to dark.
    Falling,
}

/// Which edge a scan line reports when it finds several.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The first edge along the scan direction.
    First,
    /// The last edge.
    Last,
    /// The edge with the largest step.
    Strongest,
}

impl Polarity {
    /// Reads the name a tool parameter uses: `any`, `rising` or `falling`.
    pub fn from_name(name: &str) -> Self {
        match name {
            "rising" => Self::Rising,
            "falling" => Self::Falling,
            _ => Self::Any,
        }
    }
}

impl Pick {
    /// Reads the name a tool parameter uses: `first`, `last` or `strongest`.
    pub fn from_name(name: &str) -> Self {
        match name {
            "last" => Self::Last,
            "strongest" => Self::Strongest,
            _ => Self::First,
        }
    }
}

/// The rectangle of a region, for tools that scan inside a rotated rectangle.
pub fn rect_of(region: &Region) -> Result<Rect, ToolError> {
    match region {
        Region::Rect(rect) => Ok(*rect),
        _ => Err(ToolError::Failed(
            "this tool needs a rectangle as its region".to_owned(),
        )),
    }
}

/// The center and radii of a ring region, for tools that scan outward from a center.
pub fn ring_of(region: &Region) -> Result<(Point, f64, f64), ToolError> {
    match region {
        Region::Ring {
            center,
            inner_radius,
            outer_radius,
        } => Ok((*center, *inner_radius, *outer_radius)),
        _ => Err(ToolError::Failed(
            "this tool needs a ring as its region".to_owned(),
        )),
    }
}

/// An edge found in a one-dimensional profile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfileEdge {
    /// Distance from the start of the scan, in pixels, with sub-pixel accuracy.
    pub position: f64,
    /// Size of the brightness step.
    pub strength: f64,
    /// Whether brightness rises along the scan.
    pub rising: bool,
}

/// The brightness at an image coordinate, interpolated between pixel centers. Coordinates
/// outside the image take the nearest edge pixel.
pub fn sample(gray: &GrayImage, x: f64, y: f64) -> f64 {
    let (width, height) = gray.dimensions();
    let fx = (x - 0.5).clamp(0.0, f64::from(width.saturating_sub(1)));
    let fy = (y - 0.5).clamp(0.0, f64::from(height.saturating_sub(1)));
    let (x0, y0) = (fx.floor() as u32, fy.floor() as u32);
    let (x1, y1) = (
        (x0 + 1).min(width.saturating_sub(1)),
        (y0 + 1).min(height.saturating_sub(1)),
    );
    let (tx, ty) = (fx - f64::from(x0), fy - f64::from(y0));
    let at = |px: u32, py: u32| f64::from(gray.get_pixel(px, py).0[0]);
    let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
    let bottom = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
    top * (1.0 - ty) + bottom * ty
}

/// Samples brightness along a line from `start` to `end`, one sample per pixel of length.
pub fn profile_along(gray: &GrayImage, start: Point, end: Point) -> Vec<f64> {
    let length = start.distance_to(end);
    let count = (length.ceil() as usize).max(2);
    (0..count)
        .map(|i| {
            let t = (i as f64 + 0.5) / count as f64;
            sample(
                gray,
                start.x + (end.x - start.x) * t,
                start.y + (end.y - start.y) * t,
            )
        })
        .collect()
}

/// Finds edges in a profile: places where the smoothed slope is a local extreme at least
/// `contrast` high. `smoothing` is the half window in samples. Positions are in profile
/// samples scaled by `step`, the distance between samples.
pub fn find_edges(
    profile: &[f64],
    smoothing: usize,
    contrast: f64,
    polarity: Polarity,
    step: f64,
) -> Vec<ProfileEdge> {
    let k = smoothing.max(1);
    if profile.len() < 2 * k + 3 {
        return Vec::new();
    }
    let slope = |i: usize| {
        (1..=k)
            .map(|j| profile[i + j] - profile[i - j])
            .sum::<f64>()
            / k as f64
    };
    let range = k..profile.len() - k;
    let slopes: Vec<f64> = range.clone().map(slope).collect();
    let mut edges = Vec::new();
    for index in 1..slopes.len().saturating_sub(1) {
        let (before, here, after) = (
            slopes[index - 1].abs(),
            slopes[index].abs(),
            slopes[index + 1].abs(),
        );
        if here < contrast || here <= before || here < after {
            continue;
        }
        let rising = slopes[index] > 0.0;
        if matches!(
            (polarity, rising),
            (Polarity::Rising, false) | (Polarity::Falling, true)
        ) {
            continue;
        }
        let curvature = before - 2.0 * here + after;
        let offset = if curvature.abs() > 1e-12 {
            0.5 * (before - after) / curvature
        } else {
            0.0
        };
        let sample_index = (index + k) as f64 + offset;
        edges.push(ProfileEdge {
            position: (sample_index + 0.5) * step,
            strength: here,
            rising,
        });
    }
    edges
}

/// Picks one edge from those found on a scan line.
pub fn pick_edge(edges: &[ProfileEdge], pick: Pick) -> Option<ProfileEdge> {
    match pick {
        Pick::First => edges.first().copied(),
        Pick::Last => edges.last().copied(),
        Pick::Strongest => edges
            .iter()
            .copied()
            .max_by(|a, b| a.strength.total_cmp(&b.strength)),
    }
}

/// The three vectors of a rotated rectangle: its own top-left corner, one pixel along its
/// own x axis, and one pixel along its own y axis.
pub fn rect_axes(rect: &Rect) -> (Point, Point, Point) {
    let corners = rect.corners();
    let unit = |from: Point, to: Point, length: f64| {
        Point::new(
            (to.x - from.x) / length.max(f64::EPSILON),
            (to.y - from.y) / length.max(f64::EPSILON),
        )
    };
    (
        corners[0],
        unit(corners[0], corners[1], rect.width),
        unit(corners[0], corners[3], rect.height),
    )
}

/// The brightness along the x axis of a rotated rectangle, averaged across its height.
/// Returns the samples and the distance between them.
fn rect_profile_on(gray: &GrayImage, rect: &Rect) -> (Vec<f64>, f64) {
    let (origin, along, across) = rect_axes(rect);
    let count = (rect.width.ceil() as usize).max(2);
    let taps = (rect.height.ceil() as usize).max(1);
    let step = rect.width / count as f64;
    let profile = (0..count)
        .map(|i| {
            let x = (i as f64 + 0.5) * step;
            let total: f64 = (0..taps)
                .map(|j| {
                    let y = (j as f64 + 0.5) * rect.height / taps as f64;
                    sample(
                        gray,
                        origin.x + along.x * x + across.x * y,
                        origin.y + along.y * x + across.y * y,
                    )
                })
                .sum();
            total / taps as f64
        })
        .collect();
    (profile, step)
}

/// Where the brightness samples of a measurement come from: an image in host memory, or one on
/// a GPU. The edge tools ask for whole batches, so a GPU source works out every scan line in
/// one go and only the profiles cross back.
pub trait Profiler: Sync {
    /// For each line from a start to an end point, the brightness samples along it: one per
    /// pixel of length, at least two (see [`profile_along`]).
    ///
    /// # Errors
    ///
    /// The source could not be read (a GPU failed).
    fn lines(&self, lines: &[(Point, Point)]) -> Result<Vec<Vec<f64>>, ToolError>;

    /// For each rectangle, the brightness along its x axis averaged across its height, and the
    /// distance between samples (see [`rect_profile`]).
    ///
    /// # Errors
    ///
    /// The source could not be read (a GPU failed).
    fn rects(&self, rects: &[Rect]) -> Result<Vec<(Vec<f64>, f64)>, ToolError>;
}

impl Profiler for GrayImage {
    fn lines(&self, lines: &[(Point, Point)]) -> Result<Vec<Vec<f64>>, ToolError> {
        Ok(lines
            .par_iter()
            .map(|(start, end)| profile_along(self, *start, *end))
            .collect())
    }

    fn rects(&self, rects: &[Rect]) -> Result<Vec<(Vec<f64>, f64)>, ToolError> {
        Ok(rects
            .par_iter()
            .map(|rect| rect_profile_on(self, rect))
            .collect())
    }
}

/// The brightness along the x axis of a rotated rectangle, averaged across its height.
/// Returns the samples and the distance between them.
///
/// # Errors
///
/// The source could not be read (a GPU failed).
pub fn rect_profile<P: Profiler + ?Sized>(
    source: &P,
    rect: &Rect,
) -> Result<(Vec<f64>, f64), ToolError> {
    source
        .rects(std::slice::from_ref(rect))?
        .pop()
        .ok_or_else(|| ToolError::Failed("the source gave no profile".to_owned()))
}

/// What to look for along each scan line.
#[derive(Clone, Copy, Debug)]
pub struct EdgeSearch {
    /// Which steps count.
    pub polarity: Polarity,
    /// Which edge to keep when a line has several.
    pub pick: Pick,
    /// Half window of the slope filter, in samples.
    pub smoothing: usize,
    /// Smallest brightness step that counts.
    pub contrast: f64,
}

impl EdgeSearch {
    /// The `polarity` parameter. `label` says which way the tool reads the scans.
    #[must_use]
    pub fn polarity_param(label: &str) -> ParamSpec {
        ParamSpec::choice("polarity", label, &["any", "rising", "falling"], "any")
    }

    /// The `pick` parameter: which edge to keep when a scan line has several.
    #[must_use]
    pub fn pick_param(default: &str) -> ParamSpec {
        ParamSpec::choice("pick", "Keep", &["first", "last", "strongest"], default)
    }

    /// The `contrast` parameter: the smallest brightness step that counts.
    #[must_use]
    pub fn contrast_param() -> ParamSpec {
        ParamSpec::number("contrast", "Smallest step (0 to 255)", 0.0, 255.0, 20.0)
    }

    /// The `smoothing` parameter: the half window of the slope filter.
    #[must_use]
    pub fn smoothing_param() -> ParamSpec {
        ParamSpec::integer("smoothing", "Smoothing (samples)", 1, 20, 2)
    }

    /// The search that the `polarity`, `pick`, `smoothing` and `contrast` parameters describe.
    ///
    /// # Errors
    ///
    /// A parameter is missing or has the wrong kind.
    pub fn from_params(params: &Params) -> Result<Self, ToolError> {
        Ok(Self {
            polarity: Polarity::from_name(params.text("polarity")?),
            pick: Pick::from_name(params.text("pick")?),
            smoothing: usize::try_from(params.integer("smoothing")?).unwrap_or(1),
            contrast: params.number("contrast")?,
        })
    }
}

/// The edge a scan line from `start` to `end` finds, given its profile.
fn edge_in(profile: &[f64], start: Point, end: Point, search: &EdgeSearch) -> Option<Point> {
    let length = start.distance_to(end);
    let step = length / profile.len() as f64;
    let edges = find_edges(
        profile,
        search.smoothing,
        search.contrast,
        search.polarity,
        step,
    );
    let found = pick_edge(&edges, search.pick)?;
    let t = found.position / length.max(f64::EPSILON);
    Some(Point::new(
        start.x + (end.x - start.x) * t,
        start.y + (end.y - start.y) * t,
    ))
}

/// Profiles every scan line in one batch, then looks for the edge on each, in parallel.
fn edge_points<P: Profiler + ?Sized>(
    source: &P,
    lines: &[(Point, Point)],
    search: &EdgeSearch,
) -> Result<Vec<Point>, ToolError> {
    let profiles = source.lines(lines)?;
    Ok(lines
        .par_iter()
        .zip(&profiles)
        .filter_map(|((start, end), profile)| edge_in(profile, *start, *end, search))
        .collect::<Vec<_>>())
}

/// Runs `lines` parallel scans along the x axis of a rotated rectangle, spread over its
/// height, and returns the edge each scan found.
///
/// # Errors
///
/// The source could not be read (a GPU failed).
pub fn edge_points_in_rect<P: Profiler + ?Sized>(
    source: &P,
    rect: &Rect,
    lines: usize,
    search: &EdgeSearch,
) -> Result<Vec<Point>, ToolError> {
    let (origin, along, across) = rect_axes(rect);
    let scans: Vec<(Point, Point)> = (0..lines.max(1))
        .map(|line| {
            let offset = (line as f64 + 0.5) / lines.max(1) as f64 * rect.height;
            let start = Point::new(origin.x + across.x * offset, origin.y + across.y * offset);
            let end = Point::new(
                start.x + along.x * rect.width,
                start.y + along.y * rect.width,
            );
            (start, end)
        })
        .collect();
    edge_points(source, &scans, search)
}

/// Runs `rays` scans outward from a center, between an inner and an outer radius, and returns
/// the edge each ray found. Rising means brighter going outward.
///
/// # Errors
///
/// The source could not be read (a GPU failed).
pub fn edge_points_on_rays<P: Profiler + ?Sized>(
    source: &P,
    center: Point,
    inner: f64,
    outer: f64,
    rays: usize,
    search: &EdgeSearch,
) -> Result<Vec<Point>, ToolError> {
    let scans: Vec<(Point, Point)> = (0..rays.max(1))
        .map(|ray| {
            let angle = std::f64::consts::TAU * ray as f64 / rays.max(1) as f64;
            let (dx, dy) = (angle.cos(), angle.sin());
            (
                Point::new(center.x + dx * inner, center.y + dy * inner),
                Point::new(center.x + dx * outer, center.y + dy * outer),
            )
        })
        .collect();
    edge_points(source, &scans, search)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 12 x 6 image, dark on the left, bright from column 5 on.
    fn step_image() -> GrayImage {
        GrayImage::from_fn(12, 6, |x, _| image::Luma([if x >= 5 { 200 } else { 0 }]))
    }

    #[test]
    fn sample_interpolates_between_pixel_centers() {
        let gray = GrayImage::from_raw(2, 1, vec![0, 100]).unwrap_or_default();
        assert!((sample(&gray, 1.0, 0.5) - 50.0).abs() < 1e-9);
        assert!((sample(&gray, 0.5, 0.5)).abs() < 1e-9);
        assert!((sample(&gray, 9.0, 0.5) - 100.0).abs() < 1e-9);
    }

    #[test]
    fn a_step_gives_one_edge_at_the_boundary() {
        let rect = Rect::axis_aligned(0.0, 0.0, 12.0, 6.0);
        let (profile, step) = rect_profile(&step_image(), &rect).unwrap_or_default();
        let edges = find_edges(&profile, 1, 20.0, Polarity::Any, step);
        assert_eq!(edges.len(), 1, "{edges:?}");
        assert!((edges[0].position - 5.0).abs() < 0.05, "{edges:?}");
        assert!((edges[0].strength - 200.0).abs() < 1.0);
        assert!(edges[0].rising);
    }

    #[test]
    fn polarity_and_contrast_filter_edges() {
        let rect = Rect::axis_aligned(0.0, 0.0, 12.0, 6.0);
        let (profile, step) = rect_profile(&step_image(), &rect).unwrap_or_default();
        assert!(find_edges(&profile, 1, 20.0, Polarity::Falling, step).is_empty());
        assert_eq!(
            find_edges(&profile, 1, 20.0, Polarity::Rising, step).len(),
            1
        );
        assert!(find_edges(&profile, 1, 500.0, Polarity::Any, step).is_empty());
    }

    #[test]
    fn a_soft_edge_is_found_with_sub_pixel_accuracy() {
        // A ramp from 0 to 200 centered at x = 6.25 (pixels 5, 6, 7 are 50, 100, 150..).
        let values = [
            0.0, 0.0, 0.0, 0.0, 0.0, 25.0, 100.0, 175.0, 200.0, 200.0, 200.0, 200.0,
        ];
        let edges = find_edges(&values, 1, 20.0, Polarity::Any, 1.0);
        assert_eq!(edges.len(), 1);
        assert!((edges[0].position - 6.5).abs() < 0.05, "{edges:?}");
    }

    #[test]
    fn pick_chooses_first_last_or_strongest() {
        let edge = |position: f64, strength: f64| ProfileEdge {
            position,
            strength,
            rising: true,
        };
        let edges = [edge(1.0, 10.0), edge(2.0, 50.0), edge(3.0, 30.0)];
        assert_eq!(
            pick_edge(&edges, Pick::First).map(|e| e.position),
            Some(1.0)
        );
        assert_eq!(pick_edge(&edges, Pick::Last).map(|e| e.position), Some(3.0));
        assert_eq!(
            pick_edge(&edges, Pick::Strongest).map(|e| e.position),
            Some(2.0)
        );
        assert_eq!(pick_edge(&[], Pick::First), None);
    }

    #[test]
    fn a_rotated_rectangle_scans_along_its_own_axis() {
        // A 90 degree turn: the rectangle's x axis points down the image (y increases).
        let gray = GrayImage::from_fn(6, 12, |_, y| image::Luma([if y >= 5 { 200 } else { 0 }]));
        let rect = Rect {
            center: Point::new(3.0, 6.0),
            width: 12.0,
            height: 6.0,
            angle_deg: 90.0,
        };
        let (profile, step) = rect_profile(&gray, &rect).unwrap_or_default();
        let edges = find_edges(&profile, 1, 20.0, Polarity::Any, step);
        assert_eq!(edges.len(), 1, "{edges:?}");
        assert!((edges[0].position - 5.0).abs() < 0.1, "{edges:?}");
    }

    fn search() -> EdgeSearch {
        EdgeSearch {
            polarity: Polarity::Any,
            pick: Pick::Strongest,
            smoothing: 1,
            contrast: 20.0,
        }
    }

    #[test]
    fn parallel_scans_find_a_vertical_edge_on_every_row() {
        let rect = Rect::axis_aligned(0.0, 0.0, 12.0, 6.0);
        let points = edge_points_in_rect(&step_image(), &rect, 3, &search()).unwrap_or_default();
        assert_eq!(points.len(), 3);
        for point in points {
            assert!((point.x - 5.0).abs() < 0.1, "{point:?}");
        }
    }

    #[test]
    fn rays_find_the_edge_of_a_disc() {
        let gray = GrayImage::from_fn(60, 60, |x, y| {
            let (dx, dy) = (f64::from(x) + 0.5 - 30.0, f64::from(y) + 0.5 - 30.0);
            image::Luma([if dx * dx + dy * dy <= 400.0 { 220 } else { 10 }])
        });
        let points = edge_points_on_rays(&gray, Point::new(30.0, 30.0), 8.0, 28.0, 16, &search())
            .unwrap_or_default();
        assert_eq!(points.len(), 16);
        for point in points {
            let radius = point.distance_to(Point::new(30.0, 30.0));
            assert!((radius - 20.0).abs() < 0.7, "{radius}");
        }
    }
}
