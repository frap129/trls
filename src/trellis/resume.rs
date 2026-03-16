//! Resume checkpoint detection, validation, and user-facing messaging.
//!
//! This module encapsulates all resume intelligence — detecting completed stages,
//! validating their freshness, and formatting both confirmations and errors.

use anyhow::{Context, Result};
use std::sync::Arc;
use std::time::SystemTime;

use super::common::compute_stage_tag;
use super::constants::resume;
use super::discovery::ContainerfileDiscovery;
use super::executor::CommandExecutor;
use crate::config::TrellisConfig;

/// A valid checkpoint from which a build can be resumed.
#[derive(Debug, Clone)]
pub struct ResumeCheckpoint {
    /// The checkpoint stage name (e.g., "base" or "core:packages")
    pub stage_name: String,
    /// Index in the stages list (0-based)
    pub stage_index: usize,
    /// The image tag for this stage
    pub image_tag: String,
    /// Stages that still need building
    pub remaining_stages: Vec<String>,
}

/// Status of checkpoint detection result.
#[derive(Debug)]
pub enum CheckpointStatus {
    /// Checkpoint is valid, safe to resume
    Safe(ResumeCheckpoint),
    /// Checkpoint exists but Containerfile changed; `Vec<StaleStage>` contains all stale stages
    Stale(ResumeCheckpoint, Vec<StaleStage>),
    /// Non-consecutive completion or other ambiguity; String = explanation
    Ambiguous(String),
    /// No completed stages found at all
    NoCheckpoint,
}

/// Error conditions when resume is not possible.
#[derive(Debug)]
pub enum ResumeError {
    /// No completed stages found
    NoCheckpoint,
    /// Checkpoint is stale (Containerfile changed since image was built)
    Stale {
        checkpoint: ResumeCheckpoint,
        stale_stages: Vec<StaleStage>,
    },
    /// Ambiguous state (gaps in completion, etc.)
    Ambiguous { reason: String },
}

/// Information about a stale stage.
#[derive(Debug, Clone)]
pub struct StaleStage {
    /// The stage name that is stale
    pub stage_name: String,
    /// Human-readable reason why the stage is stale
    pub reason: String,
}

