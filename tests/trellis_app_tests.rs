//! Comprehensive tests for TrellisApp functionality.
//!
//! Tests cover command dispatch, configuration integration, and error handling.

mod common;

use common::mocks::*;
use std::sync::Arc;
use tempfile::TempDir;
use trellis::{
    cli::{Cli, Commands},
    TrellisApp,
};

fn create_test_cli_with_command(command: Commands) -> Cli {
    Cli {
        command,
        builder_tag: Some("test-builder".to_string()),
        podman_build_cache: None,
        auto_clean: None,
        pacman_cache: None,
        aur_cache: None,
        stages_dir: None,
        extra_contexts: vec![],
        extra_mounts: vec![],
        rootfs_stages: vec!["base".to_string()],
        rootfs_base: Some("scratch".to_string()),
        rootfs_tag: Some("test-rootfs".to_string()),
        builder_stages: vec!["base".to_string()],
        quiet: false,
        config_path: None,
        skip_root_check: false,
        non_interactive: false,
    }
}

#[test]
fn test_trellis_app_creation_success() {
    let temp_dir = TempDir::new().unwrap();
    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    let app = TrellisApp::new(cli);
    assert!(app.is_ok());
}

#[test]
fn test_trellis_app_with_custom_executor() {
    let temp_dir = TempDir::new().unwrap();
    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor);
    assert!(app.is_ok());
}

#[test]
fn test_build_command_execution() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());

    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_ok());
}

#[test]
fn test_build_builder_command_execution() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut cli = create_test_cli_with_command(Commands::BuildBuilder);
    cli.stages_dir = Some(temp_dir.path().to_path_buf());

    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_ok());
}

#[test]
fn test_run_command_execution() {
    let temp_dir = TempDir::new().unwrap();

    let mut cli = create_test_cli_with_command(Commands::Run {
        args: vec!["echo".to_string(), "hello".to_string()],
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());

    let executor = Arc::new(MockScenarios::all_success());
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_ok());
}

#[test]
fn test_clean_command_execution() {
    // Create temporary empty config file to override system config
    let temp_config_dir = tempfile::TempDir::new().unwrap();
    let temp_config_path = temp_config_dir.path().join("trellis.toml");
    std::fs::write(&temp_config_path, "# Empty test config").unwrap();

    let temp_dir = TempDir::new().unwrap();

    let mut cli = create_test_cli_with_command(Commands::Clean { dry_run: false });
    cli.config_path = Some(temp_config_path);
    cli.stages_dir = Some(temp_dir.path().to_path_buf());

    let executor = Arc::new(MockScenarios::multiple_images());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_ok());
}

#[test]
fn test_update_command_execution() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut cli = create_test_cli_with_command(Commands::Update {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());

    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_ok());
}

#[test]
fn test_build_with_empty_stages_fails() {
    // Create temporary empty config file to override system config
    let temp_config_dir = tempfile::TempDir::new().unwrap();
    let temp_config_path = temp_config_dir.path().join("trellis.toml");
    std::fs::write(&temp_config_path, "# Empty test config").unwrap();

    let temp_dir = TempDir::new().unwrap();

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.config_path = Some(temp_config_path);
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec![]; // Empty stages should fail

    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("No rootfs stages defined"));
}

#[test]
fn test_build_builder_with_empty_stages_fails() {
    // Create temporary empty config file to override system config
    let temp_config_dir = tempfile::TempDir::new().unwrap();
    let temp_config_path = temp_config_dir.path().join("trellis.toml");
    std::fs::write(&temp_config_path, "# Empty test config").unwrap();

    let temp_dir = TempDir::new().unwrap();

    let mut cli = create_test_cli_with_command(Commands::BuildBuilder);
    cli.config_path = Some(temp_config_path);
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.builder_stages = vec![]; // Empty stages should fail

    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("No builder stages defined"));
}

#[test]
fn test_build_with_command_failure() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());

    let executor = Arc::new(MockScenarios::build_failures());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_err());
}

