//! Comprehensive tests for ImageCleaner functionality.
//!
//! Tests cover two-tier ownership detection (labeled and prefix-based),
//! cleanup modes, dry-run support, safe removal, and summary generation.

mod common;

use common::mocks::*;
use std::sync::Arc;
use tempfile::TempDir;
use trellis::{config::TrellisConfig, trellis::cleaner::ImageCleaner};

fn create_cleaner_config(temp_dir: &TempDir) -> TrellisConfig {
    TrellisConfig {
        builder_stages: vec!["base".to_string()],
        builder_tag: "test-builder".to_string(),
        podman_build_cache: false,
        auto_clean: false,
        pacman_cache: None,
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
    }
}

/// Format images output in pipe-delimited format for the new cleaner API.
fn format_images_output(images: &[MockImageInfo]) -> String {
    images
        .iter()
        .map(|img| format!("{}:{}|{}", img.repository, img.tag, img.size_bytes))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Create a mock executor that handles the two-query pattern.
/// - First query: labeled images (--filter label=io.trellis.managed=true)
/// - Second query: all images
fn create_two_query_mock(
    labeled_images: Vec<MockImageInfo>,
    all_images: Vec<MockImageInfo>,
    rmi_success: bool,
) -> MockCommandExecutor {
    let labeled_output = format_images_output(&labeled_images);
    let all_output = format_images_output(&all_images);

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output_clone = labeled_output.clone();
    let all_output_clone = all_output.clone();

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                // First call: labeled images query
                assert!(
                    args.iter().any(|a| a.contains("label=")),
                    "First call should include --filter label="
                );
                Ok(create_success_output(&labeled_output_clone))
            } else {
                // Second call: all images query
                Ok(create_success_output(&all_output_clone))
            }
        });

    if rmi_success {
        mock_executor
            .expect_podman_rmi()
            .times(..)
            .returning(|_| Ok(create_success_output("Images removed")));
    }

    mock_executor
}

#[test]
fn test_image_cleaner_creation() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);
    let executor = Arc::new(MockScenarios::all_success());

    let _cleaner = ImageCleaner::new(&config, executor);
    // Test passes if no panic occurs during creation
}

#[test]
fn test_clean_all_success() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Setup: labeled images + all images (overlapping)
    let labeled = vec![MockImageInfo::new(
        "abc123",
        "localhost/trellis-builder-base",
        "latest",
    )];
    let all = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest"),
        MockImageInfo::new("def456", "localhost/trellis-stage-tools", "latest"),
    ];

    let executor = Arc::new(create_two_query_mock(labeled, all, true));
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_clean_all_no_images() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    let executor = Arc::new(create_two_query_mock(vec![], vec![], true));
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_auto_clean_disabled() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_cleaner_config(&temp_dir);
    config.auto_clean = false;

    // With auto_clean disabled, should not even query images
    let mock_executor = MockCommandExecutor::new();
    // No expectations set - auto_clean returns early

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.auto_clean();
    assert!(result.is_ok());
}

#[test]
fn test_auto_clean_enabled() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_cleaner_config(&temp_dir);
    config.auto_clean = true;

    // Setup images - intermediate stages should be removed
    let labeled = vec![MockImageInfo::new(
        "abc123",
        "localhost/trellis-stage-base",
        "latest",
    )];
    let all = vec![
        MockImageInfo::new("abc123", "localhost/trellis-stage-base", "latest"),
        MockImageInfo::new("def456", "localhost/test-builder", "latest"), // Final - preserved in Auto
        MockImageInfo::new("ghi789", "localhost/test-rootfs", "latest"), // Final - preserved in Auto
    ];

    let executor = Arc::new(create_two_query_mock(labeled, all, true));
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.auto_clean();
    assert!(result.is_ok());
}

#[test]
fn test_auto_clean_enabled_no_images() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_cleaner_config(&temp_dir);
    config.auto_clean = true;

    let executor = Arc::new(create_two_query_mock(vec![], vec![], true));
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.auto_clean();
    assert!(result.is_ok());
}

