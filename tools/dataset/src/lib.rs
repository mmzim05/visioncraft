//! Dataset: adds the pictures that pass through it to the image library of the runtime.
//!
//! The library is a folder of images with tags (see the `dataset` crate and the Dataset pane of
//! the studio). With `capture` on, every scan saves its image; with it off, the image is saved
//! only on scans where the optional input `save` is true. The same picture is stored once.

use std::sync::Arc;

use tool_api::{
    Descriptor, Environment, FnTool, ParamSpec, Params, PortSpec, PortType, SheetCell, Tool,
    ToolError, ToolOutput, Value, Values,
};

/// The tool id.
pub const ID: &str = "vision.dataset";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Dataset".to_owned(),
        category: "Logging".to_owned(),
        keywords: [
            "images", "gallery", "capture", "save", "library", "training",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::required("image", PortType::Image),
            PortSpec::optional("save", PortType::Bool),
        ],
        outputs: vec![PortSpec::required("saved", PortType::Bool)],
        params: vec![
            ParamSpec::flag("capture", "Save every image", true),
            ParamSpec::text("folder", "Folder in the library", ""),
            ParamSpec::text("source", "Name kept with each picture", "dataset node"),
        ],
        sheet: vec![SheetCell {
            output: "saved".to_owned(),
            label: "Saved".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog: "First version. Saves the image as a PNG in the image library of the runtime \
                    (the folder dataset in its data folder, and the Dataset pane of the studio \
                    shows the project's own library). With capture on every scan saves its \
                    image; with it off only a scan whose optional input save is true does. The \
                    same picture is stored once. 8-bit mono and colour pictures."
            .to_owned(),
    }
}

fn run(
    inputs: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    let save = params.flag("capture")?
        || match inputs.get("save") {
            Some(_) => inputs.flag("save")?,
            None => false,
        };
    if save {
        let image = inputs.image("image")?;
        let rgb = vision_toolkit::to_rgb8(image)?;
        let mut png = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut png),
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|error| ToolError::Failed(format!("cannot encode the picture: {error}")))?;
        environment.store_picture(&png, params.text("folder")?, params.text("source")?)?;
    }
    Ok(ToolOutput {
        values: Values::new().with("saved", Value::Bool(save)),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register. It writes on every scan, so the executor never reuses a result.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::with_devices(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use parking_lot::Mutex;
    use tool_api::{Image, Layout, ParamValue, execute_in};

    use super::*;

    /// Remembers the pictures it is given as `(folder, source, png length)`.
    #[derive(Default)]
    struct Library(Mutex<Vec<(String, String, usize)>>);

    impl Environment for Library {
        fn grab(&self, device: &str, _: &Params) -> Result<Image, ToolError> {
            Err(ToolError::Failed(format!("no camera {device}")))
        }

        fn store_picture(&self, png: &[u8], folder: &str, source: &str) -> Result<(), ToolError> {
            self.0
                .lock()
                .push((folder.to_owned(), source.to_owned(), png.len()));
            Ok(())
        }
    }

    fn picture() -> Result<Value, ToolError> {
        Ok(Value::Image(Image::from_u8(
            4,
            2,
            Layout::Mono,
            vec![0, 50, 100, 150, 200, 250, 10, 20],
        )?))
    }

    #[test]
    fn capture_saves_every_image_and_a_save_signal_saves_only_when_capture_is_off()
    -> Result<(), ToolError> {
        let library = Library::default();
        let inputs = Values::new().with("image", picture()?);
        let on = Params::new().with("folder", ParamValue::Text("line 1".to_owned()));
        let out = execute_in(tool().as_ref(), &inputs, &on, &library)?;
        assert_eq!(out.values.get("saved"), Some(&Value::Bool(true)));
        assert_eq!(library.0.lock().len(), 1);
        assert_eq!(library.0.lock()[0].0, "line 1");
        assert_eq!(library.0.lock()[0].1, "dataset node");

        let off = Params::new().with("capture", ParamValue::Bool(false));
        let out = execute_in(tool().as_ref(), &inputs, &off, &library)?;
        assert_eq!(out.values.get("saved"), Some(&Value::Bool(false)));
        assert_eq!(
            library.0.lock().len(),
            1,
            "nothing saved without capture or save"
        );

        let signal = Values::new()
            .with("image", picture()?)
            .with("save", Value::Bool(true));
        execute_in(tool().as_ref(), &signal, &off, &library)?;
        assert_eq!(library.0.lock().len(), 2);
        Ok(())
    }

    #[test]
    fn a_runtime_without_a_library_makes_the_node_fail_with_a_reason() -> Result<(), ToolError> {
        let inputs = Values::new().with("image", picture()?);
        let failed = tool_api::execute(tool().as_ref(), &inputs, &Params::new());
        assert!(failed.is_err_and(|error| error.to_string().contains("image library")));
        Ok(())
    }
}
