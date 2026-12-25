#![forbid(unsafe_code)]
#![warn(missing_docs)]

//! SigmaOS package maintainer & QA automation toolkit (`SigmaOS-devscripts`).
//!
//! Provides deterministic implementations of `dch` (changelog entry management),
//! `wrap-and-sort` (control dependency sorting), `licensecheck` (SPDX header
//! scanning), `debclean` (safe build-artifact cleanup), `uscan` (watch-file
//! parsing & version comparison), and `debuild` (unified QA/build planning).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use thiserror::Error;

/// Errors returned by `SigmaOS-devscripts` operations.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum DevscriptsError {
    /// Input path contains traversal (`..`) or escapes the allowed root.
    #[error("unsafe path rejected: {0}")]
    UnsafePath(String),

    /// Floating suite name (e.g. `stable`, `testing`) is disallowed.
    #[error("floating suite '{0}' is disallowed; use a pinned suite")]
    FloatingSuite(String),

    /// Validation or syntax error.
    #[error("validation error: {0}")]
    Validation(String),

    /// I/O error during file inspection or update.
    #[error("I/O error: {0}")]
    Io(String),
}

/// Floating suite names rejected for reproducible builds.
pub const FLOATING_SUITES: &[&str] = &["stable", "testing", "oldstable", "oldoldstable"];

/// Recognized license classification from `licensecheck`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LicenseFinding {
    /// Relative path inside scanned root.
    pub file: String,
    /// Detected license identifier (`GPL-3.0-or-later`, `MIT`, `Apache-2.0`, etc.).
    pub license: String,
}

/// Parsed watch-file rule (`version=4`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchRule {
    /// Watch format version (must be 4 or 5).
    pub format_version: u8,
    /// Base URL pattern.
    pub base_url: String,
    /// Version capture pattern.
    pub pattern: String,
}

/// Result of a `debclean` scan or cleanup pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanReport {
    /// Target paths identified for cleanup.
    pub targets: Vec<PathBuf>,
    /// Whether this was a dry-run.
    pub dry_run: bool,
    /// Number of targets removed (0 in dry-run).
    pub removed_count: usize,
}

/// Validate that a path contains no `..` parent traversal.
pub fn validate_safe_path(path: &Path) -> Result<(), DevscriptsError> {
    for comp in path.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(DevscriptsError::UnsafePath(path.display().to_string()));
        }
    }
    Ok(())
}

/// Validate a pinned suite name, rejecting floating suites.
pub fn validate_suite(suite: &str) -> Result<(), DevscriptsError> {
    let trimmed = suite.trim();
    if trimmed.is_empty() {
        return Err(DevscriptsError::Validation("suite cannot be empty".into()));
    }
    if FLOATING_SUITES.contains(&trimmed) {
        return Err(DevscriptsError::FloatingSuite(trimmed.to_string()));
    }
    Ok(())
}

/// Parameters for a new changelog entry (`dch`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangelogEntry<'a> {
    /// Package name.
    pub package: &'a str,
    /// Package version.
    pub version: &'a str,
    /// Target pinned suite.
    pub suite: &'a str,
    /// Upload urgency.
    pub urgency: &'a str,
    /// Changelog bullet message.
    pub message: &'a str,
    /// Maintainer identity (`Name <email>`).
    pub maintainer: &'a str,
    /// RFC 2822 timestamp string.
    pub timestamp: &'a str,
}

