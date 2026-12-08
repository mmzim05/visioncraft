//! The coarse-to-fine search over position, angle and scale that both pattern matches share.
//!
//! A matcher describes itself as a [`PoseScorer`]: how big the image is on each level of a
//! pyramid, how to score a batch of poses, and how to scan every pose at every position of the
//! top level. [`search`] does the rest: it picks the poses to try, keeps the best places,
//! tracks them down the pyramid with finer angle, scale and position, and reads the position
//! to a fraction of a pixel. The scorer can run on the CPU or the GPU: the search only asks
//! it for batches, so a GPU scorer scores a whole batch in one dispatch.
//!
//! Angles are in radians inside the search and in degrees at its edges. Positive is clockwise
//! on screen.

/// What to search for.
#[derive(Clone, Debug, PartialEq)]
pub struct PoseSearch {
    /// The smallest score to report.
    pub min_score: f64,
    /// The most matches to report.
    pub max_matches: usize,
    /// Matches whose centers are closer than this many pixels count as one.
    pub gap: f64,
    /// Angles to try, in degrees, from the first to the second.
    pub angle_range: (f64, f64),
    /// Scales to try, from the first to the second.
    pub scale_range: (f64, f64),
}

/// A place where a turned and resized template matches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PoseMatch {
    /// Column of the template's center in the image (pixel edges are whole numbers).
    pub x: f64,
    /// Row of the template's center.
    pub y: f64,
    /// Angle of the part relative to the template, in degrees, positive clockwise on screen.
    pub angle_deg: f64,
    /// Size of the part relative to the template.
    pub scale: f64,
    /// How well the part matches, 1.0 is perfect.
    pub score: f64,
}

/// One pose to score on one pyramid level: the template turned by `angle` (radians) and sized
/// by `scale`, with its anchor at whole pixels `(left, top)` of that level.
///
/// What the anchor is belongs to the scorer: the top-left corner of the template's box for
/// correlation, the template's center for edge matching. [`PoseScorer::extent`] says which.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    /// Angle in radians.
    pub angle: f64,
    /// Scale.
    pub scale: f64,
    /// Anchor column on the level.
    pub left: i64,
    /// Anchor row on the level.
    pub top: i64,
}

/// A matcher, as the search sees it.
pub trait PoseScorer: Sync {
    /// The pyramid level where every pose is tried at every position (0 is full size).
    fn top_level(&self) -> usize;

    /// The template's radius in full-size pixels: how far its farthest point is from the center.
    fn radius(&self) -> f64;

    /// Width and height of the image on `level`.
    fn image_size(&self, level: usize) -> (usize, usize);

    /// Width and height of the template's box on `level` at this pose, or `(0, 0)` when the
    /// anchor is the template's center. The center is `anchor + extent / 2`.
    fn extent(&self, angle: f64, scale: f64, level: usize) -> (usize, usize);

    /// Tries every pose of `poses` (angle in radians, scale) at every position of `level`.
    ///
    /// Returns one entry per cell of the level, row by row: the best score of any pose whose
    /// center is in that cell, and the index of that pose in `poses`. A cell no pose can reach
    /// has a score below -0.5. Scores below `threshold` need not be exact.
    fn scan(&self, level: usize, poses: &[(f64, f64)], threshold: f32) -> Vec<(f32, u32)>;

    /// Scores a batch of poses on `level`. A request whose anchor leaves the image scores
    /// negative infinity.
    fn score(&self, level: usize, requests: &[Request]) -> Vec<f64>;

    /// The score a place needs on the top level to stay a candidate.
    fn coarse_threshold(&self, min_score: f64, top: usize) -> f64;

    /// The score a candidate needs after refining on `level` (below the top) to stay one.
    fn refine_floor(&self, min_score: f64, level: usize) -> f64;
}

