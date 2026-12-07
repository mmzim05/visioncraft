# Spike: Burn training, crops and edge learning (issue #5)

Date: 2026-12-07. Result: **go, with Burn 0.22 on Vulkan**, for classify, segment and
anomaly nodes. **Conditional go for OCR**: the pieces exist, but no OCR model was trained.

The demo is in `spikes/burn/` (its own Cargo project). Run `cargo run --release` in that
folder. It uses `#![forbid(unsafe_code)]`.

## What was tested

A three-layer fully convolutional classifier (convolutions, global average pooling, one
linear layer) trained on synthetic images: noise, plus a bright blob in the positive class.
Every training step used a different crop size (32, 48, 64, 96 and 128 pixels), batch of 32.

| Check | Result |
| --- | --- |
| Training on Vulkan | 300 steps in 6.8 s, 44 steps per second. This includes shader compilation, and the machine has an RTX 4080 SUPER. The adapter name was not printed. |
| Training on the CPU (Burn's pure-Rust `flex` backend) | 6.7 steps per second, about 7 times slower. |
| Variable crop sizes | Works. The same model, trained on 32 to 128 pixel crops, scored 1.00 on 24, 64, 160 and 256 pixel crops. The task is easy, so this shows the shape handling works, not model quality. |
| Unsafe code | None in the spike. |
| API | Burn 0.22 changed it: tensors have no backend type parameter, and the backend comes from a `Device` (`Device::vulkan(..)`, `Device::flex()`, `device.autodiff()`). Older examples and guides do not compile. The deprecated `ndarray` backend is replaced by `flex`. |

Only the 300-step run was measured, on synthetic data and one GPU. Real training speed
depends on image size, model size and data loading, and must be measured again with the
real models in #23.

## Edge learning: pretrained feature extractor

Loading pretrained weights was **not tested**. `burn-store` reads SafeTensors and PyTorch
files and renames or transposes weights automatically. Candidates, in order:

1. **A ResNet-18 or MobileNetV3-style convolutional network.** Fully convolutional, so
   variable crops and global pooling come for free, and it is small. The architecture
   code in torchvision is BSD-3-Clause. **The weights need a licence check**: they were
   trained on ImageNet, whose terms are unclear for commercial use. Check the exact
   weight file before shipping it.
2. **DINOv2 ViT-S/14.** The official repository states the code and weights are
   Apache-2.0. A vision transformer needs input sizes that are multiples of 14 and
   position-embedding interpolation, and it is heavier. Third-party re-hosts of the
   weights carry their own licence labels, so take the weights from the official source.

The weight licence, and the training-data licence behind it, must be recorded in the
model card before any weights ship (this is already in the plan under "Parked and open").

## First model architectures

- **Classify, Edge mode:** frozen pretrained convolutional backbone, global average
  pooling, then a nearest-neighbour or small linear head trained on the user's crops.
  Training takes seconds, which suits "edge learning" on the PC.
- **Classify and segment, Deep mode:** the spike's family: a small fully convolutional net
  with global pooling for classify, and the same net without pooling (per-pixel output)
  for segment. Trained from scratch or fine-tuned from the backbone.
- **Anomaly:** frozen backbone features of defect-free crops stored as a memory bank, and
  the distance to the nearest stored feature as the score (PatchCore-style). Needs a
  nearest-neighbour search on the feature vectors, which is not yet prototyped.
- **OCR:** convolutional backbone, the height collapsed to one row, a per-column
  character classifier and CTC loss. Burn ships a CTC loss (`burn::nn::loss::ctc`).
  Feasible on paper. Not trained here, so check accuracy on a synthetic text set
  (TextRecognitionDataGenerator, as in DESIGN.md) in #23 before relying on it.

## Risks

- Burn 0.22 is a young API that changes between releases. Pin the version.
- Training speed on modest hardware (no discrete GPU) is unproven. The CPU path is
  about 7 times slower on the toy model.
- Weight licences (above).

## Decision

Use Burn 0.22 on Vulkan for training and inference, with the CPU backend as a slow
fallback. Build classify first, then segment, anomaly and OCR in #23.
