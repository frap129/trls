use anyhow::{anyhow, Result};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;
use walkdir::WalkDir;

use super::{
    common::TrellisMessaging,
    constants::{errors, patterns},
};
use crate::config::TrellisConfig;

/// Cache entry for containerfile discovery results
struct ContainerfileCacheEntry {
    path: PathBuf,
}

/// Simple cache for containerfile discovery with directory modification time tracking.
///
/// Uses HashMap instead of LRU since the cache is small (typically <100 entries)
/// and invalidation happens on directory mtime change anyway.
struct ContainerfileCache {
    cache: HashMap<String, ContainerfileCacheEntry>,
    stages_dir_mtime: Option<SystemTime>,
}

impl ContainerfileCache {
    fn new() -> Self {
        Self {
            cache: HashMap::new(),
            stages_dir_mtime: None,
        }
    }

    /// Checks if the cache is still valid based on the stages directory mtime.
    ///
    /// **Limitation:** Only the top-level stages_dir mtime is checked. Edits to files
    /// deeper in the directory tree may not change the parent directory's mtime,
    /// so the cache may return stale results after nested file modifications.
    /// Consider invalidating the cache explicitly after builds if this becomes an issue.
    fn is_valid(&self, stages_dir: &PathBuf) -> bool {
        if let Ok(metadata) = fs::metadata(stages_dir) {
            if let Ok(current_mtime) = metadata.modified() {
                return self
                    .stages_dir_mtime
                    .is_some_and(|cached_mtime| cached_mtime >= current_mtime);
            }
        }
        false
    }

    fn update_stages_dir_mtime(&mut self, stages_dir: &PathBuf) {
        if let Ok(metadata) = fs::metadata(stages_dir) {
            if let Ok(mtime) = metadata.modified() {
                self.stages_dir_mtime = Some(mtime);
            }
        }
    }

    fn get(&self, group: &str) -> Option<&ContainerfileCacheEntry> {
        self.cache.get(group)
    }

    fn put(&mut self, group: String, path: PathBuf) {
        let entry = ContainerfileCacheEntry { path };
        self.cache.insert(group, entry);
    }

    fn invalidate(&mut self) {
        self.cache.clear();
        self.stages_dir_mtime = None;
    }
}

/// Handles discovery of Containerfiles in the source directory.
pub struct ContainerfileDiscovery<'a> {
    config: &'a TrellisConfig,
    cache: RefCell<ContainerfileCache>,
}

impl<'a> TrellisMessaging for ContainerfileDiscovery<'a> {}

impl<'a> ContainerfileDiscovery<'a> {
    pub fn new(config: &'a TrellisConfig) -> Self {
        Self {
            config,
            cache: RefCell::new(ContainerfileCache::new()),
        }
    }

    /// Efficiently searches for a Containerfile with the specified group name using walkdir.
    ///
    /// This implementation includes a cache to avoid repeated directory traversals
    /// for the same group names. The cache is invalidated when the source directory
    /// modification time changes.
    ///
    /// # Arguments
    ///
    /// * `group` - The group name to search for (e.g., "base", "tools")
    ///
    /// # Errors
    ///
    /// Returns an error if the containerfile is not found or if directory traversal fails.
    pub fn find_containerfile(&self, group: &str) -> Result<PathBuf> {
        let mut cache = self.cache.borrow_mut();

        // Check if cache is still valid
        if !cache.is_valid(&self.config.stages_dir) {
            cache.invalidate();
            cache.update_stages_dir_mtime(&self.config.stages_dir);
        }

        // Check cache first
        if let Some(entry) = cache.get(group) {
            // Verify the cached file still exists
            if entry.path.exists() {
                return Ok(entry.path.clone());
            } else {
                // File was deleted, remove from cache and continue with fresh search
                cache.cache.remove(group);
            }
        }

        // Cache miss or invalid entry - perform filesystem search
        let result = self.find_containerfile_uncached(group);

        // Cache the result if successful
        if let Ok(ref path) = result {
            cache.put(group.to_string(), path.clone());
        }

        result
    }

    /// Performs uncached containerfile discovery using walkdir.
    fn find_containerfile_uncached(&self, group: &str) -> Result<PathBuf> {
        let filename = format!("{}{group}", patterns::CONTAINERFILE_PREFIX);

        // Use walkdir for efficient directory traversal with built-in features:
        // - Automatic cycle detection
        // - Depth limiting (MAX_SEARCH_DEPTH = 20, chosen to support deeply nested
        //   project structures while preventing runaway searches; most real stage
        //   directories are <5 levels deep)
        // - Error handling for inaccessible directories
        let walker = WalkDir::new(&self.config.stages_dir)
            .max_depth(patterns::MAX_SEARCH_DEPTH)
            .follow_links(false) // Don't follow symlinks to avoid cycles
            .into_iter()
            .filter_map(|entry| {
                match entry {
                    Ok(entry) => Some(entry),
                    Err(err) => {
                        // Log warnings for inaccessible directories but continue searching
                        self.warning(&format!("Error accessing directory: {err}"));
                        None
                    }
                }
            });

        // Search for the containerfile, collecting paths with depth for efficient sorting
        let mut found_paths_with_depth = Vec::new();

        for entry in walker {
            if entry.file_type().is_file() && entry.file_name() == filename.as_str() {
                let depth = entry.path().components().count();
                found_paths_with_depth.push((entry.path().to_path_buf(), depth));
            }
        }

        if found_paths_with_depth.is_empty() {
            return Err(anyhow!(
                "{}: {filename} (searched recursively in {} and all subdirectories). \
                 Ensure the file exists and has correct permissions. \
                 Use 'find {} -name \"{}\"' to verify file location.",
                errors::CONTAINERFILE_NOT_FOUND,
                self.config.stages_dir.display(),
                self.config.stages_dir.display(),
                filename
            ));
        }

        // Sort by depth (descending) for most specific match
        found_paths_with_depth.sort_unstable_by_key(|(_, depth)| std::cmp::Reverse(*depth));

        // Return the path as PathBuf
        Ok(found_paths_with_depth[0].0.clone())
    }

