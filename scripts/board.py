#!/usr/bin/env python3
"""The board: the paths a person takes through Lointain, as a static page to share.

  python3 -I scripts/board.py           draw it into target/board/site
  python3 -I scripts/board.py --open    and open it in the default browser (takes focus)

design/journeys.toml says which steps there are; each one's picture is its headless scene, so the
page always shows what the code draws. design/board.html is the page. Needs macOS (`sips` makes
the small pictures). Takes no focus without --open.
"""

from __future__ import annotations

import concurrent.futures
import html
import json
import pathlib
import shutil
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "debug" / "lointain"
OUT = ROOT / "target" / "board"
SITE = OUT / "site"
TILE = (1320, 860)  # WINDOW in crates/app/src/lib.rs: the size every scene is drawn at
GAP = 200  # between two steps, room for the arrow
ROW_NAME, STEP_NAME = 190, 130  # above a row's pictures: the row's name, then each step's
ROW_GAP, JOURNEY_GAP = 150, 700
TITLE = 760  # above a journey: its name, large enough to read with the whole board in view
COLUMNS, COLUMN_GAP = 3, 1300  # the journeys, down one column and then the next
SMALL = 880  # px wide: what the page shows until someone zooms in
AT_ONCE = 4  # scenes drawn side by side


def fail(msg: str):
    sys.exit(f"board: {msg}")


def lay_out(doc: dict, scenes: set[str]) -> dict:
    """Places every step on the canvas: a row per path, a side path under the step it leaves."""
    steps, names, lines, journeys, left, y, width, height = [], [], [], [], 0, 0, 0, 0
    tall = lambda j: TITLE + len(j["row"]) * (ROW_NAME + STEP_NAME + TILE[1] + ROW_GAP) + JOURNEY_GAP
    # A column is full at the height that takes the journeys, in their order, in COLUMNS columns.
    full = max(tall(j) for j in doc["journey"])
    while columns(map(tall, doc["journey"]), full) > COLUMNS:
        full += 100
    for j in doc["journey"]:
        if y and y + tall(j) > full:
            left, y = width + COLUMN_GAP, 0
        top_of, first = y, len(steps)
        placed: dict[str, dict] = {}
        y += TITLE
        for r, row in enumerate(j["row"]):
            code = f"{j['number']}{chr(64 + r) if r else ''}"
            x0, parent = left, None
            if "from" in row:
                parent = placed.get(row["from"]) or fail(f"\"{row['name']}\" leaves from \"{row['from']}\", which is no earlier step")
                x0 = parent["x"]
                lines.append(f"M{x0 + 40} {parent['y'] + TILE[1] + 20}V{y - 10}")
            title = f"{code} · {row['name']}"
            names.append({"text": title, "x": x0, "y": y})
            top = y + ROW_NAME + STEP_NAME
            for i, step in enumerate(row["step"]):
                if step["scene"] not in scenes:
                    fail(f"\"{step['name']}\" names the scene \"{step['scene']}\", which is not in SCENES")
                s = {**step, "id": f"{code}.{i + 1}", "x": x0 + i * (TILE[0] + GAP), "y": top}
                if i:
                    mid = top + TILE[1] // 2
                    lines.append(f"M{s['x'] - GAP + 40} {mid}H{s['x'] - 40}m-28 -28l28 28l-28 28")
                steps.append(s)
                placed[step["name"]] = s
                width = max(width, s["x"] + TILE[0])
            y = top + TILE[1] + ROW_GAP
        y -= ROW_GAP
        right = max(s["x"] for s in steps[first:]) + TILE[0]
        journeys.append({"number": j["number"], "name": j["name"], "x": left, "y": top_of, "w": right - left, "h": y - top_of})
        height = max(height, y)
        y += JOURNEY_GAP
    return {"steps": steps, "names": names, "lines": lines, "journeys": journeys, "size": [width, height]}


def columns(heights, full: int) -> int:
    """How many columns no taller than `full` it takes to stack `heights` in order."""
    n, y = 1, 0
    for h in heights:
        n, y = (n + 1, h) if y and y + h > full else (n, y + h)
    return n


