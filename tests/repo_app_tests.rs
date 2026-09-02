//! App-level dispatch tests for `trls repo` subcommands.

mod common;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

use common::mocks::{
    create_failure_output, create_success_output, create_success_status, MockCommandExecutor,
    MockUserInteraction,
};
use trellis::cli::{Cli, Commands, RepoCommands};

/// Writes a full config file (valid for `TrellisConfig::new`) with repos.
fn write_app_config(temp: &TempDir, repos: &[(&str, &str)]) -> std::path::PathBuf {
    let stages_dir = temp.path().join("stages");
    fs::create_dir_all(&stages_dir).unwrap();
    let mut content = format!(
        "[build]\nbuilder_tag = \"test-builder\"\nrootfs_tag = \"test-rootfs\"\nrootfs_stages = [\"base\"]\n\n[environment]\nstages_dir = \"{}\"\n",
        stages_dir.display()
    );
    for (name, url) in repos {
        content.push_str(&format!("\n[repos.{name}]\nurl = \"{url}\"\n"));
    }
    let config_path = temp.path().join("trellis.toml");
    fs::write(&config_path, content).unwrap();
    config_path
}

fn repo_cli(config_path: &std::path::Path, command: RepoCommands) -> Cli {
    Cli {
        command: Commands::Repo { command },
        quiet: false,
        config_path: Some(config_path.to_path_buf()),
        skip_root_check: true,
        non_interactive: false,
    }
}

#[test]
fn app_repo_sync_dispatches_clone_to_manager() {
    let temp = TempDir::new().unwrap();
    let config_path = write_app_config(&temp, &[("alpha", "https://example.com/alpha.git")]);
    let stages_dir = temp.path().join("stages");
    let target = stages_dir.join("alpha");

    let mut mock = MockCommandExecutor::new();
    mock.expect_execute()
        .times(1)
        .withf(move |command: &str, args: &[String]| {
            command == "git"
                && args.len() == 5
                && args[0] == "-c"
                && args[1] == "safe.directory=*"
                && args[2] == "clone"
                && args[3] == "https://example.com/alpha.git"
                && args[4] == target.to_string_lossy()
        })
        .returning(|_, _| Ok(create_success_output("")));

    let app = trellis::TrellisApp::with_executor(
        repo_cli(&config_path, RepoCommands::Sync),
        Arc::new(mock),
    )
    .unwrap();
    let result = app.run_with_user_interaction(Arc::new(
        common::mocks::MockUserInteractionScenarios::never_called(),
    ));
    assert!(result.is_ok());
    // sync never mutates the config file: [repos.alpha] was written by the
    // fixture and must still be present.
    assert!(fs::read_to_string(&config_path)
        .unwrap()
        .contains("[repos.alpha]"));
}

#[test]
fn app_repo_list_dispatches_without_git_calls() {
    let temp = TempDir::new().unwrap();
    let config_path = write_app_config(&temp, &[("ghost", "https://example.com/ghost.git")]);
    // "ghost" is missing on disk; list must not invoke git.

    let app = trellis::TrellisApp::with_executor(
        repo_cli(&config_path, RepoCommands::List),
        Arc::new(MockCommandExecutor::new()),
    )
    .unwrap();
    let result = app.run_with_user_interaction(Arc::new(
        common::mocks::MockUserInteractionScenarios::never_called(),
    ));
    assert!(result.is_ok());
}

#[test]
fn app_repo_remove_prompts_and_deletes_clone() {
    let temp = TempDir::new().unwrap();
    let config_path = write_app_config(&temp, &[("bar", "https://example.com/bar.git")]);
    let stages_dir = temp.path().join("stages");
    let target = stages_dir.join("bar");
    fs::create_dir_all(target.join(".git")).unwrap();

    let expected_target = target.clone();
    let mut mock = MockCommandExecutor::new();
    mock.expect_execute()
        .times(1)
        .withf(move |command: &str, args: &[String]| {
            command == "git"
                && args.len() == 7
                && args[0] == "-c"
                && args[1] == "safe.directory=*"
                && args[2] == "-C"
                && args[3] == expected_target.to_string_lossy()
                && args[4] == "remote"
                && args[5] == "get-url"
                && args[6] == "origin"
        })
        .returning(|_, _| Ok(create_success_output("https://example.com/bar.git\n")));

    let mut ui = MockUserInteraction::new();
    ui.expect_prompt_yes_no()
        .times(1)
        .withf(|message: &str| message.contains("Delete cloned directory at"))
        .returning(|_| Ok(true));

    let app = trellis::TrellisApp::with_executor(
        repo_cli(
            &config_path,
            RepoCommands::Remove {
                name: "bar".to_string(),
            },
        ),
        Arc::new(mock),
    )
    .unwrap();
    let result = app.run_with_user_interaction(Arc::new(ui));
    assert!(result.is_ok());
    assert!(!target.exists());
    assert!(!fs::read_to_string(&config_path)
        .unwrap()
        .contains("[repos.bar]"));
}