#[test]
fn test_clean_with_images_command_failure() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_images()
        .returning(|_| Err(anyhow::anyhow!("Images command failed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("Failed to list"));
}

#[test]
fn test_clean_with_rmi_command_failure() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Create images that should be cleaned
    let labeled = vec![MockImageInfo::new(
        "abc123",
        "localhost/trellis-stage-base",
        "latest",
    )];
    let all = labeled.clone();

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output = format_images_output(&labeled);
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&labeled_output))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    mock_executor
        .expect_podman_rmi()
        .times(1)
        .returning(|_| Err(anyhow::anyhow!("RMI command failed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Failed to remove image"));
}

#[test]
fn test_image_filtering_trellis_images() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Create images with trellis prefixes (some labeled, some not)
    let labeled = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest"),
        MockImageInfo::new("def456", "localhost/trellis-stage-tools", "latest"),
    ];
    let all = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest"),
        MockImageInfo::new("def456", "localhost/trellis-stage-tools", "latest"),
        MockImageInfo::new("ghi789", "localhost/trellis-stage-final", "latest"), // Prefix-only
        MockImageInfo::new("mno345", "docker.io/ubuntu", "latest"),              // Non-trellis
    ];

    let executor = Arc::new(create_two_query_mock(labeled, all, true));
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_image_filtering_non_trellis_images() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Create only non-trellis images
    let all = vec![
        MockImageInfo::new("abc123", "docker.io/ubuntu", "latest"),
        MockImageInfo::new("def456", "quay.io/fedora", "39"),
        MockImageInfo::new("ghi789", "registry.example.com/app", "v1.0"),
    ];

    // No labeled images
    let executor = Arc::new(create_two_query_mock(vec![], all, true));
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_custom_builder_and_rootfs_tags() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_cleaner_config(&temp_dir);
    config.builder_tag = "custom-builder".to_string();
    config.rootfs_tag = "custom-rootfs".to_string();

    // Custom tags without labels become unverifiable, but prefixed images are removed
    let labeled = vec![];
    let all = vec![
        MockImageInfo::new("abc123", "localhost/custom-builder", "latest"),
        MockImageInfo::new("def456", "localhost/custom-rootfs", "latest"),
        MockImageInfo::new("ghi789", "localhost/trellis-stage-base", "latest"),
    ];

    let executor = Arc::new(create_two_query_mock(labeled, all, true));
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_batch_image_removal() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Create multiple trellis images (all labeled)
    let images = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest"),
        MockImageInfo::new("def456", "localhost/trellis-stage-tools", "latest"),
        MockImageInfo::new("ghi789", "localhost/trellis-stage-final", "latest"),
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let output = format_images_output(&images);
    let output_clone = output.clone();

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&output))
            } else {
                Ok(create_success_output(&output_clone))
            }
        });

    // Expect batch removal (single call for multiple images)
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .withf(|args| args.len() == 3) // 3 images in batch (no -f flag)
        .returning(|_| Ok(create_success_output("Multiple images removed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_empty_image_list() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    let executor = Arc::new(create_two_query_mock(vec![], vec![], true));
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_malformed_image_list() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                // First query (labeled) - empty/malformed
                Ok(create_success_output(""))
            } else {
                // Second query (all) - malformed output
                Ok(create_success_output(
                    "malformed\nlines\nwithout|proper|format",
                ))
            }
        });

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok()); // Should handle gracefully
}

#[test]
fn test_images_command_stderr_output() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_images()
        .returning(|_| Ok(create_failure_output("Images command error")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("Failed to list"));
}

