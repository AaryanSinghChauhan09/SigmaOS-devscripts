# SigmaOS-devscripts

SigmaOS package maintainer & QA automation toolkit (debuild, dch, uscan, debclean, wrap-and-sort, licensecheck)

**Status:** Implemented · stability `beta` · rust · GPL-3.0-or-later

## Component Contract

- **Provides:** `devscripts`, `debuild`, `dch`, `uscan`, `debclean`, `wrap-and-sort`, `dpkg-depcheck`, `dpkg-genbuilddeps`
- **Depends on:** `SigmaOS-dpkg-dev`, `SigmaOS-packages`
- **Test evidence:** `cargo test --offline (22 tests: 6 lib AAA + 11 dpkg-depcheck CLI + 5 dpkg-genbuilddeps CLI); dpkg-depcheck differential-verified vs devscripts 2.26.7 perl: 75 scenarios byte-identical (stdout/stderr/rc) covering getopt/abbrev/POSIXLY_CORRECT, -I strace-input, -a/-b/-d/-m/-l modes, features, config files, and live strace runs; dpkg-genbuilddeps differential-verified vs devscripts 2.26.7 bash wrapper: 10 scenarios byte-identical covering help/version/-x rules/build-essential/depcheck-missing paths`
- **Next milestone:** Integrate debuild QA gate into SigmaOS-ISO package verification hooks

## Overview

SigmaOS package maintainer & QA automation toolkit (`sigmaos-devscripts`).

## Capabilities

- **`dch`:** Prepends changelog entries with pinned-suite validation (rejecting floating suites such as `stable` or `testing`).
- **`wrap-and-sort`:** Deduplicates and sorts comma-separated dependency fields while keeping `${...}` substvars ordered last.
- **`licensecheck`:** Scans source trees for SPDX / license headers (`GPL-3.0-or-later`, `MIT`, `Apache-2.0`, `BSD-3-Clause`).
- **`debclean`:** Detects and removes transient package build artifacts (`debian/tmp`, `.debhelper`, `*.substvars`, `*.debhelper.log`) with `--dry-run` default.
- **`uscan`:** Parses `version=4` watch files and compares candidate version strings.
- **`debuild`:** Plans the full `debclean` -> `wrap-and-sort` -> `licensecheck` -> `sigmaos-dpkg-dev buildpackage` pipeline.

## Verification

```sh
cargo fmt --check
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline
```

## See Also

- [SigmaOS](https://github.com/AaryanSinghChauhan09/SigmaOS) — fleet connector & registry
- [SigmaOS-meta](https://github.com/AaryanSinghChauhan09/SigmaOS-meta) — fleet status & agent guide
- [SigmaOS-ISO](https://github.com/AaryanSinghChauhan09/SigmaOS-ISO) — bootable images + installers

## Depends on

- [SigmaOS-dpkg-dev](https://github.com/AaryanSinghChauhan09/SigmaOS-dpkg-dev) — declared dependency
- [SigmaOS-packages](https://github.com/AaryanSinghChauhan09/SigmaOS-packages) — declared dependency

## Links

- [Repository](https://github.com/AaryanSinghChauhan09/SigmaOS-devscripts)
- [README](../README.md) · [AGENTS](../AGENTS.md) · [COMPONENT.toml](../COMPONENT.toml)
- [SigmaOS Fleet Registry](https://github.com/AaryanSinghChauhan09/SigmaOS)
- [SigmaOS Documentation](https://github.com/AaryanSinghChauhan09/SigmaOS/wiki)