/// The values from `low` to `high` in steps of at most `step`, both ends included. A span of
/// a full turn or more leaves out the last value, which equals the first.
pub(crate) fn steps(low: f64, high: f64, step: f64, full_turn: bool) -> Vec<f64> {
    let span = high - low;
    if span < 1e-9 {
        return vec![low];
    }
    let mut count = (span / step).ceil() as usize;
    if full_turn && span >= std::f64::consts::TAU - 1e-9 {
        count = count.saturating_sub(1).max(1);
        let step = span / (count + 1) as f64;
        return (0..=count).map(|index| low + index as f64 * step).collect();
    }
    (0..=count)
        .map(|index| (low + index as f64 * span / count as f64).min(high))
        .collect()
}

/// Angle and scale steps that move the farthest template point by about one pixel of `level`.
/// `radius` is the template's radius at full size, and `max_scale` the largest scale tried.
fn pose_steps(radius: f64, max_scale: f64, level: usize) -> (f64, f64) {
    let factor = f64::from(1_u32 << level);
    (
        (factor / (radius * max_scale)).clamp(0.25_f64.to_radians(), 10.0_f64.to_radians()),
        (factor / radius).clamp(0.005, 0.1),
    )
}

/// A candidate pose: the template's center in full-size pixels, angle, scale and score.
#[derive(Clone, Copy)]
struct Pose {
    x: f64,
    y: f64,
    angle: f64,
    scale: f64,
    score: f64,
}

/// How a refinement moves a pose: pixels of the level either way, and the angle and scale
/// steps (none when that search is off).
#[derive(Clone, Copy)]
struct Moves {
    radius: i32,
    angle_step: Option<f64>,
    scale_step: Option<f64>,
    scale_range: (f64, f64),
}

/// Finds the template in the image, best first.
pub fn search<S: PoseScorer + ?Sized>(scorer: &S, wanted: &PoseSearch) -> Vec<PoseMatch> {
    if wanted.max_matches == 0 {
        return Vec::new();
    }
    let radius = scorer.radius().max(1.0);
    let max_scale = wanted.scale_range.0.max(wanted.scale_range.1);
    let top = scorer.top_level();
    let (angle_top, scale_top) = pose_steps(radius, max_scale, top);
    let angles = steps(
        wanted.angle_range.0.to_radians(),
        wanted.angle_range.1.to_radians(),
        angle_top,
        true,
    );
    let scales = steps(wanted.scale_range.0, wanted.scale_range.1, scale_top, false);
    let (vary_angle, vary_scale) = (angles.len() > 1, scales.len() > 1);
    let poses: Vec<(f64, f64)> = angles
        .iter()
        .flat_map(|&angle| scales.iter().map(move |&scale| (angle, scale)))
        .collect();
    let mut candidates = coarse(scorer, top, &poses, wanted);
    for level in (0..top).rev() {
        let (angle_step, scale_step) = pose_steps(radius, max_scale, level);
        let floor = scorer.refine_floor(wanted.min_score, level);
        candidates = refine(
            scorer,
            level,
            candidates,
            Moves {
                radius: 2,
                angle_step: vary_angle.then_some(angle_step),
                scale_step: vary_scale.then_some(scale_step),
                scale_range: wanted.scale_range,
            },
        )
        .into_iter()
        .filter(|candidate| candidate.score >= floor)
        .collect();
    }
    let (angle_full, scale_full) = pose_steps(radius, max_scale, 0);
    let mut tuned: Vec<PoseMatch> = tune(
        scorer,
        candidates,
        Moves {
            radius: 1,
            angle_step: vary_angle.then_some(angle_full / 2.0),
            scale_step: vary_scale.then_some(scale_full / 2.0),
            scale_range: wanted.scale_range,
        },
    )
    .into_iter()
    .filter(|found| found.score >= wanted.min_score)
    .collect();
    tuned.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<PoseMatch> = Vec::new();
    for found in tuned {
        if kept.len() >= wanted.max_matches {
            break;
        }
        if kept
            .iter()
            .all(|other| (other.x - found.x).hypot(other.y - found.y) >= wanted.gap)
        {
            kept.push(found);
        }
    }
    kept
}

