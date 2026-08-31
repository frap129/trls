//! Real-git integration tests for the stage repo lifecycle.
//!
//! These run the actual `git` binary against locally created fixture
//! repositories (no network access). They are `#[ignore]`-gated: run them
//! explicitly with `just test-repos` or
//! `cargo test --test repo_git_integration_tests -- --ignored`.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use tempfile::TempDir;

use common::create_test_config;
use common::mocks::MockUserInteraction;
use trellis::config::{RepoConfig, TrellisConfig};
use trellis::trellis::executor::RealCommandExecutor;
use trellis::trellis::repos::RepoManager;

/// Runs a git command inside `dir`, failing the test on a non-zero exit.
fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args(args)
        .status()
        .expect("git binary must be available for these tests");
    assert!(status.success(), "git {args:?} failed in {}", dir.display());
}

/// Creates a local fixture repo with one commit; returns its path (the URL).
fn setup_origin_repo(root: &Path) -> PathBuf {
    let origin = root.join("origin");
    fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-b", "main"]);
    git(&origin, &["config", "user.email", "test@example.com"]);
    git(&origin, &["config", "user.name", "Trellis Test"]);
    fs::write(origin.join("Containerfile.test"), "FROM scratch\n").unwrap();
    git(&origin, &["add", "."]);
    git(&origin, &["commit", "-m", "initial"]);
    origin
}

/// Builds a TrellisConfig with an on-disk config file (required by add/remove).
fn test_config(stages_dir: &Path, config_path: &Path, repos: &[(&str, &str)]) -> TrellisConfig {
    let mut content = format!(
        "[build]\nbuilder_tag = \"test-builder\"\nrootfs_tag = \"test-rootfs\"\n\n[environment]\nstages_dir = \"{}\"\n",
        stages_dir.display()
    );
    for (name, url) in repos {
        content.push_str(&format!("\n[repos.{name}]\nurl = \"{url}\"\n"));
    }
    fs::write(config_path, content).unwrap();

    let mut config = create_test_config(stages_dir);
    config.config_path = config_path.to_path_buf();
    for (name, url) in repos {
        config.repos.insert(
            name.to_string(),
            RepoConfig {
                url: url.to_string(),
            },
        );
    }
    config
}

fn stage_root() -> (TempDir, PathBuf, PathBuf) {
    let temp = TempDir::new().unwrap();
    let stages_dir = temp.path().join("stages");
    fs::create_dir_all(&stages_dir).unwrap();
    let config_path = temp.path().join("trellis.toml");
    (temp, stages_dir, config_path)
}

#[test]
#[ignore = "requires the git binary; run with `just test-repos`"]
fn real_git_add_sync_remove_round_trip() {
    let (temp, stages_dir, config_path) = stage_root();
    let origin = setup_origin_repo(temp.path());
    let origin_url = origin.to_string_lossy().to_string();

    // add: duplicate name rejected first (shipped guard), then clone+record
    // with an empty-repos config
    let config = test_config(
        &stages_dir,
        &config_path,
        &[("origin", origin_url.as_str())],
    );
    let manager = RepoManager::new(&config, Arc::new(RealCommandExecutor::new()));
    let err = manager.add(&origin_url, None).unwrap_err();
    assert!(
        err.to_string().contains("already configured"),
        "unexpected error: {err}"
    );

    // add: clones into the empty stages dir and records the entry
    let config = test_config(&stages_dir, &config_path, &[]);
    let manager = RepoManager::new(&config, Arc::new(RealCommandExecutor::new()));
    manager.add(&origin_url, None).unwrap();

    let clone = stages_dir.join("origin");
    assert!(clone.join(".git").is_dir());
    assert!(fs::read_to_string(&config_path)
        .unwrap()
        .contains("[repos.origin]"));

    // sync: fresh clone is already up to date
    let config = test_config(
        &stages_dir,
        &config_path,
        &[("origin", origin_url.as_str())],
    );
    let manager = RepoManager::new(&config, Arc::new(RealCommandExecutor::new()));
    manager.sync_all().unwrap();

    // upstream gains a commit; sync fast-forwards the clone
    fs::write(origin.join("Containerfile.test"), "FROM scratch\n# v2\n").unwrap();
    git(&origin, &["commit", "-am", "update"]);
    manager.sync_all().unwrap();
    let cloned = fs::read_to_string(clone.join("Containerfile.test")).unwrap();
    assert!(cloned.contains("# v2"));

    // remove: prompt-yes deletes the clone and the config entry
    let mut ui = MockUserInteraction::new();
    ui.expect_prompt_yes_no().times(1).returning(|_| Ok(true));
    manager.remove("origin", &ui).unwrap();
    assert!(!clone.exists());
    assert!(!fs::read_to_string(&config_path)
        .unwrap()
        .contains("[repos.origin]"));
}

