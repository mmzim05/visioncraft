//! The example program of the first start.

use super::*;

/// One of the example programs: a chain of tools, each fed the picture of the one before, and the
/// output of the last that is written to a tag.
struct Example {
    name: &'static str,
    tools: &'static [&'static str],
    /// The output of the last tool, the name of the tag it is written to and its type.
    result: (&'static str, &'static str, PortType),
}

const EXAMPLES: [Example; 9] = [
    Example {
        name: "Count blobs",
        tools: &["vision.acquire", "vision.threshold", "vision.blob"],
        result: ("count", "Blob count", PortType::Integer(IntKind::DInt)),
    },
    Example {
        name: "Find a circle",
        tools: &["vision.acquire", "vision.find-circle"],
        result: ("found", "Circle found", PortType::Bool),
    },
    Example {
        name: "Find a line",
        tools: &["vision.acquire", "vision.find-line"],
        result: ("found", "Line found", PortType::Bool),
    },
    Example {
        name: "Measure brightness",
        tools: &["vision.acquire", "vision.region-stats"],
        result: ("mean", "Mean brightness", PortType::LReal),
    },
    Example {
        name: "Check the color",
        tools: &["vision.acquire", "vision.color-match"],
        result: ("match", "Color matches", PortType::Bool),
    },
    Example {
        name: "Read a barcode",
        tools: &["vision.acquire", "vision.id"],
        result: ("found", "Code found", PortType::Bool),
    },
    Example {
        name: "Read a printed line",
        tools: &["vision.acquire", "vision.ocr-classic"],
        result: ("found", "Text found", PortType::Bool),
    },
    Example {
        name: "Find flaws",
        tools: &["vision.acquire", "vision.flaw-detection"],
        result: ("count", "Flaw count", PortType::Integer(IntKind::DInt)),
    },
    Example {
        name: "Count edges along a line",
        tools: &["vision.acquire", "vision.caliper"],
        result: ("count", "Edge count", PortType::Integer(IntKind::DInt)),
    },
];

impl Project {
    /// The names of the example programs, in the order [`Self::example_number`] takes them.
    #[must_use]
    pub fn example_names() -> Vec<&'static str> {
        EXAMPLES.iter().map(|example| example.name).collect()
    }

    /// A small example program: grab, threshold, count blobs. For the first start of the studio and
    /// for tests. `tools` must hold the tools it names.
    #[must_use]
    pub fn example(tools: Registry) -> (Self, Vec<(NodeId, NodePosition)>) {
        Self::example_number(tools, 0)
    }

    /// An example program by its number in [`Self::example_names`] (the first when there is no
    /// such number). `tools` must hold the tools it names.
    #[must_use]
    pub fn example_number(tools: Registry, number: usize) -> (Self, Vec<(NodeId, NodePosition)>) {
        let example = EXAMPLES.get(number).unwrap_or(&EXAMPLES[0]);
        let mut project = Self::new(tools);
        project.job.name = example.name.to_owned();
        let mut placed = Vec::new();
        let mut previous: Option<NodeId> = None;
        for (index, tool) in example.tools.iter().enumerate() {
            if let Ok(id) = project.add_tool(tool) {
                if *tool == "vision.acquire" {
                    project.set_param(id, "device", tool_api::ParamValue::Text("cam".to_owned()));
                }
                // The tools and ports named here exist and have the same types, so the wire and
                // the write cannot be refused.
                if let Some(before) = previous {
                    let _ = project.connect(before, "image", id, "image");
                }
                if index + 1 == example.tools.len() {
                    let (output, tag, port_type) = &example.result;
                    let tag = project.add_tag(tag, port_type.clone());
                    let _ = project.set_write(id, output, Some(tag));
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
