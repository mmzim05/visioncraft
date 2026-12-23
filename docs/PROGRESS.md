# Progress and handoff

This file is the handoff log for agents. Read it after `CLAUDE.md`,
[DESIGN.md](DESIGN.md) and [PLAN.md](PLAN.md). Update it at the end of every work
session, in the same commit as the work, so the next agent can pick up from here.
Details and discussion live in the GitHub issues. This file says where things stand.

Last updated: 2026-12-23 (layouts keep the pane state and overlay levels #15, #16; training results window, split settings, labelled boxes and annotator zoom #23; agent connection on Windows #24). The newest entries are at the end of the Log.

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
`cargo-nextest`, `vulkan-swrast`, `sway`, `grim`, `wtype`, `wayvnc`, `novnc`.

Live UI checks (2026-12-11, the user allowed it): a headless `sway` already runs as
`WAYLAND_DISPLAY=wayland-1` with `XDG_RUNTIME_DIR=/run/user/1000`. Start the studio with
`target/debug/visioncraft-studio &`, then `grim out.png` for a screenshot and `wtype` for keys.
The sway seat has no pointer, so `swaymsg ... cursor` does nothing. Clicks go through noVNC
(`http://100.64.0.1:6080/vnc.html?autoconnect=true&resize=scale`, 1920x1080) in the Playwright
browser: `page.mouse.move(x, y)`, `down()`, `up()`. Another studio window may already be open on
that desktop (not yours: do not kill it). Automated UI tests still go through `egui_kittest`
and the studio's `--screenshot` option (see Testing in DESIGN.md).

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

GitHub issues carry the status: open, the label `in progress` while someone works on it, closed
when done. Each vision tool has its own issue (#36 to #80, listed at the end of
[TOOLS.md](TOOLS.md)); #10 is the umbrella. Updated 2026-12-10.

| Issue | Area | State |
| --- | --- | --- |
| #1 to #9 | Foundations, spikes, `tool-api`, `visioncore`, executor, tags | Done and closed. |
| #10 | `vision-toolkit` and Tier 1 tools | Open: every tool is in Testing, see its own issue. |
| #11 | Package store | Done in code (store, delta upload, activation, history, log, bundles, retained manifests). Open items: rename tracking, a deploy refusal for a tool version the runtime lacks. (Tool libraries per OS and CPU were dropped: tools are built in.) |
| #12 | Runtime service | Mostly done: states, API, accounts, HTTPS, crash reports, triggers, systemd unit. Open: WebSocket, supervisor, packages, log output. |
| #13 | Drivers | File camera, Modbus TCP, OPC UA server and GigE (simulated camera) done. Open, last: V4L2, real GigE and USB3 cameras, a real PLC. |
| #14 | Operator page | Written and syntax-checked. Not yet looked at in a browser. |
| #15 to #19 | Studio | Shell, node editor, tag table, data types, Runtimes and Devices panes, local runtime, stepping, folders, function blocks, spreadsheet done. Open: see each issue. |
| #20 | Script nodes | Done. Follow-ups in their own issue. |
| #30 | Licensing | `tool-api` and `driver-api` are Apache-2.0. Open: license section 7 text. |
| #32 | Updates | Started: `crates/updater`, signing script, release workflow. Studio window and runtime endpoint open. |
| #34, #35 | RSA advisory (fixed in rsa 0.10, waiting for async-opcua 0.20), edge contrast limit (own picture limit added, automatic limit open) | Open, tracked. |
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

- Runs nodes in levels of wires (wire loops leave the nodes skipped); the nodes of a level run in
  parallel on rayon threads (2026-12-10, #86). `with_threads(n)` sets the count, `ScanOptions::serial`
  runs one at a time for breakpoints and steps.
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

- `crates/vision-toolkit`: shared image primitives (conversion of any image to 8-bit mono or
  RGB, to 0..1 floats, region masks). `image` and `imageproc` are used only here and in
  tool crates that need an algorithm from them.
- One crate per tool in `tools/<name>`, each exporting `tool()` and an `ID`, built with
  `tool_api::FnTool`. They depend only on `tool-api` and `vision-toolkit`. Tools are built in for good
  (decided 2026-12-10): no tool plugins, no `abi_stable` (spike #2 is kept as a record).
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
  match without rotation and scale is "virtually useless"). `vision-toolkit::match_zncc_pose`
  (`correlate.rs`): the template is rendered at each pose with a weight mask (pixels of the
  turned box outside the template do not count), every pose is scored on a shrunken copy
  (template at least 8 pixels on its short side, at most 4 levels), the best places are
  hill-climbed down the pyramid and tuned at full size, then a parabola gives the sub-pixel
  position. `match_zncc` (shift only) is still there. Kernel: 8-lane f32 rows for SIMD, and a
  window that is flat is skipped. Measured once, release build, one thread, 1280 x 960
  noisy image, 40 x 50 template: shift only 16 ms, +-15 deg 60 ms, +-180 deg 0.43 s,
  +-180 deg with scale 0.8 to 1.2 1.8 s. Not parallel yet: rayon over poses is the next step
  if it is too slow on real images.
- Pattern match (edge-based, the PatMax RedLine counterpart): `vision-toolkit::match_shape` (`shape.rs`) and `tools/pattern-match-edge`.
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
  mean and scores random bright noise above 0.75, so `vision-toolkit::match_zncc` implements the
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
- Not done: a deploy refusal for a tool version the runtime lacks, rename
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
- Studio (2026-12-10, `studio/src/update.rs`): `curl` asks `releases/latest` (nothing else is sent);
  the answer and the user's choices (automatic on/off, skipped version, time of the last check) are
  kept in `<studio dir>/update.json`, so a known update shows at once and offline. A release build
  checks at start and once a day (`with_updates(.., automatic, ..)`, off in debug builds, a failed
  check stays silent and retries after an hour); Help > "Check for updates..." always asks and says
  the result. An "Update X" button in the toolbar opens the card: version, release notes, the
  release page, "Skip this version", the automatic checkbox, "Check now"; a launcher named in
  `VISIONCRAFT_MANAGED_BY` gets "update it there" instead of the link. Tests with fake fetchers:
  `tests/update.rs` (they found that the default of the automatic setting was off).
- Not done: the studio does not replace itself (download, verify with `updater`, start the new build
  and check its version, then replace: needs release assets, and today a release only has the
  source archive), the runtime update endpoint (#12), pushing a runtime build from the studio,
  AppImage and zsync, and `installed.json` for launchers.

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

- Pose search (`vision-toolkit/src/pose.rs`): both pattern matches share one coarse-to-fine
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
  templates rendered on the CPU with `vision_toolkit::posed_template`. The tool
  (`vision.pattern-match`) is `FnTool::with_accelerator`: it uses the GPU from the environment,
  uses an image already on the GPU in place, crops there with `Gpu::crop`, and falls back to the
  CPU if the GPU path fails. GPU and CPU agree (tests on lavapipe). Measured on this machine's
  RTX 4080 SUPER, release, 1280 x 960 image, 40 x 50 part, warm: +-180 deg 8 ms, with scale 0.8
  to 1.2 16 ms (CPU, 24 threads: 47 ms and 191 ms; CPU, one thread: 432 ms and 1.8 s). The
  first call also compiles the kernels (44 ms): a runtime should warm them up at start.
  wgpu validation errors are kept and returned as `GpuError` on the next read-back.

- Pattern match (edge-based) on the GPU: `vision_gpu::match_shape` (`vision-gpu/src/shape.rs`):
  gradient kernel over the GPU pyramid, `shape_scan` and `shape_score` kernels, models built on
  the CPU with `vision_toolkit::shape_models` and `place_model`. The tool uses it the same way as the
  correlation tool. Same answers as the CPU (tests on lavapipe). RTX 4080 SUPER, release,
  1280 x 960, warm: +-180 deg 12 ms (CPU 24 threads 255 ms), with scale 0.8 to 1.2 64 ms (CPU
  1.95 s). Both pattern matches are done on the GPU; the other tools are not.

- GPU image filters (`vision-gpu/src/filters.rs`): `to_gray` (8-bit sources only; others run on the
  CPU), `threshold`, `histogram` (atomics) with `vision_toolkit::otsu_from_histogram`, `gaussian_blur`,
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
  builds `vision-toolkit`, `vision-gpu` and the dependencies optimised in debug builds, because these
  tests were 63 s without it and are 10 s with it.

- Edge tools on the GPU: `vision_toolkit::Profiler` (a trait: brightness along scan lines and across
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

Since 2026-12-10 the studio is two crates. `crates/studio-core` holds what needs no window and no GPU:
`Project` (the editing model, split by concern in `project/`: scripts, folders, blocks, data types,
wiring, tags), `files` (save and open), `sheet` (cell placing), `history`, `review`, `geometry` and
`tool_list`. It gets its tools from the caller (`Project::new(registry)`, `Project::open(folder,
registry)`), so it links no tool and no `vision-gpu`; `cargo tree -p studio-core` shows no wgpu. It has
its own tests (`tests/files.rs`, `tests/examples.rs`) and never imports egui; node positions cross its
interface as `visioncore::NodePosition`. `crates/studio` is the window on top of it, with the plumbing
that needs the runtime and the GPU (`local_run`, `deploy`) and `builtin_tools()`. It re-exports
`Project`, `EditError` and `FileError`. New window-free code goes in `studio-core`.
`Studio` holds nine fields in groups (`session.rs`: the local runtime and runs, `theme::Appearance`,
`chrome.rs`: dialogs and closing), and its methods sit in `project_ops.rs`, `runs.rs`, `theming.rs` and
`dialogs.rs`, with `show` in `lib.rs`.

`crates/studio` (library `studio`, program `visioncraft-studio`; `rust-version` 1.92 because egui-snarl 0.13
needs it; the rest of the workspace stays at 1.87). It is on egui and eframe **0.37**, not 0.38: the
node editor `egui-snarl` 0.13 only supports 0.37. Both use wgpu 30, the same as `vision-gpu`.
Move to 0.38 when snarl does.
`Studio::show(ui)` draws one frame (so tests draw it headless): a menu bar and an `egui_tiles` tree of
panes (Tools, Project, Image, Nodes, Properties, Log, Tags), Blender-style splitting and docking by the
tile tree, a blue dark and a blue light theme (`Palette`), the tool list from `visiontools`. The
panes other than Tools are placeholders. `crates/studio/tests/shell.rs` renders the window with
`egui_kittest` and compares it with `tests/snapshots/*.png` (only the two whole-window pictures, dark and light, are
kept since 2026-12-10, #91: every other studio test checks the accessibility tree and the state); run with
`UPDATE_SNAPSHOTS=1` to rewrite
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
2. **Updates (#32):** the studio's check and card are done; left: the studio replacing itself,
   release assets (AppImage, zsync), the runtime update endpoint. The user must back up
   `~/vc-keys/*.key` offline.
3. **Remaining runtime items (#12, #14):** WebSocket for live images and tags, supervisor process for
   aborts, packages (deb, rpm, AUR), log output, operator page checked in a browser (never tried: the
   self-signed certificate blocks the automation browser).
4. **Script node follow-ups** (#20): static state, worker processes (`monty-pool`), per-node limits.
5. **Spreadsheet follow-ups** (#19): mouse drag of cells, typed cell references, folders and function
   blocks in the sheet, copy and paste.
6. **Studio polish (#15, #16):** polygon creation, a live view of a running runtime, a native file
   picker for the function block files. Done (2026-12-10): the tool list shows collapsing category
   groups and a search matches every word against name, category and keywords (`tool_list.rs`).
7. **Tools (#10):** golden-image tests for the tools that return numbers, packed pixel formats, native
   16-bit paths on the GPU (done for most tools), Tier 2 tools, the edge-based match contrast limit (#35).
8. **Later features:** logging node (#21; file logging done on 2026-12-10, syslog, the extra-folder whitelist and a folder cap left), datasets (#22), AI nodes (#23), MCP server (#24), help and
   example programs (#26), HMI editor (#27), 3D (#28, #29).
9. **Housekeeping (#25, #30):** CLA, trademark, license section 7, Re-check the RSA advisory now and then (#34).
10. **Hardware, last:** the GigE and USB3 cameras (`vision.gige-vision` against the real camera, then
    USB3 Vision with `viva-u3v` or `cameleon`), V4L2 for webcams, OPC UA with a real PLC or UaExpert.
11. **Maintainability audit (2026-12-10):** #92 drivers built into one list like the tools, #93 errors
    keep the real error (started), #94 a GPU is required and the CPU tools become the test
    reference. #95 removes repeated code (menus and `serve` done on 2026-12-10, the rest open).
    Not yet opened as issues: find the lavapipe crash behind `RUST_TEST_THREADS=1`, shorten this file.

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
- 2026-12-07: #10 started. `vision-toolkit`, `FnTool`, 12 tools with unit tests, the
  `visiontools` registry crate.
- 2026-12-07: #32 started. The user made the signing keys; public keys embedded. `updater` crate,
  `scripts/sign-release.sh` and the release workflow added.
- 2026-12-07: user decisions: nodes write tags themselves (`writes` map), `driver-api` is
  Apache-2.0, the runtime uses `axum` on `tokio` with `rustls`. Edge-based pattern match added.
- 2026-12-07: pattern match (correlation) gained angle and scale ranges (user: a pattern match
  without them is useless). `match_zncc_pose`, faster kernel, hill-climbing refinement.
- 2026-12-10: errors (#93): `RuntimeError`, `StartError`, `DriverError`, `PackageError`,
  `AccountError` and the studio's new `DeployError` and `LocalRunError` keep the real error
  (`#[from]`) instead of its text. Left as text on purpose: errors that are only a message for
  the user (node status, region checks, script messages) and foreign errors that are not `Clone`
  or `Eq` (OPC UA, minisign). User decision: a GPU is required, CPU tools stay as the test
  reference (DESIGN.md, #94).
- 2026-12-10: `vision-ops` renamed `vision-toolkit` (#97): one crate, not split, so tools stay portable. Older log lines use the new name.
- 2026-12-10 night (the user was away; decisions to dispute are comments on #112): node editor
  outlines and a click anywhere on a node selects it (#98); wheel zoom and middle-button pan through
  a vendored, patched egui-snarl in `third_party/` (#99, `PATCHES.md`); controls table and the
  Edit > Settings and Preferences pages (#102, #107); Omarchy themes are copied once, not followed
  (#100); test pictures are set on the Acquire node (#101), with a film strip pane (#104); the image
  pane shows the selected node's image, with a pin (#103); every pane keeps a tab bar and View >
  Panes switches them (#105, #106); node editor backgrounds and snapping (#108); the tag table is a
  spreadsheet-like table (#110); "New tag of this type" on outputs (#111); a wire let go on the
  canvas offers the tools that fit it (#16); `parking_lot` replaces the poisoned-lock recovery; a GPU
  is required and the CPU code of the pixel tools is test-only (#94); drivers have one entry
  (`visiondrivers`, `scripts/new-driver.sh`, #92); #95 clones removed (ParamSpec constructors, edge
  tools, pattern match tools, GPU pose scan and score, `testserver`). Not started: wire anchors
  (#109, needs a design decision), the spreadsheet editor (#82, last by the user's order).
- 2026-12-11: each node that made an image shows a small picture of it under the node (#113, local
  runs only; `previews.rs` reads each picture back once per scan, at most five times a second while
  the program runs on its own); Edit > Preferences hides them. The user answered the questions of
  #112: wire anchors are waypoints on the wire (#109, still to build), egui-snarl stays vendored,
  Settings and Preferences stay two windows, the film strip shows the test pictures, and the image
  pane pans with the left button by default (the node editor keeps the middle button).
- 2026-12-11: the theme moved from Settings to Preferences (a theme is a preference); Settings now
  shows the folders the studio uses. The film strip pane stays on the camera of the Acquire node
  selected last, so the test picture can be changed while another node's parameters are open.
- 2026-12-11: live editing (see DESIGN.md, Execution model): `visioncore::Memory` carries the
  per-node results to the executor of the next version of the program; scan scopes `Edited` and
  `UpTo`; the studio runs again after a change, once the program has run. Preferences > Editing
  picks "when the edit ends" (default) or "while editing". A film strip pick runs at once.
- 2026-12-11: wire anchors (#109) are bends on a wire: patched into the vendored egui-snarl,
  saved in `job.wires.json` (`visioncore::WireBends`). All 24 Omarchy palettes ship in the studio.
- 2026-12-11: the CPU matchers of `vision-toolkit` (`match_zncc`, `match_zncc_pose`, `match_shape` and the code only they use) are behind the feature `reference`, turned on only by the dev-dependencies of `vision-gpu` and the two pattern-match tools, so the studio and the runtime no longer compile them (#94).
- 2026-12-11: spreadsheet (#82): cells drag to other cells, `=B3` references in parameters (a
  field before each parameter in the Properties pane), copy and paste of function cells, and a
  sheet for each folder or function block (double click its cell; the sheet follows the project's
  open graph). Core in `studio-core/src/sheet.rs`, view in `studio/src/sheet.rs`. A copy of a
  folder is refused (its inner nodes would share ids).
- 2026-12-10: `ParamSpec` has constructors (`number`, `integer`, `choice`, `flag`, `text`, `point`, `region`,
  `settings`); the per-tool copies and about 60 literals are gone (#95). Open in #95: lock recovery,
  edge tools, pattern-match, `try_scan`/`try_score`, test fixtures, CI checkout action.
- 2026-12-10: `runtime::serve` is a `ScanLoop` with one method per job (#96). The studio menus are
  data (`crates/studio/src/menu.rs`): an `Item` list, one `show_items` that draws any list, one
  `run_command` match, and one shortcut table that feeds both the key handler and the labels. The
  add-tool menus of the graph editor and the sheet use the same `tool_items` list. `Studio::show`
  went from about 260 to 39 lines. Menu items now show their shortcut, so tests find "Undo" with
  `get_by_label_contains`. `a_plc_over_modbus...` once failed and did not repeat: it picks its port by
  binding and releasing it, which can race with other test binaries.
- 2026-12-11 (live UI pass, #16): the studio was run and clicked on the sway desktop. Fixed: camera
  settings read as text, not `Map({})`; the Properties pane stacks each parameter under its label (a
  narrow pane cut off the controls); a program that fails its checks is no longer run again every
  frame (`Session::failed_on`, runs again once it changes); the node editor's first view fits the
  nodes with a guessed node size, is not magnified above 1:1, and fits again while the pane changes
  size until the user moves the view (vendored egui-snarl, `PATCHES.md`). Tests that press at pixel
  positions of the default layout moved with it (`tests/common/mod.rs` has the node titles).
  Open: settings of a connected runtime's camera (only the file camera's are edited, see #117).
  Also done: the Acquire node edits the file camera's settings; new nodes avoid overlapping others.
- 2026-12-12 (#16, #117): the user answered the UI questions (recorded in DESIGN.md, Studio). Done:
  polygon removed from `Region` (and the corner editing reverted); the studio starts with an empty
  project (`Studio::with_example()` loads the example, tests use it). To do: the Acquire node's
  settings follow the connected runtime with every setting editable; numeric outputs next to a
  node's output ports, the tag's value once a tag is connected.
- 2026-12-12 (#16): a node's outputs show as short text next to its output pins, outside the node;
  an output that writes to a tag shows the tag's value instead ("-" before a run). Snapshot
  `node_outputs` shows it. Several snapshots changed because the example's count writes to a tag.
- 2026-12-12 (#16): the Acquire node's settings editor follows the connected runtime: the schema is
  the settings of the driver the runtime's Devices draft uses for the node's camera, every
  setting editable. With no runtime read it is the file camera's (`DevicesEditor::camera_settings`,
  unit test). Not tested against a live runtime with a second driver: the only camera driver built
  in is the file camera.
- 2026-12-17 (#35): pattern match (edge-based) `scene_contrast` 0 now means automatic: the limit is
  the template's contrast times the ratio of the scene's and the template's edge strength
  (`vision_toolkit::edge_strength`, the gradient 2 % of the pixels reach), halved, at most the
  template's contrast and at least 2 gray levels (`relative_scene_limit`). Computed in the tool on the CPU copy
  of the search area, so the GPU and CPU paths are unchanged. Decision taken without the user
  (the issue gave two ideas, this is the second): see the comment on #35. `studio --test run`
  has two snapshot failures (`film_strip`, `node_outputs`) on this machine that predate this change;
  `cargo-nextest` and `cargo-deny` are not installed here, so `cargo test --workspace` was used.
- 2026-12-17 (#68): Tier 2 tool `vision.color-threshold` (`tools/color-threshold`): hue (degrees,
  `Hue from` above `Hue to` wraps through red), saturation and value (0 to 255) ranges, optional
  invert, output a binary image. GPU kernel `color_threshold` (`Gpu::color_threshold`, `ColorRanges`),
  CPU reference in the tool's tests, shared `vision_toolkit::rgb_to_hsv`. A mono image is an error
  (decided without the user: hue needs color). `testkit::real_rgb` loads a photo in color. Real
  test on `coins.jpg`; golden test. Not tried by hand in the studio yet.
- 2026-12-17 (#69): Tier 2 tool `vision.color-match` (`tools/color-match`): average color of a
  region against a reference color (three parameters, or the average of an optional `reference`
  image), distance as CIE76 delta E (`vision_toolkit::delta_e`, `rgb_to_lab`, checked against
  published Lab values), `match` within `tolerance`, mean red/green/blue, count. CPU only for now
  (decided without the user: it is a reduction, like region statistics). A gray image is a gray color.
- 2026-12-17 (#67): Tier 2 tool `vision.polar-unwrap` (`tools/polar-unwrap`): inputs image and a
  `center` point; parameters inner/outer radius, start angle, strip width and height (0 = from the
  radii). Columns go clockwise on screen from the start angle (0 = right of the center), rows from
  the outer radius (top) to the inner radius. Bilinear, border repeated, 8-bit RGB or mono. GPU
  kernel `polar_unwrap` (`Gpu::polar_unwrap`), CPU reference in tests (the GPU may differ by one gray
  level because of its sine and cosine). All conventions chosen without the user. The center is a
  point input, not a circle: wire `find-circle`'s center to it.
- 2026-12-17 (#81): static state for script nodes. `ScriptNode::keeps_state` (saved only when
  true); the script sees `state` (a dict, empty at first) and ends with a `'state'` entry. State is
  plain data held as `serde_json::Value` in the executor's per-node state (`NodeState::script_state`,
  tied to the script text, kept across reloads with `Memory`, lost on restart), at most 64 KiB, and
  such a node is never skipped by the result cache. `ScriptEngine::run_with_state` (default: error)
  with the Monty implementation in `crates/scripting` (`state.rs`). Studio: checkbox "Keeps state
  between scans" and `Project::set_script_keeps_state`. The interface (a `state` variable and
  entry) was chosen without the user. Not done in #81: tag access from scripts, a memory limit
  (needs `monty-alloc` installed as the global allocator of every binary: a decision), worker processes.
- 2026-12-17 (#21): the Log node has a syslog destination (`destination`, `syslog_server`,
  `severity`; `Environment::log_syslog`, `devices::Syslog`: UDP, RFC 5424, facility local0, app
  `visioncraft`, text cut to 1024 bytes, the server resolved once per name) and the log folder has
  a cap (`log_folder_max_mb`, default 100: oldest rotated files go first, the node fails when none is
  left; `LogRoot::with_folder_cap`). Both decided without the user. Open in #21: the whitelist of
  extra folders (needs a way to name them and a role to set them: a question).
- 2026-12-17 (#79, #80, #31): the overlay port type. `tool_api::DrawnItem` (shape, RGB color,
  opacity, width), `Value::Overlay`, `PortType::Overlay`, `Values::overlay`/`opt_overlay`; script pins
  cannot have it. `tools/draw` (`vision.draw`): optional inputs overlay, point, line, circle, region,
  text and `at`; params color (#rrggbb), opacity, width, text_height; output the longer overlay
  and Info side-output items so the viewer shows them. `tools/render-overlay` (`vision.render-overlay`):
  CPU rasterizer (anti-aliased distance coverage, `font8x8` for text, MIT) producing 8-bit RGB. Not
  done: an image shape for draw (the issue says "image"), a GPU renderer, the viewer showing a
  wired overlay on its own (draw nodes show their shapes as Info items), studio tests of the two
  nodes by hand. Choices (font, port shape, point as a cross, text anchored top left) made without the user.

- 2026-12-17: the `runtime` integration test binary dies with SIGSEGV in about 3 of 4 runs on this machine, also at commit e2fe126 (before the work above), so it is not new. Single-threaded runs pass. Suspect the software Vulkan driver (libEGL warnings are shown too). Not investigated further. The script test in it also got a 1 s time limit, as the default 50 ms failed once on a busy machine.
- 2026-12-17 (UI check of #79, #80): clicking through noVNC did not work this session (the screen stayed black), so a studio test (`draw_and_render_overlay_burn_a_label_into_the_picture_of_the_camera` in `crates/studio/tests/run.rs`) adds both nodes to the example program, runs it from the Run once button and checks both nodes finish Ok. Not yet seen by eye.
- 2026-12-17 (UI check, by hand): the studio ran on the systemd per-project desktop (`eval "$(gui-env visioncraft)"`, viewer http://100.64.0.1:6080/vnc.html, press Connect; see ~/Dev/github/homelab/docs/gui-dev.md; do not start your own sway/wayvnc/websockify). Found and fixed: a tool clicked in the Tools list was placed at graph (20, 60), which is left of the node view (the view's origin is the window's corner), so the node was invisible. It is now offset by the view's corner (`GraphEditor::view_origin`; test `a_tool_added_from_the_list_lands_inside_the_node_view`). Seen working by hand: Draw and Render overlay appear in the tool list and the canvas menu, show their pins and parameters, and take wires. Found, not fixed: the Draw node has no way to type its `text` (an input pin with no literal editor), so text can only come from a wire. Run on a real picture not seen yet.
- 2026-12-17 (#79): Draw got a `text` parameter, used when no text input is connected (a wire wins), so a label can be typed in the studio. Empty text draws nothing.
- 2026-12-17 (#79, #80 by hand): in the studio on the sample pictures: Acquire -> Render overlay (image) and Draw -> Render overlay (overlay), Draw's text parameter set; Run once finished with 0 nodes failed, Draw showed "1 shape(s)" at its output, Render overlay's picture shows the red label at the top left of the image. Both nodes tried by hand. Seen: new nodes from the list sit side by side with no gap, so the wires between them are hard to hit (nodes are 150 apart but Draw is 100 wide with the pin labels).
- 2026-12-17 (#68 by hand): Color threshold tried in the studio on the sample pictures: Acquire -> Color threshold; the first run gave a black picture with the default green range, and editing "Hue to" to 200 re-ran the node and showed the first white pixels (the coins are low in saturation). Not tried by hand: Polar unwrap (#67) and Color match (#69), whose `center` Point and `reference` Image inputs have no way to be typed in the studio (inputs can only be wired; a source such as Find circle is needed). Also seen: Delete did not remove a selected node, and a disabled node still fails the run when its inputs are unconnected (not checked whether this is intended).

- 2026-12-17 (#119): the Keybinds window (Edit > Keybinds, Ctrl+K) replaces the Controls section of Preferences. 29 controls in six groups, each with Change and Reset, a search box and "Reset all keybinds". New keys: Ctrl+N, Ctrl+O, Ctrl+Shift+S, Ctrl+Q, Ctrl+, (Preferences), Ctrl+K, F1 (About), F5 (run once), F6 (run continuously on or off), F10 (step), F11 (full screen); over the node editor Ctrl+A, Esc, Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+D, Delete and Backspace, Ctrl+G (group), Ctrl+E (switch on or off). Tried by hand in the studio on the visioncraft desktop: Ctrl+K, Ctrl+N, Ctrl+A, Ctrl+C, Ctrl+V, Ctrl+E and Delete work. Found and fixed by hand: after New project or Open project the node view kept its old pan, so the nodes were out of sight (`GraphEditor::reset_view`). `egui-snarl` got `SnarlWidget::set_selected_nodes` (PATCHES.md). Not done: shortcuts for the pane toggles, Zoom to fit (egui-snarl has no call for it), Find/add tool, Rename (F2), Import block. Menu lookups in tests use `get_by_label_contains` now, because a menu item carries its shortcut in its label. Ctrl+C, X and V cannot be given to another control (the window turns them into events).

- 2026-12-17 (#120 step 1): `crates/sheet-formula`, the formula engine of the new Excel-like sheet (design in DESIGN.md, "Spreadsheet editor, changed by the user on 2026-12-17"). Parser and printer (round trip), evaluator with ranges, about 60 functions (SUM, AVERAGE, MIN, MAX, MEDIAN, COUNT, COUNTIF, SUMIF, IF, IFERROR, AND, OR, ROUND, MOD, SQRT, trigonometry, HYPOT, text functions), `#CIRCULAR!`, names read from outside the grid, `Expr::shifted` for copy and `Expr::adjusted` for inserted or removed rows and columns. 9 tests. The user said GridCraft is inspiration, not a dependency. Next: step 2, the sheet model (contents, styles, row and column edits) in `visioncore` and `studio-core`.
- 2026-12-17 (#120 step 2): the sheet model. `visioncore::Sheet` has `contents` (number, text, flag, formula), `styles` (bold, italic, underline, alignment, text and fill color, number format), `col_widths` and `row_heights`, all with defaults so old sheet files read. `studio-core/src/sheet_cells.rs`, as `Project` methods like the node operations: `sheet_set_text` (typed text becomes a number, flag, formula or text), `sheet_clear`, `sheet_restyle`, `sheet_edit` (rows or columns put in or removed: contents, formats, function cells, result cells, sizes and every formula follow; removing a function cell's row is refused), `sheet_copy_cells`, `sheet_paste_cells` (formulas shift), `sheet_fill`, `sheet_values` (calculates the sheet: result cells, function cells with one output, and names such as `Blob.count` read the last run), `display` (number formats). 8 tests. Contents live in the sheet sidecar for now and are not in the undo history; step 4 moves what runs into the job. Next: step 3, the editor in the Nodes tab group.
- 2026-12-17 (#120 step 3): the sheet editor, organised like the node editor. `crates/studio/src/sheet_editor.rs` (`SheetEditor`: `show`, `request(SheetAction)`, `hovered`) with `sheet_editor/actions.rs` (`SheetAction`, `of_control`, the clipboard). The Sheet pane is now a tab beside Nodes in the default layout (a saved layout keeps its old place; View > Reset layout moves it). Excel-like: row and column headers that stay in view, a chosen block (click, drag, shift and arrows), typing starts a cell edit (Enter, Tab, Escape, F2, double click), a formula bar, a format toolbar (bold, italic, underline, alignment, number format, text and fill color), insert and delete rows and columns (buttons and header right click), resizing columns and rows by their edge, copy, cut, paste (formulas shift, text from other programs is split at tabs), fill down and right, clear. Fifteen sheet controls in the Keybinds table (a "Sheet" group, place `Sheet`, count only while the pointer is over the sheet). Function cells, result cells, wiring and drag to move are as before, and the bar of their actions moved below the grid so rows do not jump when a cell is chosen. Result cells and function cells are values for formulas (a result cell's text read back as a number). Undo and redo now cover the sheet: the history step is the job plus its sheet, and `sheet_place_missing` runs before the history looks, so a new node and its cell are one step. Snapshots with the node pane were redrawn (it has a tab bar now). Tests: `tests/sheet_editor.rs` (8), the sheet tests use a 2000 wide window. Known: the `run` and `runtime` test binaries still SIGSEGV on some runs, as before this work. Next: step 4, formulas run in the runtime (a formula node), vision functions and picture cells.
- 2026-12-17 (#120 step 4): formulas run in the program. `ScriptNode` has a `language` (`Python` by default and not saved, or `Formula`); `visioncore::formula` has `FormulaEngine`, run by the executor without a script engine, with `to_sheet_value`, `cell_pin` and `name_pin`. `studio_core::sheet_formulas`: `Project::sync_formulas` makes one formula node per formula cell (stable id kept in `Sheet::formula_nodes`, moved with rows and columns, removed with the cell, none for a formula that reads itself), wired to the cells and names it reads; it runs after every typed-cell edit and once a frame in the studio, before the history looks, so a typed formula and its node are one undo step. `sheet_reference` and `sheet_param_wire` know formula cells, so a tool parameter can read `=D1`. The node editor does not draw formula nodes. Typed cells and formats are refused inside a folder or function block (`TOP_ONLY`). Tests: `visioncore/tests/formula.rs` (3), `studio-core/tests/sheet_formulas.rs` (6), two more in `studio/tests/sheet_editor.rs`. Limits are in DESIGN.md. Next ideas: text and picture results (a second output pin), vision functions in formulas (for example `BLOBCOUNT`), sheet per folder. Not planned: CSV or .xlsx import and export (the sheet is a way to program the vision system, like the node editor, not a data file; decided by the user 2026-12-18).
- 2026-12-18 (#120): getters. `GETCOUNT(Blob)`, `GET(Tool, "role")` and the like read `Tool.role` of any tool (`sheet_formula::getter_name`, used by evaluation and by the names the compiler wires). Test: `studio-core/tests/sheet_formulas.rs`. The user wants tools to share standard output names; audit still to do: `found`/`match`/`result` (Bool) differ between tools. Next: one sheet per folder.
- 2026-12-18 open questions for the user (answer in #118; the default is what I build until told otherwise):
  1. Standard output names (#121): which Bool is "did it work": `found`, `match` or `result`? Default: keep all three getters, rename nothing yet.
  2. Getters for shapes (point, line, circle, region): cells hold only numbers, so a getter for a shape needs a part (`GETX(Point)`, `GETRADIUS(Circle)`). Default: none until the folder sheets (#122) are done.
  3. Folder sheets (#122): does a folder's sheet see the parent's cells? Default: no, each folder's sheet is its own, like its own node graph; only pins cross the folder border.
  4. frodo (user answer 2026-12-18): send the release build only when asked.
- 2026-12-18 (#122): one sheet per folder and function block. `visioncore::Page` holds contents, styles, formula nodes and sizes; `Sheet::page` is the top level's (same file format as before, `#[serde(flatten)]`), `Sheet::pages` the others by `PageKey`. `Project::page`, `page_mut`, `page_key`; `sync_formulas` visits every page with `at_page` and keeps each folder's formula nodes in its own graph. Row and column edits move only the cells of the graph on show. The refusal (`TOP_ONLY`) is gone. Tests: a folder keeps its own sheet and formulas (`studio-core/tests/sheet_formulas.rs`), and the studio test `a_folder_has_its_own_typed_cells`. Next: #121 standard output names.
- 2026-12-18: new nodes added from the list or the canvas menu are placed 230 apart (was 150) and checked against others 220 apart, so the wires between them are easy to hit (the gap seen by hand on 2026-12-17). Studio tests pass. #81: tag access from scripts is decided as not planned (pins and tag bindings do it), see SCRIPTING.md; memory limit and worker processes stay open. Delete on a selected node works now (#119). Still open from the by-hand list: typing a Point or Image input of Polar unwrap and Color match (no literal editor for those types), and whether a disabled node with unconnected inputs should fail the run.
- 2026-12-18 (#67): Polar unwrap's center is an optional input and a Point parameter (version 2), so it can be typed or set on the picture without a Find circle in front; a wire wins; test added. Color match (#69) already had optional region and reference inputs and typed reference color parameters, so it needed nothing: the 2026-12-17 note was wrong about it.
- 2026-12-18: a node switched off for good (enable setting is a plain false) is no longer asked for its inputs by the validator, so it does not block a run (default chosen, as the executor already never runs it). A node switched by a tag or a wire is still checked. Test: `a_node_switched_off_is_not_asked_for_its_inputs`.
- 2026-12-18 (#61 to #65): a test on a real photograph (coins.jpg, CC0) for Region statistics, Resize, Rotate and flip, Sobel and Threshold (`tools/<tool>/tests/real.rs`): shrinking keeps brightness, a quarter turn and its opposite give the picture back byte for byte, Otsu splits the coins from the paper into two levels, Sobel has strong edges and a quiet paper, the statistics of the whole picture are consistent and count all pixels. Properties, not golden pictures. Not tried by hand in the studio; #66 (Transform) has no real-photograph test.
- 2026-12-18 (#120 by hand): in the studio on the visioncraft desktop: View > Reset layout puts the Sheet tab beside Nodes; typing 10, 20 and `=a1-a2` in A1 to A3 gives 10, 20 and -10 (right aligned); Run once then lists the formula node `=A3` as ok in Timings, so the formula ran in the program. Seen by eye. Typed `(`, `*` and capitals do not arrive through noVNC (it drops Shift), so formulas with those were only tested in kittest.
- 2026-12-18 (#121): a formula reads a number inside a shape: `Tool.output.part` or `GET(Tool, "output.part")` (point x y; line ax ay bx by length angle; circle x y radius diameter; ellipse x y radius_x radius_y angle). The formula node has the whole shape on its pin. Tests: `visioncore/tests/formula.rs`, `studio-core/tests/sheet_formulas.rs`. Limit: the cell shows #N/A in the sheet before a run reads shapes (the studio calculation has no shapes).
- 2026-12-18 (#52, #121): Golden-template compare version 2 has a Bool output `match` (true when the defect pixels are at most the new setting "Most defect pixels that still match", default 0) and a default result cell for it. Test added.
- 2026-12-18 (#26): built-in help and more examples. Help > Help opens a window with three pages: this getting-started guide (the file `docs/GETTING-STARTED.md`, included at build time), a reference of every tool made from the tool descriptors (so it cannot go out of date), and a reference of the sheet (getters, shape parts, functions). File > New from example offers five programs (`Project::example_names`): Count blobs, Find a circle, Find a line, Measure brightness, Check the color; each is a chain from Acquire with its last result written to a tag. Tests: `studio/src/help.rs`, `studio/tests/sheet_editor.rs` (the window opens), `studio-core/tests/examples.rs`. Not done in #26: written user manual beyond the guide, per-tool help text with pictures, F1 still opens About.
- 2026-12-18 (#24): first MCP server, headless: `crates/mcp` (`visioncraft-mcp`). 14 operations, audit log, undo per change, tests through the JSON-RPC messages (`crates/mcp/tests/server.rs`) and a smoke run of the binary. Missing: run a scan and read results/images, the in-studio server with Manual-mode approval prompts, tokens with roles, changeset diff review. See DESIGN.md MCP section.
- 2026-12-18 (#14, #12): live WebSocket `GET /api/live` (crates/service). The first message is `{"token": ...}` (the token stays out of the address), needs `view_status`; then the runtime pushes `{scan, state, fault, program, tags}` whenever one changes (checked every 200 ms). The operator page uses it instead of a one second poll (slow poll only while the socket is down, reconnects after 2 s). Test: `the_live_socket_tells_a_signed_in_page...` (real socket). Checked in a real browser (Chromium via Playwright with the self-signed certificate accepted): sign in, then a state change through the API showed on the page in 128 ms. Not tried: the image and tag table in the browser with a deployed program. New dependencies: axum `ws` (tokio-tungstenite 0.29, in the lockfile through it), dev only: tokio-tungstenite, futures-util. Still open in #14: per-tag controls, per-tag permissions, an HMI layout.
- 2026-12-18 (#22): first slice of datasets: `crates/dataset` (headless, no egui). A library is a folder (`index.json`, `images/<ab>/<sha256>`). Images are keyed by content hash, so the same bytes are one image, imports repeat safely and two libraries merge (tags of both kept, the receiving library keeps the folder). Metadata: source (camera/runtime/scan or import file), added time (unix seconds UTC), size, pixel format, byte size, folder, tags. Folder import keeps the folder tree. Filters by folder and tags. 6 tests on real files. Not built yet: the dataset node and the data gallery type, gallery-type tag, capture toggle and save input, the gallery pane, runtime capture and journal, sending to a runtime, a deleted-image warning for models. The pixel format is the `image` crate's name for now (for example `L8`).
- 2026-12-18 (#21): the extra-folder whitelist for log files: `log_extra_dirs` in `runtime.toml`, `LogRoot::with_extra_folder`, `@name/file` in a Log node. Tests in `devices/src/logs.rs` and `visioncraft-runtime/tests/settings.rs`. Left in #21: editing the whitelist from the studio with a permission, the folder cap for extra folders.
- 2026-12-18 (#32): the studio replaces itself. `updater::install` (asset names `visioncraft-studio-<os>-<arch>`, `check_download` = signature over `SHA256SUMS.txt` plus the file's hash, `replace_program` = write next to it, keep the permissions, rename over; `.old` on Windows), and the update card has "Install now" (curl download from this repository only, then check, then replace; the new version runs at the next start). The release workflow now builds the studio and runtime and names them so. Tests: `crates/updater/tests/updater.rs`, `studio/src/update.rs` (signed release replaces, tampered one changes nothing). Not tried against a real release (no signed release exists yet, the key is the user's). Left in #32: AppImage with zsync, the runtime update endpoint and the studio pushing the runtime build, Windows and macOS builds.
- 2026-12-18 (#70): Flaw detection `vision.flaw-detection` v1 (first scope: local-mean surface model, see docs/TOOLS.md). CPU only, so the "GPU path first" box in #70 stays open, as does "tried by hand". Unit and real-photo tests pass.
- 2026-12-18 (#71): Classic OCR and OCV `vision.ocr-classic` v1, first scope in docs/TOOLS.md (built-in 5x7 font, synthetic tests only). #70 and #71 are in Testing, with their GPU, real-photo (#71) and by-hand boxes open.
- 2026-12-18 (#18): time study on the Timings tab: smallest, largest, 95 % and 99 % (nearest rank), jitter (standard deviation of the scan time) over the last 100 scans, and a cycle budget (ms) with how many of those scans passed it. `studio::study` is pure and tested (`studio/tests/time_study.rs`). Left in #18: latency (trigger to result) and a budget kept in the project.
- 2026-12-18 (#17): manual rollback from the Runtimes pane ("Earlier programs": the runtime's packages newest first, "Roll back" on each one that is not active; `Client::rollback`). The fault was already shown. Test: `studio/tests/runtimes.rs` `an_earlier_program_can_be_made_active_again_from_the_pane` (two programs deployed to a real runtime service, then back to the first). Left in #17: mDNS discovery of runtimes.
- 2026-12-18 (#14): the operator page edits tags. A tag that holds a number, a flag or text gets an input and "Set" (the value goes back in the same shape the runtime sends: `{"Integer":{"kind":"DInt","value":7}}`, `{"Bool":true}`, ...); shapes and lists are shown only. The runtime still decides per account and per tag (`may_write_tag`, 403 with the reason, shown next to the input). Rows persist across updates so typing is not lost. Checked in a real browser with the runtime's page and mocked tag answers (writes sent in the right shape, a refused write shown, a bad whole number caught). The earlier "per-tag write permissions not done" line above was stale: they exist. Left in #14: an HMI layout (belongs to #27, later), a check with a deployed program in the browser.
- 2026-12-18 (#24): the MCP server runs scans. `run_once` opens a runtime of this machine on first use (fastest GPU, software when there is none) with the pictures of a folder behind the camera `cam`, packages and activates the project and runs one scan; the answer has the status, time and outputs of every node and the tag values. `last_image` returns the last image as an MCP image. Test: `crates/mcp/tests/server.rs` (a program built through the messages, run twice, the second after a parameter change, the PNG decoded). Left in #24: the in-studio server with Manual-mode approvals, token roles and setup, changeset diff review, tag writes, deploy to a remote runtime.
- 2026-12-18 (#24): MCP token roles and changeset review. `--mode read|edit|auto`: read only reads (program, sheet, validate, last image, diff), edit also changes the project and runs scans, auto also writes tags (`set_tag`, by tag name, value in the runtime's JSON form). A refused call names the token and the mode it needs, and is in the audit log. `diff` lists nodes added, removed and changed since the project was opened, created or saved. Tests in `crates/mcp/tests/server.rs`. The `set_tag` success path has no test yet (needs a program with a tag). Left in #24: the server inside the studio with Manual-mode approval prompts (needs the studio window; default in #118: the headless server stays Edit/Auto only), deploy to a remote runtime.
- 2026-12-18 (#17): finding runtimes on the network. New crate `discovery` (mDNS through `mdns-sd`, pure Rust, no async runtime): `announce(name, port)` and `browse(wait)`, service type `_visioncraft._tcp.local.`. The runtime announces itself only when `announce_as = "name"` is set in `runtime.toml` (default off: an announcement tells the whole network the runtime is there; logged in #118). The Runtimes pane has "Find on the network" (3 s search in the background) and an "Add" button for each runtime found that is not known yet; adding still goes through trust by fingerprint. Tests: `crates/discovery/tests/discovery.rs` and a pane test in `studio/tests/runtimes.rs` (real multicast on this machine; if CI has no multicast route these two may need a skip).
- 2026-12-18 (#10): real-photograph tests for Blur (#39), Equalize (#47), Morphology (#56, on the picture cut at mid-grey) and Convert (#43). Test `studio/src/properties.rs` renders the Properties pane of every built-in tool (name, category, named controls). That is the part of "tried by hand in the studio" a test can do; the feel still needs a person. Tools still without a real-photograph test: acquire, arithmetic, calibrate, caliper, compare, convolve, crop, draw, edge-points, fit, fixture, golden-compare, id, log, logic, math, ocr-classic, pixel-map, region, transform.
- 2026-12-18 (#10): real-photograph tests for Arithmetic, Convolve, Pixel map, Crop (coins.jpg) and Edge points (the board edge in pcb.jpg). Tools with no pixel work (Compare, Logic, Math, Fit, Transform, Region, Log) have nothing to check on a photograph. No suitable CC0 photograph yet for Id (barcodes) and Classic OCR; Caliper, Fixture, Calibrate, Golden compare, Acquire and Draw not yet.
- 2026-12-18 (#22): the Dataset pane (a tab beside Log, Tags, ...): the project's image library as a gallery, kept in `<project>/dataset`. Import pictures from a folder (folders become library folders), thumbnails, a tag filter, add or remove tags, remove a picture. Needs a saved project. Unit test in `studio/src/gallery.rs`. Left in #22: the dataset node and the gallery type (wire-free use by AI nodes), capture toggle, capture by a runtime and its copy of the project.
- 2026-12-18 (#22): the Dataset node (`vision.dataset`, Logging): saves each scan's image (capture) or the image when `save` is true into the runtime's library (`<data_dir>/dataset`). `Environment::store_picture` (default: fails with a reason), implemented by `devices::Devices::with_dataset`; the runtime opens the library at start. Test through a real runtime in `runtime/tests/runtime.rs` (three scans, two different pictures stored once each, folder kept). Left in #22: the gallery output type for AI nodes, a runtime's copy of the project and sending the library, the studio's library and the runtime's library are separate folders for now.
- 2026-12-18 (#23): Edge classify. Crate `edge-classify` (fixed extractor with no learned weights, prototypes per class, model as base64 JSON text with a readable header; tests on generated stripes and on real crops of coins.jpg and pcb.jpg, 8 of 12 held-out crops right before the texture histogram, all right after) and tool `vision.classify` (Inspect). The studio's Properties pane has a Train section for a Classify node: the tags of the library are the classes (checkboxes), `Train from these classes` writes the `model` parameter. Decision (logged in #118): no pretrained weights are used yet, because the weights need a license check; the extractor is hand-made. Left in #23: Edge segment and OCR, the Deep mode (later), annotation tools, validation split and results view, background training jobs, model file with the weights separate from the parameter.
- 2026-12-18 (#24): Manual mode in the MCP server: `Mode::Manual` plus `Server::with_approver(closure)`: every changing call asks the approver (operation and arguments) and runs only on yes; reads do not ask; with no approver nothing changes. Test in `mcp/tests/server.rs`. The studio does not host the server yet, so no window shows the prompt: the seam is the closure. Left in #24: the studio window that hosts the server (local socket) and shows the prompt, remote deploy.
- 2026-12-18 (#10): `studio/tests/every_tool.rs` runs every tool that takes only pictures the way a user does: Acquire reads coins.jpg, the tool is wired to it with default settings, Run once is clicked in the studio window, and the scan log is checked. 28 tools: 0 nodes failed with defaults; Classify (no model yet) and Color threshold (needs a colour picture) fail with the reason in words. Added `Studio::with_project`.
- 2026-12-18 (#23): Edge segment. Crate `edge-segment` (tests: texture alone separates the thing, a model round trip, coins on paper held out at over 90 per cent) and tool `vision.segment` (Inspect), Train section in the Properties pane from the library folders `pictures` and `masks`. Decision (#118): masks are ordinary pictures in the library, paired by file name, until an annotation tool (brush, polygons) exists. Left in #23: Edge OCR, annotation tools, validation split and results, Deep mode.
- 2026-12-18 (#71, #23): Edge OCR as a learned font of the Classic OCR node: `tool_ocr_classic::learn` cuts example lines into characters as the node does and keeps their 5 by 7 shapes (several per character), the node's `font` parameter reads with them and falls back to the built-in font for characters not learned. The Properties pane has a Learn section: pictures in the library folder `lines`, named by what they say (`SN90817.png`). Tests: a made-up printing is read right only with the learned font; a name that does not match the cuts is refused with the reason; the library route. Decision (#118): Edge OCR is the same node with a learned font, not a neural recognizer; feasibility for touching or variable-width characters is not shown.
- 2026-12-18 (#24): the studio hosts the MCP server. Help, "Agent connection (MCP)" opens `mcp.sock` in the studio folder (Unix only); an agent connected there runs in Manual mode, so every change it asks for opens the window "An agent asks" with Allow and Refuse (two minutes unanswered counts as refused), reads need no answer, calls go to `mcp-audit.jsonl`. The agent works on a project of its own inside the server (it saves it to a folder and the user opens it); it does not edit the project open in the window. Test `studio/src/agent.rs` (a real socket: a read is not shown, one change allowed, one refused). `visioncraft_mcp::serve` is shared by the binary and the studio. Left in #24: token roles chosen in the window, editing the open project directly, Windows (needs a named pipe).
- 2026-12-18 (#10): the SIGSEGV in the studio `run` and runtime test binaries is found. Cause: the Vulkan loader loads every Mesa driver (radeon, intel, nouveau) next to lavapipe, they share one LLVM, and loading them on several test threads at once crashes. Proof: 0 crashes in 12 runs with `VK_LOADER_DRIVERS_SELECT='*lvp*'` (also with the lavapipe ICD file alone), 9 in 12 without; one test thread never crashed, two or more did; a process-wide shared wgpu instance only lowered the rate, so it was not kept. Fix: `scripts/test.sh` sets the limit, CONTRIBUTING.md says to use it. The stale `node_outputs` snapshot (the Dataset tab was missing) is updated and its text tolerance raised to 600 pixels, since the scan time in the status bar changes digits between runs.
- 2026-12-18 (#16, #10-#16 audit): overlay detail levels in the image pane (Off, Result, Debug; the Overlay selector next to Pin; Result keeps Found, Pass, Fail and hides Search and Info). Default Debug, so nothing changes until the user picks. Per-node override not built. Audit comments with gaps posted on #10-#16, #34, #90; #121 and #123 closed.
- 2026-12-18 (#24, #26): the agent starts from a copy of the open project (`<studio>/agent-project`), not an empty one; the window's project is still never edited by the agent (question and default in #118). Four more example programs (barcode, printed line, flaws, edges); the help window already lists every tool from its descriptor, so new tools need no help edit. Open questions in #118: 6 (each with a built default). Test binaries: run `scripts/test.sh` (see the SIGSEGV entry).
- 2026-12-18 (#12): version mismatch between studio and runtime now blocks Deploy and Scan now (red message) instead of only warning. Runtime upgrade over the network: `POST /api/upgrade` (permission update_runtime; body = the new program, header x-sha256; refused unless the runtime may replace its file, is deactivated, checksum matches and the file is an ELF on Linux), replaces the file with `updater::install::replace_program`, then the runtime stops so systemd starts the new one; `Client::upgrade`; Runtimes pane section 'Upgrade the runtime program'. Test in service/tests/api.rs. Not done: the studio does not fetch the runtime from a release, the user names the file; the mismatch block has no test (no runtime of another version to connect to).
- 2026-12-18 (#15): each tab bar has a Pane menu: Maximize (the pane fills the window; Restore the layout puts it back) and Pop out into a window (an OS window through egui viewports; the dock shows a note with Return it to the window). Tests in shell.rs for maximize and the note; the return click is not tested because the headless test draws the window inside the main one, over the dock. Not done: layouts do not remember a maximized or popped pane across restarts.
- 2026-12-18 (#16): per-node overlay level: under the Overlay selector a second one, 'This node', for the node on show (selected or pinned); 'Same as all' follows the global level. Kept in memory for the session, not saved in the project.
- 2026-12-18 (#10): imageproc is now a dependency of vision-toolkit only; the 7 tool crates that used it import the names from `vision_toolkit::primitives`. golden-image tests for every tool are not added (see the #10 comment).
- 2026-12-18 (#11): a deploy or rollback now renames what the runtime keys by tag path: after the new program is active, tags with the same id and another path (compared with the program before) rename their device mappings and per-tag write permissions (`follow_renames` in service/api.rs; test in service/tests/api.rs). Done on the runtime from tag ids, so the manifest format is unchanged (DESIGN says the package records renames; the ids make that record unnecessary). Not done: runtime builds for aarch64 and tool libraries per OS/CPU (the release workflow builds linux x86_64 only; changing it cannot be tested without pushing a tag, and tools are compiled in, so there are no libraries yet).
- 2026-12-18 (#25): the Help window shows the version and what changed of every tool, and a Drivers page (id, version, opening settings, program settings, address fields, what changed). A read-only stand-in for the Tools menu and Drivers tab: tools and drivers are built in (decision 2026-12-10), so install and uninstall of versions and signing of tools stay undone and need the user's decision. The tool editor add-in was dropped on 2026-12-10.
- 2026-12-18 (#23): Edge classify checks itself: Train holds out every fifth picture of each class for a first fit, asks it about them, and says '<n> of <m> right (per class)' next to the trained message; the kept model is fitted from all pictures; with fewer than five pictures in a class it says nothing could be held out. `edge_classify::train_validated`. Not done: the same check for Segment and OCR, a results view with the wrong pictures listed, annotation tools in the studio (brush, boxes, polygons; masks and line names come from library file names for now), Deep modes (later).
- 2026-12-18 (#23): annotation slice 1: crate `annotate` (no window): brush stroke, box and polygon on a mask, paint or erase, with counted-pixel tests. Next: an annotate window on a library picture that saves the mask into the folder 'masks' under the same file name.
- 2026-12-18 (#23): annotation slice 2 and 3: the Dataset pane has Annotate mask on the selected picture: a window with Brush, Eraser, Box (drag) and Polygon (click corners, Finish polygon), brush size, Undo (30 steps), Clear mask, Save mask. The mask is saved as a PNG in the library folder 'masks' under the picture's pair name (import file name, or its id for a camera picture) and replaces the earlier mask of that name; Edge segment training pairs by the same name. Tests: annotator state machine (strokes, boxes, polygons, undo, PNG) and the gallery save/replace/reopen. Not done: zoom and pan in the annotator, boxes or class labels for detection, character boxes for OCR; the window's mouse handling is not driven by a test (the methods it calls are).
- 2026-12-18 (#23): validation for all three Edge modes. Segment: every fifth example held out of a first fit, pixel accuracy and overlap shown after Train. OCR: after Learn every example line is read back with the learned font and the lines that read wrong are listed (a check on the learning lines, not on new ones). Classify's results list the held-out pictures taken for the wrong class, by library hash. The 'results view' is this text in the Properties pane, not a separate window; a window with the pictures themselves is not built.
- 2026-12-18 review pass (code-review skill over the commits since 4ddc52f): fixed (1) an upgrade body was read into memory before the permission check: a gate layer now refuses callers first (test); (2) follow_renames overwrote an entry when two tags swapped names (rebuilt from the old keys, test) and failed the deploy after the program was already active (now warnings in the answer); (3) save_mask removed the old mask before the new one was added; (4) the client hex-encoded the checksum by hand (uses updater::verify::sha256_hex). Left as judgement: the every-fifth split is duplicated in edge-classify and edge-segment; the checksum of an upgrade only catches damage, whoever has update_runtime can run any program (documented on the handler); per-node overlay level and pane state are not saved.
- 2026-12-23 (#15, #16): layouts keep more than the tiles (`Layout` in studio/src/workspace.rs): the maximized pane, the popped out panes and the overlay level of single nodes, in named workspaces and in the layout of the last session. Files from before (the tiles alone) still load. Loading a layout sets the node levels it names and leaves other nodes alone, since named workspaces are shared by projects; Reset layout also restores a maximized pane and returns the pop-outs. Not saved: the global Overlay level, which starts at Debug as before.
- 2026-12-23 (#23): crate `holdout` has the one every-fifth split, used by edge-classify and edge-segment. DESIGN asks for a fixed seed and an adjustable ratio; that is not built.
- 2026-12-23 (#23): the Training results window (studio/src/training.rs, moved out of properties.rs). It opens after training and again with 'Show the checked pictures' in Properties, which now only gives the figures. Classify: confusion matrix, held-out pictures in a Right and a Wrong column. Segment: each held-out picture with the marked and with the found mask, worst overlap first (no pass or fail: there is no limit to judge by). Classic OCR: the example lines in the same Right and Wrong columns (still a check on the learning lines). The results are kept per node until another project is opened, not saved. Not done: character accuracy for OCR, one click from a wrong picture to its tags or mask.
- 2026-12-23 (#24): the agent connection opens on Windows too: `mcp.sock` is a Unix socket there as well, through the crate `uds_windows` (already in the lockfile through zbus), so no named pipe is needed. The new CI job `windows` builds the studio on a Windows runner and runs the two agent tests over a real socket: both pass. The first run took 16 minutes with an empty cache. Not checked: the studio window itself on Windows, and an MCP client other than the tests (many clients speak standard input and output only and need a bridge to a socket).
- 2026-12-23 (#23): the held-out split has a share (percent, 1 to 50, default 20) and a seed (default 0): `holdout::Holdout`, set above the Train button. The examples are ranked by the SHA-256 hash of seed and index, so a seed draws the same ones on every machine; this replaces every fifth one. The settings are kept until another project is opened, not saved. The Classic OCR check still reads its learning lines back, nothing is held out there.
- 2026-12-23 (#23, #71): character accuracy of the learned font: edit distance over the characters typed (`strsim`, already in the lockfile), in the figures and per wrong line.
- 2026-12-23 (#23): the annotator zooms and pans like the image pane (same wheel setting; the pan button of the image pane, or the middle button when that one is the left button, which draws). Fit shows the whole picture again. `viewer::View` holds the shared arithmetic.
- 2026-12-23 (#23): labelled boxes. `dataset::LabelBox` in the metadata of a library picture (older libraries still load). The annotator tool 'Labelled box' gives each box the typed label, or with 'One character per box' the next character of it (on by default for pictures in the folder `lines`). Classic OCR learns from the boxes of a line when it has any, in place of cutting at the empty columns, so a camera picture without a file name can teach and characters that touch can be learned. Reading still cuts at the empty columns, so touching characters are not read; the results window shows that (marked next to found, wrong ones in red). Detection boxes are drawn, saved and shown on the Classify results, but nothing trains on them: there is no detection node in the design (question on #124). Moving, sizing and turning a box: next entry.
- 2026-12-23 (#23): the annotator tool 'Edit boxes' moves a box (drag it), sizes it (drag a corner, the opposite one stays) and turns it (drag the round handle; it snaps to upright and to quarter turns within two degrees). Each drag is one undo. A labelled box is now a `tool_api::Rect` (center, size, angle), the same rectangle the tools use, in place of four edges; a library with boxes saved by an earlier build of this branch does not open, no release wrote them. New boxes are drawn upright and then turned. The arithmetic is in `studio_core::geometry` (`resize_from_corner`, `turn_to`). Default taken: a line for the Classic OCR font needs upright boxes, a turned one is refused with a message (question on #124). Parked: Deep modes, and what detection boxes train (#124).
