//! The small pictures under the nodes of the node editor: what each node made in the last scan.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use eframe::egui;
use visioncore::NodeId;

use crate::local_run::LocalRun;

/// How often the pictures are made again while the program runs on its own.
const CONTINUOUS_INTERVAL: Duration = Duration::from_millis(200);

/// The pictures under the nodes of the folder on show.
#[derive(Default)]
pub struct NodePreviews {
    textures: BTreeMap<NodeId, egui::TextureHandle>,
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
        self.textures.get(&node)
    }

    /// How many nodes have a picture.
    #[must_use]
    pub fn count(&self) -> usize {
        self.textures.len()
    }

    /// Forgets every picture.
    pub fn clear(&mut self) {
        self.textures.clear();
        self.made_for = None;
        self.made_at = None;
    }

    /// Makes the pictures again when the scan or the folder is not the one they come from. While
    /// the program runs on its own (`continuous`) that happens only a few times a second, because
    /// each picture is read back from the GPU.
    pub fn refresh(
        &mut self,
        ctx: &egui::Context,
        local: &LocalRun,
        scope: &[NodeId],
        nodes: impl Iterator<Item = NodeId>,
        scan: u64,
        continuous: bool,
    ) {
        let wanted = (scan, scope.to_vec());
        if self.made_for.as_ref() == Some(&wanted) {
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
        self.textures.clear();
        for node in nodes {
            let mut path = scope.to_vec();
            path.push(node);
            let Some(frame) = local.node_frame(&path) else {
                continue;
            };
            if let Some(color) = frame.image().ok().and_then(thumbnail) {
                let handle = ctx.load_texture(
                    format!("node-preview-{node:?}"),
                    color,
                    egui::TextureOptions::LINEAR,
                );
                self.textures.insert(node, handle);
            }
        }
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
