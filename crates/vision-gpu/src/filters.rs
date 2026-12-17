//! Image filters on the GPU: gray conversion, Gaussian blur and sharpening, threshold, histogram
//! and Sobel gradients.
//!
//! Every filter takes and gives a [`GpuImage`]. The 8-bit filters work on mono images of 8-bit
//! values (0 to 255 in the float samples) and give the same values as the CPU tools, which are
//! built on `imageproc`: results are cut to whole numbers the same way (truncated, not
//! rounded), so a chain of GPU tools matches the chain of CPU tools to within a gray level.

use tool_api::{Layout, PixelFormat, SampleType};

use crate::{Gpu, GpuError, GpuImage};

/// Samples as the 8-bit values the CPU tools see: 8-bit as they are, 16-bit scaled by their bit
/// depth with rounding, floats taken as 0 to 1.
#[cfg(feature = "compile")]
const TO8: &str = r"
fn to8(v: f32) -> u32 {
    if (p.mode == 0u) { return u32(v); }
    if (p.mode == 1u) {
        let top = p.max;
        return (min(u32(v), top) * 255u + top / 2u) / top;
    }
    return u32(floor(clamp(v, 0.0, 1.0) * 255.0 + 0.5));
}
";

/// 8-bit gray: luma with the usual weights for color, rounded to a whole number.
#[cfg(feature = "compile")]
const TO_GRAY: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params { pixels: u32, channels: u32, mode: u32, max: u32 }
@group(0) @binding(2) var<uniform> p: Params;
%TO8%
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.pixels) { return; }
    if (p.channels == 1u) {
        dst[i] = f32(to8(src[i]));
        return;
    }
    let b = i * p.channels;
    let weighted = 299u * to8(src[b]) + 587u * to8(src[b + 1u]) + 114u * to8(src[b + 2u]);
    dst[i] = f32((weighted + 500u) / 1000u);
}
";

/// 8-bit RGB from RGB or RGBA of any sample type.
#[cfg(feature = "compile")]
const TO_RGB: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params { pixels: u32, channels: u32, mode: u32, max: u32 }
@group(0) @binding(2) var<uniform> p: Params;
%TO8%
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.pixels) { return; }
    for (var c = 0u; c < 3u; c = c + 1u) {
        dst[i * 3u + c] = f32(to8(src[i * p.channels + c]));
    }
}
";

#[cfg(feature = "compile")]
const THRESHOLD: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params { count: u32, level: f32, invert: u32 }
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    let above = src[i] > p.level;
    if (p.invert == 1u) {
        dst[i] = select(255.0, 0.0, above);
    } else {
        dst[i] = select(0.0, 255.0, above);
    }
}
";

/// Black and white from color: 255 where the pixel's hue (degrees, 0 to 360), saturation and
/// value (both 0 to 255, like the CPU tool) are inside the ranges, 0 elsewhere. A hue range
/// whose first end is above the second wraps through 0 (red). Gray pixels have hue 0.
#[cfg(feature = "compile")]
const COLOR_THRESHOLD: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params {
    count: u32, invert: u32, hue_low: f32, hue_high: f32,
    sat_low: f32, sat_high: f32, val_low: f32, val_high: f32,
}
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    let r = src[i * 3u];
    let g = src[i * 3u + 1u];
    let b = src[i * 3u + 2u];
    let top = max(r, max(g, b));
    let spread = top - min(r, min(g, b));
    var hue = 0.0;
    if (spread > 0.0) {
        if (top == r) {
            hue = (g - b) / spread;
            if (hue < 0.0) { hue = hue + 6.0; }
        } else if (top == g) {
            hue = (b - r) / spread + 2.0;
        } else {
            hue = (r - g) / spread + 4.0;
        }
        hue = hue * 60.0;
    }
    var saturation = 0.0;
    if (top > 0.0) { saturation = spread / top * 255.0; }
    var in_hue = hue >= p.hue_low && hue <= p.hue_high;
    if (p.hue_low > p.hue_high) { in_hue = hue >= p.hue_low || hue <= p.hue_high; }
    let inside = in_hue && saturation >= p.sat_low && saturation <= p.sat_high
        && top >= p.val_low && top <= p.val_high;
    if (p.invert == 1u) {
        dst[i] = select(255.0, 0.0, inside);
    } else {
        dst[i] = select(0.0, 255.0, inside);
    }
}
";

/// Polar unwrap: output column `x` is the angle `start + 360 * (x + 0.5) / width` degrees, turning
/// clockwise on screen from the right; output row `y` is the radius, the outer edge at the top.
/// Each output pixel is read from the image by bilinear interpolation (pixel centers at
/// half-integers, the border pixels repeated) and rounded to a whole number.
#[cfg(feature = "compile")]
const POLAR: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params {
    src_width: u32, src_height: u32, dst_width: u32, dst_height: u32,
    channels: u32, center_x: f32, center_y: f32, inner: f32, outer: f32, start: f32,
}
@group(0) @binding(2) var<uniform> p: Params;

