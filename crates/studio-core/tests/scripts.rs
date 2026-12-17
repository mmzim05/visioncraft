//! Editing script nodes: the state a script keeps owns the name `state`.

use std::error::Error;

use studio_core::Project;
use tool_api::{PortType, Registry};

#[test]
fn a_script_that_keeps_state_owns_the_pin_name_state() -> Result<(), Box<dyn Error>> {
    let mut project = Project::new(Registry::new());
    let script = project.add_script("Counter");
    project.add_script_pin(script, true, "state", PortType::LReal)?;
    // A pin called state is in the way.
    assert!(project.set_script_keeps_state(script, true).is_err());
    project.remove_script_pin(script, true, "state")?;
    project.set_script_keeps_state(script, true)?;
    // And now a new one cannot take the name.
    assert!(
        project
            .add_script_pin(script, true, "state", PortType::LReal)
            .is_err()
    );
    assert!(
        project
            .add_script_pin(script, false, "state", PortType::LReal)
            .is_err()
    );
    project.add_script_pin(script, false, "count", PortType::LReal)?;
    // Without state the name is free again.
    project.set_script_keeps_state(script, false)?;
    project.add_script_pin(script, true, "state", PortType::LReal)?;
    Ok(())
}
