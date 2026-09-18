use anyhow::{anyhow, Result};
use std::{fs, sync::Arc};

use super::{
    common::{compute_stage_tag, TrellisMessaging},
    constants::labels,
    discovery::ContainerfileDiscovery,
    execution::execute_with_dispatch,
    executor::CommandExecutor,
};
use crate::config::TrellisConfig;

/// Type of container build operation.
#[derive(Debug, Clone, Copy)]
pub enum BuildType {
    Builder,
    Rootfs,
}

/// Appends recovery guidance after an error's `Display` text while keeping the
/// original error reachable as its source, so anyhow cause chains survive.
#[derive(Debug)]
struct BuildFailureWithFooter {
    error: anyhow::Error,
    footer: String,
}

impl std::fmt::Display for BuildFailureWithFooter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}\n{}", self.error, self.footer)
    }
}

impl std::error::Error for BuildFailureWithFooter {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.error.as_ref())
    }
}

/// Builder for constructing podman commands with type safety.
pub struct PodmanCommandBuilder {
    args: Vec<String>,
}

impl Default for PodmanCommandBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl PodmanCommandBuilder {
    pub fn new() -> Self {
        Self { args: Vec::new() }
    }

    /// Creates a new build command with standard capabilities
    pub fn new_build_command() -> Self {
        Self::new()
            .network_host()
            .add_capability("sys_admin")
            .add_capability("mknod")
            .squash()
            .label(labels::TRELLIS_MANAGED_KEY, "true")
    }

    pub fn no_cache(mut self, no_cache: bool) -> Self {
        if no_cache {
            self.args.push("--no-cache".to_string());
        }
        self
    }

    pub fn network_host(mut self) -> Self {
        self.args.extend(["--net".to_string(), "host".to_string()]);
        self
    }

    pub fn add_capability(mut self, cap: &str) -> Self {
        self.args.extend(["--cap-add".to_string(), cap.to_string()]);
        self
    }

    pub fn squash(mut self) -> Self {
        self.args.push("--squash".to_string());
        self
    }

    pub fn layers(mut self, enabled: bool) -> Self {
        if !enabled {
            self.args.push("--layers=false".to_string());
        }
        self
    }

    pub fn containerfile<P: AsRef<std::path::Path>>(mut self, path: P) -> Self {
        self.args.extend([
            "-f".to_string(),
            path.as_ref().to_string_lossy().to_string(),
        ]);
        self
    }

    pub fn build_arg(mut self, key: &str, value: &str) -> Self {
        self.args
            .extend(["--build-arg".to_string(), format!("{key}={value}")]);
        self
    }

    pub fn target(mut self, target: &str) -> Self {
        self.args
            .extend(["--target".to_string(), target.to_string()]);
        self
    }

    pub fn tag(mut self, tag: &str) -> Self {
        self.args.extend(["-t".to_string(), tag.to_string()]);
        self
    }

    pub fn label(mut self, key: &str, value: &str) -> Self {
        self.args
            .extend(["--label".to_string(), format!("{key}={value}")]);
        self
    }

    pub fn volume(mut self, mount: &str) -> Self {
        self.args.extend(["-v".to_string(), mount.to_string()]);
        self
    }

    pub fn build_context(mut self, context: &str) -> Self {
        self.args
            .extend(["--build-context".to_string(), context.to_string()]);
        self
    }

    /// Finalizes and returns the collected arguments for `podman build`.
    ///
    /// Named `build_args` to match the command type (`podman build`).
    /// See also: `PodmanRunCommandBuilder::run_args` for the run equivalent.
    pub fn build_args(self) -> Vec<String> {
        self.args
    }
}

/// Handles container building operations.
pub struct ContainerBuilder<'a> {
    config: &'a TrellisConfig,
    discovery: ContainerfileDiscovery<'a>,
    executor: Arc<dyn CommandExecutor>,
}

impl<'a> TrellisMessaging for ContainerBuilder<'a> {}

