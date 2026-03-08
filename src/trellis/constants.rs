//! Constants and default values used throughout trellis.

/// Default paths and configuration values
pub mod paths {
    /// Default location for the trellis configuration file
    pub const DEFAULT_CONFIG_PATH: &str = "/etc/trellis/trellis.toml";

    /// Default location for trellis hooks directory
    pub const DEFAULT_HOOKS_DIR: &str = "/etc/trellis/hooks.d";

    /// Default stages directory for containerfiles
    pub const DEFAULT_STAGES_DIR: &str = "/var/lib/trellis/stages";

    /// Default pacman cache directory
    pub const DEFAULT_PACMAN_CACHE: &str = "/var/cache/pacman/pkg";

    /// Default AUR cache directory
    pub const DEFAULT_AUR_CACHE: &str = "/var/cache/trellis/aur";
}

/// Container and image related constants
pub mod containers {
    /// Default builder container tag
    pub const DEFAULT_BUILDER_TAG: &str = "trellis-builder";

    /// Default rootfs container tag
    pub const DEFAULT_ROOTFS_TAG: &str = "trellis-rootfs";

    /// Container registry prefix for local images
    pub const LOCALHOST_PREFIX: &str = "localhost/";

    /// Builder image tag prefix for intermediate images
    pub const BUILDER_PREFIX: &str = "trellis-builder";

    /// Stage image tag prefix for intermediate images
    pub const STAGE_PREFIX: &str = "trellis-stage";
}

/// File and path patterns
pub mod patterns {
    /// Containerfile filename pattern
    pub const CONTAINERFILE_PREFIX: &str = "Containerfile.";

    /// Maximum directory traversal depth for safety
    pub const MAX_SEARCH_DEPTH: usize = 20;
}

/// Label constants for Trellis image ownership detection
pub mod labels {
    /// Label key used to mark images as Trellis-managed
    pub const TRELLIS_MANAGED_KEY: &str = "io.trellis.managed";
}

/// Common error messages
pub mod errors {
    /// No rootfs stages defined error
    pub const NO_ROOTFS_STAGES: &str = "No rootfs stages defined";

    /// No builder stages defined error
    pub const NO_BUILDER_STAGES: &str = "No builder stages defined";

    /// Missing required containerfiles error
    pub const MISSING_CONTAINERFILES: &str = "Missing required containerfiles";

    /// Containerfile not found error
    pub const CONTAINERFILE_NOT_FOUND: &str = "Containerfile not found";
}

/// Resume-related message constants
#[allow(dead_code)]
pub mod resume {
    /// Message displayed when a valid checkpoint is found for resuming
    pub const CHECKPOINT_FOUND: &str = "Resuming build from checkpoint";

    /// Message displayed when no completed stages are found
    pub const NO_CHECKPOINT: &str = "No completed stages found to resume from";

    /// Warning displayed when a checkpoint may be stale
    pub const STALE_CHECKPOINT: &str = "Checkpoint is stale";

    /// Error displayed when build state is unclear
    pub const AMBIGUOUS_STATE: &str = "Build state is ambiguous";

    /// Hint shown when force resume might help
    pub const FORCE_RESUME_HINT: &str = "Use --force-resume to override";

    /// Warning shown when forcing resume despite unsafe state
    pub const UNSAFE_OVERRIDE: &str = "Forcing resume despite unsafe state";

    /// Hint shown when --resume-from might help
    pub const RESUME_FROM_HINT: &str =
        "Alternatively, use --resume-from=<stage> to resume from a specific stage";

    /// Error displayed when --resume-from target stage is not found
    pub const RESUME_FROM_STAGE_NOT_FOUND: &str = "Stage '{}' not found in the build stages list";

    /// Error displayed when --resume-from target stage has no built image
    pub const RESUME_FROM_NO_IMAGE: &str = "Stage '{}' has no built image to resume from";
}
