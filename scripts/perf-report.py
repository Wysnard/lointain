"""Writes target/perf-report.html from verify/perf-ledger.tsv and verify/perf-budget.tsv: the
latest audit's numbers against the budget, and every audit before it. scripts/perf-audit.sh runs
it after each audit; run it alone to rebuild the page (python3 -I scripts/perf-report.py)."""
import html
import os

LEDGER = os.environ.get('LOINTAIN_PERF_LEDGER', 'verify/perf-ledger.tsv')
BUDGET = 'verify/perf-budget.tsv'
OUT = os.environ.get('LOINTAIN_PERF_REPORT', 'target/perf-report.html')
if not os.path.exists(LEDGER):
    raise SystemExit(f"no {LEDGER} yet: run scripts/perf-audit.sh first")
head = None
rows = []
locked = False
for line in open(LEDGER):
    if line.startswith('# when'):
        head = line[2:].rstrip('\n').split('\t')
    elif line.startswith('#'):
        # A note: "measured with the screen locked" marks the rows after it, until the next note.
        locked = 'screen locked' in line
    elif line.strip():
        r = dict(zip(head, line.rstrip('\n').split('\t')))
        r['build'] = r.get('build') or 'debug'
        if locked:
            r['when'] += ' (screen locked)'
        rows.append(r)
budget = {}
for line in open(BUDGET):
    if line.strip() and not line.startswith('#'):
        k, v, *rest = line.rstrip('\n').split('\t')
        budget[k] = float(v)
if not rows:
    raise SystemExit(f"{LEDGER} has no audits yet: run scripts/perf-audit.sh first")
last = rows[-1]
# The audit before this one, measured the same way (same pump, same UI load).
build = lambda r: r.get('build') or 'debug'
prev = next((r for r in reversed(rows[:-1]) if r['pump'] == last['pump'] and r['ui_load_ms'] == last['ui_load_ms'] and build(r) == build(last)), None)

# Every budgeted measure: (ledger column, label, unit, budget key, scale to budget units, at least?)
TILES = [
    ('uneven_pct', 'uneven scroll frames', '%', 'uneven_pct', 1, False),
    ('janky_pct', 'janky animation frames', '%', 'janky_pct', 1, False),
    ('main_late16', 'main thread a frame late', 'times', 'main_late16', 1, False),
    ('p99_ms', 'frame gap, 99th pct', 'ms', 'p99', 1, False),
    ('late_p99_ms', "Chromium's work late, 99th pct", 'ms', 'late_us_p99', 1000, False),
    ('video_dropped_pct', 'video frames dropped', '%', 'video_dropped_pct', 1, False),
    ('video_late_pct', 'video frames shown late', '%', 'video_late_pct', 1, False),
    ('scrolled_px', 'page scrolled', 'px', 'scrolled_min', 1, True),
    ('frames', 'animation frames', '', 'frames_min', 1, True),
]
def over(r, col, bkey, scale, least):
    lim = budget.get(bkey)
    if lim is None or not r.get(col):
        return False
    v = float(r[col]) * scale
    return v < lim if least else v > lim
tiles = []
for col, label, unit, bkey, scale, least in TILES:
    if not last.get(col):
        continue  # a measure older audits did not take
    v = float(last[col])
    lim = budget.get(bkey)
    bad = over(last, col, bkey, scale, least)
    lim_txt = '' if lim is None else f"{'at least' if least else 'budget'} {lim / scale:g}"
    was = '' if prev else "<span class=was>no earlier audit measured the same way</span>"
    if prev and prev.get(col):
        d = v - float(prev[col])
        was = f"<span class=was>last {float(prev[col]):g} ({'+' if d >= 0 else ''}{d:.2f})</span>"
    tiles.append(f"<div class='tile{' over' if bad else ''}'><div class=num>{v:g}<small>{unit}</small></div>"
                 f"<div class=label>{label}{(' &mdash; under the minimum' if least else ' &mdash; over budget') if bad else ''}</div><div class=meta>{lim_txt}{was}</div></div>")
