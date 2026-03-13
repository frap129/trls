//! Configuration merge utilities with consistent precedence: CLI > Config File > Default.
//!
//! All merge functions follow the same precedence pattern:
//! 1. CLI value (highest) — if provided/non-empty
//! 2. Config file value (medium) — if provided/non-empty
//! 3. Default value (lowest) — fallback
//!
//! Different functions exist for different type semantics:
//! - `merge_vec_*`: Vectors use "non-empty" as presence signal
//! - `merge_optional_string`: Options that must return a value use `unwrap_or(default)`
//! - `merge_option_config`: Options that may remain None chain with `or(default)`
//! - `BoolMerger::merge`: Booleans use Option for CLI presence detection

use std::path::PathBuf;

/// Merges `Vec<String>` configuration values with CLI precedence.
///
/// For vectors, CLI values take precedence if non-empty, otherwise use file values,
/// falling back to default (empty vector).
///
/// # Arguments
///
/// * `cli` - Value from CLI arguments (highest precedence)
/// * `file` - Value from configuration file (medium precedence)
/// * `default` - Default value (lowest precedence)
pub fn merge_vec_config(cli: &[String], file: &[String], default: Vec<String>) -> Vec<String> {
    if !cli.is_empty() {
        cli.to_vec()
    } else if !file.is_empty() {
        file.to_vec()
    } else {
        default
    }
}

/// Merges `Vec<PathBuf>` configuration values with CLI precedence.
///
/// Similar to `merge_vec_config` but for PathBuf vectors.
///
/// # Arguments
///
/// * `cli` - Value from CLI arguments (highest precedence)
/// * `file` - Value from configuration file (medium precedence)
/// * `default` - Default value (lowest precedence)
pub fn merge_vec_pathbuf_config(
    cli: &[PathBuf],
    file: &[PathBuf],
    default: Vec<PathBuf>,
) -> Vec<PathBuf> {
    if !cli.is_empty() {
        cli.to_vec()
    } else if !file.is_empty() {
        file.to_vec()
    } else {
        default
    }
}

/// Merger implementation for String fields with default values.
///
/// Uses presence-based merge: CLI value takes precedence if Some,
/// otherwise use file value, falling back to default.
/// This replaces the old value-comparison approach to fix OPS-01.
pub fn merge_optional_string(
    cli_value: Option<String>,
    file_value: Option<String>,
    default_value: String,
) -> String {
    cli_value.or(file_value).unwrap_or(default_value)
}

/// Merges `Option<T>` configuration values with CLI precedence.
///
/// For optional fields, CLI values take precedence if Some,
/// otherwise use file values (which may also be None).
///
/// # Arguments
///
/// * `cli` - Value from CLI arguments (highest precedence)
/// * `file` - Value from configuration file (medium precedence)
/// * `default` - Default value (lowest precedence)
pub fn merge_option_config<T: Clone>(
    cli: &Option<T>,
    file: &Option<T>,
    default: Option<T>,
) -> Option<T> {
    cli.clone().or_else(|| file.clone()).or(default)
}

/// Merger implementation for boolean fields with `Option<bool>` CLI values.
///
/// For booleans, CLI values take precedence if Some,
/// otherwise use file values, falling back to default.
pub struct BoolMerger;

impl BoolMerger {
    pub fn merge(cli_value: Option<bool>, file_value: Option<bool>, default_value: bool) -> bool {
        cli_value.or(file_value).unwrap_or(default_value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vec_string_merger() {
        // CLI value takes precedence when non-empty
        let result = merge_vec_config(
            &["cli".to_string()],
            &["file".to_string()],
            vec!["default".to_string()],
        );
        assert_eq!(result, vec!["cli"]);

        // File value used when CLI is empty
        let result = merge_vec_config(&[], &["file".to_string()], vec!["default".to_string()]);
        assert_eq!(result, vec!["file"]);

        // Default used when both CLI and file are empty
        let result = merge_vec_config(&[], &[], vec!["default".to_string()]);
        assert_eq!(result, vec!["default"]);
    }

    #[test]
    fn test_merge_optional_string() {
        // CLI value takes precedence when Some
        let result = merge_optional_string(
            Some("cli_value".to_string()),
            Some("file_value".to_string()),
            "default".to_string(),
        );
        assert_eq!(result, "cli_value");

        // CLI value wins even when equal to default (presence-based)
        let result = merge_optional_string(
            Some("default".to_string()),
            Some("file_value".to_string()),
            "default".to_string(),
        );
        assert_eq!(result, "default");

        // File value used when CLI is None
        let result =
            merge_optional_string(None, Some("file_value".to_string()), "default".to_string());
        assert_eq!(result, "file_value");

        // Default used when both CLI and file are None
        let result = merge_optional_string(None, None, "default".to_string());
        assert_eq!(result, "default");
    }

    #[test]
    fn test_option_merger() {
        // CLI value takes precedence when Some
        let result = merge_option_config(&Some("cli".to_string()), &Some("file".to_string()), None);
        assert_eq!(result, Some("cli".to_string()));

        // File value used when CLI is None
        let result = merge_option_config(&None, &Some("file".to_string()), None);
        assert_eq!(result, Some("file".to_string()));

        // None when both CLI and file are None
        let result: Option<String> = merge_option_config(&None, &None, None);
        assert_eq!(result, None);
    }

    #[test]
    fn test_bool_merger() {
        // CLI value takes precedence when Some
        let result = BoolMerger::merge(Some(true), Some(false), false);
        assert!(result);

        // File value used when CLI is None
        let result = BoolMerger::merge(None, Some(true), false);
        assert!(result);

        // Default used when both CLI and file are None
        let result = BoolMerger::merge(None, None, true);
        assert!(result);
    }
}
