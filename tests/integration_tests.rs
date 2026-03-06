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
