//! Spike: train a small fully convolutional classifier with global pooling on
//! variable crop sizes, and time it on the Vulkan backend and on the CPU.
#![forbid(unsafe_code)]

use std::time::Instant;

use burn::nn::conv::{Conv2d, Conv2dConfig};
use burn::nn::loss::CrossEntropyLossConfig;
use burn::nn::pool::{AdaptiveAvgPool2d, AdaptiveAvgPool2dConfig};
use burn::nn::{Linear, LinearConfig, PaddingConfig2d, Relu};
use burn::optim::{AdamConfig, GradientsParams};
use burn::prelude::*;
use burn::tensor::Distribution;

#[derive(Module, Debug)]
struct Net {
    conv1: Conv2d,
    conv2: Conv2d,
    conv3: Conv2d,
    pool: AdaptiveAvgPool2d,
    head: Linear,
    relu: Relu,
}

impl Net {
    fn new(device: &Device) -> Self {
        let conv = |input, output, stride| {
            Conv2dConfig::new([input, output], [3, 3])
                .with_stride([stride, stride])
                .with_padding(PaddingConfig2d::Same)
                .init(device)
        };
        Self {
            conv1: conv(1, 16, 1),
            conv2: conv(16, 32, 2),
            conv3: conv(32, 64, 2),
            pool: AdaptiveAvgPool2dConfig::new([1, 1]).init(),
            head: LinearConfig::new(64, 2).init(device),
            relu: Relu::new(),
        }
    }

    /// Works for any input size: global average pooling removes the size.
    fn forward(&self, images: Tensor<4>) -> Tensor<2> {
        let x = self.relu.forward(self.conv1.forward(images));
        let x = self.relu.forward(self.conv2.forward(x));
        let x = self.relu.forward(self.conv3.forward(x));
        let [batch, channels, _, _] = x.dims();
        self.head
            .forward(self.pool.forward(x).reshape([batch, channels]))
    }
}

/// Noise, plus a bright blob at a random position in the positive class.
fn batch(size: usize, count: usize, device: &Device) -> (Tensor<4>, Tensor<1, Int>) {
    let noise = Tensor::<4>::random(
        [count, 1, size, size],
        Distribution::Normal(0.0, 0.3),
        device,
    );
    let labels = Tensor::<1>::random([count], Distribution::Uniform(0.0, 1.0), device)
        .greater_elem(0.5)
        .float();
    let centers =
        Tensor::<2>::random([count, 2], Distribution::Uniform(0.2, 0.8), device) * size as f64;
    let axis = Tensor::<1, Int>::arange(0..size as i64, device).float();
    let xs = axis.clone().reshape([1, 1, 1, size]);
    let ys = axis.reshape([1, 1, size, 1]);
    let cx = centers
        .clone()
        .slice([0..count, 0..1])
        .reshape([count, 1, 1, 1]);
    let cy = centers.slice([0..count, 1..2]).reshape([count, 1, 1, 1]);
    let sigma = size as f64 * 0.08;
    let distance = (xs - cx).powi_scalar(2) + (ys - cy).powi_scalar(2);
    let bump = (distance / (-2.0 * sigma * sigma)).exp();
    let images = noise + bump * labels.clone().reshape([count, 1, 1, 1]) * 2.0;
    (images, labels.int())
}

fn accuracy(net: &Net, size: usize, device: &Device) -> f64 {
    let (images, labels) = batch(size, 256, device);
    let predicted = net.forward(images).argmax(1).reshape([256]);
    predicted.equal(labels).float().mean().into_scalar::<f32>() as f64
}

fn run(name: &str, steps: usize, device: &Device) {
    let device = device.clone().autodiff();
    let mut net = Net::new(&device);
    let mut optimizer = AdamConfig::new().init();
    let loss_fn = CrossEntropyLossConfig::new().init(&device);
    let sizes = [32usize, 48, 64, 96, 128];
    let started = Instant::now();
    let mut last_loss = 0.0;
    for step in 0..steps {
        // A different crop size every step: no fixed input size.
        let size = sizes[step % sizes.len()];
        let (images, labels) = batch(size, 32, &device);
        let loss = loss_fn.forward(net.forward(images), labels);
        last_loss = loss.clone().into_scalar::<f32>() as f64;
        let grads = GradientsParams::from_grads(loss.backward(), &net);
        net = optimizer.step(1e-3, net, grads);
    }
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "{name}: {steps} steps in {seconds:.1} s = {:.1} steps/s, last loss {last_loss:.3}",
        steps as f64 / seconds
    );
    for size in [24usize, 64, 160, 256] {
        println!(
            "  accuracy on {size}x{size} crops: {:.2}",
            accuracy(&net, size, &device)
        );
    }
}

fn main() {
    let steps = std::env::args()
        .nth(1)
        .and_then(|arg| arg.parse().ok())
        .unwrap_or(300);
    run("vulkan", steps, &Device::vulkan(Default::default()));
    run("flex (CPU)", steps / 6, &Device::flex());
}
