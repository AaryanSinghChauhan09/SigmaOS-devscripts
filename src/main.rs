#![forbid(unsafe_code)]
#![warn(missing_docs)]

//! SigmaOS package maintainer & QA automation CLI (`sigmaos-devscripts`).

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use sigmaos_devscripts_lib::{
    clean_build_artifacts, compare_versions, parse_watch_file, plan_debuild,
    prepend_changelog_entry, scan_licenses, validate_safe_path, wrap_and_sort_control,
    ChangelogEntry, DevscriptsError,
};

fn print_usage() {
    println!(
        "sigmaos-devscripts — SigmaOS package maintainer & QA toolkit\n\
         \n\
         USAGE:\n\
         \tsigmaos-devscripts [--json] [--dry-run|--apply] <COMMAND> [OPTIONS]\n\
         \n\
         COMMANDS:\n\
         \tdch --changelog <p> --package <n> --version <v> --suite <s> --message <m>\n\
         \twrap-and-sort --control <p>\n\
         \tlicensecheck <dir>\n\
         \tdebclean <dir>\n\
         \tuscan --watch <p> [--current <v> --candidate <v>]\n\
         \tdebuild <dir>\n\
         \t--help | -V"
    );
}

fn json_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let mut i = 0;
    while i + 1 < args.len() {
        if args[i] == flag {
            return Some(args[i + 1].clone());
        }
        i += 1;
    }
    None
}

