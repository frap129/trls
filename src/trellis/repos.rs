//! Stage repository management for Containerfile sources.
//!
//! Repos are declared in `trellis.toml` as `[repos.<name>]` tables and cloned
//! into `stages_dir/<name>`. All git operations run the system `git` CLI
//! through the [`CommandExecutor`] abstraction, keeping this module testable
//! with mocked executors and free of new dependencies.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Arc;

use anyhow::{Context, Result};

use super::{common::TrellisMessaging, executor::CommandExecutor, UserInteraction};
use crate::config::{Config, RepoConfig, TrellisConfig};

/// Per-invocation git config that treats every repository as trusted
/// regardless of directory ownership. Trellis runs as root while repos live
/// under a user-owned `stages_dir`; without this, git refuses to operate in
/// the repo ("dubious ownership"). Never persisted to any gitconfig.
const GIT_OWNERSHIP_ARGS: [&str; 2] = ["-c", "safe.directory=*"];

/// Local state of a configured repo's target directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoState {
    /// Directory exists and is a git repository.
    Present,
    /// Directory exists but is not a git repository.
    Invalid,
    /// Directory does not exist.
    Missing,
}

impl RepoState {
    /// Lowercase label used by `repo list` output.
    fn as_str(self) -> &'static str {
        match self {
            RepoState::Present => "present",
            RepoState::Invalid => "invalid",
            RepoState::Missing => "missing",
        }
    }
}

/// Manages `[repos.<name>]` stage repos: add, sync, remove, and list.
pub struct RepoManager<'a> {
    config: &'a TrellisConfig,
    executor: Arc<dyn CommandExecutor>,
}

impl<'a> TrellisMessaging for RepoManager<'a> {}

impl<'a> RepoManager<'a> {
    pub fn new(config: &'a TrellisConfig, executor: Arc<dyn CommandExecutor>) -> Self {
        Self { config, executor }
    }

    /// Adds a stage repo: clones (or adopts) into `stages_dir/<name>` and
    /// records `[repos.<name>]` in the config file.
    ///
    /// The duplicate-name check runs before any directory checks or cloning,
    /// and the config write happens only after a successful clone/adoption.
    pub fn add(&self, url: &str, name: Option<&str>) -> Result<()> {
        let name = match name {
            Some(explicit) => {
                validate_repo_name(explicit)?;
                explicit.to_string()
            }
            None => {
                let derived = derive_repo_name(url);
                validate_repo_name(&derived).map_err(|_| {
                    anyhow::anyhow!(
                        "Could not derive a valid repo name from URL '{url}'; pass --name"
                    )
                })?;
                derived
            }
        };

        if self.config.repos.contains_key(&name) {
            anyhow::bail!("Repo '{name}' is already configured");
        }

        let path = self.repo_path(&name);
        match self.repo_state(&name)? {
            RepoState::Missing => {
                self.msg(&format!("Cloning '{url}' into '{}'", path.display()));
                self.clone_repo(&name, url)?;
            }
            RepoState::Present => {
                if self.origin_url(&name).as_deref() != Some(url) {
                    anyhow::bail!(
                        "Target directory '{}' exists but is not a clone of '{url}'",
                        path.display()
                    );
                }
                self.msg(&format!("Reusing existing clone at '{}'", path.display()));
            }
            RepoState::Invalid => {
                anyhow::bail!(
                    "Target directory '{}' exists but is not a git repo",
                    path.display()
                );
            }
        }

        let url_owned = url.to_string();
        self.update_config_file(|repos| {
            repos.insert(name.clone(), RepoConfig { url: url_owned });
        })?;

        self.msg(&format!("Repo '{name}' added"));
        Ok(())
    }

    /// Syncs every configured repo: clones when missing on disk, otherwise
    /// `git pull --ff-only`. Present-but-invalid directories are not
    /// pre-checked; `git pull` fails and surfaces through the same per-repo
    /// failure collection. All repos are attempted in alphabetical order and
    /// failures are reported together at the end.
    pub fn sync_all(&self) -> Result<()> {
        if self.config.repos.is_empty() {
            self.msg("No repos configured, nothing to sync");
            return Ok(());
        }

        let mut failures = Vec::new();
        for (name, repo) in &self.config.repos {
            let result = if self.repo_path(name).exists() {
                self.pull_repo(name)
            } else {
                self.clone_repo(name, &repo.url)
            };
            if let Err(error) = result {
                failures.push(format!("Failed to sync repo '{name}': {error}"));
                self.warning(&format!("Failed to sync repo '{name}': {error}"));
            }
        }

        if failures.is_empty() {
            return Ok(());
        }
        anyhow::bail!(
            "Failed to sync {} of {} repo(s):\n{}",
            failures.len(),
            self.config.repos.len(),
            failures.join("\n")
        );
    }

