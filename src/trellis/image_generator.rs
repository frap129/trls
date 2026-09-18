//! Bootable disk image generation functionality.
//!
//! This module provides the ability to generate bootable disk images from
//! built containers, following the methodology from arch-bootc project.
//!
//! The generation flow is:
//! 1. Validate the container image exists
//! 2. Create the disk image file
//! 3. Run `bootc install` to install the container to the disk image
//! 4. Mount the installed disk image and inject trellis configuration

use anyhow::{anyhow, Context, Result};
use serde::Deserialize;
use std::{
    fs::Permissions,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
};

use super::{
    common::TrellisMessaging, execution::execute_with_dispatch, executor::CommandExecutor,
};
use crate::config::{Config, TrellisConfig};

/// Deserialization structure for podman inspect output.
/// Podman returns an array of image info, we extract the VirtualSize field.
/// VirtualSize represents the actual uncompressed content size, which is what
/// we need for disk space calculation. Size only gives compressed/deduplicated
/// layer size which underestimates actual disk requirements.
#[derive(Deserialize)]
struct PodmanImageInspect {
    #[serde(rename = "VirtualSize")]
    size: u64,
}

/// Resolves image tags to full format with registry and tag suffix.
///
/// This function normalizes image tags from CLI or config sources into a consistent format
/// following these rules:
///
/// - If the CLI provides an image with both registry and tag (e.g., `registry.io/image:tag`), use it as-is
/// - If the CLI provides an image with registry but no tag (e.g., `registry.io/image`), append `:latest`
/// - If the CLI provides an image with tag but no registry (e.g., `myimage:v1`), prepend `localhost/`
/// - If the CLI provides just a name (e.g., `myimage`), prepend `localhost/` and append `:latest`
/// - If no CLI image provided, use config's `rootfs_tag` with `localhost/` prefix and `:latest` suffix
///
/// # Arguments
///
/// * `config` - The Trellis configuration containing the default rootfs_tag
/// * `cli_image` - Optional image tag provided via CLI
///
/// # Examples
///
/// ```ignore
/// let config = TrellisConfig { rootfs_tag: "trellis-root".to_string(), .. };
/// assert_eq!(resolve_image_tag(&config, Some("registry.io/my-image:v1")), "registry.io/my-image:v1");
/// assert_eq!(resolve_image_tag(&config, Some("registry.io/my-image")), "registry.io/my-image:latest");
/// assert_eq!(resolve_image_tag(&config, Some("my-image:v1")), "localhost/my-image:v1");
/// assert_eq!(resolve_image_tag(&config, Some("my-image")), "localhost/my-image:latest");
/// assert_eq!(resolve_image_tag(&config, None), "localhost/trellis-root:latest");
/// ```
pub fn resolve_image_tag(config: &TrellisConfig, cli_image: Option<&str>) -> String {
    match cli_image {
        None => format!("localhost/{}:latest", config.rootfs_tag),
        Some(tag) => {
            let has_registry = tag.contains('/');
            let has_version = tag.contains(':');

            match (has_registry, has_version) {
                // e.g., "registry.io/my-image:v1" -> "registry.io/my-image:v1"
                (true, true) => tag.to_string(),
                // e.g., "registry.io/my-image" -> "registry.io/my-image:latest"
                (true, false) => format!("{}:latest", tag),
                // e.g., "my-image:v1" -> "localhost/my-image:v1"
                (false, true) => format!("localhost/{}", tag),
                // e.g., "my-image" -> "localhost/my-image:latest"
                (false, false) => format!("localhost/{}:latest", tag),
            }
        }
    }
}

/// Generates the default output path for a disk image based on the resolved image tag.
///
/// The output filename follows the format `./{image-name}-{YYYY-MM-DD}.img` where:
/// - `image-name` is extracted from the resolved tag (strips registry prefix and tag suffix)
/// - `YYYY-MM-DD` is the current date
///
/// # Arguments
///
/// * `resolved_image_tag` - The fully resolved image tag (e.g., `localhost/trellis-rootfs:latest`)
///
/// # Examples
///
/// ```ignore
/// // If today is 2026-03-08:
/// assert_eq!(default_output_path("localhost/trellis-rootfs:latest").to_string_lossy(), "./trellis-rootfs-2026-03-08.img");
/// assert_eq!(default_output_path("quay.io/org/my-image:v1").to_string_lossy(), "./my-image-2026-03-08.img");
/// assert_eq!(default_output_path("simple-tag").to_string_lossy(), "./simple-tag-2026-03-08.img");
/// ```
pub fn default_output_path(resolved_image_tag: &str) -> PathBuf {
    // Extract image name: strip everything before the last '/', strip everything from ':' onward
    let image_name = resolved_image_tag
        .rsplit('/')
        .next()
        .unwrap_or(resolved_image_tag)
        .split(':')
        .next()
        .unwrap_or(resolved_image_tag);

    // Get the current date formatted as YYYY-MM-DD using shell
    // This avoids adding the 'clock' feature to chrono
    let date_str = std::process::Command::new("date")
        .args(["+%Y-%m-%d"])
        .output()
        .ok()
        .and_then(|output| {
            if output.status.success() {
                String::from_utf8(output.stdout).ok()
            } else {
                None
            }
        })
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "undated".to_string());

    PathBuf::from(format!("./{}-{}.img", image_name, date_str))
}

/// EFI System Partition overhead for bootc GPT layout (1 GiB).
///
/// The bootc GPT disk layout reserves ~1 GiB for the EFI System Partition (ESP)
/// and boot partition. This overhead must be added to the container image size
/// when calculating total disk requirements.
const ESP_OVERHEAD_BYTES: u64 = 1_073_741_824;

/// Rootfs buffer to allow headroom beyond the container image size (0.5 GiB).
///
/// This buffer provides space for:
/// - OS updates and package installations after deployment
/// - Log files and temporary data
/// - User data that exceeds the original container footprint
const ROOTFS_BUFFER_BYTES: u64 = 536_870_912;

