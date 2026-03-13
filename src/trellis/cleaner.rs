//! Image cleanup with two-tier ownership detection.
//!
//! This module implements cleanup of Trellis-managed container images with:
//! - Two-tier ownership detection (label-based and name-prefix-based)
//! - Size tracking via `VirtualSize` for cleanup reporting
//! - Safe removal without -f flag to protect in-use images
//! - Dry-run support for preview without modification
//! - Structured cleanup summary with human-readable sizes

use anyhow::{anyhow, Context, Result};
use humansize::{format_size, BINARY};
use std::collections::HashSet;
use std::sync::Arc;

use super::{common::TrellisMessaging, constants::containers, executor::CommandExecutor};
use crate::config::TrellisConfig;

/// Confidence level for image ownership detection.
#[derive(Debug, Clone, PartialEq)]
pub enum OwnershipConfidence {
    /// Has io.trellis.managed=true label
    Labeled,
    /// Matches trellis-* prefix convention (strong convention, confident removal)
    PrefixMatched,
    /// Matches configured tag but lacks label or trellis-* prefix.
    /// Reserved for future use when non-Trellis images are rebuilt with trellis-managed images.
    #[allow(dead_code)]
    ConfiguredTagOnly,
}

/// Category of Trellis artifact.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::enum_variant_names)] // Names are intentionally descriptive
pub enum ArtifactCategory {
    BuilderImage,
    StageImage,
    FinalImage,
}

/// An artifact that was removed during cleanup.
#[derive(Debug, Clone)]
pub struct CleanedArtifact {
    /// Image name (retained for API completeness and Debug output)
    #[allow(dead_code)]
    pub name: String,
    pub size_bytes: u64,
    pub category: ArtifactCategory,
    /// Confidence level used to identify this artifact (retained for API completeness)
    #[allow(dead_code)]
    pub confidence: OwnershipConfidence,
}

/// An artifact skipped because it is in use.
#[derive(Debug, Clone)]
pub struct SkippedArtifact {
    /// Image name
    pub name: String,
    /// Size in bytes (retained for API completeness)
    #[allow(dead_code)]
    pub size_bytes: u64,
    /// Reason for skipping (retained for API completeness)
    #[allow(dead_code)]
    pub reason: String,
}

/// An artifact that could not be confidently verified as Trellis-owned.
#[derive(Debug, Clone)]
pub struct UnverifiableArtifact {
    /// Image name
    pub name: String,
    pub size_bytes: u64,
    /// Reason for being unverifiable (retained for API completeness)
    #[allow(dead_code)]
    pub reason: String,
}

/// Structured cleanup summary for reporting.
#[derive(Debug, Default)]
pub struct CleanupSummary {
    pub removed: Vec<CleanedArtifact>,
    pub skipped: Vec<SkippedArtifact>,
    pub unverifiable: Vec<UnverifiableArtifact>,
}

impl CleanupSummary {
    #[must_use]
    pub fn removed_bytes(&self) -> u64 {
        self.removed.iter().map(|a| a.size_bytes).sum()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.skipped.is_empty() && self.unverifiable.is_empty()
    }
}

/// Internal image info parsed from podman output.
#[derive(Debug, Clone)]
struct ImageInfo {
    name: String,
    size_bytes: u64,
}

/// Mode for cleaning container images.
#[derive(Debug, Clone, Copy)]
pub enum CleanMode {
    /// Remove all trls-generated images
    Full,
    /// Remove only intermediate images, keep final builder/rootfs tags
    Auto,
}

/// Classification result for an image.
#[derive(Debug)]
enum ImageClassification {
    /// Image should be removed with given confidence and category
    Remove {
        confidence: OwnershipConfidence,
        category: ArtifactCategory,
    },
    /// Image is unverifiable (configured tag but no label/prefix)
    Unverifiable { reason: String },
    /// Image is not Trellis-owned
    NotTrellis,
    /// Image should be preserved (final tag in Auto mode)
    Preserve,
}

/// Handles cleanup of container images.
pub struct ImageCleaner<'a> {
    config: &'a TrellisConfig,
    executor: Arc<dyn CommandExecutor>,
}

impl<'a> TrellisMessaging for ImageCleaner<'a> {}

impl<'a> ImageCleaner<'a> {
    pub fn new(config: &'a TrellisConfig, executor: Arc<dyn CommandExecutor>) -> Self {
        Self { config, executor }
    }

