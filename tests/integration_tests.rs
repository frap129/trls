use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::TempDir;

#[test]
fn test_cli_help() {
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    cmd.arg("--help");
    cmd.assert().success().stdout(predicate::str::contains(
        "A container build system for multi-stage builds",
    ));
}

// ============================================================================
// OPS-02 Integration Tests: Non-Interactive Mode CLI
// These tests verify that --non-interactive flag is accepted and visible in help
// ============================================================================

/// Test that --non-interactive flag is accepted by the CLI.
#[test]
fn test_non_interactive_flag_accepted() {
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--non-interactive")
        .arg("--skip-root-check")
        .arg("--help");
    cmd.assert().success();
}

/// Test that --non-interactive appears in help text.
#[test]
fn test_non_interactive_in_help() {
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--help");
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("--non-interactive"));
}

/// Test that --non-interactive flag works with build command.
#[test]
fn test_non_interactive_with_build_command() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--non-interactive")
        .arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base")
        .arg("build");

    // Should fail because containerfiles are missing, but not hang on stdin
    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("Missing required containerfiles"));
}

/// Test that non-interactive non-root execution warns and skips the root prompt.
#[test]
fn test_non_interactive_non_root_build_builder_skips_prompt_and_warns() {
    let temp_dir = TempDir::new().unwrap();
    let missing_config_path = temp_dir.path().join("missing-config.toml");
    let mut cmd = Command::cargo_bin("trls").unwrap();

    let output = cmd
        .arg("--non-interactive")
        .arg("--config-path")
        .arg(&missing_config_path)
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--builder-stages")
        .arg("base")
        .arg("build-builder")
        .output()
        .unwrap();

    assert!(!output.status.success());

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Running as non-root (non-interactive mode, continuing)"),
        "expected non-interactive non-root warning, got stderr: {stderr}"
    );
    assert!(
        !stderr.contains("Do you want to continue? [y/N]"),
        "expected root prompt to be suppressed, got stderr: {stderr}"
    );
    assert!(
        stderr.contains("Missing required containerfiles"),
        "expected command to continue past root check and fail on missing containerfiles, got stderr: {stderr}"
    );
}

/// Test that --non-interactive flag works with run command.
#[test]
fn test_non_interactive_with_run_command() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--non-interactive")
        .arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("run")
        .arg("--")
        .arg("echo")
        .arg("hello");

    // This will likely fail since the container doesn't exist, but it tests
    // that the flag is accepted and the command executes without hanging
    let output = cmd.output().unwrap();
    assert!(output.status.code().is_some());
}

/// Test that --non-interactive flag works with clean command.
#[test]
fn test_non_interactive_with_clean_command() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--non-interactive")
        .arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("clean");

    let output = cmd.output().unwrap();
    // The clean command should execute without hanging
    assert!(output.status.code().is_some());
}

/// Test that --non-interactive flag works with update command.
#[test]
fn test_non_interactive_with_update_command() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--non-interactive")
        .arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("update");

    // Should fail because stages/containerfiles are missing, but not hang on stdin
    cmd.assert().failure().stderr(
        predicate::str::contains("Missing required containerfiles")
            .or(predicate::str::contains("No rootfs stages defined")),
    );
}

#[test]
fn test_cli_version() {
    // The CLI doesn't support --version, so test -V instead, but clap doesn't add this by default
    // Let's just test help which should show the version in the usage
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    cmd.arg("--help");
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("A container build system"));
}

#[test]
fn test_build_builder_no_stages() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    // Don't override builder-stages, so it should use empty default when no config
    cmd.arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("build-builder");

    // The error will depend on whether system config exists
    // If system config has stages, it will try to find containerfiles
    // If no system config, it should say "No builder stages defined"
    cmd.assert().failure().stderr(
        predicate::str::contains("Missing required containerfiles")
            .or(predicate::str::contains("No builder stages defined")),
    );
}

#[test]
fn test_build_no_stages() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    // Don't override rootfs-stages, so it should use empty default when no config
    cmd.arg("--stages-dir").arg(temp_dir.path()).arg("build");

    // The error will depend on whether system config exists
    cmd.assert().failure().stderr(
        predicate::str::contains("Missing required containerfiles")
            .or(predicate::str::contains("No rootfs stages defined")),
    );
}

#[test]
fn test_build_builder_with_missing_containerfile() {
    let temp_dir = TempDir::new().unwrap();

    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    cmd.arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--builder-stages")
        .arg("base")
        .arg("build-builder");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("Missing required containerfiles"));
}