/// Prepend a new changelog entry (`dch`) to existing changelog text.
pub fn prepend_changelog_entry(
    existing: &str,
    entry_spec: &ChangelogEntry<'_>,
) -> Result<String, DevscriptsError> {
    if entry_spec.package.trim().len() < 2 {
        return Err(DevscriptsError::Validation(
            "package name must be at least 2 characters".into(),
        ));
    }
    if entry_spec.version.trim().is_empty() {
        return Err(DevscriptsError::Validation(
            "version cannot be empty".into(),
        ));
    }
    validate_suite(entry_spec.suite)?;
    if entry_spec.message.trim().is_empty() {
        return Err(DevscriptsError::Validation(
            "changelog message cannot be empty".into(),
        ));
    }

    let entry = format!(
        "{pkg} ({ver}) {suite}; urgency={urg}\n\n  * {msg}\n\n -- {maint}  {ts}\n",
        pkg = entry_spec.package.trim(),
        ver = entry_spec.version.trim(),
        suite = entry_spec.suite.trim(),
        urg = entry_spec.urgency.trim(),
        msg = entry_spec.message.trim(),
        maint = entry_spec.maintainer.trim(),
        ts = entry_spec.timestamp.trim()
    );

    if existing.trim().is_empty() {
        Ok(entry)
    } else {
        Ok(format!("{entry}\n{existing}"))
    }
}

/// Sort and deduplicate comma-separated dependency lists in a `control` file (`wrap-and-sort`).
///
/// Regular packages are sorted lexicographically first, followed by `${...}` substvars.
pub fn wrap_and_sort_control(input: &str) -> String {
    let mut out_lines: Vec<String> = Vec::new();
    for line in input.lines() {
        if let Some((key, val)) = line.split_once(':') {
            let k_trim = key.trim();
            if matches!(
                k_trim,
                "Build-Depends" | "Build-Depends-Indep" | "Depends" | "Recommends" | "Suggests"
            ) {
                let mut normal = BTreeSet::new();
                let mut substvars = BTreeSet::new();
                for item in val.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if item.starts_with("${") {
                        substvars.insert(item.to_string());
                    } else {
                        normal.insert(item.to_string());
                    }
                }
                let mut combined: Vec<String> = normal.into_iter().collect();
                combined.extend(substvars);
                out_lines.push(format!("{k_trim}: {}", combined.join(", ")));
                continue;
            }
        }
        out_lines.push(line.to_string());
    }
    let mut result = out_lines.join("\n");
    if input.ends_with('\n') {
        result.push('\n');
    }
    result
}

/// Classify license text from a source file's header.
pub fn detect_license_text(content: &str) -> &'static str {
    if content.contains("GPL-3.0-or-later") || content.contains("GNU General Public License v3") {
        "GPL-3.0-or-later"
    } else if content.contains("GPL-2.0-or-later") || content.contains("GPL-2.0") {
        "GPL-2.0"
    } else if content.contains("Apache-2.0") {
        "Apache-2.0"
    } else if content.contains("BSD-3-Clause") {
        "BSD-3-Clause"
    } else if content.contains("MIT") {
        "MIT"
    } else {
        "UNKNOWN"
    }
}

/// Scan a directory tree for license headers (`licensecheck`).
pub fn scan_licenses(root: &Path) -> Result<Vec<LicenseFinding>, DevscriptsError> {
    validate_safe_path(root)?;
    let mut files = Vec::new();
    collect_files_recursive(root, root, &mut files)?;
    files.sort();

    let mut findings = Vec::with_capacity(files.len());
    for rel in files {
        let full = root.join(&rel);
        if let Ok(text) = fs::read_to_string(&full) {
            let head: String = text.lines().take(30).collect::<Vec<_>>().join("\n");
            findings.push(LicenseFinding {
                file: rel.to_string_lossy().to_string(),
                license: detect_license_text(&head).to_string(),
            });
        }
    }
    Ok(findings)
}

fn collect_files_recursive(
    root: &Path,
    cur: &Path,
    out: &mut Vec<PathBuf>,
) -> Result<(), DevscriptsError> {
    let entries = fs::read_dir(cur).map_err(|e| DevscriptsError::Io(e.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|e| DevscriptsError::Io(e.to_string()))?;
        let p = entry.path();
        let name = entry.file_name();
        if name == "target" || name == ".git" {
            continue;
        }
        if p.is_dir() {
            collect_files_recursive(root, &p, out)?;
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .map_err(|e| DevscriptsError::Io(e.to_string()))?;
            out.push(rel.to_path_buf());
        }
    }
    Ok(())
}

