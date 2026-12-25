use std::cmp::Ordering;
use std::fs;
use std::path::Path;

use sigmaos_devscripts_lib::{
    clean_build_artifacts, compare_versions, parse_watch_file, plan_debuild,
    prepend_changelog_entry, scan_licenses, validate_safe_path, wrap_and_sort_control,
    ChangelogEntry, DevscriptsError,
};

#[test]
fn dch_prepends_entry_and_rejects_floating_suite() {
    // Arrange
    let existing = "sigmaos-app (1.0-1) trixie; urgency=low\n\n  * First.\n";

    // Act
    let ok = prepend_changelog_entry(
        existing,
        &ChangelogEntry {
            package: "sigmaos-app",
            version: "1.1-1",
            suite: "trixie",
            urgency: "medium",
            message: "Add feature.",
            maintainer: "SigmaOS Maintainers <maintainers@sigmaos.org>",
            timestamp: "Thu, 24 Dec 2026 12:00:00 +0000",
        },
    )
    .expect("pinned suite succeeds");
    let err = prepend_changelog_entry(
        existing,
        &ChangelogEntry {
            package: "sigmaos-app",
            version: "1.1-1",
            suite: "stable",
            urgency: "medium",
            message: "Add feature.",
            maintainer: "SigmaOS Maintainers <maintainers@sigmaos.org>",
            timestamp: "Thu, 24 Dec 2026 12:00:00 +0000",
        },
    )
    .expect_err("floating suite must fail");

    // Assert
    assert!(ok.starts_with("sigmaos-app (1.1-1) trixie; urgency=medium\n"));
    assert!(ok.contains("First."));
    assert_eq!(err, DevscriptsError::FloatingSuite("stable".into()));
}

#[test]
fn wrap_and_sort_deduplicates_and_orders_substvars_last() {
    // Arrange
    let control = "Source: foo\nBuild-Depends: zlib1g-dev, debhelper-compat (= 13), zlib1g-dev\n\nPackage: foo\nDepends: ${misc:Depends}, libc6, ${shlibs:Depends}, bash\n";

    // Act
    let sorted = wrap_and_sort_control(control);

    // Assert
    assert!(sorted.contains("Build-Depends: debhelper-compat (= 13), zlib1g-dev\n"));
    assert!(sorted.contains("Depends: bash, libc6, ${misc:Depends}, ${shlibs:Depends}\n"));
}

#[test]
fn licensecheck_scans_spdx_headers_safely() {
    // Arrange
    let root = std::env::temp_dir().join("sigmaos_devscripts_license_test");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create temp dir");
    fs::write(
        root.join("a.rs"),
        "// SPDX-License-Identifier: GPL-3.0-or-later\nfn main() {}\n",
    )
    .expect("write a.rs");
    fs::write(root.join("b.rs"), "// License: MIT\nfn helper() {}\n").expect("write b.rs");

    // Act
    let findings = scan_licenses(&root).expect("scan succeeds");
    let _ = fs::remove_dir_all(&root);

    // Assert
    assert_eq!(findings.len(), 2);
    assert_eq!(findings[0].license, "GPL-3.0-or-later");
    assert_eq!(findings[1].license, "MIT");
}

#[test]
fn debclean_respects_dry_run_before_apply() {
    // Arrange
    let root = std::env::temp_dir().join("sigmaos_devscripts_clean_test");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("debian/tmp")).expect("create debian/tmp");
    fs::write(root.join("debian/pkg.substvars"), "shlibs:Depends=\n").expect("write substvars");

    // Act
    let dry = clean_build_artifacts(&root, true).expect("dry clean succeeds");
    let still_exists = root.join("debian/tmp").exists();
    let applied = clean_build_artifacts(&root, false).expect("apply clean succeeds");
    let removed_exists = root.join("debian/tmp").exists();
    let _ = fs::remove_dir_all(&root);

    // Assert
    assert_eq!(dry.targets.len(), 2);
    assert_eq!(dry.removed_count, 0);
    assert!(still_exists);
    assert_eq!(applied.removed_count, 2);
    assert!(!removed_exists);
}

#[test]
fn uscan_watch_parse_and_version_comparison() {
    // Arrange
    let watch = "version=4\nopts=filenamemangle=s/.*/foo.tar.gz/ https://example.org/releases v(\\d+\\.\\d+\\.\\d+)\\.tar\\.gz\n";

    // Act
    let rule = parse_watch_file(watch).expect("watch parse succeeds");
    let cmp = compare_versions("1.4.2", "1.4.0");

    // Assert
    assert_eq!(rule.format_version, 4);
    assert_eq!(rule.base_url, "https://example.org/releases");
    assert_eq!(cmp, Ordering::Greater);
}

#[test]
fn debuild_requires_control_and_rejects_traversal() {
    // Arrange
    let bad = Path::new("../outside");
    let root = std::env::temp_dir().join("sigmaos_devscripts_debuild_test");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("debian")).expect("create debian dir");
    fs::write(root.join("debian/control"), "Source: x\n").expect("write control");

    // Act
    let trav_err = validate_safe_path(bad).expect_err("traversal must fail");
    let steps = plan_debuild(&root, true).expect("debuild plan succeeds");
    let _ = fs::remove_dir_all(&root);

    // Assert
    assert!(matches!(trav_err, DevscriptsError::UnsafePath(_)));
    assert_eq!(steps.len(), 4);
}
