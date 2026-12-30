// SPDX-License-Identifier: GPL-3.0-or-later
//! AAA tests for the `dpkg-depcheck` binary (faithful port of the
//! devscripts 2.26.x perl tool).  Differential-verified against the real
//! implementation (75 scenarios byte-identical); these tests pin the
//! stable CLI contract.

use std::process::Command;

fn depcheck(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_sigmaos-dpkg-depcheck"))
        .args(args)
        .output()
        .expect("spawn dpkg-depcheck")
}

#[test]
fn help_prints_usage_and_exits_zero() {
    let out = depcheck(&["--help"]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Usage:"));
    assert!(stdout.contains("--build-depends"));
    assert!(stdout.contains("warn-local"));
    assert!(stdout.contains("(disabled) also try to identify file"));
}

#[test]
fn version_prints_devscripts_banner() {
    let out = depcheck(&["--version"]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("This is $progname, from the Debian devscripts package"));
    assert!(stdout.contains("GNU General Public License, version 2 or later"));
}

#[test]
fn missing_command_exits_255_with_hint() {
    let out = depcheck(&[]);
    assert_eq!(out.status.code(), Some(255));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("You need to specify a command!"));
}

#[test]
fn unknown_long_option_prints_usage_and_exits_1() {
    let out = depcheck(&["--bogus"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Unknown option: bogus"));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Usage:"));
}

#[test]
fn ambiguous_prefix_lists_all_candidate_names() {
    let out = depcheck(&["--no"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Option no is ambiguous ("));
    assert!(stderr.contains("no-c-locale"));
    assert!(stderr.contains("nolist-files"));
}

#[test]
fn option_requiring_argument_reports_canonical_name() {
    let out = depcheck(&["--out"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Option output requires an argument"));
}

#[test]
fn bundled_short_option_reports_single_char() {
    let out = depcheck(&["-o"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Option o requires an argument"));
}

#[test]
fn unknown_feature_goes_through_getopt_error_path() {
    let out = depcheck(&["-f", "bogus", "/bin/true"]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Unknown feature bogus"));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Usage:"));
}

#[test]
fn no_conf_must_be_first_option() {
    let out = depcheck(&["--no-conf", "--no-conf", "/bin/true"]);
    assert_eq!(out.status.code(), Some(255));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--no-conf is only acceptable as the first command-line option"));
}

#[test]
fn strace_input_missing_file_exits_with_errno() {
    // perl `open FILE, $file or die` exits with $! (ENOENT = 2).
    let out = depcheck(&["-I", "/nonexistent-dpkg-depcheck-strace"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("Cannot open /nonexistent-dpkg-depcheck-strace for reading"));
}

#[test]
fn strace_input_parses_used_files() {
    // A minimal strace log; requires dpkg for package resolution.
    let dir = std::env::temp_dir().join(format!("depcheck-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let trace = dir.join("trace.txt");
    std::fs::write(
        &trace,
        "1 openat(AT_FDCWD, \"/etc/passwd\", O_RDONLY) = 3\n\
         2 execve(\"/bin/true\", [\"true\"], 0x0) = 0\n\
         3 open(\"/nonexistent-xyz\", O_RDONLY) = -1 ENOENT\n",
    )
    .unwrap();
    let out = depcheck(&["-I", trace.to_str().unwrap()]);
    let _ = std::fs::remove_dir_all(&dir);
    // rc is 0 when package DB is available; accept 0 only (dpkg is a
    // hard dependency of the tool, like the perl original).
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Packages used:"));
}
