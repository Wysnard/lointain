#!/usr/bin/env bash
# Builds Lointain's web page into a static, deployable folder (default target/site/):
#   app.js + app_bg.wasm (+ snippets/, Inter faces)  from Rune's scripts/web-build.sh, at the rev this
#                                                    workspace pins (the same checkout cargo builds)
#   index.html + horizon/                            static browser tour
#   demo.html                                        Rune's HTML export and interactive demo
#   robots.txt, sitemap.xml
# Env: SITE_URL (canonical, default https://lointain.app/), OUT (default target/site).
# Flags: --opt runs wasm-opt -Oz (needs binaryen), --full builds Rune with its default features
# (spellcheck, audio, video), --skip-wasm rebuilds only the HTML.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
out=${OUT:-target/site}
url=${SITE_URL:-https://lointain.app/}
case "$url" in
    http://*|https://*) ;;
    *) echo "SITE_URL must be an http(s) URL: $url" >&2; exit 2 ;;
esac
[[ $url == *[\?\#\&\<\>\"\']* ]] && { echo "SITE_URL must be a plain origin or path, with no query, fragment or markup: $url" >&2; exit 2; }
[[ $url == */ ]] || url="$url/"
opt=() wasm=true
for a in "$@"; do
    case "$a" in
        --opt) opt+=(--opt) ;;
        --skip-wasm) wasm=false ;;
        --full) opt+=(--features full) ;;
        *) echo "usage: site/build.sh [--opt] [--full] [--skip-wasm]" >&2; exit 2 ;;
    esac
done

