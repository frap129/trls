use anyhow::{anyhow, Context, Result};
use std::sync::Arc;

use super::{
    common::TrellisMessaging, constants::containers, execution::execute_with_dispatch,
    executor::CommandExecutor,
};
use crate::config::TrellisConfig;

/// Container capability string for --cap-add argument.
///
/// Currently only "all" is used. If more capabilities are needed in the future,
/// consider introducing an enum.
const CONTAINER_CAP_ALL: &str = "all";

/// Builder for constructing podman run commands.
pub struct PodmanRunCommandBuilder {
    args: Vec<String>,
}

impl Default for PodmanRunCommandBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl PodmanRunCommandBuilder {
    pub fn new() -> Self {
        Self { args: Vec::new() }
    }

    pub fn network_host(mut self) -> Self {
        self.args.extend(["--net".to_string(), "host".to_string()]);
        self
    }

    pub fn add_capability(mut self, cap: &str) -> Self {
        self.args.extend(["--cap-add".to_string(), cap.to_string()]);
        self
    }

    pub fn remove_on_exit(mut self) -> Self {
        self.args.push("--rm".to_string());
        self
    }

    pub fn interactive(mut self) -> Self {
        self.args.push("-it".to_string());
        self
    }

    pub fn image(mut self, image: &str) -> Self {
        self.args.push(image.to_string());
        self
    }

    pub fn args(mut self, args: &[String]) -> Self {
        self.args.extend(args.iter().cloned());
        self
    }

    /// Finalizes and returns the collected arguments for `podman run`.
    ///
    /// Named `run_args` to match the command type (`podman run`).
    /// See also: `PodmanCommandBuilder::build_args` for the build equivalent.
    pub fn run_args(self) -> Vec<String> {
        self.args
    }
}

/// Handles container execution operations.
pub struct ContainerRunner<'a> {
    config: &'a TrellisConfig,
    executor: Arc<dyn CommandExecutor>,
}

impl<'a> TrellisMessaging for ContainerRunner<'a> {}

impl<'a> ContainerRunner<'a> {
    pub fn new(config: &'a TrellisConfig, executor: Arc<dyn CommandExecutor>) -> Self {
        Self { config, executor }
    }

    /// Runs a container with the specified tag and arguments.
    pub fn run_container(&self, container_tag: &str, args: &[String]) -> Result<()> {
        self.validate_container_exists(container_tag)?;

        let mut builder = PodmanRunCommandBuilder::new()
            .network_host()
            .add_capability(CONTAINER_CAP_ALL)
            .remove_on_exit();

        // Only add interactive flag (-it) when not in non-interactive mode
        if !self.config.non_interactive {
            builder = builder.interactive();
        }

        let run_args = builder
            .image(&format!("{}{container_tag}", containers::LOCALHOST_PREFIX))
            .args(args)
            .run_args();

        // Clone executor twice for the two FnOnce closures (each needs ownership)
        let executor1 = Arc::clone(&self.executor);
        let executor2 = Arc::clone(&self.executor);
        let args1 = run_args.clone();
        let args2 = run_args;

        execute_with_dispatch(
            self.config.quiet,
            "podman run",
            "Failed to execute podman run command",
            move || executor1.podman_run(&args1),
            move || executor2.podman_run_streaming(&args2),
        )?;

        Ok(())
    }

    /// Runs bootc upgrade with proper error handling.
    pub fn run_bootc_upgrade(&self) -> Result<()> {
        self.msg("Running bootc upgrade...");

        // Check if bootc is available
        self.validate_bootc_available()?;

        let upgrade_args = vec!["upgrade".to_string()];

        // Clone executor twice for the two FnOnce closures (each needs ownership)
        let executor1 = Arc::clone(&self.executor);
        let executor2 = Arc::clone(&self.executor);
        let args1 = upgrade_args.clone();
        let args2 = upgrade_args;

        execute_with_dispatch(
            self.config.quiet,
            "bootc upgrade",
            "Failed to execute bootc upgrade",
            move || executor1.bootc(&args1),
            move || executor2.bootc_streaming(&args2),
        )?;

        self.msg("Update completed successfully");
        Ok(())
    }

    /// Validates that the specified container image exists.
    fn validate_container_exists(&self, container_tag: &str) -> Result<()> {
        let full_tag = format!("{}{container_tag}", containers::LOCALHOST_PREFIX);
        let args = vec!["image".to_string(), "exists".to_string(), full_tag.clone()];
        let output = self
            .executor
            .execute("podman", &args)
            .context("Failed to check if image exists")?;

        if !output.status.success() {
            return Err(anyhow!(
                "Container image not found: {full_tag}. Run 'trls build' first."
            ));
        }

        Ok(())
    }

    /// Validates that bootc is available and working.
    fn validate_bootc_available(&self) -> Result<()> {
        let args = vec!["--version".to_string()];
        let output = self.executor.bootc(&args);

        match output {
            Ok(output) if output.status.success() => Ok(()),
            Ok(_) => Err(anyhow!("bootc is available but not responding correctly")),
            Err(_) => Err(anyhow!(
                "bootc is not available. Please install bootc to use the update command."
            )),
        }
    }
}