fn texel(x: i32, y: i32, c: u32) -> f32 {
    let cx = u32(clamp(x, 0, i32(p.src_width) - 1));
    let cy = u32(clamp(y, 0, i32(p.src_height) - 1));
    return src[(cy * p.src_width + cx) * p.channels + c];
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.dst_width * p.dst_height * p.channels) { return; }
    let c = i % p.channels;
    let pixel = i / p.channels;
    let x = pixel % p.dst_width;
    let y = pixel / p.dst_width;
    let angle = p.start + 6.283185307 * (f32(x) + 0.5) / f32(p.dst_width);
    let radius = p.outer - (p.outer - p.inner) * (f32(y) + 0.5) / f32(p.dst_height);
    let gx = p.center_x + radius * cos(angle) - 0.5;
    let gy = p.center_y + radius * sin(angle) - 0.5;
    let x0 = i32(floor(gx));
    let y0 = i32(floor(gy));
    let fx = gx - floor(gx);
    let fy = gy - floor(gy);
    let top = texel(x0, y0, c) * (1.0 - fx) + texel(x0 + 1, y0, c) * fx;
    let bottom = texel(x0, y0 + 1, c) * (1.0 - fx) + texel(x0 + 1, y0 + 1, c) * fx;
    dst[i] = clamp(floor(top * (1.0 - fy) + bottom * fy + 0.5), 0.0, 255.0);
}
";

#[cfg(feature = "compile")]
const HISTOGRAM: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read> mask: array<u32>;
@group(0) @binding(2) var<storage, read_write> bins: array<atomic<u32>>;
struct Params { count: u32, masked: u32 }
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    if (p.masked == 1u && ((mask[i / 4u] >> ((i % 4u) * 8u)) & 1u) == 0u) { return; }
    atomicAdd(&bins[u32(src[i])], 1u);
}
";

/// One pass of a separable filter along a row (`vertical` = 0) or a column (`vertical` = 1),
/// with the border pixels repeated. `cut` = 1 truncates the result to a whole gray level, like
/// an 8-bit image; 0 keeps the float.
#[cfg(feature = "compile")]
const SEPARABLE: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read> taps: array<f32>;
@group(0) @binding(2) var<storage, read_write> dst: array<f32>;
struct Params { width: u32, height: u32, radius: u32, vertical: u32, cut: u32 }
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.width * p.height) { return; }
    let x = i32(i % p.width);
    let y = i32(i / p.width);
    var acc = 0.0;
    for (var k = 0u; k < 2u * p.radius + 1u; k = k + 1u) {
        let offset = i32(k) - i32(p.radius);
        var at: u32;
        if (p.vertical == 1u) {
            at = u32(clamp(y + offset, 0, i32(p.height) - 1)) * p.width + u32(x);
        } else {
            at = u32(y) * p.width + u32(clamp(x + offset, 0, i32(p.width) - 1));
        }
        acc = acc + taps[k] * src[at];
    }
    if (p.cut == 1u) { acc = clamp(floor(acc), 0.0, 255.0); }
    dst[i] = acc;
}
";

/// Unsharp masking: `(1 + amount) * original - amount * blurred`, cut to a gray level.
#[cfg(feature = "compile")]
const UNSHARP: &str = r"
@group(0) @binding(0) var<storage, read> original: array<f32>;
@group(0) @binding(1) var<storage, read> blurred: array<f32>;
@group(0) @binding(2) var<storage, read_write> dst: array<f32>;
struct Params { count: u32, amount: f32 }
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    let v = (1.0 + p.amount) * original[i] - p.amount * blurred[i];
    dst[i] = clamp(floor(v), 0.0, 255.0);
}
";

/// The length of the Sobel gradient, cut to a whole number: `sqrt(h^2 + v^2)`.
#[cfg(feature = "compile")]
const SOBEL: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params { width: u32, height: u32 }
@group(0) @binding(2) var<uniform> p: Params;

fn at(x: i32, y: i32) -> f32 {
    let cx = clamp(x, 0, i32(p.width) - 1);
    let cy = clamp(y, 0, i32(p.height) - 1);
    return src[u32(cy) * p.width + u32(cx)];
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.width * p.height) { return; }
    let x = i32(i % p.width);
    let y = i32(i / p.width);
    let h = (at(x + 1, y - 1) + 2.0 * at(x + 1, y) + at(x + 1, y + 1))
          - (at(x - 1, y - 1) + 2.0 * at(x - 1, y) + at(x - 1, y + 1));
    let v = (at(x - 1, y + 1) + 2.0 * at(x, y + 1) + at(x + 1, y + 1))
          - (at(x - 1, y - 1) + 2.0 * at(x, y - 1) + at(x + 1, y - 1));
    dst[i] = floor(sqrt(h * h + v * v));
}
";

#[cfg(feature = "compile")]
const LUT: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read> table: array<f32>;
@group(0) @binding(2) var<storage, read_write> dst: array<f32>;
struct Params { count: u32 }
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    dst[i] = table[u32(src[i])];
}
";

