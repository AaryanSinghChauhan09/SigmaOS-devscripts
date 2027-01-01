# SigmaOS-devscripts — Status, Connections & AI Agent Rules

> **Last Inspected:** 2026-12-25 · **License:** `GPL-3.0-or-later` · **Maturity:** `Implemented`

## 1. Current Working Status

- **Description:** SigmaOS package maintainer & QA automation toolkit (debuild, dch, uscan, debclean, wrap-and-sort, licensecheck)
- **Category / Domain:** `system` (Package Management & Distro Parity)
- **Primary Language:** `Rust` · **Source Files:** 2 (563 non-empty LOC) · **Dedicated Test Files:** 1
- **Rust Safety Guard (`#![forbid(unsafe_code)]`):** Yes

## 2. Connections

- **Provides:** `devscripts`, `debuild`, `dch`, `uscan`, `debclean`, `wrap-and-sort`
- **Depends On:** `SigmaOS-dpkg-dev`, `SigmaOS-packages`

## 3. AI Agent Rules & Competitor Parity

- Read `.agents/skills/sigmaos-devscripts-maintenance/SKILL.md` before making changes.
- **Comparable Open-Source OS Benchmarks:** Arch pacman/libalpm + AUR, Debian trixie dpkg/apt/deb822/sbuild/lintian/piuparts/autopkgtest, LMDE/Mint apt-mint, NixOS declarative manifests, Fedora dnf, openSUSE zypper, FreeBSD pkg.
- Follow SigmaOS engineering standards: no stubs, SigmaOS identity only, single `main` branch, zero hardcoded secrets, AAA + FIRST tests.

<!-- sigmaos-whats-next:begin -->

## What's next

- **Declared maturity:** `Implemented`
- **Next milestone:** Integrate debuild QA gate into SigmaOS-ISO package verification hooks
- **Test evidence:** cargo test --offline (22 tests: 6 lib AAA + 11 dpkg-depcheck CLI + 5 dpkg-genbuilddeps CLI); dpkg-depcheck differential-verified vs devscripts 2.26.7 perl: 75 scenarios byte-identical (stdout/stderr/rc) covering getopt/abbrev/POSIXLY_CORRECT, -I strace-input, -a/-b/-d/-m/-l modes, features, config files, and live strace runs; dpkg-genbuilddeps differential-verified vs devscripts 2.26.7 bash wrapper: 10 scenarios byte-identical covering help/version/-x rules/build-essential/depcheck-missing paths
- Declared next milestone: Integrate debuild QA gate into SigmaOS-ISO package verification hooks
- Harden edge cases, extend differential tests against the reference behavior, and wire the component into the ISO image / dependent suites.
- Agent entry points: `AGENTS.md` (rules), `STATUS.md` (current state + fleet connections), `COMPONENT.toml` (contract), `wiki/` (full docs).

<!-- sigmaos-whats-next:end -->
