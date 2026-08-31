//! App-level dispatch tests for `trls repo` subcommands.

mod common;

use std::fs;
use std::sync::Arc;
use tempfile::TempDir;

use common::mocks::{create_success_output, MockCommandExecutor, MockUserInteraction};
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
                && args.len() == 3
                && args[0] == "clone"
                && args[1] == "https://example.com/alpha.git"
                && args[2] == target.to_string_lossy()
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
                && args.len() == 5
                && args[0] == "-C"
                && args[1] == expected_target.to_string_lossy()
                && args[2] == "remote"
                && args[3] == "get-url"
                && args[4] == "origin"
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
