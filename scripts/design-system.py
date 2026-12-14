#!/usr/bin/env python3
"""Lointain's component design system, made from the code and mirrored into Stitch.

  python3 -I scripts/design-system.py build      render every component in design/components.toml
                                                 headlessly and write target/design/:
                                                 components.md (the Stitch design system's text),
                                                 components.html (the component sheet), png/
  python3 -I scripts/design-system.py push       build, then update Stitch (creates the design
                                                 system and the sheet on first run and records
                                                 their ids in design/stitch.toml)
  python3 -I scripts/design-system.py sync       push only if the build differs from the last push
                                                 (what the post-commit and post-merge hooks run)

Every number in the output comes from the render tree (`lointain --scene S --tree`): the size,
radius, fill, border, shadows and blur of the element that draws the component, and the text
styles drawn inside it. Change a component in code and the design system follows on the next
sync. design/components.toml only says which components there are and where to find them.

The Stitch API key comes from $STITCH_API_KEY, else from the Stitch MCP server in ~/.claude.json.
It is never printed. Needs macOS (`sips` crops the images) and a tooling build of the app.
"""

from __future__ import annotations

import base64
import hashlib
import html
import json
import os
import pathlib
import ssl
import subprocess
import sys
import tomllib
import urllib.error
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
CATALOG = ROOT / "design" / "components.toml"
STITCH_IDS = ROOT / "design" / "stitch.toml"
OUT = ROOT / "target" / "design"
BIN = ROOT / "target" / "debug" / "lointain"
SCALE = 2
PAD = 12  # logical px kept around a component, so its shadow shows
MAX_PX = 1000  # longest side of a component image in the sheet
MCP_URL = "https://stitch.googleapis.com/mcp"
REST_URL = "https://stitch.googleapis.com/v1"
DS_NAME = "Lointain — Components"
SHEET_TITLE = "00.3 Components — generated from code"


def log(msg: str) -> None:
    print(f"design-system: {msg}", file=sys.stderr)


# ---- build ---------------------------------------------------------------------------------


def render(scenes: list[str]) -> dict[str, dict]:
    """Each scene's render tree, with its PNG written to OUT/scenes/<scene>.png."""
    (OUT / "scenes").mkdir(parents=True, exist_ok=True)
    trees = {}
    for scene in scenes:
        tree = OUT / "scenes" / f"{scene}.json"
        png = OUT / "scenes" / f"{scene}.png"
        run = subprocess.run(
            [str(BIN), "--scene", scene, "--tree", str(tree), "--snap", str(png),
             "--settle", "--scale", str(SCALE)],
            capture_output=True, text=True)
        if run.returncode != 0 or not tree.exists():
            sys.exit(f"design-system: scene {scene!r} did not render:\n{run.stderr[-2000:]}")
        trees[scene] = json.loads(tree.read_text())
    return trees


def hexa(c: str | None) -> str | None:
    """'#rrggbbaa' as '#RRGGBB' or '#RRGGBB @ NN%'; None when absent or fully clear."""
    if not c or len(c) != 9 or c.endswith("00"):
        return None
    rgb, a = c[1:7].upper(), int(c[7:9], 16)
    return f"#{rgb}" if a == 255 else f"#{rgb} @ {round(a / 2.55)}%"


def num(x: float) -> str:
    return f"{x:g}" if x == int(x) else f"{x:.2f}".rstrip("0").rstrip(".")


