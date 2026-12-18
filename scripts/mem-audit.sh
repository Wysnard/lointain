#!/usr/bin/env bash
# The memory audit: measures Lointain's real macOS physical RAM footprint (`ri_phys_footprint`,
# matching Activity Monitor's Memory column) across the entire `Lointain` process tree (Main
# browser/Rune process + Chromium GPU, Network, Utility, and Renderer helper processes).
#
# Runs the bundled app in the background (LOINTAIN_BACKGROUND=1: never becomes the active app,
# takes no focus, muted, scratch profile) against deterministic local web pages served over
# `*.localhost` with `Origin-Agent-Cluster: ?1` so each tab exercises a real isolated renderer
# (DOM, canvas, realistic JS state).
#
# Measures three workloads per run (each sampled 10 times over 5 s after settling, reporting
# both median and peak across samples and printing every run):
#   - 1-tab:           single realistic page loaded and settled
#   - 20-tabs-alive:   20 realistic pages kept alive (`LOINTAIN_MAX_AWAKE=0`) — measures pure
#                      browser/overlay/engine savings with zero pages closed
#   - 20-tabs-workset: 20 realistic pages with the default 5-tab working set (`max_awake=5`)
#                      after the real 30 s grace period — 5 live MRU tabs + 15 sleeping tabs
#
# Usage: scripts/mem-audit.sh [--runs N] [--tabs N] [--no-ledger] [--no-budget] [--quick] [-h|--help]
#   --runs N       number of full runs to median (default: 1)
#   --tabs N       number of tabs in multi-tab workloads (default: 20)
#   --quick        skip the 45 s opt-in workset run (measure 1-tab + 20-tabs-alive only)
#   --no-ledger    do not append a row to verify/mem-ledger.tsv
#   --no-budget    measure without checking verify/mem-budget.tsv
#   LOINTAIN_MEM_LEDGER=FILE   write to another ledger file
#   LOINTAIN_MEM_AUDIT_PLANT=all|no_cap|eager_overlays|no_engine_flags
set -uo pipefail
cd "$(dirname "$0")/.."

usage() {
  sed -n '2,25p' "$0" | sed 's/^# \{0,1\}//'
}

bin=dist/Lointain.app/Contents/MacOS/lointain
runs=1
tabs=20
ledger=1
check_budget=1
quick=""

while [ $# -gt 0 ]; do
  case "$1" in
    -h|--help) usage; exit 0 ;;
    --runs) [ $# -ge 2 ] || { echo "error: --runs requires a value" >&2; exit 2; }; runs=$2; shift 2 ;;
    --tabs) [ $# -ge 2 ] || { echo "error: --tabs requires a value" >&2; exit 2; }; tabs=$2; shift 2 ;;
    --no-ledger) ledger=""; shift ;;
    --no-budget) check_budget=""; shift ;;
    --quick) quick=1; shift ;;
    *) echo "unknown option $1 (try --help)" >&2; exit 2 ;;
  esac
done

[ -x "$bin" ] || { echo "build first: scripts/bundle.sh (or --release)" >&2; exit 2; }
if [ -n "$(find crates Cargo.toml Cargo.lock -newer "$bin" -type f -not -path '*/tests/*' -print -quit)" ]; then
  echo "not measured: crates/ or Cargo.toml/lock has changes newer than the bundle. Run scripts/bundle.sh first." >&2
  exit 2
fi
if python3 -I scripts/screen-locked.py; then
  echo "not measured: the screen is locked. Unlock and run again." >&2
  exit 2
fi

mkdir -p target/mem-audit
build=$(cat dist/build-profile 2>/dev/null || echo unknown)
build_sha=$(cat dist/build-sha 2>/dev/null || git rev-parse --short HEAD)

python3 -I - "$bin" "$runs" "$tabs" "$ledger" "$check_budget" "$build" "$build_sha" "$quick" <<'PY'
import ctypes, datetime, http.server, os, shutil, socketserver, statistics, subprocess, sys, tempfile, threading, time

bin_path, runs_s, tabs_s, ledger_s, budget_s, build, build_sha, quick_s = sys.argv[1:9]
runs = int(runs_s)
tabs = int(tabs_s)
write_ledger = bool(ledger_s)
check_budget = bool(budget_s)
quick = bool(quick_s)

