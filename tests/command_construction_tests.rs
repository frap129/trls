//! Command construction tests for Podman command building.
//!
//! This module verifies that command builders correctly construct Podman commands
//! with appropriate flags, arguments, and labels. These tests validate
//! ARGUMENT ASSEMBLY, not execution results.

use trellis::trellis::builder::PodmanCommandBuilder;
use trellis::trellis::runner::PodmanRunCommandBuilder;

// ============================================================================
// Build command label tests
// ============================================================================

#[test]
fn test_build_command_includes_label() {
    let args = PodmanCommandBuilder::new_build_command().build_args();

    assert!(
        args.contains(&"--label".to_string()),
        "Build command should include --label flag"
    );

    // Find the label value
    let label_idx = args
        .iter()
        .position(|a| a == "--label")
        .expect("--label not found");
    let label_value = &args[label_idx + 1];

    assert!(
        label_value.contains("io.trellis.managed=true"),
        "Build command should include io.trellis.managed=true label, got: {label_value}"
    );
}

// ============================================================================
// Build command cache flag tests
// ============================================================================

#[test]
fn test_build_command_includes_no_cache_flag() {
    // When cache is disabled (no_cache = true), should include --no-cache
    let args = PodmanCommandBuilder::new_build_command()
        .no_cache(true)
        .build_args();

    assert!(
        args.contains(&"--no-cache".to_string()),
        "Build command should include --no-cache when cache disabled"
    );
}

#[test]
fn test_build_command_excludes_no_cache_flag_when_caching() {
    // When cache is enabled (no_cache = false), should NOT include --no-cache
    let args = PodmanCommandBuilder::new_build_command()
        .no_cache(false)
        .build_args();

    assert!(
        !args.contains(&"--no-cache".to_string()),
        "Build command should NOT include --no-cache when cache enabled"
    );
}

#[test]
fn test_build_command_includes_layers_false_when_disabled() {
    // When layers is disabled, should include --layers=false
    let args = PodmanCommandBuilder::new_build_command()
        .layers(false)
        .build_args();

    assert!(
        args.contains(&"--layers=false".to_string()),
        "Build command should include --layers=false when layers disabled"
    );
}

#[test]
fn test_build_command_excludes_layers_flag_when_enabled() {
    // When layers is enabled (default), should NOT include --layers=false
    let args = PodmanCommandBuilder::new_build_command()
        .layers(true)
        .build_args();

    assert!(
        !args.contains(&"--layers=false".to_string()),
        "Build command should NOT include --layers=false when layers enabled"
    );
}

// ============================================================================
// Run command interactive flag tests
// ============================================================================

#[test]
fn test_run_command_includes_interactive_flags() {
    // When building with interactive(), should include -it
    let args = PodmanRunCommandBuilder::new()
        .interactive()
        .image("test-image")
        .run_args();

    assert!(
        args.contains(&"-it".to_string()),
        "Run command should include -it when interactive"
    );
}

#[test]
fn test_run_command_excludes_interactive_flags_when_not_added() {
    // When NOT building with interactive(), should NOT include -it
    let args = PodmanRunCommandBuilder::new()
        .image("test-image")
        .run_args();

    assert!(
        !args.contains(&"-it".to_string()),
        "Run command should NOT include -it when not in interactive mode"
    );
}

// ============================================================================
// Build command structure tests
// ============================================================================

#[test]
fn test_build_command_includes_network_host() {
    let args = PodmanCommandBuilder::new_build_command().build_args();

    assert!(
        args.contains(&"--net".to_string()),
        "Build command should include --net"
    );
    let net_idx = args.iter().position(|a| a == "--net").unwrap();
    assert_eq!(
        args[net_idx + 1],
        "host",
        "Build command should use host network"
    );
}

#[test]
fn test_build_command_includes_capabilities() {
    let args = PodmanCommandBuilder::new_build_command().build_args();

    // Should have --cap-add flags
    let cap_add_count = args.iter().filter(|a| *a == "--cap-add").count();
    assert!(
        cap_add_count >= 2,
        "Build command should include multiple --cap-add flags for sys_admin and mknod"
    );

    assert!(
        args.contains(&"sys_admin".to_string()),
        "Build command should include sys_admin capability"
    );
    assert!(
        args.contains(&"mknod".to_string()),
        "Build command should include mknod capability"
    );
}

#[test]
fn test_build_command_includes_squash() {
    let args = PodmanCommandBuilder::new_build_command().build_args();

    assert!(
        args.contains(&"--squash".to_string()),
        "Build command should include --squash"
    );
}

// ============================================================================
// Build command optional argument tests
// ============================================================================

#[test]
fn test_build_command_with_containerfile() {
    let args = PodmanCommandBuilder::new_build_command()
        .containerfile("/path/to/Containerfile.stage")
        .build_args();

    assert!(
        args.contains(&"-f".to_string()),
        "Build command should include -f for containerfile"
    );
    assert!(
        args.contains(&"/path/to/Containerfile.stage".to_string()),
        "Build command should include containerfile path"
    );
}

#[test]
fn test_build_command_with_build_arg() {
    let args = PodmanCommandBuilder::new_build_command()
        .build_arg("BASE_IMAGE", "localhost/test")
        .build_args();

    assert!(
        args.contains(&"--build-arg".to_string()),
        "Build command should include --build-arg"
    );
    assert!(
        args.contains(&"BASE_IMAGE=localhost/test".to_string()),
        "Build command should include build-arg value"
    );
}

#[test]
fn test_build_command_with_target() {
    let args = PodmanCommandBuilder::new_build_command()
        .target("final")
        .build_args();

    assert!(
        args.contains(&"--target".to_string()),
        "Build command should include --target"
    );
    assert!(
        args.contains(&"final".to_string()),
        "Build command should include target value"
    );
}

#[test]
fn test_build_command_with_tag() {
    let args = PodmanCommandBuilder::new_build_command()
        .tag("my-image:latest")
        .build_args();

    assert!(
        args.contains(&"-t".to_string()),
        "Build command should include -t for tag"
    );
    assert!(
        args.contains(&"my-image:latest".to_string()),
        "Build command should include tag value"
    );
}

// ============================================================================
// Run command structure tests
// ============================================================================

#[test]
fn test_run_command_includes_rm() {
    let args = PodmanRunCommandBuilder::new()
        .remove_on_exit()
        .image("test-image")
        .run_args();

    assert!(
        args.contains(&"--rm".to_string()),
        "Run command should include --rm"
    );
}

#[test]
fn test_run_command_with_args() {
    let user_args = vec!["echo".to_string(), "hello".to_string()];
    let args = PodmanRunCommandBuilder::new()
        .image("test-image")
        .args(&user_args)
        .run_args();

    assert!(
        args.contains(&"echo".to_string()),
        "Run command should include user args"
    );
    assert!(
        args.contains(&"hello".to_string()),
        "Run command should include user args"
    );
}

#[test]
fn test_run_command_arg_order() {
    // Image should come before user args
    let user_args = vec!["bash".to_string()];
    let args = PodmanRunCommandBuilder::new()
        .interactive()
        .image("my-image")
        .args(&user_args)
        .run_args();

    let image_idx = args.iter().position(|a| a == "my-image").unwrap();
    let bash_idx = args.iter().position(|a| a == "bash").unwrap();

    assert!(
        image_idx < bash_idx,
        "Image should come before user args, image at {image_idx}, bash at {bash_idx}"
    );
}