/// Scan and optionally remove transient package build artifacts (`debclean`).
pub fn clean_build_artifacts(root: &Path, dry_run: bool) -> Result<CleanReport, DevscriptsError> {
    validate_safe_path(root)?;
    let deb_dir = root.join("debian");
    let mut targets = Vec::new();

    if deb_dir.is_dir() {
        for sub in ["tmp", ".debhelper", "files"] {
            let candidate = deb_dir.join(sub);
            if candidate.exists() {
                targets.push(candidate);
            }
        }
        let entries = fs::read_dir(&deb_dir).map_err(|e| DevscriptsError::Io(e.to_string()))?;
        for entry in entries {
            let entry = entry.map_err(|e| DevscriptsError::Io(e.to_string()))?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name.ends_with(".substvars") || name.ends_with(".debhelper.log") {
                targets.push(entry.path());
            }
        }
    }
    targets.sort();

    let mut removed_count = 0;
    if !dry_run {
        for t in &targets {
            if t.is_dir() {
                fs::remove_dir_all(t).map_err(|e| DevscriptsError::Io(e.to_string()))?;
                removed_count += 1;
            } else if t.is_file() {
                fs::remove_file(t).map_err(|e| DevscriptsError::Io(e.to_string()))?;
                removed_count += 1;
            }
        }
    }

    Ok(CleanReport {
        targets,
        dry_run,
        removed_count,
    })
}

/// Parse a `watch` file (`uscan`) with `version=4` header and URL/pattern rule.
pub fn parse_watch_file(input: &str) -> Result<WatchRule, DevscriptsError> {
    let mut version: Option<u8> = None;
    for raw in input.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(v) = line.strip_prefix("version=") {
            let parsed = v
                .trim()
                .parse::<u8>()
                .map_err(|_| DevscriptsError::Validation(format!("invalid watch version '{v}'")))?;
            if parsed < 4 {
                return Err(DevscriptsError::Validation(
                    "watch version must be >= 4".into(),
                ));
            }
            version = Some(parsed);
            continue;
        }
        if let Some(fv) = version {
            let mut parts = line.split_whitespace();
            let first = parts
                .next()
                .ok_or_else(|| DevscriptsError::Validation("empty watch rule line".into()))?;
            let (base_url, pattern) = if first.starts_with("opts=") {
                let u = parts.next().ok_or_else(|| {
                    DevscriptsError::Validation("watch rule missing URL after opts=".into())
                })?;
                let p = parts.next().unwrap_or(".*").to_string();
                (u.to_string(), p)
            } else {
                let p = parts.next().unwrap_or(".*").to_string();
                (first.to_string(), p)
            };
            return Ok(WatchRule {
                format_version: fv,
                base_url,
                pattern,
            });
        }
    }
    Err(DevscriptsError::Validation(
        "watch file missing version=4 header and rule".into(),
    ))
}

/// Compare two dotted numeric version strings (`uscan` candidate check).
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parse_parts = |s: &str| -> Vec<u64> {
        s.split(['.', '-', '~'])
            .filter_map(|seg| seg.parse::<u64>().ok())
            .collect()
    };
    let pa = parse_parts(a);
    let pb = parse_parts(b);
    pa.cmp(&pb)
}

/// Plan a unified QA + build workflow (`debuild`).
pub fn plan_debuild(root: &Path, dry_run: bool) -> Result<Vec<String>, DevscriptsError> {
    validate_safe_path(root)?;
    let control = root.join("debian/control");
    if !control.is_file() {
        return Err(DevscriptsError::Validation(format!(
            "missing {}",
            control.display()
        )));
    }
    Ok(vec![
        format!("debclean {} (dry_run={dry_run})", root.display()),
        format!("wrap-and-sort {}", control.display()),
        format!("licensecheck {}", root.display()),
        format!("sigmaos-dpkg-dev buildpackage --source {}", root.display()),
    ])
}