impl<'a> ContainerBuilder<'a> {
    pub fn new(config: &'a TrellisConfig, executor: Arc<dyn CommandExecutor>) -> Self {
        Self {
            config,
            discovery: ContainerfileDiscovery::new(config),
            executor,
        }
    }

    /// Determines the base image for a given stage in the build process.
    /// This method is primarily for testing the base image selection logic.
    pub fn determine_base_image(&self, build_type: BuildType, last_stage: &str) -> String {
        if last_stage.is_empty() {
            match build_type {
                BuildType::Rootfs => self.config.rootfs_base.clone(),
                BuildType::Builder => "scratch".to_string(),
            }
        } else {
            format!("localhost/{last_stage}")
        }
    }

    /// Builds a multi-stage container with improved error handling and resource management.
    ///
    /// # Arguments
    ///
    /// * `image_prefix` - Semantic prefix for intermediate image tags (e.g., "stage", "builder")
    /// * `final_tag` - Tag for the final image
    /// * `build_stages` - List of stages to build (may be subset when resuming)
    /// * `build_type` - Type of build (Builder or Rootfs)
    /// * `base_image_override` - Override base image for the first stage (used when resuming)
    pub fn build_multistage_container(
        &self,
        image_prefix: &str,
        final_tag: &str,
        build_stages: &[String],
        build_type: BuildType,
        base_image_override: Option<&str>,
    ) -> Result<()> {
        // Validate all containerfiles exist upfront
        self.discovery.validate_stages(build_stages)?;

        let mut last_stage = String::new();

        for (i, build_stage) in build_stages.iter().enumerate() {
            let (group, stage) = ContainerfileDiscovery::parse_stage_name(build_stage);

            let is_final = i == build_stages.len() - 1;
            let tag = compute_stage_tag(build_stage, image_prefix, final_tag, is_final);

            // For "group:stage" syntax, look for Containerfile.group containing stage target
            let containerfile_path = if stage != group {
                // group:stage syntax - look for file named after group
                self.discovery.find_containerfile(&group)?
            } else {
                // simple stage name - look for file named after stage
                self.discovery.find_containerfile(&stage)?
            };

            self.msg(&format!(
                "Building stage {}/{}: {} -> {}",
                i + 1,
                build_stages.len(),
                build_stage,
                tag
            ));

            // For the first stage, use base_image_override if provided (resume case),
            // otherwise use rootfs_base; for subsequent stages, use the previous stage
            let base_image = if let (0, Some(ref override_tag)) = (i, &base_image_override) {
                format!("localhost/{}", override_tag)
            } else {
                self.determine_base_image(build_type, &last_stage)
            };

            let mut builder = PodmanCommandBuilder::new_build_command()
                .containerfile(&containerfile_path)
                .build_arg("BASE_IMAGE", &base_image)
                .target(&stage)
                .tag(&tag)
                .no_cache(!self.config.podman_build_cache)
                .layers(self.config.podman_build_cache);

            // Add rootfs-specific configuration
            if matches!(build_type, BuildType::Rootfs) {
                builder = self.add_rootfs_config(builder)?;
            }

            // Execute build using injected executor
            let build_args = builder.build_args();
            let context_msg = format!("Failed to build stage: {build_stage}");

            // Clone executor twice for the two FnOnce closures (each needs ownership)
            let executor1 = Arc::clone(&self.executor);
            let executor2 = Arc::clone(&self.executor);
            let args1 = build_args.clone();
            let args2 = build_args;

            if let Err(e) = execute_with_dispatch(
                self.config.quiet,
                "podman build",
                &context_msg,
                move || executor1.podman_build(&args1),
                move || executor2.podman_build_streaming(&args2),
            ) {
                return Err(BuildFailureWithFooter {
                    error: e,
                    footer: self.recovery_footer(build_type, build_stages, i),
                }
                .into());
            }

            last_stage = tag;
        }

        Ok(())
    }

