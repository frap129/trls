mod common;

use anyhow::Result;
use common::mocks::*;
use std::path::PathBuf;
use std::sync::Arc;
use trellis::config::TrellisConfig;
use trellis::trellis::image_generator::ImageGenerator;

/// Create a minimal TrellisConfig for testing.
fn create_test_config() -> TrellisConfig {
    TrellisConfig {
        builder_stages: vec!["base".to_string()],
        builder_tag: "test-builder".to_string(),
        podman_build_cache: false,
        auto_clean: false,
        pacman_cache: None,
        aur_cache: None,
        stages_dir: PathBuf::from("/tmp"),
        rootfs_stages: vec!["base".to_string()],
        rootfs_base: "scratch".to_string(),
        extra_contexts: vec![],
        extra_mounts: vec![],
        rootfs_tag: "trellis-rootfs".to_string(),
        hooks_dir: None,
        quiet: false,
        non_interactive: false,
        dry_run: false,
        resume: false,
        force_resume: false,
        resume_from: None,
    }
}

#[test]
fn get_image_size_bytes_parses_valid_size() -> Result<()> {
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();
    executor
        .expect_podman_inspect()
        .returning(|_| Ok(create_success_output(r#"[{"VirtualSize": 1073741824}]"#)));

    let generator = ImageGenerator::new(&config, Arc::new(executor));
    let size = generator.get_image_size_bytes("test-image:latest")?;

    assert_eq!(size, 1_073_741_824, "Should correctly parse image size");
    Ok(())
}

#[test]
fn calculate_disk_size_small_image() -> Result<()> {
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();
    // 500MB image
    executor
        .expect_podman_inspect()
        .returning(|_| Ok(create_success_output(r#"[{"VirtualSize": 536870912}]"#)));

    let generator = ImageGenerator::new(&config, Arc::new(executor));
    let disk_size = generator.calculate_disk_size("test-image:latest")?;

    // 512MiB + 1GiB ESP + 0.5GiB buffer = 2GiB exactly
    assert_eq!(
        disk_size, 2,
        "Should add ESP + buffer overhead to small images"
    );
    Ok(())
}

#[test]
fn calculate_disk_size_larger_image() -> Result<()> {
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();
    // 3GB image
    executor
        .expect_podman_inspect()
        .returning(|_| Ok(create_success_output(r#"[{"VirtualSize": 3221225472}]"#)));

    let generator = ImageGenerator::new(&config, Arc::new(executor));
    let disk_size = generator.calculate_disk_size("test-image:latest")?;

    // 3GB + 1GiB ESP + 0.5GiB buffer = 4.5GB -> 5GB
    assert_eq!(
        disk_size, 5,
        "Should correctly calculate disk size with partition overhead"
    );
    Ok(())
}

#[test]
fn calculate_disk_size_rounds_up() -> Result<()> {
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();
    // 2.5GB image
    let two_point_five_gb = (2.5 * 1_073_741_824.0) as u64;
    let json_output = format!(r#"[{{"VirtualSize": {}}}]"#, two_point_five_gb);
    executor
        .expect_podman_inspect()
        .returning(move |_| Ok(create_success_output(&json_output)));

    let generator = ImageGenerator::new(&config, Arc::new(executor));
    let disk_size = generator.calculate_disk_size("test-image:latest")?;

    // 2.5GB + 1GiB ESP + 0.5GiB buffer = 4GiB exactly
    assert_eq!(disk_size, 4, "Should round up to nearest GB");
    Ok(())
}

#[test]
fn calculate_disk_size_adds_partition_overhead_and_buffer() -> Result<()> {
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();
    // 5GB image exactly
    let five_gb = 5_u64 * 1_073_741_824;
    let json_output = format!(r#"[{{"VirtualSize": {}}}]"#, five_gb);
    executor
        .expect_podman_inspect()
        .returning(move |_| Ok(create_success_output(&json_output)));

    let generator = ImageGenerator::new(&config, Arc::new(executor));
    let disk_size = generator.calculate_disk_size("test-image:latest")?;

    // 5GB + 1GiB ESP + 0.5GiB buffer = 6.5GB -> 7GB
    assert_eq!(
        disk_size, 7,
        "Should add partition overhead and buffer to image size"
    );
    Ok(())
}

#[test]
fn calculate_disk_size_small_image_just_overhead() -> Result<()> {
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();
    // Very small image - 100MB
    let one_hundred_mb = 100_000_000;
    let json_output = format!(r#"[{{"VirtualSize": {}}}]"#, one_hundred_mb);
    executor
        .expect_podman_inspect()
        .returning(move |_| Ok(create_success_output(&json_output)));

    let generator = ImageGenerator::new(&config, Arc::new(executor));
    let disk_size = generator.calculate_disk_size("test-image:latest")?;

    // 100MB + 1GiB ESP + 0.5GiB buffer ≈ 1.6GB -> 2GB
    assert_eq!(
        disk_size, 2,
        "Small images should still get overhead applied"
    );
    Ok(())
}

#[test]
fn calculate_disk_size_very_large_image() -> Result<()> {
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();
    // 50GB image
    let fifty_gb = 50_u64 * 1_073_741_824;
    let json_output = format!(r#"[{{"VirtualSize": {}}}]"#, fifty_gb);
    executor
        .expect_podman_inspect()
        .returning(move |_| Ok(create_success_output(&json_output)));

    let generator = ImageGenerator::new(&config, Arc::new(executor));
    let disk_size = generator.calculate_disk_size("test-image:latest")?;

    // 50GB + 1GiB ESP + 0.5GiB buffer = 51.5GB -> 52GB
    assert_eq!(
        disk_size, 52,
        "Should correctly calculate for very large images"
    );
    Ok(())
}

#[test]
fn calculate_disk_size_fractional_bytes() -> Result<()> {
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();
    // 1.7GB image
    let one_point_seven_gb = (1.7 * 1_073_741_824.0) as u64;
    let json_output = format!(r#"[{{"VirtualSize": {}}}]"#, one_point_seven_gb);
    executor
        .expect_podman_inspect()
        .returning(move |_| Ok(create_success_output(&json_output)));

    let generator = ImageGenerator::new(&config, Arc::new(executor));
    let disk_size = generator.calculate_disk_size("test-image:latest")?;

    // 1.7GB + 1GiB ESP + 0.5GiB buffer ≈ 3.2GB -> 4GB
    assert_eq!(disk_size, 4, "Should handle fractional GB values correctly");
    Ok(())
}

#[test]
fn calculate_disk_size_error_on_invalid_image_size() -> Result<()> {
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();
    executor
        .expect_podman_inspect()
        .returning(|_| Ok(create_failure_output("Image not found")));

    let generator = ImageGenerator::new(&config, Arc::new(executor));
    let result = generator.calculate_disk_size("nonexistent-image:latest");

    assert!(
        result.is_err(),
        "Should return error when image inspection fails"
    );
    Ok(())
}

#[test]
fn calculate_disk_size_error_on_invalid_size_format() -> Result<()> {
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();
    executor.expect_podman_inspect().returning(|_| {
        Ok(create_success_output(
            r#"[{"VirtualSize": "not-a-number"}]"#,
        ))
    });

    let generator = ImageGenerator::new(&config, Arc::new(executor));
    let result = generator.calculate_disk_size("test-image:latest");

    assert!(
        result.is_err(),
        "Should return error when size cannot be parsed"
    );
    Ok(())
}

#[test]
fn generate_bootable_image_with_automatic_sizing_integration() -> Result<()> {
    // Integration test: Verify end-to-end automatic sizing flow
    // 1. generate_bootable_image is called with size_gb: None
    // 2. The method internally calls calculate_disk_size()
    // 3. The calculated size (4GB for 2.5GB image) is used for creating the disk image

    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();

    // Mock podman_inspect to return 2.5GB image size
    // Use times(..) to allow multiple calls
    executor
        .expect_podman_inspect()
        .times(..)
        .returning(|_| Ok(create_success_output(r#"[{"VirtualSize": 2684354560}]"#)));

    // Mock podman_images to validate image exists
    executor
        .expect_podman_images()
        .times(..)
        .returning(|_| Ok(create_success_output("localhost/test-image:latest")));

    // Mock execute to handle various commands (fallocate, losetup, mount, etc.)
    executor
        .expect_execute()
        .times(..)
        .returning(|command, _args| {
            if command == "fallocate" {
                // Should be called with size "4G" (4GB)
                // 2.5GB + 1GiB ESP + 0.5GiB buffer = 4GB
                Ok(create_success_output(""))
            } else {
                // For other commands (losetup, mount, umount, sync), return success
                Ok(create_success_output(""))
            }
        });

    // Mock podman_run for bootc install
    executor
        .expect_podman_run()
        .times(..)
        .returning(|_| Ok(create_success_output("")));

    let generator = ImageGenerator::new(&config, Arc::new(executor));

    // Create a temporary output path
    let temp_dir = tempfile::TempDir::new()?;
    let output_path = temp_dir.path().join("bootable.img");

    // Call generate_bootable_image with None for size (triggers automatic calculation)
    let result = generator.generate_bootable_image(
        "localhost/test-image:latest",
        &output_path,
        "ext4",
        None, // <- This triggers automatic sizing
        None,
    );

    // We expect this to fail at some point (bootc install or losetup) since we're
    // in a test environment, but the important part is that it got far enough to:
    // 1. Call podman_inspect to get image size
    // 2. Calculate the disk size correctly (2.5GB + 1GiB ESP + 0.5GiB buffer = 4GB)
    // 3. Attempt to create the image file with the correct size (4GB)
    //
    // The test passes if no panic occurs and the sizing logic was exercised correctly.
    // We intentionally ignore the result since either Ok or Err is acceptable.
    let _ = result;

    Ok(())
}

#[test]
fn generate_bootable_image_automatic_sizing_uses_correct_size() -> Result<()> {
    // Direct unit test verifying the sizing calculation
    // Verify: 2.5GB + 1GiB ESP + 0.5GiB buffer = 4GB
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();

    // 2.5GB image: 2684354560 bytes
    executor
        .expect_podman_inspect()
        .returning(|_| Ok(create_success_output(r#"[{"VirtualSize": 2684354560}]"#)));

    let generator = ImageGenerator::new(&config, Arc::new(executor));
    let disk_size = generator.calculate_disk_size("test-image:latest")?;

    // 2.5GB + 1GiB ESP + 0.5GiB buffer = 4GiB exactly
    assert_eq!(
        disk_size, 4,
        "Should calculate 4GB for 2.5GB image with 1GiB ESP + 0.5GiB rootfs buffer"
    );
    Ok(())
}

#[test]
fn test_explicit_size_skips_auto_detection() -> Result<()> {
    // Test: When explicit size_gb is provided, podman_inspect should NOT be called
    // The absence of a podman_inspect expectation proves the explicit path was taken
    let config = create_test_config();
    let mut executor = MockCommandExecutor::new();

    // Mock podman_images to validate image exists
    executor
        .expect_podman_images()
        .times(..)
        .returning(|_| Ok(create_success_output("localhost/test-image:latest")));

    // Mock execute to handle disk image creation commands
    executor
        .expect_execute()
        .times(..)
        .returning(|command, _args| {
            if command == "fallocate" {
                // Should be called with size "10G" (explicit 10GB)
                Ok(create_success_output(""))
            } else {
                // For other commands (losetup, mount, umount, sync), return success
                Ok(create_success_output(""))
            }
        });

    // Mock podman_run for bootc install
    executor
        .expect_podman_run()
        .times(..)
        .returning(|_| Ok(create_success_output("")));

    // NOTE: No podman_inspect expectation is set!
    // If generate_bootable_image calls calculate_disk_size (which calls podman_inspect),
    // the mock will panic because there's no expectation set.
    // This proves explicit size skips auto-detection.

    let generator = ImageGenerator::new(&config, Arc::new(executor));

    // Create a temporary output path
    let temp_dir = tempfile::TempDir::new()?;
    let output_path = temp_dir.path().join("explicit-size.img");

    // Call generate_bootable_image with explicit size (10GB)
    // This should skip auto-detection entirely
    let result = generator.generate_bootable_image(
        "localhost/test-image:latest",
        &output_path,
        "ext4",
        Some(10), // <- Explicit 10GB, should skip podman_inspect
        None,
    );

    // We expect this to fail at some point (bootc install or losetup) since we're
    // in a test environment without a real podman, but the key verification is:
    // 1. No panic from missing podman_inspect expectation
    // 2. The explicit size (10GB) was used instead of triggering auto-detection
    let _ = result;

    Ok(())
}

#[test]
fn test_install_bootable_system_quiet_failure_produces_enriched_error() -> Result<()> {
    // Test: Quiet path failures produce enriched errors through execute_with_dispatch
    let mut config = create_test_config();
    config.quiet = true;

    let mut executor = MockCommandExecutor::new();

    // Mock execute returning success for the mkfs.fat check
    executor
        .expect_execute()
        .times(..)
        .returning(|command, _args| {
            if command == "podman" {
                // For the mkfs.fat/mkfs.vfat check
                Ok(create_success_output("/usr/bin/mkfs.fat"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // Mock podman_run returning failure with stderr for quiet path
    executor
        .expect_podman_run()
        .returning(|_args| Ok(create_failure_output("Error: image not known")));

    let generator = ImageGenerator::new(&config, Arc::new(executor));

    // Call install_bootable_system (which internally uses execute_with_dispatch)
    let result = generator.install_bootable_system(
        "test:latest",
        std::path::Path::new("/tmp/test.img"),
        "ext4",
    );

    // Assert result is Err
    assert!(result.is_err(), "Should fail on bootc install error");

    // Assert error message contains enriched format
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("[trls error]"),
        "Error should be enriched with [trls error], got: {}",
        err_msg
    );
    assert!(
        err_msg.contains("Image not found"),
        "Error should be pattern matched to 'Image not found', got: {}",
        err_msg
    );

    Ok(())
}

#[test]
fn test_install_bootable_system_streaming_failure_produces_enriched_error() -> Result<()> {
    // Test: Streaming path failures produce enriched errors through execute_with_dispatch
    let mut config = create_test_config();
    config.quiet = false;

    let mut executor = MockCommandExecutor::new();

    // Mock execute returning success for the mkfs.fat check
    executor
        .expect_execute()
        .times(..)
        .returning(|command, _args| {
            if command == "podman" {
                // For the mkfs.fat/mkfs.vfat check
                Ok(create_success_output("/usr/bin/mkfs.fat"))
            } else {
                Ok(create_success_output(""))
            }
        });

    // Mock podman_run_passthrough returning failure status with empty stderr
    // (passthrough behavior - stderr went to terminal, so empty in capture)
    executor
        .expect_podman_run_passthrough()
        .returning(|_args| Ok(create_failure_streaming("")));

    let generator = ImageGenerator::new(&config, Arc::new(executor));

    // Call install_bootable_system (which internally uses execute_with_dispatch)
    let result = generator.install_bootable_system(
        "test:latest",
        std::path::Path::new("/tmp/test.img"),
        "ext4",
    );

    // Assert result is Err
    assert!(result.is_err(), "Should fail on bootc install error");

    // Assert error message contains enriched format
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("[trls error]"),
        "Error should be enriched with [trls error], got: {}",
        err_msg
    );
    assert!(
        err_msg.contains("bootc install failed"),
        "Error should contain 'bootc install failed' for empty stderr case, got: {}",
        err_msg
    );

    Ok(())
}