/// Writes a config with the given repo_sync value and repo list, plus a
/// Containerfile.base in the stages dir so the build phase can run.
fn write_update_config(
    temp: &TempDir,
    repo_sync: Option<bool>,
    repos: &[(&str, &str)],
) -> std::path::PathBuf {
    let stages_dir = temp.path().join("stages");
    fs::create_dir_all(&stages_dir).unwrap();
    fs::write(stages_dir.join("Containerfile.base"), "FROM scratch\n").unwrap();
    let mut content = "[build]\nbuilder_tag = \"test-builder\"\nrootfs_tag = \"test-rootfs\"\nrootfs_stages = [\"base\"]\n".to_string();
    if let Some(value) = repo_sync {
        content.push_str(&format!("repo_sync = {value}\n"));
    }
    content.push_str(&format!(
        "\n[environment]\nstages_dir = \"{}\"\n",
        stages_dir.display()
    ));
    for (name, url) in repos {
        content.push_str(&format!("\n[repos.{name}]\nurl = \"{url}\"\n"));
    }
    let config_path = temp.path().join("trellis.toml");
    fs::write(&config_path, content).unwrap();
    config_path
}

fn update_cli(config_path: &Path, repo_sync: Option<bool>) -> Cli {
    Cli {
        command: Commands::Update {
            resume: false,
            force_resume: false,
            resume_from: None,
            repo_sync,
            build_args: Default::default(),
            rootfs_args: Default::default(),
            tag_args: Default::default(),
        },
        quiet: false,
        config_path: Some(config_path.to_path_buf()),
        skip_root_check: true,
        non_interactive: true,
    }
}

#[test]
fn update_syncs_repos_before_building() {
    let temp = TempDir::new().unwrap();
    let config_path = write_update_config(
        &temp,
        Some(true),
        &[("alpha", "https://example.com/alpha.git")],
    );
    let stages_dir = temp.path().join("stages");
    let target = stages_dir.join("alpha");

    let order: Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let mut mock = MockCommandExecutor::new();
    let order_git = Arc::clone(&order);
    let target_clone = target.clone();
    mock.expect_execute()
        .times(1)
        .withf(move |command: &str, args: &[String]| {
            command == "git"
                && args.len() == 5
                && args[0] == "-c"
                && args[1] == "safe.directory=*"
                && args[2] == "clone"
                && args[3] == "https://example.com/alpha.git"
                && args[4] == target_clone.to_string_lossy()
        })
        .returning(move |_, _| {
            order_git.lock().unwrap().push("git clone".to_string());
            Ok(create_success_output(""))
        });
    mock.expect_podman_images()
        .times(..)
        .returning(|_| Ok(create_success_output("localhost/test-builder:latest\n")));
    let order_build = Arc::clone(&order);
    mock.expect_podman_build_streaming()
        .times(..)
        .returning(move |_| {
            order_build.lock().unwrap().push("podman build".to_string());
            Ok((create_success_status(), String::new()))
        });
    mock.expect_bootc()
        .times(..)
        .returning(|_| Ok(create_success_output("bootc 1.0.0")));
    mock.expect_bootc_streaming()
        .times(..)
        .returning(|_| Ok((create_success_status(), String::new())));

    let app =
        trellis::TrellisApp::with_executor(update_cli(&config_path, None), Arc::new(mock)).unwrap();
    let result = app.run_with_user_interaction(Arc::new(
        common::mocks::MockUserInteractionScenarios::never_called(),
    ));
    assert!(result.is_ok());

    let calls = order.lock().unwrap();
    let git_pos = calls
        .iter()
        .position(|c| c == "git clone")
        .expect("git clone should run");
    let build_pos = calls
        .iter()
        .position(|c| c == "podman build")
        .expect("build should run");
    assert!(git_pos < build_pos, "repo sync must run before the build");
}

