use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tool_api::{Environment, Value, Values};

use wgpu::util::DeviceExt;

use crate::{GpuError, KernelBundle};

/// Which adapter to ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preference {
    /// The fastest adapter: a discrete GPU, then an integrated one.
    Fastest,
    /// The software adapter (lavapipe). Slow, but the same on every machine: tests use it.
    Software,
}

/// The GPU: adapter, device, queue and a cache of compiled kernels. Cloning shares them.
#[derive(Clone)]
pub struct Gpu {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    info: Arc<wgpu::AdapterInfo>,
    pipelines: Arc<Mutex<HashMap<String, wgpu::ComputePipeline>>>,
    bundle: Arc<Mutex<Option<Arc<KernelBundle>>>>,
    errors: Arc<Mutex<Vec<String>>>,
    log: Arc<Mutex<Vec<String>>>,
}

/// Invocations per workgroup in every one-dimensional kernel.
pub(crate) const WORKGROUP: u32 = 64;

impl Gpu {
    /// Opens an adapter and a device.
    ///
    /// # Errors
    ///
    /// [`GpuError::NoAdapter`] when there is no usable adapter, or [`GpuError::Device`] when
    /// the adapter refuses to open.
    pub fn new(preference: Preference) -> Result<Self, GpuError> {
        pollster::block_on(Self::open(preference))
    }

