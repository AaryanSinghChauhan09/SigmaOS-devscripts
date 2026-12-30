// SPDX-License-Identifier: GPL-3.0-or-later
//! AAA tests for the `dpkg-genbuilddeps` binary (faithful port of the
//! devscripts 2.26.x bash wrapper).  Differential-verified against the
//! real implementation (10 scenarios byte-identical); these tests pin
//! the stable CLI contract.

use std::path::PathBuf;
use std::process::Command;

fn genbuilddeps(args: &[&str], cwd: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_sigmaos-dpkg-genbuilddeps"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("spawn dpkg-genbuilddeps")
}

fn scratch_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "sigmaos-genbuilddeps-test-{}-{}",
        std::process::id(),
        tag
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

#[test]
fn help_prints_usage_and_exits_1() {
    // Arrange
    let dir = scratch_dir("help");
    // Act
    let out = genbuilddeps(&["--help"], &dir);
    // Assert
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Usage:"));
    assert!(stdout.contains("dpkg-genbuilddeps"));
    assert!(stdout.contains("-v, --version"));
}

#[test]
fn short_help_matches_long_help() {
    // Arrange
    let dir = scratch_dir("h");
    // Act
    let long = genbuilddeps(&["--help"], &dir);
    let short = genbuilddeps(&["-h"], &dir);
    // Assert
    assert_eq!(long.status.code(), Some(1));
    assert_eq!(short.status.code(), Some(1));
    assert_eq!(long.stdout, short.stdout);
}

#[test]
fn version_reports_wrapper_then_depcheck() {
    // Arrange — force dpkg-depcheck to be absent so both paths are deterministic
    let dir = scratch_dir("version");
    let mut cmd_env = std::collections::HashMap::new();
    cmd_env.insert("PATH", "/nonexistent".to_string());
    // Act
    let out = Command::new(env!("CARGO_BIN_EXE_sigmaos-dpkg-genbuilddeps"))
        .arg("--version")
        .current_dir(&dir)
        .env_clear()
        .envs(std::env::vars().filter(|(k, _)| k != "PATH"))
        .env("PATH", "/nonexistent")
        .output()
        .expect("spawn dpkg-genbuilddeps");
    let _ = cmd_env;
    // Assert — wrapper banner on stdout, bash-style not-found on stderr, rc 127
    assert_eq!(out.status.code(), Some(127));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("wrapper for dpkg-depcheck:"));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("line 21: dpkg-depcheck: command not found"));
}

#[test]
fn missing_debian_rules_exits_1_with_error() {
    // Arrange — empty dir: no debian/rules
    let dir = scratch_dir("norules");
    // Act
    let out = genbuilddeps(&[], &dir);
    // Assert
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("must be run in the source package directory"));
}

#[test]
fn non_executable_rules_is_rejected() {
    // Arrange — debian/rules exists but lacks +x (bash `-x` fails)
    let dir = scratch_dir("rules-nonexec");
    let debian = dir.join("debian");
    std::fs::create_dir_all(&debian).expect("mkdir debian");
    std::fs::write(debian.join("rules"), "#!/bin/sh\n").expect("write rules");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(debian.join("rules"), std::fs::Permissions::from_mode(0o644))
            .expect("chmod rules");
    }
    // Act
    let out = genbuilddeps(&[], &dir);
    // Assert
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("must be run in the source package directory"));
}
