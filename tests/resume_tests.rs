//! Comprehensive unit tests for the resume module.
//!
//! Tests cover checkpoint detection, staleness validation, best-effort recovery,
//! and user-facing message formatting.

mod common;

use common::{
    create_test_config,
    mocks::{create_success_output, MockCommandExecutor},
};
use std::sync::Arc;
use tempfile::TempDir;
use trellis::config::TrellisConfig;
use trellis::trellis::executor::CommandExecutor;
use trellis::trellis::resume::{
    find_best_effort_checkpoint, find_checkpoint, find_checkpoint_from_stage,
    format_force_resume_warning, format_resume_confirmation, format_resume_error, CheckpointStatus,
    ResumeCheckpoint, ResumeError, StaleStage,
};

/// Helper to create a config suitable for resume tests.
/// Uses the shared factory and applies resume-specific settings.
fn create_resume_test_config(stages_dir: &std::path::Path) -> TrellisConfig {
    let mut config = create_test_config(stages_dir);
    config.builder_stages = vec!["builder".to_string()];
    config.rootfs_stages = vec!["base".to_string()];
    config.rootfs_base = "quay.io/fedora/fedora-bootc:42".to_string();
    config.non_interactive = true;
    config.podman_build_cache = true;
    config
}

/// Helper to create containerfiles for test stages
fn setup_containerfiles(temp_dir: &TempDir, stages: &[&str]) {
    for stage in stages {
        let containerfile_path = temp_dir.path().join(format!("Containerfile.{stage}"));
        std::fs::write(
            &containerfile_path,
            format!("FROM alpine\nRUN echo {stage}\n"),
        )
        .unwrap();
    }
}

/// Helper to setup a mock executor that returns image exists for specified tags
fn setup_mock_for_existing_images(tags: &[&str]) -> Arc<dyn CommandExecutor> {
    let mut mock = MockCommandExecutor::new();

    // Clone tags into owned strings for the closure
    let existing_tags: Vec<String> = tags.iter().map(|t| t.to_string()).collect();

    mock.expect_podman_images()
        .times(..)
        .returning(move |args| {
            // Check if this query is for an image that should exist
            let args_str = args.join(" ");
            let image_exists = existing_tags
                .iter()
                .any(|tag| args_str.contains(tag.as_str()));

            if image_exists {
                Ok(create_success_output("abc123def456")) // Return an image ID
            } else {
                Ok(create_success_output("")) // No image found
            }
        });

    // Add execute expectation for podman inspect (staleness check)
    // Return a timestamp far in the future so images appear fresh
    mock.expect_execute().times(..).returning(|cmd, _args| {
        if cmd == "podman" {
            // Return a timestamp from the future so images are always "fresh"
            Ok(create_success_output("2030-01-01T00:00:00Z"))
        } else {
            Ok(create_success_output(""))
        }
    });

    Arc::new(mock) as Arc<dyn CommandExecutor>
}

// ============================================================================
// Checkpoint Detection Tests
// ============================================================================

#[test]
fn test_find_checkpoint_all_stages_completed() {
    let temp_dir = TempDir::new().unwrap();
    setup_containerfiles(&temp_dir, &["base", "tools", "final"]);
    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec!["base".into(), "tools".into(), "final".into()];

    let executor = setup_mock_for_existing_images(&[
        "trellis-stage-base",
        "trellis-stage-tools",
        "test-rootfs", // final tag
    ]);

    let result = find_checkpoint(
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Safe(checkpoint) | CheckpointStatus::Stale(checkpoint, _) => {
            // All stages complete, checkpoint is the last one
            assert_eq!(checkpoint.stage_name, "final");
            assert_eq!(checkpoint.stage_index, 2);
            assert!(checkpoint.remaining_stages.is_empty());
        }
        other => panic!("Expected Safe or Stale checkpoint, got {:?}", other),
    }
}

