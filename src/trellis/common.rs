//! Common utilities and traits shared across trellis modules.

use super::discovery::ContainerfileDiscovery;

/// Compute the image tag for a given build stage.
///
/// For multi-stage builds (group:stage format), returns "trellis-{image_prefix}-{group}-{stage}".
/// For simple stages, returns "trellis-{image_prefix}-{stage}".
/// For the final stage (when is_final is true), returns the final_tag.
///
/// # Arguments
///
/// * `stage` - Stage name, either "stage" or "group:stage" format
/// * `image_prefix` - Semantic prefix for intermediate image tags (e.g., "stage", "builder")
/// * `final_tag` - Tag to use for the final stage image
/// * `is_final` - Whether this is the final stage in the build
pub fn compute_stage_tag(
    stage: &str,
    image_prefix: &str,
    final_tag: &str,
    is_final: bool,
) -> String {
    if is_final {
        final_tag.to_string()
    } else if let Some((group, stage_name)) = ContainerfileDiscovery::parse_stage_name_option(stage)
    {
        format!("trellis-{}-{}-{}", image_prefix, group, stage_name)
    } else {
        format!("trellis-{}-{}", image_prefix, stage)
    }
}

/// Message constants for consistent user output formatting
mod messages {
    /// Error message prefix
    pub const ERROR_PREFIX: &str = "====> ERROR: ";

    /// Warning message prefix
    pub const WARNING_PREFIX: &str = "====> WARNING: ";

    /// Info message prefix
    pub const INFO_PREFIX: &str = "====> ";
}

/// Trait providing consistent messaging functionality across all trellis components.
///
/// This trait standardizes the output format for information, warning, and error messages,
/// ensuring consistent user experience across the application.
pub trait TrellisMessaging {
    /// Displays an informational message with the standard trellis prefix.
    fn msg(&self, message: &str) {
        println!("{}{message}", messages::INFO_PREFIX);
    }

    /// Displays a warning message with the standard trellis warning prefix.
    fn warning(&self, message: &str) {
        eprintln!("{}{message}", messages::WARNING_PREFIX);
    }

    /// Displays an error message with the standard trellis error prefix.
    fn error(&self, message: &str) {
        eprintln!("{}{message}", messages::ERROR_PREFIX);
    }

    /// Displays a prompt message without a newline for user input
    fn prompt(&self, message: &str) {
        eprint!("{}{message}", messages::INFO_PREFIX);
        use std::io::{self, Write};
        let _ = io::stderr().flush();
    }

    /// Writes raw subprocess stderr content to the terminal without any prefix.
    ///
    /// Unlike `error()`, this does NOT add the "====> ERROR: " prefix.
    /// Used by executor streaming methods to replay captured stderr so the
    /// user sees it in real-time while it is also retained for error enrichment.
    fn raw_stderr(&self, content: &str) {
        eprint!("{}", content);
        use std::io::{self, Write};
        let _ = io::stderr().flush();
    }
}

/// Reads a line from stdin and parses it as a yes/no response.
///
/// Returns true if the response is "y" or "yes" (case-insensitive).
/// This is the shared implementation used by both main.rs prompts and
/// RealUserInteraction in mod.rs.
///
/// # Errors
///
/// Returns an error if reading from stdin fails.
pub fn read_yes_no_response() -> anyhow::Result<bool> {
    use std::io::{self, BufRead};

    let stdin = io::stdin();
    let mut handle = stdin.lock();
    let mut input = String::new();
    handle
        .read_line(&mut input)
        .map_err(|e| anyhow::anyhow!("Failed to read user input: {}", e))?;

    let response = input.trim().to_lowercase();
    Ok(response == "y" || response == "yes")
}

/// Simple messaging utility for use in main function and other contexts
/// where a full struct with TrellisMessaging is not available.
pub struct TrellisMessager;

impl TrellisMessaging for TrellisMessager {}

impl Default for TrellisMessager {
    fn default() -> Self {
        Self::new()
    }
}

impl TrellisMessager {
    pub fn new() -> Self {
        Self
    }
}
