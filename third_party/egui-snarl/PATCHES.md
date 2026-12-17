# Local patches to egui-snarl 0.13.0

This is egui-snarl 0.13.0 from crates.io (MIT OR Apache-2.0, see the licence files) with small
changes, used through `[patch.crates-io]` in the workspace `Cargo.toml`. Remove the copy and the
patch line when upstream has an equivalent. Tracked in VisionCraft issue #99.

In `SnarlStyle`: two settings, passed on to egui's `Scene`:

- `drag_pan_buttons: Option<u8>`: the bits of `egui::containers::DragPanButtons`. Upstream
  lets every mouse button pan, so a drag with the left button on the background pans instead of
  only selecting.
- `scroll_zooms: Option<bool>`: the scroll wheel zooms instead of panning.

Both default to upstream's behaviour when `None`.

`BackgroundPattern` gets a `Points(Grid)` variant: a dot at every crossing of the grid, drawn with
the colour of `bg_pattern_stroke` (VisionCraft issue #108).

Wire bends (VisionCraft issue #109): `Snarl` keeps points a wire is drawn through (`wire_bends`,
`set_wire_bends`, `all_wire_bends`), not saved by serde and dropped with the wire. The wire loop
of `ui.rs` draws a bent wire as one wire from point to point and hit-tests each part. A double click
on a wire adds a point there, a point is dragged to move it, and a right click or a double click on
it takes it away.

The first view (`SnarlState::initial`) fits the nodes' positions plus a guessed node size of 140 by
90, so a node hangs less off the right and bottom of the pane (VisionCraft issue #16).
Until the user moves the view, a changed pane rect fits it again (the pane has another size on the first frame).
The first view pads the nodes by 30 instead of 100.
The first view is not magnified above 1:1.

`SnarlWidget::set_selected_nodes` replaces the selected nodes, for the select all and deselect
shortcuts of the studio.