# ---- macOS proc_pid_rusage (RUSAGE_INFO_V4) for exact ri_phys_footprint ----
lib = ctypes.CDLL("/usr/lib/libSystem.B.dylib")

class rusage_info_v4(ctypes.Structure):
    _fields_ = [
        ("ri_uuid", ctypes.c_uint8 * 16),
        ("ri_user_time", ctypes.c_uint64),
        ("ri_system_time", ctypes.c_uint64),
        ("ri_pkg_idle_wkups", ctypes.c_uint64),
        ("ri_interrupt_wkups", ctypes.c_uint64),
        ("ri_pageins", ctypes.c_uint64),
        ("ri_wired_size", ctypes.c_uint64),
        ("ri_resident_size", ctypes.c_uint64),
        ("ri_phys_footprint", ctypes.c_uint64),
        ("ri_proc_start_abstime", ctypes.c_uint64),
        ("ri_proc_exit_abstime", ctypes.c_uint64),
        ("ri_child_user_time", ctypes.c_uint64),
        ("ri_child_system_time", ctypes.c_uint64),
        ("ri_child_pkg_idle_wkups", ctypes.c_uint64),
        ("ri_child_interrupt_wkups", ctypes.c_uint64),
        ("ri_child_pageins", ctypes.c_uint64),
        ("ri_child_elapsed_abstime", ctypes.c_uint64),
        ("ri_diskio_bytesread", ctypes.c_uint64),
        ("ri_diskio_byteswritten", ctypes.c_uint64),
        ("ri_cpu_time_qos_default", ctypes.c_uint64),
        ("ri_cpu_time_qos_maintenance", ctypes.c_uint64),
        ("ri_cpu_time_qos_background", ctypes.c_uint64),
        ("ri_cpu_time_qos_utility", ctypes.c_uint64),
        ("ri_cpu_time_qos_legacy", ctypes.c_uint64),
        ("ri_cpu_time_qos_user_initiated", ctypes.c_uint64),
        ("ri_cpu_time_qos_user_interactive", ctypes.c_uint64),
        ("ri_billed_system_time", ctypes.c_uint64),
        ("ri_serviced_system_time", ctypes.c_uint64),
        ("ri_logical_writes", ctypes.c_uint64),
        ("ri_lifetime_max_phys_footprint", ctypes.c_uint64),
        ("ri_instructions", ctypes.c_uint64),
        ("ri_cycles", ctypes.c_uint64),
        ("ri_billed_energy", ctypes.c_uint64),
        ("ri_serviced_energy", ctypes.c_uint64),
        ("ri_interval_max_phys_footprint", ctypes.c_uint64),
        ("ri_runnable_time", ctypes.c_uint64),
    ]

def phys_footprint_mib(pid):
    info = rusage_info_v4()
    if lib.proc_pid_rusage(int(pid), 4, ctypes.byref(info)) != 0:
        return None
    return info.ri_phys_footprint / (1024.0 * 1024.0)

def descendant_pids(root_pid):
    seen = []
    queue = [root_pid]
    visited = {root_pid}
    while queue:
        p = queue.pop(0)
        seen.append(p)
        try:
            out = subprocess.check_output(["pgrep", "-P", str(p)], stderr=subprocess.DEVNULL, text=True)
            for line in out.splitlines():
                c = int(line.strip())
                if c not in visited:
                    visited.add(c)
                    queue.append(c)
        except subprocess.CalledProcessError:
            pass
    return seen

def classify_pid(pid, root_pid):
    if pid == root_pid:
        return "main"
    try:
        cmd = subprocess.check_output(["ps", "-p", str(pid), "-o", "command="], stderr=subprocess.DEVNULL, text=True)
    except subprocess.CalledProcessError:
        return "other"
    if "--type=renderer" in cmd:
        return "renderer"
    if "--type=gpu-process" in cmd:
        return "gpu"
    if "--utility-sub-type=network.mojom.NetworkService" in cmd:
        return "network"
    if "--type=utility" in cmd:
        return "utility"
    return "other"

