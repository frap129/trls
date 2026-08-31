//! Trellis: Multi-stage bootc container build orchestration for Arch Linux.
//!
//! This crate provides the core functionality for managing multi-stage Podman builds
//! with persistent caching, resume checkpoints, and automatic cleanup. It is designed
//! for building bootc-based Arch Linux container images with complex stage dependencies.
//!
//! # Key Components
//!
//! - [`TrellisApp`] - Main application entry point for CLI operations
//! - [`ContainerfileDiscovery`] - Discovers and validates Containerfiles in source directories
//! - [`ContainerBuilder`] - Executes multi-stage container builds with caching
//! - [`ContainerRunner`] - Runs commands inside built containers
//! - [`ImageCleaner`] - Manages cleanup of unused intermediate images

pub mod cli;
pub mod config;
pub mod trellis;

// Re-export main types for easier access
pub use crate::trellis::discovery::ContainerfileDiscovery;
pub use crate::trellis::{
    ContainerBuilder, ContainerRunner, ImageCleaner, NonInteractiveUserInteraction,
    RealUserInteraction, RepoManager, Trellis, TrellisApp, UserInteraction,
};
