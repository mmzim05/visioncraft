# Local patches to egui-snarl 0.13.0

This is egui-snarl 0.13.0 from crates.io (MIT OR Apache-2.0, see the licence files) with one
change, used through `[patch.crates-io]` in the workspace `Cargo.toml`. Remove the copy and the
patch line when upstream has an equivalent. Tracked in VisionCraft issue #99.

`SnarlStyle` gets two settings, passed on to egui's `Scene`:

- `drag_pan_buttons: Option<u8>`: the bits of `egui::containers::DragPanButtons`. Upstream
  lets every mouse button pan, so a drag with the left button on the background pans instead of
  only selecting.
- `scroll_zooms: Option<bool>`: the scroll wheel zooms instead of panning.

Both default to upstream's behaviour when `None`.
