#!/usr/bin/env bash
# Renders the browser UI headless (demo data, no Chromium) in parallel: every scene (or a filtered
# subset) as a PNG.
# Usage: scripts/snapshots.sh [OUT_DIR] [--filter GLOB,...] [--scale N] [--jobs N]
#   Default OUT_DIR: target/snapshots, scale: 2, jobs: LOINTAIN_JOBS (default min(nproc, 8)).
set -euo pipefail
cd "$(dirname "$0")/.."

out=""
filter=""
scale=2
jobs="${LOINTAIN_JOBS:-}"
while [ $# -gt 0 ]; do
  case "$1" in
    --filter) filter="$2"; shift 2 ;;
    --scale) scale="$2"; shift 2 ;;
    --jobs) jobs="$2"; shift 2 ;;
    -h|--help)
      sed -n '2,5p' "$0"
      exit 0 ;;
    *)
      if [ -z "$out" ]; then out="$1"; shift
      else echo "snapshots.sh: unexpected arg $1" >&2; exit 2; fi ;;
  esac
done
out=${out:-target/snapshots}
mkdir -p "$out"
cargo build -q -p lointain --features tooling

python3 -I - "$out" "$filter" "$scale" "$jobs" <<'PY'
import fnmatch, os, pathlib, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor

out = pathlib.Path(sys.argv[1])
flt = [p.strip() for p in sys.argv[2].split(",") if p.strip()]
scale = sys.argv[3]
jobs = int(sys.argv[4]) if sys.argv[4] else min(os.cpu_count() or 4, 8)
bin_path = "target/debug/lointain"

scenes = [s for s in subprocess.check_output([bin_path, "--list-scenes"], text=True).split() if s != "default"]
if flt:
    scenes = [s for s in scenes if any(fnmatch.fnmatchcase(s, pat) for pat in flt)]
    if not scenes:
        print(f"snapshots.sh: no scenes matched filter {sys.argv[2]!r}", file=sys.stderr)
        sys.exit(2)

t0 = time.monotonic()

def render(scene: str):
    cmd = [bin_path, "--scene", scene, "--snap", str(out / f"{scene}.png"), "--at", "1.0", "--scale", scale]
    if scene.endswith("-short"):
        cmd += ["--size", "1000x640"]
    r = subprocess.run(cmd, capture_output=True, text=True)
    return scene, r.returncode, r.stderr

failed = []
with ThreadPoolExecutor(max_workers=jobs) as pool:
    for scene, rc, err in pool.map(render, scenes):
        if rc != 0:
            failed.append((scene, err.strip()))

dt = time.monotonic() - t0
for scene, err in failed:
    print(f"render failed: {scene}\n  {err}", file=sys.stderr)
print(f"{len(scenes) - len(failed)} of {len(scenes)} scenes drawn in {dt:.1f}s ({jobs} workers) -> {out}")
sys.exit(1 if failed else 0)
PY