    /// Removes a repo entry from the config, then offers to delete the cloned
    /// directory — but only when it is a git repo whose origin matches the
    /// recorded URL; otherwise the directory is left in place with a warning.
    pub fn remove(&self, name: &str, user_interaction: &dyn UserInteraction) -> Result<()> {
        let url = self
            .config
            .repos
            .get(name)
            .ok_or_else(|| anyhow::anyhow!("Repo '{name}' is not configured"))?
            .url
            .clone();

        self.update_config_file(|repos| {
            repos.remove(name);
        })?;
        self.msg(&format!("Repo '{name}' removed from config"));

        let path = self.repo_path(name);
        if !path.exists() {
            return Ok(());
        }

        if self.repo_state(name)? != RepoState::Present
            || self.origin_url(name).as_deref() != Some(url.as_str())
        {
            self.warning(&format!(
                "Directory '{}' is not a clone of '{url}', leaving it in place",
                path.display()
            ));
            return Ok(());
        }

        if user_interaction.prompt_yes_no(&format!(
            "Delete cloned directory at '{}'? [y/N]: ",
            path.display()
        ))? {
            fs::remove_dir_all(&path)
                .with_context(|| format!("Failed to delete directory '{}'", path.display()))?;
            self.msg(&format!("Deleted '{}'", path.display()));
        } else {
            self.msg(&format!("Kept directory '{}'", path.display()));
        }
        Ok(())
    }

    /// Lists configured repos and their local state. Read-only: no fetch,
    /// no network. Git introspection failures degrade to omitted branch info.
    pub fn list(&self) -> Result<()> {
        if self.config.repos.is_empty() {
            self.msg("No repos configured");
            return Ok(());
        }

        for (name, repo) in &self.config.repos {
            let path = self.repo_path(name);
            let state = self.repo_state(name)?;

            let mut entry = format!("{name}: {}", state.as_str());
            if state == RepoState::Present {
                if let Some(branch) = self.current_branch(name) {
                    entry.push_str(&format!(" (branch: {branch}"));
                    if let Some(summary) = self.ahead_behind(name) {
                        entry.push_str(&format!(", {summary}"));
                    }
                    entry.push(')');
                }
            }

            self.msg(&entry);
            self.msg(&format!("  path: {}", path.display()));
            self.msg(&format!("  url: {}", repo.url));
        }
        Ok(())
    }

    /// Best-effort current branch via `git rev-parse --abbrev-ref HEAD`.
    fn current_branch(&self, repo_name: &str) -> Option<String> {
        let output = self
            .git_at(repo_name, &["rev-parse", "--abbrev-ref", "HEAD"])
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let branch = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (!branch.is_empty()).then_some(branch)
    }

    /// Best-effort ahead/behind summary from the first line of
    /// `git status -sb` (porcelain v1 header is locale-independent).
    fn ahead_behind(&self, repo_name: &str) -> Option<String> {
        let output = self.git_at(repo_name, &["status", "-sb"]).ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let first_line = stdout.lines().next()?;
        parse_ahead_behind(first_line)
    }

    /// `git -C <stages_dir/<repo_name>> pull --ff-only`.
    fn pull_repo(&self, repo_name: &str) -> Result<()> {
        let output = self
            .git_at(repo_name, &["pull", "--ff-only"])
            .with_context(|| format!("Failed to execute git pull for repo '{repo_name}'"))?;
        if !output.status.success() {
            return Err(Self::git_command_error(&output, "pull"));
        }
        Ok(())
    }

    /// Target directory for a repo: `stages_dir/<name>`.
    fn repo_path(&self, name: &str) -> PathBuf {
        self.config.stages_dir.join(name)
    }

    /// Classifies a repo's local state using only the filesystem:
    /// missing directory, `.git` entry present, or something else.
    fn repo_state(&self, repo_name: &str) -> Result<RepoState> {
        let path = self.repo_path(repo_name);
        if !path.exists() {
            return Ok(RepoState::Missing);
        }
        if path.join(".git").exists() {
            Ok(RepoState::Present)
        } else {
            Ok(RepoState::Invalid)
        }
    }

