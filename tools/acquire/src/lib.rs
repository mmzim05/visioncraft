//! Acquire: grabs an image from a camera of the runtime.

use std::collections::BTreeMap;
use std::sync::Arc;

use tool_api::{
    Descriptor, Environment, FnTool, ParamKind, ParamSpec, ParamValue, Params, PortSpec, PortType,
    Tool, ToolError, ToolOutput, Value, Values,
};

/// The tool id.
pub const ID: &str = "vision.acquire";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Acquire".to_owned(),
        category: "Acquire".to_owned(),
        keywords: [
            "camera",
            "grab",
            "capture",
            "snapshot",
            "image source",
            "trigger",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: Vec::new(),
        outputs: vec![PortSpec::required("image", PortType::Image)],
        params: vec![
            ParamSpec {
                name: "device".to_owned(),
                label: "Camera".to_owned(),
                kind: ParamKind::Text,
                default: ParamValue::Text("camera1".to_owned()),
            },
            ParamSpec {
                name: "settings".to_owned(),
                label: "Camera settings".to_owned(),
                kind: ParamKind::Settings,
                default: ParamValue::Map(BTreeMap::new()),
            },
        ],
        sheet: Vec::new(),
        changelog: "First version. The camera is named in the program and configured on the \
                    runtime. The settings come from the camera driver's own schema."
            .to_owned(),
    }
}

fn run(
    _: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    let image = environment.grab(params.text("device")?, &params.settings("settings")?)?;
    Ok(ToolOutput {
        values: Values::new().with("image", Value::Image(image)),
        overlay: Vec::new(),
    })
}

/// The tool, ready to register.
pub fn tool() -> Arc<dyn Tool> {
    Arc::new(FnTool::with_devices(descriptor(), run))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tool_api::{Image, Layout, execute, execute_in};

    use super::*;

    /// Hands out a 2 x 1 image and remembers what it was asked for.
    struct Fake(Mutex<Vec<(String, Params)>>);

    impl Environment for Fake {
        fn grab(&self, device: &str, settings: &Params) -> Result<Image, ToolError> {
            if let Ok(mut asked) = self.0.lock() {
                asked.push((device.to_owned(), settings.clone()));
            }
            Image::from_u8(2, 1, Layout::Mono, vec![7, 9])
        }
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn the_tool_asks_the_environment_for_the_named_camera() -> Result<(), ToolError> {
        let fake = Fake(Mutex::new(Vec::new()));
        let settings = ParamValue::Map(BTreeMap::from([(
            "gain".to_owned(),
            ParamValue::Number(3.0),
        )]));
        let params = Params::new()
            .with("device", ParamValue::Text("left".to_owned()))
            .with("settings", settings);
        let output = execute_in(tool().as_ref(), &Values::new(), &params, &fake)?;
        assert_eq!(output.values.image("image")?.data_u8(), Some(&[7u8, 9][..]));
        let asked = fake.0.lock().map(|asked| asked.clone()).unwrap_or_default();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].0, "left");
        assert_eq!(asked[0].1.number("gain")?, 3.0);
        Ok(())
    }

    #[test]
    fn without_devices_the_tool_fails() {
        assert!(execute(tool().as_ref(), &Values::new(), &Params::new()).is_err());
    }
}