#[cfg(feature = "compile")]
const ARITHMETIC: &str = r"
@group(0) @binding(0) var<storage, read> a: array<f32>;
@group(0) @binding(1) var<storage, read> b: array<f32>;
@group(0) @binding(2) var<storage, read_write> dst: array<f32>;
struct Params { count: u32, op: u32 }
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    let x = a[i];
    let y = b[i];
    var v: f32;
    switch (p.op) {
        case 0u: { v = min(x + y, 255.0); }
        case 1u: { v = max(x - y, 0.0); }
        case 2u: { v = abs(x - y); }
        case 3u: { v = min(x, y); }
        default: { v = max(x, y); }
    }
    dst[i] = v;
}
";

/// Turns by a multiple of 90 degrees clockwise (`rotate` 0 to 3), then mirrors (`flip` 1 is
/// left to right, 2 is top to bottom). Moves whole pixels of any number of channels.
#[cfg(feature = "compile")]
const ORIENT: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params { width: u32, height: u32, channels: u32, rotate: u32, flip: u32 }
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    var out_w = p.width;
    var out_h = p.height;
    if (p.rotate == 1u || p.rotate == 3u) { out_w = p.height; out_h = p.width; }
    if (i >= out_w * out_h) { return; }
    let x = i % out_w;
    let y = i / out_w;
    var tx = x;
    var ty = y;
    if (p.flip == 1u) { tx = out_w - 1u - x; }
    if (p.flip == 2u) { ty = out_h - 1u - y; }
    var sx: u32;
    var sy: u32;
    switch (p.rotate) {
        case 1u: { sx = ty; sy = p.height - 1u - tx; }
        case 2u: { sx = p.width - 1u - tx; sy = p.height - 1u - ty; }
        case 3u: { sx = p.width - 1u - ty; sy = tx; }
        default: { sx = tx; sy = ty; }
    }
    for (var c = 0u; c < p.channels; c = c + 1u) {
        dst[i * p.channels + c] = src[(sy * p.width + sx) * p.channels + c];
    }
}
";

/// A weighted sum of the neighborhood, with the border pixels repeated: the CPU convolve tool.
#[cfg(feature = "compile")]
const CONVOLVE: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read> weights: array<f32>;
@group(0) @binding(2) var<storage, read_write> dst: array<f32>;
struct Params {
    width: u32, height: u32, kw: u32, kh: u32, divisor: f32, offset: f32, absolute: u32,
}
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.width * p.height) { return; }
    let x = i32(i % p.width);
    let y = i32(i / p.width);
    var total = 0.0;
    for (var ky = 0u; ky < p.kh; ky = ky + 1u) {
        let sy = clamp(y + i32(ky) - i32(p.kh / 2u), 0, i32(p.height) - 1);
        for (var kx = 0u; kx < p.kw; kx = kx + 1u) {
            let sx = clamp(x + i32(kx) - i32(p.kw / 2u), 0, i32(p.width) - 1);
            total = total + weights[ky * p.kw + kx] * src[u32(sy) * p.width + u32(sx)];
        }
    }
    var v = total / p.divisor + p.offset;
    if (p.absolute == 1u) { v = abs(v); }
    dst[i] = clamp(floor(v + 0.5), 0.0, 255.0);
}
";

/// Anything that is not zero becomes 255.
#[cfg(feature = "compile")]
const BINARIZE: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params { count: u32 }
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    dst[i] = select(0.0, 255.0, src[i] != 0.0);
}
";

/// The largest (`take_min` = 0) or smallest (1) value of a row, a column (`shape` 0, 1) or the
/// cross of a pixel and its four neighbours (2), over `radius` pixels either way. Pixels outside
/// the image are left out, so an object at the border is not eroded by the border.
#[cfg(feature = "compile")]
const MORPH: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params { width: u32, height: u32, radius: u32, shape: u32, take_min: u32 }
@group(0) @binding(2) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.width * p.height) { return; }
    let x = i32(i % p.width);
    let y = i32(i / p.width);
    var best = src[i];
    if (p.shape == 2u) {
        for (var k = 0u; k < 4u; k = k + 1u) {
            var nx = x;
            var ny = y;
            if (k == 0u) { nx = x - 1; }
            if (k == 1u) { nx = x + 1; }
            if (k == 2u) { ny = y - 1; }
            if (k == 3u) { ny = y + 1; }
            if (nx < 0 || ny < 0 || nx >= i32(p.width) || ny >= i32(p.height)) { continue; }
            let v = src[u32(ny) * p.width + u32(nx)];
            if (p.take_min == 1u) { best = min(best, v); } else { best = max(best, v); }
        }
    } else {
        let r = i32(p.radius);
        for (var d = -r; d <= r; d = d + 1) {
            var nx = x;
            var ny = y;
            if (p.shape == 0u) { nx = x + d; } else { ny = y + d; }
            if (nx < 0 || ny < 0 || nx >= i32(p.width) || ny >= i32(p.height)) { continue; }
            let v = src[u32(ny) * p.width + u32(nx)];
            if (p.take_min == 1u) { best = min(best, v); } else { best = max(best, v); }
        }
    }
    dst[i] = best;
}
";

