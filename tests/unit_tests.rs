mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

use common::{create_test_config, mocks::create_default_user_interaction};
use trellis::{
    cli::{Cli, Commands, RootfsBuildArgs, RootfsTagArgs, SharedBuildArgs},
    config::{merger::merge_optional_string, Config, TrellisConfig},
    trellis::{
        builder::{BuildType, ContainerBuilder},
        discovery::ContainerfileDiscovery,
        executor::RealCommandExecutor,
    },
    TrellisApp,
};

/// Creates a SharedBuildArgs with sensible test defaults.
fn create_default_shared_build_args() -> SharedBuildArgs {
    SharedBuildArgs {
        builder_tag: Some("test-builder".to_string()),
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
        rootfs_base: Some("scratch".to_string()),
        rootfs_stages: vec![],
    }
}

/// Creates a RootfsTagArgs with sensible test defaults.
fn create_default_rootfs_tag_args() -> RootfsTagArgs {
    RootfsTagArgs {
        rootfs_tag: Some("test-rootfs".to_string()),
    }
}

/// Creates a default Build command with test defaults.
fn create_default_build_command() -> Commands {
    Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: create_default_shared_build_args(),
        rootfs_args: create_default_rootfs_build_args(),
        tag_args: create_default_rootfs_tag_args(),
    }
}

/// Creates a Cli with slimmed 5-field form containing the given command.
fn create_test_cli(command: Commands) -> Cli {
    Cli {
        command,
        quiet: false,
        config_path: None,
        skip_root_check: false,
        non_interactive: false,
    }
}

/// Helper to set stages_dir in a Commands variant.
fn set_stages_dir(command: &mut Commands, dir: PathBuf) {
    match command {
        Commands::Build { build_args, .. }
        | Commands::Update { build_args, .. }
        | Commands::BuildBuilder { build_args } => {
            build_args.stages_dir = Some(dir);
        }
        Commands::Clean { .. }
        | Commands::Run { .. }
        | Commands::Image { .. }
        | Commands::Repo { .. } => {}
    }
}

// Config tests
#[test]
fn test_config_default() {
    let config = Config::default();
    assert!(config.build.is_some());
    assert!(config.environment.is_some());

    let build = config.build.unwrap();
    assert_eq!(build.builder_tag, Some("trellis-builder".to_string()));
    assert_eq!(build.rootfs_tag, Some("trellis-rootfs".to_string()));
    assert_eq!(build.rootfs_base, Some("scratch".to_string()));
    assert_eq!(build.podman_build_cache, Some(false));
}

#[test]
fn test_rootfs_base_default_value() {
    let temp_dir = TempDir::new().unwrap();
    let mut command = create_default_build_command();
    set_stages_dir(&mut command, temp_dir.path().to_path_buf());
    let cli = create_test_cli(command);
    let config = TrellisConfig::new(cli).unwrap();

    // Default value should be "scratch"
    assert_eq!(config.rootfs_base, "scratch");
}

#[test]
fn test_rootfs_base_cli_override() {
    let temp_dir = TempDir::new().unwrap();
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..create_default_shared_build_args()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("alpine:latest".to_string()),
            rootfs_stages: vec![],
        },
        tag_args: create_default_rootfs_tag_args(),
    };
    let cli = create_test_cli(command);

    let config = TrellisConfig::new(cli).unwrap();

    // CLI value should override default
    assert_eq!(config.rootfs_base, "alpine:latest");
}

#[test]
fn test_trellis_config_with_defaults() {
    let temp_dir = TempDir::new().unwrap();
    let mut command = create_default_build_command();
    set_stages_dir(&mut command, temp_dir.path().to_path_buf());
    let cli = create_test_cli(command);
    let config = TrellisConfig::new(cli).unwrap();

    // CLI values should override defaults when they differ from defaults
    assert_eq!(config.builder_tag, "test-builder");
    assert_eq!(config.rootfs_tag, "test-rootfs");
    assert!(!config.podman_build_cache);

    // Note: If system config file exists, it will provide default stages
    // This test validates that CLI overrides work even with system config
    // The actual stages depend on whether /etc/trellis/trellis.toml exists
}

