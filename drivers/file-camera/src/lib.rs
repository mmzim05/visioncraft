//! File camera: a "camera" that reads images from a file or a folder, one per grab.
//!
//! It makes a program testable without hardware, and it replays recorded images on a
//! runtime. In a folder the images come in name order, and the folder starts over at the end
//! unless `repeat` is off.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use driver_api::{Camera, CameraDriver, DeviceStatus, DriverDescriptor, DriverError};
use image::DynamicImage;
use tool_api::{Image, Layout, ParamKind, ParamSpec, ParamValue, Params};

/// The driver id.
pub const ID: &str = "vision.file-camera";

const EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "bmp", "tif", "tiff"];

fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        id: ID.to_owned(),
        version: 1,
        name: "File or folder".to_owned(),
        config: vec![
            ParamSpec {
                name: "path".to_owned(),
                label: "File or folder".to_owned(),
                kind: ParamKind::Text,
                default: ParamValue::Text(String::new()),
            },
            ParamSpec {
                name: "repeat".to_owned(),
                label: "Start over at the end".to_owned(),
                kind: ParamKind::Bool,
                default: ParamValue::Bool(true),
            },
        ],
        settings: vec![ParamSpec {
            name: "gray".to_owned(),
            label: "Convert to gray".to_owned(),
            kind: ParamKind::Bool,
            default: ParamValue::Bool(false),
        }],
        addresses: Vec::new(),
        changelog: "First version. PNG, JPEG, BMP and TIFF. Folders are read in name order."
            .to_owned(),
    }
}

struct FileCamera {
    files: Vec<PathBuf>,
    next: usize,
    repeat: bool,
}

fn images_in(path: &Path) -> Result<Vec<PathBuf>, DriverError> {
    if path.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }
    let entries = std::fs::read_dir(path)
        .map_err(|error| DriverError::Config(format!("{}: {error}", path.display())))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|file| {
            file.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
                })
        })
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(DriverError::Config(format!(
            "{} holds no images",
            path.display()
        )));
    }
    Ok(files)
}

fn convert(picture: DynamicImage, gray: bool) -> Result<Image, DriverError> {
    let (width, height) = (picture.width(), picture.height());
    let wrap = |result: Result<Image, tool_api::ToolError>| {
        result.map_err(|error| DriverError::Device(error.to_string()))
    };
    match picture {
        DynamicImage::ImageLuma8(data) => {
            wrap(Image::from_u8(width, height, Layout::Mono, data.into_raw()))
        }
        DynamicImage::ImageLuma16(data) => wrap(Image::from_u16(
            width,
            height,
            Layout::Mono,
            16,
            data.into_raw(),
        )),
        other if gray => wrap(Image::from_u8(
            width,
            height,
            Layout::Mono,
            other.to_luma8().into_raw(),
        )),
        DynamicImage::ImageRgba8(data) => {
            wrap(Image::from_u8(width, height, Layout::Rgba, data.into_raw()))
        }
        other => wrap(Image::from_u8(
            width,
            height,
            Layout::Rgb,
            other.to_rgb8().into_raw(),
        )),
    }
}

impl Camera for FileCamera {
    fn grab(&mut self, settings: &Params) -> Result<Image, DriverError> {
        if self.next >= self.files.len() {
            if !self.repeat {
                return Err(DriverError::Exhausted);
            }
            self.next = 0;
        }
        let file = &self.files[self.next];
        self.next += 1;
        let picture = image::open(file)
            .map_err(|error| DriverError::Device(format!("{}: {error}", file.display())))?;
        let gray = settings
            .flag("gray")
            .map_err(|error| DriverError::Config(error.to_string()))?;
        convert(picture, gray)
    }

    fn status(&self) -> DeviceStatus {
        match self.files.iter().find(|file| !file.exists()) {
            Some(missing) => DeviceStatus::Disconnected(format!("{} is gone", missing.display())),
            None => DeviceStatus::Connected,
        }
    }
}

struct FileCameraDriver {
    descriptor: DriverDescriptor,
}

impl CameraDriver for FileCameraDriver {
    fn descriptor(&self) -> &DriverDescriptor {
        &self.descriptor
    }

