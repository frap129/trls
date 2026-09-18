//! Comprehensive tests for ContainerBuilder functionality.
//!
//! Tests cover build command generation, multi-stage builds, and container operations.

mod common;

use common::{create_test_config, mocks::*, TestVariation};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;
use trellis::trellis::{
    builder::{BuildType, ContainerBuilder},
    discovery::ContainerfileDiscovery,
};

#[test]
fn test_container_builder_creation() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::all_success());

    let _builder = ContainerBuilder::new(&config, executor);
    // Test passes if no panic occurs during creation
}

#[test]
fn test_determine_base_image_first_stage_rootfs() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let base_image = builder.determine_base_image(BuildType::Rootfs, "");
    assert_eq!(base_image, "scratch");
}

#[test]
fn test_determine_base_image_first_stage_builder() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let base_image = builder.determine_base_image(BuildType::Builder, "");
    assert_eq!(base_image, "scratch");
}

#[test]
fn test_determine_base_image_subsequent_stage() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let base_image = builder.determine_base_image(BuildType::Rootfs, "trellis-stage-base");
    assert_eq!(base_image, "localhost/trellis-stage-base");
}

#[test]
fn test_determine_base_image_custom_rootfs_base() {
    let temp_dir = TempDir::new().unwrap();
    let mut config = create_test_config(temp_dir.path());
    config.rootfs_base = "fedora:39".to_string();

    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let base_image = builder.determine_base_image(BuildType::Rootfs, "");
    assert_eq!(base_image, "fedora:39");
}

fn test_build_single_stage_container_impl(variation: TestVariation) {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut config = create_test_config(temp_dir.path());
    variation.apply_to_config(&mut config);

    let executor = if variation.quiet {
        let mut mock_executor = MockCommandExecutor::new();
        mock_executor
            .expect_podman_build()
            .returning(|_| Ok(create_success_output("Build completed")));
        Arc::new(mock_executor)
    } else {
        Arc::new(MockScenarios::all_success())
    };

    let builder = ContainerBuilder::new(&config, executor);
    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_ok());
}

#[test]
fn test_build_single_stage_container_standard() {
    test_build_single_stage_container_impl(TestVariation::standard());
}

#[test]
fn test_build_single_stage_container_quiet() {
    test_build_single_stage_container_impl(TestVariation::quiet());
}

fn test_build_single_stage_container_failure_impl(variation: TestVariation) {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut config = create_test_config(temp_dir.path());
    variation.apply_to_config(&mut config);

    let executor = if variation.quiet {
        let mut mock_executor = MockCommandExecutor::new();
        mock_executor
            .expect_podman_build()
            .returning(|_| Ok(create_failure_output("Build failed")));
        Arc::new(mock_executor)
    } else {
        Arc::new(MockScenarios::build_failures())
    };

    let builder = ContainerBuilder::new(&config, executor);
    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("[trls error]"));
}

#[test]
fn test_build_single_stage_container_failure_standard() {
    test_build_single_stage_container_failure_impl(TestVariation::standard());
}

#[test]
fn test_build_single_stage_container_failure_quiet() {
    test_build_single_stage_container_failure_impl(TestVariation::quiet());
}

fn test_build_multistage_container_impl(variation: TestVariation) {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "final"]);

    let mut config = create_test_config(temp_dir.path());
    variation.apply_to_config(&mut config);

    let executor = if variation.quiet {
        let mut mock_executor = MockCommandExecutor::new();
        mock_executor
            .expect_podman_build()
            .times(2) // Two stages
            .returning(|_| Ok(create_success_output("Build completed")));
        Arc::new(mock_executor)
    } else {
        Arc::new(MockScenarios::all_success())
    };

    let builder = ContainerBuilder::new(&config, executor);
    let stages = vec!["base".to_string(), "final".to_string()];
    let result = builder.build_multistage_container(
        "stage",
        "test-rootfs",
        &stages,
        BuildType::Rootfs,
        None,
    );
    assert!(result.is_ok());
}

#[test]
fn test_build_multistage_container_success_standard() {
    test_build_multistage_container_impl(TestVariation::standard());
}

#[test]
fn test_build_multistage_container_success_quiet() {
    test_build_multistage_container_impl(TestVariation::quiet());
}