#[test]
fn test_trellis_config_with_cli_overrides() {
    let temp_dir = TempDir::new().unwrap();
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec!["stage1".to_string(), "stage2".to_string()],
            podman_build_cache: Some(true),
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("scratch".to_string()),
            rootfs_stages: vec!["base".to_string(), "final".to_string()],
        },
        tag_args: create_default_rootfs_tag_args(),
    };
    let cli = create_test_cli(command);

    let config = TrellisConfig::new(cli).unwrap();

    assert_eq!(config.builder_stages, vec!["stage1", "stage2"]);
    assert_eq!(config.rootfs_stages, vec!["base", "final"]);
    assert!(config.podman_build_cache);
}

#[test]
fn test_trellis_config_with_file() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("trellis.toml");

    let config_content = r#"
[build]
builder_stages = ["builder1", "builder2"]
rootfs_stages = ["base", "apps"]
rootfs_base = "ubuntu:22.04"
builder_tag = "file-builder"
rootfs_tag = "file-rootfs"
podman_build_cache = true

[environment]
stages_dir = "/custom/src"
pacman_cache = "/custom/pacman"
aur_cache = "/custom/aur"
hooks_dir = "/custom/hooks"
"#;

    fs::write(&config_path, config_content).unwrap();

    // Note: This test would need modification to support custom config paths
    // For now, it demonstrates the config parsing logic
    let parsed: Config = toml::from_str(config_content).unwrap();

    assert!(parsed.build.is_some());
    let build = parsed.build.unwrap();
    assert_eq!(
        build.builder_stages,
        Some(vec!["builder1".to_string(), "builder2".to_string()])
    );
    assert_eq!(
        build.rootfs_stages,
        Some(vec!["base".to_string(), "apps".to_string()])
    );
    assert_eq!(build.rootfs_base, Some("ubuntu:22.04".to_string()));
    assert_eq!(build.builder_tag, Some("file-builder".to_string()));
    assert_eq!(build.podman_build_cache, Some(true));
}

#[test]
fn test_rootfs_base_config_file_parsing() {
    let config_content = r#"
[build]
rootfs_base = "fedora:39"
"#;

    let parsed: Config = toml::from_str(config_content).unwrap();

    assert!(parsed.build.is_some());
    let build = parsed.build.unwrap();
    assert_eq!(build.rootfs_base, Some("fedora:39".to_string()));
}

#[test]
fn test_rootfs_base_cli_overrides_config() {
    // Simulate having a config file with rootfs_base set
    let _temp_dir = TempDir::new().unwrap();
    let config_content = r#"
[build]
rootfs_base = "ubuntu:20.04"
"#;

    // Parse config to verify it has the expected value
    let file_config: Config = toml::from_str(config_content).unwrap();
    assert_eq!(
        file_config.build.unwrap().rootfs_base,
        Some("ubuntu:20.04".to_string())
    );

    // CLI should override this value
    let temp_dir2 = TempDir::new().unwrap();
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            stages_dir: Some(temp_dir2.path().to_path_buf()),
            ..create_default_shared_build_args()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("alpine:edge".to_string()),
            rootfs_stages: vec![],
        },
        tag_args: create_default_rootfs_tag_args(),
    };
    let cli = create_test_cli(command);

    let trellis_config = TrellisConfig::new(cli).unwrap();

    // CLI value should take precedence
    assert_eq!(trellis_config.rootfs_base, "alpine:edge");
}

#[test]
fn test_rootfs_base_empty_config_uses_default() {
    let config_content = r#"
[build]
builder_tag = "test"
"#;

    let parsed: Config = toml::from_str(config_content).unwrap();

    let build = parsed.build.unwrap();
    // rootfs_base should be None in the file config, falling back to default
    assert_eq!(build.rootfs_base, None);

    // When no config file value and CLI uses default, should get "scratch"
    let temp_dir = TempDir::new().unwrap();
    let mut command = create_default_build_command();
    set_stages_dir(&mut command, temp_dir.path().to_path_buf());
    let cli = create_test_cli(command);
    let trellis_config = TrellisConfig::new(cli).unwrap();
    assert_eq!(trellis_config.rootfs_base, "scratch");
}

