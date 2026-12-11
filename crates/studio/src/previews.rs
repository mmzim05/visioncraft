//! The small pictures under the nodes of the node editor: what each node made in the last scan.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui;
use visioncore::NodeId;

use runtime::Frame;

use crate::local_run::LocalRun;

/// How often the pictures are made again while the program runs on its own.
const CONTINUOUS_INTERVAL: Duration = Duration::from_millis(200);

/// Why and when the pictures are made again.
#[derive(Clone, Copy)]
pub struct Refresh {
    /// The scan the pictures should come from.
    pub scan: u64,
    /// A scan just ended: make them again even when the scan number is the one they come from.
    pub force: bool,
    /// The program runs on its own, so make them at most a few times a second.
    pub continuous: bool,
}

/// The pictures under the nodes of the folder on show.
#[derive(Default)]
pub struct NodePreviews {
    /// Each node's picture, with the frame it was made from: a node whose frame did not change
    /// keeps its picture.
    pictures: BTreeMap<NodeId, (Arc<Frame>, egui::TextureHandle)>,
    /// The scan and the folder the pictures come from.
    made_for: Option<(u64, Vec<NodeId>)>,
    made_at: Option<Instant>,
}

impl NodePreviews {
    /// The longest side of a picture, in pixels.
    pub const LARGEST: u32 = 128;

    /// The picture under `node`, when it made an image.
    #[must_use]
    pub fn get(&self, node: NodeId) -> Option<&egui::TextureHandle> {
        self.pictures.get(&node).map(|(_, texture)| texture)
    }

    /// How many nodes have a picture.
    #[must_use]
    pub fn count(&self) -> usize {
        self.pictures.len()
    }

    /// Forgets every picture.
    pub fn clear(&mut self) {
        self.pictures.clear();
        self.made_for = None;
        self.made_at = None;
    }

    /// Makes the pictures again when the scan or the folder is not the one they come from, or
    /// when `force` says a scan just ended (a program that was deployed again counts its scans
    /// from one). While the program runs on its own (`continuous`) that happens only a few times
    /// a second, because each picture is read back from the GPU. A node whose frame is the one
    /// its picture was made from keeps the picture.
    pub fn refresh(
        &mut self,
        ctx: &egui::Context,
        local: &LocalRun,
        scope: &[NodeId],
        nodes: impl Iterator<Item = NodeId>,
        when: Refresh,
    ) {
        let Refresh {
            scan,
            force,
            continuous,
        } = when;
        let wanted = (scan, scope.to_vec());
        if !force && self.made_for.as_ref() == Some(&wanted) {
            return;
        }
        let same_folder = self
            .made_for
            .as_ref()
            .is_some_and(|(_, folder)| folder == scope);
        if continuous
            && same_folder
            && self
                .made_at
                .is_some_and(|at| at.elapsed() < CONTINUOUS_INTERVAL)
        {
            return;
        }
        if !same_folder {
            self.pictures.clear();
        }
        let mut kept = BTreeMap::new();
        for node in nodes {
            let mut path = scope.to_vec();
            path.push(node);
            let Some(frame) = local.node_frame(&path) else {
                continue;
            };
            if let Some((old, texture)) = self.pictures.remove(&node)
                && Arc::ptr_eq(&old, &frame)
            {
                kept.insert(node, (old, texture));
                continue;
            }
            if let Some(color) = frame.image().ok().and_then(thumbnail) {
                let texture = ctx.load_texture(
                    format!("node-preview-{node:?}"),
                    color,
                    egui::TextureOptions::LINEAR,
                );
                kept.insert(node, (frame, texture));
            }
        }
        self.pictures = kept;
        self.made_for = Some(wanted);
        self.made_at = Some(Instant::now());
    }
}

/// The image shrunk to fit [`NodePreviews::LARGEST`].
fn thumbnail(image: &tool_api::Image) -> Option<egui::ColorImage> {
    let rgb = vision_toolkit::to_rgb8(image).ok()?;
    let (width, height) = rgb.dimensions();
    let scale = (NodePreviews::LARGEST as f32 / width.max(height) as f32).min(1.0);
    let small = image::imageops::thumbnail(
        &rgb,
        ((width as f32 * scale).round() as u32).max(1),
        ((height as f32 * scale).round() as u32).max(1),
    );
    let size = [small.width() as usize, small.height() as usize];
    Some(egui::ColorImage::from_rgb(size, small.as_raw()))
}