#[test]
fn test_build_with_missing_containerfile() {
    let temp_dir = TempDir::new().unwrap();
    // Don't create any containerfiles

    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["missing".to_string()];
    let result = builder.build_multistage_container(
        "stage",
        "test-rootfs",
        &stages,
        BuildType::Rootfs,
        None,
    );
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Missing required containerfiles"));
}

#[test]
fn test_build_with_empty_stages() {
    let temp_dir = TempDir::new().unwrap();
    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec![];
    let result = builder.build_multistage_container(
        "stage",
        "test-rootfs",
        &stages,
        BuildType::Rootfs,
        None,
    );
    assert!(result.is_ok()); // Empty stages should be allowed at builder level
}

#[test]
fn test_build_with_command_failure() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::build_failures());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_err());
}

#[test]
fn test_build_with_multistage_syntax() {
    let temp_dir = TempDir::new().unwrap();
    // Create nested structure for multistage syntax
    common::setup_nested_containerfiles(&temp_dir, &[("gpu", "base"), ("gpu", "cuda")]);

    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["gpu:base".to_string(), "gpu:cuda".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    // Multistage discovery is now fixed - both stages use the same Containerfile.gpu
    assert!(result.is_ok());
}

#[test]
fn test_build_with_cache_disabled() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut config = create_test_config(temp_dir.path());
    config.podman_build_cache = false;

    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_ok());
}

#[test]
fn test_build_with_cache_enabled() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut config = create_test_config(temp_dir.path());
    config.podman_build_cache = true;

    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_ok());
}

#[test]
fn test_build_with_extra_contexts() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut config = create_test_config(temp_dir.path());
    config.extra_contexts = vec!["context1=/tmp".to_string(), "context2=/opt".to_string()];

    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_ok());
}

#[test]
fn test_build_with_extra_mounts() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut config = create_test_config(temp_dir.path());
    config.extra_mounts = vec![
        "mount1=/var/cache".to_string().into(),
        "mount2=/var/log".to_string().into(),
    ];

    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_ok());
}

#[test]
fn test_build_with_pacman_cache() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut config = create_test_config(temp_dir.path());
    config.pacman_cache = Some(temp_dir.path().join("pacman"));

    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_ok());
}

#[test]
fn test_build_with_aur_cache() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut config = create_test_config(temp_dir.path());
    config.aur_cache = Some(temp_dir.path().join("aur"));

    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_ok());
}

#[test]
fn test_build_with_both_caches() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut config = create_test_config(temp_dir.path());
    config.pacman_cache = Some(temp_dir.path().join("pacman"));
    config.aur_cache = Some(temp_dir.path().join("aur"));

    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_ok());
}

#[test]
fn test_stage_name_parsing_simple() {
    let (group, stage) = ContainerfileDiscovery::parse_stage_name("base");
    assert_eq!(group, "base");
    assert_eq!(stage, "base");
}

#[test]
fn test_stage_name_parsing_multistage() {
    let (group, stage) = ContainerfileDiscovery::parse_stage_name("gpu:cuda");
    assert_eq!(group, "gpu");
    assert_eq!(stage, "cuda");
}

#[test]
fn test_stage_name_parsing_complex() {
    let (group, stage) = ContainerfileDiscovery::parse_stage_name("features:gpu:latest");
    assert_eq!(group, "features");
    assert_eq!(stage, "gpu:latest");
}

#[test]
fn test_build_stage_tagging_single_stage() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "final-tag",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_ok());
}

#[test]
fn test_build_stage_tagging_multi_stage() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools", "final"]);

    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string(), "tools".to_string(), "final".to_string()];
    let result =
        builder.build_multistage_container("stage", "final-tag", &stages, BuildType::Rootfs, None);
    assert!(result.is_ok());
}

#[test]
fn test_build_stage_tagging_multistage_syntax() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_nested_containerfiles(&temp_dir, &[("gpu", "base"), ("gpu", "cuda")]);

    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["gpu:base".to_string(), "gpu:cuda".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "final-tag",
        &stages,
        BuildType::Builder,
        None,
    );
    // Multistage discovery is now fixed - both stages use the same Containerfile.gpu
    assert!(result.is_ok());
}

