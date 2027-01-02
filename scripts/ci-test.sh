#!/usr/bin/env bash
# The whole test suite as GitHub runs it, on a Mac after each merge (.github/workflows/test-mac.yml).
# A pull request only compiles and lints (check.yml).
set -euo pipefail
cd "$(dirname "$0")/.."

# rank_perf_200_tabs_2000_history: 650 us on the owner's Mac, 788 on GitHub's. Loose enough for a
# busy runner, still tight enough to catch ranking getting several times slower.
export LOINTAIN_PERF_RANK_US="${LOINTAIN_PERF_RANK_US:-2500}"

# Every target `cargo test --workspace` would run, read from cargo so a new test binary joins by
# itself (including `perf_gate`, which counts work and never times wall-clock duration).
targets=$(cargo metadata --no-deps --format-version 1 | jq -r '
  [.packages[].targets[] | select(.test)
    | if .kind == ["test"] then "--test " + .name
      elif .kind == ["bin"] then "--bin " + .name
      else "--lib" end] | unique | join(" ")')

echo "cargo test --workspace --locked --no-fail-fast $targets"
failed=0
# shellcheck disable=SC2086 # one word per flag
cargo test --workspace --locked --no-fail-fast $targets || failed=1
# The component stories are only in `tooling` builds, which nothing above compiles.
cargo test -p lointain --locked --features tooling --lib stories || failed=1
scripts/check-lints.sh || failed=1
# Separate workspace: the agent security trial runner.
cargo test --manifest-path crates/trial/Cargo.toml --locked --target-dir target/agent-trial/build || failed=1
# Board math/finder, site scroll tour, and test-site server lifecycle checks.
node verify/board-math-check.mjs || failed=1
node verify/board-finder-check.mjs || failed=1
node site/check-tour.cjs || failed=1
python3 -I verify/check-test-sites.py || failed=1
bash scripts/check-copy-profile.sh || failed=1
exit $failed
