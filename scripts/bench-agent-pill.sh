#!/usr/bin/env bash
# Compares `agent_pill::tests::bench_agent_pill` in release mode between HEAD and <rev>
# (default: origin/main), running 5 iterations on each and printing medians + speedups.
# Focus-free (headless Rune).
set -euo pipefail

REV="${1:-origin/main}"
RUNS="${2:-5}"
ROOT="$(git rev-parse --show-toplevel)"
WT="$ROOT/target/bench-base-wt"
BASE_TARGET="$ROOT/target/bench-base-target"
OUT_HEAD="$ROOT/target/bench-agent-pill-head.txt"
OUT_BASE="$ROOT/target/bench-agent-pill-base.txt"

cleanup() {
  git -C "$ROOT" worktree remove --force "$WT" >/dev/null 2>&1 || rm -rf "$WT"
}
trap cleanup EXIT

echo "Building and running HEAD ($RUNS runs)..."
cargo test --release -p lointain --lib agent_pill::tests::bench_agent_pill -- --ignored --nocapture >/dev/null
: > "$OUT_HEAD"
for i in $(seq 1 "$RUNS"); do
  cargo test --release -p lointain --lib agent_pill::tests::bench_agent_pill -- --ignored --nocapture 2>/dev/null | grep "^BENCH " >> "$OUT_HEAD"
done

echo "Preparing temporary worktree for $REV..."
cleanup
git -C "$ROOT" worktree add --detach "$WT" "$REV" >/dev/null 2>&1

# Copy only `bench_agent_pill` from HEAD into the base worktree's `agent_pill.rs`.
python3 - "$ROOT/crates/app/src/agent_pill.rs" "$WT/crates/app/src/agent_pill.rs" << 'PY'
import sys
from pathlib import Path

head_src = Path(sys.argv[1]).read_text()
base_path = Path(sys.argv[2])
base_src = base_path.read_text()

if "fn bench_agent_pill(" not in base_src:
    marker = "    /// Release benchmark harness for the agent pill hot paths."
    i = head_src.index(marker)
    # Strip trailing closing brace of `mod tests`
    bench_block = head_src[i:].rstrip()
    assert bench_block.endswith("}")
    bench_block = bench_block[:-1]

    idx = base_src.rfind("}")
    base_path.write_text(base_src[:idx] + "\n" + bench_block + "}\n")
PY

echo "Building and running $REV ($RUNS runs)..."
(cd "$WT" && CARGO_TARGET_DIR="$BASE_TARGET" cargo test --release -p lointain --lib agent_pill::tests::bench_agent_pill -- --ignored --nocapture >/dev/null)
: > "$OUT_BASE"
for i in $(seq 1 "$RUNS"); do
  (cd "$WT" && CARGO_TARGET_DIR="$BASE_TARGET" cargo test --release -p lointain --lib agent_pill::tests::bench_agent_pill -- --ignored --nocapture 2>/dev/null | grep "^BENCH " >> "$OUT_BASE")
done

python3 - "$OUT_BASE" "$OUT_HEAD" "$REV" << 'PY'
import re, statistics, sys
from pathlib import Path

def parse(path):
    data = {}
    order = []
    for line in Path(path).read_text().splitlines():
        m = re.match(r"BENCH\s+(\S+)\s+iters=\d+\s+total_ms=\s*[\d.]+\s+us/iter=\s*([\d.]+)", line)
        if m:
            name, us = m.group(1), float(m.group(2))
            if name not in data:
                data[name] = []
                order.append(name)
            data[name].append(us)
    return order, {k: (statistics.median(v), min(v), max(v)) for k, v in data.items()}

order, base = parse(sys.argv[1])
_, head = parse(sys.argv[2])
rev = sys.argv[3]

base_empty = base.get("empty_frame", (0.0, 0.0, 0.0))[0]
head_empty = head.get("empty_frame", (0.0, 0.0, 0.0))[0]

print(f"\n{'Benchmark':<28} {rev + ' med (min..max)':>24} {'HEAD med (min..max)':>24} {'Total':>8} {'Above empty':>12}")
print("-" * 100)
for name in order:
    b, bmin, bmax = base[name]
    h, hmin, hmax = head[name]
    ratio = (b / h) if h > 0 else 0.0
    if name in ("empty_frame", "poll_idle_no_agent", "poll_active_running_2"):
        above = "-"
    else:
        ba = max(b - base_empty, 0.001)
        ha = max(h - head_empty, 0.001)
        above = f"{ba / ha:.2f}x"
    bcol = f"{b:.3f} ({bmin:.3f}..{bmax:.3f})"
    hcol = f"{h:.3f} ({hmin:.3f}..{hmax:.3f})"
    print(f"{name:<28} {bcol:>24} {hcol:>24} {ratio:>7.2f}x {above:>12}")
PY