#[test]
fn test_build_error_propagation() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let config = create_test_config(temp_dir.path());

    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_build_streaming()
        .returning(|_| Ok(common::mocks::create_failure_streaming("Build failed")));

    let executor = Arc::new(mock_executor);
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "builder",
        "test-builder",
        &stages,
        BuildType::Builder,
        None,
    );
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("[trls error]"));
}

#[test]
fn test_containerfile_validation_before_build() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "tools"]);
    // Missing "final" containerfile

    let config = create_test_config(temp_dir.path());
    let executor = Arc::new(MockScenarios::all_success());
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string(), "tools".to_string(), "final".to_string()];
    let result = builder.build_multistage_container(
        "stage",
        "test-rootfs",
        &stages,
        BuildType::Rootfs,
        None,
    );
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Missing required containerfiles"));
}

#[test]
fn test_ambiguous_requested_stages_fail_before_any_build_execution() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);
    common::setup_nested_containerfiles(&temp_dir, &[("base", "base")]);

    let config = create_test_config(temp_dir.path());

    let mut mock_executor = MockCommandExecutor::new();
    mock_executor.expect_podman_build().times(0);
    mock_executor.expect_podman_build_streaming().times(0);

    let builder = ContainerBuilder::new(&config, Arc::new(mock_executor));
    let stages = vec!["base".to_string()];

    let result = builder.build_multistage_container(
        "stage",
        "test-rootfs",
        &stages,
        BuildType::Rootfs,
        None,
    );

    assert!(result.is_err());

    let error = result.unwrap_err().to_string();
    let flat_path = temp_dir.path().join("Containerfile.base");
    let nested_path = temp_dir.path().join("base").join("Containerfile.base");

    assert!(
        error.contains("Ambiguous stage definition for 'base'"),
        "expected ambiguous stage error, got: {error}"
    );
    assert!(
        error.contains(&flat_path.display().to_string()),
        "expected flat duplicate path in error, got: {error}"
    );
    assert!(
        error.contains(&nested_path.display().to_string()),
        "expected nested duplicate path in error, got: {error}"
    );
}

// ============================================================================
// Resume Base Image Override Tests
// These tests verify that base_image_override is correctly applied to first stage
// ============================================================================

/// RESUME-01: Test that base_image_override is used as BASE_IMAGE for the first resumed stage.
/// This verifies the core resume contract: when resuming from a checkpoint, the first
/// stage in the remaining build uses the checkpoint image as its base.
#[test]
fn test_base_image_override_used_for_first_stage() {
    use mockall::predicate;

    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["tools", "final"]);

    let config = create_test_config(temp_dir.path());

    // Create mock that captures the build arguments to verify BASE_IMAGE
    let mut mock_executor = MockCommandExecutor::new();

    // Expect exactly 2 builds (tools and final stages)
    // First build (tools) should have BASE_IMAGE=localhost/checkpoint-image
    mock_executor
        .expect_podman_build_streaming()
        .times(1)
        .with(predicate::function(|args: &[String]| {
            // Verify the first stage uses the checkpoint image as BASE_IMAGE
            let base_image_arg = args
                .windows(2)
                .find(|w| w[0] == "--build-arg" && w[1].starts_with("BASE_IMAGE="));
            match base_image_arg {
                Some(window) => window[1] == "BASE_IMAGE=localhost/checkpoint-image",
                None => false,
            }
        }))
        .returning(|_| Ok(common::mocks::create_success_streaming()));

    // Second build (final) should use the previous stage tag
    mock_executor
        .expect_podman_build_streaming()
        .times(1)
        .returning(|_| Ok(common::mocks::create_success_streaming()));

    let executor = Arc::new(mock_executor);
    let builder = ContainerBuilder::new(&config, executor);

    // Resume build with only remaining stages and checkpoint image override
    let stages = vec!["tools".to_string(), "final".to_string()];
    let result = builder.build_multistage_container(
        "stage",
        "test-rootfs",
        &stages,
        BuildType::Rootfs,
        Some("checkpoint-image"), // This is the checkpoint image tag from resume
    );

    assert!(
        result.is_ok(),
        "Build with base_image_override should succeed"
    );
}

