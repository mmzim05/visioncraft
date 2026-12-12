//! Helpers the studio's window tests share.
#![allow(dead_code, reason = "each test file uses some of the helpers")]

use eframe::egui::{Event, Modifiers, PointerButton, Pos2, pos2};
use egui_kittest::Harness;
use studio::Studio;

/// Where the title of the Acquire node is in the default layout of a 1280 by 800 window.
pub const ACQUIRE_TITLE: Pos2 = pos2(577.0, 287.0);

/// Where the title of the Blob node is.
pub const BLOB_TITLE: Pos2 = pos2(853.0, 287.0);

/// Presses and releases the left mouse button at `pos`, drawing a frame after each step.
pub fn click_at(harness: &mut Harness<'static, Studio>, pos: Pos2) {
    harness.event(Event::PointerMoved(pos));
    harness.run();
    for pressed in [true, false] {
        harness.event(Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        harness.run();
    }
}