#[test]
fn test_build_with_missing_containerfile() {
    let temp_dir = TempDir::new().unwrap();

    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    cmd.arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base")
        .arg("build");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("Missing required containerfiles"));
}

#[test]
fn test_clean_command() {
    // Test that clean command runs and provides appropriate output
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path());
    cmd.arg("clean");

    let output = cmd.output().unwrap();
    let stdout_str = String::from_utf8_lossy(&output.stdout);
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // Check that the command provides informative output about trls-specific cleaning
    // It should either say "Cleaning trls-generated images..." or have an error about podman
    assert!(
        stdout_str.contains("Cleaning trls-generated images") || 
        stderr_str.contains("Failed to list podman images") ||
        stderr_str.contains("Failed to execute podman") ||
        stdout_str.contains("No trls-generated images found to clean"),
        "Expected clean command to show trls-specific cleaning behavior, got stdout: '{stdout_str}', stderr: '{stderr_str}'"
    );
}

#[test]
fn test_clean_command_with_custom_tags() {
    // Test that clean command works with custom tags
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path());
    cmd.arg("--builder-tag")
        .arg("custom-builder")
        .arg("--rootfs-tag")
        .arg("custom-rootfs")
        .arg("clean");

    let output = cmd.output().unwrap();
    let stdout_str = String::from_utf8_lossy(&output.stdout);
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // Should still show trls-specific cleaning behavior regardless of custom tags
    assert!(
        stdout_str.contains("Cleaning trls-generated images")
            || stderr_str.contains("Failed to list podman images")
            || stderr_str.contains("Failed to execute podman")
            || stdout_str.contains("No trls-generated images found to clean"),
        "Expected clean command to work with custom tags, got stdout: '{stdout_str}', stderr: '{stderr_str}'"
    );
}

#[test]
fn test_config_override_builder_tag() {
    let temp_dir = TempDir::new().unwrap();

    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    cmd.arg("--builder-tag")
        .arg("custom-builder")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--builder-stages")
        .arg("base")
        .arg("build-builder");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("Missing required containerfiles"));
}

#[test]
fn test_config_override_rootfs_tag() {
    let temp_dir = TempDir::new().unwrap();

    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    cmd.arg("--rootfs-tag")
        .arg("custom-rootfs")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base")
        .arg("build");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("Missing required containerfiles"));
}

#[test]
fn test_run_command_with_args() {
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    cmd.arg("run").arg("--").arg("echo").arg("hello");

    // This might succeed if the system has the container, so we just check it runs
    let output = cmd.output().unwrap();
    // Just verify the command executed, regardless of success/failure
    assert!(output.status.code().is_some());
}

#[test]
fn test_update_command() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    cmd.arg("--stages-dir").arg(temp_dir.path()).arg("update");

    // This will likely fail since we don't have stages defined, but it tests the command
    cmd.assert().failure().stderr(
        predicate::str::contains("Missing required containerfiles")
            .or(predicate::str::contains("No rootfs stages defined")),
    );
}

#[test]
fn test_multiple_stages() {
    let temp_dir = TempDir::new().unwrap();

    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    cmd.arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base,tools,final")
        .arg("build");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("Missing required containerfiles"));
}

#[test]
fn test_extra_contexts() {
    let temp_dir = TempDir::new().unwrap();

    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    cmd.arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--extra-contexts")
        .arg("mycontext=/path/to/context")
        .arg("--rootfs-stages")
        .arg("base")
        .arg("build");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("Missing required containerfiles"));
}

#[test]
fn test_extra_mounts() {
    let temp_dir = TempDir::new().unwrap();

    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check");
    cmd.arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--extra-mounts")
        .arg("/tmp,/var/tmp")
        .arg("--rootfs-stages")
        .arg("base")
        .arg("build");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("Missing required containerfiles"));
}

// ============================================================================
// CLEAN-01/CLEAN-02 Integration Tests: --dry-run flag and non-interactive clean
// ============================================================================

/// Test that --dry-run flag is accepted by the clean subcommand.
#[test]
fn test_clean_dry_run_flag_accepted() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("clean")
        .arg("--dry-run");

    // The command should execute without clap rejecting the flag.
    // It may fail due to missing podman, but the key assertion is
    // that --dry-run is accepted as a valid flag on the Clean subcommand.
    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // Should NOT contain "unexpected argument" or clap error about --dry-run
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected --dry-run to be accepted, got: {stderr_str}"
    );
}