    /// Efficiently discovers multiple containerfiles with early termination.
    ///
    /// This method is optimized for batch discovery operations like validate_stages()
    /// where we know all required groups upfront. It terminates directory traversal
    /// early once all required files are found.
    ///
    /// # Arguments
    ///
    /// * `groups` - Set of group names to search for
    ///
    /// # Returns
    ///
    /// A HashMap mapping group names to their discovered paths
    pub fn find_multiple_containerfiles(
        &self,
        groups: &[String],
    ) -> Result<HashMap<String, PathBuf>> {
        if groups.is_empty() {
            return Ok(HashMap::new());
        }

        let mut found = HashMap::new();
        let mut remaining: HashSet<String> = groups.iter().cloned().collect();

        // Use walkdir for efficient directory traversal
        let walker = WalkDir::new(&self.config.stages_dir)
            .max_depth(patterns::MAX_SEARCH_DEPTH)
            .follow_links(false)
            .into_iter()
            .filter_map(|entry| match entry {
                Ok(entry) => Some(entry),
                Err(err) => {
                    self.warning(&format!("Error accessing directory: {err}"));
                    None
                }
            });

        for entry in walker {
            if entry.file_type().is_file() {
                if let Some(filename) = entry.file_name().to_str() {
                    if let Some(group) = self.extract_group_from_filename(filename) {
                        if remaining.contains(&group) {
                            let depth = entry.path().components().count();

                            // If we already found this group, keep the deeper (more specific) one
                            match found.get(&group) {
                                Some((_, existing_depth)) if depth <= *existing_depth => continue,
                                _ => {}
                            }

                            found.insert(group.clone(), (entry.path().to_path_buf(), depth));
                            remaining.remove(&group);

                            // Early termination when all files are found
                            if remaining.is_empty() {
                                break;
                            }
                        }
                    }
                }
            }
        }

        // Convert to final result format (remove depth information)
        let result: HashMap<String, PathBuf> = found
            .into_iter()
            .map(|(group, (path, _))| (group, path))
            .collect();

        Ok(result)
    }

    /// Extracts group name from a containerfile filename.
    ///
    /// # Arguments
    ///
    /// * `filename` - The filename to parse (e.g., "Containerfile.base")
    ///
    /// # Returns
    ///
    /// The group name if the filename matches the containerfile pattern
    fn extract_group_from_filename(&self, filename: &str) -> Option<String> {
        if let Some(group) = filename.strip_prefix(patterns::CONTAINERFILE_PREFIX) {
            if !group.is_empty() {
                return Some(group.to_string());
            }
        }
        None
    }

    /// Parses a stage name that may include group syntax (group:stage).
    ///
    /// # Arguments
    ///
    /// * `build_stage` - Stage name, either "stage" or "group:stage"
    ///
    /// # Returns
    ///
    /// A tuple of (group, stage) where group equals stage if no colon is present.
    pub fn parse_stage_name(build_stage: &str) -> (String, String) {
        build_stage
            .split_once(':')
            .map(|(group, stage)| (group.to_string(), stage.to_string()))
            .unwrap_or_else(|| (build_stage.to_string(), build_stage.to_string()))
    }

    /// Parses a stage name into group and stage components.
    ///
    /// Returns Some((group, stage)) only if the stage uses "group:stage" syntax.
    /// Returns None if the stage is a simple name without colon.
    ///
    /// # Arguments
    ///
    /// * `build_stage` - Stage name, either "stage" or "group:stage"
    ///
    /// # Returns
    ///
    /// Some((group, stage)) if multi-stage syntax, None otherwise.
    pub fn parse_stage_name_option(build_stage: &str) -> Option<(String, String)> {
        build_stage
            .split_once(':')
            .map(|(group, stage)| (group.to_string(), stage.to_string()))
    }

