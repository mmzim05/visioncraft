//! The two pose matchers (correlation and shapes) scan and score poses on the GPU the same way:
//! group the poses, make each one's data in parallel, send as many as fit in one dispatch, and
//! read the best score of every cell (a scan) or the score of each wanted place (a score) back.
//! What differs is the data of a pose and the kernels that use it: a [`PoseKernels`].

use std::collections::HashMap;
use std::ops::Range;

use rayon::prelude::*;
use vision_toolkit::Request;

use crate::pyramid::Level;
use crate::{Gpu, GpuError};

/// A matcher's side of the shared scan and score.
pub(crate) trait PoseKernels: Sync {
    /// One pose as the kernels need it.
    type Pose: Send;

    /// The most bytes of poses one dispatch carries.
    const BUDGET: u64;

    fn gpu(&self) -> &Gpu;

    /// Where `level` sits in the pyramid buffer.
    fn level(&self, level: usize) -> Level;

    /// The data of one pose on a pyramid level.
    fn make(&self, level: usize, angle: f64, scale: f64) -> Self::Pose;

    /// How many bytes a pose takes on the GPU.
    fn bytes(pose: &Self::Pose) -> u64;

    /// Runs the scan kernel for a group of poses on every cell of the level. Gives the buffer of
    /// the best score and its pose, two floats per cell.
    fn run_scan(
        &self,
        info: Level,
        group: &[Self::Pose],
        threshold: f32,
        cells: u64,
    ) -> wgpu::Buffer;

    /// Runs the score kernel for a group of poses on the places in `wanted` (a pose of the group,
    /// then left and top, per place). Gives the buffer of one score per place.
    fn run_score(
        &self,
        info: Level,
        group: &[Self::Pose],
        wanted: &wgpu::Buffer,
        places: u32,
    ) -> wgpu::Buffer;
}

/// Splits poses into groups that fit the budget of a dispatch.
fn chunks<K: PoseKernels>(poses: &[K::Pose]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let (mut start, mut bytes) = (0, 0_u64);
    for (index, pose) in poses.iter().enumerate() {
        let size = K::bytes(pose);
        if index > start && bytes + size > K::BUDGET {
            ranges.push(start..index);
            (start, bytes) = (index, 0);
        }
        bytes += size;
    }
    if start < poses.len() {
        ranges.push(start..poses.len());
    }
    ranges
}

fn made<K: PoseKernels>(kernels: &K, level: usize, poses: &[(f64, f64)]) -> Vec<K::Pose> {
    poses
        .par_iter()
        .map(|&(angle, scale)| kernels.make(level, angle, scale))
        .collect()
}

/// Every pose at every cell of a level: the best score of each cell and the index of the pose.
pub(crate) fn scan<K: PoseKernels>(
    kernels: &K,
    level: usize,
    poses: &[(f64, f64)],
    threshold: f32,
) -> Result<Vec<(f32, u32)>, GpuError> {
    let info = kernels.level(level);
    let cells = u64::from(info.width) * u64::from(info.height);
    let made = made(kernels, level, poses);
    let mut best = vec![(-1.0_f32, 0_u32); cells as usize];
    for range in chunks::<K>(&made) {
        let out = kernels.run_scan(info, &made[range.clone()], threshold, cells);
        let floats = kernels.gpu().read_floats(&out, cells * 2)?;
        for (slot, pair) in best.iter_mut().zip(floats.as_chunks::<2>().0.iter()) {
            if pair[0] > slot.0 {
                *slot = (pair[0], range.start as u32 + pair[1] as u32);
            }
        }
    }
    Ok(best)
}

/// The score of each request: the poses are grouped by angle and scale, so each distinct pose is
/// made once.
pub(crate) fn score<K: PoseKernels>(
    kernels: &K,
    level: usize,
    requests: &[Request],
) -> Result<Vec<f64>, GpuError> {
    let info = kernels.level(level);
    let mut group_of: HashMap<(u64, u64), usize> = HashMap::new();
    let mut distinct: Vec<(f64, f64)> = Vec::new();
    let groups: Vec<usize> = requests
        .iter()
        .map(|request| {
            *group_of
                .entry((request.angle.to_bits(), request.scale.to_bits()))
                .or_insert_with(|| {
                    distinct.push((request.angle, request.scale));
                    distinct.len() - 1
                })
        })
        .collect();
    let made = made(kernels, level, &distinct);
    let mut scores = vec![f64::NEG_INFINITY; requests.len()];
    for range in chunks::<K>(&made) {
        let mut owners: Vec<usize> = Vec::new();
        let mut words: Vec<i32> = Vec::new();
        for (index, (request, &group)) in requests.iter().zip(&groups).enumerate() {
            if range.contains(&group) {
                owners.push(index);
                words.extend([
                    (group - range.start) as i32,
                    i32::try_from(request.left).unwrap_or(i32::MIN),
                    i32::try_from(request.top).unwrap_or(i32::MIN),
                ]);
            }
        }
        if owners.is_empty() {
            continue;
        }
        let wanted = kernels.gpu().storage_from(bytemuck::cast_slice(&words));
        let out = kernels.run_score(info, &made[range.clone()], &wanted, owners.len() as u32);
        let floats = kernels.gpu().read_floats(&out, owners.len() as u64)?;
        for (owner, value) in owners.iter().zip(floats) {
            if value > -1.0e29 {
                scores[*owner] = f64::from(value);
            }
        }
    }
    Ok(scores)
}