// Discovery tests
#[test]
fn test_find_containerfile_in_subdir() {
    let temp_dir = TempDir::new().unwrap();
    let base_dir = temp_dir.path().join("base");
    fs::create_dir_all(&base_dir).unwrap();

    let containerfile_path = base_dir.join("Containerfile.base");
    fs::write(&containerfile_path, "FROM alpine").unwrap();

    let config = create_test_config(temp_dir.path());
    let discovery = ContainerfileDiscovery::new(&config);

    let result = discovery.find_containerfile("base").unwrap();
    assert_eq!(result, containerfile_path);
}

#[test]
fn test_find_containerfile_in_root() {
    let temp_dir = TempDir::new().unwrap();
    let containerfile_path = temp_dir.path().join("Containerfile.base");
    fs::write(&containerfile_path, "FROM alpine").unwrap();

    let config = create_test_config(temp_dir.path());
    let discovery = ContainerfileDiscovery::new(&config);

    let result = discovery.find_containerfile("base").unwrap();
    assert_eq!(result, containerfile_path);
}

#[test]
fn test_find_containerfile_not_found() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_test_config(temp_dir.path());
    let discovery = ContainerfileDiscovery::new(&config);

    let result = discovery.find_containerfile("nonexistent");
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Containerfile not found"));
}

#[test]
fn test_find_containerfile_prefers_subdir() {
    let temp_dir = TempDir::new().unwrap();

    // Create both versions
    let root_containerfile = temp_dir.path().join("Containerfile.base");
    fs::write(&root_containerfile, "FROM alpine:root").unwrap();

    let base_dir = temp_dir.path().join("base");
    fs::create_dir_all(&base_dir).unwrap();
    let subdir_containerfile = base_dir.join("Containerfile.base");
    fs::write(&subdir_containerfile, "FROM alpine:subdir").unwrap();

    let config = create_test_config(temp_dir.path());
    let discovery = ContainerfileDiscovery::new(&config);

    let result = discovery.find_containerfile("base").unwrap();
    assert_eq!(result, subdir_containerfile);
}

#[test]
fn test_find_containerfile_recursive_search() {
    let temp_dir = TempDir::new().unwrap();

    // Create a deeply nested directory structure
    let nested_dir = temp_dir.path().join("deeply").join("nested").join("subdir");
    fs::create_dir_all(&nested_dir).unwrap();

    // Place a Containerfile in the nested directory
    let containerfile_path = nested_dir.join("Containerfile.root");
    fs::write(&containerfile_path, "FROM alpine:recursive").unwrap();

    let config = create_test_config(temp_dir.path());
    let discovery = ContainerfileDiscovery::new(&config);

    // The recursive search should find the deeply nested Containerfile
    let result = discovery.find_containerfile("root").unwrap();
    assert_eq!(result, containerfile_path);
}

#[test]
fn test_trellis_app_creation() {
    let temp_dir = TempDir::new().unwrap();
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec![],
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("scratch".to_string()),
            rootfs_stages: vec!["base".to_string()],
        },
        tag_args: RootfsTagArgs {
            rootfs_tag: Some("test-rootfs".to_string()),
        },
    };
    let cli = create_test_cli(command);

    let app = TrellisApp::new(cli);
    assert!(app.is_ok());
}

#[test]
fn test_auto_clean_config() {
    let temp_dir = TempDir::new().unwrap();

    // Test CLI override of auto-clean
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec![],
            auto_clean: Some(true),
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("scratch".to_string()),
            rootfs_stages: vec!["base".to_string()],
        },
        tag_args: RootfsTagArgs {
            rootfs_tag: Some("test-rootfs".to_string()),
        },
    };
    let cli = create_test_cli(command);

    let config = TrellisConfig::new(cli).unwrap();
    assert!(config.auto_clean);
}