/// Scans the top level and keeps the best distinct places as poses in full-size pixels.
fn coarse<S: PoseScorer + ?Sized>(
    scorer: &S,
    top: usize,
    poses: &[(f64, f64)],
    wanted: &PoseSearch,
) -> Vec<Pose> {
    let (width, height) = scorer.image_size(top);
    let factor = f64::from(1_u32 << top);
    let threshold = scorer.coarse_threshold(wanted.min_score, top);
    let best = scorer.scan(top, poses, threshold as f32);
    let mut found: Vec<Pose> = Vec::new();
    for cy in 0..height {
        for cx in 0..width {
            let (value, index) = best[cy * width + cx];
            if f64::from(value) < threshold || value < -0.5 {
                continue;
            }
            let beaten = (cy.saturating_sub(1)..=(cy + 1).min(height - 1)).any(|ny| {
                (cx.saturating_sub(1)..=(cx + 1).min(width - 1))
                    .any(|nx| best[ny * width + nx].0 > value)
            });
            if beaten {
                continue;
            }
            let (angle, scale) = poses[index as usize];
            let (ext_w, ext_h) = scorer.extent(angle, scale, top);
            let left = cx as f64 - (ext_w / 2) as f64;
            let top_row = cy as f64 - (ext_h / 2) as f64;
            found.push(Pose {
                x: (left + ext_w as f64 / 2.0) * factor,
                y: (top_row + ext_h as f64 / 2.0) * factor,
                angle,
                scale,
                score: f64::from(value),
            });
        }
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let keep = wanted.max_matches * 8;
    let gap = wanted.gap;
    let mut kept: Vec<Pose> = Vec::new();
    for pose in found {
        if kept.len() >= keep {
            break;
        }
        if kept
            .iter()
            .all(|other| (other.x - pose.x).hypot(other.y - pose.y) >= gap)
        {
            kept.push(pose);
        }
    }
    kept
}

/// The requests that look around `pose` on `level`, and the pose each one stands for.
fn neighbours<S: PoseScorer + ?Sized>(
    scorer: &S,
    level: usize,
    pose: &Pose,
    moves: Moves,
) -> Vec<Request> {
    let factor = f64::from(1_u32 << level);
    let angle_offsets: &[f64] = if moves.angle_step.is_some() {
        &[-1.0, 0.0, 1.0]
    } else {
        &[0.0]
    };
    let scale_offsets: &[f64] = if moves.scale_step.is_some() {
        &[-1.0, 0.0, 1.0]
    } else {
        &[0.0]
    };
    let mut requests = Vec::new();
    for &angle_offset in angle_offsets {
        for &scale_offset in scale_offsets {
            let angle = pose.angle + angle_offset * moves.angle_step.unwrap_or(0.0);
            let scale = (pose.scale + scale_offset * moves.scale_step.unwrap_or(0.0))
                .clamp(moves.scale_range.0, moves.scale_range.1);
            let (ext_w, ext_h) = scorer.extent(angle, scale, level);
            let left = (pose.x / factor - ext_w as f64 / 2.0).round() as i64;
            let top = (pose.y / factor - ext_h as f64 / 2.0).round() as i64;
            for dy in -moves.radius..=moves.radius {
                for dx in -moves.radius..=moves.radius {
                    requests.push(Request {
                        angle,
                        scale,
                        left: left + i64::from(dx),
                        top: top + i64::from(dy),
                    });
                }
            }
        }
    }
    requests
}

/// The pose a request stands for, with its score.
fn pose_of<S: PoseScorer + ?Sized>(
    scorer: &S,
    level: usize,
    request: &Request,
    score: f64,
) -> Pose {
    let factor = f64::from(1_u32 << level);
    let (ext_w, ext_h) = scorer.extent(request.angle, request.scale, level);
    Pose {
        x: (request.left as f64 + ext_w as f64 / 2.0) * factor,
        y: (request.top as f64 + ext_h as f64 / 2.0) * factor,
        angle: request.angle,
        scale: request.scale,
        score,
    }
}

/// Looks around every pose on `level` and moves each to the best pose nearby, again and again
/// until nothing better is near (at most four times). All poses are scored in one batch per
/// round.
fn refine<S: PoseScorer + ?Sized>(
    scorer: &S,
    level: usize,
    mut poses: Vec<Pose>,
    moves: Moves,
) -> Vec<Pose> {
    let mut active: Vec<usize> = (0..poses.len()).collect();
    for _ in 0..4 {
        if active.is_empty() {
            break;
        }
        let mut requests: Vec<Request> = Vec::new();
        let mut owners: Vec<usize> = Vec::new();
        for &index in &active {
            let nearby = neighbours(scorer, level, &poses[index], moves);
            owners.extend(std::iter::repeat_n(index, nearby.len()));
            requests.extend(nearby);
        }
        let scores = scorer.score(level, &requests);
        let mut best: Vec<Option<(f64, usize)>> = vec![None; poses.len()];
        for (at, (&owner, &score)) in owners.iter().zip(&scores).enumerate() {
            if score > f64::NEG_INFINITY && best[owner].is_none_or(|(top, _)| score > top) {
                best[owner] = Some((score, at));
            }
        }
        let mut still: Vec<usize> = Vec::new();
        for &index in &active {
            let Some((score, at)) = best[index] else {
                continue;
            };
            let moved = pose_of(scorer, level, &requests[at], score);
            let old = poses[index];
            let unchanged = moved.angle == old.angle
                && moved.scale == old.scale
                && (moved.x - old.x).abs() < 1e-9
                && (moved.y - old.y).abs() < 1e-9;
            poses[index] = moved;
            if !unchanged {
                still.push(index);
            }
        }
        active = still;
    }
    poses
}

/// Tunes poses at full size: two rounds with the angle and scale steps halved each time, and
/// one pixel either way. Then reads each position to a fraction of a pixel.
fn tune<S: PoseScorer + ?Sized>(scorer: &S, poses: Vec<Pose>, moves: Moves) -> Vec<PoseMatch> {
    let halved = Moves {
        angle_step: moves.angle_step.map(|step| step / 2.0),
        scale_step: moves.scale_step.map(|step| step / 2.0),
        ..moves
    };
    let first = refine(scorer, 0, poses, moves);
    let best = refine(scorer, 0, first, halved);
    // The score one pixel to the left, right, above and below of each pose.
    let around: [(i64, i64); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];
    let mut requests: Vec<Request> = Vec::new();
    for pose in &best {
        let (ext_w, ext_h) = scorer.extent(pose.angle, pose.scale, 0);
        let left = (pose.x - ext_w as f64 / 2.0).round() as i64;
        let top = (pose.y - ext_h as f64 / 2.0).round() as i64;
        for (dx, dy) in around {
            requests.push(Request {
                angle: pose.angle,
                scale: pose.scale,
                left: left + dx,
                top: top + dy,
            });
        }
    }
    let scores = scorer.score(0, &requests);
    best.iter()
        .enumerate()
        .map(|(index, pose)| {
            let near = |slot: usize| {
                let score = scores[index * 4 + slot];
                if score > f64::NEG_INFINITY {
                    score
                } else {
                    pose.score
                }
            };
            let peak = |before: f64, after: f64| {
                let curve = before - 2.0 * pose.score + after;
                if curve < -1e-9 {
                    (0.5 * (before - after) / curve).clamp(-0.5, 0.5)
                } else {
                    0.0
                }
            };
            PoseMatch {
                x: pose.x + peak(near(0), near(1)),
                y: pose.y + peak(near(2), near(3)),
                angle_deg: pose.angle.to_degrees(),
                scale: pose.scale,
                score: pose.score,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_cover_the_range() {
        assert_eq!(steps(1.0, 1.0, 0.1, false), vec![1.0]);
        let list = steps(0.0, 1.0, 0.3, false);
        assert_eq!(list.first(), Some(&0.0));
        assert_eq!(list.last(), Some(&1.0));
        assert!(list.windows(2).all(|pair| pair[1] - pair[0] <= 0.3 + 1e-9));
        let turn = steps(0.0, std::f64::consts::TAU, 0.5, true);
        assert!(*turn.last().unwrap_or(&0.0) < std::f64::consts::TAU - 0.1);
    }
}
