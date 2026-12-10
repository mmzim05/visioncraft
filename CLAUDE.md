# VisionCraft

Pure-Rust machine vision suite (studio plus headless runtime). AGPL-3.0.

- Read `docs/DESIGN.md` (decisions) and `docs/PLAN.md` (order of work) first.
  Then read `docs/PROGRESS.md` (where work stands) and update it before you stop.
  The design is final for planning. Change a decision only when the user says so,
  and record the change in `docs/DESIGN.md`.
- Code follows the user's `standards` skill. Rust: `cargo fmt`, `cargo clippy`
  with warnings as errors, tests, `cargo-deny`. Unsafe code is forbidden.
- Design follows section 12 of the `standards` skill, which comes from the `codebase-design`,
  `tdd` and `code-review` skills (linked in `~/.agents/skills`): deep modules, a seam only where
  something varies, dependencies passed in, tests through the public interface with expected
  values that are not recomputed the way the code does it. Use `time` or another crate that is
  already in the lockfile before writing date, parsing or encoding code by hand.
- Track all work as GitHub issues in this repository, and keep the project board
  (`gh project item-list 6 --owner mmzim05`) in step: a new issue goes on the board, the
  Status follows the issue (Todo, In Progress while the label `in progress` is set, On Hold for
  label `later`, Done when closed). Reference the issue in
  commits (`Fixes #n`) and comment progress on it.
- Shared crates (`tool-api`, `visioncore`, `studio-core`, tools, drivers) must not depend on
  egui, windowing or training code.
- Commits in this public repository use the GitHub noreply address, never a
  personal email.
