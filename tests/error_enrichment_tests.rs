//! Error enrichment tests for user-facing error messages.
//!
//! This module verifies that the `enrich_error` function produces correct
//! error messages with actionable suggestions and preserves the original stderr.

use trellis::trellis::errors::enrich_error;

// ============================================================================
// Pattern-specific tests
// ============================================================================

#[test]
fn test_image_not_found_pattern() {
    let stderr = "Error: image not known";
    let result = enrich_error("podman build", stderr);

    assert!(
        result.contains("[trls error] Image not found"),
        "Should contain image not found message, got: {result}"
    );
    assert!(
        result.contains("Check the image name"),
        "Should contain suggestion, got: {result}"
    );
}

#[test]
fn test_canonical_name_pattern() {
    let stderr = "Error: repository name must be canonical";
    let result = enrich_error("podman build", stderr);

    // Same enrichment as image not found
    assert!(
        result.contains("[trls error] Image not found"),
        "Should contain image not found message, got: {result}"
    );
    assert!(
        result.contains("Check the image name"),
        "Should contain suggestion, got: {result}"
    );
}

#[test]
fn test_permission_denied_pattern() {
    let stderr = "Error: permission denied writing to /var/lib/containers";
    let result = enrich_error("podman run", stderr);

    assert!(
        result.contains("[trls error] Permission denied"),
        "Should contain permission denied message, got: {result}"
    );
    assert!(
        result.contains("elevated privileges"),
        "Should suggest elevated privileges, got: {result}"
    );
}

#[test]
fn test_eperm_pattern() {
    let stderr = "syscall failed: EPERM";
    let result = enrich_error("podman build", stderr);

    // Same enrichment as permission denied
    assert!(
        result.contains("[trls error] Permission denied"),
        "Should contain permission denied message, got: {result}"
    );
    assert!(
        result.contains("elevated privileges"),
        "Should suggest elevated privileges, got: {result}"
    );
}

#[test]
fn test_daemon_not_running_pattern() {
    let stderr =
        "Error: unable to connect: dial unix /run/podman/podman.sock: no such file or directory";
    let result = enrich_error("podman build", stderr);

    assert!(
        result.contains("[trls error] Podman service not running"),
        "Should contain podman service not running message, got: {result}"
    );
    assert!(
        result.contains("systemctl start podman"),
        "Should suggest starting podman service, got: {result}"
    );
}

#[test]
fn test_disk_space_pattern() {
    let stderr = "write /var/tmp/container-layer: no space left on device";
    let result = enrich_error("podman build", stderr);

    assert!(
        result.contains("[trls error] Disk space exhausted"),
        "Should contain disk space exhausted message, got: {result}"
    );
    assert!(
        result.contains("trls clean"),
        "Should suggest trls clean, got: {result}"
    );
}

#[test]
fn test_generic_fallback() {
    let stderr = "some completely unknown error that doesn't match any pattern";
    let result = enrich_error("podman build", stderr);

    assert!(
        result.contains("[trls error] podman build failed"),
        "Should include command name in fallback, got: {result}"
    );
    assert!(
        result.contains("Check the raw output below"),
        "Should suggest checking raw output, got: {result}"
    );
}

// ============================================================================
// Cross-cutting tests
// ============================================================================

#[test]
fn test_raw_stderr_always_preserved() {
    // Test that raw stderr is preserved for ALL patterns
    let test_cases = [
        ("image not known", "podman build"),
        ("repository name must be canonical", "podman build"),
        ("permission denied", "podman run"),
        ("EPERM", "podman build"),
        ("podman.sock: no such file or directory", "podman images"),
        ("no space left on device", "podman build"),
        ("some unknown error", "podman build"),
    ];

    for (stderr, command) in test_cases {
        let result = enrich_error(command, stderr);
        assert!(
            result.contains(stderr),
            "Raw stderr should be preserved for '{stderr}', got: {result}"
        );
    }
}

#[test]
fn test_format_matches_spec() {
    // Verify output format: "[trls error] <what_failed>. <suggestion>.\nRaw output below:\n<stderr>"
    let stderr = "some error message";
    let result = enrich_error("podman build", stderr);

    assert!(
        result.starts_with("[trls error]"),
        "Should start with [trls error] prefix, got: {result}"
    );
    assert!(
        result.contains("Raw output below:"),
        "Should contain 'Raw output below:' separator, got: {result}"
    );
    assert!(
        result.ends_with(stderr),
        "Should end with original stderr, got: {result}"
    );
}

#[test]
fn test_multiline_stderr_preserved() {
    let stderr = "First line of error\nSecond line with details\nThird line with more context";
    let result = enrich_error("podman build", stderr);

    assert!(
        result.contains(stderr),
        "Multiline stderr should be fully preserved, got: {result}"
    );
}

#[test]
fn test_bootc_fallback() {
    // bootc commands should also get proper fallback messages
    let stderr = "unexpected bootc internal error";
    let result = enrich_error("bootc upgrade", stderr);

    assert!(
        result.contains("[trls error] bootc upgrade failed"),
        "Should include bootc command in fallback, got: {result}"
    );
}

// ============================================================================
// Empty stderr handling (inherited IO / passthrough commands)
// ============================================================================

#[test]
fn test_empty_stderr_graceful_message() {
    let result = enrich_error("podman run", "");

    assert!(
        result.contains("[trls error] podman run failed"),
        "Should contain command name in error, got: {result}"
    );
    assert!(
        result.contains("displayed directly in the terminal above"),
        "Should indicate output was displayed in terminal, got: {result}"
    );
    assert!(
        !result.contains("Raw output below:"),
        "Should NOT contain 'Raw output below:' for empty stderr, got: {result}"
    );
}

#[test]
fn test_whitespace_only_stderr_graceful_message() {
    let result = enrich_error("podman run", "   \n  \t  ");

    assert!(
        result.contains("[trls error] podman run failed"),
        "Should contain command name in error, got: {result}"
    );
    assert!(
        result.contains("displayed directly in the terminal above"),
        "Should indicate output was displayed in terminal, got: {result}"
    );
    assert!(
        !result.contains("Raw output below:"),
        "Should NOT contain 'Raw output below:' for whitespace-only stderr, got: {result}"
    );
}
