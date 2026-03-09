//! Error enrichment for external command failures.
//!
//! This module provides error enrichment capabilities for podman and bootc
//! command failures. When an external command fails, the `enrich_error`
//! function analyzes the stderr output and produces a user-friendly error
//! message with context and actionable suggestions.
//!
//! # Error Message Format
//!
//! Enriched error messages follow this format:
//! ```text
//! [trls error] <what_failed>. <suggestion>.
//! Raw output below:
//! <stderr>
//! ```
//!
//! # Example
//!
//! ```ignore
//! let stderr = "Error: repository name must be canonical";
//! let enriched = enrich_error("podman build", stderr);
//! // Returns:
//! // [trls error] Image not found. Check the image name and ensure it exists locally or pull it first.
//! // Raw output below:
//! // Error: repository name must be canonical
//! ```

/// Enriches an error message from an external command with context and suggestions.
///
/// Analyzes the stderr output from a failed command and returns an enriched
/// error message that includes:
/// - A description of what failed
/// - An actionable suggestion for the user
/// - The original raw stderr output
///
/// # Arguments
///
/// * `command` - The command that failed (e.g., "podman build", "bootc upgrade")
/// * `stderr` - The stderr output from the failed command
///
/// # Returns
///
/// An enriched error message string with context, suggestion, and raw output.
pub fn enrich_error(command: &str, stderr: &str) -> String {
    // Handle empty or whitespace-only stderr gracefully.
    // This fires for passthrough commands where stderr was inherited
    // and the user already saw it in the terminal.
    if stderr.trim().is_empty() {
        return format!(
            "[trls error] {command} failed. Error output was displayed directly in the terminal above."
        );
    }
    let (what_failed, suggestion) = match_error_pattern(command, stderr);
    format!("[trls error] {what_failed}. {suggestion}.\nRaw output below:\n{stderr}")
}

/// Matches stderr content against known error patterns and returns a
/// (what_failed, suggestion) tuple.
///
/// Patterns are matched using simple string containment checks for reliability
/// and performance. The order of pattern checks matters - more specific
/// patterns should be checked before generic ones.
fn match_error_pattern(command: &str, stderr: &str) -> (String, String) {
    // Pattern: Image not found
    if stderr.contains("image not known") || stderr.contains("repository name must be canonical") {
        return (
            "Image not found".to_string(),
            "Check the image name and ensure it exists locally or pull it first".to_string(),
        );
    }

    // Pattern: Permission denied
    if stderr.contains("permission denied") || stderr.contains("EPERM") {
        return (
            "Permission denied".to_string(),
            "Try running with elevated privileges or check container storage permissions"
                .to_string(),
        );
    }

    // Pattern: Podman daemon/service not running
    if stderr.contains("podman.sock") && stderr.contains("no such file or directory") {
        return (
            "Podman service not running".to_string(),
            "Start the podman service with: systemctl start podman".to_string(),
        );
    }

    // Pattern: Disk space exhausted
    if stderr.contains("no space left on device") {
        return (
            "Disk space exhausted".to_string(),
            "Free disk space or run: trls clean".to_string(),
        );
    }

    // Generic fallback - include command name for context
    (
        format!("{command} failed"),
        "Check the raw output below for details".to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_image_not_known_pattern() {
        let result = enrich_error("podman build", "Error: image not known");
        assert!(result.contains("[trls error] Image not found"));
        assert!(result.contains("Check the image name"));
        assert!(result.contains("Raw output below:"));
        assert!(result.contains("image not known"));
    }

    #[test]
    fn test_repository_name_canonical_pattern() {
        let result = enrich_error("podman build", "Error: repository name must be canonical");
        assert!(result.contains("[trls error] Image not found"));
    }

    #[test]
    fn test_permission_denied_pattern() {
        let result = enrich_error("podman run", "Error: permission denied writing to /var");
        assert!(result.contains("[trls error] Permission denied"));
        assert!(result.contains("elevated privileges"));
    }

    #[test]
    fn test_eperm_pattern() {
        let result = enrich_error("podman build", "syscall failed: EPERM");
        assert!(result.contains("[trls error] Permission denied"));
    }

    #[test]
    fn test_podman_sock_pattern() {
        let result = enrich_error(
            "podman build",
            "Error: unable to connect: dial unix /run/podman/podman.sock: no such file or directory",
        );
        assert!(result.contains("[trls error] Podman service not running"));
        assert!(result.contains("systemctl start podman"));
    }

    #[test]
    fn test_disk_space_pattern() {
        let result = enrich_error("podman build", "write /var/tmp: no space left on device");
        assert!(result.contains("[trls error] Disk space exhausted"));
        assert!(result.contains("trls clean"));
    }

    #[test]
    fn test_generic_fallback_includes_command() {
        let result = enrich_error("podman build", "some unknown error");
        assert!(result.contains("[trls error] podman build failed"));
        assert!(result.contains("Check the raw output below"));
    }

    #[test]
    fn test_bootc_fallback() {
        let result = enrich_error("bootc upgrade", "unexpected internal error");
        assert!(result.contains("[trls error] bootc upgrade failed"));
    }

    #[test]
    fn test_raw_stderr_always_preserved() {
        let stderr = "This is the original\nmulti-line\nerror output";
        let result = enrich_error("podman build", stderr);
        assert!(result.contains(stderr));
    }
}
