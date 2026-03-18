//! Exit code regression tests for CLI commands.
//!
//! This module verifies that CLI commands return correct exit codes for
//! various success and error conditions. Tests do NOT depend on podman
//! being installed - they trigger failures via missing files/stages.

use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::TempDir;

/// Helper to create a trls command.
fn trls_cmd() -> Command {
    Command::cargo_bin("trls").unwrap()
}

// ============================================================================
// Non-zero exit code tests
// ============================================================================

#[test]
fn test_missing_subcommand_exits_nonzero() {
    // Running trls without a subcommand should show help and fail
    trls_cmd().assert().failure();
}

#[test]
fn test_invalid_subcommand_exits_nonzero() {
    // Running trls with an invalid subcommand should fail
    trls_cmd().arg("nonsense").assert().failure();
}

#[test]
fn test_build_with_missing_stages_exits_nonzero() {
    // Create an empty temp directory for stages
    let temp_dir = TempDir::new().unwrap();

    trls_cmd()
        .arg("--skip-root-check")
        .arg("build")
        .arg("--stages-dir")
        .arg(temp_dir.path())
        .arg("--rootfs-stages")
        .arg("nonexistent")
        .assert()
        .failure()
        .code(1)
        .stderr(predicate::str::contains("Missing required containerfiles"));
}

#[test]
fn test_invalid_option_exits_nonzero() {
    // An unknown option should cause clap to fail
    trls_cmd().arg("--not-a-real-option").assert().failure();
}

// ============================================================================
// Zero exit code tests
// ============================================================================

#[test]
fn test_help_exits_zero() {
    trls_cmd().arg("--help").assert().success();
}

#[test]
fn test_subcommand_help_exits_zero() {
    trls_cmd().args(["build", "--help"]).assert().success();
}

#[test]
fn test_clean_help_exits_zero() {
    trls_cmd().args(["clean", "--help"]).assert().success();
}

#[test]
fn test_run_help_exits_zero() {
    trls_cmd().args(["run", "--help"]).assert().success();
}

#[test]
fn test_update_help_exits_zero() {
    trls_cmd().args(["update", "--help"]).assert().success();
}

#[test]
fn test_build_builder_help_exits_zero() {
    trls_cmd()
        .args(["build-builder", "--help"])
        .assert()
        .success();
}