def measure(el: dict, elements: list[dict]) -> dict:
    """What the code draws for one element and the text inside it."""
    x, y, w, h = el["rect"]
    spec = {"size": f"{num(w)} × {num(h)}", "radius": num(el.get("radius", 0))}
    if f := hexa(el.get("fill")):
        spec["fill"] = f
    if b := hexa(el.get("borderColor")):
        spec["border"] = b
    if el.get("backdropBlur"):
        spec["backdrop blur"] = num(el["backdropBlur"])
    if el.get("opacity", 1) != 1:
        spec["opacity"] = num(el["opacity"])
    shadows = [s for s in el.get("shadows", []) if hexa(s.get("color"))]
    if shadows:
        spec["shadow"] = ", ".join(
            f"{'inset ' if s.get('inset') else ''}x {num(s['x'])} y {num(s['y'])} "
            f"blur {num(s['blur'])}{' spread ' + num(s['spread']) if s.get('spread') else ''} "
            f"{hexa(s['color'])}" for s in shadows)
    prefix = el["path"] + "/"
    texts, seen = [], set()
    for t in elements:
        if not t["path"].startswith(prefix) or "textStyle" not in t or not t.get("text", "").strip():
            continue
        st = t["textStyle"]
        style = (f"{st['family']} {num(st['size'])}/{num(st['lineHeight'])} "
                 f"w{num(st['weight'])}{' italic' if st.get('italic') else ''}"
                 f"{' tracking ' + num(st['tracking']) if st.get('tracking') else ''}"
                 f" {hexa(t.get('color')) or 'clear'}")
        if style in seen:
            continue
        seen.add(style)
        sample = t["text"].strip().replace("\n", " ")
        texts.append({"style": style, "sample": sample[:40] + ("…" if len(sample) > 40 else "")})
    spec["text"] = texts
    return spec


def crop(scene: str, el: dict, tree: dict, dest: pathlib.Path) -> float:
    vw, vh = tree["viewport"] if isinstance(tree.get("viewport"), list) else (
        tree["viewport"]["width"], tree["viewport"]["height"])
    x, y, w, h = el["rect"]
    x0, y0 = max(0, x - PAD), max(0, y - PAD)
    x1, y1 = min(vw, x + w + PAD), min(vh, y + h + PAD)
    s = tree.get("scale", SCALE) or SCALE
    src = OUT / "scenes" / f"{scene}.png"
    oy, ox = round(y0 * s), round(x0 * s)
    # sips ignores a crop that reaches the image's right or bottom edge: stop one pixel short.
    ph = min(round((y1 - y0) * s), round(vh * s) - oy - 1)
    pw = min(round((x1 - x0) * s), round(vw * s) - ox - 1)
    subprocess.run(["sips", "--cropOffset", str(oy), str(ox), "-c", str(ph), str(pw),
                    str(src), "--out", str(dest)], check=True, capture_output=True)
    got = subprocess.run(["sips", "-g", "pixelWidth", "-g", "pixelHeight", str(dest)],
                         capture_output=True, text=True).stdout.split()
    if got[-3:][::2] != [str(pw), str(ph)]:
        sys.exit(f"design-system: cropping {scene}/{el.get('key')} gave {got[-3]}×{got[-1]}, "
                 f"not {pw}×{ph}")
    if max(x1 - x0, y1 - y0) * s > MAX_PX:  # sips -Z also enlarges: shrink only
        subprocess.run(["sips", "-Z", str(MAX_PX), str(dest)], check=True, capture_output=True)
    return x1 - x0  # logical width, shown at 1:1 in the sheet


def slug(c: dict) -> str:
    raw = f"{c['group']}-{c['name']}-{c.get('variant', '')}".lower()
    return "".join(ch if ch.isalnum() else "-" for ch in raw).strip("-").replace("--", "-")


