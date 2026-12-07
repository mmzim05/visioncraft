# VisionCraft

Pure-Rust machine vision suite (studio plus headless runtime). AGPL-3.0.

- Read `docs/DESIGN.md` (decisions) and `docs/PLAN.md` (order of work) first.
  Then read `docs/PROGRESS.md` (where work stands) and update it before you stop.
  The design is final for planning. Change a decision only when the user says so,
  and record the change in `docs/DESIGN.md`.
- Code follows the user's `standards` skill. Rust: `cargo fmt`, `cargo clippy`
  with warnings as errors, tests, `cargo-deny`. Unsafe code is forbidden.
- Track all work as GitHub issues in this repository. Reference the issue in
  commits (`Fixes #n`) and comment progress on it.
- Shared crates (`tool-api`, `visioncore`, tools, drivers) must not depend on
  egui, windowing or training code.
- Commits in this public repository use the GitHub noreply address, never a
  personal email.