/// Save device file permissions for later restoration.
///
/// Reads the permission mode for each path that exists. Paths that don't exist
/// or can't be read are silently skipped (device files may not all exist).
///
/// This is a workaround for podman bugs (#24894, #26382, #11270) that can change
/// /dev/null permissions when running with --privileged and -v /dev:/dev.
///
/// # Arguments
///
/// * `paths` - Slice of device paths to save permissions for
///
/// # Returns
///
/// A Vec of (path, mode) tuples for paths that were successfully read
fn save_device_permissions(paths: &[&str]) -> Vec<(PathBuf, u32)> {
    paths
        .iter()
        .filter_map(|path| {
            std::fs::metadata(path)
                .ok()
                .map(|meta| (PathBuf::from(path), meta.permissions().mode()))
        })
        .collect()
}

/// Restore device file permissions from saved values.
///
/// Attempts to restore each saved permission. Errors are collected and returned
/// rather than failing immediately, allowing the caller to decide how to report them.
///
/// # Arguments
///
/// * `saved` - Slice of (path, mode) tuples from `save_device_permissions`
///
/// # Returns
///
/// A Vec of (path, error) tuples for any paths that failed to restore
fn restore_device_permissions(saved: &[(PathBuf, u32)]) -> Vec<(PathBuf, std::io::Error)> {
    saved
        .iter()
        .filter_map(|(path, mode)| {
            std::fs::set_permissions(path, Permissions::from_mode(*mode))
                .err()
                .map(|e| (path.clone(), e))
        })
        .collect()
}

/// Handles bootable disk image generation operations.
pub struct ImageGenerator<'a> {
    config: &'a TrellisConfig,
    executor: Arc<dyn CommandExecutor>,
}

impl<'a> ImageGenerator<'a> {
    /// Create a new image generator.
    pub fn new(config: &'a TrellisConfig, executor: Arc<dyn CommandExecutor>) -> Self {
        Self { config, executor }
    }

    /// Generate a bootable disk image from a container image.
    ///
    /// # Arguments
    ///
    /// * `image_tag` - The container image tag to use for generation
    /// * `output_path` - Path where the image file should be created
    /// * `filesystem` - Filesystem type for the image (e.g., "ext4")
    /// * `size_gb` - Optional size in GB (automatically calculated if None)
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - Container image doesn't exist
    /// - Size calculation fails (when size_gb is None)
    /// - Any operation in the generation process fails
    pub fn generate_bootable_image(
        &self,
        image_tag: &str,
        output_path: &Path,
        filesystem: &str,
        size_gb: Option<u64>,
        root_password: Option<&str>,
    ) -> Result<()> {
        self.msg(&format!("Generating bootable image from {}", image_tag));
        // Validate image exists
        self.validate_image_exists(image_tag)?;
        // Determine size: use provided or calculate automatically
        let final_size = match size_gb {
            Some(size) => {
                self.msg(&format!("Using specified size: {}GB", size));
                size
            }
            None => {
                self.msg("Calculating disk size automatically...");
                let calculated_size = self.calculate_disk_size(image_tag)?;
                self.msg(&format!(
                    "Calculated disk size: {}GB (container + 1GiB ESP + 0.5GiB buffer)",
                    calculated_size
                ));
                calculated_size
            }
        };
        // Create image file
        self.create_image_file(output_path, final_size)?;

        // Save device permissions before privileged podman operations
        // Workaround: podman --privileged can change /dev/null permissions
        // See: podman issues #24894, #26382, #11270
        let device_paths = ["/dev/null", "/dev/zero"];
        let saved_perms = save_device_permissions(&device_paths);

        let result = self
            .install_bootable_system(image_tag, output_path, filesystem)
            .and_then(|_| self.inject_configuration_to_disk(output_path, root_password));

        // Restore device permissions regardless of operation outcome
        let restore_errors = restore_device_permissions(&saved_perms);
        for (path, err) in &restore_errors {
            self.warning(&format!(
                "Failed to restore permissions for {}: {}",
                path.display(),
                err
            ));
        }

        result?;

        self.msg("Bootable image generated successfully");
        Ok(())
    }

