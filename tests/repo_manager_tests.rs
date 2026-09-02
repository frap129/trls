//! Integration tests for the stage repo manager (`RepoManager`).
//!
//! Git operations run through the shared `MockCommandExecutor`; filesystem
//! fixtures use tempdirs. A call matching no expectation panics, which is
//! how tests assert that git was (or was not) invoked.

mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

use common::create_test_config;
use common::mocks::{
    create_failure_output, create_success_output, MockCommandExecutor, MockUserInteraction,
};
use trellis::config::{RepoConfig, TrellisConfig};
use trellis::trellis::repos::RepoManager;

/// Builds a TrellisConfig rooted at a tempdir with the given repos.
fn repo_config(temp: &TempDir, repos: &[(&str, &str)]) -> TrellisConfig {
    let stages_dir = temp.path().join("stages");
    fs::create_dir_all(&stages_dir).unwrap();
    let config_path = temp.path().join("trellis.toml");
    write_config_file(&config_path, &stages_dir, repos);

    let mut config = create_test_config(&stages_dir);
    config.config_path = config_path;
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

/// Writes a config file with a `[build]`/`[environment]` skeleton plus repos.
fn write_config_file(config_path: &Path, stages_dir: &Path, repos: &[(&str, &str)]) {
    let mut content = format!(
        "[build]\nbuilder_tag = \"test-builder\"\nrootfs_tag = \"test-rootfs\"\n\n[environment]\nstages_dir = \"{}\"\n",
        stages_dir.display()
    );
    for (name, url) in repos {
        content.push_str(&format!("\n[repos.{name}]\nurl = \"{url}\"\n"));
    }
    fs::write(config_path, content).unwrap();
}

/// Creates a git-looking directory (`<dir>/.git`).
fn make_git_dir(dir: &Path) {
    fs::create_dir_all(dir.join(".git")).unwrap();
}

/// Builds the exact arg vector `git -c safe.directory=* -C <path> <args...>`
/// produces.
fn git_args(path: &Path, args: &[&str]) -> Vec<String> {
    let mut full = vec!["-c".to_string(), "safe.directory=*".to_string()];
    full.extend(["-C".to_string(), path.to_string_lossy().to_string()]);
    full.extend(args.iter().map(|a| a.to_string()));
    full
}

/// Expects exactly one `git` invocation with `expected_args`, returning `stdout`.
fn expect_git(mock: &mut MockCommandExecutor, expected_args: Vec<String>, stdout: &str) {
    let stdout = stdout.to_string();
    mock.expect_execute()
        .times(1)
        .withf(move |command: &str, args: &[String]| {
            command == "git" && args == expected_args.as_slice()
        })
        .returning(move |_, _| Ok(create_success_output(&stdout)));
}

#[test]
fn add_clones_missing_repo_and_records_config() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[]);
    let url = "https://github.com/foo/bar.git";
    let target = config.stages_dir.join("bar");

    let mut mock = MockCommandExecutor::new();
    expect_git(
        &mut mock,
        [
            "-c",
            "safe.directory=*",
            "clone",
            url,
            target.to_string_lossy().to_string().as_str(),
        ]
        .iter()
        .map(|a| a.to_string())
        .collect(),
        "Cloning into 'bar'...",
    );

    RepoManager::new(&config, Arc::new(mock))
        .add(url, None)
        .unwrap();

    let written = fs::read_to_string(&config.config_path).unwrap();
    assert!(written.contains("[repos.bar]"), "config: {written}");
    assert!(written.contains("url = \"https://github.com/foo/bar.git\""));
    // Pre-existing fields survive the reserialize.
    assert!(written.contains("builder_tag = \"test-builder\""));
}

#[test]
fn add_uses_explicit_name_when_given() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[]);
    let url = "https://github.com/foo/bar.git";
    let target = config.stages_dir.join("custom-name");

    let mut mock = MockCommandExecutor::new();
    expect_git(
        &mut mock,
        [
            "-c",
            "safe.directory=*",
            "clone",
            url,
            target.to_string_lossy().to_string().as_str(),
        ]
        .iter()
        .map(|a| a.to_string())
        .collect(),
        "",
    );

    RepoManager::new(&config, Arc::new(mock))
        .add(url, Some("custom-name"))
        .unwrap();

    assert!(fs::read_to_string(&config.config_path)
        .unwrap()
        .contains("[repos.custom-name]"));
}

