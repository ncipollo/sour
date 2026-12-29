# Sour

## Architecture

The code is broken down into two layers:

- `cli` — The view layer, built with clap. `main` calls the top-level router in this module; each command gets its own file under `src/cli/` and is called from the router. No actual logic lives in this layer.
- `feature` — Where all domain logic lives. The cli layer calls through to feature.

Four parts are not Rust and are embedded in the binary: `addon/sour_policy.py`, the mitmproxy addon
that enforces the policy (tests: `pytest addon/tests`), `scripts/build-image.sh`, which builds the
golden image, `scripts/setup.sh`, which installs the tools, and `scripts/watchdog.sh`, which kills
subprocesses when `sour` dies (lint: `shellcheck scripts/*.sh`). Start every subprocess through
`feature::watchdog`.

The tool only runs on macOS, but the crate must still compile and pass its unit tests on Linux so the `validate` workflow can use `ubuntu-latest`. Keep macOS-only code behind `cfg` gates.

Errors are plain types implementing `std::error::Error`; there is no error-handling crate. `main` prints a one-line `sour: ...` message on stderr and exits 1. Argument errors exit 2 through clap.

`sour info` pages (`src/feature/info/*.md`) are how agents learn to use the tool. When flags, the policy
format, log events or deny reasons change, update the matching page as well as `README.md` and `docs/`.

## After Each Change
Run the following commands after every code change and fix any issues before considering the change complete:

1. `cargo fmt` - Format all code
2. `cargo test` - Run all tests
3. `cargo clippy` - Run linter; fix all warnings and errors before completing the change

### Fixing Clippy Complexity Warnings
When clippy reports `cognitive_complexity`, `too_many_lines`, or `too_many_arguments` warnings, fix them by refactoring — never suppress with `#[allow]`:
- Extract logical sub-steps into well-named helper functions.
- When a file accumulates many functions, reorganize into helper files and structs (following the module conventions below).

## Dependencies
Always use exact versions for dependencies in `Cargo.toml` (e.g., `"4.5.60"` not `"4"`). Check `Cargo.lock` for the resolved version when pinning.

## Module Conventions
Never use `mod.rs`. Always use the modern Rust style: create a top-level file (e.g., `foo.rs`) as the module root, and a matching folder (`foo/`) for any submodules.

## Imports
Always use `use` imports rather than full crate paths at call sites. For example, prefer `use crate::feature::stub;` + `stub::not_implemented(...)` over `crate::feature::stub::not_implemented(...)`.
