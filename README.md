# SigmaOS-devscripts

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