#[test]
fn add_adopts_existing_clone_with_matching_origin() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[]);
    let url = "git@github.com:foo/bar.git";
    let target = config.stages_dir.join("bar");
    make_git_dir(&target);

    let mut mock = MockCommandExecutor::new();
    expect_git(
        &mut mock,
        git_args(&target, &["remote", "get-url", "origin"]),
        url,
    );
    // No clone expectation: a clone attempt would panic and fail the test.

    RepoManager::new(&config, Arc::new(mock))
        .add(url, None)
        .unwrap();

    assert!(fs::read_to_string(&config.config_path)
        .unwrap()
        .contains("[repos.bar]"));
}

#[test]
fn add_errors_when_existing_dir_has_different_origin() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[]);
    let url = "git@github.com:foo/bar.git";
    let target = config.stages_dir.join("bar");
    make_git_dir(&target);
    let before = fs::read_to_string(&config.config_path).unwrap();

    let mut mock = MockCommandExecutor::new();
    expect_git(
        &mut mock,
        git_args(&target, &["remote", "get-url", "origin"]),
        "git@github.com:someone/else.git",
    );

    let result = RepoManager::new(&config, Arc::new(mock)).add(url, None);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("not a clone of"));
    assert_eq!(fs::read_to_string(&config.config_path).unwrap(), before);
}

#[test]
fn add_errors_when_existing_dir_is_not_git_repo() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[]);
    let target = config.stages_dir.join("bar");
    fs::create_dir_all(&target).unwrap();
    let before = fs::read_to_string(&config.config_path).unwrap();

    let mock = MockCommandExecutor::new();
    // No expectations: repo_state must not invoke git for a non-git dir.

    let result =
        RepoManager::new(&config, Arc::new(mock)).add("https://github.com/foo/bar.git", None);
    assert!(result.is_err());
    assert!(result.unwrap_err().to_string().contains("not a git repo"));
    assert_eq!(fs::read_to_string(&config.config_path).unwrap(), before);
}

#[test]
fn add_rejects_duplicate_name_before_touching_disk() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[("bar", "https://github.com/foo/bar.git")]);
    let before = fs::read_to_string(&config.config_path).unwrap();

    let mock = MockCommandExecutor::new();
    // No expectations: the duplicate check must run before any git call.

    let result =
        RepoManager::new(&config, Arc::new(mock)).add("https://github.com/foo/bar.git", None);
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("already configured"));
    assert_eq!(fs::read_to_string(&config.config_path).unwrap(), before);
}

#[test]
fn add_rejects_invalid_names() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[]);
    let manager = RepoManager::new(&config, Arc::new(MockCommandExecutor::new()));

    assert!(manager
        .add("https://github.com/foo/bar.git", Some("bad/name"))
        .is_err());
    assert!(manager
        .add("https://github.com/foo/bar.git", Some("."))
        .is_err());
    assert!(manager
        .add("https://github.com/foo/bar.git", Some(".."))
        .is_err());
    assert!(manager.add("https://github.com/foo/.git", None).is_err());
    // Nothing was cloned or written.
    assert!(!config.stages_dir.join("bad").exists());
    assert!(!fs::read_to_string(&config.config_path)
        .unwrap()
        .contains("[repos."));
}

#[test]
fn add_errors_when_config_file_is_missing() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[]);
    fs::remove_file(&config.config_path).unwrap();
    let url = "https://github.com/foo/bar.git";
    let target = config.stages_dir.join("bar");

    let mut mock = MockCommandExecutor::new();
    expect_git(
        &mut mock,
        vec![
            "-c".to_string(),
            "safe.directory=*".to_string(),
            "clone".to_string(),
            url.to_string(),
            target.to_string_lossy().to_string(),
        ],
        "",
    );

    let result = RepoManager::new(&config, Arc::new(mock)).add(url, None);
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("Config file not found"));
}

#[test]
fn sync_all_clones_missing_and_pulls_present() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(
        &temp,
        &[
            ("alpha", "https://example.com/alpha.git"),
            ("beta", "https://example.com/beta.git"),
        ],
    );
    let present = config.stages_dir.join("beta");
    fs::create_dir_all(&present).unwrap();

    let alpha_target = config.stages_dir.join("alpha");
    let mut mock = MockCommandExecutor::new();
    expect_git(
        &mut mock,
        vec![
            "-c".to_string(),
            "safe.directory=*".to_string(),
            "clone".to_string(),
            "https://example.com/alpha.git".to_string(),
            alpha_target.to_string_lossy().to_string(),
        ],
        "",
    );
    expect_git(
        &mut mock,
        git_args(&present, &["pull", "--ff-only"]),
        "Already up to date.",
    );

    RepoManager::new(&config, Arc::new(mock))
        .sync_all()
        .unwrap();
}

