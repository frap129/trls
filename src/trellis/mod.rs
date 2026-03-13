//! Trellis core functionality modules.
//!
//! This module contains the main application logic split into focused components:
//! - `builder`: Container building operations
//! - `cleaner`: Image cleanup and management
//! - `runner`: Container execution
//! - `discovery`: Containerfile discovery logic

use anyhow::{anyhow, Context, Result};
use std::path::PathBuf;
use std::sync::Arc;

use crate::{
    cli::{Cli, Commands},
    config::{ConfigValidator, TrellisConfig},
};

use common::{TrellisMessager, TrellisMessaging};
use executor::{CommandExecutor, RealCommandExecutor};
use std::io::{self, BufRead};

/// Trait for handling user interactions like prompts and confirmations.
/// This allows for dependency injection and mocking in tests.
pub trait UserInteraction: Send + Sync {
    /// Prompts the user with a yes/no question.
    ///
    /// # Arguments
    ///
    /// * `message` - The prompt message to display to the user
    ///
    /// # Returns
    ///
    /// * `Ok(true)` if the user responds affirmatively (y/yes)
    /// * `Ok(false)` if the user responds negatively or with any other input
    /// * `Err` if there's an error reading input
    ///
    /// # Errors
    ///
    /// Returns an error if reading from stdin fails.
    fn prompt_yes_no(&self, message: &str) -> Result<bool>;
}

/// Real implementation of `UserInteraction` that reads from stdin.
pub struct RealUserInteraction;

impl UserInteraction for RealUserInteraction {
    fn prompt_yes_no(&self, message: &str) -> Result<bool> {
        let messager = TrellisMessager;
        messager.raw_stderr(message);

        let stdin = io::stdin();
        let mut handle = stdin.lock();
        let mut input = String::new();
        handle
            .read_line(&mut input)
            .context("Failed to read user input")?;

        let response = input.trim().to_lowercase();
        Ok(response == "y" || response == "yes")
    }
}

/// Non-interactive implementation of `UserInteraction` that always returns true.
///
/// Used when `--non-interactive` flag is set to suppress all stdin prompts.
pub struct NonInteractiveUserInteraction;

impl UserInteraction for NonInteractiveUserInteraction {
    fn prompt_yes_no(&self, _message: &str) -> Result<bool> {
        Ok(true) // Always proceed in non-interactive mode
    }
}

pub mod builder;
pub mod cleaner;
pub mod common;
pub mod constants;
pub mod discovery;
pub mod errors;
pub mod execution;
pub mod executor;
pub mod image_generator;
pub mod resume;
pub mod runner;

pub use builder::ContainerBuilder;
pub use cleaner::ImageCleaner;
#[allow(unused_imports)] // Re-exported for public API; used by callers outside this crate
pub use image_generator::{default_output_path, resolve_image_tag};
pub use runner::ContainerRunner;

/// Main application struct that coordinates all trellis operations.
pub struct TrellisApp {
    config: TrellisConfig,
    command: Commands,
    executor: Arc<dyn CommandExecutor>,
}

impl std::fmt::Debug for TrellisApp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrellisApp")
            .field("config", &self.config)
            .field("command", &self.command)
            .field("executor", &"<dyn CommandExecutor>")
            .finish()
    }
}

impl TrellisApp {
    pub fn new(cli: Cli) -> Result<Self> {
        let command = cli.command.clone();
        let mut config = TrellisConfig::new(cli)?;
        Self::apply_command_flags(&mut config, &command);
        let executor = Arc::new(RealCommandExecutor::new());

        Ok(TrellisApp {
            config,
            command,
            executor,
        })
    }

    /// Create TrellisApp with custom executor for testing.
    ///
    /// This method enables dependency injection for integration tests,
    /// allowing mock executors to be used in place of real system commands.
    #[allow(dead_code)] // Used by integration tests in tests/ crate
    pub fn with_executor(cli: Cli, executor: Arc<dyn CommandExecutor>) -> Result<Self> {
        let command = cli.command.clone();
        let mut config = TrellisConfig::new(cli)?;
        Self::apply_command_flags(&mut config, &command);

        Ok(TrellisApp {
            config,
            command,
            executor,
        })
    }

