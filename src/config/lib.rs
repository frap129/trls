use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{
    cli::Cli,
    trellis::constants::{containers, paths},
};

use super::merger::{
    merge_option_config, merge_optional_string, merge_vec_config, merge_vec_pathbuf_config,
    BoolMerger,
};
use super::validator::ConfigValidator;

#[derive(Debug, Deserialize, Serialize)]
pub struct Config {
    pub build: Option<BuildConfig>,
    pub environment: Option<EnvironmentConfig>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct BuildConfig {
    pub builder_stages: Option<Vec<String>>,
    pub rootfs_stages: Option<Vec<String>>,
    pub rootfs_base: Option<String>,
    pub builder_tag: Option<String>,
    pub rootfs_tag: Option<String>,
    pub podman_build_cache: Option<bool>,
    pub auto_clean: Option<bool>,
    pub extra_contexts: Option<Vec<String>>,
    pub extra_mounts: Option<Vec<PathBuf>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct EnvironmentConfig {
    pub pacman_cache: Option<PathBuf>,
    pub aur_cache: Option<PathBuf>,
    pub stages_dir: Option<PathBuf>,
    pub hooks_dir: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            build: Some(BuildConfig {
                builder_stages: None,
                rootfs_stages: None,
                rootfs_base: Some("scratch".to_string()),
                builder_tag: Some(containers::DEFAULT_BUILDER_TAG.to_string()),
                rootfs_tag: Some(containers::DEFAULT_ROOTFS_TAG.to_string()),
                podman_build_cache: Some(false),
                auto_clean: Some(false),
                extra_contexts: None,
                extra_mounts: None,
            }),
            environment: Some(EnvironmentConfig {
                pacman_cache: Some(PathBuf::from(paths::DEFAULT_PACMAN_CACHE)),
                aur_cache: Some(PathBuf::from(paths::DEFAULT_AUR_CACHE)),
                stages_dir: None,
                hooks_dir: Some(PathBuf::from(paths::DEFAULT_HOOKS_DIR)),
            }),
        }
    }
}

#[derive(Debug)]
pub struct TrellisConfig {
    pub builder_stages: Vec<String>,
    pub builder_tag: String,
    pub podman_build_cache: bool,
    pub auto_clean: bool,
    pub pacman_cache: Option<PathBuf>,
    pub aur_cache: Option<PathBuf>,
    pub stages_dir: PathBuf,
    pub rootfs_stages: Vec<String>,
    pub rootfs_base: String,
    pub extra_contexts: Vec<String>,
    pub extra_mounts: Vec<PathBuf>,
    pub rootfs_tag: String,
    pub hooks_dir: Option<PathBuf>,
    pub quiet: bool,
    pub non_interactive: bool,
    pub dry_run: bool,
    pub resume: bool,
    pub force_resume: bool,
    /// Target stage name for --resume-from (overrides auto-detection)
    pub resume_from: Option<String>,
}

impl TrellisConfig {
    /// Creates a new TrellisConfig by merging CLI arguments with configuration file values.
    ///
    /// This is the main entry point for configuration loading. It orchestrates a pipeline of:
    /// 1. Config path resolution (CLI override or default)
    /// 2. File loading and parsing (TOML format)
    /// 3. Config merging (CLI > File > Default precedence)
    /// 4. Validation (paths, cross-dependencies)
    ///
    /// CLI arguments take precedence over configuration file values, which take precedence
    /// over default values.
    ///
    /// # Errors
    ///
    /// Returns an error if the configuration file exists but cannot be read or parsed,
    /// or if validation fails.
    pub fn new(cli: Cli) -> Result<Self> {
        // Step 1: Resolve which config file to load
        let config_path = Self::resolve_config_path(cli.config_path.as_ref());

        // Step 2: Load and parse the config file
        let file_config = Self::load_from_file(&config_path)?;

        // Step 3: Merge CLI, file, and default values
        let config = Self::merge_configs(&cli, &file_config);

        // Step 4: Validate the complete configuration
        ConfigValidator::validate_complete(&config)?;

        Ok(config)
    }

    /// Resolves the configuration file path.
    ///
    /// Uses the CLI-provided path if given, otherwise falls back to the default path.
    fn resolve_config_path(cli_path: Option<&PathBuf>) -> PathBuf {
        cli_path
            .cloned()
            .unwrap_or_else(|| PathBuf::from(paths::DEFAULT_CONFIG_PATH))
    }

