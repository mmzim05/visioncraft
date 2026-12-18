# VisionCraft tool list and status

This is the running list of tools and how far each one has come. Update it in the
same commit that changes a tool's status. The tiers are defined in
[DESIGN.md](DESIGN.md). Requested tools are added at the end of the order of work in
[PLAN.md](PLAN.md) and need extensive testing before they count as done.

Since 2026-12-07 every pixel tool is GPU first with a CPU fallback (DESIGN.md, GPU-first
execution). The CPU implementations stay as the fallback and the reference. A tool counts as
Done only with both.

On the GPU (with a test that compares it with the CPU): pattern match (both), threshold, blur
and sharpen, Sobel, convolve, morphology, rotate and flip, equalize, pixel map, arithmetic, crop,
resize, convert, blob, golden compare, and, when their image is already on the GPU, region
statistics, caliper, edge points, find line and find circle. CPU by design (a few numbers, or a
CPU library): math, compare, logic, transform, fixture, calibrate, fit, region, ID, acquire.

## Statuses

| Status | Meaning |
| --- | --- |
| Requested | Asked for, not yet scoped or scheduled |
| Planned | In the plan, no work started |
| In progress | Being built |
| Testing | Built, under unit, golden-image and sample-data tests |
| Done | Tested and released in a VisionCraft version |

## Tier 1