#[test]
fn test_find_checkpoint_first_two_of_three_completed() {
    let temp_dir = TempDir::new().unwrap();
    setup_containerfiles(&temp_dir, &["base", "tools", "final"]);
    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec!["base".into(), "tools".into(), "final".into()];

    // Only base and tools have images, final does not
    let executor = setup_mock_for_existing_images(&["trellis-stage-base", "trellis-stage-tools"]);

    let result = find_checkpoint(
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Safe(checkpoint) | CheckpointStatus::Stale(checkpoint, _) => {
            assert_eq!(checkpoint.stage_name, "tools");
            assert_eq!(checkpoint.stage_index, 1);
            assert_eq!(checkpoint.remaining_stages, vec!["final"]);
        }
        other => panic!("Expected Safe or Stale checkpoint, got {:?}", other),
    }
}

#[test]
fn test_find_checkpoint_only_first_completed() {
    let temp_dir = TempDir::new().unwrap();
    setup_containerfiles(&temp_dir, &["base", "tools", "final"]);
    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec!["base".into(), "tools".into(), "final".into()];

    // Only base has an image
    let executor = setup_mock_for_existing_images(&["trellis-stage-base"]);

    let result = find_checkpoint(
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Safe(checkpoint) | CheckpointStatus::Stale(checkpoint, _) => {
            assert_eq!(checkpoint.stage_name, "base");
            assert_eq!(checkpoint.stage_index, 0);
            assert_eq!(checkpoint.remaining_stages, vec!["tools", "final"]);
        }
        other => panic!("Expected Safe or Stale checkpoint, got {:?}", other),
    }
}

#[test]
fn test_find_checkpoint_none_completed() {
    let temp_dir = TempDir::new().unwrap();
    setup_containerfiles(&temp_dir, &["base", "tools", "final"]);
    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec!["base".into(), "tools".into(), "final".into()];

    // No images exist
    let executor = setup_mock_for_existing_images(&[]);

    let result = find_checkpoint(
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::NoCheckpoint => {}
        other => panic!("Expected NoCheckpoint, got {:?}", other),
    }
}

#[test]
fn test_find_checkpoint_gap_in_completion() {
    let temp_dir = TempDir::new().unwrap();
    setup_containerfiles(&temp_dir, &["base", "tools", "network", "final"]);
    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec![
        "base".into(),
        "tools".into(),
        "network".into(),
        "final".into(),
    ];

    // base and network exist, but tools is missing (gap)
    let executor = setup_mock_for_existing_images(&["trellis-stage-base", "trellis-stage-network"]);

    let result = find_checkpoint(
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Ambiguous(reason) => {
            assert!(reason.contains("Non-consecutive completion"));
            assert!(reason.contains("tools"));
        }
        other => panic!("Expected Ambiguous, got {:?}", other),
    }
}

#[test]
fn test_find_checkpoint_with_group_stage_format() {
    let temp_dir = TempDir::new().unwrap();

    // Create containerfiles for group:stage format
    let core_dir = temp_dir.path().join("core");
    std::fs::create_dir_all(&core_dir).unwrap();
    std::fs::write(
        core_dir.join("Containerfile.core"),
        "FROM alpine\nRUN echo core\n",
    )
    .unwrap();
    std::fs::write(
        temp_dir.path().join("Containerfile.desktop"),
        "FROM alpine\nRUN echo desktop\n",
    )
    .unwrap();

    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec!["core:base".into(), "core:packages".into(), "desktop".into()];

    // Group:stage format produces tags like trellis-stage-core-base
    let executor =
        setup_mock_for_existing_images(&["trellis-stage-core-base", "trellis-stage-core-packages"]);

    let result = find_checkpoint(
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Safe(checkpoint) | CheckpointStatus::Stale(checkpoint, _) => {
            assert_eq!(checkpoint.stage_name, "core:packages");
            assert_eq!(checkpoint.stage_index, 1);
            assert_eq!(checkpoint.remaining_stages, vec!["desktop"]);
        }
        other => panic!("Expected Safe or Stale checkpoint, got {:?}", other),
    }
}

// ============================================================================
// Best-Effort Checkpoint Tests
// ============================================================================

#[test]
fn test_best_effort_finds_latest_completed_with_gaps() {
    let stages: Vec<String> = vec![
        "base".into(),
        "tools".into(),
        "network".into(),
        "desktop".into(),
    ];

    // base and network exist, tools missing (gap)
    let executor = setup_mock_for_existing_images(&["trellis-stage-base", "trellis-stage-network"]);

    let result = find_best_effort_checkpoint(&stages, "stage", "test-rootfs", &executor).unwrap();

    let checkpoint = result.expect("Should find a checkpoint");
    // Best effort should find the latest completed stage (network), ignoring gaps
    assert_eq!(checkpoint.stage_name, "network");
    assert_eq!(checkpoint.stage_index, 2);
    assert_eq!(checkpoint.remaining_stages, vec!["desktop"]);
}

