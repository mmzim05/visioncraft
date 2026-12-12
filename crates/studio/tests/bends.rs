//! Bending a wire: a double click on a wire adds a point to drag, and the points are saved.

use eframe::egui::{Event, Modifiers, PointerButton, Pos2, pos2};
use egui_kittest::Harness;
use studio::Studio;

fn harness() -> Harness<'static, Studio> {
    Harness::builder()
        .with_size(eframe::egui::vec2(1280.0, 800.0))
        // The window gets one event a frame: frames close in time make a double click.
        .with_step_dt(0.02)
        .build_ui_state(
            |ui, studio: &mut Studio| studio.show(ui),
            Studio::new().with_example(),
        )
}

fn button(harness: &mut Harness<'static, Studio>, at: Pos2, which: PointerButton, pressed: bool) {
    harness.event(Event::PointerButton {
        pos: at,
        button: which,
        pressed,
        modifiers: Modifiers::NONE,
    });
    harness.run();
}

/// Where the wire from the Acquire node to the Threshold node is in the default layout.
const WIRE: Pos2 = pos2(628.0, 310.0);

fn bends(harness: &Harness<'static, Studio>) -> Vec<(f32, f32)> {
    harness
        .state()
        .project()
        .bends
        .all()
        .flat_map(|(_, points)| points.iter().map(|at| (at.x, at.y)))
        .collect()
}

#[test]
fn a_double_click_bends_a_wire_and_the_point_can_be_moved_and_taken_away() {
    let mut harness = harness();
    harness.run();
    assert!(bends(&harness).is_empty());
    harness.event(Event::PointerMoved(WIRE));
    harness.run();
    // Both clicks reach the window in one frame, as a quick double click does.
    for pressed in [true, false, true, false] {
        harness.event(Event::PointerButton {
            pos: WIRE,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    harness.run();
    let added = bends(&harness);
    assert_eq!(added.len(), 1, "{added:?}");
    // Dragging the point moves it.
    harness.event(Event::PointerMoved(WIRE));
    harness.run();
    button(&mut harness, WIRE, PointerButton::Primary, true);
    let lower = pos2(WIRE.x, WIRE.y + 60.0);
    harness.event(Event::PointerMoved(lower));
    harness.run();
    button(&mut harness, lower, PointerButton::Primary, false);
    let moved = bends(&harness);
    assert_eq!(moved.len(), 1);
    assert!(moved[0].1 > added[0].1 + 20.0, "{added:?} {moved:?}");
    harness.snapshot("wire_bend");
    // A click with the right button on the point takes it away.
    harness.event(Event::PointerMoved(lower));
    harness.run();
    button(&mut harness, lower, PointerButton::Secondary, true);
    button(&mut harness, lower, PointerButton::Secondary, false);
    assert!(bends(&harness).is_empty());
}
