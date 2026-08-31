//! Config precedence tests for CLI argument, config file, and default value hierarchy.
//!
//! This module verifies that configuration options follow the correct precedence:
//! CLI args > config file > defaults.

use std::fs;
use tempfile::TempDir;
use trellis::cli::{Cli, Commands, RootfsBuildArgs, RootfsTagArgs, SharedBuildArgs};
use trellis::config::TrellisConfig;

/// Creates a SharedBuildArgs with sensible test defaults.
fn create_default_shared_build_args() -> SharedBuildArgs {
    SharedBuildArgs {
        builder_tag: None,
        builder_stages: vec![],
        podman_build_cache: None,
        auto_clean: None,
        pacman_cache: None,
        aur_cache: None,
        stages_dir: None,
        extra_contexts: vec![],
        extra_mounts: vec![],
    }
}

/// Creates a RootfsBuildArgs with sensible test defaults.
fn create_default_rootfs_build_args() -> RootfsBuildArgs {
    RootfsBuildArgs {
        rootfs_base: None,
        rootfs_stages: vec![],
    }
}

/// Creates a RootfsTagArgs with sensible test defaults.
fn create_default_rootfs_tag_args() -> RootfsTagArgs {
    RootfsTagArgs { rootfs_tag: None }
}

/// Helper to create a minimal Cli struct for testing.
fn create_test_cli(
    config_path: Option<std::path::PathBuf>,
    builder_tag: Option<String>,
    rootfs_tag: Option<String>,
    stages_dir: Option<std::path::PathBuf>,
) -> Cli {
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag,
            stages_dir,
            ..create_default_shared_build_args()
        },
        rootfs_args: create_default_rootfs_build_args(),
        tag_args: RootfsTagArgs { rootfs_tag },
    };
    Cli {
        command,
        quiet: false,
        config_path,
        skip_root_check: true,
        non_interactive: false,
    }
}

// ============================================================================
// builder_tag precedence tests
// ============================================================================

#[test]
fn test_cli_overrides_config_file_for_builder_tag() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("config.toml");

    let config_content = r#"
[build]
builder_tag = "from-config"
"#;
    fs::write(&config_path, config_content).unwrap();

    let cli = create_test_cli(
        Some(config_path),
        Some("from-cli".to_string()), // CLI override
        None,
        None,
    );

    let config = TrellisConfig::new(cli).unwrap();
    assert_eq!(
        config.builder_tag, "from-cli",
        "CLI should override config file"
    );
}

#[test]
fn test_config_file_overrides_default_for_builder_tag() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("config.toml");

    let config_content = r#"
[build]
builder_tag = "from-config"
"#;
    fs::write(&config_path, config_content).unwrap();

    let cli = create_test_cli(
        Some(config_path),
        None, // No CLI override
        None,
        None,
    );

    let config = TrellisConfig::new(cli).unwrap();
    assert_eq!(
        config.builder_tag, "from-config",
        "Config file should override default"
    );
}

#[test]
fn test_default_used_when_no_cli_or_config_for_builder_tag() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("config.toml");

    // Write a config file without builder_tag
    let config_content = r#"
[build]
"#;
    fs::write(&config_path, config_content).unwrap();

    let cli = create_test_cli(
        Some(config_path),
        None, // No CLI override
        None,
        None,
    );

    let config = TrellisConfig::new(cli).unwrap();
    // Default from constants::containers::DEFAULT_BUILDER_TAG
    assert_eq!(
        config.builder_tag, "trellis-builder",
        "Default should be used when no CLI or config"
    );
}

// ============================================================================
// rootfs_tag precedence tests
// ============================================================================

#[test]
fn test_cli_overrides_config_for_rootfs_tag() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("config.toml");

    let config_content = r#"
[build]
rootfs_tag = "from-config"
"#;
    fs::write(&config_path, config_content).unwrap();

    let cli = create_test_cli(
        Some(config_path),
        None,
        Some("from-cli".to_string()), // CLI override
        None,
    );

    let config = TrellisConfig::new(cli).unwrap();
    assert_eq!(
        config.rootfs_tag, "from-cli",
        "CLI should override config file"
    );
}

