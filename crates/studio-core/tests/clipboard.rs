//! Copying nodes: the copies get new ids and keep the wires that make sense.

use std::error::Error;

use studio_core::Project;
use tool_api::Registry;
use visioncore::Binding;

fn tools() -> Registry {
    let mut tools = Registry::new();
    let _ = visiontools::register_all(&mut tools);
    tools
}

#[test]
fn copies_of_two_wired_nodes_are_wired_to_each_other() -> Result<(), Box<dyn Error>> {
    let (mut project, _) = Project::example(tools());
    let wired: Vec<_> = project
        .graph()
        .nodes
        .values()
        .filter(|node| {
            node.wire_sources()
                .iter()
                .any(|s| project.graph().nodes.contains_key(s))
        })
        .map(|node| (node.id, node.wire_sources()))
        .collect();
    let (target, sources) = wired.first().ok_or("the example has a wire")?.clone();
    let source = *sources.first().ok_or("a wire has a source")?;
    let before = project.graph().nodes.len();
    let clip = project.copy_nodes(&[source, target]);
    assert_eq!(clip.len(), 2);
    let pairs = project.paste_nodes(&clip);
    assert_eq!(project.graph().nodes.len(), before + 2);
    let new_of = |old| pairs.iter().find(|(o, _)| *o == old).map(|(_, n)| *n);
    let (new_source, new_target) = (
        new_of(source).ok_or("source copied")?,
        new_of(target).ok_or("target copied")?,
    );
    assert_ne!(new_source, source);
    let copy = &project.graph().nodes[&new_target];
    assert!(copy.wire_sources().contains(&new_source));
    assert!(!copy.wire_sources().contains(&source));
    Ok(())
}

#[test]
fn a_copy_of_a_node_alone_keeps_wires_from_nodes_that_are_still_there() -> Result<(), Box<dyn Error>>
{
    let (mut project, _) = Project::example(tools());
    let (target, sources) = project
        .graph()
        .nodes
        .values()
        .map(|node| (node.id, node.wire_sources()))
        .find(|(_, sources)| !sources.is_empty())
        .ok_or("the example has a wire")?;
    let pairs = project.paste_nodes(&project.copy_nodes(&[target]));
    let copy = &project.graph().nodes[&pairs[0].1];
    assert_eq!(copy.wire_sources(), sources);
    // Cut the source away and a copy made now has no wire to it.
    let clip = project.copy_nodes(&[target]);
    for source in &sources {
        project.remove_node(*source);
    }
    let pairs = project.paste_nodes(&clip);
    assert!(project.graph().nodes[&pairs[0].1].wire_sources().is_empty());
    Ok(())
}

#[test]
fn switching_nodes_off_and_on_again() -> Result<(), Box<dyn Error>> {
    let (mut project, _) = Project::example(tools());
    let ids: Vec<_> = project.graph().nodes.keys().copied().take(2).collect();
    project.toggle_enabled(&ids);
    assert!(
        ids.iter()
            .all(|id| matches!(project.graph().nodes[id].enabled, Binding::Literal(false)))
    );
    project.toggle_enabled(&ids);
    assert!(
        ids.iter()
            .all(|id| matches!(project.graph().nodes[id].enabled, Binding::Literal(true)))
    );
    // Folders are not copied.
    let folder = project.add_folder("F");
    assert!(project.copy_nodes(&[folder]).is_empty());
    Ok(())
}