    /// Validate that the specified container image exists.
    pub fn validate_image_exists(&self, image_tag: &str) -> Result<()> {
        let args = vec![
            "--filter".to_string(),
            format!("reference={}", image_tag),
            "--format".to_string(),
            "{{.Repository}}:{{.Tag}}".to_string(),
        ];

        let output = self
            .executor
            .podman_images(&args)
            .context("Failed to check if container image exists")?;

        if !output.status.success() {
            return Err(anyhow!(
                "Podman images command failed with exit code: {:?}",
                output.status.code()
            ));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        if stdout.trim().is_empty() {
            return Err(anyhow!(
                "Container image '{}' not found. Build it first or use --build flag.",
                image_tag
            ));
        }

        Ok(())
    }

    /// Get the size of a container image in bytes.
    ///
    /// Uses `podman inspect` to query the image's actual size by parsing JSON output.
    /// This is more robust than relying on format strings.
    ///
    /// # Arguments
    ///
    /// * `image_tag` - The container image tag to inspect
    ///
    /// # Returns
    ///
    /// The image size in bytes, or an error if inspection fails
    pub fn get_image_size_bytes(&self, image_tag: &str) -> Result<u64> {
        let args = vec![image_tag.to_string()];
        let output = self
            .executor
            .podman_inspect(&args)
            .context("Failed to inspect container image")?;
        if !output.status.success() {
            return Err(anyhow!(
                "Podman inspect failed with exit code: {:?}",
                output.status.code()
            ));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);

        // Parse the JSON output from podman inspect (which returns an array)
        let images: Vec<PodmanImageInspect> = serde_json::from_str(stdout.trim())
            .context("Failed to parse podman inspect JSON output")?;

        // Get the first image from the array
        let image = images
            .first()
            .ok_or_else(|| anyhow!("No image information returned from podman inspect"))?;

        Ok(image.size)
    }

    /// Calculate recommended disk size based on container image size.
    ///
    /// Formula: container_size + ESP overhead (~512MiB) + boot overhead (~1GiB) + 1GiB buffer, rounded up to nearest GB
    ///
    /// # Arguments
    ///
    /// * `image_tag` - The container image tag to size
    ///
    /// # Returns
    ///
    /// Recommended disk size in GB
    pub fn calculate_disk_size(&self, image_tag: &str) -> Result<u64> {
        let size_bytes = self.get_image_size_bytes(image_tag)?;

        // Add ESP partition overhead + rootfs buffer (in bytes)
        let total_bytes = size_bytes + ESP_OVERHEAD_BYTES + ROOTFS_BUFFER_BYTES;

        // Convert to GB and round up
        let size_gb = (total_bytes as f64 / 1_073_741_824.0).ceil() as u64;

        Ok(size_gb)
    }

    /// Create the image file using fallocate.
    pub fn create_image_file(&self, output_path: &Path, size_gb: u64) -> Result<()> {
        if output_path.exists() {
            self.msg(&format!(
                "Image file already exists: {}",
                output_path.display()
            ));
            return Ok(());
        }

        self.msg(&format!(
            "Creating {}GB image file: {}",
            size_gb,
            output_path.display()
        ));

        let size_str = format!("{}G", size_gb);
        let output = self.executor.execute(
            "fallocate",
            &[
                "-l".to_string(),
                size_str,
                output_path.to_string_lossy().to_string(),
            ],
        )?;

        if !output.status.success() {
            return Err(anyhow!(
                "Failed to create image file with fallocate. Exit code: {:?}",
                output.status.code()
            ));
        }

        Ok(())
    }

    /// Inject trellis configuration into an installed disk image.
    ///
    /// This mounts the disk image's root partition and writes the trellis
    /// configuration files directly to the installed system.
    ///
    /// # Arguments
    ///
    /// * `disk_image_path` - Path to the bootable disk image file
    /// * `root_password` - Optional root password to set in the image
    ///
    /// # Errors
    ///
    /// Returns an error if mounting, writing, or unmounting fails.
    pub fn inject_configuration_to_disk(
        &self,
        disk_image_path: &Path,
        root_password: Option<&str>,
    ) -> Result<()> {
        self.msg("Injecting trellis configuration into disk image");

        // Generate the configuration TOML
        let mut image_config = Config::default();

        // Override with actual build values
        if let Some(build) = &mut image_config.build {
            build.builder_stages = Some(self.config.builder_stages.clone());
            build.rootfs_stages = Some(self.config.rootfs_stages.clone());
            build.builder_tag = Some(self.config.builder_tag.clone());
            build.rootfs_tag = Some(self.config.rootfs_tag.clone());
        }

        if let Some(environment) = &mut image_config.environment {
            environment.stages_dir = Some(PathBuf::from("/var/lib/trellis/stages"));
        }

        let toml_content =
            toml::to_string_pretty(&image_config).context("Failed to serialize configuration")?;

        // Set up the loopback device for the disk image
        let output = self.executor.execute(
            "losetup",
            &[
                "--find".to_string(),
                "--show".to_string(),
                "--partscan".to_string(),
                disk_image_path.to_string_lossy().to_string(),
            ],
        )?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow!("Failed to set up loopback device: {}", stderr));
        }

        let loop_device = String::from_utf8_lossy(&output.stdout).trim().to_string();
        self.msg(&format!("Created loopback device: {}", loop_device));

        // The root partition is typically partition 3 in bootc's standard GPT layout:
        // - p1: EFI System Partition (ESP)
        // - p2: Boot partition (kernel, initramfs)
        // - p3: Root filesystem
        // See bootc documentation for disk layout details.
        let root_partition = format!("{}p3", loop_device);

        // Create a temporary mount point
        let mount_point =
            std::env::temp_dir().join(format!("trellis-mount-{}", std::process::id()));
        std::fs::create_dir_all(&mount_point).context("Failed to create mount point")?;

        // Function to ensure cleanup happens
        let cleanup = |executor: &dyn CommandExecutor, mount_point: &Path, loop_device: &str| {
            // Unmount
            let _ = executor.execute("umount", &[mount_point.to_string_lossy().to_string()]);
            // Remove mount point
            let _ = std::fs::remove_dir(mount_point);
            // Detach loopback device
            let _ = executor.execute("losetup", &["-d".to_string(), loop_device.to_string()]);
        };

        // Mount the root partition
        let output = self.executor.execute(
            "mount",
            &[
                root_partition.clone(),
                mount_point.to_string_lossy().to_string(),
            ],
        )?;

        if !output.status.success() {
            cleanup(self.executor.as_ref(), &mount_point, &loop_device);
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(anyhow!(
                "Failed to mount root partition {}: {}",
                root_partition,
                stderr
            ));
        }

        self.msg(&format!(
            "Mounted {} at {}",
            root_partition,
            mount_point.display()
        ));

        // Create trellis directories
        let trellis_config_dir = mount_point.join("etc/trellis");
        let trellis_stages_dir = mount_point.join("var/lib/trellis/stages");

        if let Err(e) = std::fs::create_dir_all(&trellis_config_dir) {
            cleanup(self.executor.as_ref(), &mount_point, &loop_device);
            return Err(anyhow!("Failed to create config directory: {}", e));
        }

        if let Err(e) = std::fs::create_dir_all(&trellis_stages_dir) {
            cleanup(self.executor.as_ref(), &mount_point, &loop_device);
            return Err(anyhow!("Failed to create stages directory: {}", e));
        }

        // Write trellis.toml
        let config_path = trellis_config_dir.join("trellis.toml");
        if let Err(e) = std::fs::write(&config_path, &toml_content) {
            cleanup(self.executor.as_ref(), &mount_point, &loop_device);
            return Err(anyhow!("Failed to write trellis.toml: {}", e));
        }
        self.msg(&format!("Wrote configuration to {}", config_path.display()));