#[test]
fn test_build_with_missing_containerfiles() {
    // Create temporary empty config file to override system config
    let temp_config_dir = tempfile::TempDir::new().unwrap();
    let temp_config_path = temp_config_dir.path().join("trellis.toml");
    std::fs::write(&temp_config_path, "# Empty test config").unwrap();

    let temp_dir = TempDir::new().unwrap();
    // Don't create any containerfiles

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.config_path = Some(temp_config_path);
    cli.stages_dir = Some(temp_dir.path().to_path_buf());

    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_err());
    let error_msg = result.as_ref().unwrap_err().to_string();
    assert!(error_msg.contains("Missing required containerfiles"));
}

#[test]
fn test_configuration_validation_integration() {
    let temp_dir = TempDir::new().unwrap();

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.builder_tag = Some("test-rootfs".to_string()); // Same as rootfs_tag - should fail validation
    cli.rootfs_tag = Some("test-rootfs".to_string());

    let executor = Arc::new(MockScenarios::all_success());
    let result = TrellisApp::with_executor(cli, executor);

    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Builder and rootfs tags must be different"));
}

#[test]
fn test_multi_stage_build_success() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools", "final"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string(), "final".to_string()];

    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_ok());
}

#[test]
fn test_auto_clean_integration() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.auto_clean = Some(true);

    let executor = Arc::new(MockScenarios::multiple_images());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_ok());
}

#[test]
fn test_cache_configuration_applied() {
    // Create temporary empty config file to override system config
    let temp_config_dir = tempfile::TempDir::new().unwrap();
    let temp_config_path = temp_config_dir.path().join("trellis.toml");
    std::fs::write(&temp_config_path, "# Empty test config").unwrap();

    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let pacman_cache = temp_dir.path().join("pacman");
    let aur_cache = temp_dir.path().join("aur");

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.config_path = Some(temp_config_path);
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.pacman_cache = Some(pacman_cache.clone());
    cli.aur_cache = Some(aur_cache.clone());

    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_ok());
}

#[test]
fn test_extra_contexts_and_mounts() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.extra_contexts = vec!["context1=/tmp".to_string()];
    cli.extra_mounts = vec!["mount1=/opt".to_string().into()];

    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_ok());
}

#[test]
fn test_custom_rootfs_base() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_base = Some("fedora:39".to_string());

    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_ok());
}

#[test]
fn test_build_command_with_quiet_flag() {
    // Create temporary empty config file to override system config
    let temp_config_dir = tempfile::TempDir::new().unwrap();
    let temp_config_path = temp_config_dir.path().join("trellis.toml");
    std::fs::write(&temp_config_path, "# Empty test config").unwrap();

    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.config_path = Some(temp_config_path);
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.quiet = true; // Test CLI quiet flag

    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_build() // Should use non-streaming
        .returning(|_| Ok(create_success_output("Build completed")));
    // Add expectation for builder container check
    mock_executor.expect_podman_images().returning(|args| {
        if args.iter().any(|arg| arg.contains("--filter"))
            && args
                .iter()
                .any(|arg| arg.contains("reference=localhost/test-builder"))
        {
            Ok(create_success_output("localhost/test-builder:latest\n"))
        } else {
            Ok(create_success_output(
                "REPOSITORY\tTAG\tIMAGE ID\tCREATED\tSIZE\n",
            ))
        }
    });

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_ok());
}

#[test]
fn test_build_builder_command_with_quiet_flag() {
    // Create temporary empty config file to override system config
    let temp_config_dir = tempfile::TempDir::new().unwrap();
    let temp_config_path = temp_config_dir.path().join("trellis.toml");
    std::fs::write(&temp_config_path, "# Empty test config").unwrap();

    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut cli = create_test_cli_with_command(Commands::BuildBuilder);
    cli.config_path = Some(temp_config_path);
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.quiet = true;

    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_build()
        .returning(|_| Ok(create_success_output("Build completed")));
    // Add expectation for builder container check
    mock_executor.expect_podman_images().returning(|args| {
        if args.iter().any(|arg| arg.contains("--filter"))
            && args
                .iter()
                .any(|arg| arg.contains("reference=localhost/test-builder"))
        {
            Ok(create_success_output("localhost/test-builder:latest\n"))
        } else {
            Ok(create_success_output(
                "REPOSITORY\tTAG\tIMAGE ID\tCREATED\tSIZE\n",
            ))
        }
    });

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_ok());
}

