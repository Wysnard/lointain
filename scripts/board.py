#!/usr/bin/env python3
"""The board: the paths a person takes through Lointain, as a static page to share.

  python3 -I scripts/board.py           draw it into target/board/site (reuses cached scenes)
  python3 -I scripts/board.py --fresh   redraw every scene from scratch
  python3 -I scripts/board.py --open    and open it in the default browser (takes focus)

design/journeys.toml says which steps there are; each one's picture is its headless scene, so the
page always shows what the code draws. design/board.html is the page and design/board-math.js holds
its camera and tier math. Uses `cwebp` (falls back to macOS `sips` JPEG) and one overview sprite sheet
(CoreGraphics on a Mac, ImageMagick's `montage` on Linux) so cold loads don't fetch every full PNG. Takes no focus without --open.
"""

from __future__ import annotations

import concurrent.futures
import hashlib
import html
import json
import math
import os
import pathlib
import shutil
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
BIN = ROOT / "target" / "debug" / "lointain"
OUT = ROOT / "target" / "board"
SITE = OUT / "site"
SPRITE_SRC = ROOT / "scripts" / "board-sprite.swift"
SPRITE_BIN = OUT / "board-sprite"
TILE = (1320, 860)  # WINDOW in crates/app/src/lib.rs: the size every scene is drawn at
GAP = 200  # between two steps, room for a side path to come down
ROW_NAME, STEP_NAME = 190, 130  # above a row's pictures: the row's name, then each step's
ROW_GAP, JOURNEY_GAP = 150, 700
TITLE = 760  # above a journey: its name, large enough to read with the whole board in view
COLUMNS, COLUMN_GAP = 3, 1300  # the journeys, down one column and then the next
MID_WIDTH = 960  # px wide: crisp detail when viewing a journey
MID_QUALITY = 82
FULL_QUALITY = 88
SPRITE_QUALITY = 78
CWEBP_METHOD = 2
SPRITE_COLS = 12
SPRITE_CELL = (320, 208)  # overview sprite cell (exact 1320:860 ratio rounded to even px)
# A path is a line under its row, like one on a metro map: a stop at the start of each picture.
RAIL, STOP = 70, 60  # the line, below the pictures; a stop, in from its picture's left edge
BEND = 160  # how wide a side path turns, out of the row it leaves and into its own
AT_ONCE = int(os.environ.get("BOARD_JOBS", min(os.cpu_count() or 4, 10)))


def fail(msg: str):
    sys.exit(f"board: {msg}")


def lay_out(doc: dict, scenes: set[str]) -> dict:
    """Places every step on the canvas: a row per path, a side path under the step it leaves."""
    steps, names, journeys, left, y, width, height = [], [], [], 0, 0, 0, 0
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
        lines: list[str] = []
        y += TITLE
        for r, row in enumerate(j["row"]):
            code = f"{j['number']}{chr(64 + r) if r else ''}"
            x0, parent = left, None
            if "from" in row:
                parent = placed.get(row["from"]) or fail(f"\"{row['name']}\" leaves from \"{row['from']}\", which is no earlier step")
                x0 = parent["x"]
            title = f"{code} · {row['name']}"
            names.append({"text": title, "x": x0, "y": y})
            top = y + ROW_NAME + STEP_NAME
            for i, step in enumerate(row["step"]):
                if step["scene"] not in scenes:
                    fail(f"\"{step['name']}\" names the scene \"{step['scene']}\", which is not in SCENES")
                s = {**step, "id": f"{code}.{i + 1}", "journey": f"{j['number']} {j['name']}", "row": row["name"], "x": x0 + i * (TILE[0] + GAP), "y": top}
                steps.append(s)
                placed[step["name"]] = s
                width = max(width, s["x"] + TILE[0])
            y = top + TILE[1] + ROW_GAP
            # The main path is drawn last, over the side paths that leave it.
            lines[:0] = rail(x0, top, len(row["step"]), parent)
        y -= ROW_GAP
        right = max(s["x"] for s in steps[first:]) + TILE[0]
        journeys.append({"number": j["number"], "name": j["name"], "x": left, "y": top_of, "w": right - left, "h": y - top_of + 2 * RAIL, "lines": lines})
        height = max(height, y + 2 * RAIL)
        y += JOURNEY_GAP
    return {"steps": steps, "names": names, "journeys": journeys, "size": [width, height]}


