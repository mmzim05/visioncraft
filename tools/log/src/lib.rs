//! Log: writes a line of text to a log file of the runtime, or sends it to a syslog server.
//!
//! The node names the file. The runtime decides where its log folder is and how big a file may
//! get, so a program cannot write anywhere else. Every line starts with the UTC time.

use std::sync::Arc;

use tool_api::{
    Descriptor, Environment, FnTool, ParamSpec, Params, PortSpec, PortType, SheetCell, Tool,
    ToolError, ToolOutput, Value, Values,
};

/// The tool id.
pub const ID: &str = "vision.log";

fn descriptor() -> Descriptor {
    Descriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Log".to_owned(),
        category: "Logging".to_owned(),
        keywords: [
            "write", "file", "record", "history", "audit", "text", "append",
        ]
        .map(str::to_owned)
        .to_vec(),
        inputs: vec![
            PortSpec::required("message", PortType::Text),
            PortSpec::optional("write", PortType::Bool),
        ],
        outputs: vec![PortSpec::required("written", PortType::Bool)],
        params: vec![
            ParamSpec::choice("destination", "Destination", &["file", "syslog"], "file"),
            ParamSpec::text("file", "File in the log folder", "visioncraft.log"),
            ParamSpec::text(
                "syslog_server",
                "Syslog server (host or host:port, UDP, default port 514)",
                "",
            ),
            ParamSpec::choice(
                "severity",
                "Syslog severity",
                &[
                    "emergency",
                    "alert",
                    "critical",
                    "error",
                    "warning",
                    "notice",
                    "info",
                    "debug",
                ],
                "info",
            ),
        ],
        sheet: vec![SheetCell {
            output: "written".to_owned(),
            label: "Logged".to_owned(),
            dx: 1,
            dy: 0,
        }],
        changelog: "First version. Appends the message and the UTC time to a file in the \
                    runtime's log folder on every scan, or only on scans where the optional \
                    input write is true. The file name is relative to the log folder and may \
                    have subfolders. A full file is renamed to name.1 and a new one starts. With \
                    the destination syslog the message is sent instead as an RFC 5424 datagram \
                    (facility local0, app visioncraft) to the syslog server over UDP, with \
                    the chosen severity."
            .to_owned(),
    }
}

/// The syslog severity number of a severity name.
fn severity(name: &str) -> Result<u8, ToolError> {
    [
        "emergency",
        "alert",
        "critical",
        "error",
        "warning",
        "notice",
        "info",
        "debug",
    ]
    .iter()
    .position(|known| *known == name)
    .and_then(|number| u8::try_from(number).ok())
    .ok_or_else(|| ToolError::Failed(format!("'{name}' is not a syslog severity")))
}