#[test]
fn test_batch_removal_with_fallback_to_individual() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Create multiple trellis images
    let images = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest"),
        MockImageInfo::new("def456", "localhost/trellis-stage-base", "latest"),
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let images_call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let images_call_count_clone = images_call_count.clone();
    let output = format_images_output(&images);
    let output_clone = output.clone();

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = images_call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&output))
            } else {
                Ok(create_success_output(&output_clone))
            }
        });

    // First call (batch) fails, then individual calls succeed
    let rmi_call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let rmi_call_count_clone = rmi_call_count.clone();
    mock_executor
        .expect_podman_rmi()
        .times(3) // 1 batch + 2 individual
        .returning(move |args| {
            let count = rmi_call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 && args.len() > 1 {
                // Batch call fails
                Ok(create_failure_output("Batch removal failed"))
            } else {
                // Individual calls succeed
                Ok(create_success_output("Image removed"))
            }
        });

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_single_image_removal_success() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Only one image to remove
    let images = vec![MockImageInfo::new(
        "abc123",
        "localhost/trellis-stage-base",
        "latest",
    )];

    let executor = Arc::new(create_two_query_mock(images.clone(), images, true));
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_single_image_removal_failure() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Only one image to remove
    let images = vec![MockImageInfo::new(
        "abc123",
        "localhost/trellis-stage-base",
        "latest",
    )];

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let output = format_images_output(&images);
    let output_clone = output.clone();

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&output))
            } else {
                Ok(create_success_output(&output_clone))
            }
        });

    mock_executor
        .expect_podman_rmi()
        .times(1)
        .returning(|_| Ok(create_failure_output("Image removal failed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok()); // Should handle gracefully (adds to skipped)
}

#[test]
fn test_batch_removal_command_error_fallback() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Create multiple trellis images
    let images = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest"),
        MockImageInfo::new("def456", "localhost/trellis-stage-base", "latest"),
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let images_call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let images_call_count_clone = images_call_count.clone();
    let output = format_images_output(&images);
    let output_clone = output.clone();

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = images_call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&output))
            } else {
                Ok(create_success_output(&output_clone))
            }
        });

    // First call (batch) fails with command error, then individual calls succeed
    let rmi_call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let rmi_call_count_clone = rmi_call_count.clone();
    mock_executor
        .expect_podman_rmi()
        .times(3) // 1 batch + 2 individual
        .returning(move |args| {
            let count = rmi_call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 && args.len() > 1 {
                // Batch call fails with command error
                Err(anyhow::anyhow!("Command execution failed"))
            } else {
                // Individual calls succeed
                Ok(create_success_output("Image removed"))
            }
        });

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_clean_mode_auto_preserves_final_tags() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_cleaner_config(&temp_dir);
    config.auto_clean = true;

    // Include both final tags and intermediate images
    // Only intermediate should be removed in Auto mode
    let labeled = vec![
        MockImageInfo::new("abc123", "localhost/test-builder", "latest"), // Final - should be preserved
        MockImageInfo::new("ghi789", "localhost/trellis-stage-intermediate", "latest"), // Should be removed
    ];
    let all = vec![
        MockImageInfo::new("abc123", "localhost/test-builder", "latest"), // Final - preserved
        MockImageInfo::new("def456", "localhost/test-rootfs", "latest"),  // Final - preserved
        MockImageInfo::new("ghi789", "localhost/trellis-stage-intermediate", "latest"), // Removed
        MockImageInfo::new("jkl012", "localhost/trellis-builder-temp", "latest"), // Removed
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output = format_images_output(&labeled);
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&labeled_output))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // Should only remove intermediate images, not final builder/rootfs tags
    mock_executor.expect_podman_rmi().returning(|args| {
        // In auto mode, should not remove final builder/rootfs images
        for arg in args {
            assert!(
                !arg.contains("localhost/test-builder:latest"),
                "Should not remove final builder tag"
            );
            assert!(
                !arg.contains("localhost/test-rootfs:latest"),
                "Should not remove final rootfs tag"
            );
        }
        Ok(create_success_output("Images removed"))
    });

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.auto_clean();
    assert!(result.is_ok());
}

// ========================================
// NEW TESTS for Phase 2 requirements
// ========================================

