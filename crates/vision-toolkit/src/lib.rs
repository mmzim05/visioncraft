//! The functions the VisionCraft tools share: template matching, edge finding, fitting, conversion.
//!
//! The tools depend only on `tool-api` and on this crate. `image` and `imageproc` are used
//! only in here, so they can be replaced without touching a tool.

mod color;
mod convert;
mod correlate;
mod edges;
mod geometry;
mod histogram;
mod locate;
mod mask;
mod pose;
mod shape;

/// The image primitives the CPU tools build on. Only this crate depends on `imageproc`; a tool
/// reaches it through these names, so a replacement changes this one list.
pub mod primitives {
    pub use imageproc::contrast::{ThresholdType, equalize_histogram, otsu_level, threshold};
    pub use imageproc::distance_transform::Norm;
    pub use imageproc::filter::{gaussian_blur_f32, sharpen_gaussian};
    pub use imageproc::gradients::sobel_gradients;
    pub use imageproc::morphology::{close, dilate, erode, open};
    pub use imageproc::region_labelling::{Connectivity, connected_components};
}

pub use color::{delta_e, rgb_to_hsv, rgb_to_lab};
pub use convert::{from_gray8, from_rgb8, to_gray8, to_rgb8, to_unit};
pub use correlate::{
    FLAT_WINDOW, PosedTemplate, correlation_thresholds, correlation_top_level, posed_extent,
    posed_template,
};
#[cfg(feature = "reference")]
pub use correlate::{Match, match_zncc, match_zncc_pose};
pub use edges::{
    EdgeSearch, Pick, Polarity, ProfileEdge, Profiler, edge_points_in_rect, edge_points_on_rays,
    find_edges, pick_edge, profile_along, rect_axes, rect_of, rect_profile, ring_of, sample,
};
pub use geometry::{fit_affine, fit_circle, fit_ellipse, fit_line, robust_circle, robust_line};
pub use histogram::{equalize_lut, otsu_from_histogram};
pub use locate::{
    Area, locate_head_params, locate_inputs, locate_output, locate_outputs, locate_pose_params,
    range, search_area,
};
pub use mask::Mask;
pub use pose::{PoseMatch, PoseScorer, PoseSearch, Request, search as search_poses};
#[cfg(feature = "reference")]
pub use shape::match_shape;
pub use shape::{
    ModelPoint, Sense, ShapeMatch, ShapeSearch, edge_strength, model_radius, place_model,
    relative_scene_limit, shape_coarse_threshold, shape_models,
};
