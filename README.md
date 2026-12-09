# VisionCraft

A machine vision suite written in Rust: a node-based studio for building vision programs, and a
headless runtime that runs them on a machine and talks to PLCs. Every pixel tool runs on the GPU
first, with a CPU fallback.

Status: early. The studio, the runtime and a first set of tools work together on a PC; cameras
(GigE Vision, USB3 Vision) are not tried on real hardware yet. `docs/PROGRESS.md` says where the
work stands, and `docs/DESIGN.md` has the decisions.

## Build and run the studio

You need:

- **Rust 1.92 or newer** for the studio (1.88 for the other crates). Install it with
  [rustup](https://rustup.rs): `rustup update stable`.
- **A C compiler** (`gcc` or `clang`): the TLS library and the Python interpreter of the script
  nodes compile a little C and assembly.
- **A recent Git.** The repository uses SHA-256 object ids, which older versions cannot clone.
- **Vulkan.** The studio and the GPU tools draw and compute through `wgpu`.
  - Arch: `vulkan-icd-loader` and a driver (`vulkan-radeon`, `vulkan-intel` or `nvidia-utils`).
  - Debian and Ubuntu: `libvulkan1` and `mesa-vulkan-drivers` (or the NVIDIA driver).
  - No GPU: install the software renderer (Arch `vulkan-swrast`, Debian `mesa-vulkan-drivers`).
    Everything still runs, only slowly.
- **A window system** the studio can open a window on: Wayland or X11, with `libxkbcommon`
  installed (it is on any desktop).

Then:

    git clone https://github.com/mmzim05/visioncraft.git
    cd visioncraft
    cargo build --release -p studio -p visioncraft-runtime
    ./target/release/visioncraft-studio

The first build compiles everything and takes several minutes. Later builds are quick.

The studio opens with an example program (Acquire, Threshold, Blob). To run it without a camera:

1. In the Project pane, type a folder of pictures into "Picture folder". The repository has three
   test photos in `testdata/`; the camera named `cam` reads the pictures in that folder.
2. Press "Run once". The image pane shows the result, the Tags tab the blob count, and the Timings
   tab how long each node took.
3. Click a node to see its parameters, click a tool in the list to add it, and drag the handles of
   a region on the image.

More in [docs/GETTING-STARTED.md](docs/GETTING-STARTED.md): opening the example project in
`examples/count-blobs`, running a separate runtime and deploying to it, and setting up a camera.

## Run the runtime

    ./target/release/visioncraft-runtime runtime.toml

`packaging/runtime.toml` is a sample settings file and `packaging/visioncraft-runtime.service` a
systemd unit; the install steps are at the top of the unit file. The runtime prints the
fingerprint of its certificate, which the studio asks you to confirm before it trusts the runtime.

## Test

    cargo test --workspace

Before a commit the project also runs `cargo fmt --check`, `cargo clippy --workspace --all-targets
-- -D warnings` and `cargo deny check`. The studio's window tests use `egui_kittest`, so they run
without a display.

## Layout

- `crates/studio`: the studio (egui). `crates/runtime`, `crates/service`: the runtime and its HTTPS
  API. `crates/visioncore`: the program model and the executor. `crates/tool-api`,
  `crates/driver-api`: the interfaces for tools and drivers.
- `tools/*`: the vision tools. `drivers/*`: cameras and protocols (file camera, GigE Vision,
  Modbus TCP, OPC UA).
- `docs/`: design, plan, progress, tool list, scripting.

## Licence

AGPL-3.0, except `tool-api` and `driver-api`, which are Apache-2.0 so others can write tools and
drivers. See `LICENSE`.