# Rune's checkout as cargo resolved it for lointain-site: the workspace's pinned rev, never a newer `dev`.
pinned=$(sed -n 's/^rune = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
for rev in $(grep -o 'rev = "[0-9a-f]*"' site/Cargo.toml | cut -d'"' -f2); do
    [[ $rev == "$pinned" ]] || { echo "site/Cargo.toml pins Rune $rev; the workspace pins $pinned" >&2; exit 1; }
done
rune=$(cargo metadata --format-version 1 --filter-platform wasm32-unknown-unknown 2>/dev/null | python3 -c '
import json, sys
m = json.load(sys.stdin)
pkgs = {p["id"]: p for p in m["packages"]}
site = next(i for i, p in pkgs.items() if p["name"] == "lointain-site")
node = next(n for n in m["resolve"]["nodes"] if n["id"] == site)
rune = next(pkgs[d["pkg"]] for d in node["deps"] if pkgs[d["pkg"]]["name"] == "rune")
print(rune["manifest_path"].rsplit("/crates/rune/", 1)[0])')
[[ $rune == *"/${pinned:0:7}" ]] || { echo "Rune checkout $rune is not the pinned rev ${pinned:0:7}" >&2; exit 1; }
echo "Rune: $rune"

mkdir -p "$out"
if $wasm; then
    # Smaller than web-build's defaults (s, thin): 3.2 MB gzip against 3.7 MB, and no slower to build.
    # Rune's generated TypeScript declarations are not part of the site.
    export CARGO_PROFILE_RELEASE_OPT_LEVEL=${CARGO_PROFILE_RELEASE_OPT_LEVEL:-z} CARGO_PROFILE_RELEASE_LTO=${CARGO_PROFILE_RELEASE_LTO:-fat}
    # --no-html: the page is ours (the export below), not web-build's loader.
    "$rune/scripts/web-build.sh" lointain-site --out "$out" --no-html ${opt[@]+"${opt[@]}"}
    rm -f "$out"/app.d.ts "$out"/app_bg.wasm.d.ts
else
    # Drop any stale wasm bundle so an older canvas never paints over a fresh static HTML export,
    # and copy Rune's web Inter faces beside index.html.
    rm -rf "$out/app.js" "$out/app_bg.wasm" "$out/snippets"
    for face in Inter-Regular.ttf Inter-Medium.ttf Inter-SemiBold.ttf; do
        cp "$rune/crates/rune/assets/web/$face" "$out/$face"
    done
fi

# The template's tokens: the theme's colours, as the browser draws with them, and those a <meta> needs
# written out.
theme=defaults/themes/theme.css
get() {
    local v
    v=$(sed -n "s/^  --$1: \(#[0-9a-f]*\);/\1/p" "$theme" | head -1)
    [[ -n $v ]] || { echo "site/build.sh: missing colour '$1' in $theme" >&2; exit 1; }
    printf '%s' "$v"
}
title=$(sed -n 's/^pub const TITLE: &str = "\(.*\)";/\1/p' site/src/lib.rs)
description=$(sed -n 's/^pub const DESCRIPTION: &str = "\(.*\)";/\1/p' site/src/lib.rs)
template=$(mktemp "${TMPDIR:-/tmp}/lointain-site.XXXXXX")
trap 'rm -f "$template"' EXIT
BG=$(get background)
HAS_WASM=$([[ -f "$out/app.js" ]] && echo 1 || echo 0) TITLE=$title DESCRIPTION=$description URL=$url BG=$BG THEME=$theme python3 -c '
import os, sys, html
s = open(sys.argv[1]).read()
for k in ["TITLE", "DESCRIPTION", "URL", "BG"]:
    s = s.replace(f"__{k}__", html.escape(os.environ[k], quote=True))
s = s.replace("__THEME__", open(os.environ["THEME"]).read())
loader = """<script type="module">
      // The page is already here as static HTML. Rune loads only where WebGPU exists, after the
      // static page has painted, draws the same page and hides the static copy on its first frame.
      // A browser can take the GPU away from the live page later (WebKit does once its tabs hold too many
      // surfaces). The static copy is gone by then and Rune would leave one line of error, so load the
      // page again: live once more, or static if that fails too within a minute (as crates/docs/index.html).
      const FAILED = "lointain-demo-gpu-failed";
      let failed = null;
      try { failed = sessionStorage.getItem(FAILED); } catch {}
      addEventListener("runegpufallback", event => {
        if (document.querySelector("div[data-rune-static]")) return;
        try { sessionStorage.setItem(FAILED, Date.now() - Number(failed) < 60_000 ? "static" : Date.now()); } catch { return; }
        event.preventDefault();
        location.reload();
      });
      const start = () => import("./app.js").then(rune => rune.default()).catch(error => console.error(error));
      function afterFirstPaint(then) {
        const type = PerformanceObserver.supportedEntryTypes?.includes("largest-contentful-paint") ? "largest-contentful-paint" : "paint";
        let done = false;
        const go = () => { if (done) return; done = true; observer.disconnect(); setTimeout(then, 0); };
        const observer = new PerformanceObserver(go);
        observer.observe({ type, buffered: true });
        setTimeout(go, 3000);
      }
      // Static only this once: the next load tries the live page again.
      if (failed === "static") sessionStorage.removeItem(FAILED);
      else afterFirstPaint(async () => {
        const adapter = await navigator.gpu?.requestAdapter().catch(() => null);
        if (adapter && !(adapter.info?.isFallbackAdapter ?? adapter.isFallbackAdapter)) start();
      });
    </script>""" if os.environ["HAS_WASM"] == "1" else ""
s = s.replace("__WASM_LOADER__", loader)
open(sys.argv[2], "w").write(s)' site/index.html "$template"

# The static first frame: the app laid out at each width, written into the template.
cargo run -q -p lointain-site -- --html "$out/demo.html" --html-widths 280,320,360,760,1040,1200,1440 --html-template "$template"

# Keep the interactive Rune page available without booting WebGPU on the tour.
mkdir -p "$out/horizon"
cp site/horizon/* "$out/horizon/"
cat "$theme" site/horizon/style.css > "$out/horizon/style.css"
python3 - "$template" "$out/index.html" "$(get horizon)" <<'PY'
from pathlib import Path
import sys
head, marker, _ = Path(sys.argv[1]).read_text().partition("<!-- rune:css -->")
if not marker:
    sys.exit("Missing Rune CSS marker in site/index.html")
demo = Path(sys.argv[2]).with_name("demo.html")
page = demo.read_text().replace("<title>", "<title>Command bar demo · ", 1)
for prefix in ('rel="canonical" href="', 'property="og:url" content="'):
    start = page.index(prefix) + len(prefix)
    end = page.index('"', start)
    page = page[:end] + "demo.html" + page[end:]
demo.write_text(page)
prefix = 'name="theme-color" content="'
start = head.index(prefix) + len(prefix)
head = head[:start] + sys.argv[3] + head[head.index('"', start):]
Path(sys.argv[2]).write_text(head + Path("site/tour.html").read_text())
PY

# Every in-page link must land on an element of the export.
python3 -c '
import re, sys
s = open(sys.argv[1]).read()
ids = set(re.findall(r"\bid=\"([^\"]+)\"", s))
bad = sorted({h for h in re.findall(r"href=\"#([^\"]+)\"", s) if h not in ids})
if bad: sys.exit("in-page links with no target: " + ", ".join("#" + b for b in bad))' "$out/index.html"

cat > "$out/robots.txt" <<TXT
User-agent: *
Allow: /

Sitemap: ${url}sitemap.xml
TXT
URL=$url python3 -c '
import os, sys, datetime
from xml.sax.saxutils import escape
day = datetime.datetime.now(datetime.timezone.utc).date().isoformat()
open(sys.argv[1], "w").write(f"""<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc>{escape(os.environ["URL"])}</loc><lastmod>{day}</lastmod></url>
</urlset>
""")' "$out/sitemap.xml"

if [[ -f $out/app_bg.wasm ]]; then
    python3 -c 'import gzip,pathlib,sys
for f in sys.argv[1:]:
    p = pathlib.Path(f)
    if p.exists():
        b = p.read_bytes(); print(f"{p.name}: {len(b):,} bytes raw, {len(gzip.compress(b, 9, mtime=0)):,} bytes gzip")' \
        "$out/app_bg.wasm" "$out/app.js" "$out/index.html"
fi
echo "Static folder: $out ($(du -sh "$out" | cut -f1)). Serve it: python3 -m http.server -d $out 8000"
