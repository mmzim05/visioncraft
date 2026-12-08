//! Connected components and their measurements on the GPU.
//!
//! The image is cut to foreground and background, neighbouring foreground pixels are joined into
//! sets with a parallel union-find (compare-and-swap on a parent array, repeated until nothing
//! changes), and then every set's area, center sums, bounding box and border length are added up
//! with atomics. Only the finished list comes back.

use crate::{Gpu, GpuError, GpuImage};

/// Background marker in the parent array.
const NONE: u32 = u32::MAX;

#[cfg(feature = "compile")]
const MARK: &str = r"
@group(0) @binding(0) var<storage, read> gray: array<f32>;
@group(0) @binding(1) var<storage, read_write> parent: array<u32>;
struct Params { count: u32, level: f32, dark: u32 }
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    var foreground = gray[i] > p.level;
    if (p.dark == 1u) { foreground = gray[i] <= p.level; }
    parent[i] = select(4294967295u, i, foreground);
}
";

/// The `find` shared by the union-find kernels: follow parents to the root.
#[cfg(feature = "compile")]
const FIND: &str = r"
fn find(start: u32) -> u32 {
    var x = start;
    var up = atomicLoad(&parent[x]);
    while (up != x) {
        x = up;
        up = atomicLoad(&parent[x]);
    }
    return x;
}
";

#[cfg(feature = "compile")]
const LINK: &str = r"
@group(0) @binding(0) var<storage, read_write> parent: array<atomic<u32>>;
@group(0) @binding(1) var<storage, read_write> changed: array<atomic<u32>>;
struct Params { width: u32, height: u32, eight: u32 }
@group(0) @binding(2) var<uniform> p: Params;
%FIND%
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.width * p.height) { return; }
    if (atomicLoad(&parent[i]) == 4294967295u) { return; }
    let x = i32(i % p.width);
    let y = i32(i / p.width);
    var steps = 2u;
    if (p.eight == 1u) { steps = 4u; }
    for (var k = 0u; k < steps; k = k + 1u) {
        var dx = 1;
        var dy = 0;
        if (k == 1u) { dx = 0; dy = 1; }
        if (k == 2u) { dx = -1; dy = 1; }
        if (k == 3u) { dx = 1; dy = 1; }
        let nx = x + dx;
        let ny = y + dy;
        if (nx < 0 || ny < 0 || nx >= i32(p.width) || ny >= i32(p.height)) { continue; }
        let j = u32(ny) * p.width + u32(nx);
        if (atomicLoad(&parent[j]) == 4294967295u) { continue; }
        loop {
            let a = find(i);
            let b = find(j);
            if (a == b) { break; }
            let high = max(a, b);
            let low = min(a, b);
            let swapped = atomicCompareExchangeWeak(&parent[high], high, low);
            if (swapped.exchanged) {
                atomicStore(&changed[0], 1u);
                break;
            }
        }
    }
}
";

#[cfg(feature = "compile")]
const FLATTEN: &str = r"
@group(0) @binding(0) var<storage, read_write> parent: array<atomic<u32>>;
struct Params { count: u32 }
@group(0) @binding(1) var<uniform> p: Params;
%FIND%
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    if (atomicLoad(&parent[i]) == 4294967295u) { return; }
    atomicStore(&parent[i], find(i));
}
";

/// Gives every set a slot number: the root pixels, in no particular order.
#[cfg(feature = "compile")]
const SLOTS: &str = r"
@group(0) @binding(0) var<storage, read> parent: array<u32>;
@group(0) @binding(1) var<storage, read_write> slots: array<u32>;
@group(0) @binding(2) var<storage, read_write> counter: array<atomic<u32>>;
struct Params { count: u32 }
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    if (parent[i] == i) { slots[i] = atomicAdd(&counter[0], 1u); }
}
";

/// Per set, 11 words: area, the sums of x and y split into a low byte part and the rest (so no
/// sum can overflow), the bounding box, the border length and the root pixel.
#[cfg(feature = "compile")]
const FEATURES: &str = r"
@group(0) @binding(0) var<storage, read> parent: array<u32>;
@group(0) @binding(1) var<storage, read> slots: array<u32>;
@group(0) @binding(2) var<storage, read_write> sets: array<atomic<u32>>;
struct Params { width: u32, height: u32 }
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.width * p.height) { return; }
    let root = parent[i];
    if (root == 4294967295u) { return; }
    let x = i % p.width;
    let y = i / p.width;
    let base = slots[root] * 11u;
    atomicAdd(&sets[base], 1u);
    atomicAdd(&sets[base + 1u], x & 255u);
    atomicAdd(&sets[base + 2u], x >> 8u);
    atomicAdd(&sets[base + 3u], y & 255u);
    atomicAdd(&sets[base + 4u], y >> 8u);
    atomicMin(&sets[base + 5u], x);
    atomicMin(&sets[base + 6u], y);
    atomicMax(&sets[base + 7u], x);
    atomicMax(&sets[base + 8u], y);
    var border = false;
    for (var k = 0u; k < 4u; k = k + 1u) {
        var nx = i32(x);
        var ny = i32(y);
        if (k == 0u) { nx = nx + 1; }
        if (k == 1u) { nx = nx - 1; }
        if (k == 2u) { ny = ny + 1; }
        if (k == 3u) { ny = ny - 1; }
        if (nx < 0 || ny < 0 || nx >= i32(p.width) || ny >= i32(p.height)) {
            border = true;
        } else if (parent[u32(ny) * p.width + u32(nx)] != root) {
            border = true;
        }
    }
    if (border) { atomicAdd(&sets[base + 9u], 1u); }
    atomicStore(&sets[base + 10u], root);
}
";

