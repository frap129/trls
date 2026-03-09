//! Command execution abstraction for dependency injection.
//!
//! This module provides traits and implementations for abstracting external
//! command execution, enabling comprehensive testing through mocking.

use anyhow::Result;
use std::process::{ExitStatus, Output, Stdio};

use super::common::{TrellisMessager, TrellisMessaging};

/// Trait for executing external commands.
///
/// This trait abstracts all external command execution, allowing for
/// easy mocking in tests and potential future alternative implementations.
pub trait CommandExecutor: Send + Sync {
    /// Execute a podman build command.
    fn podman_build(&self, args: &[String]) -> Result<Output>;

    /// Execute a podman build command with streaming output.
    ///
    /// Returns the exit status and captured stderr. Stdout streams to the terminal
    /// in real-time, while stderr is captured for error enrichment.
    fn podman_build_streaming(&self, args: &[String]) -> Result<(ExitStatus, String)>;

    /// Execute a podman run command.
    fn podman_run(&self, args: &[String]) -> Result<Output>;

    /// Execute a podman run command with streaming output.
    ///
    /// Returns the exit status and captured stderr. Stdout streams to the terminal
    /// in real-time, while stderr is captured for error enrichment. Stdin is inherited
    /// to support interactive commands.
    fn podman_run_streaming(&self, args: &[String]) -> Result<(ExitStatus, String)>;

    /// Execute a podman run command with fully inherited stdio.
    ///
    /// Returns the exit status and empty stderr string. Use this for commands
    /// requiring FD chain preservation (e.g., bootc install to-disk).
    fn podman_run_passthrough(&self, args: &[String]) -> Result<(ExitStatus, String)>;

    /// Execute a podman images command.
    fn podman_images(&self, args: &[String]) -> Result<Output>;

    /// Execute a podman inspect command.
    fn podman_inspect(&self, args: &[String]) -> Result<Output>;

    /// Execute a podman rmi command.
    fn podman_rmi(&self, args: &[String]) -> Result<Output>;

    /// Execute a bootc command.
    fn bootc(&self, args: &[String]) -> Result<Output>;

    /// Execute a bootc command with streaming output.
    ///
    /// Returns the exit status and captured stderr. Stdout streams to the terminal
    /// in real-time, while stderr is captured for error enrichment.
    fn bootc_streaming(&self, args: &[String]) -> Result<(ExitStatus, String)>;

    /// Execute any generic command.
    fn execute(&self, command: &str, args: &[String]) -> Result<Output>;
}

/// Real command executor for production use.
pub struct RealCommandExecutor;

impl RealCommandExecutor {
    pub fn new() -> Self {
        Self
    }
}

impl Default for RealCommandExecutor {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandExecutor for RealCommandExecutor {
    fn podman_build(&self, args: &[String]) -> Result<Output> {
        let output = std::process::Command::new("podman")
            .arg("build")
            .args(args)
            .output()?;
        Ok(output)
    }

    fn podman_build_streaming(&self, args: &[String]) -> Result<(ExitStatus, String)> {
        let child = std::process::Command::new("podman")
            .arg("build")
            .args(args)
            .stdout(Stdio::inherit())
            .stderr(Stdio::piped())
            .spawn()?;
        let output = child.wait_with_output()?;
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        // Print stderr to terminal so user still sees it
        if !stderr.is_empty() {
            TrellisMessager::new().raw_stderr(&stderr);
        }
        Ok((output.status, stderr))
    }

    fn podman_run(&self, args: &[String]) -> Result<Output> {
        let output = std::process::Command::new("podman")
            .arg("run")
            .args(args)
            .output()?;
        Ok(output)
    }

    fn podman_run_streaming(&self, args: &[String]) -> Result<(ExitStatus, String)> {
        // Pipe stderr for enrichment while inheriting stdin (for interactive commands)
        // and stdout (streams to terminal). Stderr is captured, then replayed via
        // raw_stderr() so user still sees it while it's retained for error enrichment.
        let child = std::process::Command::new("podman")
            .arg("run")
            .args(args)
            .stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::piped())
            .spawn()?;
        let output = child.wait_with_output()?;
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        // Print stderr to terminal so user still sees it
        if !stderr.is_empty() {
            TrellisMessager::new().raw_stderr(&stderr);
        }
        Ok((output.status, stderr))
    }

    fn podman_run_passthrough(&self, args: &[String]) -> Result<(ExitStatus, String)> {
        // Use .status() which inherits all stdio (stdin, stdout, stderr) from parent.
        // This preserves the FD chain through podman→bootc→mkfs so nested processes
        // receive correct partition sizes. Piped stderr corrupts this chain.
        let status = std::process::Command::new("podman")
            .arg("run")
            .args(args)
            .status()?;
        Ok((status, String::new()))
    }

    fn podman_images(&self, args: &[String]) -> Result<Output> {
        let output = std::process::Command::new("podman")
            .arg("images")
            .args(args)
            .output()?;
        Ok(output)
    }

    fn podman_inspect(&self, args: &[String]) -> Result<Output> {
        let output = std::process::Command::new("podman")
            .arg("inspect")
            .args(args)
            .output()?;
        Ok(output)
    }

    fn podman_rmi(&self, args: &[String]) -> Result<Output> {
        let output = std::process::Command::new("podman")
            .arg("rmi")
            .args(args)
            .output()?;
        Ok(output)
    }

    fn bootc(&self, args: &[String]) -> Result<Output> {
        let output = std::process::Command::new("bootc")
            .args(args)
            .env("LC_ALL", "C.UTF-8")
            .output()?;
        Ok(output)
    }

    fn bootc_streaming(&self, args: &[String]) -> Result<(ExitStatus, String)> {
        let child = std::process::Command::new("bootc")
            .args(args)
            .env("LC_ALL", "C.UTF-8")
            .stdout(Stdio::inherit())
            .stderr(Stdio::piped())
            .spawn()?;
        let output = child.wait_with_output()?;
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        // Print stderr to terminal so user still sees it
        if !stderr.is_empty() {
            TrellisMessager::new().raw_stderr(&stderr);
        }
        Ok((output.status, stderr))
    }

    fn execute(&self, command: &str, args: &[String]) -> Result<Output> {
        let output = std::process::Command::new(command).args(args).output()?;
        Ok(output)
    }
}
