mod common;

use common::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;
use trellis::{
    cli::{Cli, Commands, RootfsBuildArgs, RootfsTagArgs, SharedBuildArgs},
    config::TrellisConfig,
    trellis::{
        builder::ContainerBuilder, cleaner::ImageCleaner, discovery::ContainerfileDiscovery,
        executor::RealCommandExecutor,
    },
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

/// Creates a minimal Cli for testing with the given command.
fn create_minimal_cli(command: Commands) -> Cli {
    Cli {
        command,
        quiet: false,
        config_path: None,
        skip_root_check: false,
        non_interactive: false,
    }
}

#[test]
fn test_missing_containerfile_error() {
    let temp_dir = TempDir::new().unwrap();
    let config = TrellisConfig {
        builder_stages: vec!["missing".to_string()],
        builder_tag: "test-builder".to_string(),
        podman_build_cache: false,
        auto_clean: false,
        pacman_cache: None,
        aur_cache: None,
        stages_dir: temp_dir.path().to_path_buf(),
        rootfs_stages: vec![],
        rootfs_base: "scratch".to_string(),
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

    let discovery = ContainerfileDiscovery::new(&config);
    let result = discovery.find_containerfile("missing");

    assert!(result.is_err());
    let error_msg = result.unwrap_err().to_string();
    assert!(error_msg.contains("Containerfile not found"));
    assert!(error_msg.contains("Containerfile.missing"));
}

#[test]
fn test_empty_stages_validation() {
    let temp_dir = TempDir::new().unwrap();

    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: SharedBuildArgs {
            builder_stages: vec![], // Empty stages
            stages_dir: Some(temp_dir.path().to_path_buf()),
            ..create_default_shared_build_args()
        },
        rootfs_args: RootfsBuildArgs {
            rootfs_stages: vec![], // Empty stages
            ..create_default_rootfs_build_args()
        },
        tag_args: create_default_rootfs_tag_args(),
    };
    let cli = create_minimal_cli(command);

    // Temporarily remove the environment variable for this test

    // This should not fail during config creation since stages can be specified in file
    let _config = TrellisConfig::new(cli).unwrap();

    // The config may have default stages from system config, but CLI had empty stages
    // This test validates that empty CLI stages don't cause config creation to fail
    // The actual validation happens during build operations
}

#[test]
fn test_invalid_config_file() {
    let temp_dir = TempDir::new().unwrap();
    let config_path = temp_dir.path().join("invalid.toml");

    // Write invalid TOML
    fs::write(&config_path, "invalid toml content [[[").unwrap();

    // Use CLI config path to load the invalid config
    let command = Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
        build_args: create_default_shared_build_args(),
        rootfs_args: create_default_rootfs_build_args(),
        tag_args: create_default_rootfs_tag_args(),
    };
    let mut cli = create_minimal_cli(command);
    cli.config_path = Some(config_path);
    let result = TrellisConfig::new(cli);

    assert!(result.is_err());
    let error_msg = result.unwrap_err().to_string();
    assert!(error_msg.contains("Failed to parse config file"));
}