def build(cargo: bool = True) -> dict:
    catalog = tomllib.loads(CATALOG.read_text())["component"]
    if cargo:
        log("building the headless app (cargo build -p lointain --features tooling)")
        subprocess.run(["cargo", "build", "-q", "-p", "lointain", "--features", "tooling"],
                       cwd=ROOT, check=True)
    scenes = sorted({c["scene"] for c in catalog})
    trees = render(scenes)
    (OUT / "png").mkdir(parents=True, exist_ok=True)
    for old in (OUT / "png").iterdir():
        old.unlink()
    items, missing = [], []
    for c in catalog:
        tree = trees[c["scene"]]
        els = tree["elements"]
        el = next((e for e in els if e.get("key") == c["key"]), None)
        if el is None:
            missing.append(f"{c['name']}: no element {c['key']!r} in scene {c['scene']!r}")
            continue
        png = OUT / "png" / f"{slug(c)}.png"
        width = crop(c["scene"], el, tree, png)
        if png.stat().st_size > 200_000:  # photos and big panels: JPEG keeps the sheet light
            jpg = png.with_suffix(".jpg")
            subprocess.run(["sips", "-s", "format", "jpeg", "-s", "formatOptions", "82",
                            str(png), "--out", str(jpg)], check=True, capture_output=True)
            png.unlink()
            png = jpg
        items.append({**c, "slug": slug(c), "spec": measure(el, els), "png": png, "width": width})
    if missing:
        sys.exit("design-system: design/components.toml names components the app no longer draws "
                 "(renamed or removed? fix the catalog):\n  " + "\n  ".join(missing))
    md = design_md(items)
    sheet = sheet_html(items)
    (OUT / "components.md").write_text(md)
    (OUT / "components.html").write_text(sheet)
    digest = hashlib.sha256((md + sheet).encode()).hexdigest()
    (OUT / "digest").write_text(digest)
    log(f"{len(items)} components from {len(scenes)} scenes -> {OUT.relative_to(ROOT)}/ "
        f"(sheet {len(sheet) // 1024} KiB)")
    return {"md": md, "html": sheet, "digest": digest}


# ---- output --------------------------------------------------------------------------------


def theme_tables() -> str:
    air = tomllib.loads((ROOT / "defaults" / "themes" / "air.toml").read_text())
    rows = ["| Token | Value |", "| :--- | :--- |"]
    for k, v in air.get("colors", {}).items():
        rows.append(f"| `colors.{k}` | `{v}` |")
    for section in ("radius", "layout", "motion"):
        for k, v in air.get(section, {}).items():
            rows.append(f"| `{section}.{k}` | `{v}` |")
    for section in ("borders", "shadows"):
        for k, v in air.get(section, {}).items():
            rows.append(f"| `{section}.{k}` | `{json.dumps(v)}` |")
    rows.append(f"| `spaces` | {', '.join(f'`{s}`' for s in air.get('spaces', []))} |")
    return "\n".join(rows)


def design_md(items: list[dict]) -> str:
    out = [
        "# Lointain — Components",
        "",
        "Every component of Lointain's browser chrome as the code draws it today. This page is "
        "generated: `scripts/design-system.py` renders each component headlessly (Rune, demo data) "
        "and reads its geometry, colours, shadows and type from the render tree. Do not edit it in "
        "Stitch; change the code (or `design/components.toml` for a new component) and it syncs on "
        "the next commit to main. Sizes are logical points; colours are `#RRGGBB @ alpha`.",
        "",
        "Look and feel, rules and the Space palette live in **Lointain — Air** and "
        "**Lointain — Private Night**; this system is their component inventory.",
        "",
        "## Theme tokens (`defaults/themes/air.toml`)",
        "",
        theme_tables(),
    ]
    group = None
    for it in items:
        if it["group"] != group:
            group = it["group"]
            out += ["", f"## {group}"]
        title = it["name"] + (f" — {it['variant']}" if it.get("variant") else "")
        sp = it["spec"]
        out += ["", f"### {title}", "", f"{it['about']} Source: `{it['source']}` · scene "
                f"`{it['scene']}` · key `{it['key']}`.", ""]
        for k in ("size", "radius", "fill", "border", "shadow", "backdrop blur", "opacity"):
            if k in sp:
                out.append(f"- **{k.capitalize()}:** `{sp[k]}`")
        for t in sp["text"]:
            out.append(f"- **Text:** `{t['style']}` — “{t['sample']}”")
    return "\n".join(out) + "\n"