#[test]
fn test_config_file_overrides_default_for_rootfs_tag() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("config.toml");

    let config_content = r#"
[build]
rootfs_tag = "from-config"
"#;
    fs::write(&config_path, config_content).unwrap();

    let cli = create_test_cli(
        Some(config_path),
        None,
        None, // No CLI override
        None,
    );

    let config = TrellisConfig::new(cli).unwrap();
    assert_eq!(
        config.rootfs_tag, "from-config",
        "Config file should override default"
    );
}

// ============================================================================
// stages_dir precedence tests
// ============================================================================

#[test]
fn test_cli_overrides_config_for_stages_dir() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("config.toml");
    let cli_stages_dir = temp_dir.path().join("cli-stages");
    let config_stages_dir = temp_dir.path().join("config-stages");

    // Create both directories
    fs::create_dir_all(&cli_stages_dir).unwrap();
    fs::create_dir_all(&config_stages_dir).unwrap();

    let config_content = format!(
        r#"
[environment]
stages_dir = "{}"
"#,
        config_stages_dir.display()
    );
    fs::write(&config_path, config_content).unwrap();

    let cli = create_test_cli(
        Some(config_path),
        None,
        None,
        Some(cli_stages_dir.clone()), // CLI override
    );

    let config = TrellisConfig::new(cli).unwrap();
    assert_eq!(
        config.stages_dir, cli_stages_dir,
        "CLI should override config file"
    );
}

#[test]
fn test_config_file_overrides_default_for_stages_dir() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("config.toml");
    let config_stages_dir = temp_dir.path().join("config-stages");

    fs::create_dir_all(&config_stages_dir).unwrap();

    let config_content = format!(
        r#"
[environment]
stages_dir = "{}"
"#,
        config_stages_dir.display()
    );
    fs::write(&config_path, config_content).unwrap();

    let cli = create_test_cli(
        Some(config_path),
        None,
        None,
        None, // No CLI override
    );

    let config = TrellisConfig::new(cli).unwrap();
    assert_eq!(
        config.stages_dir, config_stages_dir,
        "Config file should override default"
    );
}

// ============================================================================
// podman_build_cache precedence tests
// ============================================================================

#[test]
fn test_cli_overrides_config_for_podman_build_cache() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("config.toml");

    let config_content = r#"
[build]
podman_build_cache = false
"#;
    fs::write(&config_path, config_content).unwrap();

    // Create CLI with cache enabled
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            podman_build_cache: Some(true),
            ..create_default_shared_build_args()
        },
        rootfs_args: create_default_rootfs_build_args(),
        tag_args: create_default_rootfs_tag_args(),
    };
    let cli = Cli {
        command,
        quiet: false,
        config_path: Some(config_path),
        skip_root_check: true,
        non_interactive: false,
    };

    let config = TrellisConfig::new(cli).unwrap();
    assert!(
        config.podman_build_cache,
        "CLI should override config file (true vs false)"
    );
}

#[test]
fn test_config_file_sets_podman_build_cache() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("config.toml");

    let config_content = r#"
[build]
podman_build_cache = true
"#;
    fs::write(&config_path, config_content).unwrap();

    let cli = create_test_cli(Some(config_path), None, None, None);

    let config = TrellisConfig::new(cli).unwrap();
    assert!(
        config.podman_build_cache,
        "Config file should set cache to true"
    );
}

#[test]
fn test_default_podman_build_cache_is_false() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("config.toml");

    // Empty config file
    let config_content = r#"
[build]
"#;
    fs::write(&config_path, config_content).unwrap();

    let cli = create_test_cli(Some(config_path), None, None, None);

    let config = TrellisConfig::new(cli).unwrap();
    assert!(
        !config.podman_build_cache,
        "Default should be false for podman_build_cache"
    );
}

// ============================================================================
// stage repo config tests
// ============================================================================

