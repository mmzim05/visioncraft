//! The check before a deploy: things that will not work on the runtime the program is going to.
//!
//! None of these stop a deploy by themselves, because the user may be about to fix the runtime;
//! they are shown, and the user confirms.

use runtime_client::{DevicesAnswer, Status};
use visioncore::{Binding, Graph, Job, NodeKind};

/// The id of the Acquire tool, which names a camera.
const ACQUIRE: &str = "vision.acquire";

/// Adds the cameras the nodes of `graph` grab from, and those of the folders and function blocks
/// inside it.
fn collect_cameras(graph: &Graph, names: &mut Vec<String>) {
    for node in graph.nodes.values() {
        match &node.kind {
            NodeKind::Tool(tool) if tool.tool == ACQUIRE => {
                if let Some(Binding::Literal(tool_api::ParamValue::Text(name))) =
                    tool.params.get("device")
                    && !names.contains(name)
                {
                    names.push(name.clone());
                }
            }
            NodeKind::Folder(folder) => collect_cameras(&folder.body.graph, names),
            _ => {}
        }
    }
}

/// The cameras the program grabs from, by the name the program uses.
fn cameras_used(job: &Job) -> Vec<String> {
    let mut names = Vec::new();
    collect_cameras(&job.graph, &mut names);
    for block in job.blocks.values() {
        collect_cameras(&block.body.graph, &mut names);
    }
    names
}

/// What is likely to go wrong when `job` runs on the runtime that reported `status` and
/// `devices`. `devices` is `None` when the signed-in role may not see the devices.
#[must_use]
pub fn review(
    job: &Job,
    studio_version: &str,
    status: &Status,
    devices: Option<&DevicesAnswer>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    if status.version != studio_version {
        warnings.push(format!(
            "The runtime is version {} and this studio is version {studio_version}: a program \
             built by one may not run on the other.",
            status.version
        ));
    }
    if let Some(fault) = &status.fault {
        warnings.push(format!("The runtime reports a fault: {fault}"));
    }
    if let Some(devices) = devices {
        for name in cameras_used(job) {
            match devices.camera_status.get(&name) {
                None => warnings.push(format!(
                    "The program grabs from a camera named '{name}', and the runtime has no \
                     camera with that name."
                )),
                Some(state) if !state.connected => warnings.push(format!(
                    "The camera '{name}' does not work on the runtime: {}.",
                    state.reason.as_deref().unwrap_or("no reason given")
                )),
                Some(_) => {}
            }
        }
        for problem in &devices.link_problems {
            warnings.push(format!(
                "A protocol mapping does not fit the running program: {problem}."
            ));
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use runtime_client::DeviceState;
    use tool_api::Registry;

    use super::*;

    /// The built-in tools.
    fn tools() -> Registry {
        let mut tools = Registry::new();
        // `visiontools` has its own test that every built-in tool registers.
        let _ = visiontools::register_all(&mut tools);
        tools
    }

    fn status(version: &str, fault: Option<&str>) -> Status {
        Status {
            state: "deactivated".to_owned(),
            fault: fault.map(str::to_owned),
            program: None,
            gpu: "Test GPU".to_owned(),
            kernels_prepared: true,
            version: version.to_owned(),
        }
    }

    fn devices(cameras: &[(&str, bool)], problems: &[&str]) -> DevicesAnswer {
        DevicesAnswer {
            config: devices::DevicesConfig::default(),
            camera_status: cameras
                .iter()
                .map(|(name, connected)| {
                    (
                        (*name).to_owned(),
                        DeviceState {
                            connected: *connected,
                            reason: (!connected).then(|| "no images".to_owned()),
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>(),
            link_status: Vec::new(),
            link_problems: problems.iter().map(|text| (*text).to_owned()).collect(),
        }
    }

    #[test]
    fn a_program_that_fits_the_runtime_has_no_warnings() {
        let (project, _) = crate::project::Project::example(tools());
        let found = review(
            &project.job,
            "1.0",
            &status("1.0", None),
            Some(&devices(&[("cam", true)], &[])),
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn each_problem_is_named_in_a_sentence() {
        let (project, _) = crate::project::Project::example(tools());
        let found = review(
            &project.job,
            "2.0",
            &status("1.0", Some("kernels failed")),
            Some(&devices(
                &[("other", true)],
                &["'X' is not in this program"],
            )),
        );
        assert_eq!(found.len(), 4, "{found:?}");
        assert!(found[0].contains("version 1.0") && found[0].contains("version 2.0"));
        assert!(found[1].contains("kernels failed"));
        assert!(found[2].contains("'cam'") && found[2].contains("no camera with that name"));
        assert!(found[3].contains("'X' is not in this program"));
        // A camera that exists but does not work says why.
        let broken = review(
            &project.job,
            "1.0",
            &status("1.0", None),
            Some(&devices(&[("cam", false)], &[])),
        );
        assert_eq!(broken.len(), 1);
        assert!(broken[0].contains("no images"));
    }

    #[test]
    fn a_camera_inside_a_folder_is_checked_too() -> Result<(), crate::EditError> {
        let mut project = crate::project::Project::new(tools());
        let folder = project.add_folder("Grab");
        project.enter(folder)?;
        let grab = project.add_tool(ACQUIRE)?;
        project.set_param(
            grab,
            "device",
            tool_api::ParamValue::Text("inner".to_owned()),
        );
        project.leave_to(0);
        let found = review(
            &project.job,
            "1.0",
            &status("1.0", None),
            Some(&devices(&[("cam", true)], &[])),
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("'inner'"), "{found:?}");
        Ok(())
    }

    #[test]
    fn without_the_devices_only_the_status_is_checked() {
        let (project, _) = crate::project::Project::example(tools());
        assert!(review(&project.job, "1.0", &status("1.0", None), None).is_empty());
    }
}