def sample_tree(root_pid):
    pids = descendant_pids(root_pid)
    cats = {"main": 0.0, "gpu": 0.0, "network": 0.0, "utility": 0.0, "renderer": 0.0, "other": 0.0}
    counts = {"main": 0, "gpu": 0, "network": 0, "utility": 0, "renderer": 0, "other": 0}
    for p in pids:
        mib = phys_footprint_mib(p)
        if mib is None:
            continue
        c = classify_pid(p, root_pid)
        cats[c] += mib
        counts[c] += 1
    cats["total"] = sum(cats.values())
    cats["procs"] = sum(counts.values())
    cats["renderers"] = counts["renderer"]
    return cats

# ---- Deterministic local multi-origin test server ----
PAGE_HTML = """<!doctype html>
<html>
<head>
<meta charset="utf-8">
<title>Site {idx} — Realistic Tab</title>
<style>
  body {{ font-family: -apple-system, sans-serif; margin: 24px; background: #f8f9fb; color: #1a1d24; }}
  .grid {{ display: grid; grid-template-columns: repeat(4, 1fr); gap: 12px; margin-top: 16px; }}
  .card {{ background: #fff; border-radius: 10px; padding: 12px; box-shadow: 0 1px 3px rgba(0,0,0,0.08); }}
  canvas {{ width: 100%; height: 140px; border-radius: 8px; display: block; }}
</style>
</head>
<body>
  <h1>Site {idx} Dashboard</h1>
  <canvas id="c" width="960" height="280"></canvas>
  <div class="grid" id="grid"></div>
  <script>
    const grid = document.getElementById('grid');
    const frag = document.createDocumentFragment();
    for (let i = 0; i < 120; i++) {{
      const d = document.createElement('div');
      d.className = 'card';
      d.textContent = 'Item ' + i + ' on site {idx} — ' + 'lorem ipsum dolor sit amet '.repeat(4);
      frag.appendChild(d);
    }}
    grid.appendChild(frag);
    const ctx = document.getElementById('c').getContext('2d');
    ctx.fillStyle = 'hsl(' + (({idx} * 37) % 360) + ', 55%, 55%)';
    ctx.fillRect(0, 0, 960, 280);
    for (let i = 0; i < 200; i++) {{
      ctx.fillStyle = 'rgba(255,255,255,0.25)';
      ctx.fillRect((i * 19) % 900, (i * 11) % 240, 48, 32);
    }}
    window.__appState = Array.from({{length: 2048}}, (_, i) => ({{
      id: i,
      site: {idx},
      buf: new Uint8Array(2048).fill((i + {idx}) & 255),
      text: 'state-' + i + '-' + 'x'.repeat(256)
    }}));
    document.title = 'LOADED:{idx}';
  </script>
</body>
</html>
"""

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        host = self.headers.get("Host", "site1.localhost")
        idx = 1
        if host.startswith("site"):
            try:
                idx = int(host.split(".")[0][4:])
            except ValueError:
                idx = 1
        body = PAGE_HTML.format(idx=idx).encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Origin-Agent-Cluster", "?1")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, fmt, *args):
        pass

class ThreadedHTTPServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True

server = ThreadedHTTPServer(("127.0.0.1", 0), Handler)
port = server.server_address[1]
threading.Thread(target=server.serve_forever, daemon=True).start()