    /// Runs `git -c safe.directory=* -C <stages_dir/<repo_name>> <args...>`.
    fn git_at(&self, repo_name: &str, args: &[&str]) -> Result<Output> {
        let path = self.repo_path(repo_name);
        let path_str = path.to_string_lossy().to_string();
        let mut full_args: Vec<String> = GIT_OWNERSHIP_ARGS
            .iter()
            .map(|arg| arg.to_string())
            .collect();
        full_args.extend(["-C".to_string(), path_str]);
        full_args.extend(args.iter().map(|arg| arg.to_string()));
        self.executor.execute("git", &full_args)
    }

    /// The repo's `origin` remote URL, if git can resolve it.
    fn origin_url(&self, repo_name: &str) -> Option<String> {
        let output = self
            .git_at(repo_name, &["remote", "get-url", "origin"])
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let url = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (!url.is_empty()).then_some(url)
    }

    /// Clones `url` into `stages_dir/<repo_name>`
    /// (`git -c safe.directory=* clone <url> <path>`).
    fn clone_repo(&self, repo_name: &str, url: &str) -> Result<()> {
        let target = self.repo_path(repo_name);
        let args: Vec<String> = GIT_OWNERSHIP_ARGS
            .iter()
            .map(|arg| arg.to_string())
            .chain([
                "clone".to_string(),
                url.to_string(),
                target.to_string_lossy().to_string(),
            ])
            .collect();
        let output = self
            .executor
            .execute("git", &args)
            .with_context(|| format!("Failed to execute git clone for repo '{repo_name}'"))?;
        if !output.status.success() {
            return Err(Self::git_command_error(&output, "clone"));
        }
        Ok(())
    }

    /// Reloads the raw file config from `config_path`, mutates its `repos`
    /// map, and writes the whole config back.
    ///
    /// Full reserialize: existing comments and formatting are lost (accepted
    /// trade-off). Errors when the config file does not exist; trellis never
    /// creates parent directories.
    fn update_config_file(
        &self,
        mutate: impl FnOnce(&mut BTreeMap<String, RepoConfig>),
    ) -> Result<()> {
        let path = &self.config.config_path;
        if !path.exists() {
            anyhow::bail!(
                "Config file not found at {}. Create the config file first (see trellis.toml.example), then retry",
                path.display()
            );
        }
        let content = fs::read_to_string(path)
            .with_context(|| format!("Failed to read config file: {}", path.display()))?;
        let mut file_config: Config = toml::from_str(&content)
            .with_context(|| format!("Failed to parse config file: {}", path.display()))?;
        let mut repos = file_config.repos.take().unwrap_or_default();
        mutate(&mut repos);
        // An empty map would serialize as a bare `[repos]` table; drop it.
        if repos.is_empty() {
            file_config.repos = None;
        } else {
            file_config.repos = Some(repos);
        }
        let serialized = toml::to_string(&file_config)
            .with_context(|| format!("Failed to serialize config for {}", path.display()))?;
        fs::write(path, serialized)
            .with_context(|| format!("Failed to write config file: {}", path.display()))
    }

    /// Turns a failed git [`Output`] into an error carrying git's own message
    /// (stderr preferred, stdout as fallback).
    fn git_command_error(output: &Output, command: &str) -> anyhow::Error {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if stderr.is_empty() { stdout } else { stderr };
        let detail = if detail.is_empty() {
            "(no output)".to_string()
        } else {
            detail
        };
        anyhow::anyhow!("git {command} failed: {detail}")
    }
}

/// Derives a repo name from a git URL: the last path segment after the final
/// `/` or `:`, with a trailing `.git` stripped.
///
/// Examples: `https://github.com/foo/bar.git` and
/// `git@github.com:foo/bar.git` both derive `bar`.
fn derive_repo_name(url: &str) -> String {
    let base = url
        .rsplit(['/', ':'])
        .find(|segment| !segment.is_empty())
        .unwrap_or("");
    base.strip_suffix(".git").unwrap_or(base).to_string()
}

/// Extracts the bracketed summary from the first line of `git status -sb`
/// (e.g. `## main...origin/main [ahead 1, behind 2]` → `ahead 1, behind 2`).
/// Lines without a bracketed summary (no upstream) yield `None`.
fn parse_ahead_behind(status_line: &str) -> Option<String> {
    let start = status_line.find('[')?;
    let rest = &status_line[start + 1..];
    let end = rest.find(']')?;
    let summary = rest[..end].trim();
    (!summary.is_empty()).then(|| summary.to_string())
}