#[test]
fn test_run_command_with_quiet_flag() {
    // Create temporary empty config file to override system config
    let temp_config_dir = tempfile::TempDir::new().unwrap();
    let temp_config_path = temp_config_dir.path().join("trellis.toml");
    std::fs::write(&temp_config_path, "# Empty test config").unwrap();

    let temp_dir = TempDir::new().unwrap();

    let mut cli = create_test_cli_with_command(Commands::Run {
        args: vec!["echo".to_string(), "hello".to_string()],
    });
    cli.config_path = Some(temp_config_path);
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.quiet = true;

    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_execute()
        .returning(|_, _| Ok(create_success_output("Image exists")));
    mock_executor
        .expect_podman_run()
        .returning(|_| Ok(create_success_output("Container executed")));

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_ok());
}

#[test]
fn test_update_command_with_quiet_flag() {
    // Create temporary empty config file to override system config
    let temp_config_dir = tempfile::TempDir::new().unwrap();
    let temp_config_path = temp_config_dir.path().join("trellis.toml");
    std::fs::write(&temp_config_path, "# Empty test config").unwrap();

    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut cli = create_test_cli_with_command(Commands::Update {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.config_path = Some(temp_config_path);
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.quiet = true;

    let mut mock_executor = MockCommandExecutor::new();
    // Build stage
    mock_executor
        .expect_podman_build()
        .returning(|_| Ok(create_success_output("Build completed")));
    // Images listing and builder container check
    mock_executor.expect_podman_images().returning(|args| {
        if args.iter().any(|arg| arg.contains("--filter"))
            && args
                .iter()
                .any(|arg| arg.contains("reference=localhost/test-builder"))
        {
            Ok(create_success_output("localhost/test-builder:latest\n"))
        } else {
            Ok(create_success_output(
                "REPOSITORY\tTAG\tIMAGE ID\tCREATED\tSIZE\n",
            ))
        }
    });
    // Bootc operations
    mock_executor
        .expect_bootc()
        .times(2) // Version check + upgrade
        .returning(|args| {
            if args.contains(&"--version".to_string()) {
                Ok(create_success_output("bootc 1.0.0"))
            } else {
                Ok(create_success_output("Upgrade completed"))
            }
        });

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_ok());
}

// ============================================================================
// Resume Flow Orchestration Tests
// These tests exercise the full resume orchestration in build_rootfs_container
// ============================================================================

#[test]
fn test_build_resume_no_checkpoint_fails() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools", "final"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: true,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string(), "final".to_string()];

    // Mock: no images exist
    let mut mock_executor = MockCommandExecutor::new();
    // Builder check: builder exists
    mock_executor
        .expect_podman_images()
        .times(..)
        .returning(|args| {
            // For builder check, return that builder exists
            if args
                .iter()
                .any(|a| a.contains("reference=localhost/test-builder"))
            {
                Ok(create_success_output("localhost/test-builder:latest\n"))
            } else {
                // For resume checkpoint detection, return no images
                Ok(create_success_output(""))
            }
        });

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_err());
    let error_msg = result.unwrap_err().to_string();
    assert!(
        error_msg.contains("No completed stages"),
        "Expected 'No completed stages' error, got: {error_msg}"
    );
    assert!(
        error_msg.contains("trls build"),
        "Expected fresh build hint, got: {error_msg}"
    );
}

#[test]
fn test_build_without_resume_runs_all_stages() {
    // Normal build with resume=false should run all stages (backward compatibility)
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string()];

    let executor = Arc::new(MockScenarios::all_success());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run();
    assert!(result.is_ok());
}

