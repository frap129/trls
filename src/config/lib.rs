use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{
    cli::{Cli, Commands, RootfsBuildArgs, RootfsTagArgs, SharedBuildArgs},
    trellis::constants::{containers, paths},
};

use super::merger::{
    merge_option_config, merge_optional_string, merge_vec_config, merge_vec_pathbuf_config,
    BoolMerger,
};
use super::validator::ConfigValidator;

#[derive(Debug, Deserialize, Serialize, PartialEq)]
pub struct Config {
    pub build: Option<BuildConfig>,
    pub environment: Option<EnvironmentConfig>,
    /// Stage repos declared as `[repos.<name>]` tables.
    pub repos: Option<BTreeMap<String, RepoConfig>>,
}

/// A single stage repo entry under `[repos.<name>]`.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct RepoConfig {
    pub url: String,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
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
    /// Auto-sync stage repos before `update` builds.
    pub repo_sync: Option<bool>,
}

#[derive(Debug, Deserialize, Serialize, PartialEq)]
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
                repo_sync: None,
            }),
            environment: Some(EnvironmentConfig {
                pacman_cache: Some(PathBuf::from(paths::DEFAULT_PACMAN_CACHE)),
                aur_cache: Some(PathBuf::from(paths::DEFAULT_AUR_CACHE)),
                stages_dir: None,
                hooks_dir: Some(PathBuf::from(paths::DEFAULT_HOOKS_DIR)),
            }),
            repos: None,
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
    /// Whether the active command is `trls update` (false in `merge_configs`,
    /// set to `true` in `TrellisApp::apply_command_flags`).
    pub update_command: bool,
    /// Stage repos from `[repos.<name>]` config tables (empty when unset; never CLI-set).
    /// Synced by `RepoManager` before `update` builds when `repo_sync` is enabled.
    pub repos: BTreeMap<String, RepoConfig>,
    /// Whether `update` auto-syncs stage repos before building.
    /// Precedence: CLI `--repo-sync` > `[build].repo_sync` > default `false`.
    /// CLI override applies only to the `Update` command.
    pub repo_sync: bool,
    /// Resolved config file path used at load time (CLI override or default).
    /// Read by `RepoManager` when adding, syncing bookkeeping for, or removing repos.
    pub config_path: PathBuf,
}

impl TrellisConfig {
    /// Creates a new TrellisConfig by merging CLI arguments with configuration file values.
    ///
    /// This is the main entry point for configuration loading. It orchestrates a pipeline of:
    /// 1. Config path resolution (CLI override or default)
    /// 2. File loading and parsing (TOML format)
    /// 3. Build arg extraction (from subcommand structs)
    /// 4. Config merging (CLI > File > Default precedence)
    /// 5. Validation (paths, cross-dependencies)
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

        // Step 3: Extract build args from the command variant
        let (build_args, rootfs_args, tag_args) = Self::extract_build_args(&cli.command);

        // Step 4: Merge CLI, file, and default values
        let config = Self::merge_configs(
            &cli,
            build_args,
            rootfs_args,
            tag_args,
            &file_config,
            &config_path,
        );

        // Step 5: Validate the complete configuration
        ConfigValidator::validate_complete(&config)?;

