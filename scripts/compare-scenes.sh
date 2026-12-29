#!/usr/bin/env bash
# Renders headless scenes on this checkout and on REV in parallel, compares the PNGs byte for byte,
# and for every differing scene computes exact pixel diff metrics, writes a highlighted diff PNG
# (target/compare/diff/<scene>.png), and diffs the --tree element hierarchy so you see exactly
# what moved, resized or changed text. Prints "N of M identical to REV (sha)".
# REV is built in a temporary worktree with its own target dir (target/compare-base-target, kept
# between runs so the next build is warm); the worktree is removed at the end. No window, no Chromium.
#
# Usage: scripts/compare-scenes.sh REV [WIDTHxHEIGHT] [--filter GLOB,...] [--no-tree] [--fail-on-diff] [--jobs N] [--scale N]
#   Renders land in target/compare/now, target/compare/base, and target/compare/diff.
set -euo pipefail
cd "$(dirname "$0")/.."

rev=""
size=""
filter=""
want_tree=1
fail_on_diff=0
jobs="${LOINTAIN_JOBS:-}"
scale=1
while [ $# -gt 0 ]; do
  case "$1" in
    --filter)
      [ $# -ge 2 ] || { echo "compare-scenes.sh: --filter requires a glob pattern" >&2; exit 2; }
      filter="$2"; shift 2 ;;
    --tree) want_tree=1; shift ;;
    --no-tree) want_tree=0; shift ;;
    --fail-on-diff) fail_on_diff=1; shift ;;
    --jobs)
      [ $# -ge 2 ] || { echo "compare-scenes.sh: --jobs requires a number" >&2; exit 2; }
      jobs="$2"; shift 2 ;;
    --scale)
      [ $# -ge 2 ] || { echo "compare-scenes.sh: --scale requires a number" >&2; exit 2; }
      scale="$2"; shift 2 ;;
    -h|--help)
      awk 'NR>1 && /^#/{sub(/^# ?/,""); print; next} NR>1{exit}' "$0"
      exit 0 ;;
    -*)
      echo "compare-scenes.sh: unknown option '$1' (use --help)" >&2; exit 2 ;;
    *)
      if [ -z "$rev" ]; then rev="$1"; shift
      elif [ -z "$size" ]; then size="$1"; shift
      else echo "compare-scenes.sh: unexpected arg '$1' (use --help)" >&2; exit 2; fi ;;
  esac
done
if [ -z "$rev" ]; then
  echo "usage: scripts/compare-scenes.sh REV [WxH] [--filter GLOB,...] [--no-tree] [--fail-on-diff] [--jobs N]" >&2
  exit 2
fi

root=$PWD
if ! sha=$(git rev-parse --verify "$rev^{commit}" 2>/dev/null); then
  echo "compare-scenes.sh: unknown revision '$rev'" >&2
  exit 2
fi
wt=$root/target/compare-base-${sha:0:10}
base_target=$root/target/compare-base-target
cleanup() { git worktree remove --force "$wt" >/dev/null 2>&1 || true; }
trap cleanup EXIT
cleanup
git worktree add --detach "$wt" "$sha" >/dev/null
# A first build of the base starts from a clone of this checkout's build (APFS: no copy).
if [ ! -d "$base_target/debug" ] && [ -d target/debug ]; then
  mkdir -p "$base_target" && cp -c -R target/debug "$base_target/debug" 2>/dev/null || true
fi
cargo build -q -p lointain --features tooling
(cd "$wt" && CARGO_TARGET_DIR="$base_target" cargo build -q -p lointain --features tooling)

python3 -IB - "$root" "$wt" "$base_target" "$rev" "$sha" "$size" "$filter" "$want_tree" "$jobs" "$scale" "$fail_on_diff" <<'PY'
import filecmp, fnmatch, os, pathlib, shutil, subprocess, sys, time
from concurrent.futures import ThreadPoolExecutor

root = pathlib.Path(sys.argv[1])
wt = pathlib.Path(sys.argv[2])
base_target = pathlib.Path(sys.argv[3])
rev = sys.argv[4]
sha = sys.argv[5]
size = sys.argv[6]
flt = [p.strip() for p in sys.argv[7].split(",") if p.strip()]
want_tree = sys.argv[8] == "1"
jobs = int(sys.argv[9]) if sys.argv[9] else min(os.cpu_count() or 4, 8)
scale = sys.argv[10]
fail_on_diff = sys.argv[11] == "1"

sys.path.insert(0, str(root / "scripts"))
import importlib.util
spec = importlib.util.spec_from_file_location("scene_diff", root / "scripts" / "scene-diff.py")
scene_diff = importlib.util.module_from_spec(spec)
spec.loader.exec_module(scene_diff)

now_bin = root / "target" / "debug" / "lointain"
base_bin = base_target / "debug" / "lointain"
cmp_root = root / "target" / "compare"
now_dir = cmp_root / "now"
base_dir = cmp_root / "base"
diff_dir = cmp_root / "diff"
if cmp_root.exists():
    shutil.rmtree(cmp_root)