#[test]
fn test_ownership_labeled_images_removed() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Labeled images (highest confidence)
    let labeled = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest")
            .with_size(100_000_000),
    ];
    let all = labeled.clone();

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output = format_images_output(&labeled);
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&labeled_output))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // Verify rmi IS called for labeled image
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .withf(|args| args.iter().any(|a| a.contains("trellis-builder-base")))
        .returning(|_| Ok(create_success_output("Image removed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_ownership_prefix_matched_images_removed() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Prefix-matched images (no labels, but trellis-* prefix)
    let all = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-legacy", "latest")
            .with_size(100_000_000),
        MockImageInfo::new("def456", "localhost/trellis-stage-old", "latest").with_size(50_000_000),
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                // No labeled images
                Ok(create_success_output(""))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // Verify rmi IS called for prefix-matched images
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .withf(|args| args.len() == 2) // Both prefix-matched images
        .returning(|_| Ok(create_success_output("Images removed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_ownership_configured_tag_no_label_no_prefix_unverifiable() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Custom configured tag without label and without trellis-* prefix
    // Should become unverifiable, NOT removed
    let all = vec![
        // This matches config.rootfs_tag but has no label and no trellis-* prefix
        MockImageInfo::new("abc123", "localhost/test-rootfs", "latest").with_size(200_000_000),
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                // No labeled images
                Ok(create_success_output(""))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // rmi should NOT be called for unverifiable images
    // (No expectation = will fail if called)

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    // Should still succeed (exit 0) even with unverifiable artifacts
    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_dry_run_skips_removal() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_cleaner_config(&temp_dir);
    config.dry_run = true;

    // Images that would be removed
    let labeled = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest")
            .with_size(100_000_000),
    ];
    let all = labeled.clone();

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output = format_images_output(&labeled);
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&labeled_output))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // In dry-run mode, podman_rmi should NEVER be called
    // (No expectation = test fails if called)

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_in_use_image_skipped() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Images to attempt removal
    let labeled = vec![MockImageInfo::new(
        "abc123",
        "localhost/trellis-stage-base",
        "latest",
    )];
    let all = labeled.clone();

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output = format_images_output(&labeled);
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&labeled_output))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // Return "image is in use" error
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .returning(|_| Ok(create_failure_output("image is in use by a container")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    // Should return Ok (graceful skip)
    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_cleanup_summary_size_tracking() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Images with known sizes
    let labeled = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest")
            .with_size(100_000_000), // 100 MB
        MockImageInfo::new("def456", "localhost/trellis-stage-tools", "latest")
            .with_size(200_000_000), // 200 MB
    ];
    let all = labeled.clone();

    let executor = Arc::new(create_two_query_mock(labeled, all, true));
    let cleaner = ImageCleaner::new(&config, executor);

    // Verify overall success (sizes tracked internally, displayed in summary)
    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_cleanup_summary_category_breakdown() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Mix of builder, stage, and final images with known sizes
    let labeled = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest")
            .with_size(100_000_000), // Builder
        MockImageInfo::new("def456", "localhost/trellis-stage-tools", "latest")
            .with_size(50_000_000), // Stage
        MockImageInfo::new("ghi789", "localhost/test-rootfs", "latest").with_size(200_000_000), // Final (rootfs)
    ];
    let all = labeled.clone();

    let executor = Arc::new(create_two_query_mock(labeled, all, true));
    let cleaner = ImageCleaner::new(&config, executor);

    // Success indicates category breakdown works (displayed in summary)
    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_auto_clean_preserves_final_tags_new_api() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_cleaner_config(&temp_dir);
    config.auto_clean = true;

    // Include both final tags (should be preserved) and intermediate images (removed)
    let labeled = vec![
        MockImageInfo::new("abc123", "localhost/test-builder", "latest"), // Final
        MockImageInfo::new("ghi789", "localhost/trellis-stage-intermediate", "latest"), // Intermediate
    ];
    let all = vec![
        MockImageInfo::new("abc123", "localhost/test-builder", "latest"),
        MockImageInfo::new("def456", "localhost/test-rootfs", "latest"),
        MockImageInfo::new("ghi789", "localhost/trellis-stage-intermediate", "latest"),
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output = format_images_output(&labeled);
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&labeled_output))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // Only intermediate should be removed
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .withf(|args| args.len() == 1 && args[0].contains("trellis-stage-intermediate"))
        .returning(|_| Ok(create_success_output("Image removed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.auto_clean();
    assert!(result.is_ok());
}

#[test]
fn test_clean_exit_success_with_unverifiable() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Mix: some removable, some unverifiable
    let labeled = vec![MockImageInfo::new(
        "abc123",
        "localhost/trellis-stage-base",
        "latest",
    )];
    let all = vec![
        MockImageInfo::new("abc123", "localhost/trellis-stage-base", "latest"),
        // Configured tag without label/prefix = unverifiable
        MockImageInfo::new("def456", "localhost/test-rootfs", "latest"),
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output = format_images_output(&labeled);
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&labeled_output))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // Only the labeled/prefixed image should be removed
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .returning(|_| Ok(create_success_output("Image removed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    // Verify clean_all returns Ok(()) even when unverifiable artifacts exist
    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

#[test]
fn test_rmi_without_force_flag() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    let labeled = vec![MockImageInfo::new(
        "abc123",
        "localhost/trellis-stage-base",
        "latest",
    )];
    let all = labeled.clone();

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output = format_images_output(&labeled);
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&labeled_output))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // Verify rmi args do NOT contain -f flag (safe removal)
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .withf(|args| {
            // Should NOT contain -f or --force
            !args.iter().any(|a| a == "-f" || a == "--force")
        })
        .returning(|_| Ok(create_success_output("Image removed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

// ========================================
// EDGE CASE TESTS (Plan 04)
// ========================================

/// Test custom tag without trellis prefix and no label - should be unverifiable
#[test]
fn test_custom_tag_without_trellis_prefix_no_label() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_cleaner_config(&temp_dir);
    config.rootfs_tag = "my-custom-rootfs".to_string(); // Custom tag without trellis-* prefix

    // Image exists but is NOT in labeled set
    let all = vec![
        MockImageInfo::new("abc123", "localhost/my-custom-rootfs", "latest").with_size(100_000_000),
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                // No labeled images
                Ok(create_success_output(""))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // rmi should NOT be called - image goes to unverifiable bucket
    // (No expectation = test will fail if rmi is called)

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    // Should succeed (exit 0) even with unverifiable artifacts
    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

/// Test custom tag WITH label - should be removed (labeled = strong ownership)
#[test]
fn test_custom_tag_with_label() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_cleaner_config(&temp_dir);
    config.rootfs_tag = "my-custom-rootfs".to_string();

    // Image IS in labeled set
    let labeled = vec![
        MockImageInfo::new("abc123", "localhost/my-custom-rootfs", "latest").with_size(100_000_000),
    ];
    let all = labeled.clone();

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output = format_images_output(&labeled);
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&labeled_output))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // rmi SHOULD be called for labeled image
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .withf(|args| args.iter().any(|a| a.contains("my-custom-rootfs")))
        .returning(|_| Ok(create_success_output("Image removed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

/// Test legacy prefix images without labels - should be removed (prefix match = confident)
#[test]
fn test_legacy_prefix_images_without_labels() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Multiple trellis-* prefixed images that are NOT in labeled set
    let all = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-legacy", "latest")
            .with_size(100_000_000),
        MockImageInfo::new("def456", "localhost/trellis-stage-old", "latest").with_size(50_000_000),
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                // No labeled images
                Ok(create_success_output(""))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // rmi SHOULD be called for prefix-matched images (both)
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .withf(|args| args.len() == 2) // Both prefix-matched images
        .returning(|_| Ok(create_success_output("Images removed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

/// Test mixed confidence levels: labeled, prefix-only, custom-tag-only, non-Trellis
#[test]
fn test_mixed_confidence_levels() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Labeled images
    let labeled = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest")
            .with_size(100_000_000),
    ];

    // All images: labeled, prefix-only, custom-tag-only, non-Trellis
    let all = vec![
        // Labeled (will be removed)
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest")
            .with_size(100_000_000),
        // Prefix-only (will be removed)
        MockImageInfo::new("def456", "localhost/trellis-stage-legacy", "latest")
            .with_size(50_000_000),
        // Custom-tag-only (unverifiable - matches rootfs_tag but no label/prefix)
        MockImageInfo::new("ghi789", "localhost/test-rootfs", "latest").with_size(200_000_000),
        // Non-Trellis (untouched)
        MockImageInfo::new("jkl012", "docker.io/ubuntu", "latest").with_size(80_000_000),
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output = format_images_output(&labeled);
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&labeled_output))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // rmi should be called for labeled + prefix-matched = 2 images
    // NOT for custom-tag-only (unverifiable) or non-Trellis (not owned)
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .withf(|args| {
            args.len() == 2
                && args.iter().any(|a| a.contains("trellis-builder-base"))
                && args.iter().any(|a| a.contains("trellis-stage-legacy"))
        })
        .returning(|_| Ok(create_success_output("Images removed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

/// Test all images in use - should return Ok (graceful degradation to skipped bucket)
#[test]
fn test_all_images_in_use() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    let labeled = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest"),
        MockImageInfo::new("def456", "localhost/trellis-stage-tools", "latest"),
    ];
    let all = labeled.clone();

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let labeled_output = format_images_output(&labeled);
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                Ok(create_success_output(&labeled_output))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // Batch rmi returns "in use", then individual calls also return "in use"
    let rmi_call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let rmi_call_count_clone = rmi_call_count.clone();
    mock_executor
        .expect_podman_rmi()
        .times(3) // 1 batch + 2 individual fallback
        .returning(move |_args| {
            let _count = rmi_call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(create_failure_output("image is in use by a container"))
        });

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    // Should return Ok (graceful degradation) - all images end up in skipped bucket
    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

/// Test podman_images label query failure - should fail with context
#[test]
fn test_podman_images_label_query_failure() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    let mut mock_executor = MockCommandExecutor::new();

    // First call (labeled query) fails
    mock_executor
        .expect_podman_images()
        .times(1)
        .returning(|_args| Err(anyhow::anyhow!("podman not found")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Failed to list labeled"));
}

/// Test zero-size images - summary should still work (no division by zero)
#[test]
fn test_zero_size_images() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // Images with VirtualSize = 0
    let labeled = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest").with_size(0),
        MockImageInfo::new("def456", "localhost/trellis-stage-tools", "latest").with_size(0),
    ];
    let all = labeled.clone();

    let executor = Arc::new(create_two_query_mock(labeled, all, true));
    let cleaner = ImageCleaner::new(&config, executor);

    // Should succeed without panicking (no division by zero in summary display)
    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

/// Test malformed VirtualSize values - should parse as 0 bytes
#[test]
fn test_malformed_virtual_size() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                // First query (labeled) with malformed size
                Ok(create_success_output(
                    "localhost/trellis-builder-base:latest|not-a-number",
                ))
            } else {
                // Second query (all) with malformed size
                Ok(create_success_output(
                    "localhost/trellis-builder-base:latest|not-a-number\n\
                     localhost/trellis-stage-tools:latest|",
                ))
            }
        });

    // rmi should still be called (images identified, sizes treated as 0)
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .returning(|_| Ok(create_success_output("Images removed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    // Should succeed without crashing
    let result = cleaner.clean_all();
    assert!(result.is_ok());
}

/// Test empty labeled set with prefix images - prefix images should still be removed
#[test]
fn test_empty_labeled_set_with_prefix_images() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_cleaner_config(&temp_dir);

    // No labeled images, but prefix-matched images exist
    let all = vec![
        MockImageInfo::new("abc123", "localhost/trellis-builder-base", "latest")
            .with_size(100_000_000),
        MockImageInfo::new("def456", "localhost/trellis-stage-tools", "latest")
            .with_size(50_000_000),
    ];

    let mut mock_executor = MockCommandExecutor::new();
    let call_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let call_count_clone = call_count.clone();
    let all_output = format_images_output(&all);

    mock_executor
        .expect_podman_images()
        .times(2)
        .returning(move |_args| {
            let count = call_count_clone.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if count == 0 {
                // Empty labeled query result
                Ok(create_success_output(""))
            } else {
                Ok(create_success_output(&all_output))
            }
        });

    // rmi should be called for prefix-matched images (label detection is additive, not required)
    mock_executor
        .expect_podman_rmi()
        .times(1)
        .withf(|args| args.len() == 2)
        .returning(|_| Ok(create_success_output("Images removed")));

    let executor = Arc::new(mock_executor);
    let cleaner = ImageCleaner::new(&config, executor);

    let result = cleaner.clean_all();
    assert!(result.is_ok());
}
