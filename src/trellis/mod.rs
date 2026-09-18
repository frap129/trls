//! Trellis core functionality modules.
//!
//! This module contains the main application logic split into focused components:
//! - `builder`: Container building operations
//! - `cleaner`: Image cleanup and management
//! - `runner`: Container execution
//! - `discovery`: Containerfile discovery logic
//! - `repos`: Stage repo management (add/sync/remove/list)

use anyhow::{anyhow, Context, Result};
use std::path::PathBuf;
use std::sync::Arc;

use crate::{
    cli::{Cli, Commands, RepoCommands},
    config::{ConfigValidator, StageType, TrellisConfig},
};

use common::{read_yes_no_response, TrellisMessager, TrellisMessaging};
use executor::{CommandExecutor, RealCommandExecutor};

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
        read_yes_no_response()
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
pub mod repos;
pub mod resume;
pub mod runner;

pub use builder::ContainerBuilder;
pub use cleaner::ImageCleaner;
#[allow(unused_imports)] // Re-exported for public API; used by callers outside this crate
pub use image_generator::{default_output_path, resolve_image_tag};
#[allow(unused_imports)] // Re-exported for public API; used by callers outside this crate
pub use repos::RepoManager;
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
                ..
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
                repo_sync,
                ..
            } => {
                config.update_command = true;
                config.resume = *resume;
                config.force_resume = *force_resume;
                config.resume_from = resume_from.clone();
                // --resume-from implies --resume
                if config.resume_from.is_some() {
                    config.resume = true;
                }
                // --repo-sync overrides the [build].repo_sync file value.
                if let Some(value) = repo_sync {
                    config.repo_sync = *value;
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
            Commands::BuildBuilder { .. } => trellis.build_builder_container(),
            Commands::Build { .. } => trellis.build_rootfs_container(),
            Commands::Run { args, .. } => trellis.run_rootfs_container(args),
            Commands::Clean { .. } => trellis.clean(),
            Commands::Update { .. } => trellis.update(),
            Commands::Repo { command } => match command {
                RepoCommands::Add { url, name } => trellis.repo_add(url, name.as_deref()),
                RepoCommands::Sync => trellis.repo_sync_all(),
                RepoCommands::Remove { name } => trellis.repo_remove(name),
                RepoCommands::List => trellis.repo_list(),
            },
            Commands::Image {
                build,
                image,
                output,
                filesystem,
                size,
                root_password,
                ..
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
    repo_manager: RepoManager<'a>,
    executor: Arc<dyn CommandExecutor>,
    user_interaction: Arc<dyn UserInteraction>,
}

/// Result of resolving which stages to build, potentially from a resume checkpoint.
///
/// This struct encapsulates the outcome of checkpoint detection and stage resolution,
/// providing a clear interface for the build process.
struct ResolvedStages {
    /// The stages to build, in order.
    ///
    /// When resuming, this contains only the remaining stages from the checkpoint forward.
    /// For fresh builds, this contains all configured stages.
    stages: Vec<String>,

    /// Override for the base image of the first stage when resuming.
    ///
    /// When `Some`, the first stage should use this image tag (the checkpoint image)
    /// instead of deriving the base image from `rootfs_base` or the previous stage.
    /// When `None`, normal base image resolution applies.
    base_image_override: Option<String>,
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
            repo_manager: RepoManager::new(config, Arc::clone(&executor)),
            executor,
            user_interaction,
        }
    }

    /// Resolves which stages to build based on resume configuration.
    ///
    /// Handles three scenarios:
    /// 1. `--resume-from <stage>` - Resume from a specific named stage
    /// 2. `--resume` - Auto-detect the latest valid checkpoint
    /// 3. No resume flags - Build all configured stages from scratch
    ///
    /// Returns `None` if all stages are already complete (nothing to build).
    fn resolve_effective_stages(&self) -> Result<Option<ResolvedStages>> {
        // --resume-from takes precedence over auto-detection --resume
        if let Some(ref target_stage) = self.config.resume_from {
            return self.resolve_from_specific_stage(target_stage);
        }

        if self.config.resume {
            return self.resolve_from_auto_checkpoint();
        }

        // No resume flags: build all configured stages
        Ok(Some(ResolvedStages {
            stages: self.config.rootfs_stages.clone(),
            base_image_override: None,
        }))
    }

    /// Resolves stages when `--resume-from <stage>` is specified.
    fn resolve_from_specific_stage(&self, target_stage: &str) -> Result<Option<ResolvedStages>> {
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
                if checkpoint.remaining_stages.is_empty() {
                    self.msg("All stages already built. Nothing to do.");
                    return Ok(None);
                }
                Ok(Some(ResolvedStages {
                    stages: checkpoint.remaining_stages,
                    base_image_override: Some(checkpoint.image_tag),
                }))
            }
            resume::CheckpointStatus::Stale(checkpoint, stale_stages) => {
                if self.config.force_resume {
                    let reasons: Vec<String> =
                        stale_stages.iter().map(|s| s.reason.clone()).collect();
                    self.warning(&resume::format_force_resume_warning(&checkpoint, &reasons));
                    Ok(Some(ResolvedStages {
                        stages: checkpoint.remaining_stages,
                        base_image_override: Some(checkpoint.image_tag),
                    }))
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
    }

    /// Resolves stages when `--resume` is specified (auto-detection).
    fn resolve_from_auto_checkpoint(&self) -> Result<Option<ResolvedStages>> {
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
                Ok(Some(ResolvedStages {
                    stages: checkpoint.remaining_stages,
                    base_image_override: Some(checkpoint.image_tag),
                }))
            }
            resume::CheckpointStatus::Stale(checkpoint, stale_stages) => {
                if self.config.force_resume {
                    let reasons: Vec<String> =
                        stale_stages.iter().map(|s| s.reason.clone()).collect();
                    self.warning(&resume::format_force_resume_warning(&checkpoint, &reasons));
                    Ok(Some(ResolvedStages {
                        stages: checkpoint.remaining_stages,
                        base_image_override: Some(checkpoint.image_tag),
                    }))
                } else {
                    let err = resume::ResumeError::Stale {
                        checkpoint,
                        stale_stages,
                    };
                    anyhow::bail!("{}", resume::format_resume_error(&err));
                }
            }
            resume::CheckpointStatus::Ambiguous(reason) => {
                self.handle_ambiguous_checkpoint(&reason)
            }
            resume::CheckpointStatus::NoCheckpoint => {
                anyhow::bail!(
                    "{}",
                    resume::format_resume_error(&resume::ResumeError::NoCheckpoint)
                );
            }
        }
    }

    /// Handles ambiguous checkpoint state with optional force override.
    fn handle_ambiguous_checkpoint(&self, reason: &str) -> Result<Option<ResolvedStages>> {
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
                        &[reason.to_string()],
                    ));
                    Ok(Some(ResolvedStages {
                        stages: checkpoint.remaining_stages,
                        base_image_override: Some(checkpoint.image_tag),
                    }))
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
                resume::format_resume_error(&resume::ResumeError::Ambiguous {
                    reason: reason.to_string()
                })
            );
        }
    }

    pub fn build_builder_container(&self) -> Result<()> {
        ConfigValidator::validate_stages(&self.config.builder_stages, StageType::Builder)?;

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
        ConfigValidator::validate_stages(&self.config.rootfs_stages, StageType::Rootfs)?;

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

        // Resolve which stages to build (handles resume logic)
        let resolved = match self.resolve_effective_stages()? {
            Some(r) => r,
            None => {
                // All stages already complete
                self.cleaner.auto_clean()?;
                return Ok(());
            }
        };

        // Skip build if all stages are already complete (resume with nothing to do)
        if resolved.stages.is_empty() {
            self.msg("All stages already complete, nothing to build");
            self.cleaner.auto_clean()?;
            return Ok(());
        }

        self.builder.build_multistage_container(
            "stage",
            &self.config.rootfs_tag,
            &resolved.stages,
            builder::BuildType::Rootfs,
            resolved.base_image_override.as_deref(),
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
        if self.config.repo_sync {
            self.repo_manager.sync_all()?;
        }
        self.build_rootfs_container()?;
        self.runner.run_bootc_upgrade()
    }

    /// Adds and clones a stage repo into `stages_dir`.
    pub fn repo_add(&self, url: &str, name: Option<&str>) -> Result<()> {
        self.repo_manager.add(url, name)
    }

    /// Syncs (clone missing / pull `--ff-only`) all configured stage repos.
    pub fn repo_sync_all(&self) -> Result<()> {
        self.repo_manager.sync_all()
    }

    /// Removes a stage repo from config, prompting before deleting its clone.
    pub fn repo_remove(&self, name: &str) -> Result<()> {
        self.repo_manager
            .remove(name, self.user_interaction.as_ref())
    }

    /// Prints the configured stage repos and their local state.
    pub fn repo_list(&self) -> Result<()> {
        self.repo_manager.list()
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