#[test]
fn sync_all_attempts_every_repo_and_aggregates_failures() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(
        &temp,
        &[
            ("alpha", "https://example.com/alpha.git"),
            ("beta", "https://example.com/beta.git"),
            ("gamma", "https://example.com/gamma.git"),
        ],
    );
    // alpha and beta exist (pull); gamma is missing (clone).
    fs::create_dir_all(config.stages_dir.join("alpha")).unwrap();
    fs::create_dir_all(config.stages_dir.join("beta")).unwrap();

    // Single catch-all expectation that dispatches on the args and records
    // every call, so per-repo behavior and ordering can both be asserted
    // without relying on mockall's most-recent-first expectation matching.
    let calls: Arc<std::sync::Mutex<Vec<Vec<String>>>> = Default::default();
    let recorded = calls.clone();
    let mut mock = MockCommandExecutor::new();
    mock.expect_execute()
        .times(..)
        .returning(move |command: &str, args: &[String]| {
            assert_eq!(command, "git");
            recorded.lock().unwrap().push(args.to_vec());
            if args.first().map(String::as_str) == Some("-c")
                && args.get(1).map(String::as_str) == Some("safe.directory=*")
                && args.get(2).map(String::as_str) == Some("clone")
            {
                Ok(create_success_output(""))
            } else {
                Ok(create_failure_output(
                    "fatal: Not possible to fast-forward, refusing.",
                ))
            }
        });

    let result = RepoManager::new(&config, Arc::new(mock)).sync_all();
    let error = result.unwrap_err().to_string();
    assert!(error.contains("Failed to sync repo 'alpha': git pull failed"));
    assert!(error.contains("Failed to sync repo 'beta': git pull failed"));
    assert!(!error.contains("Failed to sync repo 'gamma'"));
    assert!(error.contains("2 of 3"));

    // Every repo was attempted, in alphabetical order.
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 3);
    assert!(calls[0].contains(&"-C".to_string()) && calls[0].iter().any(|a| a.contains("alpha")));
    assert!(calls[1].contains(&"-C".to_string()) && calls[1].iter().any(|a| a.contains("beta")));
    assert_eq!(calls[2].get(2).map(String::as_str), Some("clone"));
    assert!(calls[2].iter().any(|a| a.contains("gamma")));
}

#[test]
fn sync_all_succeeds_with_no_repos() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[]);
    let mock = MockCommandExecutor::new();
    // No expectations: nothing may invoke git.

    RepoManager::new(&config, Arc::new(mock))
        .sync_all()
        .unwrap();
}

#[test]
fn remove_unknown_name_errors_without_changes() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[("bar", "https://example.com/bar.git")]);
    let before = fs::read_to_string(&config.config_path).unwrap();
    let mut ui = MockUserInteraction::new();
    ui.expect_prompt_yes_no().times(0);

    let result =
        RepoManager::new(&config, Arc::new(MockCommandExecutor::new())).remove("ghost", &ui);
    assert!(result.is_err());
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("is not configured"));
    assert_eq!(fs::read_to_string(&config.config_path).unwrap(), before);
}

#[test]
fn remove_prompts_then_deletes_matching_clone() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[("bar", "https://example.com/bar.git")]);
    let target = config.stages_dir.join("bar");
    make_git_dir(&target);

    let mut mock = MockCommandExecutor::new();
    expect_git(
        &mut mock,
        git_args(&target, &["remote", "get-url", "origin"]),
        "https://example.com/bar.git",
    );
    let mut ui = MockUserInteraction::new();
    ui.expect_prompt_yes_no()
        .times(1)
        .withf(|message: &str| message.contains("Delete cloned directory at"))
        .returning(|_| Ok(true));

    RepoManager::new(&config, Arc::new(mock))
        .remove("bar", &ui)
        .unwrap();

    assert!(!target.exists());
    assert!(!fs::read_to_string(&config.config_path)
        .unwrap()
        .contains("[repos.bar]"));
    // The rest of the config survives the reserialize.
    assert!(fs::read_to_string(&config.config_path)
        .unwrap()
        .contains("builder_tag = \"test-builder\""));
}

#[test]
fn remove_prompt_no_keeps_directory_but_removes_entry() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[("bar", "https://example.com/bar.git")]);
    let target = config.stages_dir.join("bar");
    make_git_dir(&target);

    let mut mock = MockCommandExecutor::new();
    expect_git(
        &mut mock,
        git_args(&target, &["remote", "get-url", "origin"]),
        "https://example.com/bar.git",
    );
    let mut ui = MockUserInteraction::new();
    ui.expect_prompt_yes_no().times(1).returning(|_| Ok(false));

    RepoManager::new(&config, Arc::new(mock))
        .remove("bar", &ui)
        .unwrap();

    assert!(target.exists());
    assert!(!fs::read_to_string(&config.config_path)
        .unwrap()
        .contains("[repos.bar]"));
}

