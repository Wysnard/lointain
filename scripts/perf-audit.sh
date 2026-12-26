#!/usr/bin/env bash
# The perf audit: scrolls a heavy, YouTube-shaped page (crates/app/tests/pages/bench.html: a real
# 60 fps video, bench.webm, pinned like a mini-player, a canvas animation and a grid of 400
# thumbnails) in real Chromium with 120 Hz trackpad-like wheel and pointer events, while a stand-in
# for the browser UI's drawing keeps the main thread busy, and reads how smooth the page's frames,
# its scrolling and the video were, and how late Chromium's work ran.
#
# The page window sits behind every other window and the app never activates: no focus taken,
# so agents may run it. It refuses a locked screen (nothing reaches a display) and a stale build.
#
# Fails (exit 1) when the run is worse than verify/perf-budget.tsv allows: that is the gate.
# Every run appends a row to verify/perf-ledger.tsv, so the trend stays in git.
#
# Usage: scripts/perf-audit.sh [--runs N] [--secs S] [--load MS] [--legacy]
#   --legacy  measures the old Chromium pump scheduling (LOINTAIN_PUMP=legacy), for before/after.
#   --no-ledger  measures without writing a ledger row.
#   --split  split view: a second heavy page (video and canvas running) beside the scrolled one.
#            The same budget applies: two pages on screen must scroll as smoothly as one.
#   LOINTAIN_PERF_LEDGER=FILE  another ledger (a trial), LOINTAIN_PERF_REPORT=FILE  another page.
set -uo pipefail
cd "$(dirname "$0")/.."
bin=dist/Lointain.app/Contents/MacOS/lointain
port=47184
runs=3; secs=6; load=4; legacy=""; ledger=1
while [ $# -gt 0 ]; do
  case "$1" in
    --runs) runs=$2; shift 2 ;;
    --secs) secs=$2; shift 2 ;;
    --load) load=$2; shift 2 ;;
    --legacy) legacy=1; shift ;;
    --no-ledger) ledger=""; shift ;;
    --split) export LOINTAIN_BENCH_SPLIT=1; shift ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
done
[ -x "$bin" ] || { echo "build first: scripts/bundle.sh --release" >&2; exit 2; }
if [ -n "$(find crates Cargo.toml Cargo.lock -newer "$bin" -type f -not -path '*/tests/*' -print -quit)" ]; then
  echo "not measured: crates/ or Cargo.toml/lock has changes newer than the bundle, so this would measure old code. Run scripts/bundle.sh first." >&2
  exit 2
fi
if python3 -I scripts/screen-locked.py; then
  echo "not measured: the screen is locked, so no frame reaches a display and the numbers would not be what a person sees. Unlock and run again." >&2
  exit 2
fi
mkdir -p target
log=target/perf-audit.log; : > "$log"
if curl -s -o /dev/null "http://127.0.0.1:$port/"; then
  echo "port $port is taken (another audit running?); wait for it to finish" >&2; exit 2
fi
python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >>"$log" 2>&1 &
server=$!
trap 'kill $server 2>/dev/null' EXIT
for _ in $(seq 1 50); do curl -s -o /dev/null "http://127.0.0.1:$port/bench.html" && break; sleep 0.1; done

results=()
for i in $(seq 1 "$runs"); do
  out=$(LOINTAIN_PUMP=${legacy:+legacy} "$bin" --bench "http://127.0.0.1:$port/bench.html" "$secs" "$load" 2>>"$log")
  code=$?
  echo "$out" >>"$log"
  if [ $code -ne 0 ]; then
    echo "run $i: the bench failed (exit $code); see $log" >&2
    echo "$out" >&2
    exit 2
  fi
  results+=("$(echo "$out" | tr '\n' ' ')")
done

# Median of each measure across runs, then the budget check.
build=$(cat dist/build-profile 2>/dev/null || echo unknown)
# A split run trends against split runs only.
[ -n "${LOINTAIN_BENCH_SPLIT:-}" ] && build="$build+split"
python3 -I - "$legacy" "$load" "$secs" "$ledger" "$build" "${results[@]}" <<'PY'
import json, re, subprocess, sys, statistics, datetime, os
legacy, load, secs, ledger, build, *outs = sys.argv[1:]
rows = []
for o in outs:
    page = json.loads(re.search(r'page (\{.*?\})', o).group(1))
    pump = dict(re.findall(r'(\w+)=(\S+)', o.split('perf:', 1)[1]))
    rows.append({**page, **{k: v for k, v in pump.items()}})
def med(k):
    return statistics.median(float(r[k]) for r in rows)
m = {k: med(k) for k in ['frames', 'p50', 'p95', 'p99', 'max', 'janky_pct', 'uneven_pct', 'scrolled', 'wheels', 'late_us_p50', 'late_us_p99', 'late_us_max', 'main_late8', 'main_late16', 'main_max_ms', 'video_dropped_pct', 'video_late_pct', 'video_frames']}
mode = 'legacy' if legacy else 'new'
budget = {}
for line in open('verify/perf-budget.tsv'):
    if line.startswith('#') or not line.strip():
        continue
    k, limit, *_ = line.rstrip('\n').split('\t')
    budget[k] = float(limit)