/// Finds the resume checkpoint from completed stages.
///
/// Walks stages front-to-back, queries Podman for image existence,
/// and determines the latest consecutive completed stage as checkpoint.
///
/// # Arguments
///
/// * `stages` - List of stage names in build order
/// * `image_prefix` - Semantic prefix for intermediate image tags (e.g., "stage", "builder")
/// * `final_tag` - Tag for the final stage image
/// * `config` - `TrellisConfig` for containerfile discovery
/// * `executor` - Command executor for podman queries
///
/// # Returns
///
/// A `CheckpointStatus` indicating the state of the resume checkpoint.
///
/// # Errors
///
/// Returns an error if querying Podman for images fails or if staleness
/// checks encounter filesystem or command execution errors.
pub fn find_checkpoint(
    stages: &[String],
    image_prefix: &str,
    final_tag: &str,
    config: &TrellisConfig,
    executor: &Arc<dyn CommandExecutor>,
) -> Result<CheckpointStatus> {
    if stages.is_empty() {
        return Ok(CheckpointStatus::NoCheckpoint);
    }

    // Track which stages have images (index, stage_name, tag)
    let mut completed_stages: Vec<(usize, String, String)> = Vec::new();
    let mut first_missing_index: Option<usize> = None;

    for (i, stage) in stages.iter().enumerate() {
        let is_final = i == stages.len() - 1;
        let tag = compute_stage_tag(stage, image_prefix, final_tag, is_final);

        let image_exists = check_image_exists(&tag, executor)?;

        if image_exists {
            completed_stages.push((i, stage.clone(), tag));
        } else if first_missing_index.is_none() {
            first_missing_index = Some(i);
        }
    }

    // No completed stages at all
    if completed_stages.is_empty() {
        return Ok(CheckpointStatus::NoCheckpoint);
    }

    // Check for gaps (non-consecutive completion)
    // A gap exists when: (1) at least one stage is missing, AND (2) a later stage
    // is completed. This indicates partial/corrupted state where intermediate
    // stages were skipped or deleted.
    if let Some(missing_idx) = first_missing_index {
        let completed_after_gap = completed_stages
            .iter()
            .any(|(idx, _, _)| *idx > missing_idx);
        if completed_after_gap {
            // Find the missing stages for the error message
            let missing_stages: Vec<String> = stages
                .iter()
                .enumerate()
                .filter(|(i, _)| {
                    !completed_stages.iter().any(|(idx, _, _)| idx == i)
                        && *i < completed_stages.last().map(|(idx, _, _)| *idx).unwrap_or(0)
                })
                .map(|(_, s)| s.clone())
                .collect();

            let reason = format!(
                "Non-consecutive completion detected: stages {} are missing but later stages are completed. \
                 This may indicate a partial or corrupted build state.",
                missing_stages.join(", ")
            );
            return Ok(CheckpointStatus::Ambiguous(reason));
        }
    }

    // Find checkpoint: last stage in the longest consecutive run from the front
    let checkpoint_idx = first_missing_index
        .map(|i| i - 1)
        .unwrap_or(stages.len() - 1);
    let (_, checkpoint_stage, checkpoint_tag) = completed_stages
        .iter()
        .find(|(idx, _, _)| *idx == checkpoint_idx)
        .cloned()
        .expect("Checkpoint index must exist in completed stages");

    let remaining_stages: Vec<String> = stages.iter().skip(checkpoint_idx + 1).cloned().collect();

    let checkpoint = ResumeCheckpoint {
        stage_name: checkpoint_stage,
        stage_index: checkpoint_idx,
        image_tag: checkpoint_tag,
        remaining_stages,
    };

    // Check staleness of ALL completed stages up to and including checkpoint
    let completed_for_staleness: Vec<(String, String)> = completed_stages
        .iter()
        .filter(|(idx, _, _)| *idx <= checkpoint_idx)
        .map(|(_, name, tag)| (name.clone(), tag.clone()))
        .collect();

    let stale_stages = check_staleness(&completed_for_staleness, config, executor)?;

    if stale_stages.is_empty() {
        Ok(CheckpointStatus::Safe(checkpoint))
    } else {
        Ok(CheckpointStatus::Stale(checkpoint, stale_stages))
    }
}

/// Finds the best-effort checkpoint when --force-resume is used.
///
/// Walks stages back-to-front and finds the latest stage with a completed image,
/// regardless of gaps in completion. Unlike `find_checkpoint`, this skips
/// staleness checks (no `config` needed) since force-resume explicitly bypasses safety.
///
/// # Arguments
///
/// * `stages` - List of stage names in build order
/// * `image_prefix` - Semantic prefix for intermediate image tags (e.g., "stage", "builder")
/// * `final_tag` - Tag for the final stage image
/// * `executor` - Command executor for podman queries
///
/// # Returns
///
/// `Some(ResumeCheckpoint)` if any completed stage is found, `None` otherwise.
///
/// # Errors
///
/// Returns an error if querying Podman for images fails.
pub fn find_best_effort_checkpoint(
    stages: &[String],
    image_prefix: &str,
    final_tag: &str,
    executor: &Arc<dyn CommandExecutor>,
) -> Result<Option<ResumeCheckpoint>> {
    if stages.is_empty() {
        return Ok(None);
    }

    // Walk stages back-to-front to find the latest completed stage
    for i in (0..stages.len()).rev() {
        let stage = &stages[i];
        let is_final = i == stages.len() - 1;
        let tag = compute_stage_tag(stage, image_prefix, final_tag, is_final);

        if check_image_exists(&tag, executor)? {
            let remaining_stages: Vec<String> = stages.iter().skip(i + 1).cloned().collect();

            return Ok(Some(ResumeCheckpoint {
                stage_name: stage.clone(),
                stage_index: i,
                image_tag: tag,
                remaining_stages,
            }));
        }
    }

    Ok(None)
}

