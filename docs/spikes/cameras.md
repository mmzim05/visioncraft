# Spike: GigE Vision and USB3 Vision cameras (issue #4)

Date: 2026-12-07. Result: **go, with `viva-genicam`** for both camera types. GigE first.
USB3 Vision is the weaker half and has a fallback.

No camera was available. The check ran the library's fake GigE camera on the loopback
interface on this machine, plus a read of the crates, their repositories and their
list of known gaps.

## Candidates

| Crate | Transport | Language | License | State |
| --- | --- | --- | --- | --- |
| `viva-genicam` 0.13.1 (`viva-gige`, `viva-u3v`) | GigE Vision and USB3 Vision | Pure Rust (`nusb` for USB) | MIT | Active. Repository started 2025-11, pushed 2026-12-07, 14 stars. Pre-1.0. |
| `cameleon` 0.1.14 | USB3 Vision only (GigE planned) | Rust, needs C `libusb` | MPL-2.0 | Last release 2024-12, repository commits to 2026-04. |
| `telegenic` 2.1.1 | GenICam | Pure Rust | Apache-2.0 | Created 2026-06. Not evaluated further. |
| `aravis` 0.11.1 | GigE Vision and USB3 Vision | Bindings to the C library Aravis | BSD-2-Clause (Aravis is LGPL) | Mature, 207k downloads. Needs C libraries. |
| `aravis-port` 0.4.0 | GigE Vision | Pure Rust | MIT or Apache-2.0 | 36 downloads. Too young. |

## What was checked on `viva-genicam`

- The fake-camera example ran on this machine: discovery over GVCP, connect, GenApi XML
  (features read and written), 5 frames streamed over GVSP as 320x480 Mono8, chunk data
  (timestamp, exposure, frame id) and camera events all worked.
- The library includes fake cameras (`viva-fake-gige`, `viva-fake-u3v`), so drivers can
  be tested in CI without hardware. The fake cameras are not published on crates.io.
  Use them as a git dependency, or copy the approach, and allow the git source in
  `deny.toml` for dev dependencies only.
- Pixel formats come from the `viva-pfnc` crate and are read through the camera's own
  GenApi XML. Trigger modes are GenApi features, and action commands give synchronized
  acquisition. I did not list the supported pixel formats here: check them against
  VisionCraft's formats (mono, RGB, Bayer, 8 and 16 bit) when writing the driver.
- Real cameras: GigE has run on cameras from several vendors (Allied Vision, Basler and
  another) on Linux, Windows and macOS. USB3 Vision has streamed on one camera
  (MATRIX VISION, macOS and Windows). Streaming USB3 Vision on Linux and on other
  vendors' cameras has not been reported.
- Open gaps in its own list (issue 191 of that repository): JPEG, multi-part and GenDC
  payloads are counted but not assembled, and some GigE edge cases are untested.
- Unsafe code sits in `viva-gige/src/nic.rs` and `viva-u3v/src/usb.rs`. That is
  dependency code and does not affect the workspace rule for our own crates.

## Risks

- Young project with one maintainer, and its README says Claude Code writes much of it.
  The API still changes between releases. Pin exact versions and keep it behind the
  driver contract (#13), so replacing it touches one crate.
- USB3 Vision on Linux is the least proven path.
- A GigE camera on a laptop needs network setup (jumbo frames, receive buffer size,
  firewall for UDP 3956). Document it.

## Plan

1. **GigE Vision first.** The driver crate wraps `viva-genicam`, exposes the acquire
   descriptor (settings schema from the camera's GenApi features), and converts frames
   to the `tool-api` image. Test it against the fake GigE camera in CI.
2. **USB3 Vision second**, behind the same driver contract, with `viva-u3v` and the fake
   USB3 camera. Test on a real USB3 Vision camera on Linux as soon as one is available.
   If `viva-u3v` fails there, fall back to `cameleon` (MPL-2.0, needs `libusb`) for
   USB3 Vision only.
3. **Fallback for everything:** `aravis` bindings, which are mature but need the C library
   and break the pure-Rust goal. Use only if both Rust options fail.
4. Get at least one real GigE camera and one real USB3 Vision camera before calling the
   drivers done. Ask the user which cameras they own.