    /// Loads and parses the configuration file.
    ///
    /// If the file exists, reads and parses it as TOML. If the file doesn't exist,
    /// returns the default configuration.
    ///
    /// # Errors
    ///
    /// Returns an error if the file exists but cannot be read or parsed.
    fn load_from_file(config_path: &Path) -> Result<Config> {
        if config_path.exists() {
            let content = fs::read_to_string(config_path)
                .with_context(|| format!("Failed to read config file: {config_path:?}"))?;
            toml::from_str::<Config>(&content)
                .with_context(|| format!("Failed to parse config file: {config_path:?}"))
        } else {
            Ok(Config::default())
        }
    }

    /// Merges CLI arguments, file configuration, and defaults into a `TrellisConfig`.
    ///
    /// Precedence order: CLI > File > Default
    fn merge_configs(cli: &Cli, file_config: &Config) -> Self {
        let build_config = file_config.build.as_ref();
        let env_config = file_config.environment.as_ref();

        TrellisConfig {
            builder_stages: merge_vec_config(
                &cli.builder_stages,
                Self::get_build_field(build_config, |b| &b.builder_stages)
                    .as_deref()
                    .unwrap_or(&[]),
                Vec::new(),
            ),
            rootfs_stages: merge_vec_config(
                &cli.rootfs_stages,
                Self::get_build_field(build_config, |b| &b.rootfs_stages)
                    .as_deref()
                    .unwrap_or(&[]),
                Vec::new(),
            ),
            rootfs_base: merge_optional_string(
                cli.rootfs_base.clone(),
                Self::get_build_field(build_config, |b| &b.rootfs_base),
                "scratch".to_string(),
            ),
            extra_contexts: merge_vec_config(
                &cli.extra_contexts,
                Self::get_build_field(build_config, |b| &b.extra_contexts)
                    .as_deref()
                    .unwrap_or(&[]),
                Vec::new(),
            ),
            extra_mounts: merge_vec_pathbuf_config(
                &cli.extra_mounts,
                Self::get_build_field(build_config, |b| &b.extra_mounts)
                    .as_deref()
                    .unwrap_or(&[]),
                Vec::new(),
            ),
            builder_tag: merge_optional_string(
                cli.builder_tag.clone(),
                Self::get_build_field(build_config, |b| &b.builder_tag),
                containers::DEFAULT_BUILDER_TAG.to_string(),
            ),
            rootfs_tag: merge_optional_string(
                cli.rootfs_tag.clone(),
                Self::get_build_field(build_config, |b| &b.rootfs_tag),
                containers::DEFAULT_ROOTFS_TAG.to_string(),
            ),
            podman_build_cache: BoolMerger::merge(
                cli.podman_build_cache,
                build_config.and_then(|b| b.podman_build_cache),
                false,
            ),
            auto_clean: BoolMerger::merge(
                cli.auto_clean,
                build_config.and_then(|b| b.auto_clean),
                false,
            ),
            pacman_cache: merge_option_config(
                &cli.pacman_cache,
                &Self::get_env_field(env_config, |e| &e.pacman_cache),
                None,
            ),
            aur_cache: merge_option_config(
                &cli.aur_cache,
                &Self::get_env_field(env_config, |e| &e.aur_cache),
                None,
            ),
            stages_dir: cli
                .stages_dir
                .clone()
                .or_else(|| env_config.and_then(|e| e.stages_dir.clone()))
                .unwrap_or_else(|| PathBuf::from(paths::DEFAULT_STAGES_DIR)),
            hooks_dir: Self::resolve_hooks_dir(env_config),
            quiet: cli.quiet,
            non_interactive: cli.non_interactive,
            dry_run: false,
            resume: false,
            force_resume: false,
            resume_from: None,
        }
    }

    /// Resolves the hooks directory with proper existence checking.
    fn resolve_hooks_dir(env_config: Option<&EnvironmentConfig>) -> Option<PathBuf> {
        let hooks_dir = env_config
            .and_then(|e| e.hooks_dir.clone())
            .unwrap_or_else(|| PathBuf::from(paths::DEFAULT_HOOKS_DIR));
        hooks_dir.exists().then_some(hooks_dir)
    }

    /// Helper function to consolidate build config field access patterns.
    fn get_build_field<T: Clone>(
        build_config: Option<&BuildConfig>,
        field_getter: fn(&BuildConfig) -> &Option<T>,
    ) -> Option<T> {
        build_config.and_then(|b| field_getter(b).clone())
    }

    /// Helper function to consolidate environment config field access patterns.
    fn get_env_field<T: Clone>(
        env_config: Option<&EnvironmentConfig>,
        field_getter: fn(&EnvironmentConfig) -> &Option<T>,
    ) -> Option<T> {
        env_config.and_then(|e| field_getter(e).clone())
    }
}