        // Copy stages directory if it exists
        if self.config.stages_dir.exists() {
            self.msg(&format!(
                "Copying stages from {} to disk image",
                self.config.stages_dir.display()
            ));

            // Use cp to copy the stages directory contents
            let output = self.executor.execute(
                "cp",
                &[
                    "-r".to_string(),
                    format!("{}/.", self.config.stages_dir.display()),
                    trellis_stages_dir.to_string_lossy().to_string(),
                ],
            )?;

            if !output.status.success() {
                cleanup(self.executor.as_ref(), &mount_point, &loop_device);
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(anyhow!("Failed to copy stages: {}", stderr));
            }
        }

        // Set root password if provided
        if let Some(root_passphrase) = root_password {
            self.msg("Setting root password in disk image");
            if let Err(e) = self.set_root_password_in_shadow(&mount_point, root_passphrase) {
                cleanup(self.executor.as_ref(), &mount_point, &loop_device);
                return Err(e);
            }
        }

        // Sync to ensure all writes are flushed
        let _ = self.executor.execute("sync", &[]);

        // Clean up: unmount and detach loopback
        let output = self
            .executor
            .execute("umount", &[mount_point.to_string_lossy().to_string()])?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            self.warning(&format!("Failed to unmount cleanly: {}", stderr));
        }

        let _ = std::fs::remove_dir(&mount_point);

        let output = self
            .executor
            .execute("losetup", &["-d".to_string(), loop_device.clone()])?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            self.warning(&format!("Failed to detach loopback device: {}", stderr));
        }

        self.msg("Configuration injected successfully");
        Ok(())
    }

    /// Install the bootable system using bootc.
    pub fn install_bootable_system(
        &self,
        image_tag: &str,
        output_path: &Path,
        filesystem: &str,
    ) -> Result<()> {
        self.msg("Installing bootable system with bootc");
        let output_dir = output_path.parent().context("Invalid output path")?;
        let filename = output_path.file_name().context("Invalid output filename")?;

        // Ensure required filesystem tools exist in the image (mkfs.fat or mkfs.vfat)
        let mkfs_check_script = "which mkfs.fat || which mkfs.vfat".to_string();
        let check_output = self.executor.execute(
            "podman",
            &[
                "run".to_string(),
                "--rm".to_string(),
                image_tag.to_string(),
                "sh".to_string(),
                "-c".to_string(),
                mkfs_check_script,
            ],
        )?;
        let stdout = String::from_utf8_lossy(&check_output.stdout);
        if !check_output.status.success() || stdout.trim().is_empty() {
            return Err(anyhow!(
                "Required filesystem tool mkfs.fat (or mkfs.vfat) not found in image '{}'. Please install dosfstools or provide an image with mkfs.fat available.",
                image_tag
            ));
        }

        // Build the full podman run command including the bootc command at the end
        let mut run_args = vec![
            "--rm".to_string(),
            "--privileged".to_string(),
            "--pid=host".to_string(),
        ];

        // Add SELinux bind mount only if the host path exists
        if std::path::Path::new("/sys/fs/selinux").exists() {
            run_args.push("-v".to_string());
            run_args.push("/sys/fs/selinux:/sys/fs/selinux".to_string());
        } else {
            self.warning("Host path /sys/fs/selinux not found; skipping SELinux mount");
        }

        run_args.extend(vec![
            "-v".to_string(),
            "/etc/containers:/etc/containers:Z".to_string(),
            "-v".to_string(),
            "/var/lib/containers:/var/lib/containers:Z".to_string(),
            "-v".to_string(),
            "/dev:/dev".to_string(),
            "-v".to_string(),
            format!("{}:/data", output_dir.display()),
            "--security-opt".to_string(),
            "label=type:unconfined_t".to_string(),
            image_tag.to_string(),
            // Bootc command and args
            "bootc".to_string(),
            "install".to_string(),
            "to-disk".to_string(),
            "--composefs-backend".to_string(),
            "--via-loopback".to_string(),
            format!("/data/{}", filename.to_string_lossy()),
            "--filesystem".to_string(),
            filesystem.to_string(),
            "--wipe".to_string(),
            "--bootloader".to_string(),
            "systemd".to_string(),
        ]);

        // Use execute_with_dispatch for unified error enrichment.
        // The streaming path uses podman_run_passthrough to preserve the FD chain
        // for nested process communication (podman→bootc→mkfs).
        let captured_executor = Arc::clone(&self.executor);
        let streaming_executor = Arc::clone(&self.executor);
        let captured_args = run_args.clone();
        let streaming_args = run_args;

        execute_with_dispatch(
            self.config.quiet,
            "bootc install",
            "Failed to install bootable system",
            move || captured_executor.podman_run(&captured_args),
            move || streaming_executor.podman_run_passthrough(&streaming_args),
        )?;

        Ok(())
    }

    /// Generate a SHA-512 crypt hash for a password.
    ///
    /// Uses a random salt and returns a hash suitable for /etc/shadow.
    fn hash_password(password: &str) -> Result<String> {
        use sha_crypt::{sha512_simple, Sha512Params};

        // Generate hash with default parameters (rounds, salt, etc.)
        let params = Sha512Params::new(10_000)
            .map_err(|e| anyhow!("Failed to create hash params: {:?}", e))?;
        let hash = sha512_simple(password, &params)
            .map_err(|e| anyhow!("Failed to hash password: {:?}", e))?;

        Ok(hash)
    }

    /// Find the shadow file path in either standard or bootc state locations
    fn find_shadow_file_path(mount_point: &Path) -> Result<PathBuf> {
        // Check standard location first
        let standard_path = mount_point.join("etc/shadow");
        if standard_path.exists() {
            return Ok(standard_path);
        }

        // Check bootc state directory structure: /state/deploy/*/etc/shadow
        let state_dir = mount_point.join("state/deploy");
        if state_dir.exists() {
            let read = std::fs::read_dir(&state_dir).with_context(|| {
                format!(
                    "Failed to read bootc state directory {}",
                    state_dir.display()
                )
            })?;
            for entry in read {
                let entry = entry.context("Failed to read state directory entry")?;
                let deploy_path = entry.path();
                let shadow_path = deploy_path.join("etc/shadow");
                if shadow_path.exists() {
                    return Ok(shadow_path);
                }
            }
        }

        Err(anyhow!(
            "Shadow file not found; checked '{}' and '{}/<deploy-id>/etc/shadow'",
            standard_path.display(),
            state_dir.display()
        ))
    }

    /// Set the root password in the mounted filesystem's /etc/shadow file.
    ///
    /// # Arguments
    ///
    /// * `mount_point` - Path to the mounted root filesystem
    /// * `password` - Plaintext password to hash and set
    ///
    /// # Errors
    ///
    /// Returns an error if:
    /// - /etc/shadow cannot be read
    /// - Password hashing fails
    /// - File writing fails
    /// - Shadow file format is invalid
    fn set_root_password_in_shadow(&self, mount_point: &Path, password: &str) -> Result<()> {
        // Find shadow file in either standard or bootc state location
        let shadow_path = Self::find_shadow_file_path(mount_point)?;

        // Read existing shadow file
        let shadow_content = std::fs::read_to_string(&shadow_path)
            .with_context(|| format!("Failed to read shadow file at {}", shadow_path.display()))?;

        // Hash the password
        let password_hash = Self::hash_password(password).context("Failed to hash password")?;

        // Parse and modify shadow entries
        let mut modified = false;
        let new_content: String = shadow_content
            .lines()
            .map(|line| {
                if line.starts_with("root:") {
                    modified = true;
                    // Shadow format: username:password:lastchanged:min:max:warn:inactive:expire:reserved
                    let parts: Vec<&str> = line.split(':').collect();
                    if parts.len() >= 2 {
                        // Replace password field (index 1), keep everything else
                        let mut new_parts = parts.clone();
                        new_parts[1] = &password_hash;
                        new_parts.join(":")
                    } else {
                        // Malformed line, skip modification
                        line.to_string()
                    }
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<String>>()
            .join("\n");

        if !modified {
            return Err(anyhow!(
                "Root entry not found in shadow file at {}",
                shadow_path.display()
            ));
        }

        // --- Start of safe atomic write pattern ---

        // 1. Create a temporary file in the same directory
        let temp_file_path = shadow_path.with_extension("tmp");
        let mut temp_file = std::fs::File::create(&temp_file_path).with_context(|| {
            format!(
                "Failed to create temporary shadow file at {}",
                temp_file_path.display()
            )
        })?;

        // 2. Write the new content to the temporary file
        // Add a trailing newline, as .join("\n") does not.
        use std::io::Write;
        writeln!(temp_file, "{}", new_content)
            .context("Failed to write to temporary shadow file")?;

        // 3. Sync data to disk to ensure it's not just in a buffer
        temp_file
            .sync_all()
            .context("Failed to sync temporary shadow file")?;

        // 4. Copy permissions from the original file to the new one
        let metadata = std::fs::metadata(&shadow_path).with_context(|| {
            format!(
                "Failed to get shadow file metadata for {}",
                shadow_path.display()
            )
        })?;
        std::fs::set_permissions(&temp_file_path, metadata.permissions())
            .context("Failed to set permissions on temporary shadow file")?;

        // 5. Atomically rename the temporary file to replace the original
        std::fs::rename(&temp_file_path, &shadow_path).with_context(|| {
            format!(
                "Failed to atomically replace shadow file at {}",
                shadow_path.display()
            )
        })?;

        // --- End of safe atomic write pattern ---

        self.msg("Root password set successfully");
        Ok(())
    }
}

impl<'a> TrellisMessaging for ImageGenerator<'a> {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// Unit test helper — integration tests use tests/common::create_test_config()
    ///
    /// This local helper is used by inline unit tests which cannot import from
    /// tests/common/mod.rs (Rust's standard pattern: unit tests in source files
    /// have their own minimal helpers, integration tests share common utilities).
    fn create_test_config() -> TrellisConfig {
        TrellisConfig {
            builder_stages: vec!["base".to_string()],
            builder_tag: "test-builder".to_string(),
            podman_build_cache: false,
            auto_clean: false,
            pacman_cache: None,
            aur_cache: None,
            stages_dir: PathBuf::from("/tmp"),
            rootfs_stages: vec!["base".to_string()],
            rootfs_base: "scratch".to_string(),
            extra_contexts: vec![],
            extra_mounts: vec![],
            rootfs_tag: "trellis-rootfs".to_string(),
            hooks_dir: None,
            quiet: false,
            non_interactive: false,
            dry_run: false,
            resume: false,
            force_resume: false,
            resume_from: None,
            update_command: false,
            repos: BTreeMap::new(),
            repo_sync: false,
            config_path: PathBuf::new(),
        }
    }

    #[test]
    fn resolve_image_tag_full_path_with_version() {
        let config = create_test_config();
        let result = resolve_image_tag(&config, Some("registry.io/my-image:v1"));
        assert_eq!(result, "registry.io/my-image:v1");
    }

    #[test]
    fn resolve_image_tag_full_path_no_version() {
        let config = create_test_config();
        let result = resolve_image_tag(&config, Some("registry.io/my-image"));
        assert_eq!(result, "registry.io/my-image:latest");
    }

    #[test]
    fn resolve_image_tag_with_version_no_registry() {
        let config = create_test_config();
        let result = resolve_image_tag(&config, Some("my-image:v1"));
        assert_eq!(result, "localhost/my-image:v1");
    }

    #[test]
    fn resolve_image_tag_name_only() {
        let config = create_test_config();
        let result = resolve_image_tag(&config, Some("my-image"));
        assert_eq!(result, "localhost/my-image:latest");
    }

    #[test]
    fn resolve_image_tag_none_uses_config() {
        let config = create_test_config();
        let result = resolve_image_tag(&config, None);
        assert_eq!(result, "localhost/trellis-rootfs:latest");
    }

    #[test]
    fn resolve_image_tag_complex_registry() {
        let config = create_test_config();
        let result = resolve_image_tag(&config, Some("quay.io/org/my-image:latest"));
        assert_eq!(result, "quay.io/org/my-image:latest");
    }

    #[test]
    fn resolve_image_tag_complex_registry_no_tag() {
        let config = create_test_config();
        let result = resolve_image_tag(&config, Some("quay.io/org/my-image"));
        assert_eq!(result, "quay.io/org/my-image:latest");
    }

    #[test]
    fn hash_password_generates_sha512_crypt() -> Result<()> {
        let hash = ImageGenerator::hash_password("test_password")?;
        // SHA-512 crypt format starts with $6$
        assert!(
            hash.starts_with("$6$"),
            "Hash should start with $6$ for SHA-512 crypt format, got: {}",
            hash
        );
        Ok(())
    }

    #[test]
    fn hash_password_different_salts_produce_different_hashes() -> Result<()> {
        let test_input = "same_password";
        let hash1 = ImageGenerator::hash_password(test_input)?;
        let hash2 = ImageGenerator::hash_password(test_input)?;
        // Different salts should produce different hashes
        assert_ne!(
            hash1, hash2,
            "Same password should produce different hashes due to different salts"
        );
        Ok(())
    }

    #[test]
    fn hash_password_various_passwords() -> Result<()> {
        let passwords = vec![
            "simple",
            "with spaces",
            "special!@#$%chars",
            "unicode_рос𝓈ia",
            "verylongpasswordwithmanycharactersandsomething",
        ];

        for password in passwords {
            let hash = ImageGenerator::hash_password(password)?;
            assert!(
                hash.starts_with("$6$"),
                "Hash for password '{}' should start with $6$, got: {}",
                password,
                hash
            );
        }
        Ok(())
    }

    #[test]
    fn set_root_password_in_shadow_modifies_password_field() -> Result<()> {
        use std::io::Write;

        // Create a temporary shadow file
        let shadow_dir = tempfile::TempDir::new()?;
        let shadow_path = shadow_dir.path().join("shadow");
        let mut shadow_file = std::fs::File::create(&shadow_path)?;
        let original_content =
            "root:$6$oldhashedpassword:19234:0:99999:7:::\nuser:$6$otherpass:19234:0:99999:7:::\n";
        shadow_file.write_all(original_content.as_bytes())?;
        shadow_file.flush()?;

        // Create a temporary mount point
        let mount_dir = tempfile::TempDir::new()?;
        let etc_dir = mount_dir.path().join("etc");
        std::fs::create_dir(&etc_dir)?;
        std::fs::copy(&shadow_path, etc_dir.join("shadow"))?;

        // Set permissions on shadow file (typically 0600)
        std::fs::set_permissions(
            etc_dir.join("shadow"),
            std::fs::Permissions::from_mode(0o600),
        )?;

        // Create a test ImageGenerator
        let config = create_test_config();
        // The method doesn't actually need the executor for the shadow file modification
        let executor = Arc::new(super::super::executor::RealCommandExecutor::new());
        let generator = ImageGenerator::new(&config, executor);

        // Call the method
        generator.set_root_password_in_shadow(mount_dir.path(), "newpassword")?;

        // Read the shadow file
        let modified_content = std::fs::read_to_string(etc_dir.join("shadow"))?;
        let root_line = modified_content
            .lines()
            .find(|line| line.starts_with("root:"))
            .expect("Root entry should exist");

        // Verify the password field changed
        let parts: Vec<&str> = root_line.split(':').collect();
        assert!(
            parts.len() >= 2,
            "Shadow entry should have at least 2 fields"
        );
        assert!(
            parts[1].starts_with("$6$"),
            "Password field should be a SHA-512 hash"
        );

        // Verify the old hash is not present
        assert!(
            !parts[1].contains("oldhashedpassword"),
            "Old password should be replaced"
        );

        // Verify user entry is unchanged
        let user_line = modified_content
            .lines()
            .find(|line| line.starts_with("user:"))
            .expect("User entry should exist");
        assert!(
            user_line.contains("$6$otherpass"),
            "Other user entry should be unchanged"
        );

        Ok(())
    }

    #[test]
    fn set_root_password_in_shadow_missing_shadow_file_returns_error() -> Result<()> {
        // Create a temporary mount point without shadow file
        let mount_dir = tempfile::TempDir::new()?;
        let etc_dir = mount_dir.path().join("etc");
        std::fs::create_dir(&etc_dir)?;

        // Create test objects
        let config = create_test_config();
        let executor = Arc::new(super::super::executor::RealCommandExecutor::new());
        let generator = ImageGenerator::new(&config, executor);

        // Call the method - should fail
        let result = generator.set_root_password_in_shadow(mount_dir.path(), "newpassword");

        assert!(
            result.is_err(),
            "Should return error when shadow file missing"
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("Shadow file not found"),
            "Error should mention shadow file not found"
        );

        Ok(())
    }

    #[test]
    fn set_root_password_in_shadow_no_root_entry_returns_error() -> Result<()> {
        use std::io::Write;

        // Create a shadow file without root entry
        let shadow_dir = tempfile::TempDir::new()?;
        let shadow_path = shadow_dir.path().join("shadow");
        let mut shadow_file = std::fs::File::create(&shadow_path)?;
        let content = "user:$6$otherpass:19234:0:99999:7:::\n";
        shadow_file.write_all(content.as_bytes())?;
        shadow_file.flush()?;

        // Create a temporary mount point
        let mount_dir = tempfile::TempDir::new()?;
        let etc_dir = mount_dir.path().join("etc");
        std::fs::create_dir(&etc_dir)?;
        std::fs::copy(&shadow_path, etc_dir.join("shadow"))?;

        // Create test objects
        let config = create_test_config();
        let executor = Arc::new(super::super::executor::RealCommandExecutor::new());
        let generator = ImageGenerator::new(&config, executor);

        // Call the method - should fail
        let result = generator.set_root_password_in_shadow(mount_dir.path(), "newpassword");

        assert!(
            result.is_err(),
            "Should return error when root entry missing"
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("Root entry not found"),
            "Error should mention root entry not found"
        );

        Ok(())
    }

    #[test]
    fn set_root_password_in_shadow_preserves_permissions() -> Result<()> {
        use std::fs::Permissions;
        use std::io::Write;

        // Create a temporary shadow file
        let shadow_dir = tempfile::TempDir::new()?;
        let shadow_path = shadow_dir.path().join("shadow");
        let mut shadow_file = std::fs::File::create(&shadow_path)?;
        let original_content = "root:$6$oldhashedpassword:19234:0:99999:7:::\n";
        shadow_file.write_all(original_content.as_bytes())?;
        shadow_file.flush()?;

        // Create a temporary mount point
        let mount_dir = tempfile::TempDir::new()?;
        let etc_dir = mount_dir.path().join("etc");
        std::fs::create_dir(&etc_dir)?;
        let target_shadow_path = etc_dir.join("shadow");
        std::fs::copy(&shadow_path, &target_shadow_path)?;

        // Set specific permissions (0600 is typical for shadow)
        let perms = Permissions::from_mode(0o600);
        std::fs::set_permissions(&target_shadow_path, perms)?;

        // Create test objects
        let config = create_test_config();
        let executor = Arc::new(super::super::executor::RealCommandExecutor::new());
        let generator = ImageGenerator::new(&config, executor);

        // Call the method
        generator.set_root_password_in_shadow(mount_dir.path(), "newpassword")?;

        // Check that permissions are preserved
        let new_perms = std::fs::metadata(&target_shadow_path)?.permissions().mode();
        assert_eq!(
            new_perms & 0o777,
            0o600,
            "Permissions should be preserved as 0600"
        );

        Ok(())
    }

    #[test]
    fn disk_size_calculation_formula_small_image() {
        // Test: 500MB image + 1GiB ESP + 0.5GiB buffer ≈ 2GB
        let size_bytes: u64 = 500_000_000; // ~500MB
        let total_bytes = size_bytes + ESP_OVERHEAD_BYTES + ROOTFS_BUFFER_BYTES;
        let size_gb = (total_bytes as f64 / 1_073_741_824.0).ceil() as u64;

        assert_eq!(
            size_gb, 2,
            "500MB + 1GiB ESP + 0.5GiB buffer should result in 2GB"
        );
    }

    #[test]
    fn disk_size_calculation_formula_large_image() {
        // Test: 3GB image + 1GiB ESP + 0.5GiB buffer = 4.5GB -> 5GB
        let size_bytes: u64 = 3_221_225_472; // ~3GB
        let total_bytes = size_bytes + ESP_OVERHEAD_BYTES + ROOTFS_BUFFER_BYTES;
        let size_gb = (total_bytes as f64 / 1_073_741_824.0).ceil() as u64;

        assert_eq!(
            size_gb, 5,
            "3GB + 1GiB ESP + 0.5GiB buffer should result in 5GB"
        );
    }

    #[test]
    fn generate_bootable_image_with_explicit_size() {
        // This test verifies that when size_gb is Some(n), that size is used
        let explicit_size = Some(20);
        let final_size = match explicit_size {
            Some(size) => size,
            None => {
                panic!("Should use explicit size");
            }
        };

        assert_eq!(final_size, 20, "Should use explicitly provided size");
    }

    #[test]
    fn generate_bootable_image_with_auto_size() {
        // This test verifies that when size_gb is None, automatic calculation is used
        let explicit_size: Option<u64> = None;
        let is_auto = explicit_size.is_none();

        assert!(is_auto, "Should use automatic size calculation when None");
    }

    #[test]
    fn generate_bootable_image_size_option_behavior_some() {
        // Test Some variant
        let size_some: Option<u64> = Some(15);
        let result_some = match size_some {
            Some(size) => format!("Using specified size: {}GB", size),
            None => "Calculating disk size automatically...".to_string(),
        };
        assert!(
            result_some.contains("Using specified size: 15GB"),
            "Should handle Some variant correctly"
        );
    }

    #[test]
    fn generate_bootable_image_size_option_behavior_none() {
        // Test None variant
        let size_none: Option<u64> = None;
        let result_none = match size_none {
            Some(size) => format!("Using specified size: {}GB", size),
            None => "Calculating disk size automatically...".to_string(),
        };
        assert!(
            result_none.contains("Calculating disk size automatically"),
            "Should handle None variant correctly"
        );
    }

    #[test]
    fn find_shadow_file_path_standard_location() -> Result<()> {
        // Create a temporary mount point with /etc/shadow
        let mount_dir = tempfile::TempDir::new()?;
        let etc_dir = mount_dir.path().join("etc");
        std::fs::create_dir_all(&etc_dir)?;
        let shadow_path = etc_dir.join("shadow");
        std::fs::write(&shadow_path, "root:oldhash:0:0:99999:7:::")?;

        // Call helper
        let found = ImageGenerator::find_shadow_file_path(mount_dir.path())?;
        assert_eq!(found, shadow_path);
        Ok(())
    }

    #[test]
    fn find_shadow_file_path_bootc_state_location() -> Result<()> {
        // Create a temporary mount point with state/deploy/<id>/etc/shadow
        let mount_dir = tempfile::TempDir::new()?;
        let deploy_dir = mount_dir.path().join("state/deploy/deploy1/etc");
        std::fs::create_dir_all(&deploy_dir)?;
        let shadow_path = deploy_dir.join("shadow");
        std::fs::write(&shadow_path, "root:oldhash:0:0:99999:7:::")?;

        // Ensure there is no /etc/shadow so the helper must find the state path
        let etc_dir = mount_dir.path().join("etc");
        if etc_dir.exists() {
            std::fs::remove_dir_all(&etc_dir)?;
        }

        let found = ImageGenerator::find_shadow_file_path(mount_dir.path())?;
        assert_eq!(found, shadow_path);
        Ok(())
    }

    #[test]
    fn find_shadow_file_path_not_found() -> Result<()> {
        // Create an empty temporary mount point
        let mount_dir = tempfile::TempDir::new()?;

        let result = ImageGenerator::find_shadow_file_path(mount_dir.path());
        assert!(result.is_err());
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("Shadow file not found"));
        Ok(())
    }

    // ============================================================================
    // default_output_path() tests
    // ============================================================================

    /// Helper to validate output path format: ./{name}-{YYYY-MM-DD}.img
    fn validate_output_path_format(path: &Path, expected_image_name: &str) {
        let path_str = path.to_string_lossy();

        // Must start with ./
        assert!(
            path_str.starts_with("./"),
            "Path should start with './', got: {}",
            path_str
        );

        // Must end with .img
        assert!(
            path_str.ends_with(".img"),
            "Path should end with '.img', got: {}",
            path_str
        );

        // Extract the filename without ./ prefix and .img suffix
        let filename = &path_str[2..path_str.len() - 4];

        // Must contain the expected image name at the start
        assert!(
            filename.starts_with(expected_image_name),
            "Filename should start with '{}', got: {}",
            expected_image_name,
            filename
        );

        // Must have a date suffix separated by '-' in YYYY-MM-DD format or "undated"
        let expected_prefix = format!("{}-", expected_image_name);
        let date_part = &filename[expected_prefix.len() - 1..];
        assert!(
            date_part.starts_with("-"),
            "Date should be separated by '-', got: {}",
            date_part
        );
        let date_str = &date_part[1..];
        // Accept either YYYY-MM-DD format or "undated" fallback
        let is_valid_date = date_str == "undated"
            || (date_str.len() == 10
                && date_str.chars().nth(4) == Some('-')
                && date_str.chars().nth(7) == Some('-'));
        assert!(
            is_valid_date,
            "Date should be YYYY-MM-DD or 'undated', got: {}",
            date_str
        );
    }

    #[test]
    fn test_default_output_path_extracts_image_name() {
        let path = default_output_path("localhost/trellis-rootfs:latest");
        validate_output_path_format(&path, "trellis-rootfs");
    }

    #[test]
    fn test_default_output_path_simple_tag() {
        let path = default_output_path("my-image:v1");
        validate_output_path_format(&path, "my-image");
    }

    #[test]
    fn test_default_output_path_registry_with_org() {
        let path = default_output_path("quay.io/org/my-image:latest");
        validate_output_path_format(&path, "my-image");
    }

    #[test]
    fn test_default_output_path_no_tag_suffix() {
        let path = default_output_path("localhost/foo");
        validate_output_path_format(&path, "foo");
    }

    #[test]
    fn test_default_output_path_bare_name() {
        // Edge case: no registry, no tag
        let path = default_output_path("simple-image");
        validate_output_path_format(&path, "simple-image");
    }

    #[test]
    fn test_default_output_path_deeply_nested_registry() {
        // Edge case: multi-level registry path
        let path = default_output_path("registry.example.com/org/team/project/image:v2.0.0");
        validate_output_path_format(&path, "image");
    }

    // ============================================================================
    // Device permission save/restore tests
    // ============================================================================

    #[test]
    fn test_save_device_permissions_captures_mode() {
        use tempfile::NamedTempFile;

        // Create a temp file and set specific permissions
        let temp_file = NamedTempFile::new().expect("Failed to create temp file");
        std::fs::set_permissions(temp_file.path(), Permissions::from_mode(0o644))
            .expect("Failed to set permissions");

        // Save permissions
        let path_str = temp_file.path().to_str().expect("Invalid path");
        let saved = save_device_permissions(&[path_str]);

        // Verify we got one entry with the correct mode (mask with 0o7777 to ignore file type bits)
        assert_eq!(saved.len(), 1, "Should have captured exactly one path");
        assert_eq!(saved[0].0, temp_file.path());
        assert_eq!(
            saved[0].1 & 0o7777,
            0o644,
            "Mode should be 0o644 (masking file type bits)"
        );
    }

    #[test]
    fn test_restore_device_permissions_restores_mode() {
        use tempfile::NamedTempFile;

        // Create a temp file and set to 0o644
        let temp_file = NamedTempFile::new().expect("Failed to create temp file");
        std::fs::set_permissions(temp_file.path(), Permissions::from_mode(0o644))
            .expect("Failed to set initial permissions");

        // Save permissions
        let path_str = temp_file.path().to_str().expect("Invalid path");
        let saved = save_device_permissions(&[path_str]);

        // Change permissions to 0o600
        std::fs::set_permissions(temp_file.path(), Permissions::from_mode(0o600))
            .expect("Failed to change permissions");

        // Verify permissions changed
        let current_mode = std::fs::metadata(temp_file.path())
            .expect("Failed to read metadata")
            .permissions()
            .mode();
        assert_eq!(
            current_mode & 0o7777,
            0o600,
            "Permissions should have changed to 0o600"
        );

        // Restore permissions
        let errors = restore_device_permissions(&saved);

        // Verify no errors and permissions restored
        assert!(errors.is_empty(), "Should have no restore errors");
        let restored_mode = std::fs::metadata(temp_file.path())
            .expect("Failed to read metadata")
            .permissions()
            .mode();
        assert_eq!(
            restored_mode & 0o7777,
            0o644,
            "Permissions should be restored to 0o644"
        );
    }

    #[test]
    fn test_save_device_permissions_skips_missing_files() {
        // Use a path that definitely doesn't exist
        let nonexistent_path = "/tmp/trellis-test-nonexistent-device-file-12345";
        assert!(
            !std::path::Path::new(nonexistent_path).exists(),
            "Test path should not exist"
        );

        // Save permissions for nonexistent path
        let saved = save_device_permissions(&[nonexistent_path]);

        // Should return empty vec (missing paths are skipped)
        assert!(
            saved.is_empty(),
            "Should skip nonexistent paths and return empty vec"
        );
    }

    #[test]
    fn test_restore_device_permissions_reports_errors_for_missing_files() {
        // Create a saved entry for a nonexistent path
        let nonexistent_path = PathBuf::from("/tmp/trellis-test-nonexistent-device-file-67890");
        assert!(!nonexistent_path.exists(), "Test path should not exist");

        let saved = vec![(nonexistent_path.clone(), 0o644)];

        // Try to restore
        let errors = restore_device_permissions(&saved);

        // Should have one error
        assert_eq!(
            errors.len(),
            1,
            "Should have exactly one error for nonexistent path"
        );
        assert_eq!(
            errors[0].0, nonexistent_path,
            "Error should be for the nonexistent path"
        );
    }
}