def rail(x0: int, top: int, count: int, parent: dict | None) -> list[str]:
    """A row's line: the way down from the step it leaves, the line itself, then its stops."""
    kind, y, first = "side" if parent else "main", top + TILE[1] + RAIL, x0 + STOP
    step = TILE[0] + GAP
    out = []
    if parent:
        # Down the gap left of the step, so it never runs behind a picture or a name. One arrow
        # beside each row it passes: the rows are evenly spaced.
        down, start = x0 - GAP // 2, parent["y"] + TILE[1] + RAIL
        row = ROW_NAME + STEP_NAME + TILE[1] + ROW_GAP
        arrows = "".join(f"V{at}" for at in range(start + row // 2, y - BEND, row))
        out.append(f'<path class="{kind}" d="M{first} {start}Q{down} {start} {down} {start + BEND}V{y - BEND}Q{down} {y} {first} {y}"/>')
        out.append(f'<path class="{kind} way" d="M{down} {start + BEND}{arrows}V{y - BEND}"/>')
    if count > 1:
        arrows = "".join(f"H{first + i * step + step // 2}" for i in range(count - 1))
        out.append(f'<path class="{kind} way" d="M{first} {y}{arrows}H{first + (count - 1) * step}"/>')
    # A dot is a line of no length with round ends. The hole is the same dot again, in the page's colour.
    stops = "".join(f"M{first + i * step} {y}h0" for i in range(count))
    return out + [f'<path class="{kind} stop" d="{stops}"/><path class="{kind} hole" d="{stops}"/>']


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


def encode_image(src_png: pathlib.Path, dst: pathlib.Path, cwebp: str | None, *, width: int | None = None, quality: int = 85):
    tmp = dst.with_name(f".{dst.name}.{os.getpid()}.tmp")
    try:
        if cwebp:
            cmd = [cwebp, "-quiet", "-q", str(quality), "-m", str(CWEBP_METHOD)]
            if width:
                cmd += ["-resize", str(width), "0"]
            cmd += [str(src_png), "-o", str(tmp)]
            subprocess.run(cmd, check=True, capture_output=True)
        else:
            cmd = ["sips", "-s", "format", "jpeg", "-s", "formatOptions", str(quality)]
            if width:
                cmd += ["--resampleWidth", str(width)]
            cmd += [str(src_png), "--out", str(tmp)]
            subprocess.run(cmd, check=True, capture_output=True)
        if not tmp.exists() or tmp.stat().st_size == 0:
            fail(f"encoder produced empty file for {dst.name}")
        os.replace(tmp, dst)
    finally:
        tmp.unlink(missing_ok=True)


def ensure_sprite_tool():
    if SPRITE_BIN.exists() and SPRITE_BIN.stat().st_mtime >= SPRITE_SRC.stat().st_mtime:
        return
    OUT.mkdir(parents=True, exist_ok=True)
    subprocess.run(["swiftc", "-O", str(SPRITE_SRC), "-o", str(SPRITE_BIN)], check=True)


def bin_cache_dir(ext: str) -> pathlib.Path:
    st = BIN.stat()
    params = f"{st.st_size}:{st.st_mtime_ns}:{ext}:{MID_WIDTH}:{MID_QUALITY}:{FULL_QUALITY}:{SPRITE_QUALITY}:{CWEBP_METHOD}:{SPRITE_COLS}:{SPRITE_CELL}"
    key = hashlib.sha256(params.encode()).hexdigest()[:12]
    return OUT / "cache" / key


def valid_cached_file(path: pathlib.Path, min_bytes: int = 256) -> bool:
    return path.exists() and path.stat().st_size >= min_bytes


def draw(scene: str, cache: pathlib.Path, cwebp: str | None, ext: str, fresh: bool) -> dict:
    """One scene: its raw PNG (cached), mid & full compressed variants, and render tree."""
    png = cache / f"{scene}.png"
    tree = cache / f"{scene}.json"
    mid = cache / f"{scene}-mid.{ext}"
    full = cache / f"{scene}.{ext}"
    if fresh or not (valid_cached_file(png) and valid_cached_file(tree, 16)):
        tmp_png = cache / f".{scene}.{os.getpid()}.png"
        tmp_tree = cache / f".{scene}.{os.getpid()}.json"
        try:
            run = subprocess.run(
                [BIN, "--scene", scene, "--snap", tmp_png, "--tree", tmp_tree, "--at", "1.0", "--scale", "2"],
                capture_output=True, text=True,
            )
            if run.returncode or not valid_cached_file(tmp_png):
                fail(f"scene {scene!r} did not draw:\n{run.stderr[-2000:]}")
            os.replace(tmp_png, png)
            os.replace(tmp_tree, tree)
        finally:
            tmp_png.unlink(missing_ok=True)
            tmp_tree.unlink(missing_ok=True)
        mid.unlink(missing_ok=True)
        full.unlink(missing_ok=True)
    if not valid_cached_file(mid):
        encode_image(png, mid, cwebp, width=MID_WIDTH, quality=MID_QUALITY)
    if not valid_cached_file(full):
        encode_image(png, full, cwebp, width=None, quality=FULL_QUALITY)
    return json.loads(tree.read_text())


def build_sprite(wanted: list[str], cache: pathlib.Path, cwebp: str | None, ext: str, fresh: bool) -> tuple[pathlib.Path, int]:
    mac = sys.platform == "darwin"
    if mac:
        ensure_sprite_tool()
    sig = hashlib.sha256(("|".join(wanted) + f":{SPRITE_COLS}:{SPRITE_CELL}:{SPRITE_QUALITY}:{CWEBP_METHOD}:{ext}").encode()).hexdigest()[:12]
    sprite = cache / f"thumbs-{sig}.{ext}"
    rows = math.ceil(len(wanted) / SPRITE_COLS)
    if not fresh and valid_cached_file(sprite):
        return sprite, rows
    raw = cache / f".thumbs-{sig}.{os.getpid()}.png"
    try:
        pngs = [str(cache / f"{scene}.png") for scene in wanted]
        if mac:
            subprocess.run([str(SPRITE_BIN), str(raw), str(SPRITE_COLS), str(SPRITE_CELL[0]), str(SPRITE_CELL[1]), *pngs], check=True)
        else:
            # Shrunk as each is read: all of them at full size is past ImageMagick's memory limit.
            small = [f"{png}[{SPRITE_CELL[0]}x{SPRITE_CELL[1]}!]" for png in pngs]
            subprocess.run(["montage", *small, "-background", "white", "-tile", f"{SPRITE_COLS}x", "-geometry", "+0+0", str(raw)], check=True)
        encode_image(raw, sprite, cwebp, width=None, quality=SPRITE_QUALITY)
    finally:
        raw.unlink(missing_ok=True)
    return sprite, rows


def inline_module(path: pathlib.Path) -> str:
    if not path.exists():
        return ""
    return "\n".join(line.removeprefix("export ") for line in path.read_text().splitlines())


def theme() -> str:
    """The browser's own colours (defaults/themes/theme.css), light or dark as the Mac is."""
    css = (ROOT / "defaults" / "themes" / "theme.css").read_text()
    light, dark = (css.split(f"{of} {{\n")[1].split("}")[0] for of in (":root", ".theme-dark"))
    # The ring lies on pictures that are light in both looks, so its violet is the light one's.
    dark = "".join(line for line in dark.splitlines(True) if not line.strip().startswith("--private:"))
    return f":root {{\n{light}}}\n@media (prefers-color-scheme: dark) {{ :root {{\n{dark}}} }}"


def page(board: dict, trees: dict[str, dict], wanted: list[str], rows: int, asset_prefix: str, ext: str, rev: str) -> str:
    esc = html.escape
    index_of = {scene: i for i, scene in enumerate(wanted)}
    out = (ROOT / "design" / "board.html").read_text()
    lines = []
    for j in board["journeys"]:
        n = j["number"]
        if f".p{n} {{ --c:" not in out:
            fail(f"path {n} has no colour: add .p{n} beside the others in design/board.html")
        # Each path has its own arrow: a marker takes its colour from where it is written, not where it is used.
        arrow = f'<marker id="way{n}" viewBox="0 0 8 9" refX="4" refY="4.5" markerWidth="2.8" markerHeight="3.1" orient="auto"><path class="arrow" d="M0 0L8 4.5L0 9Z"/></marker>'
        lines.append(f'<g class="p{n}" style="--way:url(#way{n})">{arrow}{"".join(j["lines"])}</g>')
    parts = [f'<svg width="{board["size"][0]}" height="{board["size"][1]}" aria-hidden="true">{"".join(lines)}</svg>']
    parts += [f'<h1 id="j{j["number"]}" data-box="{j["x"]},{j["y"]},{j["w"]},{j["h"]}" style="left:{j["x"]}px;top:{j["y"]}px"><b class="p{j["number"]}">{j["number"]}</b> {esc(j["name"])}</h1>' for j in board["journeys"]]
    parts += [f'<h2 style="left:{n["x"]}px;top:{n["y"]}px">{esc(n["text"])}</h2>' for n in board["names"]]
    for s in board["steps"]:
        ring = ""
        if "mark" in s:
            rect = find(trees[s["scene"]], s["mark"]) or fail(f"{s['id']} rings \"{s['mark']}\", which the scene {s['scene']!r} does not draw")
            x, y, w, h = rect if isinstance(rect, list) else (rect[k] for k in ("x", "y", "w", "h"))
            ring = f'<i style="left:{x:.0f}px;top:{y:.0f}px;width:{w:.0f}px;height:{h:.0f}px"></i>'
        idx = index_of[s["scene"]]
        col, row = idx % SPRITE_COLS, idx // SPRITE_COLS
        bx = (col / (SPRITE_COLS - 1) * 100.0) if SPRITE_COLS > 1 else 0.0
        by = (row / (rows - 1) * 100.0) if rows > 1 else 0.0
        mid_url = f"{asset_prefix}/{s['scene']}-mid.{ext}"
        full_url = f"{asset_prefix}/{s['scene']}.{ext}"
        parts.append(
            f'<a class="step" id="s{s["id"]}" href="#{s["id"]}" data-note="{esc(s["note"])}" '
            f'data-journey="{esc(s["journey"])}" data-row="{esc(s["row"])}" '
            f'data-x="{s["x"]}" data-y="{s["y"]}" data-mid="{mid_url}" data-full="{full_url}" '
            f'draggable="false" style="left:{s["x"]}px;top:{s["y"]}px">'
            f'<span>{s["id"]} {esc(s["name"])}</span>'
            f'<div class="shot" style="background-position:{bx:.4f}% {by:.4f}%">'
            f'<img width="{TILE[0]}" height="{TILE[1]}" alt="{esc(s["note"])}" decoding="async" draggable="false"></div>{ring}</a>'
        )
    paths = "".join(f'<a class="p{j["number"]}" href="#{j["number"]}">{j["number"]} {esc(j["name"])}</a>' for j in board["journeys"])
    finder_js = inline_module(ROOT / "design" / "board-finder.js")
    has_finder = bool(finder_js) and os.environ.get("BOARD_FINDER", "1") != "0"
    find_btn = '<button id="find-btn" type="button" aria-label="Jump to step">Jump<kbd>/</kbd></button><span class="nav-sep" aria-hidden="true"></span>' if has_finder else ""
    finder_html = (
        '<div id="finder" hidden role="dialog" aria-modal="true" aria-label="Jump to step">'
        '<div class="finder-card">'
        '<div class="finder-bar">'
        '<input id="finder-input" type="text" role="combobox" aria-autocomplete="list" aria-expanded="false" aria-controls="finder-list" aria-label="Jump to step" placeholder="Jump to step, path or topic…" autocomplete="off" spellcheck="false">'
        '<button id="finder-close" type="button" tabindex="-1" aria-label="Close jump finder">Close</button>'
        '</div>'
        '<div id="finder-list" role="listbox"></div>'
        '<div id="finder-foot" aria-live="polite"></div></div></div>'
    ) if has_finder else ""
    replacements = {
        "THEME": theme(),
        "PATHS": paths,
        "WORLD": "\n".join(parts),
        "W": str(board["size"][0]),
        "H": str(board["size"][1]),
        "COUNT": str(len(board["steps"])),
        "REV": esc(rev),
        "THUMBS": f"{asset_prefix}/thumbs.{ext}",
        "SPRITE_W": str(SPRITE_COLS * 100),
        "SPRITE_H": str(rows * 100),
        "MATH": inline_module(ROOT / "design" / "board-math.js"),
        "FIND_BTN": find_btn,
        "FINDER_HTML": finder_html,
        "FINDER_JS": finder_js if has_finder else "",
    }
    for name, value in replacements.items():
        out = out.replace(f"{{{{{name}}}}}", value)
    return out


def write_headers(site: pathlib.Path):
    (site / "_headers").write_text(
        "/assets/*\n"
        "  Cache-Control: public, max-age=31536000, immutable\n\n"
        "/index.html\n"
        "  Cache-Control: public, max-age=60, stale-while-revalidate=3600\n\n"
        "/\n"
        "  Cache-Control: public, max-age=60, stale-while-revalidate=3600\n"
    )


def main():
    fresh = "--fresh" in sys.argv[1:]
    subprocess.run(["cargo", "build", "-q", "-p", "lointain", "--features", "tooling"], cwd=ROOT, check=True)
    scenes = set(subprocess.run([BIN, "--list-scenes"], capture_output=True, text=True, check=True).stdout.split())
    board = lay_out(tomllib.loads((ROOT / "design" / "journeys.toml").read_text()), scenes)
    wanted = list(dict.fromkeys(s["scene"] for s in board["steps"]))

    cwebp = shutil.which("cwebp")
    ext = "webp" if cwebp else "jpg"
    cache = bin_cache_dir(ext)
    cache.mkdir(parents=True, exist_ok=True)

    with concurrent.futures.ThreadPoolExecutor(AT_ONCE) as pool:
        futs = [pool.submit(draw, scene, cache, cwebp, ext, fresh) for scene in wanted]
        trees = dict(zip(wanted, [f.result() for f in futs]))

    sprite, rows = build_sprite(wanted, cache, cwebp, ext, fresh)

    # Hash EVERY staged image (overview sprite + all mid/full tiles) so immutable /assets/<digest>/
    # never reuses a URL when any image's pixels, quality, or resize width changed.
    hasher = hashlib.sha256()
    staged_pairs = [(sprite, f"thumbs.{ext}")]
    for scene in sorted(wanted):
        staged_pairs.append((cache / f"{scene}-mid.{ext}", f"{scene}-mid.{ext}"))
        staged_pairs.append((cache / f"{scene}.{ext}", f"{scene}.{ext}"))
    for src, rel in staged_pairs:
        hasher.update(rel.encode())
        hasher.update(b"\0")
        hasher.update(src.read_bytes())
    digest = hasher.hexdigest()[:12]
    asset_prefix = f"assets/{digest}"
    asset_dir = SITE / asset_prefix

    shutil.rmtree(SITE, ignore_errors=True)
    asset_dir.mkdir(parents=True)
    def stage(src: pathlib.Path, dst: pathlib.Path):
        try:
            os.link(src, dst)
        except OSError:
            shutil.copyfile(src, dst)
    for src, rel in staged_pairs:
        stage(src, asset_dir / rel)

    rev = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    (SITE / "index.html").write_text(page(board, trees, wanted, rows, asset_prefix, ext, rev))
    # Ship explicit 404 pages so Cloudflare Pages returns HTTP 404 (not 200 index.html) for missing assets.
    not_found = "<!DOCTYPE html><meta charset=\"utf-8\"><title>Not found</title><p>Not found. <a href=\"/\">Reload the board</a>.</p>\n"
    (SITE / "404.html").write_text(not_found)
    (SITE / "assets" / "404.html").write_text(not_found)
    write_headers(SITE)
    print(SITE / "index.html")
    if "--open" in sys.argv[1:]:
        subprocess.run(["open", SITE / "index.html"], check=True)


if __name__ == "__main__":
    main()