def run_workload(name, num_tabs, wait_after_open, extra_env=None):
    home = os.path.realpath(tempfile.mkdtemp(prefix=f"mem-{name}-", dir="target/mem-audit"))
    log_path = os.path.join("target/mem-audit", f"{name}.log")
    steps = []
    t = 2.0
    for i in range(2, num_tabs + 1):
        steps.append(f"{t:.2f}:open=http://site{i}.localhost:{port}/")
        t += 0.45
    sample_start = max(8.0, t + wait_after_open)
    sample_end = sample_start + 4.5
    quit_t = sample_end + 1.5
    steps.append(f"{sample_end:.2f}:dump")
    steps.append(f"{quit_t:.2f}:quit")

    env = os.environ.copy()
    env.update({
        "LOINTAIN_HOME": home,
        "LOINTAIN_MUTE": "1",
        "LOINTAIN_MOCK_KEYCHAIN": "1",
        "LOINTAIN_BACKGROUND": "1",
        "LOINTAIN_OPEN": f"http://site1.localhost:{port}/",
        "LOINTAIN_POKE": ",".join(steps),
    })
    if extra_env:
        env.update(extra_env)

    with open(log_path, "wb") as lf:
        proc = subprocess.Popen([bin_path], env=env, stdout=lf, stderr=subprocess.STDOUT)

    samples = []
    start = time.monotonic()
    next_sample = sample_start
    try:
        while proc.poll() is None:
            elapsed = time.monotonic() - start
            if elapsed >= next_sample and elapsed <= sample_end + 0.1:
                samples.append(sample_tree(proc.pid))
                next_sample += 0.5
            if elapsed > quit_t + 25.0:
                proc.terminate()
                time.sleep(1.0)
                if proc.poll() is None:
                    proc.kill()
                raise RuntimeError(f"{name}: app did not quit in time (log: {log_path})")
            time.sleep(0.1)
    finally:
        if proc.poll() is None:
            proc.kill()
        shutil.rmtree(home, ignore_errors=True)

    log_txt = open(log_path, errors="replace").read()
    if "background: took_focus=false" not in log_txt:
        raise RuntimeError(f"{name}: missing background: took_focus=false in {log_path}")
    if f"tabs={num_tabs} " not in log_txt:
        raise RuntimeError(f"{name}: expected tabs={num_tabs} in {log_path}")
    if f'active title="LOADED:{num_tabs}"' not in log_txt:
        raise RuntimeError(f"{name}: active page did not finish loading (missing LOADED:{num_tabs} in {log_path})")
    if len(samples) < 3:
        raise RuntimeError(f"{name}: too few footprint samples ({len(samples)}) in {log_path}")

    keys = ["total", "main", "gpu", "network", "utility", "renderer", "other", "procs", "renderers"]
    out = {k: statistics.median(s[k] for s in samples) for k in keys}
    out["total_peak"] = max(s["total"] for s in samples)
    out["main_peak"] = max(s["main"] for s in samples)
    return out

def fmt_row(label, d):
    return (
        f"  {label:<16} {d['total']:6.1f} MiB (pk {d['total_peak']:6.1f}) | "
        f"main {d['main']:5.1f}  gpu {d['gpu']:5.1f}  net {d['network']:4.1f}  "
        f"util {d['utility']:4.1f}  rend {d['renderer']:5.1f} ({int(d['renderers'])}p)"
    )

single_runs = []
alive_runs = []
workset_runs = []

for r in range(runs):
    print(f"[run {r+1}/{runs}] measuring 1-tab...", flush=True)
    s_1 = run_workload(f"1tab-r{r+1}", 1, 6.0)
    single_runs.append(s_1)
    print(f"[run {r+1}/{runs}] measuring {tabs}-tabs-alive (max_awake=0)...", flush=True)
    s_a = run_workload(f"{tabs}alive-r{r+1}", tabs, 4.0, extra_env={"LOINTAIN_MAX_AWAKE": "0"})
    alive_runs.append(s_a)
    if not quick:
        print(f"[run {r+1}/{runs}] measuring {tabs}-tabs-workset (opt-in max_awake=5, 30s grace)...", flush=True)
        # Wait past the real 30 s grace period so excess tabs sleep legitimately.
        s_w = run_workload(f"{tabs}workset-r{r+1}", tabs, 33.0, extra_env={"LOINTAIN_MAX_AWAKE": "5"})
        workset_runs.append(s_w)
    if runs > 1:
        print(f"run {r+1}/{runs}:")
        print(fmt_row("1-tab", s_1))
        print(fmt_row(f"{tabs}-tabs-alive", s_a))
        if not quick:
            print(fmt_row(f"{tabs}-tabs-workset", s_w))

server.shutdown()

def med_dict(rows):
    keys = ["total", "total_peak", "main", "main_peak", "gpu", "network", "utility", "renderer", "other", "procs", "renderers"]
    return {k: statistics.median(r[k] for r in rows) for k in keys}