/// Changes the layout, the sample type and the bit depth, like the CPU convert tool. Values are
/// taken as 0 to 1 (8-bit divided by 255, 16-bit by its bit depth's maximum, float as it is).
#[cfg(feature = "compile")]
const CONVERT: &str = r"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
struct Params {
    pixels: u32, in_channels: u32, in_divisor: f32, in_clamp: u32,
    out_channels: u32, out_scale: f32, out_cut: u32,
}
@group(0) @binding(2) var<uniform> p: Params;

fn unit(v: f32) -> f32 {
    var u = v / p.in_divisor;
    if (p.in_clamp == 1u) { u = min(u, 1.0); }
    return u;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.pixels) { return; }
    let b = i * p.in_channels;
    var rgba = vec4<f32>(1.0);
    if (p.in_channels == 1u) {
        let v = unit(src[b]);
        rgba = vec4<f32>(v, v, v, 1.0);
    } else {
        rgba.x = unit(src[b]);
        rgba.y = unit(src[b + 1u]);
        rgba.z = unit(src[b + 2u]);
        if (p.in_channels == 4u) { rgba.w = unit(src[b + 3u]); }
    }
    var out = array<f32, 4>(0.0, 0.0, 0.0, 0.0);
    if (p.out_channels == 1u) {
        out[0] = 0.299 * rgba.x + 0.587 * rgba.y + 0.114 * rgba.z;
    } else {
        out[0] = rgba.x;
        out[1] = rgba.y;
        out[2] = rgba.z;
        out[3] = rgba.w;
    }
    for (var c = 0u; c < p.out_channels; c = c + 1u) {
        var v = out[c];
        if (p.out_cut == 1u) { v = floor(clamp(v, 0.0, 1.0) * p.out_scale + 0.5); }
        dst[i * p.out_channels + c] = v;
    }
}
";

/// Golden-image comparison: how far a pixel is outside the golden image's lowest and highest
/// value nearby, as a difference image and a black and white defect image.
#[cfg(feature = "compile")]
const GAP: &str = r"
@group(0) @binding(0) var<storage, read> image: array<f32>;
@group(0) @binding(1) var<storage, read> low: array<f32>;
@group(0) @binding(2) var<storage, read> high: array<f32>;
@group(0) @binding(3) var<storage, read_write> difference: array<f32>;
@group(0) @binding(4) var<storage, read_write> defects: array<f32>;
struct Params { count: u32, threshold: f32 }
@group(0) @binding(5) var<uniform> p: Params;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = gid.y * (groups.x * 64u) + gid.x;
    if (i >= p.count) { return; }
    var gap = max(low[i] - image[i], 0.0);
    if (image[i] > high[i]) { gap = image[i] - high[i]; }
    difference[i] = gap;
    defects[i] = select(0.0, 255.0, gap > p.threshold);
}
";

/// The taps of a Gaussian of standard deviation `sigma`, as `imageproc` builds them: a radius
/// of twice the sigma rounded up, normalised to a sum of one.
fn gaussian_taps(sigma: f32) -> Vec<f32> {
    let radius = (2.0 * sigma).ceil() as usize;
    let pdf = |x: f32| {
        (1.0 / (sigma * (2.0 * std::f32::consts::PI).sqrt()))
            * (-x * x / (2.0 * sigma * sigma)).exp()
    };
    let mut taps = vec![0.0_f32; 2 * radius + 1];
    for i in 0..=radius {
        taps[radius + i] = pdf(i as f32);
        taps[radius - i] = pdf(i as f32);
    }
    let sum: f32 = taps.iter().sum();
    taps.iter_mut().for_each(|tap| *tap /= sum);
    taps
}

/// The color ranges of [`Gpu::color_threshold`]: hue in degrees, saturation and value from 0 to
/// 255, each as `(low, high)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorRanges {
    /// Hue in degrees, 0 to 360. `low` above `high` wraps through 0.
    pub hue: (f32, f32),
    /// Saturation, 0 (gray) to 255 (pure color).
    pub saturation: (f32, f32),
    /// Value (the largest of red, green and blue), 0 to 255.
    pub value: (f32, f32),
}

fn mono8() -> PixelFormat {
    PixelFormat::MONO8
}

impl Gpu {
    /// The `(mode, max)` words the 8-bit conversion kernels take for a pixel format.
    fn sample_words(format: PixelFormat) -> (u32, u32) {
        match format.sample() {
            SampleType::U8 => (0, 255),
            SampleType::U16 => (1, (1_u32 << format.bit_depth()) - 1),
            SampleType::F32 => (2, 255),
        }
    }

    /// An 8-bit mono image of the gray values of `image`, whatever its layout and sample type:
    /// luma with the usual weights for color, 16-bit scaled by its bit depth, floats taken as 0
    /// to 1, all rounded to whole numbers like the CPU tools.
    ///
    /// # Errors
    ///
    /// [`GpuError::TooLarge`] when the result does not fit in a GPU buffer.
    pub fn to_gray(&self, image: &GpuImage) -> Result<GpuImage, GpuError> {
        let format = image.format();
        if format == mono8() {
            return Ok(image.clone());
        }
        let (mode, max) = Self::sample_words(format);
        let out = self.create_image(image.width(), image.height(), mono8())?;
        let pixels = image.width() * image.height();
        self.run(
            "to_gray",
            &[&image.buffer, &out.buffer],
            bytemuck::cast_slice(&[pixels, format.channels() as u32, mode, max]),
            u64::from(pixels),
        );
        Ok(out)
    }

