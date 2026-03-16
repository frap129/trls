//! Constants and default values used throughout trellis.

/// Filesystem paths used for configuration and caching.
pub mod paths {
    /// System-wide TOML configuration loaded at startup.
    pub const DEFAULT_CONFIG_PATH: &str = "/etc/trellis/trellis.toml";

    /// Directory containing hook scripts executed during builds.
    pub const DEFAULT_HOOKS_DIR: &str = "/etc/trellis/hooks.d";

    /// Base directory where stage Containerfiles are discovered.
    pub const DEFAULT_STAGES_DIR: &str = "/var/lib/trellis/stages";

    /// Mounted into containers to persist downloaded packages across builds.
    pub const DEFAULT_PACMAN_CACHE: &str = "/var/cache/pacman/pkg";

    /// Mounted into containers to persist AUR build artifacts across builds.
    pub const DEFAULT_AUR_CACHE: &str = "/var/cache/trellis/aur";
}

/// Container image naming and registry constants.
pub mod containers {
    /// Applied to builder images; used for cleanup identification.
    pub const DEFAULT_BUILDER_TAG: &str = "trellis-builder";

    /// Applied to final rootfs images; used for cleanup identification.
    pub const DEFAULT_ROOTFS_TAG: &str = "trellis-rootfs";

    /// Prepended to image references when no registry is specified.
    pub const LOCALHOST_PREFIX: &str = "localhost/";

    /// Prefix for intermediate builder images during multi-stage builds.
    pub const BUILDER_PREFIX: &str = "trellis-builder";

    /// Prefix for intermediate stage images during rootfs builds.
    pub const STAGE_PREFIX: &str = "trellis-stage";
}

/// File and path patterns for Containerfile discovery.
pub mod patterns {
    /// Files matching this prefix are recognized as stage definitions.
    pub const CONTAINERFILE_PREFIX: &str = "Containerfile.";

    /// Prevents runaway recursion during directory traversal.
    pub const MAX_SEARCH_DEPTH: usize = 20;
}

/// OCI label keys for Trellis image ownership detection.
pub mod labels {
    /// Applied to built images; checked during cleanup to identify Trellis-managed artifacts.
    pub const TRELLIS_MANAGED_KEY: &str = "io.trellis.managed";
}

/// User-facing error message constants.
pub mod errors {
    /// Returned when rootfs_stages configuration is empty.
    pub const NO_ROOTFS_STAGES: &str = "No rootfs stages defined";

    /// Returned when builder_stages configuration is empty.
    pub const NO_BUILDER_STAGES: &str = "No builder stages defined";

    /// Returned when required Containerfiles cannot be located.
    pub const MISSING_CONTAINERFILES: &str = "Missing required containerfiles";

    /// Returned when a specific Containerfile cannot be found.
    pub const CONTAINERFILE_NOT_FOUND: &str = "Containerfile not found";
}

/// User-facing messages for build resume functionality.
pub mod resume {
    /// Displayed when resuming from a previously completed stage.
    pub const CHECKPOINT_FOUND: &str = "Resuming build from checkpoint";

    /// Displayed when --resume is passed but no images exist to resume from.
    pub const NO_CHECKPOINT: &str = "No completed stages found to resume from";

    /// Displayed when the Containerfile has changed since the checkpoint was created.
    pub const STALE_CHECKPOINT: &str = "Checkpoint is stale";

    /// Displayed when non-consecutive stage completion prevents safe resume.
    pub const AMBIGUOUS_STATE: &str = "Build state is ambiguous";

    /// Appended to errors suggesting the user can override with --force-resume.
    pub const FORCE_RESUME_HINT: &str = "Use --force-resume to override";

    /// Displayed when --force-resume is used to bypass safety checks.
    pub const UNSAFE_OVERRIDE: &str = "Forcing resume despite unsafe state";

    /// Appended to errors suggesting --resume-from as an alternative.
    pub const RESUME_FROM_HINT: &str =
        "Alternatively, use --resume-from=<stage> to resume from a specific stage";

    /// Displayed when --resume-from specifies a stage not in the build list.
    /// Use with `format!()` — contains `{}` placeholder for stage name.
    pub const RESUME_FROM_STAGE_NOT_FOUND: &str = "Stage '{}' not found in the build stages list";

    /// Displayed when --resume-from specifies a stage that has no built image.
    /// Use with `format!()` — contains `{}` placeholder for stage name.
    pub const RESUME_FROM_NO_IMAGE: &str = "Stage '{}' has no built image to resume from";
}
