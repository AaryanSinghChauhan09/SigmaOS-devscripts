// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]

//! Faithful port of `dpkg-genbuilddeps` (devscripts 2.26.x) — a bash
//! wrapper that runs `dpkg-depcheck -b dpkg-buildpackage -us -uc -b`.

use std::env;
use std::path::Path;
use std::process::{exit, Command};

/// Resolve the depcheck binary: SigmaOS ships the ported tool as
/// `sigmaos-dpkg-depcheck`; fall back to a system `dpkg-depcheck`
/// (upstream wrapper semantics) when the SigmaOS name is absent.
fn depcheck_command() -> Command {
    if Command::new("sigmaos-dpkg-depcheck")
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok()
    {
        return Command::new("sigmaos-dpkg-depcheck");
    }
    Command::new("dpkg-depcheck")
}

fn main() {
    let argv0 = env::args()
        .next()
        .unwrap_or_else(|| "dpkg-genbuilddeps".into());
    // ${0##*/} — basename of $0
    let progname = argv0
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("dpkg-genbuilddeps")
        .to_string();

    let args: Vec<String> = env::args().skip(1).collect();

    if !args.is_empty() {
        match args[0].as_str() {
            "-h" | "--help" => {
                println!(
                    "Usage: {progname} [options] [<arg> ...]\n\
                     Build package and generate build dependencies.\n\
                     All args are passed to dpkg-buildpackage.\n\
                     Options:\n   \
                       -h, --help     This help\n   \
                       -v, --version  Report version and exit"
                );
                exit(1);
            }
            "-v" | "--version" => {
                println!("{progname} wrapper for dpkg-depcheck:");
                // set -e: a failing dpkg-depcheck aborts with its status;
                // on success the script still exits 1.
                match depcheck_command().arg("--version").status() {
                    Ok(s) if s.success() => exit(1),
                    Ok(s) => exit(s.code().unwrap_or(1)),
                    Err(_) => {
                        // bash line 21 under `set -e` propagates 127
                        eprintln!("{argv0}: line 21: dpkg-depcheck: command not found");
                        exit(127);
                    }
                }
            }
            _ => {}
        }
    }

    // bash `-x debian/rules`: true for executables and directories alike
    let rules_ok = Path::new("debian/rules")
        .metadata()
        .map(|m| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                m.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            {
                true
            }
        })
        .unwrap_or(false);
    if !rules_ok {
        eprintln!("{progname} must be run in the source package directory");
        exit(1);
    }

    let ok = Command::new("dpkg")
        .arg("-L")
        .arg("build-essential")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.code() == Some(0))
        .unwrap_or(false);
    if !ok {
        eprintln!("You must have the build-essential package installed to use {progname}");
        eprintln!("You can try running the dpkg-depcheck program directly as:");
        eprintln!(
            "dpkg-depcheck --all dpkg-buildpackage -us -uc -b {}",
            args.join(" ")
        );
        exit(1);
    }

    eprintln!("Warning: if this program hangs, kill it and read the manpage!");
    match depcheck_command()
        .arg("-b")
        .arg("dpkg-buildpackage")
        .arg("-us")
        .arg("-uc")
        .arg("-b")
        .args(&args)
        .status()
    {
        Ok(s) => exit(s.code().unwrap_or(1)),
        Err(_) => {
            // bash reports: "$0: line 41: dpkg-depcheck: command not found"
            eprintln!("{argv0}: line 41: dpkg-depcheck: command not found");
            exit(127);
        }
    }
}