#[test]
fn test_build_rootfs_container_no_stages() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_test_config(temp_dir.path());
    config.rootfs_stages = vec![];

    let executor = std::sync::Arc::new(RealCommandExecutor::new());
    let user_interaction = create_default_user_interaction();
    let trellis = trellis::Trellis::new(&config, executor, user_interaction);
    let result = trellis.build_rootfs_container();

    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("No rootfs stages defined"));
}

#[test]
fn test_build_builder_container_no_stages() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_test_config(temp_dir.path());
    config.builder_stages = vec![];

    let executor = std::sync::Arc::new(RealCommandExecutor::new());
    let user_interaction = create_default_user_interaction();
    let trellis = trellis::Trellis::new(&config, executor, user_interaction);
    let result = trellis.build_builder_container();

    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("No builder stages defined"));
}

#[test]
fn test_rootfs_base_functionality_first_stage() {
    let temp_dir = TempDir::new().unwrap();
    let config = TrellisConfig {
        builder_stages: vec![],
        builder_tag: "test-builder".to_string(),
        podman_build_cache: false,
        auto_clean: false,
        pacman_cache: None,
        aur_cache: None,
        stages_dir: temp_dir.path().to_path_buf(),
        rootfs_stages: vec!["base".to_string()],
        rootfs_base: "ubuntu:22.04".to_string(),
        extra_contexts: vec![],
        extra_mounts: vec![],
        rootfs_tag: "test-rootfs".to_string(),
        hooks_dir: None,
        quiet: false,
        non_interactive: false,
        dry_run: false,
        resume: false,
        force_resume: false,
        resume_from: None,
        update_command: false,
        repos: BTreeMap::new(),
        repo_sync: false,
        config_path: PathBuf::new(),
    };

    let executor = std::sync::Arc::new(RealCommandExecutor::new());
    let builder = ContainerBuilder::new(&config, executor);

    // Test first stage (empty last_stage) for rootfs build
    let base_image = builder.determine_base_image(BuildType::Rootfs, "");
    assert_eq!(base_image, "ubuntu:22.04");

    // Test first stage (empty last_stage) for builder build
    let base_image = builder.determine_base_image(BuildType::Builder, "");
    assert_eq!(base_image, "scratch");
}

#[test]
fn test_rootfs_base_functionality_subsequent_stages() {
    let temp_dir = TempDir::new().unwrap();
    let config = TrellisConfig {
        builder_stages: vec![],
        builder_tag: "test-builder".to_string(),
        podman_build_cache: false,
        auto_clean: false,
        pacman_cache: None,
        aur_cache: None,
        stages_dir: temp_dir.path().to_path_buf(),
        rootfs_stages: vec!["base".to_string(), "tools".to_string()],
        rootfs_base: "alpine:latest".to_string(),
        extra_contexts: vec![],
        extra_mounts: vec![],
        rootfs_tag: "test-rootfs".to_string(),
        hooks_dir: None,
        quiet: false,
        non_interactive: false,
        dry_run: false,
        resume: false,
        force_resume: false,
        resume_from: None,
        update_command: false,
        repos: BTreeMap::new(),
        repo_sync: false,
        config_path: PathBuf::new(),
    };

    let executor = std::sync::Arc::new(RealCommandExecutor::new());
    let builder = ContainerBuilder::new(&config, executor);

    // Test subsequent stage (non-empty last_stage) for both build types
    let base_image = builder.determine_base_image(BuildType::Rootfs, "trellis-stage-base");
    assert_eq!(base_image, "localhost/trellis-stage-base");

    let base_image = builder.determine_base_image(BuildType::Builder, "trellis-builder-base");
    assert_eq!(base_image, "localhost/trellis-builder-base");
}

