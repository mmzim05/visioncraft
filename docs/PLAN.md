# VisionCraft plan

Status: the design is final for planning. No product code exists yet. The design
decisions are in [DESIGN.md](DESIGN.md). This file says what to build and in what
order. Work is tracked as GitHub issues in this repository.

## Goal

A pure-Rust machine vision suite that replaces Cognex Designer and Cognex In-Sight
Vision Suite. It has a node-based studio for the PC and a headless runtime that
executes a deployed program on a PC or a single-board computer (SBC). Agents can
program it through an MCP server. The first release is called pre-alpha.

Everything is built and proven on an x86_64 Linux PC first. The SBC runtime comes
later and stays generic, with no board-specific code.

## Principles

- One repository and one Cargo workspace, so the studio and runtime share one core.
- Each vision tool is its own crate behind a small contract, so tools can be
  replaced and upgraded one at a time. Drivers follow the same pattern.
- One execution stack: the studio runs programs on a local runtime that it starts
  as a child process.
- Pure Rust, with dependencies licensed compatibly with AGPL-3.0.
- Code follows the project's standards and passes `cargo fmt`, `cargo clippy` with
  warnings as errors, the tests and `cargo-deny`.

## Order of work

Spikes come first because they carry the real technical risk. Each spike ends with a
written result and a go or no-go decision recorded in [DESIGN.md](DESIGN.md).

1. **Foundations.** Workspace layout, lints, formatting, tests and CI.
2. **Spikes.** Tool library loading through a stable ABI, the Monty Python
   interpreter, GigE Vision and USB3 Vision cameras, and Burn training with
   fully convolutional crops, edge learning and edge OCR.
3. **Core.** `tool-api` (values, images, data types, overlays, descriptors),
   `visioncore` (graph, permanent IDs, JSON format, validation), the executor
   (scans, events, failure handling, enable modes, function blocks, folders) and
   tags.
4. **Vision tools.** `vision-ops` and the Tier 1 tools, each with unit tests and
   golden-image tests.
5. **Runtime.** The service, states, API, accounts and roles, HTTPS, package store
   and deploy, drivers (file and folder camera, V4L2, Modbus TCP, OPC UA server),
   the operator web page with the open image endpoint, health and crash reports.
6. **Studio.** The egui shell with Blender-style panes and workspaces, the node
   editor, palette, image viewer, properties pane, on-image editing, tag table,
   data types, Runtimes and Devices panes, deploy dialog, local runtime, stepping,
   breakpoints and time studies.
7. **Spreadsheet editor.**
8. **Python scripting node and logging node.**
9. **Datasets and AI nodes.** Dataset node, gallery, runtime copy of the project,
   classify, segment and OCR nodes in Edge and Deep modes, and the training
   interface.
10. **MCP server.**
11. **Tools menu and Drivers tab.** Install and uninstall, changelogs, signing, and
    the tool editor add-in.
12. **Documentation and examples.**

The proposed cut for pre-alpha is steps 1 to 6. Steps 7 to 12 follow once those
work. The cut is a proposal and can change.

## Later

The HMI editor (after the FUXA spike), the SBC runtime image, 3D tools, custom
per-pixel filters, further protocols (raw TCP, S7, EtherNet/IP, MQTT, PROFINET),
loop nodes, telemetry and the Tier 2 and Tier 3 tools.

## Main risks

- Geometric pattern matching at Cognex PatMax quality is hard.
- Tool libraries loaded through a stable ABI are not sandboxed, so a faulty tool can
  crash the runtime. Signing and a tested ABI are required.
- Burn training speed on modest hardware and the fully convolutional crop approach
  are unproven.
- GigE Vision support in Rust is less mature than USB3 Vision.
- Monty is young. The spike checks its API, limits and aarch64 build.
- Pretrained weights must have permissive licenses.
- The scope is large for a small team. The order above keeps a working vertical
  slice (acquire, process, deploy, run) as early as possible.