    /// Recovery guidance appended after a failed stage build.
    ///
    /// The failed stage and last successful stage are read from
    /// `build_stages` via `failed_index`; stage names are the config-list
    /// entries (`--resume-from` accepts the same names).
    fn recovery_footer(
        &self,
        build_type: BuildType,
        build_stages: &[String],
        failed_index: usize,
    ) -> String {
        let failed_stage = &build_stages[failed_index];
        match build_type {
            BuildType::Builder => format!(
                "Builder build failed during stage {failed_stage}. Once the issue is resolved, re-run 'trls build-builder'."
            ),
            BuildType::Rootfs => {
                let verb = if self.config.update_command {
                    "update"
                } else {
                    "build"
                };
                let last_successful = failed_index.checked_sub(1).map(|p| build_stages[p].as_str());
                match last_successful {
                    Some(last) => format!(
                        "Build failed during stage {failed_stage}. Once the issue is resolved, resume build with 'trls {verb} --resume-from {last}'."
                    ),
                    None if self.config.resume => format!(
                        "Build failed during stage {failed_stage}. Once the issue is resolved, resume build with 'trls {verb} --resume'."
                    ),
                    None => format!(
                        "Build failed during stage {failed_stage}. Once the issue is resolved, re-run 'trls {verb}'."
                    ),
                }
            }
        }
    }

    /// Adds rootfs-specific configuration to the podman command builder.
    fn add_rootfs_config(&self, mut builder: PodmanCommandBuilder) -> Result<PodmanCommandBuilder> {
        // Add build contexts
        for context in &self.config.extra_contexts {
            builder = builder.build_context(context);
        }

        // Add cache directories
        builder = self.add_cache_mount(
            builder,
            &self.config.pacman_cache,
            "pacman",
            "/var/cache/pacman/pkg",
        )?;
        builder = self.add_cache_mount(
            builder,
            &self.config.aur_cache,
            "AUR",
            "/var/cache/trellis/aur",
        )?;

        // Add hooks directory
        if let Some(hooks_dir) = &self.config.hooks_dir {
            let hooks_path = hooks_dir.display().to_string();
            builder = builder
                .volume(&format!("{hooks_path}:{hooks_path}"))
                .build_arg("HOOKS_DIR", &hooks_path);
        }

        // Add extra mounts
        for mount in &self.config.extra_mounts {
            let mount_path = mount.display().to_string();
            builder = builder.volume(&format!("{mount_path}:{mount_path}"));
        }

        Ok(builder)
    }

    /// Adds cache mount configuration with proper validation and error categorization.
    fn add_cache_mount(
        &self,
        mut builder: PodmanCommandBuilder,
        cache_path: &Option<std::path::PathBuf>,
        cache_name: &str,
        container_path: &str,
    ) -> Result<PodmanCommandBuilder> {
        if let Some(cache_dir) = cache_path {
            // Try to create the cache directory
            if let Err(e) = fs::create_dir_all(cache_dir) {
                let error_msg =
                    format!("Failed to create {cache_name} cache directory: {cache_dir:?} - {e}");
                self.warning(&error_msg);

                // Categorize the error for better user feedback
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    return Err(anyhow!(
                        "Permission denied creating {cache_name} cache directory. Try running with elevated privileges or choose a different cache location."
                    ));
                } else {
                    return Err(anyhow!("{error_msg}"));
                }
            }

            // Verify the directory is accessible and writable
            match cache_dir.metadata() {
                Ok(metadata) => {
                    if metadata.permissions().readonly() {
                        let error_msg =
                            format!("{cache_name} cache directory is read-only: {cache_dir:?}");
                        self.warning(&error_msg);
                        return Err(anyhow!("{error_msg}"));
                    }

                    builder = builder.volume(&format!("{}:{container_path}", cache_dir.display()));
                    self.msg(&format!(
                        "Using {cache_name} cache: {}",
                        cache_dir.display()
                    ));
                }
                Err(e) => {
                    let error_msg =
                        format!("Cannot access {cache_name} cache directory: {cache_dir:?} - {e}");
                    self.warning(&error_msg);
                    return Err(anyhow!("{error_msg}"));
                }
            }
        }
        Ok(builder)
    }
}