def sheet_html(items: list[dict]) -> str:
    cards, group = [], None
    for it in items:
        if it["group"] != group:
            if group is not None:
                cards.append("</div></section>")
            group = it["group"]
            cards.append(f'<section><h2>{html.escape(group)}</h2><div class="grid">')
        data = base64.b64encode(it["png"].read_bytes()).decode()
        sp = it["spec"]
        facts = "".join(
            f"<dt>{html.escape(k)}</dt><dd>{html.escape(sp[k])}</dd>"
            for k in ("size", "radius", "fill", "border", "shadow", "backdrop blur") if k in sp)
        facts += "".join(f"<dt>text</dt><dd>{html.escape(t['style'])}</dd>" for t in sp["text"][:4])
        variant = f' <span class="v">{html.escape(it["variant"])}</span>' if it.get("variant") else ""
        wide = ' class="wide"' if it["width"] > 400 else ""
        cards.append(
            f'<article id="{it["slug"]}"{wide}><div class="shot"><img alt="{html.escape(it["name"])}" '
            f'width="{round(it["width"])}" src="data:image/'
            f'{"jpeg" if it["png"].suffix == ".jpg" else "png"};base64,{data}"></div><h3>{html.escape(it["name"])}{variant}</h3>'
            f'<p>{html.escape(it["about"])}</p><dl>{facts}</dl>'
            f'<p class="src">{html.escape(it["source"])} · {html.escape(it["scene"])}/'
            f'{html.escape(it["key"])}</p></article>')
    cards.append("</div></section>")
    return f"""<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>Lointain — Components</title>
<meta name="viewport" content="width=1280">
<style>
body{{margin:0;padding:48px 56px;background:#F7F7F5;color:#171717;font:13px/1.45 Inter,-apple-system,system-ui,sans-serif}}
header h1{{font-size:34px;font-weight:300;letter-spacing:-.6px;margin:0 0 6px}}
header p{{color:#525257;margin:0 0 32px;max-width:760px}}
h2{{font-size:10.5px;font-weight:650;letter-spacing:.63px;text-transform:uppercase;color:#525257;margin:40px 0 14px}}
.grid{{display:grid;grid-auto-flow:dense;grid-template-columns:repeat(auto-fill,minmax(360px,1fr));gap:16px}}
article.wide{{grid-column:span 2}}
article{{background:#fff;border-radius:10px;box-shadow:0 1px 6px #00000012;padding:14px 16px;overflow:hidden}}
.shot{{background:#EEEEEB;border-radius:8px;padding:10px;display:flex;justify-content:center;align-items:center;min-height:80px}}
.shot img{{max-width:100%;max-height:420px;height:auto;object-fit:contain}}
h3{{font-size:14px;font-weight:600;margin:12px 0 2px}} .v{{font-weight:450;color:#525257}}
p{{margin:0 0 8px;color:#525257}} .src{{font-size:11px;color:#8a8a8f;margin:8px 0 0}}
dl{{display:grid;grid-template-columns:max-content 1fr;gap:2px 10px;margin:0;font-size:11.5px}}
dt{{color:#525257}} dd{{margin:0;font-family:ui-monospace,Menlo,monospace;font-size:11px}}
</style></head><body>
<header><h1>Lointain — Components</h1>
<p>Generated from the code by scripts/design-system.py: every image and number is what the app draws headlessly today. Do not edit here; change the code and it syncs on the next commit to main.</p></header>
{''.join(cards)}
</body></html>
"""


# ---- Stitch --------------------------------------------------------------------------------


def api_key() -> str:
    if k := os.environ.get("STITCH_API_KEY"):
        return k
    try:
        cfg = json.loads((pathlib.Path.home() / ".claude.json").read_text())
        return cfg["mcpServers"]["stitch"]["headers"]["X-Goog-Api-Key"]
    except (OSError, KeyError, ValueError):
        sys.exit("design-system: no Stitch API key: set STITCH_API_KEY "
                 "(or configure the stitch MCP server in ~/.claude.json)")


def ssl_ctx() -> ssl.SSLContext:
    for cafile in ("/etc/ssl/cert.pem",):
        if os.path.exists(cafile):
            return ssl.create_default_context(cafile=cafile)
    return ssl.create_default_context()


