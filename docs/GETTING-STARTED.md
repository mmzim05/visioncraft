# Getting started with VisionCraft

This page takes you from a clean checkout to a program running on a runtime. It describes what
works today; `docs/PROGRESS.md` lists what is still missing.

## Build

You need a recent stable Rust (1.88 or newer; the studio needs 1.92) and a C compiler, because the
TLS library (`ring`) compiles a little C and assembly. Then:

    cargo build --release -p studio -p visioncraft-runtime

This gives `target/release/visioncraft-studio` and `target/release/visioncraft-runtime`.

## Try the studio alone

Start `visioncraft-studio`. It opens with an example program: Acquire, Threshold and Blob. Click the
Acquire node and type a folder of pictures into "Picture folder" under "Test pictures" in the
Properties pane (the camera that node names reads them one after the other), then press
"Run once" or "Run continuously". The image pane shows the result with the overlays the tools drew, the Tags tab shows the blob count, and the Timings tab
shows how long each node took. Click a node to see its parameters; click a tool in the list to add
it. Regions, points, lines and circles are edited by dragging their handles on the image.

Help > Help opens the built-in help: this guide, a reference of every tool made from the tools
themselves, and a reference of the sheet's formulas. File > New from example starts from another
small program: Find a circle, Find a line, Measure brightness or Check the color.

Moving around:

- In the node editor and the image pane the scroll wheel zooms. The middle mouse button pans the
  node editor, and the left button pans the image pane. Edit > Preferences changes these and every key (Undo, Redo, Save), and sets the node
  editor's background (plain, grid or points) and whether nodes snap to it.
- In the Sheet pane drag a cell to another cell to move it. Copy a function cell and paste it into
  an empty cell to make a tool with the same values and inputs. Type `=B3` into the small field
  before a parameter in the Properties pane (then Enter) to make the parameter read cell B3.
  Double click a folder's cell to open its own sheet.
- Double click a wire to add a point you can drag to bend it; right click the point to take it
  away. With snapping on, the points snap like nodes.
- After a first run, a change to a tool (a parameter, a region dragged on the image) runs the
  program again by itself. The tools before the changed one keep their results, a camera keeps
  its picture, so only the changed tool and the tools after it run. Edit > Preferences >
  Editing chooses when: when the edit ends, or also while you drag.
- After a run, each node that made an image shows a small picture of it under the node (local
  runs only). Edit > Preferences hides them.
- Click a node to see its image in the image pane; "Pin" keeps one node's image on show. When an
  Acquire node is selected, the film strip shows its test pictures: click one to run on that
  picture alone, "All" to go through them again.
- Every pane has a tab bar: drag it to move the pane to another tile. View > Panes switches panes
  on and off, and View > Reset layout brings the default back.
- Edit > Preferences picks the theme (VisionCraft dark or light, or an Omarchy theme copied in).
  Edit > Settings shows where the studio keeps its files.

To open the example project that ships with the repository, use File, Open project..., and type the
path of `examples/count-blobs`. File, Save as... writes a project folder you can keep in git.

## Run a runtime

Write a `runtime.toml`:

    data_dir = "/var/lib/visioncraft"
    listen = "0.0.0.0:8443"

    [cameras.cam]
    driver = "vision.file-camera"
    version = 1

    [cameras.cam.config]
    path = { Text = "/home/me/pictures" }

Start `visioncraft-runtime runtime.toml`. It prints the SHA-256 fingerprint of its self-made
certificate. In the studio, open the Runtimes tab, add the runtime (name and `host:port`), press
"Fetch fingerprint", compare it with the one the runtime printed, and trust it only if they are the
same. Then "Create the first account" (the first account is the administrator) and sign in. "Deploy
program" sends the program and its compiled GPU kernels, "Activate" starts automatic triggers, and
"Scan now" runs one scan and brings the image, tags and timings back.

The Devices tab edits the runtime's cameras and protocol links. The runtime keeps what you set in
`devices.json` in its data folder.

## Run the runtime as a service

To start the runtime at boot on Linux with systemd, use `packaging/visioncraft-runtime.service` and
the sample `packaging/runtime.toml`. The install steps are in the header of the unit file. The unit runs
the runtime as its own user with a locked-down environment, restarts it after a crash (it then boots
deactivated unless `boot_state = "activated"`), and stops it with SIGTERM. Read the log with
`journalctl -u visioncraft-runtime`. The runtime prints its certificate fingerprint at start, so
look for it there.

## Use a GigE Vision camera

In the Devices tab add a camera with the driver "GigE Vision camera" and give its IP address (the
runtime and the camera must be on the same network). A GigE camera on a laptop usually needs some
network setup: jumbo frames on the network card when the camera supports them, a large receive
buffer (`net.core.rmem_max`), and UDP port 3956 open in the firewall. The settings of the Acquire
node are the exposure time in microseconds and the gain; leave them at their defaults to keep what
the camera is set to. This driver has been tested against a simulated camera only: if a real one
does not work, the Devices tab shows why.

## Share results with a PLC

Add a `[[protocols]]` block with the driver `vision.modbus-tcp` (see `docs/PROGRESS.md`, Drivers
and devices, for the fields), or use the Devices tab. Tags are mapped to coils and registers by
path; a tag is writable from the PLC only when you mark it so. In the Project pane, set the
trigger to "Tag goes true" and choose a BOOL tag: a PLC that sets the mapped coil starts a scan and
reads the result from the registers.

## Safety notes

- The runtime listens on all addresses you give it over HTTPS only; the Modbus server listens on
  `127.0.0.1:5020` unless you change it, because Modbus has no login.
- Wrong passwords are slowed down per account and per address. After a crash the runtime starts
  deactivated until someone acknowledges the crash report.
- Keep the update signing keys offline; they are never part of the repository.