    /// Validates that all required containerfiles exist for the given stages.
    ///
    /// This performs upfront validation to fail fast if any required files are missing.
    /// Uses batch discovery with early termination for improved performance.
    ///
    /// For stage names with group syntax like "group:stage", this validates that
    /// the file "Containerfile.stage" exists somewhere in the directory tree
    /// (typically in the "group" subdirectory).
    ///
    /// # Arguments
    ///
    /// * `stages` - List of stage names to validate
    ///
    /// # Errors
    ///
    /// Returns an error if any required containerfile is not found.
    pub fn validate_stages(&self, stages: &[String]) -> Result<()> {
        if stages.is_empty() {
            return Ok(());
        }

        // For group:stage syntax, we need to find the containerfile for the group
        // For simple stage syntax, we need to find the containerfile for the stage
        let containerfile_names: Vec<String> = stages
            .iter()
            .map(|stage| {
                let (group, stage_name) = Self::parse_stage_name(stage);
                if group == stage_name {
                    // Simple stage syntax: look for Containerfile.stage
                    stage_name
                } else {
                    // Group:stage syntax: look for Containerfile.group
                    group
                }
            })
            .collect::<HashSet<_>>() // Remove duplicates
            .into_iter()
            .collect();

        // First, check for duplicate stage definitions (OPS-04)
        self.validate_no_duplicate_stages(&containerfile_names)?;

        // Use batch discovery for efficiency
        let found_files = self.find_multiple_containerfiles(&containerfile_names)?;

        // Check for missing files
        let mut missing_files = Vec::new();
        for containerfile_name in &containerfile_names {
            if !found_files.contains_key(containerfile_name) {
                missing_files.push(format!(
                    "{}{containerfile_name}",
                    patterns::CONTAINERFILE_PREFIX
                ));
            }
        }

        if !missing_files.is_empty() {
            return Err(anyhow!(
                "{}: {}",
                errors::MISSING_CONTAINERFILES,
                missing_files.join(", ")
            ));
        }

        Ok(())
    }

    /// Collects ALL matching Containerfiles for each requested group without early termination.
    ///
    /// Unlike `find_multiple_containerfiles()` which is optimized for builds and picks
    /// the deepest match, this method collects every match for validation purposes.
    ///
    /// # Arguments
    ///
    /// * `groups` - Group names to search for
    ///
    /// # Returns
    ///
    /// A HashMap mapping group names to all discovered paths for that group.
    fn find_all_matches_for_groups(
        &self,
        groups: &[String],
    ) -> Result<HashMap<String, Vec<PathBuf>>> {
        if groups.is_empty() {
            return Ok(HashMap::new());
        }

        let mut matches: HashMap<String, Vec<PathBuf>> = HashMap::new();
        let group_set: HashSet<&String> = groups.iter().collect();

        // Use walkdir for directory traversal without early termination
        let walker = WalkDir::new(&self.config.stages_dir)
            .max_depth(patterns::MAX_SEARCH_DEPTH)
            .follow_links(false)
            .into_iter()
            .filter_map(|entry| match entry {
                Ok(entry) => Some(entry),
                Err(err) => {
                    self.warning(&format!("Error accessing directory: {err}"));
                    None
                }
            });

        for entry in walker {
            if entry.file_type().is_file() {
                if let Some(filename) = entry.file_name().to_str() {
                    if let Some(group) = self.extract_group_from_filename(filename) {
                        if group_set.contains(&group) {
                            matches
                                .entry(group)
                                .or_default()
                                .push(entry.path().to_path_buf());
                        }
                    }
                }
            }
        }

        Ok(matches)
    }

    /// Validates that no requested stage has multiple Containerfile definitions.
    ///
    /// This method detects ambiguous stage definitions where multiple Containerfiles
    /// exist for the same stage name (e.g., both `stages/Containerfile.base` and
    /// `stages/base/Containerfile.base`). When duplicates are found, it returns
    /// an error listing all conflicting file paths for each ambiguous stage.
    ///
    /// # Arguments
    ///
    /// * `requested_stages` - List of stage/group names to check for duplicates
    ///
    /// # Errors
    ///
    /// Returns an error if any requested stage has multiple Containerfile definitions.
    /// The error message includes all conflicting paths for each ambiguous stage.
    pub fn validate_no_duplicate_stages(&self, requested_stages: &[String]) -> Result<()> {
        if requested_stages.is_empty() {
            return Ok(());
        }

        let all_matches = self.find_all_matches_for_groups(requested_stages)?;

        // Use BTreeMap for deterministic ordering in error messages
        let mut ambiguous_stages: BTreeMap<&String, &Vec<PathBuf>> = BTreeMap::new();

        for (group, paths) in &all_matches {
            if paths.len() > 1 {
                ambiguous_stages.insert(group, paths);
            }
        }

        if ambiguous_stages.is_empty() {
            return Ok(());
        }

        // Build error message with all ambiguous stages and their conflicting paths
        let mut error_parts = Vec::new();
        for (stage, paths) in &ambiguous_stages {
            let mut sorted_paths: Vec<_> = paths.iter().collect();
            sorted_paths.sort();
            let path_list: Vec<String> = sorted_paths
                .iter()
                .map(|p| format!("  - {}", p.display()))
                .collect();
            error_parts.push(format!(
                "Ambiguous stage definition for '{}': found multiple Containerfiles:\n{}",
                stage,
                path_list.join("\n")
            ));
        }

        Err(anyhow!("{}", error_parts.join("\n\n")))
    }
}