/// Finds a resume checkpoint from a specific named stage.
///
/// Unlike `find_checkpoint` which auto-detects the latest consecutive stage,
/// this function targets a specific stage by name for --resume-from functionality.
///
/// # Arguments
///
/// * `target_stage` - The stage name to resume from (e.g., "base" or "core:packages")
/// * `stages` - List of stage names in build order
/// * `image_prefix` - Semantic prefix for intermediate image tags (e.g., "stage", "builder")
/// * `final_tag` - Tag for the final stage image
/// * `config` - `TrellisConfig` for containerfile discovery
/// * `executor` - Command executor for podman queries
///
/// # Returns
///
/// A `CheckpointStatus` indicating the state of the targeted checkpoint.
///
/// # Errors
///
/// Returns an error if the target stage is not found in the stages list,
/// or if the target stage has no built image.
pub fn find_checkpoint_from_stage(
    target_stage: &str,
    stages: &[String],
    image_prefix: &str,
    final_tag: &str,
    config: &TrellisConfig,
    executor: &Arc<dyn CommandExecutor>,
) -> Result<CheckpointStatus> {
    // Find target_stage in stages by name
    // Support both "stage" and "group:stage" formats
    let stage_index = stages
        .iter()
        .position(|s| {
            // Exact match
            s == target_stage ||
            // Match group:stage format against just the stage part
            ContainerfileDiscovery::parse_stage_name_option(s)
                .map(|(_, stage_name)| stage_name == target_stage)
                .unwrap_or(false) ||
            // Match just stage name against group:stage input
            ContainerfileDiscovery::parse_stage_name_option(target_stage)
                .map(|(_, stage_name)| s == &stage_name || s == target_stage)
                .unwrap_or(false)
        })
        .ok_or_else(|| {
            anyhow::anyhow!(
                "{}",
                resume::RESUME_FROM_STAGE_NOT_FOUND.replace("{}", target_stage)
            )
        })?;

    let stage = &stages[stage_index];
    let is_final = stage_index == stages.len() - 1;
    let tag = compute_stage_tag(stage, image_prefix, final_tag, is_final);

    // Check if the image exists
    if !check_image_exists(&tag, executor)? {
        anyhow::bail!(
            "{}",
            resume::RESUME_FROM_NO_IMAGE.replace("{}", target_stage)
        );
    }

    // Build remaining stages
    let remaining_stages: Vec<String> = stages.iter().skip(stage_index + 1).cloned().collect();

    let checkpoint = ResumeCheckpoint {
        stage_name: stage.clone(),
        stage_index,
        image_tag: tag.clone(),
        remaining_stages,
    };

    // Check staleness of the target stage
    let completed_for_staleness = vec![(stage.clone(), tag)];
    let stale_stages = check_staleness(&completed_for_staleness, config, executor)?;

    if stale_stages.is_empty() {
        Ok(CheckpointStatus::Safe(checkpoint))
    } else {
        Ok(CheckpointStatus::Stale(checkpoint, stale_stages))
    }
}

