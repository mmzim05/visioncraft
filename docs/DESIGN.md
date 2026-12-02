# VisionCraft design decisions

Status: design in progress, no released code. This document records what has been
decided so far and supersedes the draft in [PLAN.md](PLAN.md) where they differ.
The first release will be called pre-alpha, not v1.

## Goals

A pure-Rust machine vision suite that replaces Cognex Designer and Cognex In-Sight:
a node-based studio for the PC, plus a headless runtime that executes a deployed
job. Everything is built and proven on a PC (x86_64 Linux) first. A single-board
computer (SBC) runtime comes later and must stay generic, with no board-specific
code. Agents can program VisionCraft through an MCP server (not designed yet).

## Architecture

- One repository and one Cargo workspace. Crates share one lockfile, so the studio
  and the runtime always use the same core and the same tools.
- **Studio:** native desktop app, egui through eframe, wgpu restricted to Vulkan,
  egui-snarl for the node editor. Dark mode, modern look, blue color scheme. No
  editing in a browser.
- **Runtime:** separate headless process. It serves a read-only web page as its
  operator display. The layout of that page is declarative data inside the
  package, so a later full HMI editor in the studio can produce it.
- **Shared crates** (`tool-api`, `visioncore`, tools, drivers) must not depend on
  egui, windowing or training code. Those stay studio-only.
- **`visioncore`** holds the graph, executor, job format and package format. The
  graph model is the single source of truth. Each editor is a view of it.
- **Editors:** the node editor and a spreadsheet editor are the priority views.
  A code view is not planned now but the design does not rule it out.
  Per-view data (node positions, cell addresses) lives in separate sidecar files,
  never in the program file.

## Vision tools

- Each tool is its own crate behind the small `tool-api` contract: a descriptor
  (id, version, input and output ports, parameter schema), a pure `run` function,
  and a migration for parameters saved by older versions.
- Tools depend only on `tool-api`, never on each other or on `visioncore`. Shared
  helpers go in a separate library crate. kornia-rs and imageproc may be used only
  inside that library, so they can be replaced later.
- Tools are linked into the binary through a registry. Hot-swap and third-party
  plugins are not needed now, but the contract must stay loadable as WASM or as a
  separate process later.
- The studio builds nodes and parameter panels from descriptors, so a new tool
  needs no editor code.
- `tool-api` defines its own plain-data image type with a shared buffer and no
  image-crate dependency.
- Tools do not draw colors. They return overlay items with semantic roles.

### Tool scope

- Tier 1: acquire, image preparation (convert, crop, resize, rotate and flip,
  blur and sharpen, convolve, morphology, threshold, image arithmetic, equalize,
  pixel map, Sobel), regions and geometry, fixture, pattern match (correlation and
  edge-based), caliper, edge points, find line and circle, fit line, circle and
  ellipse, blob, region statistics, golden-template compare, point calibration,
  math, compare and logic.
- Tier 2: polar unwrap, color threshold and match, flaw detection, ID (barcodes
  and 2D codes), classic OCR and OCV.
- Tier 3: deep learning (OCR first, then locate, anomaly and classify), 3D, and
  custom filters.
- Deferred: checkerboard calibration, line-scan correction.

### Image formats and coordinates

- Storage types: unsigned 8-bit, unsigned 16-bit and 32-bit float. Layouts: mono,
  RGB, RGBA and raw Bayer. Bit depth is metadata (12-bit data in 16-bit storage).
  Packed camera formats are unpacked by the camera driver. Tools declare the
  formats they handle and the executor converts otherwise.
- The origin (0, 0) is the top-left corner, x to the right and y down, as in files
  and cameras. Positive angles are clockwise on screen. Pixel `(x, y)` covers the
  square from `(x, y)` to `(x+1, y+1)`, so its center is `(x+0.5, y+0.5)`.
- A calibration maps image coordinates to a world frame. The user chooses the world
  origin and axis directions.

## Execution model

- The executor is synchronous and single-threaded, with a per-node result cache.
  It schedules from a ready set and tools are `Send + Sync`, so parallel branches
  can be added later.
- A trigger starts the whole job. Run modes: continuous, triggered (hardware
  input, tag edge, network command or timer) and manual one-shot. There is no
  built-in handshake: users build one from tags, function blocks or scripts.
- A trigger that arrives while a run is in progress is dropped and counted in a
  system tag. There is no queue.
- Tags are read as a snapshot at the start of a scan and writes are published at
  the end, as in a PLC scan cycle.
- The executor reports events (node started and finished with status, duration and
  overlay, tag changed, scan started and ended). The studio uses the same events
  for local runs and for watching a deployed runtime.
- Time is measured inside the executor and excludes previews and event delivery.

### Nodes, function blocks and folders

- A node input or parameter is bound to a literal, a wire from another node, or a
  tag. There are no read-tag or write-tag nodes.
- **Function block:** a reusable definition with many instances, shareable between
  jobs, with user-defined input and output pins, and nestable. Its interface has
  input, output, static, temp and constant sections. A static tag keeps its value
  per instance between scans and can be marked retentive. Constants are saved
  with the job. A block reaches outside only through its pins and its own tags.
- **Folder:** a node with its own pins that groups nodes in place. It is not
  reusable, has no local tags, uses the job's tags directly, and can be promoted
  to a function block.
- **Modes:** every node, folder and function block has an enable setting bound to
  a tag or a wire. A disabled node does not run, holds its last outputs, and is
  greyed out but still editable. A node that has never run returns the type
  default for numbers, flags and text, and a "no value" state for everything else.
  Held outputs are not saved across restarts.