/// Verify that without base_image_override, the first stage uses rootfs_base.
#[test]
fn test_no_override_uses_rootfs_base() {
    use mockall::predicate;

    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);

    let mut config = create_test_config(temp_dir.path());
    config.rootfs_base = "quay.io/fedora/fedora-bootc:42".to_string();

    let mut mock_executor = MockCommandExecutor::new();

    // Verify first stage uses rootfs_base when no override provided
    mock_executor
        .expect_podman_build_streaming()
        .times(1)
        .with(predicate::function(|args: &[String]| {
            let base_image_arg = args
                .windows(2)
                .find(|w| w[0] == "--build-arg" && w[1].starts_with("BASE_IMAGE="));
            match base_image_arg {
                Some(window) => window[1] == "BASE_IMAGE=quay.io/fedora/fedora-bootc:42",
                None => false,
            }
        }))
        .returning(|_| Ok(common::mocks::create_success_streaming()));

    let executor = Arc::new(mock_executor);
    let builder = ContainerBuilder::new(&config, executor);

    let stages = vec!["base".to_string()];
    let result = builder.build_multistage_container(
        "stage",
        "test-rootfs",
        &stages,
        BuildType::Rootfs,
        None, // No override - should use rootfs_base
    );

    assert!(
        result.is_ok(),
        "Build without override should use rootfs_base"
    );
}

// ============================================================================
// Label Injection Tests
// These tests verify that io.trellis.managed label is properly injected
// ===========================================================================

/// Test that PodmanCommandBuilder::new_build_command() includes the managed label.
#[test]
fn test_new_build_command_includes_managed_label() {
    use trellis::trellis::builder::PodmanCommandBuilder;

    let args = PodmanCommandBuilder::new_build_command().build_args();

    // The args should contain --label io.trellis.managed=true
    let label_idx = args.iter().position(|a| a == "--label");
    assert!(
        label_idx.is_some(),
        "new_build_command should include --label flag, got: {:?}",
        args
    );

    let label_value_idx = label_idx.unwrap() + 1;
    assert!(
        args.get(label_value_idx)
            .map(|v| v.contains("io.trellis.managed"))
            .unwrap_or(false),
        "new_build_command should include io.trellis.managed label, got: {:?}",
        args
    );
}

/// Test that PodmanCommandBuilder::label() method produces correct output.
#[test]
fn test_label_method_produces_correct_output() {
    use trellis::trellis::builder::PodmanCommandBuilder;

    let args = PodmanCommandBuilder::new()
        .label("my.custom.key", "custom-value")
        .build_args();

    assert!(
        args.contains(&"--label".to_string()),
        "label() should add --label flag, got: {:?}",
        args
    );
    assert!(
        args.contains(&"my.custom.key=custom-value".to_string()),
        "label() should format as key=value, got: {:?}",
        args
    );
}

/// Test that a full build command includes the managed label alongside other standard flags.
#[test]
fn test_full_build_command_has_label_with_other_flags() {
    use trellis::trellis::builder::PodmanCommandBuilder;

    let args = PodmanCommandBuilder::new_build_command()
        .containerfile("/path/to/Containerfile")
        .tag("test-image")
        .build_args();

    // Verify label is present alongside other flags
    assert!(args.contains(&"--label".to_string()), "Should have --label");
    assert!(args.contains(&"--net".to_string()), "Should have --net");
    assert!(
        args.contains(&"--squash".to_string()),
        "Should have --squash"
    );

    // Verify the label value is correct
    let has_managed_label = args.iter().any(|a| a.contains("io.trellis.managed=true"));
    assert!(
        has_managed_label,
        "Should have io.trellis.managed=true label value, got: {:?}",
        args
    );
}