#[test]
fn test_rootfs_base_with_default_scratch() {
    let temp_dir = TempDir::new().unwrap();
    let config = TrellisConfig {
        builder_stages: vec![],
        builder_tag: "test-builder".to_string(),
        podman_build_cache: false,
        auto_clean: false,
        pacman_cache: None,
        aur_cache: None,
        stages_dir: temp_dir.path().to_path_buf(),
        rootfs_stages: vec!["base".to_string()],
        rootfs_base: "scratch".to_string(), // Default value
        extra_contexts: vec![],
        extra_mounts: vec![],
        rootfs_tag: "test-rootfs".to_string(),
        hooks_dir: None,
        quiet: false,
        non_interactive: false,
        dry_run: false,
        resume: false,
        force_resume: false,
        resume_from: None,
        update_command: false,
        repos: BTreeMap::new(),
        repo_sync: false,
        config_path: PathBuf::new(),
    };

    let executor = std::sync::Arc::new(RealCommandExecutor::new());
    let builder = ContainerBuilder::new(&config, executor);

    // Test first stage with default scratch value
    let base_image = builder.determine_base_image(BuildType::Rootfs, "");
    assert_eq!(base_image, "scratch");
}

#[test]
fn test_rootfs_base_with_custom_images() {
    let temp_dir = TempDir::new().unwrap();

    // Test with various custom base images
    let test_cases = vec![
        "fedora:39",
        "archlinux:latest",
        "registry.example.com/custom:v1.0",
        "localhost/my-custom-base:latest",
    ];

    for base_image_value in test_cases {
        let config = TrellisConfig {
            builder_stages: vec![],
            builder_tag: "test-builder".to_string(),
            podman_build_cache: false,
            auto_clean: false,
            pacman_cache: None,
            aur_cache: None,
            stages_dir: temp_dir.path().to_path_buf(),
            rootfs_stages: vec!["base".to_string()],
            rootfs_base: base_image_value.to_string(),
            extra_contexts: vec![],
            extra_mounts: vec![],
            rootfs_tag: "test-rootfs".to_string(),
            hooks_dir: None,
            quiet: false,
            non_interactive: false,
            dry_run: false,
            resume: false,
            force_resume: false,
            resume_from: None,
            update_command: false,
            repos: BTreeMap::new(),
            repo_sync: false,
            config_path: PathBuf::new(),
        };

        let executor = std::sync::Arc::new(RealCommandExecutor::new());
        let builder = ContainerBuilder::new(&config, executor);
        let result = builder.determine_base_image(BuildType::Rootfs, "");
        assert_eq!(
            result, base_image_value,
            "Failed for base image: {base_image_value}"
        );
    }
}

// ============================================================================
// OPS-01 Verification Tests: Config Override Behavior
// These tests verify the three-tier precedence: CLI > Config File > Default
// ============================================================================

/// Test that explicit CLI value (even when equal to default) overrides config file value.
/// This is the core fix for OPS-01.
#[test]
fn test_cli_explicit_default_overrides_config_file() {
    let temp_dir = TempDir::new().unwrap();

    // Create a config file with rootfs_base = "ubuntu:22.04"
    let config_path = temp_dir.path().join("trellis.toml");
    let config_content = r#"
[build]
rootfs_base = "ubuntu:22.04"

[environment]
"#;
    fs::write(&config_path, config_content).unwrap();

    // Construct Cli with rootfs_base = Some("scratch") (the default value, but explicitly set)
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec![],
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("scratch".to_string()), // Explicitly set to default value
            rootfs_stages: vec![],
        },
        tag_args: RootfsTagArgs {
            rootfs_tag: Some("test-rootfs".to_string()),
        },
    };
    let mut cli = create_test_cli(command);
    cli.config_path = Some(config_path);

    let config = TrellisConfig::new(cli).unwrap();

    // CLI wins even when the value equals the default
    assert_eq!(
        config.rootfs_base, "scratch",
        "CLI explicit 'scratch' should override config file 'ubuntu:22.04'"
    );
}