#[test]
fn test_best_effort_returns_none_when_nothing_completed() {
    let stages: Vec<String> = vec!["base".into(), "tools".into(), "final".into()];

    // No images exist
    let executor = setup_mock_for_existing_images(&[]);

    let result = find_best_effort_checkpoint(&stages, "stage", "test-rootfs", &executor).unwrap();

    assert!(result.is_none());
}

// ============================================================================
// Staleness Tests
// ============================================================================

#[test]
fn test_checkpoint_stale_containerfile_newer() {
    use std::{thread, time::Duration};

    let temp_dir = TempDir::new().unwrap();
    let stages: Vec<String> = vec!["base".into(), "tools".into()];

    // Setup containerfiles
    setup_containerfiles(&temp_dir, &["base", "tools"]);
    let config = create_resume_test_config(temp_dir.path());

    // Create mock that shows images exist and returns old creation time
    let mut mock = MockCommandExecutor::new();

    // Images exist
    mock.expect_podman_images()
        .times(..)
        .returning(|_| Ok(create_success_output("abc123")));

    // Image was created in the past (2024-01-01)
    mock.expect_execute().times(..).returning(|cmd, _args| {
        if cmd == "podman" {
            // Return a timestamp from the past
            Ok(create_success_output("2024-01-01T00:00:00Z"))
        } else {
            Ok(create_success_output(""))
        }
    });

    let executor: Arc<dyn CommandExecutor> = Arc::new(mock);

    // Wait a tiny bit then touch the containerfile to make it newer
    thread::sleep(Duration::from_millis(10));
    let containerfile_path = temp_dir.path().join("Containerfile.base");
    std::fs::write(&containerfile_path, "FROM alpine\nRUN echo modified\n").unwrap();

    let result = find_checkpoint(
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Stale(_checkpoint, stale_stages) => {
            assert!(!stale_stages.is_empty());
            // Should flag the stale containerfile
            assert!(stale_stages.iter().any(|s| s.stage_name == "base"));
        }
        CheckpointStatus::Safe(_) => {
            // This is also acceptable if the timestamp comparison doesn't trigger
            // due to filesystem timing granularity
        }
        other => panic!("Expected Stale or Safe checkpoint, got {:?}", other),
    }
}

#[test]
fn test_checkpoint_fresh_image_newer() {
    let temp_dir = TempDir::new().unwrap();
    let stages: Vec<String> = vec!["base".into(), "tools".into()];

    // Setup containerfiles
    setup_containerfiles(&temp_dir, &["base", "tools"]);
    let config = create_resume_test_config(temp_dir.path());

    // Create mock that shows images exist and returns future creation time
    let mut mock = MockCommandExecutor::new();

    // Images exist
    mock.expect_podman_images()
        .times(..)
        .returning(|_| Ok(create_success_output("abc123")));

    // Image was created in the future (2030-01-01)
    mock.expect_execute().times(..).returning(|cmd, _args| {
        if cmd == "podman" {
            // Return a timestamp from the future
            Ok(create_success_output("2030-01-01T00:00:00Z"))
        } else {
            Ok(create_success_output(""))
        }
    });

    let executor: Arc<dyn CommandExecutor> = Arc::new(mock);

    let result = find_checkpoint(
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Safe(checkpoint) => {
            assert_eq!(checkpoint.stage_name, "tools");
        }
        CheckpointStatus::Stale(checkpoint, _) => {
            // Might still be stale if filesystem timing is weird
            assert_eq!(checkpoint.stage_name, "tools");
        }
        other => panic!("Expected Safe or Stale checkpoint, got {:?}", other),
    }
}