# Each budget line: (what, value, limit, over?)
checks = []
for k, limit in budget.items():
    if k == 'scrolled_min':
        checks.append(('page scrolled (px, at least)', m['scrolled'], limit, m['scrolled'] < limit))
    elif k == 'frames_min':
        checks.append(('animation frames (at least)', m['frames'], limit, m['frames'] < limit))
    elif k in m:
        names = {'video_dropped_pct': 'video frames dropped (%)', 'video_late_pct': 'video frames shown late (%)', 'uneven_pct': 'uneven scroll frames (%)', 'janky_pct': 'janky animation frames (%)', 'p99': 'frame gap p99 (ms)',
                 'late_us_p99': "Chromium's work late, p99 (us)", 'main_late16': 'main thread a frame late (times)'}
        checks.append((names.get(k, k), m[k], limit, m[k] > limit))
fails = [c for c in checks if c[3]]
# Creeping slower: more than 4 points of uneven scroll frames over the last audit of the same
# build is a fail even under the ceiling (run-to-run noise is about 3 points).
creep = None
# The last ledger row measured the same way, to compare against.
prev = None
path = os.environ.get('LOINTAIN_PERF_LEDGER', 'verify/perf-ledger.tsv')
if os.path.exists(path):
    rows_l = [l.rstrip('\n').split('\t') for l in open(path) if l.strip() and not l.startswith('#')]
    same = [r for r in rows_l if len(r) >= 17 and r[2] == mode and r[3] == load and (r[19] if len(r) > 19 else 'debug') == build]
    prev = same[-1] if same else None
if prev and len(prev) > 10:
    try:
        if m['uneven_pct'] > float(prev[10]) + 4:
            creep = f"uneven scroll frames {m['uneven_pct']:g}% vs {float(prev[10]):g}% at the last audit ({prev[1]}): more than 4 points worse"
            fails.append(('creep', m['uneven_pct'], float(prev[10]) + 4, True))
    except ValueError:
        pass
verdict = 'FAIL: over the perf budget' if fails else 'ok: within the perf budget'
print(f"{verdict}  ({build} build, {mode} pump, median of {len(rows)} runs of {secs} s, {load} ms of UI work a frame)")
print(f"  {'measure':<36}{'now':>10}{'budget':>10}{'last':>10}")
prev_of = {'video frames dropped (%)': 17, 'video frames shown late (%)': 18, 'uneven scroll frames (%)': 10, 'janky animation frames (%)': 9, 'frame gap p99 (ms)': 7, 'main thread a frame late (times)': 11,
           "Chromium's work late, p99 (us)": 13, 'page scrolled (px, at least)': 15, 'animation frames (at least)': 4}
for what, v, limit, over in checks:
    last = ''
    if prev and what in prev_of:
        x = float(prev[prev_of[what]]) if len(prev) > prev_of[what] else float('nan')
        last = '' if x != x else f"{x * 1000:.0f}" if what.startswith("Chromium") else f"{x:g}"
    mark = '  <- over' if over else ''
    print(f"  {what:<36}{v:>10g}{limit:>10g}{last:>10}{mark}")
print(f"  (last: {prev[0]} at {prev[1]})" if prev else "  (last: no earlier audit measured the same way)")
if creep:
    print("  " + creep + "  <- over")
print(f"  video: {m['video_frames']:.0f} frames presented (60 fps source)")
print(f"  also: frame gap p50 {m['p50']:.1f} ms, worst main-thread delay {m['main_max_ms']:.1f} ms, {m['wheels']:.0f} wheel events reached the page")
if ledger:
    sha = subprocess.run(['git', 'rev-parse', '--short', 'HEAD'], capture_output=True, text=True).stdout.strip()
    dirty = subprocess.run(['git', 'status', '--porcelain', 'crates'], capture_output=True, text=True).stdout.strip()
    new = not os.path.exists(path)
    with open(path, 'a') as f:
        if new:
            f.write('# when\tcommit\tpump\tui_load_ms\tframes\tp50_ms\tp95_ms\tp99_ms\tmax_ms\tjanky_pct\tuneven_pct\tmain_late16\tlate_p50_ms\tlate_p99_ms\tlate_max_ms\tscrolled_px\tverdict\tvideo_dropped_pct\tvideo_late_pct\tbuild\n')
        f.write('\t'.join(map(str, [datetime.datetime.now().strftime('%Y-%m-%d %H:%M'), sha + ('+' if dirty else ''), mode, load,
            f"{m['frames']:.0f}", m['p50'], m['p95'], m['p99'], m['max'], m['janky_pct'], m['uneven_pct'], f"{m['main_late16']:.0f}", f"{m['late_us_p50']/1000:.2f}",
            f"{m['late_us_p99']/1000:.2f}", f"{m['late_us_max']/1000:.1f}", f"{m['scrolled']:.0f}", 'fail' if fails else 'ok', m['video_dropped_pct'], m['video_late_pct'], build])) + '\n')
    sys.stdout.flush()
    subprocess.run([sys.executable, '-I', 'scripts/perf-report.py'])
if fails:
    print("What moves these numbers: main-thread time (the UI's poll and redraws, Chromium's pump). See crates/app/AGENTS.md, Performance.")
    sys.exit(1)
PY
