# Spike: tool libraries through a stable Rust ABI (issue #2)

**Superseded 2026-12-10: not used.** The user chose built-in tools with no plugins and no stable
ABI, because speed and stability come first and a GPU image cannot pass between tool libraries
(each would hold its own GPU context). This file records the experiment.

Date: 2026-12-07. Result: **go, with `abi_stable`.**

The demo is in `spikes/abi/` (its own Cargo workspace, not part of the main one):
`api` is the interface crate, `plugin` is a tool built as a `cdylib`, `host` loads it.
Run it with `cargo build` in that folder, then
`./target/debug/abi-host target/debug/libabi_plugin.so`.

## What was tested

| Question | Result |
| --- | --- |
| Load a tool library and call it | Works. `ToolModRef::load_from_file` loads the library and returns a typed module. |
| Unsafe code in the host | None. The host builds with `#![forbid(unsafe_code)]`. `abi_stable` keeps the unsafe code inside itself, so the workspace rule `unsafe_code = "forbid"` holds. |
| Unsafe code in the tool | None. The plugin also builds with `#![forbid(unsafe_code)]`, including the code the `export_root_module` and `sabi_extern_fn` macros generate. |
| Pass an image without a copy | Works. `RSlice<'a, u8>` borrows the host's buffer, so a 4096 x 4096 image (16 MiB) crosses the boundary as a pointer and a length. |
| Pass descriptors and errors | Works with `RString` and `RResult<T, RString>`. A descriptor can travel as JSON text. |
| Wrong interface version | Detected. A host built with an extra field in the interface refuses an old library with `AbiInstability` and a layout diff. It does not crash. |
| Tool panics | A panic that crosses the boundary aborts the whole host process ("Attempted to panic across the ffi boundary"). Wrapping the tool body in `catch_unwind` and returning `RErr` fixes it: the host gets an error and keeps running. The tool-api shim for each tool must do this. |

## Comparison

- **`abi_stable` 0.11.3.** Safe loading, layout checks, builds on rustc 1.99 with
  edition 2024. Last release 2023-10-12, so it is not actively developed.
- **`stabby` 72.1.16.** Actively developed (2026-07-20). Its loading functions
  (`get_stabbied`, `get_canaried`) are `unsafe fn`, so the host would need unsafe code.
  The workspace forbids unsafe code, and a crate cannot lift a `forbid` set at
  workspace level.
- **`libloading` alone.** `Library::new` and symbol lookup are `unsafe`, and it gives no
  layout checking. Rejected.

## Decision

Use `abi_stable`. It is the only option that keeps the host free of unsafe code and
catches interface mismatches at load time. Risk: it is unmaintained. If it breaks on a
future compiler, revisit `stabby` and isolate its loader in one small crate, which needs
the workspace rule changed for that crate (a decision for the user).

## Not tested yet

- Signing of tool packages. Tracked in #25.
- Windows and aarch64 builds of a tool library. The CI aarch64 job checks only the main
  workspace, not `spikes/abi`.
- Loading several versions of one tool in one process (the registry already keys by
  id and version, the library side is untested).
- Unloading a library. `abi_stable` keeps loaded libraries for the life of the process.
  That fits the design, because installing or removing a tool version needs a restart.
