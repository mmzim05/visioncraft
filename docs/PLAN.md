Scoped plan: pure-Rust vision suite (Cognex Designer alternative)

Goal: a fast node-based machine vision tool with 2D, 3D, and edge-learning tools, an operator HMI, and PLC comms, written entirely in Rust.

Stack

UI and node editor: egui + egui-snarl
2D vision: kornia-rs + imageproc
3D vision: kornia-rs 3D ops + nalgebra/parry, with an egui/wgpu point cloud viewer
Edge learning: Burn (training and inference on the wgpu GPU backend)
Cameras: cameleon (pure-Rust GenICam), plus point cloud file import for 3D cameras such as Photoneo
Comms: tokio-modbus (Modbus TCP) and the opcua crate

Phases

Core engine: graph model, executor, typed ports, job save/load.
Editor: node canvas, image viewer with overlays, ROI drawing, live re-run on parameter change.
2D tools: acquire, filter, threshold, blob, edge/caliper, pattern match, measurement, fixturing.
3D tools: acquire/load point cloud, crop, plane fit, height/volume measurement, 3D viewer.
Edge learning: few-image anomaly detection (PatchCore-style) and classification, trained in-app.
Runtime: headless runtime, Modbus/OPC UA I/O, simple operator HMI screen.

Out of scope for v1: OCR, barcode reading, multi-camera sync, EtherNet/IP, and a scripting language.

Main risks

Geometric pattern matching at Cognex PatMax quality is hard.
Burn training speed on modest hardware is unproven.
cameleon’s GigE Vision support is less mature than its USB3 support.