#[test]
fn remove_keeps_non_git_directory_with_warning_and_no_prompt() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[("bar", "https://example.com/bar.git")]);
    let target = config.stages_dir.join("bar");
    fs::create_dir_all(&target).unwrap();

    let mock = MockCommandExecutor::new();
    // No expectations: an invalid directory must not be probed with git.
    let mut ui = MockUserInteraction::new();
    ui.expect_prompt_yes_no().times(0);

    RepoManager::new(&config, Arc::new(mock))
        .remove("bar", &ui)
        .unwrap();

    assert!(target.exists());
    assert!(!fs::read_to_string(&config.config_path)
        .unwrap()
        .contains("[repos.bar]"));
}

#[test]
fn remove_keeps_mismatched_origin_directory() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[("bar", "https://example.com/bar.git")]);
    let target = config.stages_dir.join("bar");
    make_git_dir(&target);

    let mut mock = MockCommandExecutor::new();
    expect_git(
        &mut mock,
        git_args(&target, &["remote", "get-url", "origin"]),
        "https://example.com/other.git",
    );
    let mut ui = MockUserInteraction::new();
    ui.expect_prompt_yes_no().times(0);

    RepoManager::new(&config, Arc::new(mock))
        .remove("bar", &ui)
        .unwrap();

    assert!(target.exists());
    // Entry removal survives the declined directory handling (mismatched origin).
    assert!(!fs::read_to_string(&config.config_path)
        .unwrap()
        .contains("[repos.bar]"));
}

#[test]
fn remove_without_local_directory_needs_no_prompt() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[("bar", "https://example.com/bar.git")]);
    let mut ui = MockUserInteraction::new();
    ui.expect_prompt_yes_no().times(0);

    RepoManager::new(&config, Arc::new(MockCommandExecutor::new()))
        .remove("bar", &ui)
        .unwrap();

    assert!(!fs::read_to_string(&config.config_path)
        .unwrap()
        .contains("[repos.bar]"));
    // Removing the last entry must not leave a bare [repos] table behind.
    assert!(!fs::read_to_string(&config.config_path)
        .unwrap()
        .contains("[repos]"));
}

#[test]
fn list_present_repo_reports_branch_and_summary() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[("bar", "https://example.com/bar.git")]);
    let target = config.stages_dir.join("bar");
    make_git_dir(&target);

    let mut mock = MockCommandExecutor::new();
    expect_git(
        &mut mock,
        git_args(&target, &["rev-parse", "--abbrev-ref", "HEAD"]),
        "main\n",
    );
    expect_git(
        &mut mock,
        git_args(&target, &["status", "-sb"]),
        "## main...origin/main [ahead 1, behind 2]\n M file\n",
    );

    RepoManager::new(&config, Arc::new(mock)).list().unwrap();
}

#[test]
fn list_degrades_when_git_introspection_fails() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[("bar", "https://example.com/bar.git")]);
    let target = config.stages_dir.join("bar");
    make_git_dir(&target);

    let mut mock = MockCommandExecutor::new();
    // rev-parse exits non-zero; `status -sb` must never be reached (no
    // expectation for it, so any status call would panic and fail the test).
    mock.expect_execute()
        .times(1)
        .withf(|command: &str, args: &[String]| {
            command == "git" && args.contains(&"rev-parse".to_string())
        })
        .returning(|_, _| Ok(create_failure_output("fatal: not a git repository")));

    RepoManager::new(&config, Arc::new(mock)).list().unwrap();
}

#[test]
fn list_missing_repo_invokes_no_git() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[("ghost", "https://example.com/ghost.git")]);
    let mock = MockCommandExecutor::new();
    // No expectations: missing repos must not invoke git.

    RepoManager::new(&config, Arc::new(mock)).list().unwrap();
}

#[test]
fn list_invalid_repo_invokes_no_git() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[("broken", "https://example.com/broken.git")]);
    fs::create_dir_all(config.stages_dir.join("broken")).unwrap();
    let mock = MockCommandExecutor::new();
    // No expectations: invalid repos must not invoke git.

    RepoManager::new(&config, Arc::new(mock)).list().unwrap();
}

#[test]
fn list_no_repos_succeeds() {
    let temp = TempDir::new().unwrap();
    let config = repo_config(&temp, &[]);
    RepoManager::new(&config, Arc::new(MockCommandExecutor::new()))
        .list()
        .unwrap();
}