/// Test that --dry-run and --non-interactive work together.
#[test]
fn test_clean_dry_run_with_non_interactive() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    // --non-interactive and --skip-root-check are root CLI flags (before subcommand)
    // --dry-run is a Clean subcommand flag (after subcommand)
    cmd.arg("--non-interactive")
        .arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("clean")
        .arg("--dry-run");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // All flags should be accepted together
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected all flags to be accepted together, got: {stderr_str}"
    );

    // Process should complete (not hang)
    assert!(
        output.status.code().is_some(),
        "Process should complete with exit code"
    );
}

/// Test that `trls clean --help` shows --dry-run in the help output.
#[test]
fn test_clean_help_shows_dry_run() {
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("clean").arg("--help");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("--dry-run"));
}

/// Test that non-interactive clean does not hang waiting for input.
#[test]
fn test_clean_non_interactive_does_not_hang() {
    use std::time::Duration;

    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--non-interactive")
        .arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("clean");

    // Use timeout to verify the process completes without hanging
    // If it hangs waiting for stdin, this would time out
    let output = cmd
        .timeout(Duration::from_secs(10))
        .output()
        .expect("Process should complete within timeout");

    // The process should complete (exit with some code, not hang)
    assert!(
        output.status.code().is_some(),
        "Process should complete with exit code, not hang"
    );
}

// ============================================================================
// RESUME-01/RESUME-02/RESUME-03 Integration Tests: --resume and --force-resume flags
// These tests verify that the resume flags are accepted and visible in help
// ============================================================================

/// Test that --resume flag is accepted by the build subcommand.
#[test]
fn test_build_resume_flag_accepted() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base")
        .arg("build")
        .arg("--resume");

    // The command should fail because no images exist, but CLI parsing should succeed
    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // Should NOT contain clap error about --resume being unknown
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected --resume to be accepted, got: {stderr_str}"
    );
}

/// Test that --force-resume flag is accepted by the build subcommand.
#[test]
fn test_build_force_resume_flag_accepted() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base")
        .arg("build")
        .arg("--force-resume");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // Should NOT contain clap error about --force-resume being unknown
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected --force-resume to be accepted, got: {stderr_str}"
    );
}

/// Test that --resume without --force-resume doesn't accidentally enable force.
#[test]
fn test_build_resume_without_force_resume() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base")
        .arg("build")
        .arg("--resume");

    // Should fail because no completed stages exist and we're not forcing
    let output = cmd.output().unwrap();
    assert!(
        !output.status.success(),
        "Resume without checkpoints should fail"
    );

    let stderr_str = String::from_utf8_lossy(&output.stderr);
    // Error should mention no completed stages or missing containerfiles
    assert!(
        stderr_str.contains("No completed stages")
            || stderr_str.contains("Missing required containerfiles"),
        "Expected 'No completed stages' or 'Missing required containerfiles', got: {stderr_str}"
    );
}

/// Test that `trls build --help` shows --resume and --force-resume in the help output.
#[test]
fn test_build_help_shows_resume_flags() {
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("build").arg("--help");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("--resume"))
        .stdout(predicate::str::contains("--force-resume"));
}

/// Test that both --resume and --force-resume work together.
#[test]
fn test_build_resume_and_force_resume_together() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base")
        .arg("build")
        .arg("--resume")
        .arg("--force-resume");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // All flags should be accepted together
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected all flags to be accepted together, got: {stderr_str}"
    );

    // Process should complete (not hang)
    assert!(
        output.status.code().is_some(),
        "Process should complete with exit code"
    );
}

/// Test that --non-interactive works with resume flags.
#[test]
fn test_non_interactive_with_resume() {
    use std::time::Duration;

    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--non-interactive")
        .arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base")
        .arg("build")
        .arg("--resume");

    // Should fail but not hang waiting for stdin
    let output = cmd
        .timeout(Duration::from_secs(10))
        .output()
        .expect("Process should complete within timeout");

    assert!(
        output.status.code().is_some(),
        "Process should complete with exit code, not hang"
    );
}

// ============================================================================
// RESUME-04 Integration Tests: Update command --resume and --force-resume flags
// These tests verify that the update resume flags are accepted and visible in help
// ============================================================================

/// Test that --resume flag is accepted by the update subcommand.
#[test]
fn test_update_resume_flag_accepted() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base")
        .arg("update")
        .arg("--resume");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // Should NOT contain clap error about --resume being unknown
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected --resume to be accepted on update command, got: {stderr_str}"
    );
}

