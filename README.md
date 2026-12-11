# VisionCraft

Build machine vision programs by connecting tools on a canvas, then run them on the computer next
to your production line.

## Features

- **Build with nodes:** connect tools such as Acquire, Threshold and Blob, change their settings
  and see what each one finds on the image.
- **Read the results:** tables show the values your program produces and how long each step took.
- **Work in a spreadsheet:** see the same program as a grid, with each tool's results beside it.
- **Reuse your work:** group nodes into folders, make function blocks and share them between
  programs.
- **Add small scripts:** use a few lines of Python between nodes for logic and calculations.
- **Run without the studio:** a separate runtime runs the program, shows results on a web page and
  talks to PLCs over Modbus TCP and OPC UA.
- **Run fast:** tools use the graphics card and fall back to the processor when there is none.

## Requirements

- Linux with Wayland or X11.
- A graphics driver with Vulkan. Without a graphics card, install a software Vulkan renderer: it
  works, only slower.

VisionCraft is early software. Real cameras (GigE Vision, USB3 Vision) are not tested yet: for now
a camera reads pictures from a folder.

## Install

There is no download yet. Build it from source, as below.

## Usage

Start the studio:

    ./target/release/visioncraft-studio

It opens with an example program (Acquire, Threshold, Blob). To run it:

1. Click the Acquire node. In the Properties pane, press "Use the sample pictures", or press
   "Browse..." under "Test pictures" to pick a folder of your own pictures.
2. Press "Run once". The image shows the result, the Tags tab the blob count, and the Timings tab
   how long each step took.
3. Click a node to change its settings, click a tool in the list to add it, and drag the handles of
   a region on the image to move it.

To run a program on another machine, start the runtime there and deploy to it from the studio:

    ./target/release/visioncraft-runtime runtime.toml

`packaging/runtime.toml` is a sample settings file and `packaging/visioncraft-runtime.service` a
systemd unit. The steps for both are in [docs/GETTING-STARTED.md](docs/GETTING-STARTED.md), and the
tools are listed in [docs/TOOLS.md](docs/TOOLS.md).

## Build from source

You need Rust 1.92 or newer ([rustup](https://rustup.rs)), a C compiler and a recent Git (the
repository uses SHA-256 object ids, which older versions cannot clone).

    git clone https://github.com/mmzim05/visioncraft.git
    cd visioncraft
    cargo build --release -p studio -p visioncraft-runtime

The first build takes several minutes. To work on the code, see
[CONTRIBUTING.md](CONTRIBUTING.md).

## License

AGPL-3.0. `tool-api` and `driver-api` are Apache-2.0, so others can write tools and drivers. See
[LICENSE](LICENSE).
