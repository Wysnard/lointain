#!/usr/bin/env bash
# The perf audit: scrolls a heavy, YouTube-shaped page (crates/app/tests/pages/bench.html: a
# playing canvas "video" over a grid of 400 thumbnails) in real Chromium with 120 Hz wheel and
# pointer events, while a stand-in for the browser UI's drawing keeps the main thread busy, and
# reads how smooth the page's own animation frames were and how late Chromium's work ran.
#
# The page window sits behind every other window and the app never activates: no focus taken,
# so agents may run it (it does draw, so it needs a logged-in, awake Mac).
#
# Fails (exit 1) when the run is worse than verify/perf-budget.tsv allows: that is the gate.
# Every run appends a row to verify/perf-ledger.tsv, so the trend stays in git.
#
# Usage: scripts/perf-audit.sh [--runs N] [--secs S] [--load MS] [--legacy]
#   --legacy  measures the old Chromium pump scheduling (LOINTAIN_PUMP=legacy), for before/after.
#   --no-ledger  measures without writing a ledger row.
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
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
done
[ -x "$bin" ] || { echo "build first: scripts/bundle.sh --release" >&2; exit 2; }
if [ -n "$(find crates -name '*.rs' -newer "$bin" -print -quit)" ]; then
  echo "warning: crates/ has changes newer than the bundle; run scripts/bundle.sh first, or this measures old code" >&2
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
python3 -I - "$legacy" "$load" "$secs" "$ledger" "${results[@]}" <<'PY'
import json, re, subprocess, sys, statistics, datetime, os
legacy, load, secs, ledger, *outs = sys.argv[1:]
rows = []
for o in outs:
    page = json.loads(re.search(r'page (\{.*?\})', o).group(1))
    pump = dict(re.findall(r'(\w+)=(\S+)', o.split('perf:', 1)[1]))
    rows.append({**page, **{k: v for k, v in pump.items()}})
def med(k):
    return statistics.median(float(r[k]) for r in rows)
m = {k: med(k) for k in ['frames', 'p50', 'p95', 'p99', 'max', 'janky_pct', 'uneven_pct', 'scrolled', 'wheels', 'late_us_p50', 'late_us_p99', 'late_us_max', 'main_late8', 'main_late16', 'main_max_ms']}
mode = 'legacy' if legacy else 'new'
print(f"perf audit ({mode} pump, {len(rows)} runs of {secs}s, {load} ms UI load per frame), medians:")
print(f"  frames {m['frames']:.0f}, frame gap p50 {m['p50']:.1f} ms, p95 {m['p95']:.1f}, p99 {m['p99']:.1f}, max {m['max']:.1f}")
print(f"  janky frames {m['janky_pct']:.1f}% (gap > 1.5x the median), uneven scroll frames {m['uneven_pct']:.1f}%")
print(f"  main thread late by 8 ms+ {m['main_late8']:.0f} times, 16 ms+ {m['main_late16']:.0f} times, worst {m['main_max_ms']:.1f} ms")
print(f"  Chromium work late by p50 {m['late_us_p50']/1000:.2f} ms, p99 {m['late_us_p99']/1000:.2f} ms, max {m['late_us_max']/1000:.1f} ms")
print(f"  page scrolled {m['scrolled']:.0f} px from {m['wheels']:.0f} wheel events")
budget = {}
for line in open('verify/perf-budget.tsv'):
    if line.startswith('#') or not line.strip():
        continue
    k, limit, *_ = line.rstrip('\n').split('\t')
    budget[k] = float(limit)
fails = []
for k, limit in budget.items():
    if k == 'scrolled_min':
        if m['scrolled'] < limit: fails.append(f"scrolled {m['scrolled']:.0f} px < {limit:.0f} (wheel events not reaching the page)")
    elif k == 'frames_min':
        if m['frames'] < limit: fails.append(f"frames {m['frames']:.0f} < {limit:.0f}")
    elif k in m and m[k] > limit:
        fails.append(f"{k} {m[k]:.2f} > budget {limit:g}")
if ledger:
    sha = subprocess.run(['git', 'rev-parse', '--short', 'HEAD'], capture_output=True, text=True).stdout.strip()
    dirty = subprocess.run(['git', 'status', '--porcelain', 'crates'], capture_output=True, text=True).stdout.strip()
    path = 'verify/perf-ledger.tsv'
    new = not os.path.exists(path)
    with open(path, 'a') as f:
        if new:
            f.write('# when\tcommit\tpump\tui_load_ms\tframes\tp50_ms\tp95_ms\tp99_ms\tmax_ms\tjanky_pct\tuneven_pct\tmain_late16\tlate_p50_ms\tlate_p99_ms\tlate_max_ms\tscrolled_px\tverdict\n')
        f.write('\t'.join(map(str, [datetime.datetime.now().strftime('%Y-%m-%d %H:%M'), sha + ('+' if dirty else ''), mode, load,
            f"{m['frames']:.0f}", m['p50'], m['p95'], m['p99'], m['max'], m['janky_pct'], m['uneven_pct'], f"{m['main_late16']:.0f}", f"{m['late_us_p50']/1000:.2f}",
            f"{m['late_us_p99']/1000:.2f}", f"{m['late_us_max']/1000:.1f}", f"{m['scrolled']:.0f}", 'fail' if fails else 'ok'])) + '\n')
if fails:
    print("FAIL over the perf budget (verify/perf-budget.tsv):")
    for x in fails: print("  " + x)
    sys.exit(1)
print("ok: within the perf budget")
PY