        Ok(config)
    }

    /// Extracts build args from the command variant.
    ///
    /// Returns optional references to the shared arg structs based on which command
    /// variant is active. This allows merge_configs to handle commands that don't
    /// have certain arg groups (e.g., Clean has no build args).
    fn extract_build_args(
        command: &Commands,
    ) -> (
        Option<&SharedBuildArgs>,
        Option<&RootfsBuildArgs>,
        Option<&RootfsTagArgs>,
    ) {
        match command {
            Commands::Build {
                build_args,
                rootfs_args,
                tag_args,
                ..
            } => (Some(build_args), Some(rootfs_args), Some(tag_args)),
            Commands::Update {
                build_args,
                rootfs_args,
                tag_args,
                ..
            } => (Some(build_args), Some(rootfs_args), Some(tag_args)),
            Commands::BuildBuilder { build_args } => (Some(build_args), None, None),
            Commands::Run { tag_args, .. } => (None, None, Some(tag_args)),
            Commands::Image { tag_args, .. } => (None, None, Some(tag_args)),
            Commands::Clean { .. } | Commands::Repo { .. } => (None, None, None),
        }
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
    ///
    /// The build arg struct references may be None if the current command doesn't
    /// use those args (e.g., Clean command has no build args). In that case,
    /// file config and defaults are used.
    fn merge_configs(
        cli: &Cli,
        build_args: Option<&SharedBuildArgs>,
        rootfs_args: Option<&RootfsBuildArgs>,
        tag_args: Option<&RootfsTagArgs>,
        file_config: &Config,
        config_path: &Path,
    ) -> Self {
        let build_config = file_config.build.as_ref();
        let env_config = file_config.environment.as_ref();

        // Helper closures for accessing arg struct fields with fallback to empty
        let empty_strings: Vec<String> = Vec::new();
        let empty_paths: Vec<PathBuf> = Vec::new();

        TrellisConfig {
            builder_stages: merge_vec_config(
                build_args
                    .map(|a| &a.builder_stages)
                    .unwrap_or(&empty_strings),
                Self::get_build_field(build_config, |b| &b.builder_stages)
                    .as_deref()
                    .unwrap_or(&[]),
                Vec::new(),
            ),
            rootfs_stages: merge_vec_config(
                rootfs_args
                    .map(|a| &a.rootfs_stages)
                    .unwrap_or(&empty_strings),
                Self::get_build_field(build_config, |b| &b.rootfs_stages)
                    .as_deref()
                    .unwrap_or(&[]),
                Vec::new(),
            ),
            rootfs_base: merge_optional_string(
                rootfs_args.and_then(|a| a.rootfs_base.clone()),
                Self::get_build_field(build_config, |b| &b.rootfs_base),
                "scratch".to_string(),
            ),
            extra_contexts: merge_vec_config(
                build_args
                    .map(|a| &a.extra_contexts)
                    .unwrap_or(&empty_strings),
                Self::get_build_field(build_config, |b| &b.extra_contexts)
                    .as_deref()
                    .unwrap_or(&[]),
                Vec::new(),
            ),
            extra_mounts: merge_vec_pathbuf_config(
                build_args.map(|a| &a.extra_mounts).unwrap_or(&empty_paths),
                Self::get_build_field(build_config, |b| &b.extra_mounts)
                    .as_deref()
                    .unwrap_or(&[]),
                Vec::new(),
            ),
            builder_tag: merge_optional_string(
                build_args.and_then(|a| a.builder_tag.clone()),
                Self::get_build_field(build_config, |b| &b.builder_tag),
                containers::DEFAULT_BUILDER_TAG.to_string(),
            ),
            rootfs_tag: merge_optional_string(
                tag_args.and_then(|a| a.rootfs_tag.clone()),
                Self::get_build_field(build_config, |b| &b.rootfs_tag),
                containers::DEFAULT_ROOTFS_TAG.to_string(),
            ),
            podman_build_cache: BoolMerger::merge(
                build_args.and_then(|a| a.podman_build_cache),
                build_config.and_then(|b| b.podman_build_cache),
                false,
            ),
            auto_clean: BoolMerger::merge(
                build_args.and_then(|a| a.auto_clean),
                build_config.and_then(|b| b.auto_clean),
                false,
            ),
            pacman_cache: merge_option_config(
                &build_args.and_then(|a| a.pacman_cache.clone()),
                &Self::get_env_field(env_config, |e| &e.pacman_cache),
                None,
            ),
            aur_cache: merge_option_config(
                &build_args.and_then(|a| a.aur_cache.clone()),
                &Self::get_env_field(env_config, |e| &e.aur_cache),
                None,
            ),
            stages_dir: build_args
                .and_then(|a| a.stages_dir.clone())
                .or_else(|| env_config.and_then(|e| e.stages_dir.clone()))
                .unwrap_or_else(|| PathBuf::from(paths::DEFAULT_STAGES_DIR)),
            hooks_dir: Self::resolve_hooks_dir(env_config),
            quiet: cli.quiet,
            non_interactive: cli.non_interactive,
            dry_run: false,
            resume: false,
            force_resume: false,
            resume_from: None,
            update_command: false,
            repos: file_config.repos.clone().unwrap_or_default(),
            // Mirrored in TrellisApp::apply_command_flags (idempotent second
            // application) — keep in sync.
            repo_sync: BoolMerger::merge(
                match &cli.command {
                    Commands::Update { repo_sync, .. } => *repo_sync,
                    _ => None,
                },
                build_config.and_then(|b| b.repo_sync),
                false,
            ),
            config_path: config_path.to_path_buf(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_repos_config_round_trip() {
        let input = r#"
[build]
repo_sync = true

[repos.alpha]
url = "https://example.com/alpha.git"

[repos.beta]
url = "git@github.com:bar/beta.git"
"#;
        let config: Config = toml::from_str(input).unwrap();
        let repos = config.repos.as_ref().unwrap();
        assert_eq!(repos.len(), 2);
        assert_eq!(repos["beta"].url, "git@github.com:bar/beta.git");
        assert_eq!(config.build.as_ref().unwrap().repo_sync, Some(true));

        let serialized = toml::to_string(&config).unwrap();
        let reparsed: Config = toml::from_str(&serialized).unwrap();
        assert_eq!(reparsed, config);

        // BTreeMap yields deterministic, alphabetical `[repos.<name>]` tables.
        let alpha = serialized.find("[repos.alpha]").unwrap();
        let beta = serialized.find("[repos.beta]").unwrap();
        assert!(alpha < beta);
    }

    #[test]
    fn test_repos_absent_parses_as_none() {
        let config: Config = toml::from_str("[build]\nbuilder_tag = \"t\"\n").unwrap();
        assert!(config.repos.is_none());
    }

    #[test]
    fn test_duplicate_repo_tables_rejected_by_toml() {
        let result = toml::from_str::<Config>("[repos.a]\nurl = \"x\"\n\n[repos.a]\nurl = \"y\"\n");
        assert!(
            result.is_err(),
            "duplicate [repos.a] tables must fail TOML parsing"
        );
    }
}
