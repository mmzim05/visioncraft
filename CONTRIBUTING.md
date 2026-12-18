# Contributing

Read `docs/DESIGN.md` (the decisions), `docs/PLAN.md` (the order of work) and
`docs/PROGRESS.md` (where the work stands) first. Track work as GitHub issues and reference the
issue in each commit.

## Test

    cargo test --workspace

Before a commit the project also runs `cargo fmt --check`,
`cargo clippy --workspace --all-targets -- -D warnings`, `cargo deny check` and `scripts/check-core.sh`
(core crates import no window, UI or GPU crate). The studio's window
tests use `egui_kittest`, so they run without a display.

The target folder grows fast: every file in a crate's `tests/` is one linked binary, and every
rebuild leaves another copy. Debug info is limited to line tables (see `Cargo.toml`). Run
`scripts/prune-target.sh` after a full test run and before each commit, never while a build runs,
and run one cargo build at a time.

## Layout

- `crates/studio`: the studio window (egui). `crates/studio-core`: the studio without a window (project
  model, saving and opening, review, deploy package, handle geometry), which never imports egui.
  `crates/runtime` and `crates/service`: the runtime and its HTTPS API.
  `crates/visioncore`: the program model and the executor. `crates/scripting`: the Python engine.
  `crates/tool-api` and `crates/driver-api`: the interfaces for tools and drivers.
- `drivers/*`: the device drivers, one crate each. `scripts/new-driver.sh camera|protocol <name>` makes
  a new one and registers it in `visiondrivers`.
- `tools/*`: the vision tools, one crate each. `scripts/new-tool.sh <name>` makes a new one; nothing
  else in the code changes.
- `docs/`: design, plan, progress, the tool list and the scripting guide.

## Rules

- Rust: `rustfmt`, clippy without warnings, no `unsafe`, no `unwrap()` or `expect()`, a doc comment
  on every public item.
- Shared crates (`tool-api`, `visioncore`, tools, drivers) do not depend on egui, windowing or
  training code.
- Test images must be CC0 or public domain, never a non-commercial dataset.
- Commits use the GitHub noreply address, never a personal email.

## Running the tests

Use `scripts/test.sh` in place of `cargo test` on a machine that has real GPU drivers installed.
It limits the Vulkan loader to the software driver the tests ask for. Without it the studio
`run` test and the runtime tests crash with SIGSEGV on most runs, because the Mesa drivers share
one LLVM and are loaded on several test threads at the same time.
