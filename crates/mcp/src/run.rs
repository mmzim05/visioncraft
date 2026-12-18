//! Running the program on this machine, so an agent can check its own work.
//!
//! A runtime is opened on first use with the pictures of a folder behind the camera named `cam`
//! (what the Acquire tool's default device and the studio's test pictures use), the project is
//! packaged with its compiled GPU kernels and activated, and one scan runs. The result is the
//! status and the outputs of every node, the tag values, and the last image as a PNG.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use devices::CameraConfig;
use driver_api::DriverRegistry;
use package::PackageBuilder;
use runtime::{GpuChoice, Runtime, RuntimeConfig};
use serde_json::{Value, json};
use tool_api::{ParamValue, Params, Registry};
use vision_gpu::{BUNDLE_PATH, KernelBundle};
use visioncore::Job;

/// The name programs use for the camera of a local run.
pub const CAMERA: &str = "cam";

/// A runtime of this machine and what it runs.
pub struct Local {
    runtime: Runtime,
    pictures: PathBuf,
    deployed: Option<Job>,
}

fn camera(pictures: &Path) -> BTreeMap<String, CameraConfig> {
    BTreeMap::from([(
        CAMERA.to_owned(),
        CameraConfig {
            driver: driver_file_camera::ID.to_owned(),
            version: 1,
            config: Params::new().with(
                "path",
                ParamValue::Text(pictures.to_string_lossy().into_owned()),
            ),
        },
    )])
}

impl Local {
    /// Opens a runtime that grabs from the pictures in `pictures`, in `data_dir`. The fastest GPU
    /// is used, and the software adapter when there is none.
    ///
    /// # Errors
    ///
    /// The runtime could not open.
    pub fn open(tools: Registry, pictures: &Path, data_dir: PathBuf) -> Result<Self, String> {
        let mut drivers = DriverRegistry::new();
        visiondrivers::register_all(&mut drivers).map_err(|error| error.to_string())?;
        let mut last = String::new();
        for gpu in [GpuChoice::Fastest, GpuChoice::Software] {
            let mut config = RuntimeConfig::new(data_dir.clone());
            config.gpu = gpu;
            config.cameras = camera(pictures);
            match Runtime::open(config, tools.clone(), &drivers) {
                Ok(runtime) => {
                    return Ok(Self {
                        runtime,
                        pictures: pictures.to_owned(),
                        deployed: None,
                    });
                }
                Err(error) => last = error.to_string(),
            }
        }
        Err(last)
    }

    /// The folder the camera reads.
    #[must_use]
    pub fn pictures(&self) -> &Path {
        &self.pictures
    }

    /// Runs one scan of `job` and says what happened.
    ///
    /// # Errors
    ///
    /// The package could not be built or activated, or the scan could not run.
    pub fn run_once(&mut self, job: &Job) -> Result<Value, String> {
        if self.deployed.as_ref() != Some(job) {
            let mut builder = PackageBuilder::new();
            builder.add_job(job).map_err(|error| error.to_string())?;
            let kernels = KernelBundle::compile()
                .and_then(|bundle| bundle.to_bytes())
                .map_err(|error| error.to_string())?;
            builder
                .add_file(BUNDLE_PATH, kernels)
                .map_err(|error| error.to_string())?;
            let (manifest, objects) = builder.build();
            let id = self
                .runtime
                .store()
                .add_package(&manifest, &objects)
                .map_err(|error| error.to_string())?;
            self.runtime
                .activate_package(&id)
                .map_err(|error| error.to_string())?;
            self.deployed = Some(job.clone());
        }
        let report = self.runtime.scan_now().map_err(|error| error.to_string())?;
        let names = self.runtime.tag_names();
        let tags: BTreeMap<String, String> = self
            .runtime
            .tags()
            .into_iter()
            .map(|(id, value)| {
                (
                    names.get(&id).cloned().unwrap_or_else(|| id.to_string()),
                    value.summary(),
                )
            })
            .collect();
        let nodes: Vec<Value> = report
            .nodes
            .iter()
            .map(|node| {
                json!({
                    "name": node.name,
                    "status": format!("{:?}", node.status),
                    "ms": node.duration.as_secs_f64() * 1000.0,
                    "cached": node.cached,
                    "outputs": node.shown,
                })
            })
            .collect();
        Ok(json!({
            "scan": report.number,
            "ms": report.duration.as_secs_f64() * 1000.0,
            "failed_nodes": report.failed_nodes,
            "first_failure": report.first_failure.map(|(node, message)| json!({"node": node, "message": message})),
            "nodes": nodes,
            "tags": tags,
        }))
    }

    /// Writes a tag value of the program that runs.
    ///
    /// # Errors
    ///
    /// The runtime refused the value.
    pub fn set_tag(&self, id: visioncore::TagId, value: tool_api::Value) -> Result<(), String> {
        self.runtime
            .set_tag(id, value)
            .map_err(|error| error.to_string())
    }

    /// The last image of the last scan, as PNG bytes.
    ///
    /// # Errors
    ///
    /// No scan made an image, or it could not be read or encoded.
    pub fn last_image_png(&self) -> Result<Vec<u8>, String> {
        let frame = self
            .runtime
            .last_frame()
            .ok_or("no scan has made an image yet: run_once first")?;
        let image = frame.image().map_err(|error| error.to_string())?;
        let rgb = vision_toolkit::to_rgb8(image).map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut bytes),
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|error| error.to_string())?;
        Ok(bytes)
    }
}