/// Checks staleness of all completed stages.
///
/// Validates the full chain of completed stages, not just the checkpoint stage,
/// because the checkpoint depends on the full chain being trustworthy.
///
/// # Arguments
///
/// * `completed_stages` - Vec of (stage_name, image_tag) for all completed stages
/// * `config` - `TrellisConfig` for containerfile discovery
/// * `executor` - Command executor for podman inspect queries
///
/// # Returns
///
/// A list of stale stages (empty if all stages are fresh).
///
/// # Errors
///
/// Returns an error if Podman commands fail to execute.
pub fn check_staleness(
    completed_stages: &[(String, String)],
    config: &TrellisConfig,
    executor: &Arc<dyn CommandExecutor>,
) -> Result<Vec<StaleStage>> {
    let mut stale_stages = Vec::new();
    let discovery = ContainerfileDiscovery::new(config);

    for (stage_name, image_tag) in completed_stages {
        // Parse stage name to get the containerfile group
        let (group, _stage) = ContainerfileDiscovery::parse_stage_name(stage_name);

        // Find the containerfile for this stage
        let containerfile_path = match discovery.find_containerfile(&group) {
            Ok(path) => path,
            Err(_) => {
                // If containerfile is missing, it's definitely stale
                stale_stages.push(StaleStage {
                    stage_name: stage_name.clone(),
                    reason: format!("Containerfile for '{}' no longer exists", group),
                });
                continue;
            }
        };

        // Get Containerfile mtime
        let containerfile_mtime = match std::fs::metadata(&containerfile_path) {
            Ok(meta) => match meta.modified() {
                Ok(mtime) => mtime,
                Err(e) => {
                    stale_stages.push(StaleStage {
                        stage_name: stage_name.clone(),
                        reason: format!("Cannot read Containerfile modification time: {}", e),
                    });
                    continue;
                }
            },
            Err(e) => {
                stale_stages.push(StaleStage {
                    stage_name: stage_name.clone(),
                    reason: format!("Cannot access Containerfile: {}", e),
                });
                continue;
            }
        };

        // Query image creation time
        let image_created = match get_image_created_time(image_tag, executor) {
            Ok(time) => time,
            Err(e) => {
                stale_stages.push(StaleStage {
                    stage_name: stage_name.clone(),
                    reason: format!("Cannot query image creation time: {}", e),
                });
                continue;
            }
        };

        // Compare: if Containerfile is newer than image, it's stale
        if containerfile_mtime > image_created {
            stale_stages.push(StaleStage {
                stage_name: stage_name.clone(),
                reason: format!(
                    "Containerfile '{}' has been modified since image was built",
                    containerfile_path.display()
                ),
            });
        }
    }

    Ok(stale_stages)
}

/// Checks if an image exists in Podman.
///
/// # Returns
///
/// * `Ok(true)` if the image exists
/// * `Ok(false)` if the image does not exist (podman succeeded but found no matching images)
/// * `Err` if podman command failed (permission denied, podman not installed, etc.)
fn check_image_exists(tag: &str, executor: &Arc<dyn CommandExecutor>) -> Result<bool> {
    let args = vec![
        "--filter".to_string(),
        format!(
            "label={}=true",
            super::constants::labels::TRELLIS_MANAGED_KEY
        ),
        "--filter".to_string(),
        format!("reference=localhost/{}", tag),
        "--format".to_string(),
        "{{.ID}}".to_string(),
    ];

    let output = executor
        .podman_images(&args)
        .context("Failed to query podman images")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("podman images failed for tag '{}': {}", tag, stderr.trim());
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(!stdout.trim().is_empty())
}