    /// Removes all trellis-generated container images.
    pub fn clean_all(&self) -> Result<()> {
        self.msg("Cleaning trls-generated images...");

        let summary = self.clean_images(CleanMode::Full)?;
        self.display_summary(&summary);

        Ok(())
    }

    /// Automatically cleans intermediate images if auto-cleanup is enabled.
    pub fn auto_clean(&self) -> Result<()> {
        if !self.config.auto_clean {
            return Ok(());
        }

        let summary = self.clean_images(CleanMode::Auto)?;

        if !summary.removed.is_empty() {
            let prefix = if self.config.dry_run {
                "[dry-run] "
            } else {
                ""
            };
            self.msg(&format!(
                "{}Auto-cleanup removed {} images ({})",
                prefix,
                summary.removed.len(),
                format_size(summary.removed_bytes(), BINARY)
            ));
        }

        Ok(())
    }

    /// Core image cleaning logic with two-tier ownership detection.
    fn clean_images(&self, mode: CleanMode) -> Result<CleanupSummary> {
        // Query labeled images first (most confident ownership)
        let labeled_images = self.query_labeled_images()?;

        // Query all images with size info
        let all_images = self.query_all_images()?;

        // Pre-compute expected image names for final tags
        let expected_builder = format!(
            "{}{}:latest",
            containers::LOCALHOST_PREFIX,
            self.config.builder_tag
        );
        let expected_rootfs = format!(
            "{}{}:latest",
            containers::LOCALHOST_PREFIX,
            self.config.rootfs_tag
        );

        let mut summary = CleanupSummary::default();
        let mut images_to_remove: Vec<(ImageInfo, OwnershipConfidence, ArtifactCategory)> =
            Vec::new();

        // Classify each image
        for image in &all_images {
            let is_labeled = labeled_images.contains(&image.name);

            match self.classify_image(
                &image.name,
                is_labeled,
                mode,
                &expected_builder,
                &expected_rootfs,
            ) {
                ImageClassification::Remove {
                    confidence,
                    category,
                } => {
                    images_to_remove.push((image.clone(), confidence, category));
                }
                ImageClassification::Unverifiable { reason } => {
                    summary.unverifiable.push(UnverifiableArtifact {
                        name: image.name.clone(),
                        size_bytes: image.size_bytes,
                        reason,
                    });
                }
                ImageClassification::NotTrellis | ImageClassification::Preserve => {
                    // Skip - not Trellis or preserved by mode
                }
            }
        }

        // Perform removal (or dry-run)
        if self.config.dry_run {
            // Dry-run: populate removed list without actual removal
            for (image, confidence, category) in images_to_remove {
                summary.removed.push(CleanedArtifact {
                    name: image.name,
                    size_bytes: image.size_bytes,
                    category,
                    confidence,
                });
            }
        } else if !images_to_remove.is_empty() {
            // Actual removal
            self.remove_images(&images_to_remove, &mut summary)?;
        }

        Ok(summary)
    }