- One job per runtime. There is no job switching.

### Tags

- Tags live in user-made folders plus a built-in System folder (for example the
  missed-trigger counter).
- Types are the IEC 61131-3 elementary types: BOOL, SINT, INT, DINT, LINT,
  USINT, UINT, UDINT, ULINT, REAL, LREAL and STRING. The tool contract's value
  type therefore needs integer variants as well as floating point.
- Mapping a tag to a protocol address is per device, not part of the program, so
  the same program runs on different systems.

### Scripting

- Python, run by a pure-Rust interpreter. The choice is Monty (Pydantic), subject
  to a spike that checks its Rust API, time and memory limits, call overhead and
  an aarch64 build.
- Scripts do logic and data only: pins and tags in and out, static state, math,
  loops, lists, dictionaries, classes, string formatting and iteration over vision
  results. No file, network or OS access, no threads, no pixel access, and every
  script has a time limit.

### Overlays and diagnostics

- Every tool returns overlay items as a side output, not wired. The viewer maps
  roles to theme colors. Detail levels are Off, Result and Debug, set globally in
  the viewer with a per-node override. Overlays are built only for nodes someone
  is watching.
- Draw nodes (region, text, shape, image) produce an overlay port type with
  explicit colors, widths and opacity, bindable to tags. A render-overlay node
  burns an overlay into an image.
- Every node run reports status (ok, failed, skipped, disabled), duration and a
  plain-language message. Any node's inputs and outputs can be inspected.
- Results are not logged automatically. Logging is optional and set up by the user.

### Studio viewer

- A large image pane above the node editor, which can be hidden or shown darkened
  behind the editor. Nodes can optionally show image previews.
- With a node selected, the pane shows that node's image, with a pin to lock it.
  With nothing selected it shows the image from the last executed node that has
  an image output.
- Execution can be stepped: run, pause, stop, step one node, step one scan, and
  breakpoints.
- Previews never affect the runtime: they are built only for subscribed nodes and
  delivered asynchronously through a bounded queue that drops frames.
- Local run timings are labelled as indicative. True time studies attach to a
  deployed runtime. A time study shows per node and per scan the minimum,
  average, maximum, a high percentile and jitter, the trigger-to-result latency,
  and a user-set cycle-time budget with overrun warnings.

## Devices and I/O

- Protocol drivers and camera backends follow the same pattern as tools: one crate
  each, behind a small driver contract with a descriptor, configuration schema
  and address schema. The contract is separate from `tool-api` because drivers are
  stateful and do I/O.
- Cameras are referenced by device name in the program, so the program stays
  portable.
- Protocol priority: Modbus TCP and OPC UA servers, raw TCP text, S7 client,
  EtherNet/IP, MQTT, and PROFINET last. Custom protocols use a generic TCP, UDP
  or serial driver with a Python script that builds and parses messages.
- Cameras: file or folder source first, then V4L2, then GigE Vision and USB3
  Vision after a spike.

## Packages and deployment

- A package is a content-addressed store: every file is stored by its SHA-256
  hash and a manifest maps paths to hashes. The manifest hash is the package
  identity.
- A package holds the job, tags, function blocks, models, compiled filters,
  calibration data, templates and the HMI layout. It does not hold node layout
  sidecars, device configuration or credentials.
- To deploy, the studio sends the manifest, the runtime names the files it is
  missing, and only those are uploaded. The runtime activates the new manifest
  between two scans, keeps the last few manifests for rollback, and writes a
  deploy log. Retentive tag values carry over when a tag keeps its name and type.
- An offline bundle (a zip of the manifest and its files) can be exported and
  imported through the same store.
- Transport between the studio and a runtime is HTTPS, with a WebSocket for live
  watching.
- Accounts are held by each runtime. Roles are viewer, operator and engineer.
  Passwords are hashed with Argon2, and access tokens exist for tools such as the
  MCP server. Everything is denied until a first engineer account is created. The
  runtime generates its own certificate, which the studio pins after the user
  confirms its fingerprint, or it uses a certificate the user installs. A lost
  password is reset through physical access (a command on the device or a file on
  a USB stick), keeping the job and tags.

## Deep learning

- No edge learning. Models are trained on the PC in the studio and shipped in the
  package. The runtime only runs inference.
- Models must be fully convolutional so the region size can change without
  retraining. Text recognition must handle variable width.
- Synthetic training data (point clouds and range images) can be generated with
  Blender. Range images come before point-cloud networks.
- Custom per-pixel filters are built last. They are pixel arithmetic authored in
  ready-made panels first (channel mixer, curves, levels, threshold, neighborhood
  grid), later in an arithmetic canvas or Python-like text, and compiled in the
  studio into an artifact that ships in the package.

## Parked and open

- Loop nodes: parked, design not decided. The graph model keeps list values so
  they can be added.
- Structured tag classes: on hold.
- Runtime design: service model, web page, logging setup, health and watchdog,
  runtime upgrades.
- Studio design: node editor, spreadsheet editor, tag table, device editors,
  project folder layout.
- Deep learning design: dataset format, annotation, training jobs, model formats.
- MCP server design: operations, authentication and safety limits.
- Testing strategy, licensing of dependencies against AGPL-3.0, supported studio
  platforms, and CI.
- Spikes: Monty, GigE Vision and USB3 Vision camera support, Burn training,
  filter artifact format.
- Remaining tool placement: the ID tool's tier.
- GitHub issues are not opened yet. They are created once the plan is final.
