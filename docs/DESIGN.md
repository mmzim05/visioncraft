# VisionCraft design decisions

Status: design final for planning, no released code. This document records what has been
decided so far and supersedes the draft in [PLAN.md](PLAN.md) where they differ.
The first release will be called pre-alpha, not v1.

## Goals

A pure-Rust machine vision suite that replaces Cognex Designer and Cognex In-Sight:
a node-based studio for the PC, plus a headless runtime that executes a deployed
job. Everything is built and proven on a PC (x86_64 Linux) first. A single-board
computer (SBC) runtime comes later and must stay generic, with no board-specific
code. Agents can program VisionCraft through an MCP server (see [MCP server](#mcp-server)).

## Architecture

- One repository and one Cargo workspace. Crates share one lockfile, so the studio
  and the runtime always use the same core and the same tools.
- **Studio:** native desktop app, egui through eframe, wgpu restricted to Vulkan,
  egui-snarl for the node editor. Dark mode, modern look, blue color scheme. No
  editing in a browser.
- **Runtime:** separate headless process. It serves a read-only web page as its
  operator display. The layout of that page is declarative data inside the
  package, so a later full HMI editor in the studio can produce it. See
  [Runtime](#runtime).
- **Shared crates** (`tool-api`, `visioncore`, tools, drivers) must not depend on
  egui, windowing or training code. Those stay studio-only. Pixel tools are GPU first
  (see [GPU-first execution](#gpu-first-execution)); `tool-api` itself has no GPU dependency.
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
- **Tool packaging:** every tool is built into the studio and the runtime (decided by the
  user on 2026-12-10, replacing "each tool version is a dynamic library through
  `abi_stable`"). There are no tool plugins and no stable ABI. Reasons: speed comes before
  separability, GPU images stay on the GPU between nodes (a device image is tied to one GPU
  context, which tool libraries could not share), and stability comes before loading code at
  run time. The spike in [spikes/abi.md](spikes/abi.md) stays as the record of why the
  alternative was rejected. A tool is still its own crate that depends only on `tool-api`, so
  `scripts/new-tool.sh <name>` makes the crate and adds one dependency line to `visiontools`,
  which builds its list of tools from its `tool-*` dependencies (`build.rs`). A new tool needs no
  change to the studio, the runtime or any Rust file outside its own crate. A tool panics inside `execute`, which catches
  it, so a faulty tool fails its node and not the runtime.
- **Tool versions:** a program pins the exact version of every tool it uses. Versions
  never change on their own. The user upgrades a node's tool version deliberately
  and the tool's `migrate` function converts the parameters. The registry is keyed
  by tool id and version. A release contains the tool versions it ships (the newest, and
  older ones a program may still pin). A package that pins a version the runtime does not
  have is refused at deploy with a message that names the tool and version. Each version
  shows a changelog so the user can decide whether to upgrade.
- **Studio versions:** several VisionCraft versions can be installed side by side
  on the PC, so a legacy runtime can keep being served by a matching studio.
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
  ID (barcodes and 2D codes), math, compare and logic.
- Tier 2: polar unwrap, color threshold and match, flaw detection, classic OCR
  and OCV.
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

- The executor is multithreaded (decided 2026-12-10, replacing "single-threaded, parallel
  later"). A scan is still one call that returns when every node is done, with a per-node
  result cache. Nodes are grouped in levels: a node reads only from earlier levels, and the
  nodes of one level run at the same time on rayon threads (all cores, or `with_threads(n)`).
  Tools are `Send + Sync`. The listener hears each level's events after the level ran, in wire
  order, so a run reports the same whatever the threads did; tag writes of a level are taken
  over in the same order. A scan that may stop at a breakpoint or a step
  (`ScanOptions::serial`) runs one node at a time and reports a node before it runs.
- Live editing (decided by the user, 2026-12-11): after the user changes a tool's parameters
  (including dragging a region on the image) only the edited tool and the tools after it run
  again; the tools before it, a camera included, keep their results. The executor keeps its
  per-node results in a `Memory` that the runtime hands to the executor of the next version of
  the program, and a result is used only for the same tool and version with equal inputs and
  parameters. A scan of scope `Edited` lets a device tool give its last result again; a scan of
  scope `UpTo(node)` runs only that node and the nodes it reads from. Edits are saved on release:
  the studio runs again when the mouse button is up and no text field has the keyboard.
  Preferences > Editing chooses between "when the edit ends" (default: one run of the edited
  tool and the tools after it) and "while editing" (the edited tool runs over and over while the
  user drags or types, the tools after it run when the edit ends). Only local runs do this.
- A trigger starts the whole job. Run modes: continuous, triggered (hardware
  input, tag edge, network command or timer) and manual one-shot. There is no
  built-in handshake: users build one from tags, function blocks or scripts.
- A trigger that arrives while a run is in progress is dropped and counted in a
  system tag. There is no queue.
- Tags are read as a snapshot at the start of a scan and writes are published at
  the end, as in a PLC scan cycle.
- The executor reports events (node started and finished with status, duration and
  overlay, tag changed, scan started and ended). The studio uses the same events
  for local runs and for watching a deployed runtime, because a local run is a
  local runtime started by the studio as a child process (see [Studio](#studio)).
  There is one execution stack.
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
- A runtime can hold several programs and switch between them, including
  automatically through the `ProgramRequest` System tag (see [Runtime](#runtime)).
  The intended flow is still one program per runtime. Within a program, behavior
  changes through enable settings, not through switching.
- **Node failure:** a failed node reports status `failed` with a message. Nodes
  that depend on it are skipped and independent nodes still run. The scan finishes
  and publishes its tag writes. A program-wide setting, with a per-node override,
  chooses whether a failed node's outputs become "no value" (default) or stay
  unchanged. System tags report the last scan's fault flag, the number of failed
  scans, and the name and message of the first failed node.

### Tags

- Tags live in user-made folders plus a built-in System folder (for example the
  missed-trigger counter, the heartbeat, the fault tags and `ProgramRequest`).
- Types are the IEC 61131-3 elementary types: BOOL, SINT, INT, DINT, LINT,
  USINT, UINT, UDINT, ULINT, REAL, LREAL and STRING. The tool contract's value
  type therefore needs integer variants as well as floating point.
- Every tag has a permanent generated ID (not a hash of its name). The program,
  wires and HMI refer to tags by ID and the name is only a label, so renaming a
  tag breaks nothing inside the program. A runtime's address mappings and
  permissions are keyed by name so a program stays portable. The package records
  renames and a deploy renames the matching mappings and permissions on the runtime.
- Function blocks, data types, nodes and HMI screens get permanent IDs in the same
  way, so renaming any of them breaks nothing.
- Arrays of the elementary types are tag types, for example `ARRAY[0..9] OF REAL`.
- The vision types (point, line, region, transform and so on) are predefined data
  types that a tag or a user data type can use.
- **Custom data types** follow the Siemens PLC data type model: a table of members
  (name, type, default value, comment). They hold data only, with no methods and
  no inheritance. Members can be elementary types, arrays or other data types, so
  they nest. A tag picks a data type in the type column. Python scripts see them
  as plain structures.
- **Writing tags** (decided; confirmed by the user on 2026-12-07: nodes write tags
  themselves, there is no separate Write Tag node): a node writes tags
  through a list on the node that maps an output name to a tag. The writes of one scan
  are collected and published together at its end. A node that failed, was skipped or is
  disabled writes nothing. When two nodes write one tag, the one that runs later wins.
  The tag's type must equal the output's type.
- **System tags** have fixed ids in every job: Heartbeat (flips about once a second, independent of scans), Fault,
  FailedScans, FirstFailedNode, FirstFailedMessage, MissedTriggers and ProgramRequest.
- Mapping a tag to a protocol address is per device, not part of the program, so
  the same program runs on different systems.

### Scripting

- Python, run by a pure-Rust interpreter: Monty (Pydantic), confirmed by the spike in
  [spikes/monty.md](spikes/monty.md). Every run gets a time limit and a recursion limit,
  and the runtime isolates scripts with `monty-pool`. Its aarch64 build still has to be
  verified (the build needs a C compiler for the target).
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
  burns an overlay into an image. The overlay port type (2026-12-17, decided without the
  user) is `Value::Overlay(Vec<DrawnItem>)` / `PortType::Overlay`: a list of shapes (the
  semantic-overlay shapes) each with an RGB color, an opacity and a width (the text height for
  text). A draw node appends to the overlay it gets, so draw nodes chain; the semantic
  side-output overlay of tools is unchanged.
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

## GPU-first execution

Decided by the user on 2026-12-07: every tool that processes pixels is written for the GPU
first, and it must be very fast.

- **A GPU is required** (decided by the user, 2026-12-10, issue #94). A tool that processes
  pixels runs on the GPU (wgpu compute shaders, written in WGSL, through Vulkan) on a usable
  adapter: Intel, AMD, NVIDIA, a Raspberry Pi's VideoCore (Vulkan driver `v3dv`) or the software
  driver lavapipe. A runtime with no usable adapter does not start. The CPU implementations
  (threaded with `rayon`) are kept only as the reference that tests compare the GPU result
  against, to catch kernel bugs. They are not a fallback and are not used in production. The
  edge tools stay on the CPU for now; time studies decide later whether they move to the GPU.
  In the code: `Runtime::open` fails with `NoGpu` when there is no adapter; the pixel tools get
  their `run` from `vision_gpu::gpu_run!`, whose CPU function exists only under `cfg(test)` and
  only runs when a test gives the tool no GPU. A GPU error is the tool's error.
- **Images stay on the GPU between nodes.** An image that a GPU tool produces and another
  GPU tool consumes is never copied back to the CPU. Only numbers, overlays and the images a
  viewer or preview shows are read back, and only when asked for. A CPU-only tool that
  consumes an image gets it read back once, on demand.
- **Memory budget.** GPU images are cached with a byte budget (a runtime setting, a fraction
  of the adapter's memory by default). The oldest unused images are dropped first. The
  executor's result cache is only a cache, so a dropped image is recomputed when needed.
  Images the current scan still uses are never dropped.
- **`tool-api` has no GPU dependency.** It carries an opaque device image (a trait object
  with format, size and a download method) and a way for the environment to hand a tool
  the GPU context. The wgpu code, the buffer pool and the kernels live in a new crate,
  `vision-gpu` (AGPL). Tools use that crate directly.
- **Kernels target the lowest common limits** so they run on a Raspberry Pi: f32 only,
  storage buffers, workgroups of at most 256 invocations, no subgroup operations, no f16.
  Not yet checked on a Pi.
- **Determinism.** GPU floating-point results can differ slightly between adapters and from
  the CPU. Tests compare with a tolerance. The kernels are tested on lavapipe in CI, so no
  hardware is needed there.
- **When the GPU is used.** A tool uses the GPU whenever that is faster, and the CPU when that
  is. Pixel-sized work always runs on the GPU. Work on a few numbers (math, compare, logic,
  transform, fixture, calibrate, fit, region) stays on the CPU: a GPU launch costs more than
  the work. A tool that samples a few thousand points (the edge tools, region statistics) uses
  the GPU when its image is already there, because reading the picture back would cost more
  than the CPU spends measuring it. A tool that gets an image from the host (a camera, a file)
  and measures only a little of it stays on the CPU. Measure before deciding: threshold on a
  host image was slower on the GPU in one test (0.8 ms against 0.6 ms) because of the copy in
  and out, and is kept there because in a chain the copies disappear.
- **The studio compiles the kernels, the runtime only loads them** (decided by the user,
  2026-12-07). When the studio deploys a job it parses and validates every kernel
  (`KernelBundle::compile`) and puts the bundle in the package at `kernels/gpu.bundle`. A
  runtime built without the `compile` feature of `vision-gpu` has no WGSL text and no WGSL
  parser: it loads the bundle (`Gpu::load_kernels`) and makes every pipeline when the package is
  activated (`Gpu::prepare`), before the first scan. A kernel missing from the bundle is an error,
  never a silent fallback to WGSL. Two steps cannot move to the studio, because the safe wgpu
  API does not allow it and our code forbids `unsafe`: wgpu checks and converts the module again
  when it creates it, and the graphics driver turns it into code for the actual GPU. Both
  happen once per kernel in `prepare`, at activation, and the driver step needs the runtime's
  GPU. A runtime and a studio must have the same `naga` version (the bundle says which made it).
- **The CPU is a fallback of last resort.** No new tool gets a CPU implementation. A tool runs on
  the GPU for every pixel format (8-bit, 16-bit and float; mono, RGB, RGBA and Bayer) and falls
  back to its CPU code only when the GPU cannot do it at all (no adapter, an image too big for a
  GPU buffer). The CPU code that exists stays as that fallback and as the test reference.
- **The GPU path is never silent.** A tool falls back to the CPU when its GPU path fails. That
  must not hide a broken kernel, so the GPU keeps a log of every error it reported
  (`Gpu::error_log`) and every test that compares a tool's GPU result with its CPU result checks
  that the log is empty. (Before this check, the blob tool's kernel was invalid and its test
  passed on the fallback.)
- **Order of work.** Foundation first (`vision-gpu`, device images, budget), then pattern
  match (edge-based and correlation), then the filters, morphology, Sobel, resize, rotate and
  the rest. Training and AI nodes use Burn, which has its own wgpu device: sharing buffers
  with it comes later.

## Studio

- **Project:** one folder on disk that holds the programs, function blocks, data
  types, tags and the layout sidecars, all as plain text (JSON) so git can version
  it. Device settings are not in the project.
- **Local runs:** the studio starts a runtime on the same PC as a child process and
  pushes the program to it with Apply, exactly as it would to any runtime. The
  project folder stays the source. A connected runtime is updated only when the user
  presses Apply, as a delta deploy that the runtime activates between two scans.
- **Runtimes pane:** lists runtimes found on the network (mDNS) and runtimes added
  by address, with each one's state, version and active program.
- **Device settings:** each runtime holds its own I/O configuration (cameras,
  protocols, tag address mappings), which the user edits through the studio while
  connected to it. A program only names the devices and tags it needs, so it stays
  portable across runtimes. A runtime publishes its devices and mapped tags, the
  studio offers them in the editors and warns on deploy when the program uses one
  the runtime lacks. A dedicated camera can therefore ship pre-configured so the
  end user only writes the vision program.
- **Window:** Blender-style. Each pane is its own editor type (image viewer, node
  editor, spreadsheet editor, tag table, properties, project tree, tool list,
  runtimes, execution log, timings). The user splits, resizes and docks panes and
  can change what an area shows. Layouts are saved as named workspaces per user on
  the PC, outside the project.
  Every pane always has a tab bar, even alone: the bar is the handle that moves the pane to
  another tile. The View menu switches each pane on or off.
- **Themes:** the studio has dark and light modes and supports custom themes. The
  theme format is the Omarchy `colors.toml` palette (a `mode` of dark or light, an
  accent, background and foreground shades, and named colors with bright
  variants), so every Omarchy theme works unchanged and a custom theme is another
  file in the user's themes folder. The studio derives its own colors (overlay
  roles, status colors, node colors) from the palette. All the Omarchy themes ship
  to start, with the credit each palette's upstream license requires. VisionCraft
  also ships its own default pair, a blue dark theme and a blue light theme.
  The studio does not follow or sync with the Omarchy theme in use (decided by the user,
  2026-12-10). The 24 Omarchy palettes are embedded in the studio (`crates/studio/themes`, with
  `LICENSE` and `CREDITS.md`; decided by the user, 2026-12-11) and listed in Edit > Preferences. A
  theme file in the user's themes folder wins over a built-in one of the same name. An Omarchy
  theme installed on the PC that the studio does not have is copied in once when picked.
- **Controls:** every key, mouse button and wheel action is one entry of a table
  (`crates/studio/src/controls.rs`) that the user changes on the Edit > Keybinds page (Ctrl+K; it
  was a section of Preferences until 2026-12-17, #119) and the studio saves next to its other
  settings. The page has a search box and a heading for File, Edit, Nodes, Run, View and Mouse and
  wheel. Keys of the Nodes group (select all, copy, cut, paste, duplicate, delete, group, switch on
  or off) count only while the pointer is over the node editor, so the other panes keep their keys.
  A window sends Ctrl+C, Ctrl+X and Ctrl+V as clipboard events with no key press, so those three
  are matched through the events (copying also puts the node names on the system clipboard: the
  window sends a paste event only for a non-empty clipboard). Nodes are copied inside the studio
  (`Project::copy_nodes`, `paste_nodes`); folders are not copied. Defaults: the scroll wheel zooms the node editor and
  the middle button pans it. The theme is chosen there too (a theme is a preference); Edit > Settings shows where the studio keeps its files.
- **Node editor background:** plain, a grid or points (Edit > Preferences, saved in `editor.json`),
  with optional snapping: a moved node lands on the nearest crossing. egui-snarl has no dots, so
  the vendored copy has a `Points` pattern.
- **Wire bends** (decided by the user, 2026-12-11): a wire anchor is a point on a wire, not a node
  and with no pins. A double click on a wire adds one, it is dragged to bend the wire, and a
  right click or a double click takes it away. Bends are snapped with the nodes when snapping is
  on. They are saved in `job.wires.json` next to the job (`visioncore::WireBends`, keyed by the
  wire's two nodes and ports), never in the job, so the program is the same bent or not.
- **Node editor:** nodes are added from a searchable palette (right-click or a
  shortcut) and from a dockable tool-list pane. The search is forgiving: it
  tolerates typos and partial words and matches name, category and keywords. Each
  descriptor carries keywords and aliases, such as familiar names from other
  vendors. Dragging a wire from a port filters the palette to tools that accept
  that type.
- **Wire types:** lossless conversions are automatic. For a connection that cannot
  convert safely, the studio shows a popup that offers to insert a convert node.
- **Properties pane:** built entirely from the tool descriptor (sliders, drop-down
  lists, region pickers). Every field can be a literal, a wire or a tag.
- **On-image editing:** the user edits a selected node's geometry directly on the
  image pane (regions, line and circle handles, caliper boxes) and the changes are
  written to the node's parameters. When a geometry parameter is bound to a wire or
  a tag, the region is shown with no handles.
- **Regions** are rectangle, ellipse or ring (decided 2026-12-12). There is no polygon
  region: every number of a region must be bindable to a variable, and a polygon would
  need a tag for each corner. Polygons in machine vision are rare. (The polygon
  annotation tool for AI masks is separate and stays.)
- **Camera settings:** the Acquire node's settings editor follows the runtime the
  studio is connected to, and every setting of that runtime's driver is editable.
  With no runtime it uses the file camera's settings (decided 2026-12-12).
- **Studio start:** the studio starts with an empty project, no nodes and no test
  pictures chosen (decided 2026-12-12).
- **Outputs on the node graph:** a node's numeric outputs are shown next to its output
  ports, outside the node. Once a tag is connected to the output, the tag's value is
  shown there instead (decided 2026-12-12).
- **Node editor view:** a pane resize refits the view until the user pans.
- **Spreadsheet editor:** modeled on the Cognex In-Sight spreadsheet. It is another
  view of the same graph, not a separate project type, and the user can switch
  between it and the node editor at any time.
  - A function cell is a node.
  - A result cell that only shows a node's output is a readout kept in the sheet
    sidecar, not in the graph.
  - A function that references a readout is wired directly to the source node's
    output, never through a secondary node.
  - A calculation cell is a math node. Labels and cell positions live in the
    sidecar.
  - Decided by the user, 2026-12-11: a cell reference is typed into a parameter as `=B3`; the
    parameter is then wired to the output the result cell shows (a function cell stands for its
    only output). Copying a function cell and pasting it makes a new tool with the same values,
    the same input wires and its result cells. A folder or function block is one function cell
    that opens its own sheet on a double click, with the path bar of the node editor; the sheet
    shows the graph that is open in the project, so each folder has its own cell layout. Cells
    can also be dragged to another cell.
  - Each tool descriptor defines its default cells (which outputs, labels and
    relative positions), so adding a tool fills in its result cells. When a view
    has no layout yet, it is placed automatically.
- **Spreadsheet editor, changed by the user on 2026-12-17 (#120):** the sheet is a complete
  programming workspace like the node editor, not a side view. It looks and works like Excel (a
  formula bar, a format toolbar, headers, ranges, bold and other text formats, number formats,
  adding and removing rows and columns, cell references, formulas) and keeps what is special about
  this program: a function cell is a node, a result cell shows a node's output (a number, text or a
  picture), and a formula can read them by cell or by name. GridCraft (github.com/storytold/gridcraft,
  MIT or Apache-2.0) is the reference for the look and the features. It is **not** a dependency
  (the user, 2026-12-17): the engine is written here. The sheet sits in the tab group of the Nodes
  pane (the default layout puts it there; the pane can still be moved).
  - **Organised like the node workspace** (the user, 2026-12-17). The node editor is `GraphEditor`
    (state, `show`, `request(EditorAction)`, `hovered`) in `crates/studio/src/graph_editor.rs` with
    `graph_editor/actions.rs`, its editing operations are `Project` methods in `studio-core` (with
    `project/clipboard.rs`), its keys are `Control`s of the Keybinds page (place `NodeEditor`), and it
    has tests through the harness. The sheet follows: `SheetEditor` with `sheet_editor/actions.rs`
    (`SheetAction`), `Project` methods and a clipboard in `studio-core`, controls of place `Sheet` on
    the Keybinds page (a "Sheet" group), keys that count only while the pointer is over the sheet.
  - **Formula engine:** `crates/sheet-formula`, no egui and no job: parser, printer, evaluator,
    about 60 functions, `#CIRCULAR!` detection, `Expr::shifted` (copy) and `Expr::adjusted`
    (`Edit`: rows or columns put in or removed; a reference to a removed cell is `#REF!`). A name that
    is not a function (`Blob.count`) is asked from the program through `Cells::name`.
  - **Order:** 1 engine, 2 sheet model with contents, styles and edits, 3 the studio editor,
    4 formulas that run in the runtime, so the sheet is a program and not a display (all four
    started 2026-12-17; the limits are below).
  - **A formula is a node (step 4).** A formula typed into a cell of the top-level sheet is kept
    twice on purpose: as the cell's content (what is edited, copied and moved with rows and
    columns) and as a formula node in the job, a script node whose language is `Formula`, named
    after its cell (`=C7`) and made by `Project::sync_formulas`. Its input pins are the cells it
    reads (`C6`, each cell of a range) and the names it uses (`Blob.count` is the pin
    `Blob_count`), wired to the function cell, result cell, formula node or typed value that is
    there; its one output is `result`, an LREAL. The executor runs it itself (no script engine
    needed) and a node's parameter can read it like a result cell (`=C7` in the bar). The node
    keeps its id while the cell has a formula, so a wired parameter survives a moved row. The
    node editor does not draw formula nodes. The studio also calculates the sheet itself, so
    cells show values before a run.
  - **Getters over standard outputs (user direction, 2026-12-18).** One function reads the same
    kind of result of any tool, as Cognex's `GetCount` does: one getter for each of the most common
    scalar outputs (`GETCOUNT`, `GETFOUND`, `GETMATCH`, `GETRESULT`, `GETDISTANCE`, `GETAREA`,
    `GETWIDTH`, `GETSCALE`, `GETMEAN`, `GETMIN`, `GETMAX`, `GETSTDDEV`, `GETRMS`), and
    `GET(Tool, "role")` for any other; each reads the output `Tool.role`. The list is the table
    `sheet_formula::GETTERS`, tuned by adding or deleting a line. Shapes (point, line, circle,
    region) have no place in a cell, but a formula takes a number out of one with a third name
    part: `Ring.circle.radius`, `GET(Edge, "line.length")`. Parts: point `x` `y`; line `ax` `ay`
    `bx` `by` `length` `angle`; circle `x` `y` `radius` `diameter`; ellipse `x` `y` `radius_x`
    `radius_y` `angle` (`visioncore::formula::part`). The formula node gets the whole shape on
    its pin and takes the part itself. The studio's own calculation (cells before a run) does not
    know shapes, so such a cell shows `#N/A` until a run is wired to show it. This only works
    because tools give the same kind of result under the same output name, so tools follow one
    set of standard output names (`count`, `found`, `point`, `line`, `circle`, `region`,
    `distance`, ...) and a new tool must use them where its result is that kind. A role the tool
    does not have is `#NAME?`. Tools are not converted to a result type or a spreadsheet-specific
    shape: the same names also make wiring tools to each other and converting a program from
    another vision system easier.
  - **Standard output names (#121).** A tool that gives one of these results names the output
    like this, whatever the tool: `found` (Bool, a thing was found: find-circle, find-line, id,
    pattern-match), `match` (Bool, two things agree: color-match), `result` (a calculated value:
    math, logic, compare), `count` (Integer, how many), `score` (LReal, 0 to 1, how good a
    find was), `distance`, `angle`, `area`, `width`, `scale`, `rms` (LReal), `mean`, `min`,
    `max`, `stddev` (LReal, statistics of a region), and for shapes `point`, `line`, `circle`,
    `ellipse`, `region`, `transform`. The three Bool names stay as they are because they mean
    different things; a new tool picks the one that fits. The getter table in
    `sheet_formula::GETTERS` follows this list.
  - **Not planned:** CSV or .xlsx import and export, and text results from formula nodes (user,
    2026-12-18): the sheet programs the vision system like the node editor does.
  - **One sheet per folder and function block (user, 2026-12-18, #122).** Typed cells, formulas,
    formats and sizes belong to the graph they are typed in, like nodes do: the top level keeps
    them in the sheet file as before (`Sheet::page`), each folder and function block in its own
    page (`Sheet::pages`, by `PageKey`), which is dropped when the folder is gone. A folder's
    formulas are formula nodes of the folder's graph and only see that graph's cells and tools
    (the default chosen: nothing of the parent is visible; reading the folder's input pins from a
    formula is left for later). Row and column edits, copy and fill act on the page on show.
  - **Limits, to be lifted later:** a formula node gives a number (text and error results fail the node, a
    truth value is 1 or 0); a formula that reads itself, even through others, is not made a
    node (the studio shows `#CIRCULAR!`); undo covers cells and their nodes as one step, because
    the history step is the job plus its sheet.
- **Tag table:** a Siemens-style table with name, data type, folder, retentive flag,
  comment and a live value when connected to a runtime. Arrays and data types show
  as expandable rows.
- **Tool editor:** dropped on 2026-12-10 with tool plugins. New tools are written in the
  repository.

## Runtime

- **Service model:** one binary, `visioncraft-runtime`, run as a system service
  (systemd on Linux) with its own data directory. The data directory holds the
  package store, the active manifest, accounts, device configuration, retentive tag
  values, the deploy log and crash reports. One HTTPS port serves the deploy and
  control API, the WebSocket for live watching and the read-only web page. The
  web page files are embedded in the binary.
- **Web stack** (decided by the user on 2026-12-07): `axum` on `tokio`, with `rustls`
  for HTTPS (no OpenSSL). The crypto backend is `ring` (decided by the maintainer, 2026-12-07):
  it compiles C and assembly at build time, so building the runtime needs a C compiler, and it has
  no post-quantum key exchange. The scan loop runs on its own plain thread, not
  on the async runtime, so scan timing does not depend on the web server.
- **Programs:** a runtime holds several programs and can switch between them. A
  program is a manifest in the content-addressed store. A switch is activated
  between two scans, like a deploy. A System tag `ProgramRequest` is the command
  tag: a PLC, a script or the studio writes a program name and the runtime
  switches. There are no built-in schedules. Retentive tag values are kept per
  program.
- **States:** the runtime is either deactivated or activated.
  - Deactivated is the default after boot. The runtime ignores automatic triggers
    (continuous runs, hardware inputs, tag edges, network commands and timers) but
    accepts manual triggers. Devices stay open, every tool works and outputs are
    written during manual runs.
  - Activated also accepts automatic triggers. It is the deployed state.
  - Three settings per runtime: the state to enter after boot (deactivated by
    default), whether manual triggers are allowed while deactivated (on by
    default) and whether outputs are written while deactivated (on by default).
    With outputs off, a manual trigger is a dry run: tools run and tags update but
    no device is written.
- **Debugging:** the studio can debug a deployed runtime with the same breakpoints,
  pause and stepping as a local run, because both use the same executor and event
  stream. Debugging is allowed only while the runtime is deactivated, and it needs
  its own permission.
- **Operator web page:** with no HMI layout in the package, the page shows the last
  runtime image with its overlays, the same image the studio viewer shows, never a
  blank pane. A package with an HMI layout shows that layout instead. The page has
  operator controls (activate or deactivate, manual trigger, program request). Which
  roles may use each control is set by the user, with no defaults. Tag write
  permissions are set per tag, with bulk editing, and stored on the runtime keyed
  by tag name, so the program stays portable.
- **Pre-alpha page minimum:** until the FUXA question is settled, the built-in page
  has at least buttons, number and text input, and a list of tags the user has
  assigned to it, with tag editing. Every write is checked against the per-tag
  role permissions.
- **Open image endpoint:** the runtime serves its live image and overlay data at an
  open, authenticated URL, so any HMI can show it. This is how an external HMI such
  as FUXA could display the camera image.
- **Logging:** there is no built-in logging. Logging is a node in the program with
  its destination set in the node (folder or syslog server), and parameters can be
  bound to tags. File logging is limited to a log root folder on the runtime, with
  node paths relative to it. Extra folders (2026-12-18): the runtime's settings file lists them
  by name (`[log_extra_dirs]`, `usb = "/mnt/usb/logs"`), and a node writes `@usb/line1/out.log`.
  An unlisted name is refused, `..` is refused as before, the size cap of a file applies, the folder
  cap does not. Editing the list from the studio or the API, with a permission, is not built. Size cap (2026-12-10): a file that would pass `log_max_mb` (default 10) is
  renamed to `name.1`, replacing the older one, and a new file starts, so a file takes at
  most twice the cap. Folder cap (2026-12-17, decided without the user): `log_folder_max_mb`
  (default 100). A write that would pass it first deletes the oldest rotated files (`name.1`,
  by age) and fails the node when none is left, so the files being written are never deleted
  and a program cannot fill the disk. The folder may pass the cap by up to one file.
- **Health:** a System heartbeat tag toggles on a timer (about every second),
  independent of scans, because in triggered mode scans can be far apart. A
  supervisor restarts a crashed runtime into the deactivated state. A crash writes a
  crash report (panic message, backtrace, active program and the last scan's
  events) to the runtime, and the studio can download it.
- **Telemetry:** anonymous crash reports and usage statistics may be sent to a
  server the project runs. It is opt-in and off by default, and the user sees the
  exact payload before anything is sent. Designed later, no server exists yet.
- **Upgrades:** the studio upgrades the runtime binary over the network. The studio
  blocks deploy and debug when the studio and runtime versions differ.

## MCP server

- Agents program VisionCraft through an MCP server. It runs inside the studio, so
  approval prompts appear there and it works on the open project and the connected
  runtimes. It is also available as a headless command for use without the GUI,
  where Manual mode is not available.
- **Modes**, as in Claude Code. The server starts in Manual and the user can raise
  the mode up to Auto.
  - Manual: the agent asks for approval in the studio before every change.
  - Edit: the agent edits the project freely. Deploy, activate and tag writes still
    ask.
  - Auto: the agent does everything its token's role allows.
  - The role of the access token always caps the mode.
- **Edits** are typed graph operations (add a node, connect ports, set a parameter,
  bind a tag and so on) checked against the tool descriptors. An invalid edit is
  refused with a clear message. The agent does not edit the JSON files as text.
- **Results:** the agent can read node outputs, see images with overlays, read
  status and timings, and run scans on the local runtime to check its own work.
- **Built so far (headless, `crates/mcp`, binary `visioncraft-mcp`):** JSON-RPC 2.0 over standard
  input and output, one message a line (`initialize`, `ping`, `tools/list`, `tools/call`). Sixteen
  operations: `list_tools`, `new_project`, `open_project`, `save_project`, `get_program`,
  `add_tool`, `remove_node`, `connect`, `disconnect`, `set_param`, `sheet_set`, `sheet_get`,
  `validate`, `run_once` (a scan on this machine against a folder of test pictures: status and outputs of every node, tag values), `last_image` (an MCP image), `undo`. Every edit goes through the same `Project` methods the studio uses, so the
  tool descriptors refuse a wrong tool, port type or parameter value with a message. Modes Edit and
  Auto only (they are the same until deploy and tag writes are operations); Manual needs the studio.
  Each call is a line in the audit log (`--audit`, default `visioncraft-mcp-audit.jsonl`) with the
  token name (`--token`). Not built: the studio-embedded server
  with approval prompts, token roles and the setup flow, changeset review as a diff (undo is one
  step per call).
- **Safety:** every agent action is written to an audit log with the token's name.
  The agent's edits are grouped into changesets that the user can review as a diff
  and undo as a whole.

## Devices and I/O

- Protocol drivers and camera backends follow the same pattern as tools: one crate
  each, behind a small driver contract with a descriptor, configuration schema
  and address schema. The contract is separate from `tool-api` because drivers are
  stateful and do I/O.
- **A driver is built in, like a tool** (no plugins, no stable ABI, decided 2026-12-10): adding
  or updating one is a runtime rebuild but no change to core code. Every driver crate in
  `drivers/` has a `driver()` that gives an `Arc<dyn CameraDriver>` or an
  `Arc<dyn ProtocolDriver>`; `driver_api::Driver` holds either, and one call,
  `visiondrivers::register_all`, registers them all. The list comes from the `driver-*`
  dependencies of `crates/visiondrivers` (a `build.rs` writes it), and a test fails when a crate in
  `drivers/` is not in it. `scripts/new-driver.sh camera|protocol <name>` makes the crate and adds
  that one dependency line. The runtime, the studio and the tests call `register_all` and name no
  driver. There are two kinds of driver. A third (serial, digital I/O, a light controller) is
  added when a real driver needs it: a variant of `Driver`, a map in `DriverRegistry` and the
  runtime code that opens it. Not before (decision 9 in issue #112).
- Cameras are referenced by device name in the program, so the program stays
  portable.
- **Devices pane:** one studio pane that edits the configuration of the connected
  runtime. It has a list of devices (cameras and protocols) with live connection
  status, a settings panel for the selected device and a mapping table that links
  tag names to addresses. All three are built from the driver descriptors. It
  covers only I/O, communication and device setup.
- **Camera tuning** (exposure, gain, trigger mode, pixel format) belongs to the
  program. The acquire node's parameter panel is built from the settings schema of
  the selected camera's driver, so the studio needs that driver installed. The
  live image shows in the image pane while the user tunes.
- **Drivers** are built into the runtime like tools (2026-12-10: no plugins, no stable ABI).
  They are not part of the program package, because device configuration belongs to the
  runtime. A runtime release ships every driver it supports.
- Protocol priority: Modbus TCP and OPC UA servers, raw TCP text, S7 client,
  EtherNet/IP, MQTT, and PROFINET last. Custom protocols use a generic TCP, UDP
  or serial driver with a Python script that builds and parses messages.
- OPC UA uses `async-opcua` with its `rsa` 0.9 dependency, which carries advisory
  RUSTSEC-2023-0071 (Marvin timing attack, no fix yet). Decided by the user: accept it for now,
  require no firewall or VPN, use no weaker crypto library, and move to the fix or a patched fork
  when one exists (issue #34).
- Cameras: file or folder source first, then V4L2, then GigE Vision and USB3
  Vision after a spike.

## Updates

Decided by the user: the studio checks GitHub releases for updates, the same way as
Ommata, and the studio can update runtimes.

- **Studio:** checks `releases/latest` on start through `curl` (so the studio carries no
  HTTP or TLS code for this), remembers the last answer so a known update shows at once and
  offline, and shows an update card with an Update button. The new build is downloaded
  next to the running one, must start and report the expected version, and only then
  replaces it. Several studio versions can sit side by side (see Architecture).
- **Runtime:** the studio and the runtime versions must match (a pre-deploy check). The
  studio updates a runtime by pushing it the runtime build of the studio's own version, for
  the runtime's OS and CPU, over the same authenticated HTTPS channel as a deploy. A
  factory runtime may have no internet, so the studio downloads and the runtime never has to.
  The runtime keeps its previous build for rollback by hand, and a runtime update needs
  its own permission and, on an activated runtime, an extra confirmation.
- Decided by the user (modeled on SolidCraft's updater):
  - **Check:** at start and once a day while open, a background request to the GitHub API
    for `releases/latest` (nightlies and release candidates are never "latest"). Development
    builds never check. The request is the only thing sent: no identifiers, no usage data.
    A failed check stays silent and retries later. A preference turns the automatic checks
    off, and Check now still works.
  - **Window:** an Update button opens a window with the version, the release notes, Update,
    Skip this version and Remind me later.
  - **Signing:** CI writes `SHA256SUMS.txt` for the release files and signs it with
    `minisign` (Ed25519), using a key that lives in a CI secret and never in the repository.
    The public key is built into the studio and the runtime, together with a backup key
    kept offline so the key can be rotated. The release workflow fails when the program
    expects signed updates and the signing secret is missing. The program only accepts
    release URLs under its own repository (the trailing slash rules out look-alike names).
  - **Runtime:** the runtime verifies the signature itself and does not trust the studio,
    because a runtime controls machines. A runtime is never updated unless a person presses
    the button, and an activated runtime asks for an extra confirmation.
  - **Linux packaging:** the AppImage carries zsync update information and replaces itself.
    Other packages (deb, rpm, Flatpak, Snap, winget) wait until users ask.
  - **Launchers:** a launcher can manage an installation (the environment variable
    `VISIONCRAFT_MANAGED_BY=<name>`, or the launcher's `installed.json`). The checks still
    run, but the window then says to update in the launcher: no Update, no replacement, no
    download. ArtCraft Launcher is one such launcher.
  - **OS signing:** Windows Authenticode and macOS Developer ID with notarization are added
    only if users hit SmartScreen or Gatekeeper warnings and the certificates are bought.
  - Tool and driver versions come with the release they are built into, not this section.

## Packages and deployment

- A package is a content-addressed store: every file is stored by its SHA-256
  hash and a manifest maps paths to hashes. The manifest hash is the package
  identity.
- A package holds the job, tags, function blocks, models, compiled filters,
  calibration data, templates and the HMI layout, and names the tool versions it pins. The
  runtime has the tools built in, and deploy sends only the files it is missing. A package does not hold
  node layout sidecars, device configuration or credentials.
- **Deploy:** Apply uploads and activates in one step. The studio sends the
  manifest, the runtime names the files it is missing, and only those are
  uploaded. The runtime activates the new manifest between two scans, keeps the
  last few manifests for rollback, and writes a deploy log. A runtime that is
  activated asks for an extra confirmation first.
- **Pre-deploy review:** a dialog shows the checks and a summary of the changes.
  The checks are that the studio and runtime versions match, that every pinned tool
  version exists for the runtime's CPU, that every device and tag the program uses
  exists on the runtime, and that the program validates. Errors block the deploy.
  Some warnings can be overridden by a role with the permission to override deploy
  warnings.
- **Failed activation:** there is no automatic rollback. The runtime stays on the
  new program in a faulted state, runs no scans and shows the error with enough
  detail to solve it. Rollback is manual and only from the studio.
- **Retentive values** carry over to the new program by tag ID, falling back to name
  and type when the IDs differ.
- An offline bundle (a zip of the manifest and its files) can be exported and
  imported through the same store.
- Transport between the studio and a runtime is HTTPS, with a WebSocket for live
  watching.
- Accounts are held by each runtime. Roles are fully user-defined: the user names
  a role and ticks its permissions, and no role has built-in defaults, because
  company policies differ. The first account gets a built-in administrator role
  with every permission, so the runtime is never locked out. Passwords are hashed
  with Argon2, and access tokens for tools such as the MCP server get a role in
  the same way. Everything is denied until the first account is created. The
  runtime generates its own certificate, which the studio pins after the user
  confirms its fingerprint, or it uses a certificate the user installs. A lost
  password is reset through physical access (a command on the device or a file on
  a USB stick), keeping the job and tags.

## Deep learning

- Models are trained in the studio and shipped in the package. The runtime only
  runs inference and never learns on the device.
- **AI nodes** train inside the node. A node owns its classes, labels, region and
  trained model. Deleting the node deletes its model. This applies to every trained
  node, such as classify and OCR.
- **Region:** the node's region is a crop at native resolution, set separately from
  the input image. Models are fully convolutional with global pooling, so the
  weights do not depend on the image size and a moved or resized region does not
  need a retrain. Only a change of model scale or class list does. The node warns
  when the region moves to an area that the training images did not cover. This is
  untested and needs a training spike.
- **Dataset:** one image library per project, a built-in file system for images
  only, with folders and tags, shown as a photo gallery. A dataset is a node whose
  input is an image and whose output is a new data gallery type. A project may have
  several datasets, but one dataset with folders and tags is the recommended use. A
  gallery-type tag lets AI nodes use a dataset without wires. Each image has a
  hidden generated ID that models use to refer to it.
- **Training images:** the user picks the images for each model from the gallery,
  with bulk select, tag filters and other filters. Each class shows its images as
  crops of the node's region by default, with a toggle for the full image with the
  region as an overlay.
- **Deleted images:** deleting an image that a model used warns first, then allows
  it. The model keeps working. The node shows the image in red as unavailable and
  counts how many are missing. The user can remove them, and training ignores them.
- **Capture:** a dataset node has a capture toggle that saves every new image
  arriving while it is on, and a save input that saves the current image when it
  goes high. A dataset can also be imported from a folder on the PC.
- **Image metadata:** capture date and time (UTC), source (camera name, runtime
  name and ID, import or file name), resolution, pixel format and bit depth, file
  size, content hash, camera settings used and scan number.
- **Runtime copy of the project:** a runtime stores a copy of the whole project as a
  recovery archive, separate from the package it executes. Sending the dataset is
  optional because the images are large. A runtime can capture images itself, which
  matters when its camera is not connected to the PC. The studio can open the
  project from a runtime. Images merge by content hash. For program edits the studio
  warns when the runtime's copy is newer and the user chooses. The runtime keeps a
  numbered journal of captured images and the studio remembers the last number it
  saw per runtime, so it can show new images from that runtime. Runtimes have
  user-set names and permanent IDs.
- **Edge learning:** tools that learn from a few images, so simple applications do
  not need hundreds. A fixed pretrained feature extractor with a small head that is
  fitted in seconds, in the studio only. The first extractors are pretrained
  weights with permissive licenses (Apache-2.0, MIT or BSD), each checked, with no
  non-commercial or research-only weights. An own extractor trained on data we have
  the rights to, such as Blender images, comes later.
- **Training interface:** all of it (image selection, annotation, training and
  validation) is in the AI node's settings pane. That pane, like any pane, can
  maximize to the full window or pop out as its own window and return to its dock.
- **Annotation tools** depend on the node type. The first set is an image class,
  boxes (including rotated ones), polygons and a brush for masks, character boxes
  with typed text, and a good or bad flag.
- **Edge and Deep modes:** each AI task is one node (classify, segment, OCR) with
  an Edge or Deep mode switch. Labels, images and region are shared between the
  modes. The node keeps a separate trained model for each mode so the user can
  train both, compare them and run the selected one. Edge OCR may be hard and needs
  a feasibility check.
- **Training jobs** run in the background on the studio PC's GPU through Vulkan,
  with live progress and a cancel button. The user can keep editing and running
  programs. Progress shows in the node and in a jobs list.
- **Validation:** labeled images are split into training and validation sets
  automatically with a fixed seed and an adjustable ratio. A results view shows the
  metrics for the task (a confusion matrix for classify, overlap for segmentation,
  character accuracy for OCR) and lists the images the model got wrong.
- **Model file:** one file with a readable header (task, mode, architecture
  version, classes, model scale, region used and training lineage of image hashes
  and settings) followed by the weights. The studio and the runtime check the header
  for compatibility before loading a model.
- Models must be fully convolutional so the region size can change without
  retraining. Text recognition must handle variable width.
- Synthetic training data (point clouds and range images) can be generated with
  Blender. Range images come before point-cloud networks.
- Custom per-pixel filters are built last. They are pixel arithmetic authored in
  ready-made panels first (channel mixer, curves, levels, threshold, neighborhood
  grid), later in an arithmetic canvas or Python-like text, and compiled in the
  studio into an artifact that ships in the package.

## Licensing

- All code is AGPL-3.0-only except the `tool-api` and `driver-api` crates, which are
  Apache-2.0 (`driver-api` decided by the user on 2026-12-07). Third parties can then
  write closed tools and drivers against them without the AGPL reaching their code. The studio, runtime, `visioncore`, `vision-toolkit` and the
  built-in tools stay AGPL, so a closed fork of the product is not possible.
- `tool-api` and `driver-api` may depend only on crates with Apache-2.0 compatible
  licenses (MIT, Apache-2.0, BSD). Neither may depend on an AGPL crate of this project.
  `driver-api` may depend on `tool-api`, not the other way round.
- Open: a CLA or copyright assignment before outside contributions are accepted,
  so commercial licenses stay possible. A trademark policy for the name and logo,
  and AGPL section 7 attribution terms. Tracked in issue #30.

## Platforms

- Studio: Linux on x86_64 first, then Windows. macOS is not planned.
- Runtime: Linux on x86_64 and aarch64.
- Tool and driver libraries are built per OS and per CPU.

## Testing

- Each tool crate has unit tests that use tiny synthetic images.
- Golden-image tests compare a tool's output with stored results.
- One end-to-end test runs a sample program through a local runtime.
- Studio UI tests use `egui_kittest`: headless, widgets found by accessibility label,
  wgpu snapshot images compared with stored ones. The studio also has a
  `--fixture <program> --screenshot <png>` option that renders one frame of its own
  window and exits. CI needs a software Vulkan driver (lavapipe) for the snapshots.
- Public datasets (MVTec AD, VisA, MVTec 3D-AD, Kolektor, DAGM, NEU, BOP, ZXing
  and similar) are for local testing only. A download script fetches them into a
  git-ignored folder, and they are never committed or shipped, because most are
  non-commercial. Committed test images and golden images must be CC0, CC BY or
  generated (Blender, TextRecognitionDataGenerator). The license of each dataset is
  checked before use.

- Dependencies must have licenses compatible with AGPL-3.0 (MIT, Apache-2.0, BSD,
  MPL, LGPL or AGPL), and with Apache-2.0 for `tool-api`. CI checks this with `cargo-deny` and fails the build on
  anything else. The licenses of pretrained weights are checked separately.

## CI

- GitHub Actions on every push and pull request: `cargo fmt --check`,
  `cargo clippy` with warnings as errors, the tests, `cargo-deny`, and a build
  check for aarch64. Releases come later.

## Dependency pins

A dependency that holds another one back is listed here with its reason and what ends the pin.
Checked on 2026-12-10 (crates.io and the upstream repositories); look again when a release of the
named crate appears.

| Pin | Why | Ends when |
| --- | --- | --- |
| egui and eframe 0.37, egui_tiles 0.18, egui_kittest 0.37 (latest are 0.38, 0.19, 0.38) | `egui-snarl` 0.13, the node editor, supports egui 0.37 only. Its open pull request #106 is the 0.37 update. | `egui-snarl` releases for egui 0.38. The node editor is the only code that touches snarl (`graph_editor.rs`), so a replacement stays local if it takes too long. |
| `rust-version` 1.92 for `studio` only (workspace 1.88) | `egui-snarl` 0.13 needs it. | The same release. |
| `egui-snarl` 0.13 is vendored in `third_party/egui-snarl` with one local patch (see its `PATCHES.md`) | Upstream pans with every mouse button and zooms only with Ctrl+scroll. The patch passes `drag_pan_buttons` and `scroll_zooms` to egui's `Scene`, so the Preferences page can set them (#99, #107). | Upstream has the same settings, then the copy and the `[patch.crates-io]` line go. |
| `async-opcua` 0.19 with `rsa` 0.9 and the ignored RUSTSEC-2023-0071 in `deny.toml` | The fix is in `rsa` 0.10, which `async-opcua` 0.19 does not use. | `async-opcua` 0.20, tracked in #34. |

## Parked and open

- Loop nodes: parked, design not decided. The graph model keeps list values so
  they can be added.
- Studio design still open: the tool editor's test bench and the node editor's
  finer interaction rules.
- HMI editor: deferred until the vision side works. A separate repo, `hmicraft`
  (https://github.com/mmzim05/hmicraft, AGPL-3.0), is a placeholder. It waits for
  a spike on whether FUXA (MIT, a Node.js web HMI with SVG custom widgets) can show
  the runtime's image stream, because FUXA may cover the need. Settled notes if it
  is built: one free-placement canvas with optional grid snap and a screen-size
  preview, the first widget set (image view with overlays, readout, status light,
  button, switch, entry fields, drop-down, gauge and bar, trend chart, table,
  screen navigation), composed and coded (WASM) custom widgets, bindings that are
  a literal, a tag or a simple equation, and events (write, toggle, hold, navigate)
  gated by role permissions.
- Log size and disk cap, the HMI permission list, telemetry details.
- Deep learning: the training spike (Burn, fully convolutional crops, edge OCR
  feasibility) and the choice of the first architectures.
- MCP server: the exact list of operations and the token setup flow.
- Spikes: filter artifact format. Done: stable-ABI tool loading (`spikes/abi.md`, not used: tools are
  built in), Burn
  training (`spikes/burn.md`: Burn 0.22 on Vulkan; OCR and pretrained-weight loading still
  untested), camera support (`spikes/cameras.md`: `viva-genicam` for GigE Vision and USB3
  Vision, `cameleon` as the USB3 fallback) and Monty (`spikes/monty.md`). Still
  untested: Monty on aarch64.
- Work is tracked as GitHub issues in this repository, one per area (see
  [PLAN.md](PLAN.md)).