    /// An 8-bit image the way the CPU tools that keep color see it: RGB for RGB and RGBA
    /// (the alpha channel is dropped), mono for everything else.
    ///
    /// # Errors
    ///
    /// [`GpuError::TooLarge`] when the result does not fit in a GPU buffer.
    pub fn to_8bit(&self, image: &GpuImage) -> Result<GpuImage, GpuError> {
        let format = image.format();
        if !matches!(format.layout(), Layout::Rgb | Layout::Rgba) {
            return self.to_gray(image);
        }
        if format == PixelFormat::RGB8 {
            return Ok(image.clone());
        }
        let (mode, max) = Self::sample_words(format);
        let out = self.create_image(image.width(), image.height(), PixelFormat::RGB8)?;
        let pixels = image.width() * image.height();
        self.run(
            "to_rgb",
            &[&image.buffer, &out.buffer],
            bytemuck::cast_slice(&[pixels, format.channels() as u32, mode, max]),
            u64::from(pixels),
        );
        Ok(out)
    }

    fn require_mono8(image: &GpuImage) -> Result<(), GpuError> {
        if image.format() == mono8() {
            Ok(())
        } else {
            Err(GpuError::Invalid(format!(
                "expected an 8-bit mono image, got {}",
                image.format()
            )))
        }
    }

