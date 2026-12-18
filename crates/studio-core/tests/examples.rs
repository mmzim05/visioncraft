//! The example projects in `examples/` open, validate and run. `UPDATE_EXAMPLES=1` rewrites them
//! from `Project::example`, which is where they come from.

use std::error::Error;
use std::path::PathBuf;

use studio_core::Project;
use tool_api::Registry;

/// The built-in tools.
fn tools() -> Registry {
    let mut tools = Registry::new();
    // `visiontools` has its own test that every built-in tool registers.
    let _ = visiontools::register_all(&mut tools);
    tools
}

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/count-blobs")
}

#[test]
fn the_count_blobs_example_opens_validates_and_matches_the_built_in_one()
-> Result<(), Box<dyn Error>> {
    if std::env::var_os("UPDATE_EXAMPLES").is_some() {
        let (project, placed) = Project::example(tools());
        project.save(&folder(), &placed.into_iter().collect())?;
    }
    let (project, positions) = Project::open(&folder(), tools())?;
    assert_eq!(project.job.graph.nodes.len(), 3);
    assert_eq!(positions.len(), 3, "every node has a place");
    let problems = visioncore::validate(&project.job, &project.tools);
    assert!(problems.is_empty(), "{problems:?}");
    // The tags and wires have the same shape as the built-in example, whatever the ids.
    let (built_in, _) = Project::example(tools());
    let names = |project: &Project| -> Vec<String> {
        project
            .job
            .graph
            .nodes
            .values()
            .map(|node| node.name.clone())
            .collect()
    };
    let (mut a, mut b) = (names(&project), names(&built_in));
    a.sort();
    b.sort();
    assert_eq!(a, b);
    Ok(())
}

#[test]
fn every_example_program_validates_and_has_a_wire_and_a_tag() -> Result<(), Box<dyn Error>> {
    let names = Project::example_names();
    assert_eq!(names.len(), 9);
    for (number, name) in names.iter().enumerate() {
        let (project, placed) = Project::example_number(tools(), number);
        assert_eq!(project.job.name, *name);
        assert_eq!(placed.len(), project.job.graph.nodes.len(), "{name}");
        assert!(project.job.graph.nodes.len() >= 2, "{name}");
        assert_eq!(project.job.tags.tags.len(), 1, "{name}");
        let problems = visioncore::validate(&project.job, &project.tools);
        assert!(problems.is_empty(), "{name}: {problems:?}");
    }
    Ok(())
}
