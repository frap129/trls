//! Shared execution dispatch logic for quiet/streaming modes.
//!
//! This module provides a unified helper for executing commands with
//! error enrichment, reducing duplication between builder and runner modules.

use anyhow::{anyhow, Context, Result};
use std::process::{ExitStatus, Output};

use super::errors;

/// Executes a command in either quiet (capture) or streaming mode with error enrichment.
///
/// This helper abstracts the common quiet/streaming dispatch pattern used throughout
/// the codebase, providing consistent error handling and output management.
///
/// # Arguments
///
/// * `quiet` - If true, use capture mode; if false, use streaming mode
/// * `command_name` - Human-readable command name for error messages (e.g., "podman build")
/// * `context_msg` - Context message for the error chain
/// * `capture_fn` - Function to execute the command in capture mode (returns full Output)
/// * `streaming_fn` - Function to execute the command in streaming mode (returns status + stderr)
///
/// # Errors
///
/// Returns an error if command execution fails or if the command returns a non-zero exit code.
/// Errors are enriched with user-friendly suggestions via `errors::enrich_error`.
pub fn execute_with_dispatch<F, G>(
    quiet: bool,
    command_name: &str,
    context_msg: &str,
    capture_fn: F,
    streaming_fn: G,
) -> Result<()>
where
    F: FnOnce() -> Result<Output>,
    G: FnOnce() -> Result<(ExitStatus, String)>,
{
    if quiet {
        let output = capture_fn().with_context(|| context_msg.to_string())?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();
            return Err(anyhow!("{}", errors::enrich_error(command_name, &stderr)));
        }
    } else {
        let (status, stderr) = streaming_fn().with_context(|| context_msg.to_string())?;

        if !status.success() {
            return Err(anyhow!("{}", errors::enrich_error(command_name, &stderr)));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    fn success_output() -> Output {
        Output {
            status: ExitStatus::from_raw(0),
            stdout: b"success".to_vec(),
            stderr: Vec::new(),
        }
    }

    fn failure_output(stderr: &str) -> Output {
        Output {
            status: ExitStatus::from_raw(256), // exit code 1
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    fn success_status() -> (ExitStatus, String) {
        (ExitStatus::from_raw(0), String::new())
    }

    fn failure_status(stderr: &str) -> (ExitStatus, String) {
        (ExitStatus::from_raw(256), stderr.to_string()) // exit code 1
    }

    #[test]
    fn test_quiet_mode_success() {
        let result = execute_with_dispatch(
            true,
            "test command",
            "test context",
            || Ok(success_output()),
            || panic!("streaming should not be called in quiet mode"),
        );
        assert!(result.is_ok());
    }

    #[test]
    fn test_streaming_mode_success() {
        let result = execute_with_dispatch(
            false,
            "test command",
            "test context",
            || panic!("capture should not be called in streaming mode"),
            || Ok(success_status()),
        );
        assert!(result.is_ok());
    }

    #[test]
    fn test_quiet_mode_failure_enriches_error() {
        let result = execute_with_dispatch(
            true,
            "podman build",
            "test context",
            || Ok(failure_output("permission denied")),
            || panic!("streaming should not be called"),
        );
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(err.contains("[trls error]"), "Error should be enriched");
    }

    #[test]
    fn test_streaming_mode_failure_enriches_error() {
        let result = execute_with_dispatch(
            false,
            "podman build",
            "test context",
            || panic!("capture should not be called"),
            || Ok(failure_status("permission denied")),
        );
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(err.contains("[trls error]"), "Error should be enriched");
    }

    #[test]
    fn test_capture_error_propagates_with_context() {
        let result = execute_with_dispatch(
            true,
            "test command",
            "Failed to build stage",
            || Err(anyhow::anyhow!("network error")),
            || panic!("streaming should not be called"),
        );
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(
            err.contains("Failed to build stage"),
            "Context should be present"
        );
    }

    #[test]
    fn test_streaming_error_propagates_with_context() {
        let result = execute_with_dispatch(
            false,
            "test command",
            "Failed to execute run",
            || panic!("capture should not be called"),
            || Err(anyhow::anyhow!("connection refused")),
        );
        assert!(result.is_err());
        let err = result.unwrap_err().to_string();
        assert!(
            err.contains("Failed to execute run"),
            "Context should be present"
        );
    }
}