#[test]
fn update_cli_repo_sync_false_overrides_file_true() {
    let temp = TempDir::new().unwrap();
    let config_path = write_update_config(
        &temp,
        Some(true),
        &[("alpha", "https://example.com/alpha.git")],
    );

    let mut mock = MockCommandExecutor::new();
    // No `execute` expectations: a git invocation would panic and fail the test.
    mock.expect_podman_images()
        .times(..)
        .returning(|_| Ok(create_success_output("localhost/test-builder:latest\n")));
    mock.expect_podman_build_streaming()
        .times(..)
        .returning(|_| Ok((create_success_status(), String::new())));
    mock.expect_bootc()
        .times(..)
        .returning(|_| Ok(create_success_output("bootc 1.0.0")));
    mock.expect_bootc_streaming()
        .times(..)
        .returning(|_| Ok((create_success_status(), String::new())));

    let app =
        trellis::TrellisApp::with_executor(update_cli(&config_path, Some(false)), Arc::new(mock))
            .unwrap();
    let result = app.run_with_user_interaction(Arc::new(
        common::mocks::MockUserInteractionScenarios::never_called(),
    ));
    assert!(result.is_ok());
}

#[test]
fn update_without_repo_sync_does_not_call_git() {
    let temp = TempDir::new().unwrap();
    let config_path =
        write_update_config(&temp, None, &[("alpha", "https://example.com/alpha.git")]);

    let mut mock = MockCommandExecutor::new();
    // No `execute` expectations: repo_sync defaults to false.
    mock.expect_podman_images()
        .times(..)
        .returning(|_| Ok(create_success_output("localhost/test-builder:latest\n")));
    mock.expect_podman_build_streaming()
        .times(..)
        .returning(|_| Ok((create_success_status(), String::new())));
    mock.expect_bootc()
        .times(..)
        .returning(|_| Ok(create_success_output("bootc 1.0.0")));
    mock.expect_bootc_streaming()
        .times(..)
        .returning(|_| Ok((create_success_status(), String::new())));

    let app =
        trellis::TrellisApp::with_executor(update_cli(&config_path, None), Arc::new(mock)).unwrap();
    let result = app.run_with_user_interaction(Arc::new(
        common::mocks::MockUserInteractionScenarios::never_called(),
    ));
    assert!(result.is_ok());
}

#[test]
fn build_never_syncs_even_when_repo_sync_enabled() {
    let temp = TempDir::new().unwrap();
    let config_path = write_update_config(
        &temp,
        Some(true),
        &[("alpha", "https://example.com/alpha.git")],
    );

    let mut mock = MockCommandExecutor::new();
    // No `execute` expectations: the build command must never sync.
    mock.expect_podman_images()
        .times(..)
        .returning(|_| Ok(create_success_output("localhost/test-builder:latest\n")));
    mock.expect_podman_build_streaming()
        .times(..)
        .returning(|_| Ok((create_success_status(), String::new())));

    let build_cli = Cli {
        command: Commands::Build {
            resume: false,
            force_resume: false,
            resume_from: None,
            build_args: Default::default(),
            rootfs_args: Default::default(),
            tag_args: Default::default(),
        },
        quiet: false,
        config_path: Some(config_path),
        skip_root_check: true,
        non_interactive: true,
    };
    let app = trellis::TrellisApp::with_executor(build_cli, Arc::new(mock)).unwrap();
    let result = app.run_with_user_interaction(Arc::new(
        common::mocks::MockUserInteractionScenarios::never_called(),
    ));
    assert!(result.is_ok());
}

#[test]
fn update_sync_failure_aborts_before_build() {
    let temp = TempDir::new().unwrap();
    let config_path = write_update_config(
        &temp,
        Some(true),
        &[("alpha", "https://example.com/alpha.git")],
    );
    // "alpha" is missing on disk, so sync runs `git clone`; it fails.

    let mut mock = MockCommandExecutor::new();
    // git pull/clone fails; no podman expectations: a build attempt would
    // panic and fail the test.
    mock.expect_execute()
        .times(..)
        .returning(|_, _| Ok(create_failure_output("network unreachable")));

    let app =
        trellis::TrellisApp::with_executor(update_cli(&config_path, None), Arc::new(mock)).unwrap();
    let result = app.run_with_user_interaction(Arc::new(
        common::mocks::MockUserInteractionScenarios::never_called(),
    ));
    assert!(result.is_err(), "sync failure must abort update");
}