#[test]
fn test_build_resume_skips_completed_stages() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools", "final"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: true,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string(), "final".to_string()];

    // Mock: base and tools have images, final does not
    let mut mock_executor = MockCommandExecutor::new();

    mock_executor
        .expect_podman_images()
        .times(..)
        .returning(|args| {
            // For builder check
            if args
                .iter()
                .any(|a| a.contains("reference=localhost/test-builder"))
            {
                return Ok(create_success_output("localhost/test-builder:latest\n"));
            }
            // For stage image checks during resume detection
            let args_str = args.join(" ");
            if args_str.contains("trellis-stage-base") || args_str.contains("trellis-stage-tools") {
                Ok(create_success_output("abc123")) // Image exists
            } else {
                Ok(create_success_output("")) // No image
            }
        });

    // For staleness checks - return timestamp in future (fresh images)
    mock_executor
        .expect_execute()
        .times(..)
        .returning(|cmd, _args| {
            if cmd == "podman" {
                Ok(create_success_output("2030-01-01T00:00:00Z"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // Build should only be called for the final stage
    mock_executor
        .expect_podman_build()
        .times(..)
        .returning(|_| Ok(create_success_output("Build completed")));

    mock_executor
        .expect_podman_build_streaming()
        .times(..)
        .returning(|_| Ok(create_success_streaming()));

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_ok());
}

#[test]
fn test_build_resume_ambiguous_state_fails() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools", "network", "final"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: true,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec![
        "base".to_string(),
        "tools".to_string(),
        "network".to_string(),
        "final".to_string(),
    ];

    // Mock: base and network exist, but tools is missing (gap)
    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_images()
        .times(..)
        .returning(|args| {
            if args
                .iter()
                .any(|a| a.contains("reference=localhost/test-builder"))
            {
                return Ok(create_success_output("localhost/test-builder:latest\n"));
            }
            let args_str = args.join(" ");
            if args_str.contains("trellis-stage-base") || args_str.contains("trellis-stage-network")
            {
                Ok(create_success_output("abc123"))
            } else {
                Ok(create_success_output(""))
            }
        });

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_err());
    let error_msg = result.unwrap_err().to_string();
    assert!(
        error_msg.contains("ambiguous") || error_msg.contains("Non-consecutive"),
        "Expected ambiguous state error, got: {error_msg}"
    );
}

// ============================================================================
// RESUME-03: Stale Checkpoint Blocking Tests
// These tests verify that stale checkpoints block resume without force_resume
// ============================================================================