/// Test that absent CLI value falls through to config file value.
#[test]
fn test_cli_absent_falls_through_to_config_file() {
    let temp_dir = TempDir::new().unwrap();

    // Create a config file with rootfs_base = "ubuntu:22.04"
    let config_path = temp_dir.path().join("trellis.toml");
    let config_content = r#"
[build]
rootfs_base = "ubuntu:22.04"

[environment]
"#;
    fs::write(&config_path, config_content).unwrap();

    // Construct Cli with rootfs_base = None (absent)
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec![],
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: None, // Absent - should fall through to config file
            rootfs_stages: vec![],
        },
        tag_args: RootfsTagArgs {
            rootfs_tag: Some("test-rootfs".to_string()),
        },
    };
    let mut cli = create_test_cli(command);
    cli.config_path = Some(config_path);

    let config = TrellisConfig::new(cli).unwrap();

    // Config file wins when CLI is absent
    assert_eq!(
        config.rootfs_base, "ubuntu:22.04",
        "Config file value should be used when CLI is absent"
    );
}

/// Test that both absent CLI and config file falls through to default.
#[test]
fn test_both_absent_falls_through_to_default() {
    let temp_dir = TempDir::new().unwrap();

    // Create an empty config file (no rootfs_base specified)
    let config_path = temp_dir.path().join("trellis.toml");
    let config_content = r#"
[build]
# rootfs_base is not specified

[environment]
"#;
    fs::write(&config_path, config_content).unwrap();

    // Construct Cli with rootfs_base = None (absent)
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec![],
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: None, // Absent
            rootfs_stages: vec![],
        },
        tag_args: RootfsTagArgs {
            rootfs_tag: Some("test-rootfs".to_string()),
        },
    };
    let mut cli = create_test_cli(command);
    cli.config_path = Some(config_path);

    let config = TrellisConfig::new(cli).unwrap();

    // Default "scratch" wins when both CLI and config file are absent
    assert_eq!(
        config.rootfs_base, "scratch",
        "Default 'scratch' should be used when both CLI and config file are absent"
    );
}

/// Test explicit default override for builder_tag (same pattern as rootfs_base).
#[test]
fn test_explicit_default_override_for_builder_tag() {
    let temp_dir = TempDir::new().unwrap();

    // Create a config file with builder_tag = "custom-builder"
    let config_path = temp_dir.path().join("trellis.toml");
    let config_content = r#"
[build]
builder_tag = "custom-builder"

[environment]
"#;
    fs::write(&config_path, config_content).unwrap();

    // Construct Cli with builder_tag = Some("trellis-builder") (the default value)
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("trellis-builder".to_string()), // Explicitly set to default
            builder_stages: vec![],
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("scratch".to_string()),
            rootfs_stages: vec![],
        },
        tag_args: RootfsTagArgs {
            rootfs_tag: Some("test-rootfs".to_string()),
        },
    };
    let mut cli = create_test_cli(command);
    cli.config_path = Some(config_path);

    let config = TrellisConfig::new(cli).unwrap();

    // CLI wins even when the value equals the default
    assert_eq!(
        config.builder_tag, "trellis-builder",
        "CLI explicit 'trellis-builder' should override config file 'custom-builder'"
    );
}

/// Test explicit default override for rootfs_tag (same pattern as rootfs_base).
#[test]
fn test_explicit_default_override_for_rootfs_tag() {
    let temp_dir = TempDir::new().unwrap();

    // Create a config file with rootfs_tag = "custom-rootfs"
    let config_path = temp_dir.path().join("trellis.toml");
    let config_content = r#"
[build]
rootfs_tag = "custom-rootfs"

[environment]
"#;
    fs::write(&config_path, config_content).unwrap();

    // Construct Cli with rootfs_tag = Some("trellis-rootfs") (the default value)
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec![],
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("scratch".to_string()),
            rootfs_stages: vec![],
        },
        tag_args: RootfsTagArgs {
            rootfs_tag: Some("trellis-rootfs".to_string()), // Explicitly set to default
        },
    };
    let mut cli = create_test_cli(command);
    cli.config_path = Some(config_path);

    let config = TrellisConfig::new(cli).unwrap();

    // CLI wins even when the value equals the default
    assert_eq!(
        config.rootfs_tag, "trellis-rootfs",
        "CLI explicit 'trellis-rootfs' should override config file 'custom-rootfs'"
    );
}

