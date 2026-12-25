#!/usr/bin/env bash
# The components on their own, with controls to change them live (crates/app/src/stories.rs).
# Usage: scripts/components.sh [STORY]          opens a window (takes focus: for a person)
#        scripts/components.sh --snap [DIR]     every story and variant as a PNG, no window, no
#                                               focus (default DIR: target/components)
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "${1:-}" != --snap ]; then
  source scripts/e2e-guard.sh
  cargo build -q -p lointain --features tooling
  exec target/debug/lointain --playground ${1:+"$1"}
fi
out=${2:-target/components}
mkdir -p "$out"
cargo build -q -p lointain --features tooling
target/debug/lointain --list-stories "$out/stories.json"
python3 -I - "$out" <<'PY'
import json, pathlib, subprocess, sys
from concurrent.futures import ThreadPoolExecutor

out = pathlib.Path(sys.argv[1])
jobs = []
for story in json.loads((out / "stories.json").read_text()):
    for variant in story["variants"] or [None]:
        name = story["path"].replace("/", "-") + (f"-{variant}" if variant else "")
        args = ["target/debug/lointain", "--playground", story["path"]]
        args += ["--variant", variant] if variant else []
        jobs.append(args + ["--snap", str(out / (name.lower().replace(" ", "-") + ".png")), "--crop", "component", "--at", "0.5", "--scale", "2"])
with ThreadPoolExecutor(4) as pool:
    failed = [r for r in pool.map(lambda a: subprocess.run(a, capture_output=True, text=True), jobs) if r.returncode]
for r in failed:
    print(" ".join(r.args), r.stderr.strip(), sep="\n", file=sys.stderr)
print(f"{len(jobs) - len(failed)} of {len(jobs)} drawn in {out}")
sys.exit(bool(failed))
PY