/// What was measured of one connected set of pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlobStats {
    /// Number of pixels.
    pub area: u64,
    /// Sum of the pixels' x coordinates, each taken at the pixel's center (x + 0.5).
    pub sum_x: f64,
    /// Sum of the pixels' y coordinates, each taken at the pixel's center (y + 0.5).
    pub sum_y: f64,
    /// Leftmost column.
    pub min_x: u32,
    /// Top row.
    pub min_y: u32,
    /// Rightmost column.
    pub max_x: u32,
    /// Bottom row.
    pub max_y: u32,
    /// Pixels with a neighbour (left, right, above or below) outside the set.
    pub border: u64,
}

/// The loop that joins neighbours stops when a pass changes nothing; this many passes is far
/// more than any picture needs, and stops a runaway.
const MAX_PASSES: usize = 256;

impl Gpu {
    /// Finds the connected sets of foreground pixels of an 8-bit mono image and measures them.
    ///
    /// A pixel is foreground when it is above `level`, or at or below it when `dark` is set.
    /// The sets come in the order of their first pixel in reading order, like the CPU blob tool.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono, or [`GpuError::TooLarge`] for an
    /// image with more than 16 million pixels.
    pub fn blobs(
        &self,
        gray: &GpuImage,
        level: u8,
        dark: bool,
        eight: bool,
    ) -> Result<Vec<BlobStats>, GpuError> {
        if gray.format() != tool_api::PixelFormat::MONO8 {
            return Err(GpuError::Invalid(format!(
                "expected an 8-bit mono image, got {}",
                gray.format()
            )));
        }
        let (width, height) = (gray.width(), gray.height());
        let count = width * height;
        if count > 1 << 24 {
            return Err(GpuError::TooLarge(
                "blobs: more than 16 million pixels".to_owned(),
            ));
        }
        let parent = self.storage(u64::from(count) * 4);
        self.run(
            "blob_mark",
            &[&gray.buffer, &parent],
            bytemuck::cast_slice(&[count, f32::from(level).to_bits(), u32::from(dark)]),
            u64::from(count),
        );
        let changed = self.storage(4);
        for _ in 0..MAX_PASSES {
            self.queue.write_buffer(&changed, 0, &[0, 0, 0, 0]);
            self.run(
                "blob_link",
                &[&parent, &changed],
                bytemuck::cast_slice(&[width, height, u32::from(eight)]),
                u64::from(count),
            );
            self.run(
                "blob_flatten",
                &[&parent],
                bytemuck::cast_slice(&[count]),
                u64::from(count),
            );
            let flag = self.read(&changed, 4)?;
            if flag.iter().all(|byte| *byte == 0) {
                break;
            }
        }
        let slots = self.storage(u64::from(count) * 4);
        let counter = self.storage(4);
        self.queue.write_buffer(&counter, 0, &[0, 0, 0, 0]);
        self.run(
            "blob_slots",
            &[&parent, &slots, &counter],
            bytemuck::cast_slice(&[count]),
            u64::from(count),
        );
        let sets = self.read(&counter, 4)?;
        let sets = u32::from_le_bytes([sets[0], sets[1], sets[2], sets[3]]) as usize;
        if sets == 0 {
            return Ok(Vec::new());
        }
        let mut initial = vec![0_u32; sets * 11];
        for set in initial.as_chunks_mut::<11>().0 {
            set[5] = NONE;
            set[6] = NONE;
        }
        let features = self.storage_from(bytemuck::cast_slice(&initial));
        self.run(
            "blob_features",
            &[&parent, &slots, &features],
            bytemuck::cast_slice(&[width, height]),
            u64::from(count),
        );
        let words = self.read(&features, sets as u64 * 44)?;
        let words: Vec<u32> = words
            .as_chunks::<4>()
            .0
            .iter()
            .map(|chunk| u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
            .collect();
        let mut found: Vec<(u32, BlobStats)> = words
            .as_chunks::<11>()
            .0
            .iter()
            .map(|set| {
                let area = u64::from(set[0]);
                let sum = |low: u32, high: u32| f64::from(low) + f64::from(high) * 256.0;
                (
                    set[10],
                    BlobStats {
                        area,
                        sum_x: sum(set[1], set[2]) + 0.5 * area as f64,
                        sum_y: sum(set[3], set[4]) + 0.5 * area as f64,
                        min_x: set[5],
                        min_y: set[6],
                        max_x: set[7],
                        max_y: set[8],
                        border: u64::from(set[9]),
                    },
                )
            })
            .collect();
        found.sort_by_key(|(root, _)| *root);
        Ok(found.into_iter().map(|(_, stats)| stats).collect())
    }
}

#[cfg(feature = "compile")]
/// Every kernel of this file: its name and its WGSL text.
pub(crate) fn kernels() -> Vec<(&'static str, String)> {
    vec![
        ("blob_mark", MARK.to_owned()),
        ("blob_link", LINK.replace("%FIND%", FIND)),
        ("blob_flatten", FLATTEN.replace("%FIND%", FIND)),
        ("blob_slots", SLOTS.to_owned()),
        ("blob_features", FEATURES.to_owned()),
    ]
}