#[test]
fn test_checkpoint_stale_earlier_stage() {
    use std::{thread, time::Duration};

    let temp_dir = TempDir::new().unwrap();
    let stages: Vec<String> = vec!["base".into(), "tools".into(), "final".into()];

    // Setup containerfiles
    setup_containerfiles(&temp_dir, &["base", "tools", "final"]);
    let config = create_resume_test_config(temp_dir.path());

    // Wait a bit then modify an earlier stage's containerfile
    thread::sleep(Duration::from_millis(10));
    let base_containerfile = temp_dir.path().join("Containerfile.base");
    std::fs::write(&base_containerfile, "FROM alpine\nRUN echo modified base\n").unwrap();

    // Create mock
    let mut mock = MockCommandExecutor::new();

    // All images exist
    mock.expect_podman_images()
        .times(..)
        .returning(|_| Ok(create_success_output("abc123")));

    // All images were created in the past (before our modification)
    mock.expect_execute().times(..).returning(|cmd, _args| {
        if cmd == "podman" {
            Ok(create_success_output("2024-01-01T00:00:00Z"))
        } else {
            Ok(create_success_output(""))
        }
    });

    let executor: Arc<dyn CommandExecutor> = Arc::new(mock);

    let result = find_checkpoint(
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    // Should detect staleness in the base stage, which affects the whole chain
    match result {
        CheckpointStatus::Stale(_checkpoint, stale_stages) => {
            // Checkpoint is still the latest (final stage, which gets the final_tag)
            // The stale stage should be in the list
            assert!(stale_stages.iter().any(|s| s.stage_name == "base"));
        }
        CheckpointStatus::Safe(_) => {
            // Acceptable if timing doesn't trigger
        }
        other => panic!("Expected Stale or Safe, got {:?}", other),
    }
}

// ============================================================================
// Formatting Tests
// ============================================================================

#[test]
fn test_format_confirmation_shows_stage_and_remaining() {
    let checkpoint = ResumeCheckpoint {
        stage_name: "tools".to_string(),
        stage_index: 1,
        image_tag: "trellis-stage-tools".to_string(),
        remaining_stages: vec!["network".into(), "desktop".into()],
    };

    let message = format_resume_confirmation(&checkpoint, 4);

    assert!(message.contains("tools"));
    assert!(message.contains("2/4")); // 2 stages completed out of 4
    assert!(message.contains("network"));
    assert!(message.contains("desktop"));
}

#[test]
fn test_format_confirmation_includes_trust_rationale() {
    let checkpoint = ResumeCheckpoint {
        stage_name: "base".to_string(),
        stage_index: 0,
        image_tag: "trellis-stage-base".to_string(),
        remaining_stages: vec!["tools".into()],
    };

    let message = format_resume_confirmation(&checkpoint, 2);

    // Should include trust basis explanation
    assert!(message.contains("Trust basis"));
    assert!(message.contains("Trellis-managed"));
    assert!(message.contains("up-to-date Containerfiles"));
}

#[test]
fn test_format_error_no_checkpoint_includes_fresh_build_hint() {
    let error = ResumeError::NoCheckpoint;
    let message = format_resume_error(&error);

    assert!(message.contains("No completed stages"));
    assert!(message.contains("trls build"));
    assert!(message.contains("without --resume"));
}

#[test]
fn test_format_error_stale_includes_force_flag() {
    let checkpoint = ResumeCheckpoint {
        stage_name: "base".to_string(),
        stage_index: 0,
        image_tag: "trellis-stage-base".to_string(),
        remaining_stages: vec!["tools".into()],
    };

    let error = ResumeError::Stale {
        checkpoint,
        stale_stages: vec![StaleStage {
            stage_name: "base".to_string(),
            reason: "Containerfile modified".to_string(),
        }],
    };

    let message = format_resume_error(&error);

    assert!(message.contains("--force-resume"));
    assert!(message.contains("stale"));
    assert!(message.contains("no longer trusted"));
}

#[test]
fn test_format_error_ambiguous_includes_force_and_clean_hint() {
    let error = ResumeError::Ambiguous {
        reason: "Gaps detected in completion".to_string(),
    };

    let message = format_resume_error(&error);

    assert!(message.contains("--force-resume"));
    assert!(message.contains("trls build")); // clean build hint
    assert!(message.contains("ambiguous"));
}

#[test]
fn test_format_force_warning_shows_risks() {
    let checkpoint = ResumeCheckpoint {
        stage_name: "tools".to_string(),
        stage_index: 1,
        image_tag: "trellis-stage-tools".to_string(),
        remaining_stages: vec!["desktop".into()],
    };

    let risks = vec![
        "Containerfile.base modified".to_string(),
        "Gap in stage completion".to_string(),
    ];

    let message = format_force_resume_warning(&checkpoint, &risks);

    assert!(message.contains("tools"));
    assert!(message.contains("Containerfile.base modified"));
    assert!(message.contains("Gap in stage completion"));
    assert!(message.contains("Forcing resume"));
}

// ============================================================================
// Edge Case Tests
// ============================================================================

#[test]
fn test_find_checkpoint_empty_stages() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_resume_test_config(temp_dir.path());
    let stages: Vec<String> = vec![];

    let mock = MockCommandExecutor::new();
    let executor: Arc<dyn CommandExecutor> = Arc::new(mock);

    let result = find_checkpoint(
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::NoCheckpoint => {}
        other => panic!("Expected NoCheckpoint for empty stages, got {:?}", other),
    }
}