/// Test that --force-resume flag is accepted by the update subcommand.
#[test]
fn test_update_force_resume_flag_accepted() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base")
        .arg("update")
        .arg("--force-resume");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // Should NOT contain clap error about --force-resume being unknown
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected --force-resume to be accepted on update command, got: {stderr_str}"
    );
}

/// Test that `trls update --help` shows --resume and --force-resume in the help output.
#[test]
fn test_update_help_shows_resume_flags() {
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("update").arg("--help");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("--resume"))
        .stdout(predicate::str::contains("--force-resume"));
}

/// Test that both --resume and --force-resume work together on update command.
#[test]
fn test_update_both_resume_flags_accepted() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("base")
        .arg("update")
        .arg("--resume")
        .arg("--force-resume");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // All flags should be accepted together
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected all flags to be accepted together on update command, got: {stderr_str}"
    );

    // Process should complete (not hang)
    assert!(
        output.status.code().is_some(),
        "Process should complete with exit code"
    );
}

// ============================================================================
// IMAGE Command CLI Tests: --build, --image, --output argument semantics
// These tests verify the corrected CLI argument semantics for `trls image`
// ============================================================================

/// Test that --build flag is accepted as a boolean (no value).
#[test]
fn test_image_build_flag_is_boolean() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("image")
        .arg("--build");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // Should NOT contain clap error about --build needing a value
    assert!(
        !stderr_str.contains("requires a value"),
        "Expected --build to be a boolean flag, got: {stderr_str}"
    );
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected --build to be accepted, got: {stderr_str}"
    );
}

/// Test that --image flag takes a container tag value.
#[test]
fn test_image_image_flag_takes_tag() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("image")
        .arg("--image")
        .arg("localhost/my-image:latest");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // Should NOT contain clap error about --image
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected --image to accept a tag value, got: {stderr_str}"
    );
}

/// Test that --output flag takes a path value.
#[test]
fn test_image_output_flag_takes_path() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("image")
        .arg("--output")
        .arg("/tmp/disk.img");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // Should NOT contain clap error about --output
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected --output to accept a path value, got: {stderr_str}"
    );
}

/// Test that --output defaults to None when not provided (no default_value).
#[test]
fn test_image_output_defaults_to_none() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("image");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // Should NOT contain clap error about missing --output
    // (it's optional, not required)
    assert!(
        !stderr_str.contains("required"),
        "Expected --output to be optional, got: {stderr_str}"
    );
}

/// Test that all image args work together.
#[test]
fn test_image_all_args_together() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("image")
        .arg("--build")
        .arg("--image")
        .arg("my-image:v1")
        .arg("--output")
        .arg("./out.img")
        .arg("--filesystem")
        .arg("btrfs")
        .arg("--size")
        .arg("30")
        .arg("--root-password")
        .arg("secret");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // All flags should be accepted together
    assert!(
        !stderr_str.contains("unexpected argument"),
        "Expected all image flags to be accepted together, got: {stderr_str}"
    );

    // Process should complete (not hang)
    assert!(
        output.status.code().is_some(),
        "Process should complete with exit code"
    );
}

/// Test that `trls image --help` shows correct flag descriptions.
#[test]
fn test_image_help_shows_correct_flags() {
    let mut cmd = Command::cargo_bin("trls").unwrap();
    cmd.arg("image").arg("--help");

    cmd.assert()
        .success()
        .stdout(predicate::str::contains("--build"))
        .stdout(predicate::str::contains("Build the rootfs container"))
        .stdout(predicate::str::contains("--image"))
        .stdout(predicate::str::contains("Container image tag"))
        .stdout(predicate::str::contains("--output"))
        .stdout(predicate::str::contains("Output path"));
}

/// Test that --build followed by another value treats that value as separate (not as build's arg).
#[test]
fn test_image_build_flag_does_not_consume_next_value() {
    let temp_dir = TempDir::new().unwrap();
    let mut cmd = Command::cargo_bin("trls").unwrap();
    // If --build is a boolean, the next arg should be treated as something else
    // (e.g., positional or error), not as --build's value
    cmd.arg("--skip-root-check")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("image")
        .arg("--build")
        .arg("--image") // This should be recognized as a separate flag
        .arg("test-tag:latest");

    let output = cmd.output().unwrap();
    let stderr_str = String::from_utf8_lossy(&output.stderr);

    // --image should be recognized as a flag, not consumed by --build
    assert!(
        !stderr_str.contains("unexpected argument '--image'"),
        "Expected --image to be recognized as separate flag, got: {stderr_str}"
    );
}