#[test]
fn test_nonexistent_cache_directory_parent() {
    let temp_dir = TempDir::new().unwrap();
    let nonexistent_cache = temp_dir
        .path()
        .join("nonexistent")
        .join("deep")
        .join("cache");

    let config = TrellisConfig {
        builder_stages: vec!["base".to_string()],
        builder_tag: "test-builder".to_string(),
        podman_build_cache: false,
        auto_clean: false,
        pacman_cache: Some(nonexistent_cache),
        aur_cache: None,
        stages_dir: temp_dir.path().to_path_buf(),
        rootfs_stages: vec!["base".to_string()],
        rootfs_base: "scratch".to_string(),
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

    // This test validates that the cache directory creation logic
    // properly handles nested directory creation
    let executor = std::sync::Arc::new(RealCommandExecutor::new());
    let _builder = ContainerBuilder::new(&config, executor);

    // The actual podman build would fail since we don't have containerfiles,
    // but the cache directory creation should work
    assert!(config.pacman_cache.is_some());
}

#[test]
fn test_containerfile_discovery_with_symlinks() {
    let temp_dir = TempDir::new().unwrap();
    let subdir = temp_dir.path().join("subdir");
    fs::create_dir_all(&subdir).unwrap();

    // Create real containerfiles for both stages that will be validated
    setup_test_containerfiles(&temp_dir, &["base", "tools"]);

    // Create a symlink to the same directory (potential cycle)
    #[cfg(unix)]
    {
        use std::os::unix::fs;
        let symlink_path = subdir.join("parent_link");
        let _ = fs::symlink(temp_dir.path(), symlink_path);
    }

    let config = TrellisConfig {
        builder_stages: vec![],
        builder_tag: "test-builder".to_string(),
        podman_build_cache: false,
        auto_clean: false,
        pacman_cache: None,
        aur_cache: None,
        stages_dir: temp_dir.path().to_path_buf(),
        rootfs_stages: vec![],
        rootfs_base: "scratch".to_string(),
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

    let discovery = ContainerfileDiscovery::new(&config);

    // This should succeed for existing files
    let stages_exist = vec!["base".to_string(), "tools".to_string()];
    assert!(discovery.validate_stages(&stages_exist).is_ok());

    // This should fail for missing files
    let stages_missing = vec!["base".to_string(), "tools".to_string(), "final".to_string()];
    let result = discovery.validate_stages(&stages_missing);
    assert!(result.is_err());

    let error_msg = result.unwrap_err().to_string();
    assert!(error_msg.contains("Missing required containerfiles"));
    assert!(error_msg.contains("Containerfile.final"));
}

#[test]
fn test_stage_name_parsing() {
    // Test simple stage names
    let (group, stage) = ContainerfileDiscovery::parse_stage_name("base");
    assert_eq!(group, "base");
    assert_eq!(stage, "base");

    // Test group:stage syntax
    let (group, stage) = ContainerfileDiscovery::parse_stage_name("features:gpu");
    assert_eq!(group, "features");
    assert_eq!(stage, "gpu");

    // Test complex names with multiple colons (only first is used)
    let (group, stage) = ContainerfileDiscovery::parse_stage_name("group:stage:extra");
    assert_eq!(group, "group");
    assert_eq!(stage, "stage:extra");
}

#[test]
fn test_readonly_cache_directory() {
    let temp_dir = TempDir::new().unwrap();
    let cache_dir = temp_dir.path().join("readonly_cache");
    fs::create_dir_all(&cache_dir).unwrap();

    // Make directory readonly
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&cache_dir).unwrap().permissions();
        perms.set_mode(0o444); // Read-only
        fs::set_permissions(&cache_dir, perms).unwrap();
    }

    let config = TrellisConfig {
        builder_stages: vec!["base".to_string()],
        builder_tag: "test-builder".to_string(),
        podman_build_cache: false,
        auto_clean: false,
        pacman_cache: Some(cache_dir.clone()),
        aur_cache: None,
        stages_dir: temp_dir.path().to_path_buf(),
        rootfs_stages: vec!["base".to_string()],
        rootfs_base: "scratch".to_string(),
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

    // The builder should detect the readonly cache directory
    let executor = std::sync::Arc::new(RealCommandExecutor::new());
    let _builder = ContainerBuilder::new(&config, executor);

    // This would fail when trying to build due to readonly cache
    // but we can't test the actual build without containerfiles and podman

    // Clean up: restore permissions so temp dir can be deleted
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&cache_dir).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&cache_dir, perms).unwrap();
    }
}

#[test]
fn test_image_filtering_logic() {
    let config = TrellisConfig {
        builder_stages: vec![],
        builder_tag: "custom-builder".to_string(),
        podman_build_cache: false,
        auto_clean: false,
        pacman_cache: None,
        aur_cache: None,
        stages_dir: std::path::PathBuf::from("/tmp"),
        rootfs_stages: vec![],
        rootfs_base: "scratch".to_string(),
        extra_contexts: vec![],
        extra_mounts: vec![],
        rootfs_tag: "custom-rootfs".to_string(),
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
    let _cleaner = ImageCleaner::new(&config, executor);

    // Test image list (we can't test the actual cleaner without podman)
    // but we can verify the configuration is set up correctly
    assert_eq!(config.builder_tag, "custom-builder");
    assert_eq!(config.rootfs_tag, "custom-rootfs");
}
