//! The data types section and the type editor in the tag table.

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use studio::Studio;
use visioncore::DataType;

/// Presses the item with this label with the pointer: a menu item of a combo box.
fn press(harness: &mut Harness<'_, Studio>, label: &str) {
    // The list of a combo box scrolls: bring the item into view first.
    harness
        .get_by_role_and_label(Role::Button, label)
        .scroll_to_me();
    harness.run();
    harness.get_by_role_and_label(Role::Button, label).click();
    harness.run();
}

#[test]
fn a_data_type_is_defined_with_members_and_a_tag_becomes_an_array_of_it()
-> Result<(), Box<dyn std::error::Error>> {
    let mut harness = Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 1400.0))
        .build_ui_state(
            |ui, studio: &mut Studio| studio.show(ui),
            Studio::new().with_example(),
        );
    harness.run();
    harness.get_by_label("Tags").click();
    harness.run();
    harness.get_by_label("Data types").click();
    harness.run();
    harness.get_by_label("Add data type").click();
    harness.run();
    assert_eq!(harness.state().project().job.types.len(), 1);
    harness.get_by_label("Data type 1").click();
    harness.run();
    harness.get_by_label("Add member").click();
    harness.run();
    harness.get_by_label("Add member").click();
    harness.run();
    let id = *harness
        .state()
        .project()
        .job
        .types
        .keys()
        .next()
        .ok_or("the data type")?;
    assert_eq!(harness.state().project().job.types[&id].members.len(), 2);
    // Each member shows its type; the second one is taken out again.
    harness.get_by_label("Type of member 1 of Data type 1");
    let buttons: Vec<_> = harness.get_all_by_label("Remove member").collect();
    buttons[1].click();
    harness.run();
    assert_eq!(harness.state().project().job.types[&id].members.len(), 1);

    // The tag of the example becomes an array of DINT, then a tag of the new data type.
    harness.get_by_label("Type of tag 1").click();
    harness.run();
    press(&mut harness, "ARRAY");
    let tag_type = |harness: &Harness<'_, Studio>| {
        harness
            .state()
            .project()
            .job
            .tags
            .tags
            .values()
            .find(|tag| tag.name == "Blob count")
            .map(|tag| tag.data_type.clone())
    };
    assert!(matches!(tag_type(&harness), Some(DataType::Array { .. })));
    harness.get_by_label("Type of tag 1").click();
    harness.run();
    press(&mut harness, "Data type 1");
    assert_eq!(tag_type(&harness), Some(DataType::Udt(id)));
    // The data type is used now, so it cannot be removed.
    harness
        .get_by_label("Remove data type")
        .accesskit_node()
        .data()
        .is_disabled()
        .then_some(())
        .ok_or("Remove data type should be disabled while a tag uses the type")?;
    Ok(())
}
