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
- Licensing: everything is AGPL-3.0-only except `crates/tool-api` and `crates/driver-api`,
  which are Apache-2.0 (issue #30). They may depend only on Apache-compatible crates.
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
| #6 | `tool-api` | Done. Follow-ups in #31. |
| #7 | `visioncore` | Done, see below. |
| #8 | Executor | Done, see below. |
| #9 | Tags | Done, see below. |
| #10 | `vision-ops` and Tier 1 tools | In progress, see below. |
| #11 | Package store | Started: content-addressed store, manifests, delta, activation, history, log, bundles. See below. |
| #13 | Drivers | Started: contract, device holder, file and folder camera, acquire tool. See below. |
| #30 | Licensing | `tool-api` and `driver-api` are Apache-2.0, recorded in DESIGN.md. Open: `cargo-deny` rules for the Apache-only `tool-api` dependency check, CLA, trademark policy, AGPL section 7 plugin exception. |
| #32 | Updates | Started: `crates/updater` (signature and checksum checks, release parsing), the signing script and the release workflow. See below. |
| all others | | Not started. |

### `tool-api` (#6, done)

Built and tested (36 tests):

- `Image` with `u8`, `u16` and `f32` samples, mono, RGB, RGBA and Bayer layouts, and bit
  depth metadata (12-bit data in 16-bit samples).
- Values: IEC integers (`IntKind`, `Integer`), `Real`, `LReal`, `Bool`, `Text`, geometry
  (`Point`, `Line`, `Circle`, `Ellipse`, `Rect`, `Region`, `Transform`), `Blob`, `Edge`,
  lists, `Values` with typed getters.
- Parameters: numbers, integers, flags, text, choices and geometry (point, line, circle,
  region), with defaults and range or shape checks (`Params::resolve`).
- `Descriptor` (id, version, name, category, keywords, ports, parameters, default sheet
  cells, changelog) with `validate`, the `Tool` trait (`run`, `migrate`), and `execute`,
  which checks inputs, resolves parameters, catches panics and checks outputs.
- `Registry`: tools keyed by id and version, validates descriptors on `register`,
  `latest`, `upgrade` through `migrate`.
- Overlay items with semantic roles.

Left over is in the follow-up issue (overlay port type, array bounds, user data types).

### `visioncore` (#7, done)

Built and tested (15 tests):

- Typed permanent ids (`NodeId`, `TagId`, `BlockId`, `DataTypeId`, `ScreenId`): random
  UUIDs, saved as text. A tag id cannot be used where a node id is expected.
- Graph model: `Job` (blocks, graph, failure policy), `Graph`, `Node` (tool, function
  block instance, folder), `Binding` (literal, wire, tag, pin) for inputs, parameters
  and the enable setting, `Subgraph` (pins, output bindings, nodes).
- Deterministic JSON with a schema version (`Job::to_json`, `Job::from_json`, a file from
  a newer version is refused).
- `validate(job, registry)`: unknown or uninstalled tools, missing and unknown inputs,
  literal and wire type mismatches, bad parameters, wires to nodes or outputs that do not
  exist, wire loops, pins, unconnected output pins, function blocks that contain
  themselves. Tag bindings are not checked yet: the tag table comes with #9.
- `NodeLayout`: the node editor's positions in a sidecar file, with `prune`.

Not done, by design: tag table and data types (#9), statics, temps and constants of
function blocks (#9), the spreadsheet sidecar (#19), enable-mode runtime behaviour (#8).

### Executor (#8, done)

`Executor::new(&job, &registry)`, then `scan(&tags, options, &mut sink)` per scan. In
`crates/visioncore/src/executor.rs`, 8 tests.

- Runs nodes in wire order (wire loops leave the nodes skipped). Single-threaded.
- Per-node result cache keyed by node path (so each function block instance and folder
  has its own): unchanged inputs and parameters reuse the result, `cached` is reported.
- Tags are a snapshot passed to `scan`. Writing tags at the end of a scan is not done:
  how a node writes a tag is not decided in DESIGN.md (no write-tag nodes). Decide it
  with #9.
- Events: `ScanStarted`, `NodeStarted`, `NodeFinished(NodeReport)`, `ScanEnded` with
  failed count and the first failure. Overlays only with `ScanOptions::overlays`.
- Failure: a failed node's readers are skipped, independent nodes still run. Outputs
  become "no value", or keep the last value with `FailurePolicy::KeepLast` (job default,
  per-node override).
- Disabled nodes hold their last outputs. A node that never ran returns defaults for
  numbers, flags and text and no value for the rest.
- Function block instances and folders run their body with the bound pins.

Not done: run modes and triggers (runtime, #12), the dropped-trigger counter, system
tags, parallel branches, writing tags, statics and retentive values (#9).

### Tags (#9, done)

In `crates/visioncore/src/tags.rs` and `types.rs`.

- `DataType`: IEC scalars and the vision types, arrays with bounds, user-defined data
  types (`UserDataType`, a table of members that can nest). Arrays become list port types
  and user types become record port types in `tool-api` (`PortType::Record`,
  `Value::Record`). `default_value` and `check` per type.
- `TagTable`: user tags and folders in the job, plus the built-in System tags with fixed ids
  (`system::HEARTBEAT` and so on). `problems` checks names, folders, types and starting
  values.
- `TagStore`: live values. `end_scan` applies a scan's writes together and updates the
  System tags (heartbeat, fault, failed scans, first failure). `count_missed_trigger` for
  the runtime. `retentive_values` to save, `restore` to load.
- `carry_over`: retentive values kept across a deploy, by id and then by path and type.
- Validation now checks tag bindings, tag writes, the tag table and user types.

**Decided by the user (2026-12-07):** a node writes tags through its own `writes` map
(output name to tag). There is no separate Write Tag node. Recorded in DESIGN.md.

Not done: statics, temps and constants of function blocks (the tag-like sections of a
block interface), tag permissions and address mappings (runtime, #12 and #13).

### Tier 1 tools (#10, in progress)

- `crates/vision-ops`: shared image primitives (conversion of any image to 8-bit mono or
  RGB, to 0..1 floats, region masks). `image` and `imageproc` are used only here and in
  tool crates that need an algorithm from them.
- One crate per tool in `tools/<name>`, each exporting `tool()` and an `ID`, built with
  `tool_api::FnTool`. They depend only on `tool-api` and `vision-ops`. The native-library
  packaging with `abi_stable` (spike #2) is not done: tools are linked in for now.
- `crates/visiontools::register_all` registers every built-in tool. A test checks that
  every descriptor is valid and has a changelog. **Add each new tool to its dependency
  list and to `register_all`: a test fails when a crate in `tools/` is missing.**
- Done with unit tests: threshold, blur and sharpen, morphology, Sobel, equalize, crop,
  resize, rotate and flip, convert, image arithmetic, blob, region statistics, math, compare,
  logic, fit (line, circle and ellipse), point calibration, transform, fixture, caliper, edge points,
  find line, find circle, pattern match (correlation), pattern match (edge-based), ID (barcodes and 2D codes, `rxing`), convolve, pixel map,
  golden-template compare, region. Statuses
  are in `docs/TOOLS.md` ("Testing": golden-image tests are still to do).
- Still to build: golden-image tests for tools that return pictures and are not covered yet
  (golden-template compare), native 16-bit and float processing, and a check of both pattern
  matches on real images.
- Pattern match (correlation) has angle and scale ranges too (decided by the user: a pattern
  match without rotation and scale is "virtually useless"). `vision-ops::match_zncc_pose`
  (`correlate.rs`): the template is rendered at each pose with a weight mask (pixels of the
  turned box outside the template do not count), every pose is scored on a shrunken copy
  (template at least 8 pixels on its short side, at most 4 levels), the best places are
  hill-climbed down the pyramid and tuned at full size, then a parabola gives the sub-pixel
  position. `match_zncc` (shift only) is still there. Kernel: 8-lane f32 rows for SIMD, and a
  window that is flat is skipped. Measured once, release build, one thread, 1280 x 960
  noisy image, 40 x 50 template: shift only 16 ms, +-15 deg 60 ms, +-180 deg 0.43 s,
  +-180 deg with scale 0.8 to 1.2 1.8 s. Not parallel yet: rayon over poses is the next step
  if it is too slow on real images.
- Pattern match (edge-based, the PatMax RedLine counterpart): `vision-ops::match_shape` (`shape.rs`) and `tools/pattern-match-edge`.
  The model is the template's edge points with unit gradient directions (at most 400 points).
  A pose scores the mean dot product with the image's gradient directions under it, so
  brightness, contrast and hidden parts matter little. Search: every angle and scale on the
  top pyramid level (up to 4 levels), best candidates tracked down, a polish pass at full size,
  then a parabola for the sub-pixel position. Angles are degrees, positive clockwise on
  screen. Tests use `testkit::part()` and `testkit::paste_posed()` (a rotated, scaled copy of
  an asymmetric letter F). Not measured: speed on large images with a full +-180 degree range,
  and accuracy on real images. A whole-pixel grid for the center means odd-sized templates are
  off by up to half a pixel before the sub-pixel step.
- `crates/testkit`: golden-image helper. `testkit::assert_golden!(&image, "name")` compares
  with `tests/golden/name.png` of the calling crate; `UPDATE_GOLDEN=1` writes or replaces the
  file (look at the picture before committing it). `testkit::scene()` and `binary_scene()` are
  generated test pictures. 12 image tools have golden tests; the others (blob, caliper, find
  line and so on) return numbers and are covered by unit tests with synthetic images.
- Note on correlation: `imageproc`'s normalized cross-correlation does not subtract the
  mean and scores random bright noise above 0.75, so `vision-ops::match_zncc` implements the
  zero-mean version with a pyramid search.
- Tools work on 8-bit data for now: other formats are converted to 8-bit first. Native
  16-bit and float processing is a later improvement.

### Drivers and devices (#13, started)

- `crates/driver-api`: the camera driver contract (`CameraDriver`, `Camera`,
  `DriverDescriptor` with a configuration schema and a settings schema, `DriverRegistry`
  keyed by id and version). Separate from `tool-api` because drivers are stateful and do I/O.
- `crates/devices`: `Devices::open(&drivers, &camera_configs)` opens the cameras a runtime
  is configured with (`CameraConfig`: driver, exact version, configuration) and serves
  images to tools as a `tool_api::Environment`. A camera that fails to open stays "failed"
  and the others keep working. Settings from the program are checked against the driver's
  settings schema.
- `drivers/file-camera`: images from a file or a folder (PNG, JPEG, BMP, TIFF), name order,
  optional repeat, a `gray` setting. Lets a program run with no hardware.
- `tool-api` changes that came with it: `Environment` (what a running tool can reach:
  `grab(device, settings)`), `Tool::run` takes it, `execute_in`, `FnTool::with_devices`,
  `ParamKind::Settings` and `ParamValue::Map` for settings whose schema comes from the
  driver, and `Tool::cacheable` (a tool that reads a device must not be cached: the
  executor skips its cache. This was found by the end-to-end test).
- `tools/acquire`: the Acquire tool. `crates/devices/tests/pipeline.rs` runs a folder camera
  through acquire, threshold and blob with the executor, scan by scan.
- `driver-api` is Apache-2.0 like `tool-api` (decided by the user on 2026-12-07), so third
  parties can write closed drivers. It has its own `LICENSE`.
- **GigE Vision camera** (`drivers/gige-vision`, `vision.gige-vision`, on `viva-genicam` pinned to
  `=0.13.1`, behind the driver contract so replacing it touches one crate): config `address` (IPv4)
  and `timeout_ms`; settings `exposure_us` and `gain` (written to the camera only when they change; 0
  and negative keep the camera's own); it discovers the camera by IP, connects, opens the stream and
  starts acquisition; each grab waits for the next complete frame (frames with lost packets are
  skipped). Frames become images: Mono8, Mono10/12/14/16, RGB8, BGR8 (turned to RGB), Bayer 8 and
  16 bit with their pattern; line padding is removed; packed and YUV formats are an error that names
  the format. Opening runs on a thread of its own because viva-genicam's blocking calls refuse to run
  inside a Tokio runtime (the API's device calls do). Registered in `visioncraft-runtime`. Tested
  with the fake GigE camera of viva-genicam on the loopback address (a git dev-dependency pinned to
  the release tag; `deny.toml` allows that one git source) and with unit tests of the conversion.
  Not tested: a real camera (the maintainer has one: first thing to try), packed pixel formats,
  trigger modes, discovery for the Devices pane, GenApi-built settings, network setup (jumbo
  frames, receive buffer, UDP 3956 in the firewall: to document), USB3 Vision.
- **OPC UA server** (`drivers/opcua-server`, `vision.opcua-server`, on `async-opcua` pinned to `=0.19.0`,
  MPL-2.0): each mapped tag is a variable `ns=urn:visioncraft;s=<tag path>` under the folder
  VisionCraft; BOOL, the eight integers, REAL, LREAL and STRING map to the matching OPC UA types; a
  write needs the mapping's `writable` flag and the right type (wrong type: BadTypeMismatch);
  reads go through read callbacks and `publish` notifies subscriptions. Config: `listen` (default
  `127.0.0.1:4840`), `user`, `password` (8 characters at least), `pki_folder` (the server's
  certificate). **Security default:** loopback only, no security, anonymous. Any other address
  is refused unless a user and password are set; then the only endpoint is `Basic256Sha256` with
  signing and encryption and a user token (anonymous and unsecured sessions are refused); client
  certificates are trusted automatically (the password is what a client must have). The server is built
  on its own Tokio thread. Tested with the `async-opcua` client: read, write allowed and refused,
  wrong type, the secured endpoint, refusals of open and short-password configurations. **RSA advisory
  (decided by the maintainer, 2026-12-08, issue #34):** `cargo deny` reports RUSTSEC-2023-0071 (a timing
  side channel in RSA decryption, the Marvin attack) in `rsa` 0.9, which `async-opcua` needs and which
  has no fixed release; it is ignored in `deny.toml` with a comment. It matters only for the secured
  mode on a network. Decision: keep `async-opcua` and `rsa`, force no firewall or VPN, and do not swap in
  another crypto library for this one advisory. Wait for the fix upstream, or patch a fork of
  `async-opcua` if it takes long. Check #34 now and then. Not tested: a real PLC or UaExpert, certificate handling for
  clients that do not auto-trust, historical access, methods, events.
- **Protocol links and Modbus TCP** (decided as part of #13): `driver-api` has `ProtocolDriver`
  (opens a `Link`), `Link` (`bind` the mapped tags of the running program with their types,
  `publish` tag values by path, `take_writes`, `status`), `Mapping` (tag path, address, `writable`,
  off unless turned on) and `DriverDescriptor.addresses` (the schema of an address).
  `DriverRegistry::register_protocol/protocol`. `devices::ProtocolConfig` and `devices::Links` open
  the configured links (a failed one stays failed, the others work) and give the runtime bind,
  publish, take_writes and status. The scan thread ticks the links every 20 ms (also while idle):
  writes from the outside go into the tags through the same path as the API's tag write, so a
  rising edge on the watched tag starts a scan (PLC handshake); tag values are published after.
  A mapping to a tag the program lacks, or an address that does not fit, is reported in
  `/api/status` (`link_problems`, `links`) and left out. System tags can be mapped by path
  (`System/Heartbeat`, `System/Fault`, ...).
  `drivers/modbus-tcp` (`vision.modbus-tcp`, on `tokio-modbus` 0.17): the runtime is the server;
  areas coil, discrete input, holding register, input register; BOOL, the eight integers (1, 2 or
  4 registers), REAL (2) and LREAL (4); word order of 32 and 64 bit values is a setting (high word
  first by default); an unmapped address, a read-only area or a write to a tag not marked writable
  is IllegalDataAddress, a value that does not fit the tag's type is IllegalDataValue and changes
  nothing; a value the PLC wrote is not overwritten before the runtime has taken it. It listens on
  `127.0.0.1:5020` unless told otherwise (Modbus has no login: opening it to the network is the
  user's choice; the standard port 502 needs a privileged process, so the default is 5020). In `runtime.toml`:
  `[[protocols]]` with `driver`, `version`, `[protocols.config]` (`listen = { Text = "0.0.0.0:5020" }`)
  and `[[protocols.mappings]]` (`tag`, `writable`, `[protocols.mappings.address]` with
  `area = { Choice = "holding register" }`, `address = { Integer = 0 }`).
  Tests: bank layout and refusals (unit), a real Modbus client against the server, and a runtime
  test where a PLC sets a coil, the edge trigger scans, and the PLC reads the count.
  Not done: STRING tags, 64-bit write atomicity across several write requests, unit-id filtering,
  the Devices pane for editing mappings, OPC UA, Modbus connection limit and idle timeout.
- Not done: V4L2 and USB3 Vision drivers (the user has a GigE and a USB3
  camera: spikes #4 chose `viva-genicam`), Modbus TCP and OPC UA, tag-to-address mapping,
  the published device and tag list, discovery for the Devices pane, driver packaging
  as native libraries.

### Packages (#11, started)

`crates/package`:

- `Hash` (SHA-256, lowercase hex), `Manifest` (schema version plus a path-to-hash map, with
  deterministic JSON; the manifest hash is the package identity), `PackageBuilder`
  (`add_file`, `add_job`, `build`). Manifest paths are checked: relative, `/` only, no `..`.
- `Store` on disk (`objects/`, `manifests/`, `state/`): `put`, `put_verified` (for uploads),
  `get` (verifies the hash), `missing(manifest)` (what a deploy must send), `activate` (only
  for a complete package; keeps the last 5, writes a deploy log), `rollback` (only to a
  retained package, by hand), `prune`, `job`.
- Offline bundles: `export_bundle` and `import_bundle` (a zip of `manifest.json` and
  `objects/<hash>`); every file is checked against its hash on import, and a bundle that lacks
  a file is refused whole.
- Not done: tool libraries per OS and CPU in the package (tool packaging, #25), rename
  tracking for tags, the activation between scans and the faulted state (runtime, #12), the
  upload protocol over HTTPS (#12), the pre-deploy review checks.

### Updates (#32, started)

Design is in DESIGN.md (Updates). The user generated the signing keys with
`scripts/gen-update-keys.sh`; the private keys never touch an agent. The public keys are in
`crates/updater/src/keys.rs`. The update key's private half is the CI secret
`UPDATE_SIGNING_KEY`. The backup key is offline.

- `crates/updater` (no network code; the studio fetches through `curl`):
  - `keys`: the two built-in public keys.
  - `verify`: `verify` (either built-in key; only prehashed `minisign -S -H` signatures),
    `verify_with` (any keys, used by tests), `parse_sums`, `check_file`, `sha256_hex`.
  - `release`: `parse_latest` (rejects drafts, pre-releases, bad tags and any file URL outside
    `https://github.com/mmzim05/visioncraft/`), `Release::is_newer_than`, `managed_by`.
  - Tests use a throwaway key and fixtures in `crates/updater/tests/fixtures/`. Never use the
    real keys in tests.
- `scripts/sign-release.sh <dir>`: writes `SHA256SUMS.txt` and signs it. Refuses to run
  without `UPDATE_SIGNING_KEY`. Tested locally with a throwaway key.
- `.github/workflows/release.yaml`: runs on a `v*` tag. Fails without the secret, checks the
  tag against the `Cargo.toml` version, builds the release files (only a source archive for
  now), signs, and publishes with `gh release create` (a tag with a dash is a pre-release).
  **Not run yet**: it only runs on a tag, and a tag publishes a release. Do not push a tag
  without asking the user.
- Not done: the studio update window and the daily check (needs the studio, #15), the runtime
  update endpoint (#12), pushing a runtime build from the studio, AppImage and zsync, and
  `installed.json` for launchers (only `VISIONCRAFT_MANAGED_BY` is read).

### GPU-first (#33, started)

`crates/vision-gpu` (wgpu 30, Vulkan only, the same major as Burn 0.22): `Gpu::new(Preference)`
(`Fastest` or `Software` = lavapipe; tests use `Software` so they never touch a real GPU),
a compiled-kernel cache and `Gpu::run` (WGSL with entry point `main`, 64-wide workgroups, a
2D grid when the 1D one would be too long; kernels index with
`gid.y * (num_workgroups.x * 64) + gid.x`), `GpuImage` (f32 per sample, interleaved) with
`upload` (u8 is unpacked on the GPU), `download` (u8 packed on the GPU) and `create_image`.
Round-trip tests on lavapipe pass. CI installs `mesa-vulkan-drivers`.
Plumbing in `tool-api` (still no GPU dependency): `DeviceImage` (trait: size, format, bytes,
`as_any`, `read_back`), `DeviceValue` (handle plus a shared host copy, read back at most
once), `Value::Device` (type `Image`; `Values::image` returns the host copy transparently, so
every CPU tool works unchanged; `Values::device_image` gives the handle),
`Environment::accelerator()` (an `Any`; `Devices::with_accelerator` sets it).
In `vision-gpu`: `Gpu::from_environment`, `Gpu::input(inputs, name)` (use in place, upload a
host image), `Gpu::value(image)` (return a GPU image from a tool). A GPU tool: get the GPU
from the environment, else run the CPU path. Next: the pattern-match kernels. Original
decision text:

Decided by the user on 2026-12-07 (DESIGN.md, GPU-first execution): all pixel tools run on the
GPU first (wgpu compute, WGSL) with a CPU fallback and reference; images stay on the GPU
between nodes under a byte budget; `tool-api` stays free of wgpu (opaque device image),
kernels live in a new `vision-gpu` crate. The tools built so far are the CPU implementations.
Lavapipe (`vulkan-swrast`) is installed here, so GPU kernels can be tested without a GPU.
The user's real-image rule: tests should use real images (CC0 or public domain only, never
non-commercial datasets). Nothing is fetched yet.

- Pose search (`vision-ops/src/pose.rs`): both pattern matches share one coarse-to-fine
  search over position, angle and scale. A matcher implements `PoseScorer` (pyramid sizes,
  `scan` of every pose at every top-level cell, `score` of a batch of requests, thresholds);
  `pose::search` does the rest in batches, so a GPU scorer scores a whole batch in one
  dispatch. The CPU scorers (`Correlator` in `correlate.rs`, `Shaper` in `shape.rs`) use
  `rayon`. Measured (release, 24 threads, 1280 x 960 noisy image, 40 x 50 part): correlation
  +-180 deg 47 ms, with scale 0.8 to 1.2 191 ms; edge-based +-180 deg 255 ms, with scale 1.95 s.
  These are the numbers the GPU versions must beat.

- Pattern match (correlation) on the GPU: `vision_gpu::match_zncc_pose` (`vision-gpu/src/correlate.rs`)
  implements `PoseScorer` with WGSL kernels (`zncc_scan`: one thread per cell loops the poses;
  `zncc_score`: one thread per request), a gray pyramid built on the GPU (`pyramid.rs`) and
  templates rendered on the CPU with `vision_ops::posed_template`. The tool
  (`vision.pattern-match`) is `FnTool::with_accelerator`: it uses the GPU from the environment,
  uses an image already on the GPU in place, crops there with `Gpu::crop`, and falls back to the
  CPU if the GPU path fails. GPU and CPU agree (tests on lavapipe). Measured on this machine's
  RTX 4080 SUPER, release, 1280 x 960 image, 40 x 50 part, warm: +-180 deg 8 ms, with scale 0.8
  to 1.2 16 ms (CPU, 24 threads: 47 ms and 191 ms; CPU, one thread: 432 ms and 1.8 s). The
  first call also compiles the kernels (44 ms): a runtime should warm them up at start.
  wgpu validation errors are kept and returned as `GpuError` on the next read-back.

- Pattern match (edge-based) on the GPU: `vision_gpu::match_shape` (`vision-gpu/src/shape.rs`):
  gradient kernel over the GPU pyramid, `shape_scan` and `shape_score` kernels, models built on
  the CPU with `vision_ops::shape_models` and `place_model`. The tool uses it the same way as the
  correlation tool. Same answers as the CPU (tests on lavapipe). RTX 4080 SUPER, release,
  1280 x 960, warm: +-180 deg 12 ms (CPU 24 threads 255 ms), with scale 0.8 to 1.2 64 ms (CPU
  1.95 s). Both pattern matches are done on the GPU; the other tools are not.

- GPU image filters (`vision-gpu/src/filters.rs`): `to_gray` (8-bit sources only; others run on the
  CPU), `threshold`, `histogram` (atomics) with `vision_ops::otsu_from_histogram`, `gaussian_blur`,
  `sharpen`, `sobel_magnitude`. They cut values to whole gray levels the same way `imageproc`
  does (truncation, not rounding), so results match the CPU tools to within one gray level
  (threshold and Otsu exactly). Tools: `FnTool::with_accelerator`, GPU first, CPU if the GPU
  path errors. `vision_gpu::GpuOnly` is an environment with a GPU and no devices (tests, CLI).
  More kernels: lookup table (`apply_table`, used by equalize and pixel map), arithmetic, orient
  (rotate and flip, mono and RGB 8-bit), convolve, binary morphology (square = two line passes,
  diamond = the cross repeated radius times; pixels outside the image do not count), crop.
  `vision_gpu::testing` has `pictures` (mono, RGB and on-GPU variants) and `largest_difference` for
  the GPU-vs-CPU test every GPU tool has (`the_gpu_gives_the_cpu_result`).
  Done on the GPU so far: both pattern matches, threshold, blur and sharpen, Sobel, convolve,
  morphology, rotate and flip, equalize, pixel map, arithmetic, crop, resize (weights worked out on
  the CPU exactly like the `image` crate, sums on the GPU), convert (any layout, sample type and
  bit depth). Not yet: golden compare, blob, region statistics, edge points, caliper, find line and circle, fit, ID.

- GPU memory budget: `Executor::with_device_budget(bytes)` (default 512 MiB,
  `DEFAULT_DEVICE_BUDGET`). After each scan, if the GPU images held by the node caches (counted once
  each, by `DeviceValue::id`) exceed it, the nodes that ran longest ago lose their cached results
  first and run again when next needed. `Executor::device_bytes()` reports the held bytes. A host
  that keeps scan results (events, viewers) keeps those images alive too: they are not counted.

- Real images: `testdata/` holds three CC0 photographs from Wikimedia Commons (washers, coins, a
  circuit board; sources and licences in `testdata/README.md`, read from the Commons metadata).
  `testkit::real_gray(name, width)` loads one. `vision-gpu/tests/real_images.rs` cuts a template out
  of each photograph, turns and resizes the whole photograph by a known angle and scale, and checks
  that both pattern matches, on the CPU and the GPU, find the template at the exact place, angle
  and scale. They do. Add photos of real parts when the maintainer has some. The root `Cargo.toml`
  builds `vision-ops`, `vision-gpu` and the dependencies optimised in debug builds, because these
  tests were 63 s without it and are 10 s with it.

- Edge tools on the GPU: `vision_ops::Profiler` (a trait: brightness along scan lines and across
  rectangles; the host `GrayImage` implements it, threaded with rayon, and `vision_gpu::GpuProfiler`
  does a whole batch of scan lines in one dispatch). `rect_profile`, `edge_points_in_rect` and
  `edge_points_on_rays` take any `Profiler` and return `Result`. Caliper, edge points, find line and
  find circle use the GPU profiler **when their image is already on the GPU** (copying a picture in
  to sample a few thousand points would cost more than the CPU takes), else the CPU. Tests compare
  both on a real photograph.
- Rule used for "GPU unless the CPU is better": pixel-sized work and images that already live on the
  GPU go to the GPU; a few numbers (math, compare, logic, transform, fixture, calibrate, fit, region)
  stay on the CPU because a GPU launch costs more than the work.

- Blob and golden compare on the GPU; region statistics from a masked GPU histogram. Blob uses a
  parallel union-find (compare-and-swap) and then adds each set up with atomics (sums split into a
  low byte part and the rest so none overflow; up to 16 million pixels). Measured, 1280 x 960
  real photo, 756 blobs, end to end including the copy to the GPU: CPU 37.6 ms, GPU 6.4 ms.
  End-to-end times of other tools, same image, result read back, CPU against GPU with a host
  input: blur 14.0 / 0.80 ms, convolve 33.5 / 0.55, morphology 2.5 / 0.62, resize 10.3 / 0.55,
  Sobel 18.9 / 2.7, threshold 0.59 / 0.81 (the copy costs more than the work; kept on the GPU for
  chains). Kernel-launch timings alone are misleading: the work is asynchronous, so a benchmark
  must read the result back.
- Found while doing this: an invalid kernel made a tool fall back to the CPU and its test still
  passed. `Gpu::error_log` and `vision_gpu::testing::assert_gpu_was_clean` close that hole; use
  them in every new GPU test. Real GPU drivers and lavapipe both validate with naga, so a kernel
  that compiles on one compiles on the other.

- Kernel bundle (`vision-gpu/src/kernels.rs`, decided by the user): the studio calls
  `KernelBundle::compile()` at deploy and writes `to_bytes()` to `BUNDLE_PATH`
  (`kernels/gpu.bundle`) in the package (postcard of naga IR, since JSON cannot hold naga's maps);
  the runtime calls `Gpu::load_kernels(KernelBundle::from_bytes(..))` then `Gpu::prepare()` at
  package activation. `vision-gpu` has a `compile` feature (WGSL text and the WGSL parser); the
  workspace dependency has it off, tests and the studio turn it on. Build the runtime without it.
  Every kernel is listed in a `kernels()` function of its module (name and WGSL text); a new
  kernel must be added there, and `run` takes the kernel by name. A test checks that all of them
  compile, that a bundle round-trips, that a GPU with a bundle runs tools and prepares every
  pipeline, and that a missing kernel is an error.
- 16-bit, float, RGBA and Bayer images now run on the GPU (`Gpu::to_gray`, `Gpu::to_8bit`, same
  rounding as the CPU tools). `vision_gpu::testing::pictures` gives a test every format, so each
  GPU-vs-CPU test covers them. Rule from the user: do not fall back to the CPU unless the GPU
  cannot do it, and write no new CPU tools.

### Runtime core (#12, started)

`crates/runtime` (library, no HTTP yet): `Runtime::open(config, tools, drivers)` opens the package
store (`<data_dir>/packages`), the cameras (`devices`) and the GPU (`GpuChoice::{Off, Fastest,
Software}`; the GPU goes to the tools as the environment's accelerator), and starts the scan thread.
`activate_package(id)` checks the package is complete and the program validates, loads the kernel
bundle (`vision_gpu::BUNDLE_PATH`) and runs `Gpu::prepare()` (so the first scan compiles nothing),
then hands the program to the scan thread, which swaps it between two scans and carries retentive
tags over. `scan_now()` (manual scan; refused while deactivated when the config says so),
`set_continuous`, `set_state(Activated | Deactivated)` (continuous scanning only runs while
activated), `tag`, `tags`, `set_tag` (type-checked, applied between scans). Everything is a message
to the scan thread, which owns the executor, the tag store and the job.
After a restart the runtime reopens the program that was active (in its boot state) and takes
back the retentive tag values saved in `<data_dir>/retentive.json` (written at least once a second
while scans run, and whenever a program ends); a program that cannot start leaves `Runtime::fault()`
set, shown by `GET /api/status`, and no scans run.
Not done: program switching by the `ProgramRequest` tag, triggers other than manual and continuous
(hardware inputs, tag edges, timers), crash reports and a supervisor, a heartbeat on a timer, time
studies, the update endpoint, a binary.

### Service (#12, started)

`crates/service` (library, `axum` 0.8 router, no socket and no HTTPS yet): `App::new(runtime,
data_dir)`, `router(app)`. Accounts (`accounts.rs`): Argon2id password hashes, user-defined roles
(a name and a set of `Permission`s, no defaults), the built-in `administrator` role for the first
account (`POST /api/setup`, only while there are no accounts; until then every call is 401),
login sessions (12 h, in memory), access tokens for tools (persisted as SHA-256 only). Calls:
`/api/login`, `status`, `state`, `scan`, `tags` (GET, PUT `{id}`), `deploy/plan` (names the missing
files), `PUT objects/{hash}` (verified), `deploy/activate` (needs `confirm` when activated),
`packages`, `packages/{id}/rollback`, `roles`, `accounts`, `tokens`. Each call checks the
permission of the caller's role. Tests send requests straight to the router.
`GET /api/image/last` (PNG, header `x-scan`) and `GET /api/overlay/last` (JSON) are the open image
endpoint, behind the `view_images` permission; the runtime keeps the last scan's last image (still on
the GPU until asked for) and every node's overlay (`Runtime::last_frame`).
The operator page (#14) is `GET /` (`crates/service/src/operator.html`, one file, vanilla JS): sign
in, the last image, the tags by name (`GET /api/tag-list`), and activate, deactivate and scan
buttons. It polls once a second. Not tried in a browser yet.
Not done: HTTPS (see the open question below), the self-signed certificate and its fingerprint,
the WebSocket, an HMI layout, per-tag controls on the page, per-tag write permissions, the pre-deploy
review checks, a lost-password reset, login rate limiting, a binary.
**HTTPS (decided by the maintainer: `ring`):** `service::serve_tls(app, addr, &identity, handle)` serves the
router with `axum-server` and `rustls` on `ring`. `TlsIdentity::load_or_create(folder, names)` reads
`cert.pem` and `key.pem` from the data folder, or makes a self-signed pair (`rcgen`), writes the key
readable by its owner only, and gives the SHA-256 fingerprint (`fingerprint()`) that a studio shows
the user to confirm and then pins. A certificate the user installs (the same two files) is used as it
is. `ring` has no post-quantum key exchange (rustls marks its provider deprecated for that reason);
`ring` needs a C compiler at build time. `tests/tls.rs` connects with a client that pins the
fingerprint and is refused with any other. Not done: choosing the address and port in a config file,
a binary that starts the service, redirecting HTTP, certificate renewal.
The workspace `rust-version` is now 1.88 (security fixes in `ctutils` and `time` need it).

### Account management (#12)

API (ManageAccounts unless noted): `GET /api/accounts` (accounts with roles, roles with their
permissions), `DELETE /api/accounts/{name}` (signs that account out; the last administrator cannot be
removed), `PUT /api/accounts/{name}/password` (reset: the account is signed out), and
`POST /api/password` for a signed-in user (not a token) with `current` and `new`: the current password
must be right (wrong ones are throttled like a login), other sessions of the account end. Sessions
now carry the account name. Not done: the studio's accounts screen, password rules beyond 8
characters, listing and revoking access tokens, an audit log of who did what.

### Per-tag write permissions (#12)

`Accounts` keeps, for a tag path, the roles that may write it (in `accounts.json`, by name so the
program stays portable). A tag with no entry is open to every role that has WriteTags; a tag with an
entry only to the roles listed (an empty list: nobody from the outside); the administrator always
may. `PUT /api/tag-permissions` (replace the whole map, a role that does not exist is refused) and
`GET /api/tag-permissions` need ManageAccounts. The tag write call checks the list after the global
permission. Not done: bulk editing in the studio, read permissions per tag, applying the list to
protocol writes (a PLC over Modbus is trusted by the mapping's writable flag), the operator page's
own tag list filtering.

### Program switching by name (#12)

Writing a program name to the System/ProgramRequest tag (API `PUT /api/tags/{id}` or
`Runtime::set_tag`) switches to the newest package in the store whose program has that name; an
unknown name is an error and the program keeps running; an empty text means nothing. Through the API
it needs the Rollback permission as well as WriteTags (going to another program is more than
writing a tag). Not done: a write from a protocol link (Modbus has no STRING yet), per-tag
permissions, a list of the program names for the operator page.

### Crash reports (#12)

`runtime::crash`: `write_report`, `unacknowledged`, `acknowledge`, `note` (the scan thread notes
"scan N, node [path]" at each node start, so the report says where it was). The `visioncraft-runtime`
program installs a panic hook: any thread's panic writes `<data_dir>/crashes/crash-<unix seconds>.txt`
(version, thread, message, location, what the scan was doing, backtrace); a panic in the `scan` thread
also exits with status 101, because a runtime without its scan thread cannot run its program and a
supervisor (systemd `Restart=on-failure`, say) must start it again. An unacknowledged report makes
the next start deactivated whatever the boot state says, with a fault that says why (shown in
`/api/status` and in the studio's pre-deploy review). API: `GET /api/crashes` (ViewStatus) lists the
reports with their text, `POST /api/crashes/acknowledge` (Activate) marks them read and clears the
fault; the next start follows the boot state again. Not done: aborts that no hook sees (stack
overflow, a fault in native code) need the supervisor process of DESIGN.md, a systemd unit, a
studio screen for the reports, sending reports anywhere.

### Devices set at run time (#12, #13, #17)

`devices::DevicesConfig` (cameras and protocol links) is what the studio's Devices pane edits.
`Runtime::set_devices(config)` saves it in `<data_dir>/devices.json` (through a temporary file), opens
the new cameras and links, and restarts the running program with them (tag values stay; a device that
cannot be opened stays failed and shows its reason). A saved `devices.json` wins over the cameras and
protocols in `runtime.toml`, which only say where to begin. `Runtime::devices_config`,
`camera_status`, `drivers` (the `DriverRegistry` is `Clone` now). API: `GET/PUT /api/devices` (config,
camera and link status, mapping problems) and `GET /api/drivers` (descriptors with their config,
settings and address schemas), all behind the new `ManageDevices` permission (administrators have
it). `runtime-client` has `devices`, `set_devices`, `drivers`. Not done: the Devices pane itself,
rename and delete of a camera while a program uses it, a warning on deploy when the program uses a
camera the runtime lacks, discovery.

### Login throttling (#12)

`service::throttle`: every wrong password counts against the account name (`user:<name>`) and the
peer address (`ip:<addr>`, read from the connection, so it works over HTTPS and not in the router-only
tests). After 5 wrong passwords in a row the key is blocked for 1 s, doubling with each further
failure up to 15 minutes; a right password clears the key; idle keys are forgotten after an hour. A
blocked login gets 429 with `retry-after`, even with the right password. Either key can block: name
only would let anyone lock a user out, address only would not stop guessers with many addresses.
Users behind one NAT share an address key. Not done: password reset, per-tag write permissions,
audit log, throttling the API tokens.

### Triggers and heartbeat (#12)

`Job.trigger` (`visioncore::Trigger`, serde default `Manual`): `Manual`, `Continuous`, `Timer {
interval_ms }`, `TagRising { tag }` (a BOOL tag of the job; `validate` checks both). The scan thread
(`runtime::serve`) acts on it only while activated: continuous scans back to back; the timer scans on
a fixed schedule and counts the periods that passed during a scan into MissedTriggers (no queue); a
write to the watched tag (API `PUT /api/tags/{id}`, or `Runtime::set_tag`) that takes it false to true
runs one scan once the writer has its answer. Manual scans (Run once, `POST /api/scan`) always work.
The old `Runtime::set_continuous` is gone (use the trigger). The Heartbeat system tag now flips about
once a second on its own timer (`TagStore::beat`), not with each scan, as DESIGN says. The studio's
Project pane has the Trigger setting. Not done: hardware input triggers (come with the drivers),
trigger-to-result latency, counting missed edge triggers.

### Runtime program (#12, started)

`crates/visioncraft-runtime`: the binary `visioncraft-runtime [runtime.toml]`. Settings (`Settings`,
TOML, unknown keys are errors): `data_dir`, `listen` (default `0.0.0.0:8443`), `names` (certificate
names), `boot_state`, `manual_scans_while_deactivated`, `gpu` (`fastest`/`software`/`off`), `gpu_cache_mb` (16 to 65536, default 512: the byte budget of
images a scan keeps on the GPU, passed to `Executor::with_device_budget`),
`[cameras.<name>]` with `driver`, `version` and `[cameras.<name>.config]` (values written as
`{ Text = "..." }`). It registers every built-in tool and the file-camera driver, opens the
runtime, makes or loads the certificate under `<data_dir>/tls`, prints the fingerprint and serves
until Ctrl-C (graceful stop, 10 s). Tried by hand: starts, answers 401 on `/api/status`, serves the
operator page. Stops on Ctrl-C and on SIGTERM (what systemd sends), tested with the real binary.
`packaging/visioncraft-runtime.service` (user `visioncraft`, `/var/lib/visioncraft`, hardened:
`systemd-analyze security` says 4.2 OK; install steps in its header) and `packaging/runtime.toml`
(sample, checked by a test). Not done: a package (deb, rpm, AUR), log output (only stdout and
stderr, which journald collects), the rest of the drivers.

### Studio (#15, started)

`crates/studio` (library `studio`, program `visioncraft-studio`; `rust-version` 1.92 because egui-snarl 0.13
needs it; the rest of the workspace stays at 1.87). It is on egui and eframe **0.37**, not 0.38: the
node editor `egui-snarl` 0.13 only supports 0.37. Both use wgpu 30, the same as `vision-gpu`.
Move to 0.38 when snarl does.
`Studio::show(ui)` draws one frame (so tests draw it headless): a menu bar and an `egui_tiles` tree of
panes (Tools, Project, Image, Nodes, Properties, Log, Tags), Blender-style splitting and docking by the
tile tree, a blue dark and a blue light theme (`Palette`), the tool list from `visiontools`. The
panes other than Tools are placeholders. `crates/studio/tests/shell.rs` renders the window with
`egui_kittest` and compares it with `tests/snapshots/*.png`; run with `UPDATE_SNAPSHOTS=1` to rewrite
them and look at the pictures. egui 0.38 API notes: `eframe::App::ui(&mut self, ui, frame)`,
`egui::Panel::top(..).show(ui, ..)`, `CentralPanel::default().show(ui, ..)`, `Id::unique`.
`deny.toml` now allows OFL-1.1 and Ubuntu-font-1.0 (egui's fonts); credit them in the studio's About.
The Nodes pane is the node editor (`graph_editor.rs`, `egui-snarl`): nodes and wires drawn from the
job (`Project`, `project.rs`: `add_tool`, `connect` with a type check, `disconnect`, `remove_node`,
`example`), pin colors by type, right-click on the canvas to add a tool by category, right-click a
node to delete it, drag from a pin to wire, and a new wire replaces the old one. The job is the truth:
every change goes through `Project` first. Tested in `tests/project.rs`.
The Properties pane (`properties.rs`) is built only from the descriptor: sliders for numbers and
integers, check boxes, text boxes and drop-down lists, each labelled for accessibility; an edit
writes a literal binding into the node. It follows a click on a node's title (egui-snarl 0.13 only
selects on shift-click or a rectangle). Points, lines, circles, regions and device settings still
show as text until the on-image editors and settings panels exist.
**Run from the studio** (`local_run.rs`, `viewer.rs`): the toolbar button "Run once" starts a runtime
inside the studio (`<data dir>/visioncraft-studio/local-runtime`), compiles the GPU kernels
(`KernelBundle::compile`, the studio has the `compile` feature), builds a package from the project
(job plus kernel bundle), activates it and runs a scan; the Image pane shows the last image with the
overlays (`role_color` maps roles to colors), the Log pane and the toolbar show what the scan
reported. The local camera `cam` reads pictures from a folder (`Studio::with_camera_folder`; the
example program's Acquire node uses it). Later the local runtime becomes a child process fed over
the same API as a remote one. `tests/run.rs` runs it headless on a real photograph with the software
GPU and snapshots the window.
**Image viewer**: wheel zooms around the cursor (0.2x to 64x of the fitted size, nearest-pixel when
magnified), dragging pans, a double click fits the picture; a readout shows the pixel under the
cursor. **Run continuously** (toolbar toggle): about 30 scans a second, the program is packaged only
when it changed (`LocalRun` compares the job), so editing a parameter takes effect on the next scan;
only failures go to the log, the toolbar shows the last scan.
**On-image editing** (`geometry.rs`): the geometry parameters (point, line, circle, region: rectangle,
ellipse, ring, polygon) of the selected node are drawn over the image with square handles; dragging a
handle changes the parameter (`move_handle`: sizes never drop below one pixel, a ring keeps
inner < outer, the rectangle and ellipse width handle also turns the shape). The Properties pane has
the same numbers as drag values (and a shape switch for regions), so exact values can be typed.
Not done: creating a polygon, adding and deleting polygon corners, snapping, editing when the selected
node's region is wired from another node, undo.
**Tool list** (Tools pane): a search box (matches name and category) and a click on a tool adds a node
to the program, drawn right of the others and selected, so its parameters show at once.
**Node name and enabled** are edited at the top of the Properties pane (a disabled node does not run and
holds its last outputs; a node whose enabled setting is wired or tag-bound shows a note instead).
**Breakpoints and stepping** (`runtime::Debugger`): `Runtime::set_breakpoints`, `paused_at`, `resume(step)`,
`step_next`. A manual scan stops before a top-level node that has a breakpoint, or before each node
while stepping, and waits; only a deactivated runtime stops (an activated one never waits for a
person); a step ends with its scan. Studio: the Properties pane has "Breakpoint before this node"
(red ring in the node header), the toolbar has Step (run once, stop before each node), and while a
scan is stopped shows "Stopped before X" with Continue and Step on; a yellow arrow marks the node.
A run that can stop is made on its own thread so the window stays alive. Not done: breakpoints inside
folders and function blocks, inspecting the inputs and outputs of the stopped node, debugging a
deployed runtime over the API (needs its own permission), conditional breakpoints.
**Node status and timings** (`timings.rs`): a scan report now lists every node (`ScanReport.nodes`:
path, name, status ok/failed/skipped/disabled with the message, tool time, whether the result came
from the cache); the API's scan answer carries the same (`nodes`) and `runtime-client` reads it. The
studio shows a dot in the status color in each node header (hover for the time or the failure), the
failure message at the top of the Properties pane, and a Timings tab: scan average, maximum and scans
per second over the last 100 scans, and per node the last, average and largest time (a cached node
does not count as a run). Not done: stepping and breakpoints, time studies saved to a file,
percentiles and jitter, trigger-to-result latency, per-node timings from a remote runtime.
**Workspaces** (`workspace.rs`): View, Save layout as workspace... saves the pane layout under a name in
`~/.config/visioncraft-studio/workspaces/<name>.json` (names are plain: letters, digits, space, - and
_); View, Workspaces lists them; the layout of the last session is saved on exit and restored at start
(`Studio::with_workspaces_dir`). **Themes**: `Palette::from_omarchy` reads an Omarchy `colors.toml`
(mode, accent, background as the pane color, dark_background or darker_background behind the panes,
foreground, dark_foreground as quiet text); View, Follow the Omarchy theme reads
`~/.config/omarchy/current/theme/colors.toml` and re-reads it whenever the file changes. The choice
is not remembered between sessions yet. Not done: picking a stock theme by name, deleting workspaces
in the UI, contrast checks on a followed theme, light/dark switching of icons.
**Undo and redo** (`history.rs`): each edit to the program is a step (a copy of the job, 200 kept);
a change is noticed by comparing the job with the last one seen once a frame, and a change made while
the pointer is down waits for the release, so one slider or handle drag is one step. Edit menu (Undo,
Redo), Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y (not while a text field has the keyboard), Ctrl+S saves. The
window title shows `*` before the program name while there is something unsaved (never saved, or
different from what is on disk). Undo redraws the node editor and keeps the node positions. Not done:
undoing node moves, undo of tag edits typed in a field as one step per word, a warning when closing
with unsaved changes.
**Project files** (`files.rs`): a project is a folder with `job.json` (program and tags, deterministic
JSON) and `job.layout.json` (node positions, apart from the program); writes go to a temporary file
that then replaces the old one. File menu: New project, Open project..., Save, Save as... The open and
save windows take a typed folder path (no native file dialog yet, so nothing outside VisionCraft is
touched). The Project pane shows and edits the program name, the folder, the node and tag counts.
Not done: several programs per project, function blocks and types folders, recent projects, dirty
marker and a warning when closing with unsaved changes, a native folder picker.
**Review before a deploy** (`review.rs`): the Runtimes pane lists what will not work on the signed-in
runtime (studio and runtime versions differ, the runtime reports a fault, the program grabs from a
camera the runtime lacks or one that does not work, a protocol mapping does not fit) and the deploy
waits for "Deploy despite these warnings". A role that may not see the devices gets only the
version and fault checks. Not done: checks against the tag mappings of a runtime other than
the active program, an OverrideWarnings permission check on the runtime, GPU memory estimates.
**Tag table** (`tags.rs`, the Tags tab): add and delete tags, rename, type (bool, the eight integers,
REAL, LREAL, STRING, point, line, circle), retentive flag, comment, and the value the last local run
left in the tag. The Properties pane has "Write outputs to tags": per output of the selected node, a
combo with the tags of the same type (`Project::set_write` refuses other types, `remove_tag` clears the
writes that pointed at the tag). The example program writes the blob count to "Blob count".
Not done: folders, arrays, user types, initial values, live values from a remote runtime, writing a
tag from the table, import and export.
**Runtimes pane** (`runtimes.rs`, tab beside Log and Tags): known runtimes saved in
`~/.config/visioncraft-studio/runtimes.json` (name, `host:port`, pinned fingerprint; passwords are
never saved). Add a runtime, "Fetch fingerprint", compare it with the one the runtime printed, "Trust
this fingerprint", then sign in (or "Create the first account" on a runtime that has none), then
Deploy program (package = job + kernel bundle built by the studio, `deploy.rs`; a checkbox is needed
when the runtime is activated), Activate/Deactivate, Scan now, Refresh. Calls run on threads so the
window never waits. The client is `crates/runtime-client` (blocking `reqwest` on rustls with a
verifier that accepts exactly the pinned certificate; `fetch_fingerprint` for the first contact).
`tests/runtimes.rs` drives the pane through the UI against a real HTTPS service. Scan now on a runtime brings the
image and its overlay (`last_image`, `last_overlay`), the tag values (`tag_list`) and the node
status and timings back into the Image pane, the tag table, the node dots and the Timings tab,
the same as a local run. Not done: a live view of a running runtime (polling), log from the runtime,
rollback, accounts and roles screens, remembering the user name, a start-up check of the status.
Camera folder: typed in the Project pane ("Picture folder"); changing it restarts the local runtime on the next run. Not saved between sessions yet.
Not done: continuous runs, step and breakpoints, node
previews, zoom and pan of the image, the convert-node popup for lossy wires, undo, selection by plain click on a node's body, node renaming, positions saved to
`NodeLayout`, the searchable palette, wire dragging filtering the palette; everything else (project folder, properties
from descriptors, image viewer with overlays and on-image editing, tag table, runtimes pane, deploy
dialog, workspaces saved per user, Omarchy `colors.toml` themes, the `--screenshot` option).

- CI flake: from 2026-12-07 the `check` job sometimes died with SIGSEGV in a `vision-gpu` test (the
  lavapipe on the runner, several tests opening software devices at once; it passed and failed on
  the same code, and never failed locally). The job now runs tests one at a time
  (`RUST_TEST_THREADS=1`). If it still crashes, share one software device per test binary.

## Crash reports and workspaces in the studio

The Runtimes pane shows the unacknowledged crash reports of the connected runtime (`GET
/api/crashes`, `Client::crashes`): a red line with the count, the text of each report under a
collapsing header, and the button "Acknowledge the crash reports" (`Client::acknowledge_crashes`;
needs the Activate permission). The View menu has "Delete workspace" next to "Workspaces".
Tests: `crates/studio/tests/runtimes.rs`, `workspaces.rs`, `crates/runtime-client/tests/client.rs`.

### Accounts in the studio

The Runtimes pane has a collapsing section "Accounts" when signed in (`accounts_pane.rs`,
`Client::accounts/define_role/add_account/remove_account/reset_password/change_password`). It reads
the accounts when opened; a role without the ManageAccounts permission sees a message and "Try
again". It lists accounts with role, resets a password, removes an account after a confirmation,
adds an account with a role, defines or edits a role with a checkbox for each permission (the list
of permissions comes from the runtime's own roles) and changes the signed-in user's own password.
Every change goes to the runtime and the list is read again. Lesson from the test: rows of widgets
in a pane must wrap (`horizontal_wrapped`), or buttons end up under the next pane and cannot be
clicked.

## Folders and function blocks in the studio (#16)

`Project` has a scope (the open folders): `graph()`/`graph_mut()` are the graph being edited, `enter`,
`leave_to`, `scope_names`, `scope_pins`, `add_folder`, `add_pin`, `remove_pin` (also drops the wires
that used the pin, outside and inside), `connect_pin` (input pin of the open folder to a node
input, a `Binding::Pin`), `connect_output_pin` (node output to an output pin, an entry of
`output_bindings`), `ports_of` (ports of a tool or a folder). `remove_tag` clears writes in folders too.
The node editor (`graph_editor.rs`) shows the open folder with two stand-in nodes, "Inputs" and
"Outputs" (fixed ids `PINS_IN`, `PINS_OUT`, not part of the program), a path above the editor
("Top level > Folder", only when a folder is open, so the top-level snapshots did not change), an Open
button on a folder node's header, and "Add a folder" in the canvas menu. Node positions of other
folders are remembered while one is open. The view is built again when pins change
(`pins_signature`), because wires are numbered by pin position. The properties pane shows a
folder's name, pins (add with a name, direction and type, remove with its wires) and
"Write outputs to tags". The deploy review also looks for cameras inside folders and blocks.
Tests: `tests/project.rs` (folder run through the executor: 3 + 4 into a folder that doubles it
gives 14; removing pins; the editor entering and leaving; the UI test that opens a folder with the
pointer at a position taken from the snapshot, selects it, adds and removes a pin). In the node
editor tests press with the pointer (`hover_at`, `drag_at`, `drop_at`): the editor draws in a
zoomed, panned layer, so a node's accessibility rectangle is not where it is on screen.
Function blocks use the same machinery: `Project::block` (the open definition) takes the place of
the top level of the program in `root()`; `depth()` counts the open block and folders; `leave_to(0)`
leaves both; `scope_names()` starts with "Function block <name>". `add_block`, `add_block_pin`,
`remove_block_pin` (drops the wires at every instance), `add_block_instance` (refused while a
definition is open: a block holds no blocks), `enter_block`. The canvas menu has "New function block"
(makes one and opens it) and "Add a function block" (instances). An instance node has an Open button
for the definition; with a definition open and nothing selected the properties pane shows its name
and pins. Test: a block used twice (3 + 4 and 10 + 20 doubled give 14 and 60 through the executor).
Timings are kept by node path (folders and block instances above the node): the Timings pane lists
nodes inside folders indented under them, the editor's status dots and the properties pane use
`Timings::at(scope, in_block, id)`. Breakpoints and steps work at any depth (`Debugger::before_node`
takes the path; `paused_path` gives the folders above the stopped node and the editor shows the
yellow arrow on the folder while the scan waits inside it). Test: breakpoint inside a folder in
`tests/run.rs`. "Group the selected nodes into a folder" (canvas menu, `Project::group`): wires from
outside become input pins, wires to outside output pins, pins of the open folder the nodes read are
passed through; a pin name is used once per body. Tests run the program before and after grouping
and compare the written values. Function blocks are shared as files: File > Export function block
writes `<name>.block.json` (the definition as JSON), File > Import function block reads one
(`Project::export_block`, `import_block`): new ids for the block and every node inside, a number
added to a name already used, tags let go (writes dropped, tag inputs unwired), and a refusal that
names tools this studio does not have. Not done: a library folder the studio lists, and updating
the copies of a block in several jobs when the file changes.

## Data types in the studio (#17)

The Tags pane starts with a collapsing "Data types" section (`data_types.rs`): add a data type, name
it, add and remove members (name, type, comment), remove the type when nothing uses it (the button is
disabled with the reason otherwise), and the problems the runtime would refuse (a type that holds
itself, a member name used twice, an unknown type) in red. The type of a tag or member is edited
with one editor (`data_types::type_editor`): the elementary types, ARRAY (first and last index and the
element type, which may itself be an array or a data type) and the user data types (not the one
being edited). `Project` has `add_data_type`, `remove_data_type`, `add_member`,
`data_type_in_use`, `data_type_problems`, `type_name_in`; `set_write` and the "Write outputs to
tags" list compare port types, so an array tag takes a list output and a user data type tag a record.
Tests: `tests/project.rs` (members, use, self-holding type, array tag with the blob list) and
`tests/datatypes.rs` (the UI: define a type, add and remove members, make a tag an array, then a user
type). Lessons for kittest: a combo box list scrolls inside 200 points, so `scroll_to_me` the item
before clicking it; a combo box and a drag value need accessible names. Not done: default values of
members, editing the value of an array or user type tag by hand.

## Spreadsheet in the studio (#19)

A new pane "Sheet" (tab next to Timings in the default workspace; the snapshots of the default
layout were updated for the extra tab). It is another view of the top level of the program:
a grid with column letters and row numbers; a function cell is a node (its name, tinted by how it
did in the last scan), a result cell shows one output of a node ("label: value", the value as text
from the last scan), an empty cell is where something can go. Click a cell and the bar above the grid
offers what fits: for an empty cell "Add a tool here" (by category), "Add a calculation here" (a
math node) and "Show a result here" (a result cell of any output that is not an image); for a function
cell "Input <name>" (wire it from an output of the right type of another function, or disconnect),
"Move" (then click the target cell; result cells move with it) and "Delete the function"; for a
result cell "Remove the result cell". Clicking a function or result cell selects its node for the
properties pane. A node that has no cell is placed in column A in the order the wires need, with the
result cells its tool descriptor asks for (`sheet` cells, relative places); a result cell whose place
is taken is left out. The model is `visioncore::Sheet` (`CellPos`, `Readout`, `column_name`), saved in
`job.sheet.json` next to the job and the node layout, never in the job; a missing or broken file means
the cells are placed again. `Project` has `sheet_place_missing`, `sheet_add_tool`, `sheet_add_readout`,
`sheet_remove_readout`, `sheet_move`, `sheet_sources`, `add_top_tool`. Result cells need node outputs:
`runtime::NodeTiming.shown` (output name to short text, images left out, `Value::summary`) is filled by
the scan, sent in the scan answer (`NodeAnswer.shown`) and kept by the studio's `Timings`.
Tests: `tests/sheet.rs` (placement and snapshot, a run fills the result cell, adding a tool, wiring,
result cells, moving, deleting) and `tests/files.rs` (the sheet file). Not done: dragging cells with
the mouse, cell references typed into parameters, folders and blocks in the sheet (only the top
level shows), a sheet cell for the node editor's selection, copy and paste of cells.

## Script nodes (#20)

Done as described in [SCRIPTING.md](SCRIPTING.md): `visioncore::NodeKind::Script` with its pins,
the `ScriptEngine` trait and validation; the executor runs a script node (inputs read like a tool's,
the result cached for the same inputs, failures as failed nodes); `crates/scripting` runs them on
Monty 1.7.0 (pinned with `=`) with a 50 ms limit, no files, network or system access, and the value
conversion; the runtime links it; the studio edits it (script text, compile check, pins, canvas menu).
`deny.toml` allows `Python-2.0.1`, `Apache-2.0 WITH LLVM-exception`, `BlueOak-1.0.0` and
`Unicode-DFS-2016` for Monty and its dependencies. The aarch64 build of Monty needs the C
compiler CI already installs for `ring`: not yet seen to pass in CI. Not done: see SCRIPTING.md
(static state, worker processes, per-node limits).

## Studio for feedback (2026-12-10)

So the maintainer can try the studio and report on its interface while the tools are in development:
File > Quit closes the window; Help > About shows version and license; Help > "Report a problem..."
writes `<studio dir>/reports/problem-<seconds>.txt` (version, OS, the log and the program) and opens a
window with the path, a copy button and the issues link; the Project pane has "Use the sample
pictures" (writes the three CC0 test photos, embedded in the binary, to `<studio dir>/sample-pictures`
and points the local camera at them) and "Browse..." next to the picture folder, and the Open and
Save as windows have "Browse..." too (native folder dialog through the XDG portal, `rfd` with only
the `xdg-portal` feature, run on its own thread: `picker.rs`). A panic in the studio writes
`<studio dir>/crashes/crash-<seconds>.txt` (`install_crash_hook`), and the next start says so in the
log once. `<studio dir>` is `~/.local/share/visioncraft-studio/studio` (`default_studio_dir`).
Code: `feedback.rs`, `picker.rs`; tests `tests/feedback.rs`, `tests/crash.rs`. Not tested: the real
native dialog (needs a desktop and portal), the window's Close command beyond the flag
(`wants_to_quit`). Standards pass in the same change: `operator.html` and the two scripts in
`scripts/` follow the Bash and HTML rules (functions, `[[ ]]`, 2-space indent, lines within 80);
the scripts were run against stub `minisign`, `gh` and `sudo`, the page only syntax-checked (no
browser).

## Studio start-up settings

`visioncraft-studio` (main.rs) now loads the saved runtimes, the layout of the last session
(workspaces folder, saved on exit) and the theme choice. Before this, main.rs did not pass the
workspaces folder, so the layout was never remembered in the real window. The theme choice is the
file `theme` (`dark`, `light` or `omarchy`) next to `runtimes.json` in `~/.config/visioncraft-studio`;
the View menu writes it. With no file the studio follows the Omarchy theme when `colors.toml` exists,
else it is dark. Tested with `Studio::with_theme_file`; the window itself is not run in tests.

## Next steps, in order

When a spike or feature ends, write the result in `docs/spikes/` or DESIGN.md, push, and
close the issue. (Rewritten 2026-12-09. The user's order: everything that needs no hardware
first, physical cameras and PLCs last.)

1. **Check CI** on the Monty commit: the aarch64 build of Monty needs the cross C compiler.
2. **Updates (#32):** studio update window, runtime update endpoint, AppImage and zsync. The user
   must back up `~/vc-keys/*.key` offline.
3. **Remaining runtime items (#12, #14):** WebSocket for live images and tags, supervisor process for
   aborts, packages (deb, rpm, AUR), log output, operator page checked in a browser (never tried: the
   self-signed certificate blocks the automation browser).
4. **Script node follow-ups** (#20): static state, worker processes (`monty-pool`), per-node limits.
5. **Spreadsheet follow-ups** (#19): mouse drag of cells, typed cell references, folders and function
   blocks in the sheet, copy and paste.
6. **Studio polish (#15, #16):** palette categories and aliases, polygon creation, a live view of a
   running runtime, a native file picker for the function block files.
7. **Tools (#10):** golden-image tests for the tools that return numbers, packed pixel formats, native
   16-bit paths on the GPU (done for most tools), Tier 2 tools, the edge-based match contrast limit (#35).
8. **Later features:** logging node (#21), datasets (#22), AI nodes (#23), MCP server (#24), help and
   example programs (#26), HMI editor (#27), 3D (#28, #29).
9. **Housekeeping (#25, #30):** CLA, trademark, license section 7, tool signing and the tool editor
   add-in. Re-check the RSA advisory now and then (#34).
10. **Hardware, last:** the GigE and USB3 cameras (`vision.gige-vision` against the real camera, then
    USB3 Vision with `viva-u3v` or `cameleon`), V4L2 for webcams, OPC UA with a real PLC or UaExpert.

## Login throttling (#12)

`service::throttle`: every wrong password counts against the account name (`user:<name>`) and the
peer address (`ip:<addr>`, read from the connection, so it works over HTTPS and not in the router-only
tests). After 5 wrong passwords in a row the key is blocked for 1 s, doubling with each further
failure up to 15 minutes; a right password clears the key; idle keys are forgotten after an hour. A
blocked login gets 429 with `retry-after`, even with the right password. Either key can block: name
only would let anyone lock a user out, address only would not stop guessers with many addresses.
Users behind one NAT share an address key. Not done: password reset, per-tag write permissions,
audit log, throttling the API tokens.

### Triggers and heartbeat (#12)

`Job.trigger` (`visioncore::Trigger`, serde default `Manual`): `Manual`, `Continuous`, `Timer {
interval_ms }`, `TagRising { tag }` (a BOOL tag of the job; `validate` checks both). The scan thread
(`runtime::serve`) acts on it only while activated: continuous scans back to back; the timer scans on
a fixed schedule and counts the periods that passed during a scan into MissedTriggers (no queue); a
write to the watched tag (API `PUT /api/tags/{id}`, or `Runtime::set_tag`) that takes it false to true
runs one scan once the writer has its answer. Manual scans (Run once, `POST /api/scan`) always work.
The old `Runtime::set_continuous` is gone (use the trigger). The Heartbeat system tag now flips about
once a second on its own timer (`TagStore::beat`), not with each scan, as DESIGN says. The studio's
Project pane has the Trigger setting. Not done: hardware input triggers (come with the drivers),
trigger-to-result latency, counting missed edge triggers.

### Runtime program (#12, started)

`crates/visioncraft-runtime`: the binary `visioncraft-runtime [runtime.toml]`. Settings (`Settings`,
TOML, unknown keys are errors): `data_dir`, `listen` (default `0.0.0.0:8443`), `names` (certificate
names), `boot_state`, `manual_scans_while_deactivated`, `gpu` (`fastest`/`software`/`off`), `gpu_cache_mb` (16 to 65536, default 512: the byte budget of
images a scan keeps on the GPU, passed to `Executor::with_device_budget`),
`[cameras.<name>]` with `driver`, `version` and `[cameras.<name>.config]` (values written as
`{ Text = "..." }`). It registers every built-in tool and the file-camera driver, opens the
runtime, makes or loads the certificate under `<data_dir>/tls`, prints the fingerprint and serves
until Ctrl-C (graceful stop, 10 s). Tried by hand: starts, answers 401 on `/api/status`, serves the
operator page. Stops on Ctrl-C and on SIGTERM (what systemd sends), tested with the real binary.
`packaging/visioncraft-runtime.service` (user `visioncraft`, `/var/lib/visioncraft`, hardened:
`systemd-analyze security` says 4.2 OK; install steps in its header) and `packaging/runtime.toml`
(sample, checked by a test). Not done: a package (deb, rpm, AUR), log output (only stdout and
stderr, which journald collects), the rest of the drivers.

### Studio (#15, started)

`crates/studio` (library `studio`, program `visioncraft-studio`; `rust-version` 1.92 because egui-snarl 0.13
needs it; the rest of the workspace stays at 1.87). It is on egui and eframe **0.37**, not 0.38: the
node editor `egui-snarl` 0.13 only supports 0.37. Both use wgpu 30, the same as `vision-gpu`.
Move to 0.38 when snarl does.
`Studio::show(ui)` draws one frame (so tests draw it headless): a menu bar and an `egui_tiles` tree of
panes (Tools, Project, Image, Nodes, Properties, Log, Tags), Blender-style splitting and docking by the
tile tree, a blue dark and a blue light theme (`Palette`), the tool list from `visiontools`. The
panes other than Tools are placeholders. `crates/studio/tests/shell.rs` renders the window with
`egui_kittest` and compares it with `tests/snapshots/*.png`; run with `UPDATE_SNAPSHOTS=1` to rewrite
them and look at the pictures. egui 0.38 API notes: `eframe::App::ui(&mut self, ui, frame)`,
`egui::Panel::top(..).show(ui, ..)`, `CentralPanel::default().show(ui, ..)`, `Id::unique`.
`deny.toml` now allows OFL-1.1 and Ubuntu-font-1.0 (egui's fonts); credit them in the studio's About.
The Nodes pane is the node editor (`graph_editor.rs`, `egui-snarl`): nodes and wires drawn from the
job (`Project`, `project.rs`: `add_tool`, `connect` with a type check, `disconnect`, `remove_node`,
`example`), pin colors by type, right-click on the canvas to add a tool by category, right-click a
node to delete it, drag from a pin to wire, and a new wire replaces the old one. The job is the truth:
every change goes through `Project` first. Tested in `tests/project.rs`.
The Properties pane (`properties.rs`) is built only from the descriptor: sliders for numbers and
integers, check boxes, text boxes and drop-down lists, each labelled for accessibility; an edit
writes a literal binding into the node. It follows a click on a node's title (egui-snarl 0.13 only
selects on shift-click or a rectangle). Points, lines, circles, regions and device settings still
show as text until the on-image editors and settings panels exist.
**Run from the studio** (`local_run.rs`, `viewer.rs`): the toolbar button "Run once" starts a runtime
inside the studio (`<data dir>/visioncraft-studio/local-runtime`), compiles the GPU kernels
(`KernelBundle::compile`, the studio has the `compile` feature), builds a package from the project
(job plus kernel bundle), activates it and runs a scan; the Image pane shows the last image with the
overlays (`role_color` maps roles to colors), the Log pane and the toolbar show what the scan
reported. The local camera `cam` reads pictures from a folder (`Studio::with_camera_folder`; the
example program's Acquire node uses it). Later the local runtime becomes a child process fed over
the same API as a remote one. `tests/run.rs` runs it headless on a real photograph with the software
GPU and snapshots the window.
**Image viewer**: wheel zooms around the cursor (0.2x to 64x of the fitted size, nearest-pixel when
magnified), dragging pans, a double click fits the picture; a readout shows the pixel under the
cursor. **Run continuously** (toolbar toggle): about 30 scans a second, the program is packaged only
when it changed (`LocalRun` compares the job), so editing a parameter takes effect on the next scan;
only failures go to the log, the toolbar shows the last scan.
**On-image editing** (`geometry.rs`): the geometry parameters (point, line, circle, region: rectangle,
ellipse, ring, polygon) of the selected node are drawn over the image with square handles; dragging a
handle changes the parameter (`move_handle`: sizes never drop below one pixel, a ring keeps
inner < outer, the rectangle and ellipse width handle also turns the shape). The Properties pane has
the same numbers as drag values (and a shape switch for regions), so exact values can be typed.
Not done: creating a polygon, adding and deleting polygon corners, snapping, editing when the selected
node's region is wired from another node, undo.
**Tool list** (Tools pane): a search box (matches name and category) and a click on a tool adds a node
to the program, drawn right of the others and selected, so its parameters show at once.
**Node name and enabled** are edited at the top of the Properties pane (a disabled node does not run and
holds its last outputs; a node whose enabled setting is wired or tag-bound shows a note instead).
**Breakpoints and stepping** (`runtime::Debugger`): `Runtime::set_breakpoints`, `paused_at`, `resume(step)`,
`step_next`. A manual scan stops before a top-level node that has a breakpoint, or before each node
while stepping, and waits; only a deactivated runtime stops (an activated one never waits for a
person); a step ends with its scan. Studio: the Properties pane has "Breakpoint before this node"
(red ring in the node header), the toolbar has Step (run once, stop before each node), and while a
scan is stopped shows "Stopped before X" with Continue and Step on; a yellow arrow marks the node.
A run that can stop is made on its own thread so the window stays alive. Not done: breakpoints inside
folders and function blocks, inspecting the inputs and outputs of the stopped node, debugging a
deployed runtime over the API (needs its own permission), conditional breakpoints.
**Node status and timings** (`timings.rs`): a scan report now lists every node (`ScanReport.nodes`:
path, name, status ok/failed/skipped/disabled with the message, tool time, whether the result came
from the cache); the API's scan answer carries the same (`nodes`) and `runtime-client` reads it. The
studio shows a dot in the status color in each node header (hover for the time or the failure), the
failure message at the top of the Properties pane, and a Timings tab: scan average, maximum and scans
per second over the last 100 scans, and per node the last, average and largest time (a cached node
does not count as a run). Not done: stepping and breakpoints, time studies saved to a file,
percentiles and jitter, trigger-to-result latency, per-node timings from a remote runtime.
**Workspaces** (`workspace.rs`): View, Save layout as workspace... saves the pane layout under a name in
`~/.config/visioncraft-studio/workspaces/<name>.json` (names are plain: letters, digits, space, - and
_); View, Workspaces lists them; the layout of the last session is saved on exit and restored at start
(`Studio::with_workspaces_dir`). **Themes**: `Palette::from_omarchy` reads an Omarchy `colors.toml`
(mode, accent, background as the pane color, dark_background or darker_background behind the panes,
foreground, dark_foreground as quiet text); View, Follow the Omarchy theme reads
`~/.config/omarchy/current/theme/colors.toml` and re-reads it whenever the file changes. The choice
is not remembered between sessions yet. Not done: picking a stock theme by name, deleting workspaces
in the UI, contrast checks on a followed theme, light/dark switching of icons.
**Undo and redo** (`history.rs`): each edit to the program is a step (a copy of the job, 200 kept);
a change is noticed by comparing the job with the last one seen once a frame, and a change made while
the pointer is down waits for the release, so one slider or handle drag is one step. Edit menu (Undo,
Redo), Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y (not while a text field has the keyboard), Ctrl+S saves. The
window title shows `*` before the program name while there is something unsaved (never saved, or
different from what is on disk). Undo redraws the node editor and keeps the node positions. Not done:
undoing node moves, undo of tag edits typed in a field as one step per word, a warning when closing
with unsaved changes.
**Project files** (`files.rs`): a project is a folder with `job.json` (program and tags, deterministic
JSON) and `job.layout.json` (node positions, apart from the program); writes go to a temporary file
that then replaces the old one. File menu: New project, Open project..., Save, Save as... The open and
save windows take a typed folder path (no native file dialog yet, so nothing outside VisionCraft is
touched). The Project pane shows and edits the program name, the folder, the node and tag counts.
Not done: several programs per project, function blocks and types folders, recent projects, dirty
marker and a warning when closing with unsaved changes, a native folder picker.
**Review before a deploy** (`review.rs`): the Runtimes pane lists what will not work on the signed-in
runtime (studio and runtime versions differ, the runtime reports a fault, the program grabs from a
camera the runtime lacks or one that does not work, a protocol mapping does not fit) and the deploy
waits for "Deploy despite these warnings". A role that may not see the devices gets only the
version and fault checks. Not done: checks against the tag mappings of a runtime other than
the active program, an OverrideWarnings permission check on the runtime, GPU memory estimates.
**Tag table** (`tags.rs`, the Tags tab): add and delete tags, rename, type (bool, the eight integers,
REAL, LREAL, STRING, point, line, circle), retentive flag, comment, and the value the last local run
left in the tag. The Properties pane has "Write outputs to tags": per output of the selected node, a
combo with the tags of the same type (`Project::set_write` refuses other types, `remove_tag` clears the
writes that pointed at the tag). The example program writes the blob count to "Blob count".
Not done: folders, arrays, user types, initial values, live values from a remote runtime, writing a
tag from the table, import and export.
**Runtimes pane** (`runtimes.rs`, tab beside Log and Tags): known runtimes saved in
`~/.config/visioncraft-studio/runtimes.json` (name, `host:port`, pinned fingerprint; passwords are
never saved). Add a runtime, "Fetch fingerprint", compare it with the one the runtime printed, "Trust
this fingerprint", then sign in (or "Create the first account" on a runtime that has none), then
Deploy program (package = job + kernel bundle built by the studio, `deploy.rs`; a checkbox is needed
when the runtime is activated), Activate/Deactivate, Scan now, Refresh. Calls run on threads so the
window never waits. The client is `crates/runtime-client` (blocking `reqwest` on rustls with a
verifier that accepts exactly the pinned certificate; `fetch_fingerprint` for the first contact).
`tests/runtimes.rs` drives the pane through the UI against a real HTTPS service. Scan now on a runtime brings the
image and its overlay (`last_image`, `last_overlay`), the tag values (`tag_list`) and the node
status and timings back into the Image pane, the tag table, the node dots and the Timings tab,
the same as a local run. Not done: a live view of a running runtime (polling), log from the runtime,
rollback, accounts and roles screens, remembering the user name, a start-up check of the status.
Camera folder: typed in the Project pane ("Picture folder"); changing it restarts the local runtime on the next run. Not saved between sessions yet.
Not done: continuous runs, step and breakpoints, node
previews, zoom and pan of the image, the convert-node popup for lossy wires, undo, selection by plain click on a node's body, node renaming, positions saved to
`NodeLayout`, the searchable palette, wire dragging filtering the palette; everything else (project folder, properties
from descriptors, image viewer with overlays and on-image editing, tag table, runtimes pane, deploy
dialog, workspaces saved per user, Omarchy `colors.toml` themes, the `--screenshot` option).

- CI flake: from 2026-12-07 the `check` job sometimes died with SIGSEGV in a `vision-gpu` test (the
  lavapipe on the runner, several tests opening software devices at once; it passed and failed on
  the same code, and never failed locally). The job now runs tests one at a time
  (`RUST_TEST_THREADS=1`). If it still crashes, share one software device per test binary.

## Crash reports and workspaces in the studio

The Runtimes pane shows the unacknowledged crash reports of the connected runtime (`GET
/api/crashes`, `Client::crashes`): a red line with the count, the text of each report under a
collapsing header, and the button "Acknowledge the crash reports" (`Client::acknowledge_crashes`;
needs the Activate permission). The View menu has "Delete workspace" next to "Workspaces".
Tests: `crates/studio/tests/runtimes.rs`, `workspaces.rs`, `crates/runtime-client/tests/client.rs`.

### Accounts in the studio

The Runtimes pane has a collapsing section "Accounts" when signed in (`accounts_pane.rs`,
`Client::accounts/define_role/add_account/remove_account/reset_password/change_password`). It reads
the accounts when opened; a role without the ManageAccounts permission sees a message and "Try
again". It lists accounts with role, resets a password, removes an account after a confirmation,
adds an account with a role, defines or edits a role with a checkbox for each permission (the list
of permissions comes from the runtime's own roles) and changes the signed-in user's own password.
Every change goes to the runtime and the list is read again. Lesson from the test: rows of widgets
in a pane must wrap (`horizontal_wrapped`), or buttons end up under the next pane and cannot be
clicked.

## Folders and function blocks in the studio (#16)

`Project` has a scope (the open folders): `graph()`/`graph_mut()` are the graph being edited, `enter`,
`leave_to`, `scope_names`, `scope_pins`, `add_folder`, `add_pin`, `remove_pin` (also drops the wires
that used the pin, outside and inside), `connect_pin` (input pin of the open folder to a node
input, a `Binding::Pin`), `connect_output_pin` (node output to an output pin, an entry of
`output_bindings`), `ports_of` (ports of a tool or a folder). `remove_tag` clears writes in folders too.
The node editor (`graph_editor.rs`) shows the open folder with two stand-in nodes, "Inputs" and
"Outputs" (fixed ids `PINS_IN`, `PINS_OUT`, not part of the program), a path above the editor
("Top level > Folder", only when a folder is open, so the top-level snapshots did not change), an Open
button on a folder node's header, and "Add a folder" in the canvas menu. Node positions of other
folders are remembered while one is open. The view is built again when pins change
(`pins_signature`), because wires are numbered by pin position. The properties pane shows a
folder's name, pins (add with a name, direction and type, remove with its wires) and
"Write outputs to tags". The deploy review also looks for cameras inside folders and blocks.
Tests: `tests/project.rs` (folder run through the executor: 3 + 4 into a folder that doubles it
gives 14; removing pins; the editor entering and leaving; the UI test that opens a folder with the
pointer at a position taken from the snapshot, selects it, adds and removes a pin). In the node
editor tests press with the pointer (`hover_at`, `drag_at`, `drop_at`): the editor draws in a
zoomed, panned layer, so a node's accessibility rectangle is not where it is on screen.
Function blocks use the same machinery: `Project::block` (the open definition) takes the place of
the top level of the program in `root()`; `depth()` counts the open block and folders; `leave_to(0)`
leaves both; `scope_names()` starts with "Function block <name>". `add_block`, `add_block_pin`,
`remove_block_pin` (drops the wires at every instance), `add_block_instance` (refused while a
definition is open: a block holds no blocks), `enter_block`. The canvas menu has "New function block"
(makes one and opens it) and "Add a function block" (instances). An instance node has an Open button
for the definition; with a definition open and nothing selected the properties pane shows its name
and pins. Test: a block used twice (3 + 4 and 10 + 20 doubled give 14 and 60 through the executor).
Timings are kept by node path (folders and block instances above the node): the Timings pane lists
nodes inside folders indented under them, the editor's status dots and the properties pane use
`Timings::at(scope, in_block, id)`. Breakpoints and steps work at any depth (`Debugger::before_node`
takes the path; `paused_path` gives the folders above the stopped node and the editor shows the
yellow arrow on the folder while the scan waits inside it). Test: breakpoint inside a folder in
`tests/run.rs`. "Group the selected nodes into a folder" (canvas menu, `Project::group`): wires from
outside become input pins, wires to outside output pins, pins of the open folder the nodes read are
passed through; a pin name is used once per body. Tests run the program before and after grouping
and compare the written values. Function blocks are shared as files: File > Export function block
writes `<name>.block.json` (the definition as JSON), File > Import function block reads one
(`Project::export_block`, `import_block`): new ids for the block and every node inside, a number
added to a name already used, tags let go (writes dropped, tag inputs unwired), and a refusal that
names tools this studio does not have. Not done: a library folder the studio lists, and updating
the copies of a block in several jobs when the file changes.

## Data types in the studio (#17)

The Tags pane starts with a collapsing "Data types" section (`data_types.rs`): add a data type, name
it, add and remove members (name, type, comment), remove the type when nothing uses it (the button is
disabled with the reason otherwise), and the problems the runtime would refuse (a type that holds
itself, a member name used twice, an unknown type) in red. The type of a tag or member is edited
with one editor (`data_types::type_editor`): the elementary types, ARRAY (first and last index and the
element type, which may itself be an array or a data type) and the user data types (not the one
being edited). `Project` has `add_data_type`, `remove_data_type`, `add_member`,
`data_type_in_use`, `data_type_problems`, `type_name_in`; `set_write` and the "Write outputs to
tags" list compare port types, so an array tag takes a list output and a user data type tag a record.
Tests: `tests/project.rs` (members, use, self-holding type, array tag with the blob list) and
`tests/datatypes.rs` (the UI: define a type, add and remove members, make a tag an array, then a user
type). Lessons for kittest: a combo box list scrolls inside 200 points, so `scroll_to_me` the item
before clicking it; a combo box and a drag value need accessible names. Not done: default values of
members, editing the value of an array or user type tag by hand.

## Spreadsheet in the studio (#19)

A new pane "Sheet" (tab next to Timings in the default workspace; the snapshots of the default
layout were updated for the extra tab). It is another view of the top level of the program:
a grid with column letters and row numbers; a function cell is a node (its name, tinted by how it
did in the last scan), a result cell shows one output of a node ("label: value", the value as text
from the last scan), an empty cell is where something can go. Click a cell and the bar above the grid
offers what fits: for an empty cell "Add a tool here" (by category), "Add a calculation here" (a
math node) and "Show a result here" (a result cell of any output that is not an image); for a function
cell "Input <name>" (wire it from an output of the right type of another function, or disconnect),
"Move" (then click the target cell; result cells move with it) and "Delete the function"; for a
result cell "Remove the result cell". Clicking a function or result cell selects its node for the
properties pane. A node that has no cell is placed in column A in the order the wires need, with the
result cells its tool descriptor asks for (`sheet` cells, relative places); a result cell whose place
is taken is left out. The model is `visioncore::Sheet` (`CellPos`, `Readout`, `column_name`), saved in
`job.sheet.json` next to the job and the node layout, never in the job; a missing or broken file means
the cells are placed again. `Project` has `sheet_place_missing`, `sheet_add_tool`, `sheet_add_readout`,
`sheet_remove_readout`, `sheet_move`, `sheet_sources`, `add_top_tool`. Result cells need node outputs:
`runtime::NodeTiming.shown` (output name to short text, images left out, `Value::summary`) is filled by
the scan, sent in the scan answer (`NodeAnswer.shown`) and kept by the studio's `Timings`.
Tests: `tests/sheet.rs` (placement and snapshot, a run fills the result cell, adding a tool, wiring,
result cells, moving, deleting) and `tests/files.rs` (the sheet file). Not done: dragging cells with
the mouse, cell references typed into parameters, folders and blocks in the sheet (only the top
level shows), a sheet cell for the node editor's selection, copy and paste of cells.

## Script nodes (#20)

Done as described in [SCRIPTING.md](SCRIPTING.md): `visioncore::NodeKind::Script` with its pins,
the `ScriptEngine` trait and validation; the executor runs a script node (inputs read like a tool's,
the result cached for the same inputs, failures as failed nodes); `crates/scripting` runs them on
Monty 1.7.0 (pinned with `=`) with a 50 ms limit, no files, network or system access, and the value
conversion; the runtime links it; the studio edits it (script text, compile check, pins, canvas menu).
`deny.toml` allows `Python-2.0.1`, `Apache-2.0 WITH LLVM-exception`, `BlueOak-1.0.0` and
`Unicode-DFS-2016` for Monty and its dependencies. The aarch64 build of Monty needs the C
compiler CI already installs for `ring`: not yet seen to pass in CI. Not done: see SCRIPTING.md
(static state, worker processes, per-node limits).

## Studio start-up settings

`visioncraft-studio` (main.rs) now loads the saved runtimes, the layout of the last session
(workspaces folder, saved on exit) and the theme choice. Before this, main.rs did not pass the
workspaces folder, so the layout was never remembered in the real window. The theme choice is the
file `theme` (`dark`, `light` or `omarchy`) next to `runtimes.json` in `~/.config/visioncraft-studio`;
the View menu writes it. With no file the studio follows the Omarchy theme when `colors.toml` exists,
else it is dark. Tested with `Studio::with_theme_file`; the window itself is not run in tests.

## Next steps, in order

When a spike or feature ends, write the result in `docs/spikes/` or DESIGN.md, push, and
close the issue. (Rewritten 2026-12-08; the earlier list was done.)

1. **Try the real hardware.** The maintainer has a GigE and a USB3 camera: run the GigE driver
   (`vision.gige-vision`) against the real camera, fix what the simulated one hid, then USB3 Vision
   (`viva-u3v`, fallback `cameleon`). V4L2 for webcams (needs a device to test).
2. **OPC UA follow-ups:** the server link is done (see Drivers and devices); try it with a real PLC or
   UaExpert, and re-check the RSA advisory (RUSTSEC-2023-0071, decided: keep and wait, issue #34).
3. **Spreadsheet editor (#19), second part.** The first part is done (see Spreadsheet in the studio).
   Folders, function blocks, grouping, sharing blocks and the data type editor are done too.
4. **Script node follow-ups** (#20): static state, worker processes (`monty-pool`), per-node limits.
5. **Remaining runtime items (#12, #14):** WebSocket for live images and tags, supervisor process for
   aborts, packages (the systemd unit and the GPU cache setting are done), log output, operator page checked in a
   browser (never tried: the self-signed certificate blocks the automation browser).
6. **Updates (#32):** studio update window, runtime update endpoint, AppImage and zsync. The user
   must back up `~/vc-keys/*.key` offline.
7. **Studio polish (#15, #16):** palette categories and aliases, polygon creation, stepping inside
   folders, a native folder picker, a live view of a running runtime.
8. **Tools (#10):** more real-image tests (find circle, find line, blob, both pattern matches have one; the matches paste a real coin crop at a known pose onto a real photo), golden-image
   tests for the tools that return numbers, packed pixel formats, native 16-bit paths on the GPU
   (done for most tools), Tier 2 tools.
9. **Housekeeping (#25, #30):** CLA, trademark, license section 7, tool signing and the tool editor
   add-in.

## Login throttling (#12)

`service::throttle`: every wrong password counts against the account name (`user:<name>`) and the
peer address (`ip:<addr>`, read from the connection, so it works over HTTPS and not in the router-only
tests). After 5 wrong passwords in a row the key is blocked for 1 s, doubling with each further
failure up to 15 minutes; a right password clears the key; idle keys are forgotten after an hour. A
blocked login gets 429 with `retry-after`, even with the right password. Either key can block: name
only would let anyone lock a user out, address only would not stop guessers with many addresses.
Users behind one NAT share an address key. Not done: password reset, per-tag write permissions,
audit log, throttling the API tokens.

### Triggers and heartbeat (#12)

`Job.trigger` (`visioncore::Trigger`, serde default `Manual`): `Manual`, `Continuous`, `Timer {
interval_ms }`, `TagRising { tag }` (a BOOL tag of the job; `validate` checks both). The scan thread
(`runtime::serve`) acts on it only while activated: continuous scans back to back; the timer scans on
a fixed schedule and counts the periods that passed during a scan into MissedTriggers (no queue); a
write to the watched tag (API `PUT /api/tags/{id}`, or `Runtime::set_tag`) that takes it false to true
runs one scan once the writer has its answer. Manual scans (Run once, `POST /api/scan`) always work.
The old `Runtime::set_continuous` is gone (use the trigger). The Heartbeat system tag now flips about
once a second on its own timer (`TagStore::beat`), not with each scan, as DESIGN says. The studio's
Project pane has the Trigger setting. Not done: hardware input triggers (come with the drivers),
trigger-to-result latency, counting missed edge triggers.

### Runtime program (#12, started)

`crates/visioncraft-runtime`: the binary `visioncraft-runtime [runtime.toml]`. Settings (`Settings`,
TOML, unknown keys are errors): `data_dir`, `listen` (default `0.0.0.0:8443`), `names` (certificate
names), `boot_state`, `manual_scans_while_deactivated`, `gpu` (`fastest`/`software`/`off`),
`[cameras.<name>]` with `driver`, `version` and `[cameras.<name>.config]` (values written as
`{ Text = "..." }`). It registers every built-in tool and the file-camera driver, opens the
runtime, makes or loads the certificate under `<data_dir>/tls`, prints the fingerprint and serves
until Ctrl-C (graceful stop, 10 s). Tried by hand: starts, answers 401 on `/api/status`, serves the
operator page. Stops on Ctrl-C and on SIGTERM (what systemd sends), tested with the real binary.
`packaging/visioncraft-runtime.service` (user `visioncraft`, `/var/lib/visioncraft`, hardened:
`systemd-analyze security` says 4.2 OK; install steps in its header) and `packaging/runtime.toml`
(sample, checked by a test). Not done: a package (deb, rpm, AUR), log output (only stdout and
stderr, which journald collects), the rest of the drivers.

### Studio (#15, started)

`crates/studio` (library `studio`, program `visioncraft-studio`; `rust-version` 1.92 because egui-snarl 0.13
needs it; the rest of the workspace stays at 1.87). It is on egui and eframe **0.37**, not 0.38: the
node editor `egui-snarl` 0.13 only supports 0.37. Both use wgpu 30, the same as `vision-gpu`.
Move to 0.38 when snarl does.
`Studio::show(ui)` draws one frame (so tests draw it headless): a menu bar and an `egui_tiles` tree of
panes (Tools, Project, Image, Nodes, Properties, Log, Tags), Blender-style splitting and docking by the
tile tree, a blue dark and a blue light theme (`Palette`), the tool list from `visiontools`. The
panes other than Tools are placeholders. `crates/studio/tests/shell.rs` renders the window with
`egui_kittest` and compares it with `tests/snapshots/*.png`; run with `UPDATE_SNAPSHOTS=1` to rewrite
them and look at the pictures. egui 0.38 API notes: `eframe::App::ui(&mut self, ui, frame)`,
`egui::Panel::top(..).show(ui, ..)`, `CentralPanel::default().show(ui, ..)`, `Id::unique`.
`deny.toml` now allows OFL-1.1 and Ubuntu-font-1.0 (egui's fonts); credit them in the studio's About.
The Nodes pane is the node editor (`graph_editor.rs`, `egui-snarl`): nodes and wires drawn from the
job (`Project`, `project.rs`: `add_tool`, `connect` with a type check, `disconnect`, `remove_node`,
`example`), pin colors by type, right-click on the canvas to add a tool by category, right-click a
node to delete it, drag from a pin to wire, and a new wire replaces the old one. The job is the truth:
every change goes through `Project` first. Tested in `tests/project.rs`.
The Properties pane (`properties.rs`) is built only from the descriptor: sliders for numbers and
integers, check boxes, text boxes and drop-down lists, each labelled for accessibility; an edit
writes a literal binding into the node. It follows a click on a node's title (egui-snarl 0.13 only
selects on shift-click or a rectangle). Points, lines, circles, regions and device settings still
show as text until the on-image editors and settings panels exist.
**Run from the studio** (`local_run.rs`, `viewer.rs`): the toolbar button "Run once" starts a runtime
inside the studio (`<data dir>/visioncraft-studio/local-runtime`), compiles the GPU kernels
(`KernelBundle::compile`, the studio has the `compile` feature), builds a package from the project
(job plus kernel bundle), activates it and runs a scan; the Image pane shows the last image with the
overlays (`role_color` maps roles to colors), the Log pane and the toolbar show what the scan
reported. The local camera `cam` reads pictures from a folder (`Studio::with_camera_folder`; the
example program's Acquire node uses it). Later the local runtime becomes a child process fed over
the same API as a remote one. `tests/run.rs` runs it headless on a real photograph with the software
GPU and snapshots the window.
**Image viewer**: wheel zooms around the cursor (0.2x to 64x of the fitted size, nearest-pixel when
magnified), dragging pans, a double click fits the picture; a readout shows the pixel under the
cursor. **Run continuously** (toolbar toggle): about 30 scans a second, the program is packaged only
when it changed (`LocalRun` compares the job), so editing a parameter takes effect on the next scan;
only failures go to the log, the toolbar shows the last scan.
**On-image editing** (`geometry.rs`): the geometry parameters (point, line, circle, region: rectangle,
ellipse, ring, polygon) of the selected node are drawn over the image with square handles; dragging a
handle changes the parameter (`move_handle`: sizes never drop below one pixel, a ring keeps
inner < outer, the rectangle and ellipse width handle also turns the shape). The Properties pane has
the same numbers as drag values (and a shape switch for regions), so exact values can be typed.
Not done: creating a polygon, adding and deleting polygon corners, snapping, editing when the selected
node's region is wired from another node, undo.
**Tool list** (Tools pane): a search box (matches name and category) and a click on a tool adds a node
to the program, drawn right of the others and selected, so its parameters show at once.
**Node name and enabled** are edited at the top of the Properties pane (a disabled node does not run and
holds its last outputs; a node whose enabled setting is wired or tag-bound shows a note instead).
**Breakpoints and stepping** (`runtime::Debugger`): `Runtime::set_breakpoints`, `paused_at`, `resume(step)`,
`step_next`. A manual scan stops before a top-level node that has a breakpoint, or before each node
while stepping, and waits; only a deactivated runtime stops (an activated one never waits for a
person); a step ends with its scan. Studio: the Properties pane has "Breakpoint before this node"
(red ring in the node header), the toolbar has Step (run once, stop before each node), and while a
scan is stopped shows "Stopped before X" with Continue and Step on; a yellow arrow marks the node.
A run that can stop is made on its own thread so the window stays alive. Not done: breakpoints inside
folders and function blocks, inspecting the inputs and outputs of the stopped node, debugging a
deployed runtime over the API (needs its own permission), conditional breakpoints.
**Node status and timings** (`timings.rs`): a scan report now lists every node (`ScanReport.nodes`:
path, name, status ok/failed/skipped/disabled with the message, tool time, whether the result came
from the cache); the API's scan answer carries the same (`nodes`) and `runtime-client` reads it. The
studio shows a dot in the status color in each node header (hover for the time or the failure), the
failure message at the top of the Properties pane, and a Timings tab: scan average, maximum and scans
per second over the last 100 scans, and per node the last, average and largest time (a cached node
does not count as a run). Not done: stepping and breakpoints, time studies saved to a file,
percentiles and jitter, trigger-to-result latency, per-node timings from a remote runtime.
**Workspaces** (`workspace.rs`): View, Save layout as workspace... saves the pane layout under a name in
`~/.config/visioncraft-studio/workspaces/<name>.json` (names are plain: letters, digits, space, - and
_); View, Workspaces lists them; the layout of the last session is saved on exit and restored at start
(`Studio::with_workspaces_dir`). **Themes**: `Palette::from_omarchy` reads an Omarchy `colors.toml`
(mode, accent, background as the pane color, dark_background or darker_background behind the panes,
foreground, dark_foreground as quiet text); View, Follow the Omarchy theme reads
`~/.config/omarchy/current/theme/colors.toml` and re-reads it whenever the file changes. The choice
is not remembered between sessions yet. Not done: picking a stock theme by name, deleting workspaces
in the UI, contrast checks on a followed theme, light/dark switching of icons.
**Undo and redo** (`history.rs`): each edit to the program is a step (a copy of the job, 200 kept);
a change is noticed by comparing the job with the last one seen once a frame, and a change made while
the pointer is down waits for the release, so one slider or handle drag is one step. Edit menu (Undo,
Redo), Ctrl+Z, Ctrl+Shift+Z and Ctrl+Y (not while a text field has the keyboard), Ctrl+S saves. The
window title shows `*` before the program name while there is something unsaved (never saved, or
different from what is on disk). Undo redraws the node editor and keeps the node positions. Not done:
undoing node moves, undo of tag edits typed in a field as one step per word, a warning when closing
with unsaved changes.
**Project files** (`files.rs`): a project is a folder with `job.json` (program and tags, deterministic
JSON) and `job.layout.json` (node positions, apart from the program); writes go to a temporary file
that then replaces the old one. File menu: New project, Open project..., Save, Save as... The open and
save windows take a typed folder path (no native file dialog yet, so nothing outside VisionCraft is
touched). The Project pane shows and edits the program name, the folder, the node and tag counts.
Not done: several programs per project, function blocks and types folders, recent projects, dirty
marker and a warning when closing with unsaved changes, a native folder picker.
**Review before a deploy** (`review.rs`): the Runtimes pane lists what will not work on the signed-in
runtime (studio and runtime versions differ, the runtime reports a fault, the program grabs from a
camera the runtime lacks or one that does not work, a protocol mapping does not fit) and the deploy
waits for "Deploy despite these warnings". A role that may not see the devices gets only the
version and fault checks. Not done: checks against the tag mappings of a runtime other than
the active program, an OverrideWarnings permission check on the runtime, GPU memory estimates.
**Tag table** (`tags.rs`, the Tags tab): add and delete tags, rename, type (bool, the eight integers,
REAL, LREAL, STRING, point, line, circle), retentive flag, comment, and the value the last local run
left in the tag. The Properties pane has "Write outputs to tags": per output of the selected node, a
combo with the tags of the same type (`Project::set_write` refuses other types, `remove_tag` clears the
writes that pointed at the tag). The example program writes the blob count to "Blob count".
Not done: folders, arrays, user types, initial values, live values from a remote runtime, writing a
tag from the table, import and export.
**Runtimes pane** (`runtimes.rs`, tab beside Log and Tags): known runtimes saved in
`~/.config/visioncraft-studio/runtimes.json` (name, `host:port`, pinned fingerprint; passwords are
never saved). Add a runtime, "Fetch fingerprint", compare it with the one the runtime printed, "Trust
this fingerprint", then sign in (or "Create the first account" on a runtime that has none), then
Deploy program (package = job + kernel bundle built by the studio, `deploy.rs`; a checkbox is needed
when the runtime is activated), Activate/Deactivate, Scan now, Refresh. Calls run on threads so the
window never waits. The client is `crates/runtime-client` (blocking `reqwest` on rustls with a
verifier that accepts exactly the pinned certificate; `fetch_fingerprint` for the first contact).
`tests/runtimes.rs` drives the pane through the UI against a real HTTPS service. Scan now on a runtime brings the
image and its overlay (`last_image`, `last_overlay`), the tag values (`tag_list`) and the node
status and timings back into the Image pane, the tag table, the node dots and the Timings tab,
the same as a local run. Not done: a live view of a running runtime (polling), log from the runtime,
rollback, accounts and roles screens, remembering the user name, a start-up check of the status.
Camera folder: typed in the Project pane ("Picture folder"); changing it restarts the local runtime on the next run. Not saved between sessions yet.
Not done: continuous runs, step and breakpoints, node
previews, zoom and pan of the image, the convert-node popup for lossy wires, undo, selection by plain click on a node's body, node renaming, positions saved to
`NodeLayout`, the searchable palette, wire dragging filtering the palette; everything else (project folder, properties
from descriptors, image viewer with overlays and on-image editing, tag table, runtimes pane, deploy
dialog, workspaces saved per user, Omarchy `colors.toml` themes, the `--screenshot` option).

- CI flake: from 2026-12-07 the `check` job sometimes died with SIGSEGV in a `vision-gpu` test (the
  lavapipe on the runner, several tests opening software devices at once; it passed and failed on
  the same code, and never failed locally). The job now runs tests one at a time
  (`RUST_TEST_THREADS=1`). If it still crashes, share one software device per test binary.

## Next steps, in order

When a spike or feature ends, write the result in `docs/spikes/` or DESIGN.md, push, and
close the issue.

0. GPU-first foundation (#33): `vision-gpu` with wgpu, device images in `tool-api`, the GPU
   image budget, then the pattern matches on the GPU. Use `rayon` for the CPU fallback.
1. Finish the Tier 1 tools (#10): the list above, starting with those that need no camera.
2. The rest of the drivers (#13): V4L2 first (no special hardware: any webcam), then the
   GigE Vision and USB3 Vision drivers on the user's cameras, then Modbus TCP and OPC UA.
3. The runtime (#12, #14): the service (HTTPS, accounts, deploy protocol, states), the
   operator page. Web stack is decided: `axum` on `tokio` with `rustls`; the scan loop runs
   on its own thread (DESIGN.md, Runtime).

## Log

(Getting started: `docs/GETTING-STARTED.md`; the example project is `examples/count-blobs`, rewritten from `Project::example` with `UPDATE_EXAMPLES=1 cargo test -p studio --test examples`.)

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
- 2026-12-07: #6 done. Images with u8, u16 and f32 samples and Bayer layouts, IEC integer
  types, REAL and LREAL, geometry parameters, default sheet cells, descriptor validation
  and a panic catch in `execute`. Closed.
- 2026-12-07: #7 done. `visioncore` with typed ids, graph model, deterministic JSON,
  `validate` and the layout sidecar.
- 2026-12-07: #8 done. Executor with scans, events, cache, failure handling, enable modes,
  function blocks and folders.
- 2026-12-07: #9 done. Data types, tag table, System tags, tag store with end-of-scan
  publishing, retentive carry-over, tag validation, records in `tool-api`.
- 2026-12-07: #10 started. `vision-ops`, `FnTool`, 12 tools with unit tests, the
  `visiontools` registry crate.
- 2026-12-07: #32 started. The user made the signing keys; public keys embedded. `updater` crate,
  `scripts/sign-release.sh` and the release workflow added.
- 2026-12-07: user decisions: nodes write tags themselves (`writes` map), `driver-api` is
  Apache-2.0, the runtime uses `axum` on `tokio` with `rustls`. Edge-based pattern match added.
- 2026-12-07: pattern match (correlation) gained angle and scale ranges (user: a pattern match
  without them is useless). `match_zncc_pose`, faster kernel, hill-climbing refinement.