now_dir.mkdir(parents=True)
base_dir.mkdir(parents=True)

def list_scenes(bin_path: pathlib.Path) -> list[str]:
    out = subprocess.check_output([str(bin_path), "--list-scenes"], text=True)
    scenes = [s for s in out.split() if s != "default"]
    if flt:
        scenes = [s for s in scenes if any(fnmatch.fnmatchcase(s, pat) for pat in flt)]
    return scenes

now_scenes = list_scenes(now_bin)
base_scenes = list_scenes(base_bin)
if flt and not now_scenes and not base_scenes:
    print(f"compare-scenes.sh: no scenes matched filter {sys.argv[7]!r}", file=sys.stderr)
    sys.exit(2)

def render_task(task):
    cwd, bin_path, scene, out_png, out_tree = task
    cmd = [str(bin_path), "--scene", scene, "--snap", str(out_png), "--at", "1.0", "--scale", scale]
    if out_tree is not None:
        cmd += ["--tree", str(out_tree)]
    if size:
        cmd += ["--size", size]
    r = subprocess.run(cmd, cwd=str(cwd), capture_output=True, text=True)
    return scene, r.returncode, r.stderr

t0 = time.monotonic()
tasks = (
    [(root, now_bin, s, now_dir / f"{s}.png", None) for s in now_scenes]
    + [(wt, base_bin, s, base_dir / f"{s}.png", None) for s in base_scenes]
)
with ThreadPoolExecutor(max_workers=jobs) as pool:
    for scene, rc, err in pool.map(render_task, tasks):
        if rc != 0:
            print(f"render failed: {scene}: {err.strip()}", file=sys.stderr)
render_s = time.monotonic() - t0

now_set = set(now_scenes)
base_set = set(base_scenes)
same = 0
differing = []
added = []
removed = [s for s in base_scenes if s not in now_set]

for s in now_scenes:
    nf = now_dir / f"{s}.png"
    bf = base_dir / f"{s}.png"
    if not nf.exists():
        differing.append(s)
    elif not bf.exists():
        added.append(s)
    elif filecmp.cmp(nf, bf, shallow=False):
        same += 1
    else:
        differing.append(s)

# For differing scenes: compute pixel diff + highlighted diff PNG, and optionally structural --tree diff.
tree_limit = 20
tree_scenes = differing[:tree_limit] if want_tree else []
if tree_scenes:
    tree_tasks = (
        [(root, now_bin, s, now_dir / f"{s}.png", now_dir / f"{s}.tree.json") for s in tree_scenes]
        + [(wt, base_bin, s, base_dir / f"{s}.png", base_dir / f"{s}.tree.json") for s in tree_scenes]
    )
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        list(pool.map(render_task, tree_tasks))

if differing:
    diff_dir.mkdir(parents=True, exist_ok=True)
    # Pre-compile swift diff helper once before parallel use
    scene_diff.ensure_swift_diff()

def analyze_diff(s: str):
    nf, bf = now_dir / f"{s}.png", base_dir / f"{s}.png"
    if not nf.exists() or not bf.exists():
        return s, None, []
    df = diff_dir / f"{s}.png"
    stats = scene_diff.diff_png(bf, nf, df)
    tree_notes = []
    nt, bt = now_dir / f"{s}.tree.json", base_dir / f"{s}.tree.json"
    if nt.exists() and bt.exists():
        tree_notes = scene_diff.diff_tree(bt, nt, max_lines=6)
    return s, stats, tree_notes

with ThreadPoolExecutor(max_workers=jobs) as pool:
    results = list(pool.map(analyze_diff, differing))

for s, stats, tree_notes in results:
    if stats is None:
        print(f"differs: {s} (render missing)")
        continue
    rel_diff = (diff_dir / f"{s}.png").relative_to(root)
    extra = ""
    if stats.get("size_mismatch"):
        extra = f" size={stats['base_size']}->{stats['now_size']}"
    bbox = stats.get("bbox")
    bbox_str = f"bbox={bbox}" if bbox else "bbox=none"
    diff_note = f"  diff={rel_diff}" if (diff_dir / f"{s}.png").exists() else ""
    print(f"differs: {s}  {stats['changed_px']:,} px ({stats['pct']:.2f}%)  {bbox_str}  maxΔ={stats['max_delta']}{extra}{diff_note}")
    for note in tree_notes:
        print(f"  tree: {note}")

if want_tree and len(differing) > tree_limit:
    print(f"  (tree diff shown for first {tree_limit} of {len(differing)} differing scenes)")

for s in added:
    print(f"only here: {s}")
for s in removed:
    print(f"only on {rev}: {s}")

total = len(now_scenes)
at_size = f" at {size}" if size else ""
flt_note = f" [filter: {sys.argv[7]}]" if flt else ""
print(f"{same} of {total} identical to {rev} ({sha[:10]}){at_size}{flt_note} ({render_s:.1f}s render, {jobs} workers)")
if fail_on_diff and (differing or added or removed):
    sys.exit(1)
PY
