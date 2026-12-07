# Spike: Monty Python interpreter for scripts (issue #3)

Date: 2026-12-07. Result: **go, with Monty 1.7.** RustPython is not needed.

The demo is in `spikes/monty/` (its own Cargo project, `#![forbid(unsafe_code)]`). Run
`cargo run --release` in that folder.

## What was tested

| Question | Result |
| --- | --- |
| Rust API | `MontyRun::new(code, name, input_names, options)` compiles once. `run(inputs, tracker, print_writer)` runs it and returns a `MontyObject`. Inputs and results are lists, dicts, ints, floats and strings, so pins and vision results map directly. A host function call (a tag read, say) pauses the script and the host resumes it with the result (`RunProgress`). |
| Time limit | `max_feed_duration` of 20 ms stopped `while True: pass` after 20.0 ms with `TimeoutError`. The host keeps running. |
| Recursion limit | Infinite recursion ends with `RecursionError`, not a crash. |
| Memory limit | Exists (`max_memory`) but needs the `monty-alloc` crate installed as the process's global allocator. Not tried. |
| No ambient access | `open(...)` and `os.listdir` fail with `NotImplementedError`, and `import socket` fails with `ModuleNotFoundError`. A script can reach the outside only through functions the host passes in. |
| Call overhead | 550 ns per run for `a + b` with two integer inputs, compiled once, run 100,000 times. |
| Raw speed | A loop of one million integer additions and multiplications took 43 ms. |
| Language features DESIGN.md asks for | Classes, f-strings with format specs, dict iteration, list comprehensions, `import math`, `sorted` all worked. |
| Unsafe code | None in the spike. |
| aarch64 build | **Not verified.** `cargo check --target aarch64-unknown-linux-gnu` failed here only because the dependency `psm` (stack switching) compiles assembly with a C compiler, and this machine has no aarch64 cross compiler. The crate has no C dependency at run time, but the build needs a C compiler for the target. On a native aarch64 machine, or with `gcc-aarch64-linux-gnu` installed, it should build. Decision (user, 2026-12-07): accept the build-time C compiler. Build the aarch64 runtime
  in CI on a native ARM runner (`ubuntu-24.04-arm`) or install `gcc-aarch64-linux-gnu`
  when Monty enters the workspace. Patching `stacker` out of the parser or switching to
  RustPython were considered and not chosen. |

## Licence

`MIT AND Python-2.0.1`. Both are permissive and compatible with AGPL-3.0. Add
`Python-2.0.1` to the allow list in `deny.toml` when Monty enters the workspace.

## Risks

- Monty implements a subset of Python. Scripts that use unsupported features fail at
  compile time or run time with a clear error. The studio should show that error on the
  node. Check the supported subset in Monty's documentation before promising a feature.
- The interpreter runs in the host process, so an abort inside it (stack overflow,
  allocator failure) takes the process down. The crate `monty-pool` runs it in worker
  subprocesses and replaces one that crashes. The runtime should use it, or catch
  recursion with `max_recursion_depth`, which is set by default.
- Saved sessions (`dump`) are not authenticated. Never load one from an untrusted source.
- Version 1.7 is young, and its API is likely to change. Pin the exact version.

## Decision

Use Monty for the Python scripting node. Set a time limit (`max_feed_duration`) and a
recursion limit on every run, give scripts no host functions except pin and tag access,
and use `monty-pool` for isolation in the runtime. Revisit RustPython only if the
supported subset turns out to be too small.