class Stitch:
    def __init__(self) -> None:
        self.key = api_key()
        self.session: str | None = None
        self.ids = 0
        self._rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                 "clientInfo": {"name": "lointain-design-system", "version": "1"}})
        self._rpc("notifications/initialized", None, notify=True)

    def _post(self, url: str, body: dict, extra: dict | None = None) -> tuple[dict, str]:
        headers = {"Content-Type": "application/json", "X-Goog-Api-Key": self.key,
                   "Accept": "application/json, text/event-stream", **(extra or {})}
        req = urllib.request.Request(url, json.dumps(body).encode(), headers, method="POST")
        try:
            with urllib.request.urlopen(req, timeout=300, context=ssl_ctx()) as r:
                sid = r.headers.get("Mcp-Session-Id")
                if sid:
                    self.session = sid
                return r.headers, r.read().decode()
        except urllib.error.HTTPError as e:
            sys.exit(f"design-system: Stitch said {e.code}: {e.read().decode()[:800]}")

    def _rpc(self, method: str, params: dict | None, notify: bool = False):
        body = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            body["params"] = params
        if not notify:
            self.ids += 1
            body["id"] = self.ids
        extra = {"Mcp-Session-Id": self.session} if self.session else {}
        headers, text = self._post(MCP_URL, body, extra)
        if notify or not text.strip():
            return None
        if "text/event-stream" in headers.get("Content-Type", ""):
            data = [ln[5:].strip() for ln in text.splitlines() if ln.startswith("data:")]
            text = data[-1] if data else "{}"
        msg = json.loads(text)
        if "error" in msg:
            sys.exit(f"design-system: Stitch {method} failed: {json.dumps(msg['error'])[:800]}")
        return msg.get("result")

    def tool(self, name: str, args: dict) -> dict:
        res = self._rpc("tools/call", {"name": name, "arguments": args}) or {}
        text = "".join(c.get("text", "") for c in res.get("content", []) if c.get("type") == "text")
        if res.get("isError"):
            sys.exit(f"design-system: Stitch {name} failed: {text[:800]}")
        if "structuredContent" in res:
            return res["structuredContent"]
        try:
            return json.loads(text) if text else {}
        except ValueError:
            return {"text": text}

    def create_html_screen(self, project: str, title: str, page: str) -> str:
        body = {"parent": f"projects/{project}", "createScreenInstances": False, "requests": [{
            "screen": {"title": title, "screenType": "DOCUMENT", "isCreatedByClient": True,
                       "generatedBy": "UserUploadedHtml",
                       "htmlCode": {"mimeType": "text/html",
                                    "fileContentBase64": base64.b64encode(page.encode()).decode()}}}]}
        _, text = self._post(f"{REST_URL}/projects/{project}/screens:batchCreate", body)
        results = json.loads(text).get("results") or []
        if not results or "screen" not in results[0]:
            sys.exit(f"design-system: Stitch made no screen: {text[:600]}")
        made = results[0]["screen"]
        return made["id"], int(made.get("height", 2880)) // 2  # Stitch renders it at 2x


def read_ids() -> dict:
    return tomllib.loads(STITCH_IDS.read_text()) if STITCH_IDS.exists() else {}


def write_ids(ids: dict) -> None:
    STITCH_IDS.write_text(
        "# Where scripts/design-system.py mirrors the component design system in Stitch.\n"
        "# Written by its first push; keep it in git so every worktree updates the same assets.\n"
        + "".join(f'{k} = "{v}"\n' for k, v in ids.items()))