    async fn open(preference: Preference) -> Result<Self, GpuError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: preference == Preference::Software,
                compatible_surface: None,
                ..Default::default()
            })
            .await
            .map_err(|error| GpuError::NoAdapter(error.to_string()))?;
        let info = adapter.get_info();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("visioncraft"),
                required_limits: adapter.limits(),
                ..Default::default()
            })
            .await
            .map_err(|error| GpuError::Device(error.to_string()))?;
        // wgpu would panic on a validation error. Keep it instead, and report it as an error
        // the next time the result is read back.
        let errors = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::new(Mutex::new(Vec::new()));
        let (sink, record) = (Arc::clone(&errors), Arc::clone(&log));
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            let message = match &error {
                wgpu::Error::Validation { description, .. } => description.clone(),
                other => other.to_string(),
            };
            for list in [&sink, &record] {
                list.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(message.clone());
            }
        }));
        Ok(Self {
            device,
            queue,
            info: Arc::new(info),
            pipelines: Arc::new(Mutex::new(HashMap::new())),
            bundle: Arc::new(Mutex::new(None)),
            errors,
            log,
        })
    }

    /// The GPU of a runtime's environment, if it has one.
    #[must_use]
    pub fn from_environment(environment: &dyn Environment) -> Option<&Self> {
        environment.accelerator()?.downcast_ref::<Self>()
    }

    /// A GPU image as a value a tool can return: it stays on the GPU until something needs it
    /// in host memory.
    #[must_use]
    pub fn value(image: crate::GpuImage) -> Value {
        Value::Device(tool_api::DeviceValue::new(Arc::new(image)))
    }

    /// The image input `name` on this GPU: used in place when it is already here, uploaded when
    /// it is in host memory, or read back and uploaded when it is on another GPU.
    ///
    /// # Errors
    ///
    /// The input is missing or not an image, or the upload fails.
    pub fn input(
        &self,
        inputs: &Values,
        name: &str,
    ) -> Result<crate::GpuImage, tool_api::ToolError> {
        if let Some(device) = inputs.device_image(name)? {
            if let Some(image) = device.handle().as_any().downcast_ref::<crate::GpuImage>() {
                if image.gpu.is_same(self) {
                    return Ok(image.clone());
                }
            }
        }
        Ok(self.upload(inputs.image(name)?)?)
    }

    /// Runs WGSL text as a kernel on the buffers of images, for a test of error handling.
    #[cfg(feature = "compile")]
    #[doc(hidden)]
    pub fn run_for_test(&self, name: &str, source: &str, images: &[&crate::GpuImage]) {
        let buffers: Vec<&wgpu::Buffer> = images.iter().map(|image| &*image.buffer).collect();
        let pipeline = self.make_pipeline(name, wgpu::ShaderSource::Wgsl(source.to_owned().into()));
        self.dispatch(name, &pipeline, &buffers, &[], 1);
    }

    /// Every error the GPU has reported since it was opened, kept even after it was returned
    /// to a caller. A tool that falls back to the CPU after a GPU error hides it; a test reads
    /// this to see that the GPU path really ran.
    #[must_use]
    pub fn error_log(&self) -> Vec<String> {
        self.log
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Takes the errors the GPU reported since the last check.
    ///
    /// # Errors
    ///
    /// [`GpuError::Device`] with the messages, when there were any.
    pub(crate) fn take_errors(&self) -> Result<(), GpuError> {
        let mut errors = self
            .errors
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if errors.is_empty() {
            return Ok(());
        }
        let message = errors.join("; ");
        errors.clear();
        Err(GpuError::Device(message))
    }

    /// Whether `other` is a clone of this GPU: the same device, so buffers can be shared.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.pipelines, &other.pipelines)
    }

    /// The adapter's name, such as `llvmpipe (LLVM 19.1.7, 256 bits)`.
    #[must_use]
    pub fn adapter_name(&self) -> &str {
        &self.info.name
    }

    /// Whether the adapter is a CPU emulation, not a real GPU.
    #[must_use]
    pub fn is_software(&self) -> bool {
        self.info.device_type == wgpu::DeviceType::Cpu
    }

    /// The most bytes one storage buffer may hold.
    #[must_use]
    pub fn max_buffer_bytes(&self) -> u64 {
        self.device.limits().max_storage_buffer_binding_size
    }

    /// Loads the kernels the studio compiled for a job. From now on every kernel comes from the
    /// bundle, never from WGSL text, and a kernel the bundle lacks is an error.
    pub fn load_kernels(&self, bundle: KernelBundle) {
        *self
            .bundle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(bundle));
        self.pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// Makes every kernel ready: creates all the pipelines now, so that no scan has to. A runtime
    /// calls this when it activates a package, with the package's kernels loaded.
    ///
    /// # Errors
    ///
    /// [`GpuError::Device`] with what the graphics driver reported, or [`GpuError::Invalid`] when
    /// there are no kernels to prepare.
    pub fn prepare(&self) -> Result<(), GpuError> {
        let names: Vec<String> = match &*self
            .bundle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            Some(bundle) => bundle.names().map(str::to_owned).collect(),
            #[cfg(feature = "compile")]
            None => crate::kernels::sources()
                .into_iter()
                .map(|(name, _)| name.to_owned())
                .collect(),
            #[cfg(not(feature = "compile"))]
            None => Vec::new(),
        };
        if names.is_empty() {
            return Err(GpuError::Invalid("no kernels are loaded".to_owned()));
        }
        for name in &names {
            self.pipeline(name);
        }
        self.take_errors()
    }

    /// Records an error as if the GPU had reported it.
    fn report(&self, message: String) {
        for list in [&self.errors, &self.log] {
            list.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(message.clone());
        }
    }

    /// Runs the kernel `name` (entry point `main`) once per workgroup of a grid.
    ///
    /// `buffers` bind at `@group(0) @binding(0..)` in order, then `params` (if not empty) as a
    /// uniform at the next binding. `invocations` is how many threads the kernel needs: it is
    /// rounded up to whole workgroups, and the grid is two-dimensional when one dimension would
    /// be too long, so the kernel must use `gid.y * (num_workgroups.x * 64u) + gid.x` as its
    /// index and check it against its own bound.
    pub(crate) fn run(
        &self,
        name: &str,
        buffers: &[&wgpu::Buffer],
        params: &[u8],
        invocations: u64,
    ) {
        if let Some(pipeline) = self.pipeline(name) {
            self.dispatch(name, &pipeline, buffers, params, invocations);
        }
    }

    fn dispatch(
        &self,
        name: &str,
        pipeline: &wgpu::ComputePipeline,
        buffers: &[&wgpu::Buffer],
        params: &[u8],
        invocations: u64,
    ) {
        let layout = pipeline.get_bind_group_layout(0);
        let uniform = (!params.is_empty()).then(|| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(name),
                    contents: params,
                    usage: wgpu::BufferUsages::UNIFORM,
                })
        });
        let mut entries: Vec<wgpu::BindGroupEntry<'_>> = buffers
            .iter()
            .enumerate()
            .map(|(index, buffer)| wgpu::BindGroupEntry {
                binding: index as u32,
                resource: buffer.as_entire_binding(),
            })
            .collect();
        if let Some(uniform) = &uniform {
            entries.push(wgpu::BindGroupEntry {
                binding: buffers.len() as u32,
                resource: uniform.as_entire_binding(),
            });
        }
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(name),
            layout: &layout,
            entries: &entries,
        });
        let groups = invocations.div_ceil(u64::from(WORKGROUP)).max(1);
        let across = groups.min(4096) as u32;
        let down = groups.div_ceil(u64::from(across)) as u32;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some(name) });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(name),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(across, down, 1);
        }
        self.queue.submit([encoder.finish()]);
    }

    /// The compiled pipeline of a kernel, made on first use: from the loaded bundle if there is
    /// one, else from the WGSL text (only when built with the `compile` feature).
    fn pipeline(&self, name: &str) -> Option<wgpu::ComputePipeline> {
        let mut cache = self
            .pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(found) = cache.get(name) {
            return Some(found.clone());
        }
        let source = match self.shader_source(name) {
            Ok(source) => source,
            Err(error) => {
                self.report(error.to_string());
                return None;
            }
        };
        let pipeline = self.make_pipeline(name, source);
        cache.insert(name.to_owned(), pipeline.clone());
        Some(pipeline)
    }

    fn make_pipeline(
        &self,
        name: &str,
        source: wgpu::ShaderSource<'static>,
    ) -> wgpu::ComputePipeline {
        let module = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(name),
                source,
            });
        self.device
            .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: None,
                module: &module,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            })
    }

    fn shader_source(&self, name: &str) -> Result<wgpu::ShaderSource<'static>, GpuError> {
        let loaded = self
            .bundle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(bundle) = loaded {
            return bundle
                .module(name)
                .map(|module| wgpu::ShaderSource::Naga(std::borrow::Cow::Owned(module.clone())))
                .ok_or_else(|| {
                    GpuError::Invalid(format!("the kernel '{name}' is not in the kernel bundle"))
                });
        }
        #[cfg(feature = "compile")]
        {
            crate::kernels::wgsl(name)
                .map(|source| wgpu::ShaderSource::Wgsl(source.into()))
                .ok_or_else(|| GpuError::Invalid(format!("there is no kernel '{name}'")))
        }
        #[cfg(not(feature = "compile"))]
        {
            Err(GpuError::Invalid(format!(
                "the kernel '{name}' cannot be built: no kernel bundle is loaded"
            )))
        }
    }
}