fn run(
    inputs: &Values,
    params: &Params,
    environment: &dyn Environment,
) -> Result<ToolOutput, ToolError> {
    let write = match inputs.get("write") {
        Some(_) => inputs.flag("write")?,
        None => true,
    };
    if write {
        let message = inputs.text("message")?;
        if params.text("destination")? == "syslog" {
            let server = params.text("syslog_server")?.trim();
            if server.is_empty() {
                return Err(ToolError::Failed(
                    "the destination is syslog, so a syslog server is needed".to_owned(),
                ));
            }
            environment.log_syslog(server, severity(params.text("severity")?)?, message)?;
        } else {
            environment.log_line(params.text("file")?, message)?;
        }
    }
    Ok(ToolOutput {
        values: Values::new().with("written", Value::Bool(write)),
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
    use tool_api::ParamValue;

    use tool_api::execute_in;

    use super::*;

    /// Remembers the lines it is given, and the syslog messages as `(server, severity, text)`.
    struct Lines(
        Mutex<Vec<(String, String)>>,
        Mutex<Vec<(String, u8, String)>>,
    );

    impl Environment for Lines {
        fn grab(&self, device: &str, _: &Params) -> Result<tool_api::Image, ToolError> {
            Err(ToolError::Failed(format!("no camera {device}")))
        }

        fn log_line(&self, file: &str, line: &str) -> Result<(), ToolError> {
            self.0.lock().push((file.to_owned(), line.to_owned()));
            Ok(())
        }

        fn log_syslog(&self, server: &str, severity: u8, line: &str) -> Result<(), ToolError> {
            self.1
                .lock()
                .push((server.to_owned(), severity, line.to_owned()));
            Ok(())
        }
    }

    fn lines_of(environment: &Lines) -> Vec<(String, String)> {
        environment.0.lock().clone()
    }

    fn message(text: &str) -> Values {
        Values::new().with("message", Value::Text(text.to_owned()))
    }

    #[test]
    fn descriptor_is_valid() {
        assert!(descriptor().validate().is_ok());
    }

    #[test]
    fn the_message_goes_to_the_named_file() -> Result<(), ToolError> {
        let environment = Lines(Mutex::new(Vec::new()), Mutex::new(Vec::new()));
        let params = Params::new().with("file", ParamValue::Text("a/b.log".to_owned()));
        let output = execute_in(
            tool().as_ref(),
            &message("part 7 ok"),
            &params,
            &environment,
        )?;
        assert_eq!(output.values.flag("written"), Ok(true));
        assert_eq!(
            lines_of(&environment),
            [("a/b.log".to_owned(), "part 7 ok".to_owned())]
        );
        Ok(())
    }

    #[test]
    fn the_write_input_can_hold_a_line_back() -> Result<(), ToolError> {
        let environment = Lines(Mutex::new(Vec::new()), Mutex::new(Vec::new()));
        let inputs = message("not now").with("write", Value::Bool(false));
        let output = execute_in(tool().as_ref(), &inputs, &Params::new(), &environment)?;
        assert_eq!(output.values.flag("written"), Ok(false));
        assert!(lines_of(&environment).is_empty());
        Ok(())
    }

    #[test]
    fn a_runtime_without_logs_fails_the_node_with_a_reason() {
        let error = execute_in(
            tool().as_ref(),
            &message("x"),
            &Params::new(),
            &tool_api::NoEnvironment,
        )
        .err()
        .map(|error| error.to_string());
        assert!(error.is_some_and(|text| text.contains("no logs")));
    }

    #[test]
    fn the_executor_never_reuses_a_result() {
        assert!(!tool().cacheable());
    }

    #[test]
    fn the_syslog_destination_sends_the_message_with_its_severity() -> Result<(), ToolError> {
        let environment = Lines(Mutex::new(Vec::new()), Mutex::new(Vec::new()));
        let params = Params::new()
            .with("destination", ParamValue::Choice("syslog".to_owned()))
            .with(
                "syslog_server",
                ParamValue::Text(" 10.0.0.5:5140 ".to_owned()),
            )
            .with("severity", ParamValue::Choice("error".to_owned()));
        let output = execute_in(
            tool().as_ref(),
            &message("part 9 bad"),
            &params,
            &environment,
        )?;
        assert_eq!(output.values.flag("written"), Ok(true));
        assert_eq!(
            environment.1.lock().clone(),
            [("10.0.0.5:5140".to_owned(), 3, "part 9 bad".to_owned())]
        );
        assert!(lines_of(&environment).is_empty(), "no file is written");
        Ok(())
    }

    #[test]
    fn syslog_without_a_server_fails_the_node() {
        let environment = Lines(Mutex::new(Vec::new()), Mutex::new(Vec::new()));
        let params = Params::new().with("destination", ParamValue::Choice("syslog".to_owned()));
        let error = execute_in(tool().as_ref(), &message("x"), &params, &environment)
            .err()
            .map(|error| error.to_string());
        assert!(error.is_some_and(|text| text.contains("syslog server is needed")));
    }

    #[test]
    fn every_severity_name_has_its_number() -> Result<(), ToolError> {
        let names = [
            "emergency",
            "alert",
            "critical",
            "error",
            "warning",
            "notice",
            "info",
            "debug",
        ];
        for (number, name) in names.iter().enumerate() {
            assert_eq!(usize::from(severity(name)?), number);
        }
        assert!(severity("loud").is_err());
        Ok(())
    }
}
