//! The example program of the first start.

use super::*;

impl Project {
    /// A small example program: grab, threshold, count blobs. For the first start of the studio and
    /// for tests. `tools` must hold the tools it names.
    #[must_use]
    pub fn example(tools: Registry) -> (Self, Vec<(NodeId, NodePosition)>) {
        let mut project = Self::new(tools);
        project.job.name = "Count blobs".to_owned();
        let mut placed = Vec::new();
        let mut previous: Option<NodeId> = None;
        for (index, tool) in ["vision.acquire", "vision.threshold", "vision.blob"]
            .into_iter()
            .enumerate()
        {
            if let Ok(id) = project.add_tool(tool) {
                if tool == "vision.acquire" {
                    project.set_param(id, "device", tool_api::ParamValue::Text("cam".to_owned()));
                }
                // The tools and ports named here exist and have the same types, so the wire and
                // the write cannot be refused.
                if let Some(before) = previous {
                    let _ = project.connect(before, "image", id, "image");
                }
                if tool == "vision.blob" {
                    let count = project.add_tag("Blob count", PortType::Integer(IntKind::DInt));
                    let _ = project.set_write(id, "count", Some(count));
                }
                previous = Some(id);
                placed.push((
                    id,
                    NodePosition {
                        x: 20.0 + 150.0 * index as f32,
                        y: 60.0,
                    },
                ));
            }
        }
        (project, placed)
    }
}
