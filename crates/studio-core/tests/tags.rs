//! Making a tag from the output of a node.

use std::error::Error;

use studio_core::Project;
use tool_api::{IntKind, PortType, Registry};
use visioncore::DataType;

fn tools() -> Registry {
    let mut tools = Registry::new();
    let _ = visiontools::register_all(&mut tools);
    tools
}

#[test]
fn a_new_tag_has_the_type_of_the_output_and_the_node_writes_to_it() -> Result<(), Box<dyn Error>> {
    let (mut project, _) = Project::example(tools());
    let blob = project
        .graph()
        .nodes
        .iter()
        .find(|(_, node)| node.name == "Blob")
        .map(|(id, _)| *id)
        .ok_or("the example has a Blob node")?;
    let tag = project.add_tag_for_output(blob, "count")?;
    let found = project.job.tags.tags.get(&tag).ok_or("the tag exists")?;
    // The example already has a tag called "Blob count".
    assert_eq!(found.name, "Blob count 2");
    assert_eq!(
        found.data_type,
        DataType::Scalar(PortType::Integer(IntKind::DInt))
    );
    assert_eq!(project.graph().nodes[&blob].writes.get("count"), Some(&tag));
    // A second one does not take the name of the first.
    let other = project.add_tag_for_output(blob, "count")?;
    assert_eq!(project.job.tags.tags[&other].name, "Blob count 3");
    Ok(())
}

#[test]
fn an_image_output_cannot_become_a_tag_and_leaves_nothing_behind() -> Result<(), Box<dyn Error>> {
    let (mut project, _) = Project::example(tools());
    let tags_before = project.job.tags.tags.len();
    let threshold = project
        .graph()
        .nodes
        .iter()
        .find(|(_, node)| node.name == "Threshold")
        .map(|(id, _)| *id)
        .ok_or("the example has a Threshold node")?;
    assert!(project.add_tag_for_output(threshold, "image").is_err());
    assert!(project.add_tag_for_output(threshold, "nothing").is_err());
    assert_eq!(project.job.tags.tags.len(), tags_before);
    Ok(())
}
