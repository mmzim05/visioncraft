# VisionCraft tool list and status

This is the running list of tools and how far each one has come. Update it in the
same commit that changes a tool's status. The tiers are defined in
[DESIGN.md](DESIGN.md). Requested tools are added at the end of the order of work in
[PLAN.md](PLAN.md) and need extensive testing before they count as done.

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
| Acquire | Planned | Camera settings from the driver's schema |
| Convert (format and layout) | Planned | |
| Crop | Planned | |
| Resize | Planned | |
| Rotate and flip | Planned | |
| Blur and sharpen | Planned | |
| Convolve | Planned | |
| Morphology | Planned | |
| Threshold | Planned | |
| Image arithmetic | Planned | |
| Equalize | Planned | |
| Pixel map | Planned | |
| Sobel | Planned | |
| Regions and geometry | Planned | |
| Fixture | Planned | |
| Pattern match (correlation) | Planned | |
| Pattern match (edge-based) | Planned | PatMax-quality matching is a main risk |
| Caliper | Planned | |
| Edge points | Planned | |
| Find line | Planned | |
| Find circle | Planned | |
| Fit line, circle and ellipse | Planned | |
| Blob | Planned | |
| Region statistics | Planned | |
| Golden-template compare | Planned | |
| Point calibration | Planned | |
| ID (barcodes and 2D codes) | Planned | Uses `rxing` |
| Math, compare and logic | Planned | |

## Tier 2

| Tool | Status | Notes |
| --- | --- | --- |
| Polar unwrap | Planned | |
| Color threshold | Planned | |
| Color match | Planned | |
| Flaw detection | Planned | |
| Classic OCR and OCV | Planned | |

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
| Draw region, text, shape and image | Planned | |
| Render overlay | Planned | |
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
