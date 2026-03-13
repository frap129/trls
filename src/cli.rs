use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "trellis")]
#[command(about = "A container build system for multi-stage builds")]
#[command(long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,

    /// Name of the tag to use for the pacstrap container
    #[arg(long)]
    pub builder_tag: Option<String>,

    /// Enable/Disable podman build cache
    #[arg(long)]
    pub podman_build_cache: Option<bool>,

    /// Automatically clean intermediate images after successful builds
    #[arg(long)]
    pub auto_clean: Option<bool>,

    /// Path to a persistent pacman package cache
    #[arg(long)]
    pub pacman_cache: Option<PathBuf>,

    /// Path to use as a persistent AUR package build cache
    #[arg(long)]
    pub aur_cache: Option<PathBuf>,

    /// Path to the directory with container stage definitions
    #[arg(long)]
    pub stages_dir: Option<PathBuf>,

    /// A comma delimited list of container build contexts
    #[arg(long, value_delimiter = ',')]
    pub extra_contexts: Vec<String>,

    /// A comma delimited list of directories or files to be bind mounted
    #[arg(long, value_delimiter = ',')]
    pub extra_mounts: Vec<PathBuf>,

    /// A comma delimited list of the image stages to build
    #[arg(long, value_delimiter = ',')]
    pub rootfs_stages: Vec<String>,

    /// Base image for the first stage of the rootfs build
    #[arg(long)]
    pub rootfs_base: Option<String>,

    /// Name of the tag to use for the rootfs container
    #[arg(long)]
    pub rootfs_tag: Option<String>,

    /// A comma delimited list of the builder image stages to build
    #[arg(long, value_delimiter = ',')]
    pub builder_stages: Vec<String>,

    /// Suppress output from wrapped commands (podman, bootc)
    #[arg(short, long)]
    pub quiet: bool,

    /// Path to configuration file (overrides default /etc/trellis/trellis.toml)
    #[arg(long)]
    pub config_path: Option<PathBuf>,

    /// Skip root user check (for testing purposes)
    #[arg(long)]
    pub skip_root_check: bool,

    /// Run without interactive prompts (assume yes for all confirmations)
    #[arg(long)]
    pub non_interactive: bool,
}

#[derive(Subcommand, Clone, Debug)]
pub enum Commands {
    /// (Re-)Build pacstrap container that's used by the other commands
    BuildBuilder,
    /// Build all requested stages from files in --stages-dir
    Build {
        /// Resume a previously failed or interrupted build from the latest valid checkpoint
        #[arg(long)]
        resume: bool,
        /// Force resume even when the checkpoint is stale or potentially unsafe
        #[arg(long)]
        force_resume: bool,
        /// Resume from a specific named stage instead of auto-detecting
        #[arg(long, value_name = "STAGE")]
        resume_from: Option<String>,
    },
    /// Remove unused container images
    Clean {
        /// Preview cleanup without removing anything
        #[arg(long)]
        dry_run: bool,
    },
    /// Run cmd in the latest --rootfs-tag container
    Run { args: Vec<String> },
    /// A macro command that runs build and bootc upgrade
    Update {
        /// Resume a previously failed or interrupted build from the latest valid checkpoint
        #[arg(long)]
        resume: bool,
        /// Force resume even when the checkpoint is stale or potentially unsafe
        #[arg(long)]
        force_resume: bool,
        /// Resume from a specific named stage instead of auto-detecting
        #[arg(long, value_name = "STAGE")]
        resume_from: Option<String>,
    },
    /// Generate a bootable disk image from a built container
    Image {
        /// Build the rootfs container before generating the disk image
        #[arg(long)]
        build: bool,

        /// Container image tag to use (default: rootfs_tag from config)
        #[arg(long)]
        image: Option<String>,

        /// Output path for the generated disk image (default: ./{image-name}-{date}.img)
        #[arg(long)]
        output: Option<PathBuf>,

        /// Filesystem type for the root partition
        #[arg(long, default_value = "ext4")]
        filesystem: String,

        /// Disk image size in gigabytes (auto-detected from container if omitted)
        #[arg(long)]
        size: Option<u64>,

        /// Root password to set in the generated image
        #[arg(long)]
        root_password: Option<String>,
    },
}
