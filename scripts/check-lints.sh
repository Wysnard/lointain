#!/usr/bin/env bash
# The Clippy lints this repo holds itself to: `[workspace.lints.clippy]` in Cargo.toml says which and
# why. Clippy's own defaults are left out, so a hit here is always one of those. Run on every pull
# request (.github/workflows/check.yml) and by scripts/ci-test.sh; about 10 s here once the dependencies are checked, a minute the first time.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo clippy --workspace --all-targets --features lointain/tooling --locked -- -A clippy::all