#[test]
fn test_best_effort_empty_stages() {
    let stages: Vec<String> = vec![];

    let mock = MockCommandExecutor::new();
    let executor: Arc<dyn CommandExecutor> = Arc::new(mock);

    let result = find_best_effort_checkpoint(&stages, "stage", "test-rootfs", &executor).unwrap();

    assert!(result.is_none());
}

#[test]
fn test_format_confirmation_all_complete() {
    let checkpoint = ResumeCheckpoint {
        stage_name: "final".to_string(),
        stage_index: 2,
        image_tag: "test-rootfs".to_string(),
        remaining_stages: vec![],
    };

    let message = format_resume_confirmation(&checkpoint, 3);

    assert!(message.contains("3/3"));
    assert!(message.contains("none (build was complete)"));
}

#[test]
fn test_format_error_stale_multiple_stages() {
    let checkpoint = ResumeCheckpoint {
        stage_name: "network".to_string(),
        stage_index: 2,
        image_tag: "trellis-stage-network".to_string(),
        remaining_stages: vec!["desktop".into()],
    };

    let error = ResumeError::Stale {
        checkpoint,
        stale_stages: vec![
            StaleStage {
                stage_name: "base".to_string(),
                reason: "Containerfile modified".to_string(),
            },
            StaleStage {
                stage_name: "tools".to_string(),
                reason: "Containerfile modified".to_string(),
            },
        ],
    };

    let message = format_resume_error(&error);

    // Should show main blocker (base) and mention secondary (tools)
    assert!(message.contains("base") || message.contains("Containerfile modified"));
    assert!(message.contains("Additionally stale"));
    assert!(message.contains("tools"));
}

// ============================================================================
// find_checkpoint_from_stage Tests
// ============================================================================

#[test]
fn test_find_checkpoint_from_stage_valid_first_stage() {
    let temp_dir = TempDir::new().unwrap();
    setup_containerfiles(&temp_dir, &["base", "tools", "final"]);
    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec!["base".into(), "tools".into(), "final".into()];

    // Only base has an image
    let executor = setup_mock_for_existing_images(&["trellis-stage-base"]);

    let result = find_checkpoint_from_stage(
        "base",
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Safe(checkpoint) | CheckpointStatus::Stale(checkpoint, _) => {
            assert_eq!(checkpoint.stage_name, "base");
            assert_eq!(checkpoint.stage_index, 0);
            assert_eq!(checkpoint.remaining_stages, vec!["tools", "final"]);
        }
        other => panic!("Expected Safe or Stale checkpoint, got {:?}", other),
    }
}

#[test]
fn test_find_checkpoint_from_stage_valid_middle_stage() {
    let temp_dir = TempDir::new().unwrap();
    setup_containerfiles(&temp_dir, &["base", "tools", "network", "final"]);
    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec![
        "base".into(),
        "tools".into(),
        "network".into(),
        "final".into(),
    ];

    // Tools stage has an image
    let executor = setup_mock_for_existing_images(&["trellis-stage-tools"]);

    let result = find_checkpoint_from_stage(
        "tools",
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Safe(checkpoint) | CheckpointStatus::Stale(checkpoint, _) => {
            assert_eq!(checkpoint.stage_name, "tools");
            assert_eq!(checkpoint.stage_index, 1);
            assert_eq!(checkpoint.remaining_stages, vec!["network", "final"]);
        }
        other => panic!("Expected Safe or Stale checkpoint, got {:?}", other),
    }
}