cols = ['when', 'commit', 'build', 'pump', 'ui_load_ms', 'uneven_pct', 'janky_pct', 'video_dropped_pct', 'main_late16', 'late_p99_ms', 'verdict']
names = ['when', 'commit', 'build', 'pump', 'UI ms', 'uneven %', 'janky %', 'video drop %', 'late frames', 'Chromium p99 ms', 'verdict']
budget_of = {c: (k, sc, le) for c, _, _, k, sc, le in TILES}
def cell(r, c):
    cls = ''
    if c == 'verdict' and r.get(c) == 'fail':
        cls = 'bad'
    elif c in budget_of and over(r, c, *budget_of[c]):
        cls = 'bad'
    return f"<td class='{cls}'>{html.escape(r.get(c, ''))}</td>"
trs = ''.join('<tr>' + ''.join(cell(r, c) for c in cols) + '</tr>' for r in reversed(rows))
ok = last['verdict'] == 'ok'
page = f"""<!doctype html><html lang=en><head><meta charset=utf-8><meta name=viewport content="width=device-width,initial-scale=1">
<title>Lointain perf audit</title><style>
:root {{ --bg:#111214; --card:#1b1c20; --ink:#ececf1; --mute:#9a9ca6; --line:#2a2c32; --good:#4fbf7f; --bad:#e5654b; }}
@media (prefers-color-scheme: light) {{ :root {{ --bg:#f6f5f2; --card:#fff; --ink:#18181b; --mute:#63636b; --line:#e3e1dc; --good:#1f8a52; --bad:#c2410c; }} }}
body {{ margin:0; background:var(--bg); color:var(--ink); font:15px/1.45 -apple-system, system-ui, sans-serif; padding:28px 16px; }}
main {{ max-width:1040px; margin:0 auto; }}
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
.tile.over .label {{ color:var(--bad); font-weight:600; }}
.wrap {{ overflow-x:auto; background:var(--card); border:1px solid var(--line); border-radius:12px; }}
table {{ border-collapse:collapse; width:100%; font:13px ui-monospace, Menlo, monospace; font-variant-numeric:tabular-nums; }}
th, td {{ text-align:right; padding:7px 8px; border-bottom:1px solid var(--line); white-space:nowrap; }}
th {{ color:var(--mute); font-weight:500; font-family:-apple-system, system-ui, sans-serif; }}
td:nth-child(-n+3), th:nth-child(-n+3) {{ text-align:left; }}
td.bad {{ color:var(--bad); font-weight:600; }}
caption.cap {{ text-align:left; color:var(--mute); font:13px -apple-system, system-ui, sans-serif; padding:8px 10px; }}
p.note {{ color:var(--mute); font-size:13px; margin-top:14px; }}
</style></head><body><main>
<h1>Lointain perf audit</h1>
<p class=sub>Real Chromium scrolls a YouTube-shaped page (a playing 60 fps video pinned like a mini-player, a canvas animation and 400 thumbnails) with trackpad-like events at 120 Hz, beside {html.escape(last['ui_load_ms'])} ms of UI work a frame. Latest: {html.escape(last['when'])}, commit {html.escape(last['commit'])}, {html.escape(build(last))} build, {html.escape(last['pump'])} pump. &ldquo;last&rdquo; is the audit before it, measured the same way; uneven scroll frames vary by about 3 points from run to run at the default load, more under a heavy one.</p>
<div class=verdict>{'Within the perf budget' if ok else 'Over the perf budget'}</div>
<div class=tiles>{''.join(tiles)}</div>
<div class=wrap><table><caption class=cap>Every audit, newest first (scrolls sideways on a narrow screen)</caption><tr>{''.join(f'<th scope=col>{n}</th>' for n in names)}</tr>{trs}</table></div>
<p class=note>Medians of each audit's runs. The budget is verify/perf-budget.tsv; the pre-push hook refuses a push over it. Rebuilt by scripts/perf-report.py.</p>
</main></body></html>"""
os.makedirs(os.path.dirname(OUT) or '.', exist_ok=True)
open(OUT, 'w').write(page)
print(f"report: {OUT}")