    /// Query images with the io.trellis.managed=true label.
    fn query_labeled_images(&self) -> Result<HashSet<String>> {
        let args = vec![
            "--filter".to_string(),
            "label=io.trellis.managed=true".to_string(),
            "--format".to_string(),
            "{{.Repository}}:{{.Tag}}|{{.VirtualSize}}".to_string(),
        ];

        let output = self
            .executor
            .podman_images(&args)
            .context("Failed to list labeled podman images")?;

        if !output.status.success() {
            return Err(anyhow!(
                "Failed to list labeled images: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }

        let image_list = String::from_utf8_lossy(&output.stdout);
        let labeled_names: HashSet<String> = image_list
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                if line.is_empty() {
                    return None;
                }
                // Parse "name:tag|size" format - we only need the name
                line.split('|').next().map(|s| s.to_string())
            })
            .collect();

        Ok(labeled_names)
    }

    /// Query all images with size information.
    fn query_all_images(&self) -> Result<Vec<ImageInfo>> {
        let args = vec![
            "--format".to_string(),
            "{{.Repository}}:{{.Tag}}|{{.VirtualSize}}".to_string(),
        ];

        let output = self
            .executor
            .podman_images(&args)
            .context("Failed to list podman images")?;

        if !output.status.success() {
            return Err(anyhow!(
                "Failed to list images: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }

        let image_list = String::from_utf8_lossy(&output.stdout);
        let images: Vec<ImageInfo> = image_list
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                if line.is_empty() {
                    return None;
                }
                self.parse_image_line(line)
            })
            .collect();

        Ok(images)
    }

    /// Parse an image line in "name:tag|size" format.
    fn parse_image_line(&self, line: &str) -> Option<ImageInfo> {
        let parts: Vec<&str> = line.split('|').collect();
        // Note: split() always yields at least one element, so parts[0] is safe
        let name = parts[0].to_string();
        let size_bytes = if parts.len() > 1 {
            // VirtualSize is returned as bytes (numeric)
            parts[1].trim().parse().unwrap_or(0)
        } else {
            0
        };

        Some(ImageInfo { name, size_bytes })
    }

    /// Classify an image based on ownership indicators.
    fn classify_image(
        &self,
        image: &str,
        is_labeled: bool,
        mode: CleanMode,
        expected_builder: &str,
        expected_rootfs: &str,
    ) -> ImageClassification {
        let builder_prefix = format!(
            "{}{}",
            containers::LOCALHOST_PREFIX,
            containers::BUILDER_PREFIX
        );
        let stage_prefix = format!(
            "{}{}",
            containers::LOCALHOST_PREFIX,
            containers::STAGE_PREFIX
        );

        let has_trellis_prefix =
            image.starts_with(&builder_prefix) || image.starts_with(&stage_prefix);
        let is_final_builder = image == expected_builder;
        let is_final_rootfs = image == expected_rootfs;
        let is_configured_tag = is_final_builder || is_final_rootfs;

        // Determine category
        let category = if image.starts_with(&builder_prefix) || is_final_builder {
            ArtifactCategory::BuilderImage
        } else if image.starts_with(&stage_prefix) {
            ArtifactCategory::StageImage
        } else if is_final_rootfs {
            ArtifactCategory::FinalImage
        } else {
            // Non-trellis standard check still needed
            ArtifactCategory::StageImage // Default for any other classified images
        };

        // Check mode-based preservation first
        if matches!(mode, CleanMode::Auto) && is_configured_tag {
            return ImageClassification::Preserve;
        }

        // Classification logic based on ownership indicators
        if is_labeled {
            // Highest confidence: has the label
            ImageClassification::Remove {
                confidence: OwnershipConfidence::Labeled,
                category,
            }
        } else if has_trellis_prefix {
            // Second tier: prefix convention (legacy images or pre-label builds)
            ImageClassification::Remove {
                confidence: OwnershipConfidence::PrefixMatched,
                category,
            }
        } else if is_configured_tag {
            // Configured tag without label or prefix - unverifiable
            // Only reach here if not in Auto mode (which would have returned Preserve)
            ImageClassification::Unverifiable {
                reason: "Matches configured tag but lacks Trellis ownership label".to_string(),
            }
        } else {
            // Not a Trellis image
            ImageClassification::NotTrellis
        }
    }

    /// Remove images and populate summary with results.
    fn remove_images(
        &self,
        images: &[(ImageInfo, OwnershipConfidence, ArtifactCategory)],
        summary: &mut CleanupSummary,
    ) -> Result<()> {
        if images.len() == 1 {
            let (image, confidence, category) = &images[0];
            self.remove_single_image_tracked(image, confidence.clone(), category.clone(), summary)
        } else {
            self.remove_images_batch(images, summary)
        }
    }

    /// Optimized batch image removal with fallback to individual removal.
    fn remove_images_batch(
        &self,
        images: &[(ImageInfo, OwnershipConfidence, ArtifactCategory)],
        summary: &mut CleanupSummary,
    ) -> Result<()> {
        // Try batch removal without -f flag (safe removal)
        let image_names: Vec<String> = images.iter().map(|(img, _, _)| img.name.clone()).collect();

        match self.executor.podman_rmi(&image_names) {
            Ok(output) if output.status.success() => {
                // Batch succeeded - all images removed
                for (image, confidence, category) in images {
                    summary.removed.push(CleanedArtifact {
                        name: image.name.clone(),
                        size_bytes: image.size_bytes,
                        category: category.clone(),
                        confidence: confidence.clone(),
                    });
                }
                Ok(())
            }
            Ok(output) => {
                // Batch failed - fall back to individual removal.
                // Log stderr if present for debugging but continue with individual removal.
                let stderr = String::from_utf8_lossy(&output.stderr);
                if !stderr.is_empty() {
                    self.warning(&format!(
                        "Batch removal failed (trying individually): {}",
                        stderr.trim()
                    ));
                }

                for (image, confidence, category) in images {
                    self.remove_single_image_tracked(
                        image,
                        confidence.clone(),
                        category.clone(),
                        summary,
                    )?;
                }
                Ok(())
            }
            Err(_) => {
                // Command execution failed - try individual removal
                for (image, confidence, category) in images {
                    self.remove_single_image_tracked(
                        image,
                        confidence.clone(),
                        category.clone(),
                        summary,
                    )?;
                }
                Ok(())
            }
        }
    }

    /// Remove a single image with tracking.
    fn remove_single_image_tracked(
        &self,
        image: &ImageInfo,
        confidence: OwnershipConfidence,
        category: ArtifactCategory,
        summary: &mut CleanupSummary,
    ) -> Result<()> {
        // No -f flag for safe removal
        let args = vec![image.name.clone()];
        let output = self
            .executor
            .podman_rmi(&args)
            .context("Failed to remove image")?;

        if output.status.success() {
            summary.removed.push(CleanedArtifact {
                name: image.name.clone(),
                size_bytes: image.size_bytes,
                category,
                confidence,
            });
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("image is in use") || stderr.contains("could not remove") {
                // Image is in use - add to skipped
                summary.skipped.push(SkippedArtifact {
                    name: image.name.clone(),
                    size_bytes: image.size_bytes,
                    reason: "Image is in use by a container".to_string(),
                });
            } else {
                // Other error - still add to skipped but with different reason
                summary.skipped.push(SkippedArtifact {
                    name: image.name.clone(),
                    size_bytes: image.size_bytes,
                    reason: format!("Removal failed: {}", stderr.trim()),
                });
            }
        }

        Ok(())
    }

    /// Display the cleanup summary using TrellisMessaging.
    fn display_summary(&self, summary: &CleanupSummary) {
        let prefix = if self.config.dry_run {
            "[dry-run] "
        } else {
            ""
        };

        if summary.is_empty() {
            self.msg(&format!("{}No Trellis-owned images found to clean", prefix));
            return;
        }

        // Per-category breakdown - single-pass aggregation
        if !summary.removed.is_empty() {
            // Aggregate all category stats in one pass
            let (builder_count, builder_bytes, stage_count, stage_bytes, final_count, final_bytes) =
                summary.removed.iter().fold(
                    (0usize, 0u64, 0usize, 0u64, 0usize, 0u64),
                    |(bc, bb, sc, sb, fc, fb), artifact| match artifact.category {
                        ArtifactCategory::BuilderImage => {
                            (bc + 1, bb + artifact.size_bytes, sc, sb, fc, fb)
                        }
                        ArtifactCategory::StageImage => {
                            (bc, bb, sc + 1, sb + artifact.size_bytes, fc, fb)
                        }
                        ArtifactCategory::FinalImage => {
                            (bc, bb, sc, sb, fc + 1, fb + artifact.size_bytes)
                        }
                    },
                );

            // Show category subtotals
            if builder_count > 0 {
                self.msg(&format!(
                    "{}Builder images: {} removed ({})",
                    prefix,
                    builder_count,
                    format_size(builder_bytes, BINARY)
                ));
            }
            if stage_count > 0 {
                self.msg(&format!(
                    "{}Stage images: {} removed ({})",
                    prefix,
                    stage_count,
                    format_size(stage_bytes, BINARY)
                ));
            }
            if final_count > 0 {
                self.msg(&format!(
                    "{}Final images: {} removed ({})",
                    prefix,
                    final_count,
                    format_size(final_bytes, BINARY)
                ));
            }

            // Overall total
            self.msg(&format!(
                "{}Total: {} images removed ({} reclaimed)",
                prefix,
                summary.removed.len(),
                format_size(summary.removed_bytes(), BINARY)
            ));
        }

        // Skipped section
        if !summary.skipped.is_empty() {
            self.msg(&format!(
                "{}Skipped (in use): {} images",
                prefix,
                summary.skipped.len()
            ));
            for artifact in &summary.skipped {
                self.msg(&format!("{}  - {}", prefix, artifact.name));
            }
        }

        // Unverifiable section with guidance
        if !summary.unverifiable.is_empty() {
            self.warning(&format!(
                "{}Could not verify: {} images",
                prefix,
                summary.unverifiable.len()
            ));
            for artifact in &summary.unverifiable {
                self.msg(&format!(
                    "{}  - {} ({})",
                    prefix,
                    artifact.name,
                    format_size(artifact.size_bytes, BINARY)
                ));
            }
            self.msg(&format!(
                "{}These images match configured tags but lack Trellis ownership labels.",
                prefix
            ));
            self.msg(&format!(
                "{}Rebuild with the current version of trls to add labels.",
                prefix
            ));
        }
    }
}