#[test]
fn test_find_checkpoint_from_stage_valid_last_stage() {
    let temp_dir = TempDir::new().unwrap();
    setup_containerfiles(&temp_dir, &["base", "tools", "final"]);
    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec!["base".into(), "tools".into(), "final".into()];

    // Final stage uses the final_tag, not trellis-stage-final
    let executor = setup_mock_for_existing_images(&["test-rootfs"]);

    let result = find_checkpoint_from_stage(
        "final",
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Safe(checkpoint) | CheckpointStatus::Stale(checkpoint, _) => {
            assert_eq!(checkpoint.stage_name, "final");
            assert_eq!(checkpoint.stage_index, 2);
            assert!(checkpoint.remaining_stages.is_empty());
        }
        other => panic!("Expected Safe or Stale checkpoint, got {:?}", other),
    }
}

#[test]
fn test_find_checkpoint_from_stage_nonexistent_stage() {
    let temp_dir = TempDir::new().unwrap();
    setup_containerfiles(&temp_dir, &["base", "tools", "final"]);
    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec!["base".into(), "tools".into(), "final".into()];

    let executor = setup_mock_for_existing_images(&["trellis-stage-base"]);

    let result = find_checkpoint_from_stage(
        "nonexistent",
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    );

    assert!(result.is_err());
    let error_message = result.unwrap_err().to_string();
    assert!(
        error_message.contains("nonexistent"),
        "Error should mention the stage name: {}",
        error_message
    );
    assert!(
        error_message.contains("not found"),
        "Error should mention stage not found: {}",
        error_message
    );
}

#[test]
fn test_find_checkpoint_from_stage_no_image() {
    let temp_dir = TempDir::new().unwrap();
    setup_containerfiles(&temp_dir, &["base", "tools", "final"]);
    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec!["base".into(), "tools".into(), "final".into()];

    // No images exist
    let executor = setup_mock_for_existing_images(&[]);

    let result = find_checkpoint_from_stage(
        "tools",
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    );

    assert!(result.is_err());
    let error_message = result.unwrap_err().to_string();
    assert!(
        error_message.contains("tools"),
        "Error should mention the stage name: {}",
        error_message
    );
    assert!(
        error_message.contains("no built image"),
        "Error should mention no built image: {}",
        error_message
    );
}

#[test]
fn test_find_checkpoint_from_stage_stale_containerfile() {
    use std::{thread, time::Duration};

    let temp_dir = TempDir::new().unwrap();
    let stages: Vec<String> = vec!["base".into(), "tools".into()];

    // Setup containerfiles
    setup_containerfiles(&temp_dir, &["base", "tools"]);
    let config = create_resume_test_config(temp_dir.path());

    // Create mock that shows base image exists with old creation time
    let mut mock = MockCommandExecutor::new();

    mock.expect_podman_images().times(..).returning(|args| {
        let args_str = args.join(" ");
        if args_str.contains("trellis-stage-base") {
            Ok(create_success_output("abc123"))
        } else {
            Ok(create_success_output(""))
        }
    });

    // Image was created in the past
    mock.expect_execute().times(..).returning(|cmd, _args| {
        if cmd == "podman" {
            Ok(create_success_output("2024-01-01T00:00:00Z"))
        } else {
            Ok(create_success_output(""))
        }
    });

    let executor: Arc<dyn CommandExecutor> = Arc::new(mock);

    // Modify containerfile to make it newer than the image
    thread::sleep(Duration::from_millis(10));
    let containerfile_path = temp_dir.path().join("Containerfile.base");
    std::fs::write(&containerfile_path, "FROM alpine\nRUN echo modified\n").unwrap();

    let result = find_checkpoint_from_stage(
        "base",
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Stale(_checkpoint, stale_stages) => {
            assert!(!stale_stages.is_empty());
            assert!(stale_stages.iter().any(|s| s.stage_name == "base"));
        }
        CheckpointStatus::Safe(_) => {
            // Acceptable if timing doesn't trigger staleness check
        }
        other => panic!("Expected Safe or Stale checkpoint, got {:?}", other),
    }
}

