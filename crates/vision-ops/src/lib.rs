//! Image primitives shared by the VisionCraft tools.
//!
//! The tools depend only on `tool-api` and on this crate. `image` and `imageproc` are used
//! only in here, so they can be replaced without touching a tool.

mod convert;
mod correlate;
mod edges;
mod geometry;
mod mask;
mod pose;
mod shape;

pub use convert::{from_gray8, from_rgb8, to_gray8, to_rgb8, to_unit};
pub use correlate::{Match, match_zncc, match_zncc_pose};
pub use edges::{
    EdgeSearch, Pick, Polarity, ProfileEdge, edge_points_in_rect, edge_points_on_rays, find_edges,
    pick_edge, profile_along, rect_axes, rect_of, rect_profile, ring_of, sample,
};
pub use geometry::{fit_affine, fit_circle, fit_ellipse, fit_line, robust_circle, robust_line};
pub use mask::Mask;
pub use pose::{PoseMatch, PoseScorer, PoseSearch, Request};
pub use shape::{Sense, ShapeMatch, ShapeSearch, match_shape};