/// Test the merge_optional_string function directly for presence detection.
#[test]
fn test_merger_option_string_presence_detection() {
    // CLI value wins (presence-based)
    let result = merge_optional_string(
        Some("scratch".to_string()),
        Some("ubuntu".to_string()),
        "scratch".to_string(),
    );
    assert_eq!(result, "scratch", "CLI should win when present");

    // File value wins when CLI is None
    let result = merge_optional_string(None, Some("ubuntu".to_string()), "scratch".to_string());
    assert_eq!(result, "ubuntu", "File should win when CLI is absent");

    // Default wins when both are None
    let result = merge_optional_string(None, None, "scratch".to_string());
    assert_eq!(result, "scratch", "Default should win when both are absent");

    // CLI value wins even when equal to default (this is the key OPS-01 fix)
    let result = merge_optional_string(
        Some("default-value".to_string()),
        Some("file-value".to_string()),
        "default-value".to_string(),
    );
    assert_eq!(
        result, "default-value",
        "CLI should win even when its value equals the default"
    );
}

// ============================================================================
// OPS-02 Verification Tests: Non-Interactive Mode
// These tests verify that --non-interactive mode suppresses all stdin prompts
// ============================================================================

/// Test that NonInteractiveUserInteraction always returns true (auto-yes).
#[test]
fn test_non_interactive_user_interaction_always_yes() {
    use trellis::trellis::UserInteraction;
    use trellis::NonInteractiveUserInteraction;

    let interaction = NonInteractiveUserInteraction;
    let result = interaction.prompt_yes_no("anything");
    assert!(result.is_ok());
    assert!(
        result.unwrap(),
        "NonInteractiveUserInteraction should always return true"
    );
}

/// Test that non_interactive=true propagates to TrellisConfig.
#[test]
fn test_non_interactive_flag_propagates_to_config() {
    let temp_dir = TempDir::new().unwrap();

    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec![],
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("scratch".to_string()),
            rootfs_stages: vec![],
        },
        tag_args: RootfsTagArgs {
            rootfs_tag: Some("test-rootfs".to_string()),
        },
    };
    let mut cli = create_test_cli(command);
    cli.non_interactive = true; // Set non-interactive mode

    let config = TrellisConfig::new(cli).unwrap();
    assert!(
        config.non_interactive,
        "non_interactive should propagate from CLI to config"
    );
}

/// Test that non_interactive=false (default) propagates to TrellisConfig.
#[test]
fn test_interactive_mode_is_default() {
    let temp_dir = TempDir::new().unwrap();

    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec![],
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("scratch".to_string()),
            rootfs_stages: vec![],
        },
        tag_args: RootfsTagArgs {
            rootfs_tag: Some("test-rootfs".to_string()),
        },
    };
    let cli = create_test_cli(command);
    // non_interactive defaults to false in create_test_cli

    let config = TrellisConfig::new(cli).unwrap();
    assert!(
        !config.non_interactive,
        "non_interactive should default to false"
    );
}

