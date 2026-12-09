"""Writes target/perf-report.html from verify/perf-ledger.tsv and verify/perf-budget.tsv: the
latest audit's numbers against the budget, and every audit before it. scripts/perf-audit.sh runs
it after each audit; run it alone to rebuild the page (python3 -I scripts/perf-report.py)."""
import html
import os

LEDGER, BUDGET, OUT = 'verify/perf-ledger.tsv', 'verify/perf-budget.tsv', 'target/perf-report.html'
if not os.path.exists(LEDGER):
    raise SystemExit(f"no {LEDGER} yet: run scripts/perf-audit.sh first")
head = None
rows = []
for line in open(LEDGER):
    if line.startswith('# when'):
        head = line[2:].rstrip('\n').split('\t')
    elif line.strip() and not line.startswith('#'):
        rows.append(dict(zip(head, line.rstrip('\n').split('\t'))))
budget = {}
for line in open(BUDGET):
    if line.strip() and not line.startswith('#'):
        k, v, *rest = line.rstrip('\n').split('\t')
        budget[k] = float(v)
last = rows[-1]
before = next((r for r in reversed(rows[:-1]) if r['pump'] != last['pump'] and r['ui_load_ms'] == last['ui_load_ms']), None)

TILES = [
    ('uneven_pct', 'uneven scroll frames', '%', 'uneven_pct'),
    ('janky_pct', 'janky animation frames', '%', 'janky_pct'),
    ('main_late16', 'main thread a frame late', 'times', 'main_late16'),
    ('p99_ms', 'frame gap, 99th pct', 'ms', 'p99'),
]
tiles = []
for col, label, unit, bkey in TILES:
    v = float(last[col])
    lim = budget.get(bkey)
    over = lim is not None and v > lim
    cmp = f"<span class=was>{html.escape(before['pump'])}: {float(before[col]):g}</span>" if before else ''
    tiles.append(f"<div class='tile{' over' if over else ''}'><div class=num>{v:g}<small>{unit}</small></div>"
                 f"<div class=label>{label}</div><div class=meta>budget {lim:g} {cmp}</div></div>" if lim is not None else
                 f"<div class=tile><div class=num>{v:g}<small>{unit}</small></div><div class=label>{label}</div><div class=meta>{cmp}</div></div>")
cols = ['when', 'commit', 'pump', 'ui_load_ms', 'uneven_pct', 'janky_pct', 'p99_ms', 'main_late16', 'late_p99_ms', 'scrolled_px', 'verdict']
names = ['when', 'commit', 'pump', 'UI ms/frame', 'uneven %', 'janky %', 'gap p99 ms', 'late frames', 'Chromium late p99 ms', 'scrolled px', 'verdict']
trs = ''.join('<tr>' + ''.join(f"<td class='{'bad' if c == 'verdict' and r.get(c) == 'fail' else ''}'>{html.escape(r.get(c, ''))}</td>" for c in cols) + '</tr>' for r in reversed(rows))
ok = last['verdict'] == 'ok'
page = f"""<!doctype html><html><head><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1">
<title>Lointain perf audit</title><style>
:root {{ --bg:#111214; --card:#1b1c20; --ink:#ececf1; --mute:#9a9ca6; --line:#2a2c32; --good:#4fbf7f; --bad:#e5654b; }}
@media (prefers-color-scheme: light) {{ :root {{ --bg:#f6f5f2; --card:#fff; --ink:#18181b; --mute:#63636b; --line:#e3e1dc; --good:#1f8a52; --bad:#c2410c; }} }}
body {{ margin:0; background:var(--bg); color:var(--ink); font:15px/1.45 -apple-system, system-ui, sans-serif; padding:28px 16px; }}
main {{ max-width:980px; margin:0 auto; }}
h1 {{ font-size:22px; margin:0 0 4px; letter-spacing:-.01em; }}
.sub {{ color:var(--mute); margin:0 0 22px; }}
.verdict {{ display:inline-block; font-weight:600; padding:4px 10px; border-radius:999px; margin-bottom:18px; border:1px solid currentColor; color:{'var(--good)' if ok else 'var(--bad)'}; }}
.tiles {{ display:grid; grid-template-columns:repeat(auto-fit,minmax(200px,1fr)); gap:12px; margin-bottom:26px; }}
.tile {{ background:var(--card); border:1px solid var(--line); border-radius:12px; padding:16px; }}
.tile.over {{ border-color:var(--bad); }}
.num {{ font:600 34px/1 ui-monospace, SFMono-Regular, Menlo, monospace; font-variant-numeric:tabular-nums; }}
.num small {{ font-size:14px; color:var(--mute); margin-left:4px; font-weight:400; }}
.label {{ margin-top:8px; }}
.meta {{ color:var(--mute); font-size:13px; margin-top:2px; }}
.was {{ margin-left:8px; }}
.wrap {{ overflow-x:auto; background:var(--card); border:1px solid var(--line); border-radius:12px; }}
table {{ border-collapse:collapse; width:100%; font:13px ui-monospace, Menlo, monospace; font-variant-numeric:tabular-nums; }}
th, td {{ text-align:right; padding:8px 10px; border-bottom:1px solid var(--line); white-space:nowrap; }}
th {{ color:var(--mute); font-weight:500; font-family:-apple-system, system-ui, sans-serif; }}
td:nth-child(-n+3), th:nth-child(-n+3) {{ text-align:left; }}
td.bad {{ color:var(--bad); font-weight:600; }}
p.note {{ color:var(--mute); font-size:13px; margin-top:14px; }}
</style></head><body><main>
<h1>Lointain perf audit</h1>
<p class=sub>Real Chromium scrolls a YouTube-shaped page (a playing canvas video over 400 thumbnails) with trackpad-like events at 120 Hz, beside {html.escape(last['ui_load_ms'])} ms of UI work a frame. Latest: {html.escape(last['when'])}, commit {html.escape(last['commit'])}, {html.escape(last['pump'])} pump.</p>
<div class=verdict>{'Within the perf budget' if ok else 'Over the perf budget'}</div>
<div class=tiles>{''.join(tiles)}</div>
<div class=wrap><table><tr>{''.join(f'<th>{n}</th>' for n in names)}</tr>{trs}</table></div>
<p class=note>Medians of each audit's runs. The budget is verify/perf-budget.tsv; the pre-push hook refuses a push over it. Rebuilt by scripts/perf-report.py.</p>
</main></body></html>"""
os.makedirs('target', exist_ok=True)
open(OUT, 'w').write(page)
print(f"report: {OUT}")
