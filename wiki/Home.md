# SigmaOS-devscripts Wiki

`SigmaOS-devscripts` provides package maintainer & QA automation tools (`sigmaos-devscripts`) for SigmaOS.

## Implemented Tools

- `dch`: Pinned-suite changelog updater (`--dry-run` default, `--apply` to write).
- `wrap-and-sort`: Dependency deduplication and deterministic sorting for `control` files.
- `licensecheck`: Source tree license header scanner.
- `debclean`: Transient build artifact scanner and cleaner.
- `uscan`: `version=4` watch file parser and dotted-version comparator.
- `debuild`: Unified QA + build pipeline planner.

## Verification

- `cargo fmt --check`
- `cargo clippy --offline --all-targets -- -D warnings`
- `cargo test --offline` (`6/6` AAA integration tests passing)