    /// Applies command-specific flags to the configuration.
    ///
    /// This helper centralizes the mapping of command arguments (resume, force_resume,
    /// resume_from, dry_run) to their corresponding TrellisConfig fields.
    fn apply_command_flags(config: &mut TrellisConfig, command: &Commands) {
        match command {
            Commands::Build {
                resume,
                force_resume,
                resume_from,
            } => {
                config.resume = *resume;
                config.force_resume = *force_resume;
                config.resume_from = resume_from.clone();
                // --resume-from implies --resume
                if config.resume_from.is_some() {
                    config.resume = true;
                }
            }
            Commands::Update {
                resume,
                force_resume,
                resume_from,
            } => {
                config.resume = *resume;
                config.force_resume = *force_resume;
                config.resume_from = resume_from.clone();
                // --resume-from implies --resume
                if config.resume_from.is_some() {
                    config.resume = true;
                }
            }
            Commands::Clean { dry_run } => {
                config.dry_run = *dry_run;
            }
            _ => {}
        }
    }

    pub fn run(&self) -> Result<()> {
        let user_interaction: Arc<dyn UserInteraction> = if self.config.non_interactive {
            Arc::new(NonInteractiveUserInteraction)
        } else {
            Arc::new(RealUserInteraction)
        };
        self.run_with_user_interaction(user_interaction)
    }

    /// Run with custom user interaction for testing.
    ///
    /// This method enables dependency injection for integration tests,
    /// allowing mock user interaction handlers for testing prompts.
    #[doc(hidden)] // Not part of public API, but needed by integration tests
    pub fn run_with_user_interaction(
        &self,
        user_interaction: Arc<dyn UserInteraction>,
    ) -> Result<()> {
        let trellis = Trellis::new(&self.config, Arc::clone(&self.executor), user_interaction);

        match &self.command {
            Commands::BuildBuilder => trellis.build_builder_container(),
            Commands::Build { .. } => trellis.build_rootfs_container(),
            Commands::Run { args } => trellis.run_rootfs_container(args),
            Commands::Clean { .. } => trellis.clean(),
            Commands::Update { .. } => trellis.update(),
            Commands::Image {
                build,
                image,
                output,
                filesystem,
                size,
                root_password,
            } => trellis.generate_bootable_image(
                *build,
                image.as_deref(),
                output.clone(),
                filesystem,
                *size,
                root_password.as_deref(),
            ),
        }
    }
}

/// Core trellis functionality coordinating all subsystems.
pub struct Trellis<'a> {
    config: &'a TrellisConfig,
    builder: ContainerBuilder<'a>,
    cleaner: ImageCleaner<'a>,
    runner: ContainerRunner<'a>,
    executor: Arc<dyn CommandExecutor>,
    user_interaction: Arc<dyn UserInteraction>,
}

impl<'a> TrellisMessaging for Trellis<'a> {}

impl<'a> Trellis<'a> {
    pub fn new(
        config: &'a TrellisConfig,
        executor: Arc<dyn CommandExecutor>,
        user_interaction: Arc<dyn UserInteraction>,
    ) -> Self {
        Trellis {
            config,
            builder: ContainerBuilder::new(config, Arc::clone(&executor)),
            cleaner: ImageCleaner::new(config, Arc::clone(&executor)),
            runner: ContainerRunner::new(config, Arc::clone(&executor)),
            executor,
            user_interaction,
        }
    }

    pub fn build_builder_container(&self) -> Result<()> {
        ConfigValidator::validate_stages(&self.config.builder_stages, "builder")?;

        self.builder.build_multistage_container(
            "builder",
            &self.config.builder_tag,
            &self.config.builder_stages,
            builder::BuildType::Builder,
            None, // No base image override for builder
        )?;

        self.msg("Builder container built successfully");

        // Auto-clean intermediate images if enabled
        self.cleaner.auto_clean()?;

        Ok(())
    }