#[test]
#[ignore = "requires the git binary; run with `just test-repos`"]
fn real_git_add_adopts_existing_manual_clone() {
    let (temp, stages_dir, config_path) = stage_root();
    let origin = setup_origin_repo(temp.path());
    let origin_url = origin.to_string_lossy().to_string();

    // A manually cloned directory already exists at the target.
    git(&stages_dir, &["clone", &origin_url, "adopted"]);
    fs::write(stages_dir.join("adopted").join("marker.txt"), "keep\n").unwrap();

    let config = test_config(&stages_dir, &config_path, &[]);
    let manager = RepoManager::new(&config, Arc::new(RealCommandExecutor::new()));
    manager.add(&origin_url, Some("adopted")).unwrap();

    // Adoption must not re-clone: the pre-existing file is untouched.
    assert_eq!(
        fs::read_to_string(stages_dir.join("adopted").join("marker.txt")).unwrap(),
        "keep\n"
    );
    assert!(fs::read_to_string(&config_path)
        .unwrap()
        .contains("[repos.adopted]"));
}

#[test]
#[ignore = "requires the git binary; run with `just test-repos`"]
fn real_git_add_existing_non_git_dir_errors() {
    let (temp, stages_dir, config_path) = stage_root();
    let origin = setup_origin_repo(temp.path());
    let origin_url = origin.to_string_lossy().to_string();
    fs::create_dir_all(stages_dir.join("broken")).unwrap();

    let config = test_config(&stages_dir, &config_path, &[]);
    let manager = RepoManager::new(&config, Arc::new(RealCommandExecutor::new()));
    let err = manager.add(&origin_url, Some("broken")).unwrap_err();
    assert!(
        err.to_string().contains("not a git repo"),
        "unexpected error: {err}"
    );
    assert!(!fs::read_to_string(&config_path)
        .unwrap()
        .contains("[repos.broken]"));
}

#[test]
#[ignore = "requires the git binary; run with `just test-repos`"]
fn real_git_repo_list_reports_present_state_and_branch() {
    let (temp, stages_dir, config_path) = stage_root();
    let origin = setup_origin_repo(temp.path());
    let origin_url = origin.to_string_lossy().to_string();

    // add: clones and records; the CLI subprocess re-reads the config file,
    // so the on-disk [repos.origin] entry drives its `repo list`.
    let config = test_config(&stages_dir, &config_path, &[]);
    let manager = RepoManager::new(&config, Arc::new(RealCommandExecutor::new()));
    manager.add(&origin_url, None).unwrap();

    let mut cmd = assert_cmd::Command::cargo_bin("trls").unwrap();
    cmd.arg("--skip-root-check")
        .arg("--config-path")
        .arg(&config_path)
        .args(["repo", "list"]);
    cmd.assert()
        .success()
        .stdout(predicates::prelude::predicate::str::contains(
            "origin: present",
        ))
        .stdout(predicates::prelude::predicate::str::contains(
            "branch: main",
        ))
        .stdout(predicates::prelude::predicate::str::contains(
            origin_url.as_str(),
        ));
}