s1 = med_dict(single_runs)
sa = med_dict(alive_runs)
sw = med_dict(workset_runs) if workset_runs else None

budget_path = "verify/mem-budget.tsv"
fails = []
if check_budget and os.path.exists(budget_path):
    budget = {}
    for line in open(budget_path):
        if line.startswith("#") or not line.strip():
            continue
        k, limit, *_ = line.rstrip("\n").split("\t")
        budget[k] = float(limit)
    checks = [
        ("single_total_mib", s1["total"]),
        ("single_main_mib", s1["main"]),
        ("single_renderers_max", s1["renderers"]),
    ]
    if sw is not None:
        checks.extend([
            ("workset_total_mib", sw["total"]),
            ("workset_main_mib", sw["main"]),
            ("workset_renderers_max", sw["renderers"]),
        ])
    for k, val in checks:
        if k in budget and val > budget[k]:
            fails.append((k, val, budget[k]))

verdict = "FAIL: over memory budget" if fails else "ok: within memory budget"
if not (check_budget and os.path.exists(budget_path)):
    verdict = "measured (no verify/mem-budget.tsv yet)"

print(f"{verdict}  ({build} @ {build_sha}, median of {runs} run(s), 10 samples/run, {tabs} tabs, took_focus=false)")
print(fmt_row("1-tab (idle)", s1))
print(fmt_row(f"{tabs}-tabs-alive", sa))
base_1, base_20 = 497.6, 1650.7
if sw is not None:
    print(fmt_row(f"{tabs}-tabs-workset", sw))
    print(f"  vs baseline ({base_1:.1f} 1-tab / {base_20:.1f} {tabs}-tab): 1-tab idle {base_1/s1['total']:.2f}x | {tabs}-tab default {base_20/sa['total']:.2f}x | opt-in max_awake=5 {base_20/sw['total']:.2f}x")
    target_5x = base_20 / 5.0
    met = "MET" if sw["total"] <= target_5x else "NOT MET"
    print(f"  5x target (<= {target_5x:.1f} MiB on {tabs} tabs): {met} (GPU memory depends on the page: this benchmark's heavy 120-card+canvas pages hold ~360 MiB; lighter pages hold ~70 MiB; 1-tab idle floor ~280-300 MiB)")
else:
    print(f"  vs baseline ({base_1:.1f} 1-tab / {base_20:.1f} {tabs}-tab): 1-tab idle {base_1/s1['total']:.2f}x | {tabs}-tab default {base_20/sa['total']:.2f}x")
print("  note: idle main-process numbers; showing an overlay window (toast/hover/bar) briefly adds ~200 MiB until reclaimed after 60 s idle. Deterministic local *.localhost pages (real 100-300 MiB SPAs save more per slept tab and less from main/GPU).")
for k, val, lim in fails:
    print(f"  OVER  {k}: {val:.1f} > limit {lim:.1f}")

if write_ledger:
    ledger_path = os.environ.get("LOINTAIN_MEM_LEDGER", "verify/mem-ledger.tsv")
    os.makedirs(os.path.dirname(ledger_path), exist_ok=True)
    new_file = not os.path.exists(ledger_path)
    now = datetime.datetime.now().strftime("%Y-%m-%d %H:%M")
    plant = os.environ.get("LOINTAIN_MEM_AUDIT_PLANT", "")
    note = f"plant={plant}" if plant else "clean"
    wt = f"{sw['total']:.1f}" if sw else "-"
    wm = f"{sw['main']:.1f}" if sw else "-"
    wr = f"{int(sw['renderers'])}" if sw else "-"
    with open(ledger_path, "a") as f:
        if new_file:
            f.write("# date\tsha\tbuild\ttabs\tsingle_total\tsingle_main\talive_total\tworkset_total\tworkset_main\tworkset_renderers\tnote\n")
        f.write(
            f"{now}\t{build_sha}\t{build}\t{tabs}\t"
            f"{s1['total']:.1f}\t{s1['main']:.1f}\t"
            f"{sa['total']:.1f}\t{wt}\t{wm}\t{wr}\t{note}\n"
        )

sys.exit(1 if fails else 0)
PY