#[test]
fn test_stage_failure_footer_suggests_resume_from_previous_stage() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "final"]);
    let config = create_test_config(temp_dir.path());

    let calls = Arc::new(Mutex::new(0));
    let calls_stream = Arc::clone(&calls);
    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_build_streaming()
        .times(2)
        .returning(move |_| {
            let mut count = calls_stream.lock().unwrap();
            *count += 1;
            if *count == 1 {
                Ok(create_success_streaming())
            } else {
                Ok(create_failure_streaming("no space left on device"))
            }
        });

    let builder = ContainerBuilder::new(&config, Arc::new(mock_executor));
    let stages = vec!["base".to_string(), "final".to_string()];
    let error = builder
        .build_multistage_container("stage", "test-rootfs", &stages, BuildType::Rootfs, None)
        .unwrap_err()
        .to_string();

    assert!(
        error.ends_with(
            "Build failed during stage final. Once the issue is resolved, resume build with 'trls build --resume-from base'."
        ),
        "footer must be appended after the original error: {error}"
    );
    assert!(
        error.contains("no space left on device"),
        "original error text must be preserved: {error}"
    );
}

#[test]
fn test_stage_failure_footer_first_stage_suggests_rerun() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "final"]);
    let config = create_test_config(temp_dir.path());

    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_build_streaming()
        .times(1)
        .returning(|_| Ok(create_failure_streaming("no space left on device")));

    let builder = ContainerBuilder::new(&config, Arc::new(mock_executor));
    let stages = vec!["base".to_string(), "final".to_string()];
    let error = builder
        .build_multistage_container("stage", "test-rootfs", &stages, BuildType::Rootfs, None)
        .unwrap_err()
        .to_string();

    assert!(
        error.ends_with(
            "Build failed during stage base. Once the issue is resolved, re-run 'trls build'."
        ),
        "{error}"
    );
}

#[test]
fn test_stage_failure_footer_first_stage_of_resumed_build_suggests_resume() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "final"]);
    let mut config = create_test_config(temp_dir.path());
    config.resume = true;

    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_build_streaming()
        .times(1)
        .returning(|_| Ok(create_failure_streaming("no space left on device")));

    let builder = ContainerBuilder::new(&config, Arc::new(mock_executor));
    let stages = vec!["base".to_string(), "final".to_string()];
    let error = builder
        .build_multistage_container("stage", "test-rootfs", &stages, BuildType::Rootfs, None)
        .unwrap_err()
        .to_string();

    assert!(
        error.ends_with(
            "Build failed during stage base. Once the issue is resolved, resume build with 'trls build --resume'."
        ),
        "{error}"
    );
}

#[test]
fn test_stage_failure_footer_uses_update_verb_for_update_command() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base", "final"]);
    let mut config = create_test_config(temp_dir.path());
    config.update_command = true;

    let calls = Arc::new(Mutex::new(0));
    let calls_stream = Arc::clone(&calls);
    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_build_streaming()
        .times(2)
        .returning(move |_| {
            let mut count = calls_stream.lock().unwrap();
            *count += 1;
            if *count == 1 {
                Ok(create_success_streaming())
            } else {
                Ok(create_failure_streaming("no space left on device"))
            }
        });

    let builder = ContainerBuilder::new(&config, Arc::new(mock_executor));
    let stages = vec!["base".to_string(), "final".to_string()];
    let error = builder
        .build_multistage_container("stage", "test-rootfs", &stages, BuildType::Rootfs, None)
        .unwrap_err()
        .to_string();

    assert!(
        error.ends_with(
            "Build failed during stage final. Once the issue is resolved, resume build with 'trls update --resume-from base'."
        ),
        "{error}"
    );
}

#[test]
fn test_stage_failure_footer_builder_type_suggests_build_builder_rerun() {
    let temp_dir = TempDir::new().unwrap();
    common::setup_test_containerfiles(&temp_dir, &["base"]);
    let config = create_test_config(temp_dir.path());

    let mut mock_executor = MockCommandExecutor::new();
    mock_executor
        .expect_podman_build_streaming()
        .times(1)
        .returning(|_| Ok(create_failure_streaming("no space left on device")));

    let builder = ContainerBuilder::new(&config, Arc::new(mock_executor));
    let stages = vec!["base".to_string()];
    let error = builder
        .build_multistage_container("builder", "test-builder", &stages, BuildType::Builder, None)
        .unwrap_err()
        .to_string();

    assert!(
        error.ends_with(
            "Builder build failed during stage base. Once the issue is resolved, re-run 'trls build-builder'."
        ),
        "{error}"
    );
    assert!(error.contains("no space left on device"), "{error}");
}