    /// Black and white: 255 where the gray value is above `level`, else 0; the other way round
    /// when `invert` is set.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn threshold(
        &self,
        gray: &GpuImage,
        level: u8,
        invert: bool,
    ) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        let out = self.create_image(gray.width(), gray.height(), mono8())?;
        let count = gray.width() * gray.height();
        self.run(
            "threshold",
            &[&gray.buffer, &out.buffer],
            bytemuck::cast_slice(&[count, f32::from(level).to_bits(), u32::from(invert)]),
            u64::from(count),
        );
        Ok(out)
    }

    /// Black and white from color: 255 where hue (degrees), saturation and value (0 to 255) are
    /// inside the ranges, `(low, high)` each; the other way round when `invert` is set. A hue
    /// range with `low` above `high` wraps through 0.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `rgb` is not 8-bit RGB.
    pub fn color_threshold(
        &self,
        rgb: &GpuImage,
        ranges: ColorRanges,
        invert: bool,
    ) -> Result<GpuImage, GpuError> {
        if rgb.format() != PixelFormat::RGB8 {
            return Err(GpuError::Invalid(format!(
                "expected an 8-bit RGB image, got {}",
                rgb.format()
            )));
        }
        let out = self.create_image(rgb.width(), rgb.height(), mono8())?;
        let count = rgb.width() * rgb.height();
        let bits = [
            ranges.hue.0,
            ranges.hue.1,
            ranges.saturation.0,
            ranges.saturation.1,
            ranges.value.0,
            ranges.value.1,
        ]
        .map(f32::to_bits);
        let mut words = vec![count, u32::from(invert)];
        words.extend(bits);
        self.run(
            "color_threshold",
            &[&rgb.buffer, &out.buffer],
            bytemuck::cast_slice(&words),
            u64::from(count),
        );
        Ok(out)
    }

    /// The ring between `inner` and `outer` pixels around `center`, unwrapped into a strip of
    /// `width` by `height` pixels (8-bit, RGB for color images, mono otherwise). Columns turn
    /// clockwise on screen from `start_deg` (0 is to the right of the center) through a whole
    /// turn; rows go from the outer radius at the top to the inner radius at the bottom.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] for a strip with a side of zero, or radii that are not
    /// `0 <= inner < outer`.
    pub fn polar_unwrap(
        &self,
        image: &GpuImage,
        center: (f32, f32),
        radii: (f32, f32),
        start_deg: f32,
        (width, height): (u32, u32),
    ) -> Result<GpuImage, GpuError> {
        if width == 0 || height == 0 || !(0.0 <= radii.0 && radii.0 < radii.1) {
            return Err(GpuError::Invalid(
                "a polar strip needs a size and 0 <= inner radius < outer radius".to_owned(),
            ));
        }
        let image = &self.to_8bit(image)?;
        let channels = image.format().channels() as u32;
        let out = self.create_image(width, height, image.format())?;
        let words = [
            image.width(),
            image.height(),
            width,
            height,
            channels,
            center.0.to_bits(),
            center.1.to_bits(),
            radii.0.to_bits(),
            radii.1.to_bits(),
            start_deg.to_radians().to_bits(),
        ];
        self.run(
            "polar_unwrap",
            &[&image.buffer, &out.buffer],
            bytemuck::cast_slice(&words),
            u64::from(width) * u64::from(height) * u64::from(channels),
        );
        Ok(out)
    }

    /// How many pixels have each gray value, 0 to 255.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn histogram(&self, gray: &GpuImage) -> Result<[u32; 256], GpuError> {
        self.histogram_of(gray, None)
    }

    /// How many of the pixels where `mask` is true have each gray value. `mask` has one entry
    /// per pixel, row by row.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono or the mask has the wrong size.
    pub fn histogram_of(
        &self,
        gray: &GpuImage,
        mask: Option<&[bool]>,
    ) -> Result<[u32; 256], GpuError> {
        Self::require_mono8(gray)?;
        let count = gray.width() * gray.height();
        if mask.is_some_and(|mask| mask.len() != count as usize) {
            return Err(GpuError::Invalid("the mask has the wrong size".to_owned()));
        }
        let bytes: Vec<u8> =
            mask.map_or_else(Vec::new, |mask| mask.iter().map(|m| u8::from(*m)).collect());
        let mask_buffer = self.storage_from(&bytes);
        let bins = self.storage(256 * 4);
        self.run(
            "histogram",
            &[&gray.buffer, &mask_buffer, &bins],
            bytemuck::cast_slice(&[count, u32::from(mask.is_some())]),
            u64::from(count),
        );
        let bytes = self.read(&bins, 256 * 4)?;
        let mut histogram = [0_u32; 256];
        for (slot, chunk) in histogram.iter_mut().zip(bytes.as_chunks::<4>().0.iter()) {
            *slot = u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        Ok(histogram)
    }

    /// Two passes of a Gaussian along rows and columns. `cut` truncates each pass to a whole
    /// gray level, which is what the 8-bit CPU blur does.
    fn separable(&self, gray: &GpuImage, sigma: f32, cut: bool) -> Result<GpuImage, GpuError> {
        let taps = gaussian_taps(sigma);
        let radius = (taps.len() / 2) as u32;
        let taps = self.storage_from(bytemuck::cast_slice(&taps));
        let (width, height) = (gray.width(), gray.height());
        let middle = self.create_image(width, height, gray.format())?;
        let out = self.create_image(width, height, gray.format())?;
        for (source, target, vertical) in [(gray, &middle, 0_u32), (&middle, &out, 1_u32)] {
            self.run(
                "separable",
                &[&source.buffer, &taps, &target.buffer],
                bytemuck::cast_slice(&[width, height, radius, vertical, u32::from(cut)]),
                u64::from(width) * u64::from(height),
            );
        }
        Ok(out)
    }

    /// Gaussian blur of an 8-bit mono image.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn gaussian_blur(&self, gray: &GpuImage, sigma: f32) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        self.separable(gray, sigma, true)
    }

    /// Unsharp masking of an 8-bit mono image: `output = input + amount * (input - blurred)`.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn sharpen(&self, gray: &GpuImage, sigma: f32, amount: f32) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        let blurred = self.separable(gray, sigma, false)?;
        let out = self.create_image(gray.width(), gray.height(), mono8())?;
        let count = gray.width() * gray.height();
        self.run(
            "unsharp",
            &[&gray.buffer, &blurred.buffer, &out.buffer],
            bytemuck::cast_slice(&[count, amount.to_bits()]),
            u64::from(count),
        );
        Ok(out)
    }

    /// The length of the Sobel gradient of an 8-bit mono image, as a 16-bit mono image.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn sobel_magnitude(&self, gray: &GpuImage) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        let format = PixelFormat::new(SampleType::U16, Layout::Mono, 16)
            .map_err(|error| GpuError::Invalid(error.to_string()))?;
        let out = self.create_image(gray.width(), gray.height(), format)?;
        self.run(
            "sobel",
            &[&gray.buffer, &out.buffer],
            bytemuck::cast_slice(&[gray.width(), gray.height()]),
            u64::from(gray.width()) * u64::from(gray.height()),
        );
        Ok(out)
    }

    /// Maps every gray value through `table`: pixel value `v` becomes `table[v]`.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn apply_table(&self, gray: &GpuImage, table: &[u8; 256]) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        let floats: Vec<f32> = table.iter().map(|v| f32::from(*v)).collect();
        let table = self.storage_from(bytemuck::cast_slice(&floats));
        let out = self.create_image(gray.width(), gray.height(), mono8())?;
        let count = gray.width() * gray.height();
        self.run(
            "lut",
            &[&gray.buffer, &table, &out.buffer],
            bytemuck::cast_slice(&[count]),
            u64::from(count),
        );
        Ok(out)
    }

    /// Combines two 8-bit mono images of the same size, pixel by pixel. `operation` is
    /// `add` or `subtract` (both stop at 0 and 255), `difference`, `min` or `max`.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when an image is not 8-bit mono, the sizes differ, or the
    /// operation is unknown.
    pub fn arithmetic(
        &self,
        a: &GpuImage,
        b: &GpuImage,
        operation: &str,
    ) -> Result<GpuImage, GpuError> {
        Self::require_mono8(a)?;
        Self::require_mono8(b)?;
        if (a.width(), a.height()) != (b.width(), b.height()) {
            return Err(GpuError::Invalid(format!(
                "the images differ in size: {}x{} and {}x{}",
                a.width(),
                a.height(),
                b.width(),
                b.height()
            )));
        }
        let op = match operation {
            "add" => 0_u32,
            "subtract" => 1,
            "difference" => 2,
            "min" => 3,
            "max" => 4,
            other => return Err(GpuError::Invalid(format!("unknown operation '{other}'"))),
        };
        let out = self.create_image(a.width(), a.height(), mono8())?;
        let count = a.width() * a.height();
        self.run(
            "arithmetic",
            &[&a.buffer, &b.buffer, &out.buffer],
            bytemuck::cast_slice(&[count, op]),
            u64::from(count),
        );
        Ok(out)
    }

    /// Turns an image clockwise by `degrees` (0, 90, 180 or 270), then mirrors it: `flip` 1 left to
    /// right, 2 top to bottom, 0 not at all. Like the CPU tool, the result is 8-bit RGB for
    /// color images and 8-bit mono for the rest.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] for an angle that is not a multiple of 90.
    pub fn orient(&self, image: &GpuImage, degrees: u32, flip: u32) -> Result<GpuImage, GpuError> {
        let image = &self.to_8bit(image)?;
        let format = image.format();
        let rotate = match degrees {
            0 => 0_u32,
            90 => 1,
            180 => 2,
            270 => 3,
            other => return Err(GpuError::Invalid(format!("cannot turn by {other} degrees"))),
        };
        let (width, height) = if rotate % 2 == 1 {
            (image.height(), image.width())
        } else {
            (image.width(), image.height())
        };
        let out = self.create_image(width, height, format)?;
        self.run(
            "orient",
            &[&image.buffer, &out.buffer],
            bytemuck::cast_slice(&[
                image.width(),
                image.height(),
                format.channels() as u32,
                rotate,
                flip,
            ]),
            u64::from(width) * u64::from(height),
        );
        Ok(out)
    }

    /// Convolves an 8-bit mono image with `kernel` (odd rows and columns, row by row): the
    /// weighted sum, divided by `divisor`, plus `offset`, optionally made positive, rounded and
    /// cut to 0 to 255. Border pixels repeat.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono or the kernel is empty or ragged.
    pub fn convolve(
        &self,
        gray: &GpuImage,
        kernel: &[Vec<f32>],
        divisor: f32,
        offset: f32,
        absolute: bool,
    ) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        let columns = kernel.first().map_or(0, Vec::len);
        if columns == 0 || kernel.iter().any(|row| row.len() != columns) {
            return Err(GpuError::Invalid(
                "the kernel is empty or ragged".to_owned(),
            ));
        }
        let weights: Vec<f32> = kernel.iter().flatten().copied().collect();
        let weights = self.storage_from(bytemuck::cast_slice(&weights));
        let out = self.create_image(gray.width(), gray.height(), mono8())?;
        self.run(
            "convolve",
            &[&gray.buffer, &weights, &out.buffer],
            bytemuck::cast_slice(&[
                gray.width(),
                gray.height(),
                columns as u32,
                kernel.len() as u32,
                divisor.to_bits(),
                offset.to_bits(),
                u32::from(absolute),
            ]),
            u64::from(gray.width()) * u64::from(gray.height()),
        );
        Ok(out)
    }

    /// Binary morphology like the CPU tool: anything not zero is foreground. `operation` is
    /// `erode`, `dilate`, `open` or `close`, with a `radius` in pixels and a square or
    /// `diamond` neighborhood. Pixels outside the image do not count.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono or the operation is unknown.
    pub fn morphology(
        &self,
        gray: &GpuImage,
        operation: &str,
        radius: u32,
        diamond: bool,
    ) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        let steps: &[bool] = match operation {
            "erode" => &[true],
            "dilate" => &[false],
            "open" => &[true, false],
            "close" => &[false, true],
            other => return Err(GpuError::Invalid(format!("unknown operation '{other}'"))),
        };
        let count = gray.width() * gray.height();
        let mut current = self.create_image(gray.width(), gray.height(), mono8())?;
        self.run(
            "binarize",
            &[&gray.buffer, &current.buffer],
            bytemuck::cast_slice(&[count]),
            u64::from(count),
        );
        for &take_min in steps {
            // A square is a row pass and a column pass; a diamond is the cross, `radius` times.
            let passes: Vec<(u32, u32)> = if diamond {
                (0..radius).map(|_| (2, 1)).collect()
            } else {
                vec![(0, radius), (1, radius)]
            };
            for (shape, reach) in passes {
                let next = self.create_image(gray.width(), gray.height(), mono8())?;
                self.run(
                    "morphology",
                    &[&current.buffer, &next.buffer],
                    bytemuck::cast_slice(&[
                        gray.width(),
                        gray.height(),
                        reach,
                        shape,
                        u32::from(take_min),
                    ]),
                    u64::from(count),
                );
                current = next;
            }
        }
        Ok(current)
    }

    /// Converts an image to another layout (mono, RGB or RGBA), sample type and bit depth, like
    /// the CPU convert tool. Mono is the weighted sum of red, green and blue.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] for a bit depth that does not fit the sample type, or a Bayer
    /// target.
    pub fn convert(
        &self,
        image: &GpuImage,
        layout: Layout,
        sample: SampleType,
        bit_depth: u8,
    ) -> Result<GpuImage, GpuError> {
        let depth = match sample {
            SampleType::U8 => 8,
            SampleType::U16 => bit_depth,
            SampleType::F32 => 32,
        };
        if matches!(layout, Layout::Bayer(_)) {
            return Err(GpuError::Invalid(
                "cannot convert to a Bayer layout".to_owned(),
            ));
        }
        let target = PixelFormat::new(sample, layout, depth)
            .map_err(|error| GpuError::Invalid(error.to_string()))?;
        let source = image.format();
        let (in_divisor, in_clamp) = match source.sample() {
            SampleType::U8 => (255.0_f32, 0_u32),
            SampleType::U16 => (((1_u32 << source.bit_depth()) - 1) as f32, 1),
            SampleType::F32 => (1.0, 0),
        };
        let (out_scale, out_cut) = match sample {
            SampleType::U8 => (255.0_f32, 1_u32),
            SampleType::U16 => (((1_u32 << depth) - 1) as f32, 1),
            SampleType::F32 => (1.0, 0),
        };
        let out = self.create_image(image.width(), image.height(), target)?;
        let pixels = image.width() * image.height();
        self.run(
            "convert",
            &[&image.buffer, &out.buffer],
            bytemuck::cast_slice(&[
                pixels,
                source.channels() as u32,
                in_divisor.to_bits(),
                in_clamp,
                target.channels() as u32,
                out_scale.to_bits(),
                out_cut,
            ]),
            u64::from(pixels),
        );
        Ok(out)
    }

    /// The lowest (`take_min`) or highest gray value within `radius` pixels of every pixel, in
    /// a square window cut off at the image border.
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when `gray` is not 8-bit mono.
    pub fn window_extremum(
        &self,
        gray: &GpuImage,
        radius: u32,
        take_min: bool,
    ) -> Result<GpuImage, GpuError> {
        Self::require_mono8(gray)?;
        let count = u64::from(gray.width()) * u64::from(gray.height());
        let mut current = gray.clone();
        for shape in [0_u32, 1] {
            let next = self.create_image(gray.width(), gray.height(), mono8())?;
            self.run(
                "morphology",
                &[&current.buffer, &next.buffer],
                bytemuck::cast_slice(&[
                    gray.width(),
                    gray.height(),
                    radius,
                    shape,
                    u32::from(take_min),
                ]),
                count,
            );
            current = next;
        }
        Ok(current)
    }

    /// Compares an image with a golden image of the same size. A pixel's difference is how far
    /// it is above the highest or below the lowest golden value within `tolerance` pixels; it is
    /// a defect when that is more than `threshold`. Returns the difference image and the defect
    /// image (255 where there is a defect).
    ///
    /// # Errors
    ///
    /// [`GpuError::Invalid`] when an image is not 8-bit mono or the sizes differ.
    pub fn compare_golden(
        &self,
        image: &GpuImage,
        golden: &GpuImage,
        tolerance: u32,
        threshold: u8,
    ) -> Result<(GpuImage, GpuImage), GpuError> {
        Self::require_mono8(image)?;
        Self::require_mono8(golden)?;
        if (image.width(), image.height()) != (golden.width(), golden.height()) {
            return Err(GpuError::Invalid(format!(
                "the images differ in size: {}x{} and {}x{}",
                image.width(),
                image.height(),
                golden.width(),
                golden.height()
            )));
        }
        let low = self.window_extremum(golden, tolerance, true)?;
        let high = self.window_extremum(golden, tolerance, false)?;
        let difference = self.create_image(image.width(), image.height(), mono8())?;
        let defects = self.create_image(image.width(), image.height(), mono8())?;
        let count = image.width() * image.height();
        self.run(
            "golden_gap",
            &[
                &image.buffer,
                &low.buffer,
                &high.buffer,
                &difference.buffer,
                &defects.buffer,
            ],
            bytemuck::cast_slice(&[count, f32::from(threshold).to_bits()]),
            u64::from(count),
        );
        Ok((difference, defects))
    }
}

#[cfg(feature = "compile")]
/// Every kernel of this file: its name and its WGSL text.
pub(crate) fn kernels() -> Vec<(&'static str, String)> {
    vec![
        ("to_gray", TO_GRAY.replace("%TO8%", TO8)),
        ("to_rgb", TO_RGB.replace("%TO8%", TO8)),
        ("threshold", THRESHOLD.to_owned()),
        ("color_threshold", COLOR_THRESHOLD.to_owned()),
        ("polar_unwrap", POLAR.to_owned()),
        ("histogram", HISTOGRAM.to_owned()),
        ("separable", SEPARABLE.to_owned()),
        ("unsharp", UNSHARP.to_owned()),
        ("sobel", SOBEL.to_owned()),
        ("lut", LUT.to_owned()),
        ("arithmetic", ARITHMETIC.to_owned()),
        ("orient", ORIENT.to_owned()),
        ("convolve", CONVOLVE.to_owned()),
        ("binarize", BINARIZE.to_owned()),
        ("morphology", MORPH.to_owned()),
        ("golden_gap", GAP.to_owned()),
        ("convert", CONVERT.to_owned()),
    ]
}