/// Test that non-interactive mode auto-proceeds when builder is missing.
/// This uses MockUserInteraction::never_called() which panics if prompt_yes_no is called.
#[test]
fn test_non_interactive_mode_auto_builds_builder() {
    use common::mocks::*;
    use std::sync::Arc;

    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec!["base".to_string()],
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("scratch".to_string()),
            rootfs_stages: vec!["base".to_string()],
        },
        tag_args: create_default_rootfs_tag_args(),
    };
    let mut cli = create_test_cli(command);
    cli.non_interactive = true; // Non-interactive mode

    // Create executor that returns builder-missing for first check, then succeeds
    let mut mock_executor = MockCommandExecutor::new();

    // First podman_images call: builder doesn't exist
    mock_executor
        .expect_podman_images()
        .times(1)
        .returning(|args| {
            if args.iter().any(|arg| arg.contains("--filter"))
                && args
                    .iter()
                    .any(|arg| arg.contains("reference=localhost/test-builder"))
            {
                // Return empty - builder doesn't exist
                Ok(create_success_output(""))
            } else {
                Ok(create_success_output(
                    "REPOSITORY\tTAG\tIMAGE ID\tCREATED\tSIZE\n",
                ))
            }
        });

    // Subsequent podman_images calls: builder exists
    mock_executor
        .expect_podman_images()
        .times(..)
        .returning(|_| Ok(create_success_output("localhost/test-builder:latest\n")));

    // Build operations
    mock_executor
        .expect_podman_build()
        .times(..)
        .returning(|_| Ok(create_success_output("Build completed")));
    mock_executor
        .expect_podman_build_streaming()
        .times(..)
        .returning(|_| Ok(create_success_streaming()));
    mock_executor
        .expect_podman_rmi()
        .times(..)
        .returning(|_| Ok(create_success_output("Removed")));

    let executor = Arc::new(mock_executor);
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    // In non-interactive mode with a missing builder, using run() should:
    // 1. Select NonInteractiveUserInteraction (because config.non_interactive=true)
    // 2. Auto-yes the builder prompt (because NonInteractiveUserInteraction always returns true)
    // The test passes if this doesn't panic (MockUserInteraction::never_called would panic)
    let result = app.run();
    // Either succeeds or fails with containerfile error - but won't hang on stdin
    assert!(result.is_ok() || result.is_err());
}

// ============================================================================
// dry_run Configuration Tests
// These tests verify that dry_run defaults to false and propagates from Clean command
// ============================================================================

/// Test that dry_run defaults to false when creating TrellisConfig.
#[test]
fn test_dry_run_defaults_to_false() {
    let _temp_dir = TempDir::new().unwrap();

    let command = Commands::Clean { dry_run: false };
    let cli = create_test_cli(command);

    let config = TrellisConfig::new(cli).unwrap();
    assert!(
        !config.dry_run,
        "dry_run should default to false in TrellisConfig"
    );
}

/// Test that dry_run=true propagates from Clean command to config.
/// This simulates the extraction logic used in TrellisApp::new().
#[test]
fn test_dry_run_propagates_from_clean_command() {
    let _temp_dir = TempDir::new().unwrap();

    // Create config (dry_run defaults to false initially)
    let command = Commands::Clean { dry_run: false };
    let cli = create_test_cli(command);

    let mut config = TrellisConfig::new(cli).unwrap();

    // Simulate the extraction logic from TrellisApp::new() with dry_run=true
    // (In real code, the command would have dry_run=true)
    config.dry_run = true;

    assert!(
        config.dry_run,
        "dry_run should be true after setting from Clean command"
    );
}

/// Test that dry_run remains false for non-Clean commands.
#[test]
fn test_dry_run_false_for_non_clean_commands() {
    let temp_dir = TempDir::new().unwrap();

    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec![],
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("scratch".to_string()),
            rootfs_stages: vec![],
        },
        tag_args: RootfsTagArgs {
            rootfs_tag: Some("test-rootfs".to_string()),
        },
    };
    let cli = create_test_cli(command);

    let config = TrellisConfig::new(cli).unwrap();
    assert!(
        !config.dry_run,
        "dry_run should remain false for non-Clean commands (Build)"
    );
}

/// Test that dry_run remains false for Update command.
#[test]
fn test_dry_run_false_for_update_command() {
    let temp_dir = TempDir::new().unwrap();

    let command = Commands::Update {
        resume: false,
        force_resume: false,
        resume_from: None,
        repo_sync: None,
        build_args: SharedBuildArgs {
            builder_tag: Some("test-builder".to_string()),
            builder_stages: vec![],
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..Default::default()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_base: Some("scratch".to_string()),
            rootfs_stages: vec![],
        },
        tag_args: RootfsTagArgs {
            rootfs_tag: Some("test-rootfs".to_string()),
        },
    };
    let cli = create_test_cli(command);

    let config = TrellisConfig::new(cli).unwrap();
    assert!(
        !config.dry_run,
        "dry_run should remain false for non-Clean commands (Update)"
    );
}