#[test]
fn test_build_resume_stale_checkpoint_blocks_without_force() {
    use std::{thread, time::Duration};

    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools", "final"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: true,
        force_resume: false, // Stale checkpoint should block
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string(), "final".to_string()];

    // Mock: all images exist
    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_images()
        .times(..)
        .returning(|args| {
            if args
                .iter()
                .any(|a| a.contains("reference=localhost/test-builder"))
            {
                return Ok(create_success_output("localhost/test-builder:latest\n"));
            }
            // All stage images exist
            let args_str = args.join(" ");
            if args_str.contains("trellis-stage-base")
                || args_str.contains("trellis-stage-tools")
                || args_str.contains("test-rootfs")
            {
                Ok(create_success_output("abc123")) // Image exists
            } else {
                Ok(create_success_output("")) // No image
            }
        });

    // For staleness checks - return timestamp in the PAST (stale images)
    mock_executor
        .expect_execute()
        .times(..)
        .returning(|cmd, _args| {
            if cmd == "podman" {
                // Images were built in the past, so they'll be stale if containerfiles are newer
                Ok(create_success_output("2020-01-01T00:00:00Z"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // No builds should happen - we expect stale to block
    mock_executor.expect_podman_build().times(0);
    mock_executor.expect_podman_build_streaming().times(0);

    // Wait a moment and touch a containerfile to ensure it's newer than the mock image timestamp
    thread::sleep(Duration::from_millis(10));
    let containerfile_path = temp_dir.path().join("Containerfile.base");
    std::fs::write(&containerfile_path, "FROM alpine\nRUN echo modified\n").unwrap();

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);

    // Should fail because checkpoint is stale and force_resume is false
    assert!(
        result.is_err(),
        "Stale checkpoint should block resume without --force-resume"
    );
    let error_msg = result.unwrap_err().to_string();
    assert!(
        error_msg.contains("stale") || error_msg.contains("no longer trusted"),
        "Error should mention staleness, got: {error_msg}"
    );
    assert!(
        error_msg.contains("--force-resume"),
        "Error should suggest --force-resume, got: {error_msg}"
    );
}

#[test]
fn test_build_resume_stale_checkpoint_proceeds_with_force() {
    use std::{thread, time::Duration};

    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: true,
        force_resume: true, // Should proceed despite staleness
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string()];

    // Mock: base image exists, tools does not
    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_images()
        .times(..)
        .returning(|args| {
            if args
                .iter()
                .any(|a| a.contains("reference=localhost/test-builder"))
            {
                return Ok(create_success_output("localhost/test-builder:latest\n"));
            }
            let args_str = args.join(" ");
            if args_str.contains("trellis-stage-base") {
                Ok(create_success_output("abc123")) // Base image exists
            } else {
                Ok(create_success_output("")) // Tools not built yet
            }
        });

    // For staleness checks - return old timestamp so checkpoint is stale
    mock_executor
        .expect_execute()
        .times(..)
        .returning(|cmd, _args| {
            if cmd == "podman" {
                Ok(create_success_output("2020-01-01T00:00:00Z"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // With force_resume=true, build should proceed for remaining stage
    mock_executor
        .expect_podman_build_streaming()
        .times(..)
        .returning(|_| Ok(create_success_streaming()));

    mock_executor
        .expect_podman_build()
        .times(..)
        .returning(|_| Ok(create_success_output("Build completed")));

    // Touch containerfile to make it newer than mock image
    thread::sleep(Duration::from_millis(10));
    let containerfile_path = temp_dir.path().join("Containerfile.base");
    std::fs::write(&containerfile_path, "FROM alpine\nRUN echo modified\n").unwrap();

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);

    // Should succeed because force_resume overrides stale check
    assert!(
        result.is_ok(),
        "force_resume should allow build despite staleness, got: {:?}",
        result.unwrap_err()
    );
}

#[test]
fn test_build_resume_force_overrides_ambiguous() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools", "network", "final"]);

    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: true,
        force_resume: true, // Force override
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec![
        "base".to_string(),
        "tools".to_string(),
        "network".to_string(),
        "final".to_string(),
    ];

    // Mock: base and network exist, but tools is missing (gap)
    // force_resume should find best-effort checkpoint (network) and resume
    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_images()
        .times(..)
        .returning(|args| {
            if args
                .iter()
                .any(|a| a.contains("reference=localhost/test-builder"))
            {
                return Ok(create_success_output("localhost/test-builder:latest\n"));
            }
            let args_str = args.join(" ");
            if args_str.contains("trellis-stage-base") || args_str.contains("trellis-stage-network")
            {
                Ok(create_success_output("abc123"))
            } else {
                Ok(create_success_output(""))
            }
        });

    mock_executor
        .expect_podman_build()
        .times(..)
        .returning(|_| Ok(create_success_output("Build completed")));

    mock_executor
        .expect_podman_build_streaming()
        .times(..)
        .returning(|_| Ok(create_success_streaming()));

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    // With force_resume, the build should proceed despite ambiguous state
    assert!(
        result.is_ok(),
        "Force resume should succeed, got: {:?}",
        result.unwrap_err()
    );
}

// ============================================================================
// RESUME-04: Update Resume Flow Tests
// These tests exercise resume orchestration in the update command
// ============================================================================

#[test]
fn test_update_resume_no_checkpoint_fails() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools"]);

    let mut cli = create_test_cli_with_command(Commands::Update {
        resume: true,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string()];

    // Mock: builder exists but no stage images exist
    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_images()
        .times(..)
        .returning(|args| {
            if args
                .iter()
                .any(|a| a.contains("reference=localhost/test-builder"))
            {
                Ok(create_success_output("localhost/test-builder:latest\n"))
            } else {
                // No stage images
                Ok(create_success_output(""))
            }
        });

    // bootc version check should be called to verify bootc exists, but no upgrade since resume fails
    mock_executor
        .expect_bootc()
        .times(0) // No bootc calls - resume fails before update() is reached
        .returning(|args| {
            if args.contains(&"--version".to_string()) {
                Ok(create_success_output("bootc 1.0.0"))
            } else {
                Ok(create_success_output(""))
            }
        });

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_err());
    let error_msg = result.unwrap_err().to_string();
    assert!(
        error_msg.contains("No completed stages"),
        "Expected 'No completed stages' error, got: {error_msg}"
    );
}

#[test]
fn test_update_resume_success_then_bootc_upgrade() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools"]);

    let mut cli = create_test_cli_with_command(Commands::Update {
        resume: true,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string()];

    // Mock: base image exists, tools does not (resume from base, build tools)
    let mut mock_executor = MockCommandExecutor::new();

    mock_executor
        .expect_podman_images()
        .times(..)
        .returning(|args| {
            if args
                .iter()
                .any(|a| a.contains("reference=localhost/test-builder"))
            {
                return Ok(create_success_output("localhost/test-builder:latest\n"));
            }
            let args_str = args.join(" ");
            if args_str.contains("trellis-stage-base") {
                Ok(create_success_output("abc123"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // Staleness checks - fresh timestamps
    mock_executor
        .expect_execute()
        .times(..)
        .returning(|cmd, _args| {
            if cmd == "podman" {
                Ok(create_success_output("2030-01-01T00:00:00Z"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // Build should be called for remaining stage
    mock_executor
        .expect_podman_build_streaming()
        .times(..)
        .returning(|_| Ok(create_success_streaming()));

    mock_executor
        .expect_podman_build()
        .times(..)
        .returning(|_| Ok(create_success_output("Build completed")));

    // bootc version check (called once) - upgrade uses bootc_streaming
    mock_executor.expect_bootc().times(1).returning(|args| {
        if args.contains(&"--version".to_string()) {
            Ok(create_success_output("bootc 1.0.0"))
        } else {
            panic!("unexpected bootc call with args: {:?}", args)
        }
    });

    mock_executor
        .expect_bootc_streaming()
        .times(1)
        .returning(|_| Ok(create_success_streaming()));

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(
        result.is_ok(),
        "Update with resume should succeed, got: {:?}",
        result.unwrap_err()
    );
}

#[test]
fn test_update_resume_build_fails_no_bootc() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools"]);

    let mut cli = create_test_cli_with_command(Commands::Update {
        resume: true,
        force_resume: false,
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string()];

    // Mock: base image exists (checkpoint found)
    let mut mock_executor = MockCommandExecutor::new();

    mock_executor
        .expect_podman_images()
        .times(..)
        .returning(|args| {
            if args
                .iter()
                .any(|a| a.contains("reference=localhost/test-builder"))
            {
                return Ok(create_success_output("localhost/test-builder:latest\n"));
            }
            let args_str = args.join(" ");
            if args_str.contains("trellis-stage-base") {
                Ok(create_success_output("abc123"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // Staleness checks - fresh timestamps
    mock_executor
        .expect_execute()
        .times(..)
        .returning(|cmd, _args| {
            if cmd == "podman" {
                Ok(create_success_output("2030-01-01T00:00:00Z"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // Build FAILS
    mock_executor
        .expect_podman_build_streaming()
        .times(..)
        .returning(|_| Ok(create_failure_streaming("Build failed")));

    // bootc should NOT be called at all - update() calls build_rootfs_container() first,
    // and if that fails, bootc upgrade is never reached
    mock_executor.expect_bootc().times(0);
    mock_executor.expect_bootc_streaming().times(0);

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_err(), "Update should fail when build fails");
}

#[test]
fn test_update_force_resume_accepted() {
    use std::{thread, time::Duration};

    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools"]);

    let mut cli = create_test_cli_with_command(Commands::Update {
        resume: true,
        force_resume: true, // Force resume to override stale checkpoint
        resume_from: None,
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string()];

    // Mock: base image exists but is stale
    let mut mock_executor = MockCommandExecutor::new();

    mock_executor
        .expect_podman_images()
        .times(..)
        .returning(|args| {
            if args
                .iter()
                .any(|a| a.contains("reference=localhost/test-builder"))
            {
                return Ok(create_success_output("localhost/test-builder:latest\n"));
            }
            let args_str = args.join(" ");
            if args_str.contains("trellis-stage-base") {
                Ok(create_success_output("abc123"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // Staleness checks - OLD timestamps (stale)
    mock_executor
        .expect_execute()
        .times(..)
        .returning(|cmd, _args| {
            if cmd == "podman" {
                Ok(create_success_output("2020-01-01T00:00:00Z"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // With force_resume=true, build should proceed
    mock_executor
        .expect_podman_build_streaming()
        .times(..)
        .returning(|_| Ok(create_success_streaming()));

    mock_executor
        .expect_podman_build()
        .times(..)
        .returning(|_| Ok(create_success_output("Build completed")));

    // bootc version check (called once) - upgrade uses bootc_streaming
    mock_executor.expect_bootc().times(1).returning(|args| {
        if args.contains(&"--version".to_string()) {
            Ok(create_success_output("bootc 1.0.0"))
        } else {
            panic!("unexpected bootc call with args: {:?}", args)
        }
    });

    mock_executor
        .expect_bootc_streaming()
        .times(1)
        .returning(|_| Ok(create_success_streaming()));

    // Touch containerfile to make it newer than mock image
    thread::sleep(Duration::from_millis(10));
    let containerfile_path = temp_dir.path().join("Containerfile.base");
    std::fs::write(&containerfile_path, "FROM alpine\nRUN echo modified\n").unwrap();

    let executor = Arc::new(mock_executor);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(
        result.is_ok(),
        "Update with force_resume should succeed despite stale checkpoint, got: {:?}",
        result.unwrap_err()
    );
}

// ============================================================================
// --resume-from CLI Option Integration Tests
// ============================================================================

/// Helper to setup a mock executor with fresh images for specific tags
fn setup_fresh_image_mock(mock: &mut MockCommandExecutor, existing_tags: &[&str]) {
    let existing_tags: Vec<String> = existing_tags.iter().map(|t| t.to_string()).collect();

    mock.expect_podman_images()
        .times(..)
        .returning(move |args| {
            // Check for builder tag query
            if args
                .iter()
                .any(|a| a.contains("reference=localhost/test-builder"))
            {
                return Ok(create_success_output("localhost/test-builder:latest\n"));
            }

            let args_str = args.join(" ");
            let image_exists = existing_tags
                .iter()
                .any(|tag| args_str.contains(tag.as_str()));

            if image_exists {
                Ok(create_success_output("abc123def456"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // Fresh images - timestamps in the future
    mock.expect_execute().times(..).returning(|cmd, _args| {
        if cmd == "podman" {
            Ok(create_success_output("2030-01-01T00:00:00Z"))
        } else {
            Ok(create_success_output(""))
        }
    });
}

/// Helper to setup a mock executor for successful builds
fn setup_build_success_mock(mock: &mut MockCommandExecutor) {
    mock.expect_podman_build_streaming()
        .times(..)
        .returning(|_| Ok(create_success_streaming()));

    mock.expect_podman_build()
        .times(..)
        .returning(|_| Ok(create_success_output("Build completed")));
}

#[test]
fn test_build_resume_from_valid_stage() {
    let temp_dir = TempDir::new().unwrap();

    // Create containerfiles for stages
    std::fs::write(
        temp_dir.path().join("Containerfile.base"),
        "FROM alpine\nRUN echo base\n",
    )
    .unwrap();
    std::fs::write(
        temp_dir.path().join("Containerfile.tools"),
        "FROM scratch\nRUN echo tools\n",
    )
    .unwrap();
    std::fs::write(
        temp_dir.path().join("Containerfile.final"),
        "FROM scratch\nRUN echo final\n",
    )
    .unwrap();

    // Setup CLI with --resume-from=base
    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: Some("base".to_string()),
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string(), "final".to_string()];

    // Create executor that shows base image exists
    let mut mock = MockCommandExecutor::new();
    setup_fresh_image_mock(&mut mock, &["trellis-stage-base"]);
    setup_build_success_mock(&mut mock);

    let executor = Arc::new(mock);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(
        result.is_ok(),
        "Build with --resume-from=base should succeed: {:?}",
        result.unwrap_err()
    );
}

#[test]
fn test_build_resume_from_nonexistent_stage_fails() {
    let temp_dir = TempDir::new().unwrap();

    // Create containerfiles for stages
    std::fs::write(
        temp_dir.path().join("Containerfile.base"),
        "FROM alpine\nRUN echo base\n",
    )
    .unwrap();

    // Setup CLI with --resume-from pointing to nonexistent stage
    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: Some("nonexistent".to_string()),
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string()];

    // Create mock executor with builder image present
    let mut mock = MockCommandExecutor::new();
    mock.expect_podman_images().times(..).returning(|args| {
        // Return builder image as present
        if args
            .iter()
            .any(|a| a.contains("reference=localhost/test-builder"))
        {
            return Ok(create_success_output("localhost/test-builder:latest\n"));
        }
        Ok(create_success_output(""))
    });

    let executor = Arc::new(mock);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_err());
    let error_message = result.unwrap_err().to_string();
    assert!(
        error_message.contains("nonexistent"),
        "Error should mention the nonexistent stage: {}",
        error_message
    );
}

#[test]
fn test_build_resume_from_no_image_fails() {
    let temp_dir = TempDir::new().unwrap();

    // Create containerfiles for stages
    std::fs::write(
        temp_dir.path().join("Containerfile.base"),
        "FROM alpine\nRUN echo base\n",
    )
    .unwrap();
    std::fs::write(
        temp_dir.path().join("Containerfile.tools"),
        "FROM scratch\nRUN echo tools\n",
    )
    .unwrap();

    // Setup CLI with --resume-from=tools (but no image exists)
    let mut cli = create_test_cli_with_command(Commands::Build {
        resume: false,
        force_resume: false,
        resume_from: Some("tools".to_string()),
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string()];

    // Create executor where builder exists but stage images don't
    let mut mock = MockCommandExecutor::new();
    mock.expect_podman_images().times(..).returning(|args| {
        // Return builder image as present
        if args
            .iter()
            .any(|a| a.contains("reference=localhost/test-builder"))
        {
            return Ok(create_success_output("localhost/test-builder:latest\n"));
        }
        // No stage images exist
        Ok(create_success_output(""))
    });

    let executor = Arc::new(mock);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(result.is_err());
    let error_message = result.unwrap_err().to_string();
    assert!(
        error_message.contains("no built image"),
        "Error should mention no built image: {}",
        error_message
    );
}

#[test]
fn test_update_resume_from_valid_stage() {
    let temp_dir = TempDir::new().unwrap();

    // Create containerfiles for stages
    std::fs::write(
        temp_dir.path().join("Containerfile.base"),
        "FROM alpine\nRUN echo base\n",
    )
    .unwrap();
    std::fs::write(
        temp_dir.path().join("Containerfile.tools"),
        "FROM scratch\nRUN echo tools\n",
    )
    .unwrap();

    // Setup CLI with --resume-from=base for update command
    let mut cli = create_test_cli_with_command(Commands::Update {
        resume: false,
        force_resume: false,
        resume_from: Some("base".to_string()),
    });
    cli.stages_dir = Some(temp_dir.path().to_path_buf());
    cli.rootfs_stages = vec!["base".to_string(), "tools".to_string()];

    // Create executor that shows base image exists
    let mut mock = MockCommandExecutor::new();
    setup_fresh_image_mock(&mut mock, &["trellis-stage-base"]);
    setup_build_success_mock(&mut mock);

    // Add bootc mocking for update command
    mock.expect_bootc().times(1).returning(|args| {
        if args.contains(&"--version".to_string()) {
            Ok(create_success_output("bootc 1.0.0"))
        } else {
            panic!("unexpected bootc call with args: {:?}", args)
        }
    });
    mock.expect_bootc_streaming()
        .times(1)
        .returning(|_| Ok(create_success_streaming()));

    let executor = Arc::new(mock);
    let user_interaction = Arc::new(MockUserInteractionScenarios::never_called());
    let app = TrellisApp::with_executor(cli, executor).unwrap();

    let result = app.run_with_user_interaction(user_interaction);
    assert!(
        result.is_ok(),
        "Update with --resume-from=base should succeed: {:?}",
        result.unwrap_err()
    );
}
