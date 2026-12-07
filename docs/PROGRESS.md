# Progress and handoff

This file is the handoff log for agents. Read it after `CLAUDE.md`,
[DESIGN.md](DESIGN.md) and [PLAN.md](PLAN.md). Update it at the end of every work
session, in the same commit as the work, so the next agent can pick up from here.
Details and discussion live in the GitHub issues. This file says where things stand.

Last updated: 2026-12-07.

## How to check the tree

```
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo nextest run --workspace      # or: cargo test --workspace
cargo deny check
```

All four pass as of the last update, and CI is green on `main`. Push after every step.

This repository uses SHA-256 object ids. `actions/checkout` cannot fetch such a repository,
so the CI jobs check out by hand. Keep that step if you edit the workflow. Tools installed on this machine: `cargo-deny`,
`cargo-nextest`, `vulkan-swrast`. The user does not allow desktop access (no `grim`,
`ydotool`, `wtype`). UI checks go through `egui_kittest` and the studio's own
`--screenshot` option (see Testing in DESIGN.md), never through the desktop.

## Rules that are easy to miss

- Code follows the `standards` skill (`~/Development/github/skills/standards/SKILL.md`).
- No `unwrap()` or `expect()`, also not in tests: tests return `Result` and use `?`.
- Every public item has a doc comment (`missing_docs` is on). Unsafe code is forbidden.
- Commits use the noreply address and reference the issue (`Refs #n`, or `Fixes #n`
  when the issue is done). Comment progress on the issue.
- Licensing: everything is AGPL-3.0-only except `crates/tool-api`, which is
  Apache-2.0 (issue #30). `tool-api` may depend only on Apache-compatible crates.
- A design decision changes only when the user says so, and the change is recorded in
  DESIGN.md.

## State by issue

| Issue | Area | State |
| --- | --- | --- |
| #1 | Foundations | Done. CI is green on GitHub (fmt, clippy, tests, cargo-deny, aarch64 check) and fails on a deliberate lint violation. |
| #2 | Spike: stable ABI | Done: go with `abi_stable`. Result in [spikes/abi.md](spikes/abi.md), demo in `spikes/abi/`. |
| #4 | Spike: cameras | Done: go with `viva-genicam`, GigE first. Result in [spikes/cameras.md](spikes/cameras.md). No real camera has been tried. |
| #5 | Spike: Burn | Done: go with Burn 0.22 on Vulkan, OCR conditional. Result in [spikes/burn.md](spikes/burn.md). |
| #3 | Spike: Monty | Done: go with Monty 1.7. Result in [spikes/monty.md](spikes/monty.md). The build needs a C compiler for the target (via `psm`). Decision: accept it and use a native ARM CI runner when Monty enters the workspace. |
| #6 | `tool-api` | Partly done, see below. |
| #30 | Licensing | `tool-api` is Apache-2.0 and recorded in DESIGN.md. Open: `cargo-deny` rules for the Apache-only `tool-api` dependency check, CLA, trademark policy, AGPL section 7 plugin exception. |
| all others | | Not started. |

### `tool-api` (#6)

Built and tested (26 tests):

- `Image` with `Gray8` and `Rgb8`, shared pixel buffer.
- Geometry and data values: `Point`, `Line`, `Circle`, `Ellipse`, `Rect`, `Region`,
  `Transform`, `Blob`, `Edge`, `Value`, `PortType`, `Values` with typed getters.
- Parameters: `ParamKind`, `ParamSpec`, `ParamValue`, `Params`, with defaults and
  range checks (`Params::resolve`).
- `Descriptor`, `PortSpec`, the `Tool` trait (`descriptor`, `run`, `migrate`),
  `execute` (checks inputs, resolves params, checks outputs against the descriptor).
- `Registry`: tools keyed by id and version, `latest`, `upgrade` through `migrate`.
- Overlay items with semantic roles (`OverlayRole`, `OverlayShape`, `OverlayItem`).

The crate is a simplified first cut. The issue asks for more, and these gaps remain:

- Image storage types: only 8-bit. Missing `u16`, `f32`, RGBA, raw Bayer and the bit
  depth metadata.
- Value types: numbers are plain `f64`. The issue asks for the IEC 61131-3 elementary
  types and arrays, and the design has a distinct overlay port type for draw nodes.
- Descriptor: missing default sheet cells for the spreadsheet editor. Parameters
  cannot yet be bound to a region or other geometry.
- `Value::Image` is skipped by serde, so images never reach job files. Check that this
  is what `visioncore` needs before building on it.

## Next steps, in order

All four spikes (#2 to #5) are done. When a spike or feature ends, write the result in
`docs/spikes/` or DESIGN.md, push, and close the issue.

1. Finish #6 (the gaps above): 16-bit, float and Bayer images, the IEC types, geometry
   parameters and default sheet cells. Wrap each tool body in `catch_unwind` in the tool
   shim (spike #2).
2. Start `visioncore` (#7): the graph model, permanent IDs and the JSON format.
3. Then the executor (#8) and tags (#9), then `vision-ops` and the Tier 1 tools (#10).
4. Questions for the user: which real cameras exist for the driver tests (GigE and
   USB3 Vision), and whether the `tool-api` shim should adopt `abi_stable` types now.

## Log

- 2026-12-07: found `tool-api` half written (`lib.rs` named three modules that did not
  exist) and the workspace broken by empty crate directories. Finished the missing
  modules, fixed the workspace, added `deny.toml` and the CI workflow, and cleaned the
  tests of `unwrap()`.
- 2026-12-07: pushed. CI failed at checkout because the repository uses SHA-256
  object ids. Replaced `actions/checkout` with a manual checkout. CI is green and was
  shown to fail on a deliberate lint violation. Closed #1.
- 2026-12-07: spike #2 done. `abi_stable` loads a tool with no unsafe code in host or
  plugin, passes a 16 MiB image without a copy and rejects a mismatched interface. A
  panic in a tool aborts the host unless the tool wraps its body in `catch_unwind`.
- 2026-12-07: spike #4 done. `viva-genicam` (pure Rust, MIT) ran its fake GigE camera on
  this machine. USB3 Vision on Linux is unproven, with `cameleon` as the fallback. Need a
  real GigE and a real USB3 Vision camera before the drivers (#13) are called done.
- 2026-12-07: spike #5 done. Burn 0.22 trains a fully convolutional net on mixed crop sizes
  on Vulkan (44 steps/s, toy model). Burn 0.22 has no backend type parameter: old
  examples do not compile. Pretrained weights and OCR are untested.
- 2026-12-07: spike #3 done. Monty 1.7 runs scripts with a 20 ms time limit, a recursion
  limit, no file or network access and 550 ns call overhead. Its aarch64 build could not be
  checked here (needs a C cross compiler).
- 2026-12-07: user accepted the build-time C compiler for Monty (option 1). The user owns a
  GigE and a USB3 Vision camera. Work that does not need them goes first.