    pub fn build_rootfs_container(&self) -> Result<()> {
        ConfigValidator::validate_stages(&self.config.rootfs_stages, "rootfs")?;

        // Check if builder container exists before building rootfs
        if !self.check_builder_container_exists()? {
            self.warning(&format!(
                "Builder container '{}' not found",
                self.config.builder_tag
            ));
            self.warning("The builder container is required for rootfs builds");

            if self
                .user_interaction
                .prompt_yes_no("Would you like to build it now? [y/N]: ")?
            {
                self.msg("Building builder container...");
                self.build_builder_container()?;
            }
        }

        // Resume checkpoint detection (only when --resume is passed)
        let effective_stages: Vec<String>;
        let base_image_override: Option<String>;

        // --resume-from takes precedence over auto-detection --resume
        if let Some(ref target_stage) = self.config.resume_from {
            let checkpoint_status = resume::find_checkpoint_from_stage(
                target_stage,
                &self.config.rootfs_stages,
                "stage",
                &self.config.rootfs_tag,
                self.config,
                &self.executor,
            )?;

            match checkpoint_status {
                resume::CheckpointStatus::Safe(checkpoint) => {
                    self.msg(&resume::format_resume_confirmation(
                        &checkpoint,
                        self.config.rootfs_stages.len(),
                    ));
                    if !checkpoint.remaining_stages.is_empty() {
                        base_image_override = Some(checkpoint.image_tag);
                        effective_stages = checkpoint.remaining_stages;
                    } else {
                        self.msg("All stages already built. Nothing to do.");
                        return Ok(());
                    }
                }
                resume::CheckpointStatus::Stale(checkpoint, stale_stages) => {
                    if self.config.force_resume {
                        let reasons: Vec<String> =
                            stale_stages.iter().map(|s| s.reason.clone()).collect();
                        self.warning(&resume::format_force_resume_warning(&checkpoint, &reasons));
                        base_image_override = Some(checkpoint.image_tag);
                        effective_stages = checkpoint.remaining_stages;
                    } else {
                        let err = resume::ResumeError::Stale {
                            checkpoint,
                            stale_stages,
                        };
                        anyhow::bail!("{}", resume::format_resume_error(&err));
                    }
                }
                _ => unreachable!("find_checkpoint_from_stage only returns Safe or Stale"),
            }
        } else if self.config.resume {
            let status = resume::find_checkpoint(
                &self.config.rootfs_stages,
                "stage",
                &self.config.rootfs_tag,
                self.config,
                &self.executor,
            )?;

            match status {
                resume::CheckpointStatus::Safe(checkpoint) => {
                    self.msg(&resume::format_resume_confirmation(
                        &checkpoint,
                        self.config.rootfs_stages.len(),
                    ));
                    base_image_override = Some(checkpoint.image_tag.clone());
                    effective_stages = checkpoint.remaining_stages.clone();
                }
                resume::CheckpointStatus::Stale(checkpoint, stale_stages) => {
                    if self.config.force_resume {
                        let reasons: Vec<String> =
                            stale_stages.iter().map(|s| s.reason.clone()).collect();
                        self.warning(&resume::format_force_resume_warning(&checkpoint, &reasons));
                        base_image_override = Some(checkpoint.image_tag.clone());
                        effective_stages = checkpoint.remaining_stages.clone();
                    } else {
                        let err = resume::ResumeError::Stale {
                            checkpoint,
                            stale_stages,
                        };
                        anyhow::bail!("{}", resume::format_resume_error(&err));
                    }
                }
                resume::CheckpointStatus::Ambiguous(reason) => {
                    if self.config.force_resume {
                        // Per CONTEXT.md: all unsafe cases overrideable with explicit flag.
                        // For ambiguous state with force, find the latest completed stage
                        // (even non-consecutive) and resume from there.
                        let best_effort = resume::find_best_effort_checkpoint(
                            &self.config.rootfs_stages,
                            "stage",
                            &self.config.rootfs_tag,
                            &self.executor,
                        )?;
                        match best_effort {
                            Some(checkpoint) => {
                                self.warning(&resume::format_force_resume_warning(
                                    &checkpoint,
                                    &[reason],
                                ));
                                base_image_override = Some(checkpoint.image_tag.clone());
                                effective_stages = checkpoint.remaining_stages.clone();
                            }
                            None => {
                                anyhow::bail!(
                                    "{}",
                                    resume::format_resume_error(&resume::ResumeError::NoCheckpoint)
                                );
                            }
                        }
                    } else {
                        anyhow::bail!(
                            "{}",
                            resume::format_resume_error(&resume::ResumeError::Ambiguous { reason })
                        );
                    }
                }
                resume::CheckpointStatus::NoCheckpoint => {
                    anyhow::bail!(
                        "{}",
                        resume::format_resume_error(&resume::ResumeError::NoCheckpoint)
                    );
                }
            }
        } else {
            effective_stages = self.config.rootfs_stages.clone();
            base_image_override = None;
        }

        // Skip build if all stages are already complete (resume with nothing to do)
        if effective_stages.is_empty() {
            self.msg("All stages already complete, nothing to build");
            // Auto-clean intermediate images if enabled
            self.cleaner.auto_clean()?;
            return Ok(());
        }

        self.builder.build_multistage_container(
            "stage",
            &self.config.rootfs_tag,
            &effective_stages,
            builder::BuildType::Rootfs,
            base_image_override.as_deref(),
        )?;

        self.msg("Rootfs container built successfully");

        // Auto-clean intermediate images if enabled
        self.cleaner.auto_clean()?;

        Ok(())
    }