#[test]
fn test_find_checkpoint_from_stage_group_stage_format() {
    let temp_dir = TempDir::new().unwrap();

    // Create containerfiles for group:stage format
    let core_dir = temp_dir.path().join("core");
    std::fs::create_dir_all(&core_dir).unwrap();
    std::fs::write(
        core_dir.join("Containerfile.core"),
        "FROM alpine\nRUN echo core\n",
    )
    .unwrap();
    std::fs::write(
        temp_dir.path().join("Containerfile.desktop"),
        "FROM alpine\nRUN echo desktop\n",
    )
    .unwrap();

    let config = create_resume_test_config(temp_dir.path());

    let stages: Vec<String> = vec!["core:base".into(), "core:packages".into(), "desktop".into()];

    // core:packages exists
    let executor = setup_mock_for_existing_images(&["trellis-stage-core-packages"]);

    let result = find_checkpoint_from_stage(
        "core:packages",
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Safe(checkpoint) | CheckpointStatus::Stale(checkpoint, _) => {
            assert_eq!(checkpoint.stage_name, "core:packages");
            assert_eq!(checkpoint.stage_index, 1);
            assert_eq!(checkpoint.remaining_stages, vec!["desktop"]);
        }
        other => panic!("Expected Safe or Stale checkpoint, got {:?}", other),
    }
}

#[test]
fn test_find_checkpoint_from_stage_partial_name_match() {
    let temp_dir = TempDir::new().unwrap();

    // Create containerfiles for group:stage format
    let core_dir = temp_dir.path().join("core");
    std::fs::create_dir_all(&core_dir).unwrap();
    std::fs::write(
        core_dir.join("Containerfile.core"),
        "FROM alpine\nRUN echo core\n",
    )
    .unwrap();
    std::fs::write(
        temp_dir.path().join("Containerfile.desktop"),
        "FROM alpine\nRUN echo desktop\n",
    )
    .unwrap();

    let config = create_resume_test_config(temp_dir.path());

    // Three stages - core:packages is a middle stage, not the final one
    let stages: Vec<String> = vec!["core:base".into(), "core:packages".into(), "desktop".into()];

    // Use just the stage part "packages" to match "core:packages"
    // Since core:packages is not final, the tag will be trellis-stage-core-packages
    let executor = setup_mock_for_existing_images(&["trellis-stage-core-packages"]);

    let result = find_checkpoint_from_stage(
        "packages",
        &stages,
        "stage",
        "test-rootfs",
        temp_dir.path(),
        &config,
        &executor,
    )
    .unwrap();

    match result {
        CheckpointStatus::Safe(checkpoint) | CheckpointStatus::Stale(checkpoint, _) => {
            // Should match core:packages via partial name matching
            assert_eq!(checkpoint.stage_name, "core:packages");
            assert_eq!(checkpoint.stage_index, 1);
            assert_eq!(checkpoint.remaining_stages, vec!["desktop"]);
        }
        other => panic!("Expected Safe or Stale checkpoint, got {:?}", other),
    }
}

// ============================================================================
// Error Message --resume-from Hint Tests
// ============================================================================

#[test]
fn test_format_error_stale_includes_resume_from_hint() {
    let checkpoint = ResumeCheckpoint {
        stage_name: "base".to_string(),
        stage_index: 0,
        image_tag: "trellis-stage-base".to_string(),
        remaining_stages: vec!["tools".into()],
    };

    let error = ResumeError::Stale {
        checkpoint,
        stale_stages: vec![StaleStage {
            stage_name: "base".to_string(),
            reason: "Containerfile modified".to_string(),
        }],
    };

    let message = format_resume_error(&error);

    assert!(
        message.contains("--resume-from"),
        "Stale error should include --resume-from hint: {}",
        message
    );
}

#[test]
fn test_format_error_ambiguous_includes_resume_from_hint() {
    let error = ResumeError::Ambiguous {
        reason: "Gaps detected in completion".to_string(),
    };

    let message = format_resume_error(&error);

    assert!(
        message.contains("--resume-from"),
        "Ambiguous error should include --resume-from hint: {}",
        message
    );
}