/// Rejects empty names, names containing `/`, and the path segments `.`/`..`.
fn validate_repo_name(name: &str) -> Result<()> {
    if name.is_empty() {
        anyhow::bail!("Repo name cannot be empty");
    }
    if name.contains('/') {
        anyhow::bail!("Invalid repo name '{name}': must not contain '/'");
    }
    if name == "." || name == ".." {
        anyhow::bail!("Invalid repo name '{name}'");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use tempfile::TempDir;

    #[test]
    fn derive_repo_name_handles_url_variants() {
        assert_eq!(derive_repo_name("https://github.com/foo/bar.git"), "bar");
        assert_eq!(derive_repo_name("https://github.com/foo/bar"), "bar");
        assert_eq!(derive_repo_name("git@github.com:foo/bar.git"), "bar");
        assert_eq!(derive_repo_name("git@github.com:foo/bar"), "bar");
        assert_eq!(
            derive_repo_name("https://gitlab.com/group/sub/repo.git"),
            "repo"
        );
        assert_eq!(derive_repo_name("plainname"), "plainname");
    }

    #[test]
    fn derive_repo_name_strips_only_trailing_git_suffix() {
        assert_eq!(
            derive_repo_name("https://github.com/foo/bar.github.io.git"),
            "bar.github.io"
        );
        assert_eq!(derive_repo_name("https://github.com/foo/.git"), "");
        assert_eq!(derive_repo_name(""), "");
    }

    #[test]
    fn validate_repo_name_accepts_valid_names() {
        assert!(validate_repo_name("trellis").is_ok());
        assert!(validate_repo_name("my-stages_2").is_ok());
    }

    #[test]
    fn validate_repo_name_rejects_unsafe_names() {
        assert!(validate_repo_name("").is_err());
        assert!(validate_repo_name("foo/bar").is_err());
        assert!(validate_repo_name(".").is_err());
        assert!(validate_repo_name("..").is_err());
    }

    #[test]
    fn repo_state_classifies_missing_invalid_present() {
        let temp = TempDir::new().unwrap();
        let stages = temp.path().join("stages");
        fs::create_dir_all(stages.join("invalid-dir")).unwrap();
        fs::create_dir_all(stages.join("present-dir").join(".git")).unwrap();

        let config = create_test_trellis_config(&stages);

        let manager = RepoManager::new(
            &config,
            Arc::new(super::super::executor::RealCommandExecutor::new()),
        );

        assert_eq!(
            manager.repo_state("present-dir").unwrap(),
            RepoState::Present
        );
        assert_eq!(
            manager.repo_state("invalid-dir").unwrap(),
            RepoState::Invalid
        );
        assert_eq!(manager.repo_state("absent").unwrap(), RepoState::Missing);
    }

    #[test]
    fn parse_ahead_behind_handles_status_variants() {
        assert_eq!(
            parse_ahead_behind("## main...origin/main [ahead 1, behind 2]"),
            Some("ahead 1, behind 2".to_string())
        );
        assert_eq!(
            parse_ahead_behind("## main...origin/main [ahead 3]"),
            Some("ahead 3".to_string())
        );
        assert_eq!(parse_ahead_behind("## main...origin/main"), None);
        assert_eq!(parse_ahead_behind("## main"), None);
        assert_eq!(parse_ahead_behind(""), None);
    }

    /// Builds a minimal `TrellisConfig` rooted at `stages` for state tests.
    fn create_test_trellis_config(stages: &Path) -> TrellisConfig {
        TrellisConfig {
            builder_stages: vec![],
            builder_tag: "test-builder".to_string(),
            podman_build_cache: false,
            auto_clean: false,
            pacman_cache: None,
            aur_cache: None,
            stages_dir: stages.to_path_buf(),
            rootfs_stages: vec![],
            rootfs_base: "scratch".to_string(),
            extra_contexts: vec![],
            extra_mounts: vec![],
            rootfs_tag: "test-rootfs".to_string(),
            hooks_dir: None,
            quiet: false,
            non_interactive: false,
            dry_run: false,
            resume: false,
            force_resume: false,
            resume_from: None,
            update_command: false,
            repos: BTreeMap::new(),
            repo_sync: false,
            config_path: PathBuf::new(),
        }
    }
}
