//! Contract tests for CLI surface stability using snapshot testing.
//!
//! These tests snapshot the CLI help text for all subcommands. If a refactor
//! changes flags, names, or help text, the snapshot will fail, ensuring the
//! CLI surface remains stable across changes.

use insta_cmd::assert_cmd_snapshot;
use std::process::Command;

/// Helper to create a command pointing to the trls binary.
fn trls_cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_trls"))
}

#[test]
fn test_cli_help_snapshot() {
    assert_cmd_snapshot!(trls_cmd().arg("--help"));
}

#[test]
fn test_build_help_snapshot() {
    assert_cmd_snapshot!(trls_cmd().args(["build", "--help"]));
}

#[test]
fn test_clean_help_snapshot() {
    assert_cmd_snapshot!(trls_cmd().args(["clean", "--help"]));
}

#[test]
fn test_run_help_snapshot() {
    assert_cmd_snapshot!(trls_cmd().args(["run", "--help"]));
}

#[test]
fn test_update_help_snapshot() {
    assert_cmd_snapshot!(trls_cmd().args(["update", "--help"]));
}

#[test]
fn test_build_builder_help_snapshot() {
    assert_cmd_snapshot!(trls_cmd().args(["build-builder", "--help"]));
}

#[test]
fn test_repo_help_snapshot() {
    assert_cmd_snapshot!(trls_cmd().args(["repo", "--help"]));
}

#[test]
fn test_repo_add_help_snapshot() {
    assert_cmd_snapshot!(trls_cmd().args(["repo", "add", "--help"]));
}