def theme(md: str) -> dict:
    """The Stitch theme: Air's tokens (defaults/themes/air.toml) and the generated text."""
    air = tomllib.loads((ROOT / "defaults" / "themes" / "air.toml").read_text())
    c = air["colors"]
    return {"displayName": DS_NAME, "theme": {
        "colorMode": "LIGHT", "headlineFont": "INTER", "bodyFont": "INTER", "labelFont": "INTER",
        "roundness": "ROUND_EIGHT", "colorVariant": "FIDELITY", "customColor": air["spaces"][0],
        "overridePrimaryColor": c["ink"], "overrideSecondaryColor": air["spaces"][0],
        "overrideTertiaryColor": c["command"], "overrideNeutralColor": c["frame"],
        "designMd": md}}


def place_sheet(st: Stitch, project: str, screen: str, ds_asset: str, height: int) -> None:
    """Put the design system and the sheet left of Air (x < 0), where no swimlane reaches: the
    sheet is thousands of points tall and would sit under rows 01-06 anywhere else. Keeps every
    other instance as it is (AGENTS.md: never drop one, never group them)."""
    proj = st.tool("get_project", {"name": f"projects/{project}"})
    inst = proj.get("screenInstances", [])
    ids = {i.get("id") for i in inst}
    if f"assets_{ds_asset}" not in ids:
        inst.append({"id": f"assets_{ds_asset}", "sourceAsset": f"assets/{ds_asset}",
                     "type": "DESIGN_SYSTEM_INSTANCE", "x": -1120, "y": 220, "width": 960,
                     "height": 1440})
    if screen not in ids:
        inst.append({"id": screen, "sourceScreen": f"projects/{project}/screens/{screen}",
                     "label": SHEET_TITLE, "x": -2560, "y": 220, "width": 1280, "height": height})
    st.tool("update_project", {"name": f"projects/{project}", "screenInstances": inst,
                               "updateMask": ["screen_instances"]})


def push(out: dict) -> None:
    ids = read_ids()
    project = ids.get("project", "17396770438875356456")
    st = Stitch()
    ids["project"] = project
    ds = ids.get("design_system")
    if not ds:
        made = st.tool("create_design_system", {"projectId": project, "designSystem": theme(out["md"])})
        ds = (made.get("name") or "").rsplit("/", 1)[-1]
        if not ds:
            sys.exit(f"design-system: create_design_system gave no asset: {json.dumps(made)[:400]}")
        ids["design_system"] = ds
        write_ids(ids)  # at once, so a failure later does not make a second one
        log(f"created design system assets/{ds}")
    st.tool("update_design_system", {"name": f"assets/{ds}", "projectId": project,
                                     "designSystem": theme(out["md"])})
    screen, height = ids.get("sheet_screen"), 1440
    if not screen:
        screen, height = st.create_html_screen(project, SHEET_TITLE, out["html"])
        ids["sheet_screen"] = screen
        write_ids(ids)
        log(f"created component sheet screen {screen}")
    else:
        st.tool("update_screen", {
            "name": f"projects/{project}/screens/{screen}", "updateMask": ["html_code"],
            "htmlCodeBase64": base64.b64encode(out["html"].encode()).decode()})
    if ids.get("placed") != "yes":
        place_sheet(st, project, screen, ds, height)
        ids["placed"] = "yes"
        write_ids(ids)
        log("recorded the ids in design/stitch.toml: commit it")
    marker().write_text(out["digest"])
    log(f"Stitch updated: assets/{ds}, screen {screen}")


def marker() -> pathlib.Path:
    """The digest of the last push, shared by every worktree of this clone."""
    common = subprocess.run(["git", "rev-parse", "--git-common-dir"], cwd=ROOT,
                            capture_output=True, text=True, check=True).stdout.strip()
    return (ROOT / common).resolve() / "lointain-design-pushed"


def main() -> None:
    cmd = sys.argv[1] if len(sys.argv) > 1 else "build"
    cargo = "--no-cargo" not in sys.argv
    if cmd == "build":
        build(cargo)
    elif cmd == "push":
        push(build(cargo))
    elif cmd == "sync":
        out = build(cargo)
        m = marker()
        if m.exists() and m.read_text().strip() == out["digest"]:
            log("Stitch is up to date")
            return
        push(out)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