def find(node, key: str):
    """The rect of the element keyed `key` in a render tree."""
    if isinstance(node, dict):
        if node.get("key") == key and node.get("rect"):
            return node["rect"]
        node = list(node.values())
    if isinstance(node, list):
        for child in node:
            if (rect := find(child, key)) is not None:
                return rect
    return None


def draw(scene: str) -> dict:
    """One scene: its picture, a small copy of it, and its render tree."""
    png, tree = SITE / f"{scene}.png", OUT / f"{scene}.json"
    run = subprocess.run([BIN, "--scene", scene, "--snap", png, "--tree", tree, "--at", "1.0", "--scale", "2"], capture_output=True, text=True)
    if run.returncode or not png.exists():
        fail(f"scene {scene!r} did not draw:\n{run.stderr[-2000:]}")
    subprocess.run(["sips", "--resampleWidth", str(SMALL), png, "--out", SITE / f"{scene}-small.png"], check=True, capture_output=True)
    return json.loads(tree.read_text())


def page(board: dict, trees: dict[str, dict], rev: str) -> str:
    esc = html.escape
    parts = [f'<svg width="{board["size"][0]}" height="{board["size"][1]}" aria-hidden="true"><path d="{"".join(board["lines"])}"/></svg>']
    parts += [f'<h1 id="j{j["number"]}" data-box="{j["x"]},{j["y"]},{j["w"]},{j["h"]}" style="left:{j["x"]}px;top:{j["y"]}px">{j["number"]} {esc(j["name"])}</h1>' for j in board["journeys"]]
    parts += [f'<h2 style="left:{n["x"]}px;top:{n["y"]}px">{esc(n["text"])}</h2>' for n in board["names"]]
    for s in board["steps"]:
        ring = ""
        if "mark" in s:
            rect = find(trees[s["scene"]], s["mark"]) or fail(f"{s['id']} rings \"{s['mark']}\", which the scene {s['scene']!r} does not draw")
            x, y, w, h = rect if isinstance(rect, list) else (rect[k] for k in ("x", "y", "w", "h"))
            ring = f'<i style="left:{x:.0f}px;top:{y:.0f}px;width:{w:.0f}px;height:{h:.0f}px"></i>'
        parts.append(
            f'<a class="step" id="s{s["id"]}" href="#{s["id"]}" data-note="{esc(s["note"])}" draggable="false" style="left:{s["x"]}px;top:{s["y"]}px">'
            f'<span>{s["id"]} {esc(s["name"])}</span>'
            f'<img src="{s["scene"]}-small.png" data-full="{s["scene"]}.png" width="{TILE[0]}" height="{TILE[1]}" alt="{esc(s["note"])}" draggable="false">{ring}</a>')
    out = (ROOT / "design" / "board.html").read_text()
    paths = "".join(f'<a href="#{j["number"]}">{j["number"]} {esc(j["name"])}</a>' for j in board["journeys"])
    for name, value in {"PATHS": paths, "WORLD": "\n".join(parts), "W": str(board["size"][0]), "H": str(board["size"][1]), "COUNT": str(len(board["steps"])), "REV": esc(rev)}.items():
        out = out.replace(f"{{{{{name}}}}}", value)
    return out


def main():
    subprocess.run(["cargo", "build", "-q", "-p", "lointain", "--features", "tooling"], cwd=ROOT, check=True)
    scenes = set(subprocess.run([BIN, "--list-scenes"], capture_output=True, text=True, check=True).stdout.split())
    board = lay_out(tomllib.loads((ROOT / "design" / "journeys.toml").read_text()), scenes)
    shutil.rmtree(SITE, ignore_errors=True)
    SITE.mkdir(parents=True)
    wanted = list(dict.fromkeys(s["scene"] for s in board["steps"]))
    with concurrent.futures.ThreadPoolExecutor(AT_ONCE) as pool:
        trees = dict(zip(wanted, pool.map(draw, wanted)))
    rev = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    (SITE / "index.html").write_text(page(board, trees, rev))
    print(SITE / "index.html")
    if "--open" in sys.argv[1:]:
        subprocess.run(["open", SITE / "index.html"], check=True)


if __name__ == "__main__":
    main()