#[test]
fn test_repos_passthrough_from_config_file() {
    let temp_dir = TempDir::new().unwrap();
    let stages_dir = temp_dir.path().join("stages");
    fs::create_dir_all(&stages_dir).unwrap();
    let config_path = temp_dir.path().join("config.toml");
    fs::write(
        &config_path,
        format!(
            "[build]\nrootfs_stages = [\"base\"]\n\n[environment]\nstages_dir = \"{}\"\n\n[repos.alpha]\nurl = \"https://example.com/alpha.git\"\n\n[repos.beta]\nurl = \"git@github.com:bar/beta.git\"\n",
            stages_dir.display()
        ),
    )
    .unwrap();

    let cli = create_test_cli(Some(config_path.clone()), None, None, Some(stages_dir));
    let config = TrellisConfig::new(cli).unwrap();

    assert_eq!(config.repos.len(), 2);
    assert_eq!(config.repos["alpha"].url, "https://example.com/alpha.git");
    assert_eq!(config.repos["beta"].url, "git@github.com:bar/beta.git");
    assert_eq!(config.config_path, config_path);
}

#[test]
fn test_repos_empty_and_repo_sync_false_by_default() {
    let temp_dir = TempDir::new().unwrap();
    let stages_dir = temp_dir.path().join("stages");
    fs::create_dir_all(&stages_dir).unwrap();
    let config_path = temp_dir.path().join("config.toml");
    fs::write(&config_path, "[build]\n").unwrap();

    let cli = create_test_cli(Some(config_path), None, None, Some(stages_dir));
    let config = TrellisConfig::new(cli).unwrap();

    assert!(config.repos.is_empty());
    assert!(!config.repo_sync);
}

#[test]
fn test_repo_sync_from_config_file() {
    let temp_dir = TempDir::new().unwrap();
    let stages_dir = temp_dir.path().join("stages");
    fs::create_dir_all(&stages_dir).unwrap();
    let config_path = temp_dir.path().join("config.toml");
    fs::write(&config_path, "[build]\nrepo_sync = true\n").unwrap();

    let cli = create_test_cli(Some(config_path), None, None, Some(stages_dir));
    let config = TrellisConfig::new(cli).unwrap();

    assert!(config.repo_sync);
}

/// Helper to create a minimal Cli struct with the Update command for testing.
fn create_test_update_cli(
    config_path: Option<std::path::PathBuf>,
    stages_dir: Option<std::path::PathBuf>,
    repo_sync: Option<bool>,
) -> Cli {
    let command = Commands::Update {
        resume: false,
        force_resume: false,
        resume_from: None,
        repo_sync,
        build_args: SharedBuildArgs {
            stages_dir,
            ..create_default_shared_build_args()
        },
        rootfs_args: create_default_rootfs_build_args(),
        tag_args: create_default_rootfs_tag_args(),
    };
    Cli {
        command,
        quiet: false,
        config_path,
        skip_root_check: true,
        non_interactive: false,
    }
}

#[test]
fn test_repo_sync_cli_overrides_config_file() {
    let temp_dir = TempDir::new().unwrap();
    let stages_dir = temp_dir.path().join("stages");
    fs::create_dir_all(&stages_dir).unwrap();
    let config_path = temp_dir.path().join("config.toml");
    fs::write(&config_path, "[build]\nrepo_sync = false\n").unwrap();

    let config = TrellisConfig::new(create_test_update_cli(
        Some(config_path),
        Some(stages_dir),
        Some(true),
    ))
    .unwrap();
    assert!(
        config.repo_sync,
        "CLI --repo-sync true should override file false"
    );
}

#[test]
fn test_repo_sync_cli_false_overrides_config_file_true() {
    let temp_dir = TempDir::new().unwrap();
    let stages_dir = temp_dir.path().join("stages");
    fs::create_dir_all(&stages_dir).unwrap();
    let config_path = temp_dir.path().join("config.toml");
    fs::write(&config_path, "[build]\nrepo_sync = true\n").unwrap();

    let config = TrellisConfig::new(create_test_update_cli(
        Some(config_path),
        Some(stages_dir),
        Some(false),
    ))
    .unwrap();
    assert!(
        !config.repo_sync,
        "CLI --repo-sync false should override file true"
    );
}