| Tool | Status | Notes |
| --- | --- | --- |
| Acquire | Testing | Grabs from a camera of the runtime by name. Works with the file and folder camera driver. Other drivers (V4L2, GigE Vision, USB3 Vision) still to do |
| Log | Testing | Appends the message and the UTC time to a file in the runtime's log folder (issue #21). The runtime sets the folder (`log_dir`) and the size cap (`log_max_mb`) and a cap on the whole folder (`log_folder_max_mb`, oldest rotated files go first); a full file is renamed to `name.1`. A name that leaves the folder fails the node. The destination can be a syslog server (UDP, RFC 5424, facility local0). Extra folders are whitelisted in `runtime.toml` (`[log_extra_dirs]`) and written as `@name/file` |
| Dataset | Testing | Adds the pictures that pass through it to the image library of the runtime (issue #22): the folder `dataset` in the runtime's data folder; with `capture` on every scan saves its image, with it off only a scan whose `save` input is true does. Stored once by content hash, as PNG, with the folder and a source name. The studio's Dataset pane shows the project's own library |
| Classify | Testing | Edge mode (issue #23): which learned class a picture is. A fixed feature extractor (a small normalised picture, a grey histogram, a texture histogram) and one prototype per class, fitted in milliseconds in the studio from a few pictures per class: the tags of the Dataset pane are the classes, and the Train button in the Properties pane writes the model (readable JSON header with task, mode, extractor version, classes and the hashes of the pictures, base64) into the `model` parameter. Outputs class, index, score, found, match. Deep mode is not built |
| Segment | Testing | Edge mode (issue #23): which pixels are the learned thing. Four fixed features per pixel (grey level, mean and spread of the 7 by 7 window, step to the neighbours) and two Gaussians fitted from a few pictures with masks; in the Dataset pane a picture in the folder `pictures` and the picture with the same file name in `masks` are one example, and Train writes the `model` parameter. Outputs mask, area, found. Deep mode is not built |
| Convert (format and layout) | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Crop | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Resize | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Rotate and flip | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Blur and sharpen | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Convolve | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Morphology | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Threshold | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Image arithmetic | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Equalize | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Pixel map | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Sobel | Testing | Unit and golden-image tests (generated pictures). Sample-data tests still to do |
| Regions and geometry | Testing | Region tool: define, move with a transform, measure. Unit tests |
| Fixture | Testing | Unit tests with synthetic images. Golden-image tests still to do |
| Pattern match (correlation) | Testing | Zero-mean NCC with a pyramid search, angle and scale ranges (default: shift only), sub-pixel position. Tested on synthetic scenes and on a real coin pasted turned (25 degrees) and resized (1.2) onto a real photo: found within 2 px, 3 degrees and 0.07 scale, and the coin finds itself in its own photo and not the other coins |
| Pattern match (edge-based) | Testing | Edge-direction matching with angle and scale search, pyramid, sub-pixel position, occlusion tolerant, optional polarity change. Tested on synthetic scenes and on a real coin pasted turned and resized onto a real photo (found to 3 px, 3 degrees, 0.08 scale; still found with part of it covered; not found when absent). The edge contrast limit is absolute, so a much dimmer picture needs its own lower limit (setting "Smallest edge contrast in the picture"); an automatic limit is still open (#35) |
| Caliper | Testing | Unit tests with synthetic images. Golden-image tests still to do |
| Edge points | Testing | Unit tests with synthetic images. Golden-image tests still to do |
| Find line | Testing | Unit tests with synthetic images; finds the bottom edge of the real circuit-board photograph to within 3 degrees and 8 pixels (truth read off an enlarged crop). Golden-image tests still to do |
| Find circle | Testing | Unit tests with synthetic images; finds the big coin of the real coins photograph to within 6 pixels (center and radius read off the picture). Golden-image tests still to do |
| Fit line, circle and ellipse | Testing | Line, circle and ellipse. Unit tests with synthetic images |
| Blob | Testing | Unit tests with synthetic images, and a real photo test: five metal pieces on graph paper found at the right places with the right areas. Golden-image tests still to do |
| Region statistics | Testing | Unit tests with synthetic images. Golden-image tests still to do |
| Golden-template compare | Testing | Needs aligned images, edge tolerance. Alignment is the job of fixture or pattern match. Unit tests |
| Point calibration | Testing | Affine from point pairs. The transform tool applies it. Unit tests |
| ID (barcodes and 2D codes) | Testing | Uses `rxing`. QR and Code 128 read in unit tests. Tests with damaged and small codes still to do |
| Math, compare and logic | Testing | Three tools: math, compare, logic. Unit tests |

## Tier 2

| Tool | Status | Notes |
| --- | --- | --- |
| Polar unwrap | Testing | Ring around a center to a strip (columns clockwise from the start angle, outer radius on top), bilinear, GPU kernel with a CPU reference. Unit tests with known quadrants, golden and real-photo tests (a coin rim). Not tried by hand in the studio |
| Color threshold | Testing | Hue (wraps through red), saturation, value ranges on a color image; GPU kernel, CPU reference. Unit, golden and real-photo tests (coins on graph paper). Not tried by hand in the studio |
| Color match | Testing | Average color of a region against a reference (three numbers or a reference image), CIE76 delta E, match within a tolerance. CPU only (a reduction, like region statistics). Unit tests with published Lab values and a real-photo test; returns numbers, so no golden image. Not tried by hand in the studio |
| Flaw detection | Testing | First scope (default chosen without the user, issue #118): the model of a good surface is the local mean in a window (integral image); a pixel darker, brighter or either (`polarity`) by `threshold` is a flaw; connected flaw pixels are one flaw; a flaw under `min_area` is noise. Outputs `flaws` (blobs, largest first), `count`, `found`, `area`. Needs no reference picture (Golden compare is the tool for one). CPU only for now, no GPU kernel. Unit tests with a dent, a scratch and a stray pixel, and a real-photo test (a scratch drawn on coins.jpg is found where it was drawn). Not tried by hand in the studio |
| Classic OCR and OCV | Testing | First scope (default chosen without the user, issue #118): one line of capital letters and digits drawn in the proportions of a built-in 5 by 7 font, dark on light or light on dark. Threshold, cut into characters at empty columns, each sampled on a 5 by 7 grid (a cell is a seventh of the line height), best agreement with the 36 font characters wins; a wide gap is a space. Outputs `text`, `count`, `score`, `found`, `match`; with `expected` set it verifies (match is the same text and every character at or above `min_score`). CPU only. Tests: unit tests on text drawn in the font at three sizes, with blur and noise, with a damaged letter. No real-photograph test (the test data has no text photo), so the font is not proven on real print. Not built: a font trained from the user's pictures, other fonts, lowercase and symbols, several lines, rotated text, a region input. Not tried by hand in the studio |

## Tier 3

| Tool | Status | Notes |
| --- | --- | --- |
| Classify (Edge and Deep) | Planned | |
| Segment (Edge and Deep) | Planned | |
| OCR (Edge and Deep) | Planned | Edge OCR needs a feasibility check |
| Locate (Deep) | Planned | |
| Anomaly detection | Planned | |
| 3D tools (point cloud and range image) | Planned | Load and acquire, crop, plane fit, height and volume, 3D viewer |
| 3D bin object localization | Requested | See below |
| Custom filters | Planned | Built last |

## Support nodes

| Node | Status | Notes |
| --- | --- | --- |
| Draw region, text, shape and image | Testing | `vision.draw`: adds a point, line, circle, region and text (at a point) to an overlay with color (#rrggbb), opacity, width and text height, which can be tags. No image shape yet. Unit tests |
| Render overlay | Testing | `vision.render-overlay`: burns an overlay into an 8-bit RGB copy of an image; anti-aliased lines, circles and outlines, 8 x 8 ASCII font scaled by whole numbers. Host (CPU) only. Unit tests and a golden test on a real photo (draw then render) |
| Dataset | Planned | |
| Python script | Planned | Depends on the Monty spike |
| Logging | Planned | |

## Deferred

Checkerboard calibration and line-scan correction.

## Requested tools

### 3D bin object localization (https://github.com/mmzim05/visioncraft/issues/29)

Find the position and orientation of objects lying in a bin, from a 3D scan, so a
robot can pick them. This is a last-stage tool. It needs the 3D tools first (point
cloud and range image types, plane fit, crop) and a lot of testing on real and
synthetic scans. Open questions: the output pose format, how the object model is
supplied (CAD or a scanned model), collision checks with the bin walls, and the
test data. Public sets such as the BOP datasets and Zivid or Photoneo sample scans
are candidates for local testing.

## Issues per tool

Each tool has its own issue, part of #10. The status of the work is the issue's state: open, label
`in progress`, closed when the tool is Done.

| Tool | Issue |
| --- | --- |
| `vision.acquire` | #36 |
| `vision.arithmetic` | #37 |
| `vision.blob` | #38 |
| `vision.blur` | #39 |
| `vision.calibrate` | #40 |
| `vision.caliper` | #41 |
| `vision.compare` | #42 |
| `vision.convert` | #43 |
| `vision.convolve` | #44 |
| `vision.crop` | #45 |
| `vision.edge-points` | #46 |
| `vision.equalize` | #47 |
| `vision.find-circle` | #48 |
| `vision.find-line` | #49 |
| `vision.fit` | #50 |
| `vision.fixture` | #51 |
| `vision.golden-compare` | #52 |
| `vision.id` | #53 |
| `vision.log` | #21 |
| `vision.logic` | #54 |
| `vision.math` | #55 |
| `vision.morphology` | #56 |
| `vision.pattern-match` | #57 |
| `vision.pattern-match-edge` | #58 |
| `vision.pixel-map` | #59 |
| `vision.region` | #60 |
| `vision.region-stats` | #61 |
| `vision.resize` | #62 |
| `vision.rotate` | #63 |
| `vision.sobel` | #64 |
| `vision.threshold` | #65 |
| `vision.transform` | #66 |
| `vision.polar-unwrap` | #67 |
| `vision.color-threshold` | #68 |
| `vision.color-match` | #69 |
| `vision.flaw-detection` | #70 |
| `vision.ocr-classic` | #71 |
| `vision.classify` | #72 |
| `vision.segment` | #73 |
| `vision.ocr` | #74 |
| `vision.locate-deep` | #75 |
| `vision.anomaly` | #76 |
| `vision.3d` | #77 |
| `vision.custom-filter` | #78 |
| `vision.draw` | #79 |
| `vision.render-overlay` | #80 |