    fn open(&self, config: &Params) -> Result<Box<dyn Camera>, DriverError> {
        let wrong = |error: tool_api::ToolError| DriverError::Config(error.to_string());
        let path = config.text("path").map_err(wrong)?;
        if path.is_empty() {
            return Err(DriverError::Config("choose a file or a folder".to_owned()));
        }
        Ok(Box::new(FileCamera {
            files: images_in(Path::new(path))?,
            next: 0,
            repeat: config.flag("repeat").map_err(wrong)?,
        }))
    }
}

/// The driver, ready to register.
pub fn driver() -> Arc<dyn CameraDriver> {
    Arc::new(FileCameraDriver {
        descriptor: descriptor(),
    })
}

#[cfg(test)]
mod tests {
    use image::{GrayImage, Luma, RgbImage};

    use super::*;

    /// A folder of three generated pictures: 4x4 gray with values 10, 20 and 30.
    fn folder(name: &str) -> Result<PathBuf, image::ImageError> {
        let path = std::env::temp_dir().join(format!("file-camera-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)?;
        for (index, value) in [10u8, 20, 30].iter().enumerate() {
            GrayImage::from_pixel(4, 4, Luma([*value]))
                .save(path.join(format!("image{index}.png")))?;
        }
        std::fs::write(path.join("notes.txt"), "not an image")?;
        Ok(path)
    }

    fn open(path: &Path, repeat: bool) -> Result<Box<dyn Camera>, DriverError> {
        let config = Params::new()
            .with(
                "path",
                ParamValue::Text(path.to_string_lossy().into_owned()),
            )
            .with("repeat", ParamValue::Bool(repeat));
        let driver = driver();
        let resolved = config
            .resolve(&driver.descriptor().config)
            .map_err(|e| DriverError::Config(e.to_string()))?;
        driver.open(&resolved)
    }

    fn settings(gray: bool) -> Params {
        Params::new().with("gray", ParamValue::Bool(gray))
    }

    fn value(image: &Image) -> u8 {
        image.pixel_u8(0, 0).map_or(0, |pixel| pixel[0])
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn a_folder_is_read_in_name_order_and_starts_over() -> Result<(), Box<dyn std::error::Error>> {
        let path = folder("order")?;
        let mut camera = open(&path, true)?;
        let seen: Vec<u8> = (0..4)
            .map(|_| camera.grab(&settings(false)).map(|image| value(&image)))
            .collect::<Result<_, _>>()?;
        assert_eq!(seen, vec![10, 20, 30, 10]);
        assert_eq!(camera.status(), DeviceStatus::Connected);
        let _ = std::fs::remove_dir_all(&path);
        Ok(())
    }

    #[test]
    fn without_repeat_the_end_is_reported() -> Result<(), Box<dyn std::error::Error>> {
        let path = folder("end")?;
        let mut camera = open(&path, false)?;
        for _ in 0..3 {
            camera.grab(&settings(false))?;
        }
        assert_eq!(
            camera.grab(&settings(false)).err(),
            Some(DriverError::Exhausted)
        );
        let _ = std::fs::remove_dir_all(&path);
        Ok(())
    }

    #[test]
    fn color_pictures_stay_color_unless_gray_is_asked_for() -> Result<(), Box<dyn std::error::Error>>
    {
        let path =
            std::env::temp_dir().join(format!("file-camera-color-{}.png", std::process::id()));
        RgbImage::from_pixel(2, 2, image::Rgb([200, 100, 50])).save(&path)?;
        let mut camera = open(&path, true)?;
        assert_eq!(camera.grab(&settings(false))?.channels(), 3);
        assert_eq!(camera.grab(&settings(true))?.channels(), 1);
        let _ = std::fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn bad_configuration_is_refused() {
        assert!(matches!(
            open(Path::new(""), true).err(),
            Some(DriverError::Config(_))
        ));
        assert!(matches!(
            open(Path::new("/definitely/not/here"), true).err(),
            Some(DriverError::Config(_))
        ));
        let empty = std::env::temp_dir().join(format!("file-camera-empty-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&empty);
        assert!(matches!(
            open(&empty, true).err(),
            Some(DriverError::Config(_))
        ));
        let _ = std::fs::remove_dir_all(&empty);
    }
}