fn run(args: &[String]) -> Result<String, DevscriptsError> {
    let mut json_mode = false;
    let mut dry_run = true;
    let mut pos: Vec<String> = Vec::new();

    if args.len() == 1 && (args[0] == "--version" || args[0] == "-V")
        || args.iter().any(|a| a == "-V")
    {
        return Ok(format!("sigmaos-devscripts {}", env!("CARGO_PKG_VERSION")));
    }

    for a in args {
        match a.as_str() {
            "--json" => json_mode = true,
            "--dry-run" => dry_run = true,
            "--apply" => dry_run = false,
            "-h" | "--help" => {
                print_usage();
                return Ok(String::new());
            }
            _ => pos.push(a.clone()),
        }
    }

    if pos.is_empty() {
        print_usage();
        return Ok(String::new());
    }

    let cmd = pos[0].as_str();
    let rest = &pos[1..];

    match cmd {
        "dch" => {
            let ch_p = flag_value(rest, "--changelog")
                .ok_or_else(|| DevscriptsError::Validation("missing --changelog".into()))?;
            let pkg = flag_value(rest, "--package")
                .ok_or_else(|| DevscriptsError::Validation("missing --package".into()))?;
            let ver = flag_value(rest, "--version")
                .ok_or_else(|| DevscriptsError::Validation("missing --version".into()))?;
            let suite = flag_value(rest, "--suite")
                .ok_or_else(|| DevscriptsError::Validation("missing --suite".into()))?;
            let msg = flag_value(rest, "--message")
                .ok_or_else(|| DevscriptsError::Validation("missing --message".into()))?;
            let urgency = flag_value(rest, "--urgency").unwrap_or_else(|| "medium".into());
            let maint = flag_value(rest, "--maintainer")
                .unwrap_or_else(|| "SigmaOS Maintainers <maintainers@sigmaos.org>".into());
            let ts = flag_value(rest, "--timestamp")
                .unwrap_or_else(|| "Thu, 24 Dec 2026 12:00:00 +0000".into());

            let p = PathBuf::from(ch_p);
            validate_safe_path(&p)?;
            let existing = if p.exists() {
                fs::read_to_string(&p).map_err(|e| DevscriptsError::Io(e.to_string()))?
            } else {
                String::new()
            };
            let updated = prepend_changelog_entry(
                &existing,
                &ChangelogEntry {
                    package: &pkg,
                    version: &ver,
                    suite: &suite,
                    urgency: &urgency,
                    message: &msg,
                    maintainer: &maint,
                    timestamp: &ts,
                },
            )?;
            if !dry_run {
                fs::write(&p, &updated).map_err(|e| DevscriptsError::Io(e.to_string()))?;
            }
            if json_mode {
                Ok(format!(
                    "{{\"status\":\"ok\",\"dry_run\":{},\"package\":\"{}\",\"version\":\"{}\",\"suite\":\"{}\"}}",
                    dry_run,
                    json_escape(&pkg),
                    json_escape(&ver),
                    json_escape(&suite)
                ))
            } else {
                Ok(updated)
            }
        }
        "wrap-and-sort" => {
            let ctrl_p = flag_value(rest, "--control")
                .ok_or_else(|| DevscriptsError::Validation("missing --control".into()))?;
            let p = PathBuf::from(ctrl_p);
            validate_safe_path(&p)?;
            let raw = fs::read_to_string(&p).map_err(|e| DevscriptsError::Io(e.to_string()))?;
            let sorted = wrap_and_sort_control(&raw);
            if !dry_run {
                fs::write(&p, &sorted).map_err(|e| DevscriptsError::Io(e.to_string()))?;
            }
            if json_mode {
                Ok(format!(
                    "{{\"status\":\"ok\",\"dry_run\":{},\"changed\":{}}}",
                    dry_run,
                    raw != sorted
                ))
            } else {
                Ok(sorted)
            }
        }
        "licensecheck" => {
            let dir = rest
                .first()
                .ok_or_else(|| DevscriptsError::Validation("licensecheck requires <dir>".into()))?;
            let findings = scan_licenses(&PathBuf::from(dir))?;
            if json_mode {
                let items: Vec<String> = findings
                    .iter()
                    .map(|f| {
                        format!(
                            "{{\"file\":\"{}\",\"license\":\"{}\"}}",
                            json_escape(&f.file),
                            json_escape(&f.license)
                        )
                    })
                    .collect();
                Ok(format!("{{\"findings\":[{}]}}", items.join(",")))
            } else {
                Ok(findings
                    .iter()
                    .map(|f| format!("{}: {}", f.file, f.license))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
        }
        "debclean" => {
            let dir = rest
                .first()
                .ok_or_else(|| DevscriptsError::Validation("debclean requires <dir>".into()))?;
            let report = clean_build_artifacts(&PathBuf::from(dir), dry_run)?;
            if json_mode {
                Ok(format!(
                    "{{\"status\":\"ok\",\"dry_run\":{},\"targets\":{},\"removed\":{}}}",
                    report.dry_run,
                    report.targets.len(),
                    report.removed_count
                ))
            } else {
                Ok(format!(
                    "debclean: dry_run={} targets={} removed={}",
                    report.dry_run,
                    report.targets.len(),
                    report.removed_count
                ))
            }
        }
        "uscan" => {
            let watch_p = flag_value(rest, "--watch")
                .ok_or_else(|| DevscriptsError::Validation("missing --watch".into()))?;
            let p = PathBuf::from(watch_p);
            validate_safe_path(&p)?;
            let raw = fs::read_to_string(&p).map_err(|e| DevscriptsError::Io(e.to_string()))?;
            let rule = parse_watch_file(&raw)?;
            let cur = flag_value(rest, "--current").unwrap_or_else(|| "0.0.0".into());
            let cand = flag_value(rest, "--candidate").unwrap_or_else(|| "0.0.0".into());
            let newer = compare_versions(&cand, &cur).is_gt();
            if json_mode {
                Ok(format!(
                    "{{\"status\":\"ok\",\"format\":{},\"base_url\":\"{}\",\"newer_available\":{}}}",
                    rule.format_version,
                    json_escape(&rule.base_url),
                    newer
                ))
            } else {
                Ok(format!(
                    "watch v{} url={} newer_available={}",
                    rule.format_version, rule.base_url, newer
                ))
            }
        }
        "debuild" => {
            let dir = rest
                .first()
                .ok_or_else(|| DevscriptsError::Validation("debuild requires <dir>".into()))?;
            let steps = plan_debuild(&PathBuf::from(dir), dry_run)?;
            if json_mode {
                Ok(format!(
                    "{{\"status\":\"ok\",\"dry_run\":{},\"steps\":{}}}",
                    dry_run,
                    steps.len()
                ))
            } else {
                Ok(steps.join("\n"))
            }
        }
        other => Err(DevscriptsError::Validation(format!(
            "unknown subcommand '{other}'"
        ))),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
