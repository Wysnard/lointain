#!/usr/bin/env bash
# Builds Lointain's web page into a static, deployable folder (default target/site/):
#   app.js + app_bg.wasm (+ snippets/, Inter faces)  from Rune's scripts/web-build.sh, at the rev this
#                                                    workspace pins (the same checkout cargo builds)
#   index.html                                       the app's own --html export in site/index.html
#   robots.txt, sitemap.xml
# Env: SITE_URL (canonical, default https://lointain.app/), OUT (default target/site).
# Flags: --opt runs wasm-opt -Oz (needs binaryen), --full builds Rune with its default features
# (spellcheck, audio, video), --skip-wasm rebuilds only the HTML.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
out=${OUT:-target/site}
url=${SITE_URL:-https://lointain.app/}
[[ $url == */ ]] || url="$url/"
opt=() wasm=true
for a in "$@"; do
    case "$a" in
        --opt) opt=(--opt) ;;
        --skip-wasm) wasm=false ;;
        --full) opt+=(--features full) ;;
        *) echo "usage: site/build.sh [--opt] [--full] [--skip-wasm]" >&2; exit 2 ;;
    esac
done

# Rune's checkout as cargo resolved it: the pinned rev, never a newer `dev`.
rune=$(cargo metadata --format-version 1 --filter-platform wasm32-unknown-unknown 2>/dev/null | python3 -c '
import json, sys
m = json.load(sys.stdin)
p = next(p for p in m["packages"] if p["name"] == "rune" and p.get("source", "").startswith("git+"))
print(p["manifest_path"].rsplit("/crates/rune/", 1)[0])')
pinned=$(sed -n 's/^rune = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
[[ $rune == *"/${pinned:0:7}" ]] || { echo "Rune checkout $rune is not the pinned rev ${pinned:0:7}" >&2; exit 1; }
echo "Rune: $rune"

mkdir -p "$out"
if $wasm; then
    # Smaller than web-build's defaults (s, thin): 3.2 MB gzip against 3.7 MB, and no slower to build.
    export CARGO_PROFILE_RELEASE_OPT_LEVEL=${CARGO_PROFILE_RELEASE_OPT_LEVEL:-z} CARGO_PROFILE_RELEASE_LTO=${CARGO_PROFILE_RELEASE_LTO:-fat}
    # --no-html: the page is ours (the export below), not web-build's loader.
    "$rune/scripts/web-build.sh" lointain-site --out "$out" --no-html ${opt[@]+"${opt[@]}"}
fi

# The template's tokens. Colours from the Dusk theme file, as the app reads it.
theme=defaults/themes/dusk.toml
get() { sed -n "s/^$1 = \"\(#[0-9A-Fa-f]*\)\"/\1/p" "$theme" | head -1; }
title=$(sed -n 's/^pub const TITLE: &str = "\(.*\)";/\1/p' site/src/lib.rs)
description="Lointain is an Arc-style browser for macOS: spaces, a sidebar of tabs and one command bar for everything. Rune draws the interface on the GPU; Chromium draws the page."
template=$(mktemp "${TMPDIR:-/tmp}/lointain-site.XXXXXX")
trap 'rm -f "$template"' EXIT
TITLE=$title DESCRIPTION=$description URL=$url BG=$(get frame) INK=$(get ink) ACCENT=$(get accent) python3 -c '
import os, sys, html
s = open(sys.argv[1]).read()
for k in ["TITLE", "DESCRIPTION", "URL", "BG", "INK", "ACCENT"]:
    s = s.replace(f"__{k}__", html.escape(os.environ[k], quote=True))
open(sys.argv[2], "w").write(s)' site/index.html "$template"

# The static first frame: the app laid out at each width, written into the template.
cargo run -q -p lointain-site -- --html "$out/index.html" --html-widths 360,760,1040 --html-template "$template"

cat > "$out/robots.txt" <<TXT
User-agent: *
Allow: /

Sitemap: ${url}sitemap.xml
TXT
cat > "$out/sitemap.xml" <<XML
<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc>${url}</loc><lastmod>$(date -u +%Y-%m-%d)</lastmod></url>
</urlset>
XML

if [[ -f $out/app_bg.wasm ]]; then
    python3 -c 'import gzip,pathlib,sys
for f in sys.argv[1:]:
    p = pathlib.Path(f)
    if p.exists():
        b = p.read_bytes(); print(f"{p.name}: {len(b):,} bytes raw, {len(gzip.compress(b, 9, mtime=0)):,} bytes gzip")' \
        "$out/app_bg.wasm" "$out/app.js" "$out/index.html"
fi
echo "Static folder: $out ($(du -sh "$out" | cut -f1)). Serve it: python3 -m http.server -d $out 8000"