    pub fn run_rootfs_container(&self, args: &[String]) -> Result<()> {
        self.runner.run_container(&self.config.rootfs_tag, args)
    }

    pub fn clean(&self) -> Result<()> {
        self.cleaner.clean_all()
    }

    pub fn update(&self) -> Result<()> {
        self.build_rootfs_container()?;
        self.runner.run_bootc_upgrade()
    }

    /// Generate a bootable disk image from a container image.
    ///
    /// # Arguments
    ///
    /// * `build_first` - If true, build the rootfs container before generating the image
    /// * `image_tag` - Optional container image tag to use (uses config default if None)
    /// * `output_path` - Optional full output file path (auto-generated if None)
    /// * `filesystem` - Filesystem type for the root partition
    /// * `size` - Optional disk size in GB (auto-detected if None)
    /// * `root_password` - Optional root password to set
    ///
    /// # Errors
    ///
    /// Returns an error if image generation fails.
    pub fn generate_bootable_image(
        &self,
        build_first: bool,
        image_tag: Option<&str>,
        output_path: Option<PathBuf>,
        filesystem: &str,
        size: Option<u64>,
        root_password: Option<&str>,
    ) -> Result<()> {
        use image_generator::ImageGenerator;

        // Security warning for root password
        if root_password.is_some() {
            self.warning(
                "Root password will be stored in the image. Use SSH keys for production systems.",
            );
        }

        // Build rootfs first if requested
        if build_first {
            self.build_rootfs_container()?;
        }

        // Resolve the image tag to use
        let resolved_tag = image_generator::resolve_image_tag(self.config, image_tag);

        // Resolve the output path (use dynamic default if not provided)
        let output =
            output_path.unwrap_or_else(|| image_generator::default_output_path(&resolved_tag));

        let image_gen = ImageGenerator::new(self.config, Arc::clone(&self.executor));
        image_gen.generate_bootable_image(&resolved_tag, &output, filesystem, size, root_password)
    }

    /// Checks if the builder container exists using podman images.
    ///
    /// # Returns
    ///
    /// * `Ok(true)` if the builder container exists
    /// * `Ok(false)` if the builder container does not exist
    /// * `Err` if the podman command fails
    pub fn check_builder_container_exists(&self) -> Result<bool> {
        let args = vec![
            "--filter".to_string(),
            format!("reference=localhost/{}", self.config.builder_tag),
            "--format".to_string(),
            "{{.Repository}}:{{.Tag}}".to_string(),
        ];

        let output = self
            .executor
            .podman_images(&args)
            .context("Failed to check if builder container exists")?;

        if !output.status.success() {
            return Err(anyhow!(
                "Podman images command failed with exit code: {:?}",
                output.status.code()
            ));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let expected_prefix = format!("localhost/{}:", self.config.builder_tag);

        Ok(stdout
            .lines()
            .any(|line| line.trim().starts_with(&expected_prefix)))
    }
}
