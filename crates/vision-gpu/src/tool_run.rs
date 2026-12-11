//! The `run` function every GPU tool shares.

use tool_api::ToolError;

/// The error of a tool that needs a GPU and has none. A runtime does not start without a GPU, so
/// this only reaches a tool that someone runs outside a runtime.
#[must_use]
pub fn no_gpu() -> ToolError {
    ToolError::Failed(
        "this tool needs a GPU (a real one or the software adapter) and the environment has none"
            .to_owned(),
    )
}

/// Defines the `run` function of a tool that runs on the GPU: it calls `$on_gpu(gpu, inputs,
/// params)` with the GPU of the environment. There is no fallback: an error of the GPU is the
/// tool's error. A test that has no GPU in its environment runs `$reference(inputs, params)`, the
/// CPU version that the GPU result is compared with; it is not compiled outside tests.
#[macro_export]
macro_rules! gpu_run {
    ($on_gpu:path, $reference:path) => {
        fn run(
            inputs: &::tool_api::Values,
            params: &::tool_api::Params,
            environment: &dyn ::tool_api::Environment,
        ) -> ::std::result::Result<::tool_api::ToolOutput, ::tool_api::ToolError> {
            match $crate::Gpu::from_environment(environment) {
                ::std::option::Option::Some(gpu) => $on_gpu(gpu, inputs, params),
                ::std::option::Option::None => {
                    #[cfg(test)]
                    {
                        $reference(inputs, params)
                    }
                    #[cfg(not(test))]
                    {
                        ::std::result::Result::Err($crate::no_gpu())
                    }
                }
            }
        }
    };
}