/// Gets the creation time of an image from Podman.
fn get_image_created_time(tag: &str, executor: &Arc<dyn CommandExecutor>) -> Result<SystemTime> {
    let args = vec![
        "inspect".to_string(),
        "--format".to_string(),
        "{{.Created}}".to_string(),
        format!("localhost/{}", tag),
    ];

    let output = executor
        .execute("podman", &args)
        .context("Failed to inspect image")?;

    if !output.status.success() {
        anyhow::bail!("podman inspect failed for image: {}", tag);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let created_str = stdout.trim();

    // Parse the RFC 3339 timestamp from podman inspect
    // Format: "2024-01-15T10:30:00.123456789Z" or similar
    parse_rfc3339_timestamp(created_str)
}

/// Parses an RFC 3339 timestamp string into SystemTime.
fn parse_rfc3339_timestamp(timestamp: &str) -> Result<SystemTime> {
    use chrono::{DateTime, Utc};

    // Clean up common podman timestamp formats to standard RFC 3339
    let cleaned = timestamp
        .trim()
        .replace(" +0000 UTC", "Z")
        .replace(" UTC", "Z")
        .replace(' ', "T"); // Handle space separator between date and time

    // Parse using chrono's RFC 3339 parser
    let datetime = DateTime::parse_from_rfc3339(&cleaned)
        .or_else(|_| {
            // Try parsing without timezone for timestamps like "2024-01-15T10:30:00"
            let with_z = if cleaned.ends_with('Z') {
                cleaned.clone()
            } else {
                format!("{}Z", cleaned)
            };
            DateTime::parse_from_rfc3339(&with_z)
        })
        .with_context(|| format!("Failed to parse timestamp: {}", timestamp))?;

    // Convert to SystemTime
    let utc: DateTime<Utc> = datetime.into();
    Ok(utc.into())
}

/// Formats a confirmation message for a safe resume checkpoint.
///
/// Shows the selected stage and why it is considered trustworthy before continuing.
#[must_use]
pub fn format_resume_confirmation(checkpoint: &ResumeCheckpoint, total_stages: usize) -> String {
    let completed = checkpoint.stage_index + 1;
    let remaining_list = if checkpoint.remaining_stages.is_empty() {
        "none (build was complete)".to_string()
    } else {
        checkpoint.remaining_stages.join(" -> ")
    };

    format!(
        "{}: stage '{}' ({}/{} stages completed)\n\
         Trust basis: all completed stages have valid Trellis-managed images with up-to-date Containerfiles\n\
         Next: building {}",
        resume::CHECKPOINT_FOUND,
        checkpoint.stage_name,
        completed,
        total_stages,
        remaining_list
    )
}

/// Formats an error message for resume failures.
///
/// Includes actionable next steps with exact retry commands.
#[must_use]
pub fn format_resume_error(error: &ResumeError) -> String {
    match error {
        ResumeError::NoCheckpoint => {
            format!(
                "{}\nRun 'trls build' without --resume to start a fresh build.",
                resume::NO_CHECKPOINT
            )
        }
        ResumeError::Stale {
            checkpoint,
            stale_stages,
        } => {
            let main_blocker = &stale_stages[0];
            let mut msg = format!(
                "{}: {}\nCheckpoint '{}' is no longer trusted.",
                resume::STALE_CHECKPOINT,
                main_blocker.reason,
                checkpoint.stage_name
            );

            // List secondary stale stages briefly if any
            if stale_stages.len() > 1 {
                let secondary: Vec<&str> = stale_stages
                    .iter()
                    .skip(1)
                    .map(|s| s.stage_name.as_str())
                    .collect();
                msg.push_str(&format!("\nAdditionally stale: {}", secondary.join(", ")));
            }

            msg.push_str(&format!(
                "\n{} to continue anyway:\n  trls build --resume --force-resume\n{}",
                resume::FORCE_RESUME_HINT,
                resume::RESUME_FROM_HINT
            ));

            msg
        }
        ResumeError::Ambiguous { reason } => {
            format!(
                "{}: {}\nRun 'trls build' for a clean build, or {}:\n  trls build --resume --force-resume\n{}",
                resume::AMBIGUOUS_STATE,
                reason,
                resume::FORCE_RESUME_HINT,
                resume::RESUME_FROM_HINT
            )
        }
    }
}

/// Formats a warning message for force-resume with risk disclosure.
///
/// Shows the checkpoint and risks before honoring the override.
#[must_use]
pub fn format_force_resume_warning(checkpoint: &ResumeCheckpoint, risks: &[String]) -> String {
    let risks_list = if risks.is_empty() {
        "unknown state".to_string()
    } else {
        risks.join("; ")
    };

    format!(
        "{}: Forcing resume from '{}' despite: {}\nProceeding with build...",
        resume::UNSAFE_OVERRIDE,
        checkpoint.stage_name,
        risks_list
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_rfc3339_timestamp() {
        let result = parse_rfc3339_timestamp("2024-01-15T10:30:00Z");
        assert!(result.is_ok());
    }

    #[test]
    fn test_parse_rfc3339_timestamp_with_nanos() {
        let result = parse_rfc3339_timestamp("2024-01-15T10:30:00.123456789Z");
        assert!(result.is_ok());
    }

    #[test]
    fn test_parse_rfc3339_timestamp_with_utc_suffix() {
        let result = parse_rfc3339_timestamp("2024-01-15 10:30:00.123456789 +0000 UTC");
        assert!(result.is_ok());
    }
}
