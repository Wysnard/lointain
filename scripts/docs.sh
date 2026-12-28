#!/usr/bin/env bash
# The component docs (crates/docs): a Rune page whose previews are the components themselves.
# Usage: scripts/docs.sh            opens it as a Mac window, in seconds (takes focus: for a person)
#        scripts/docs.sh --web      builds the web page into target/docs-web/site (minutes the first time)
#        scripts/docs.sh --html     rewrites only its HTML pages, beside a web build made earlier
# Look at the web page over http, not as a file: python3 -m http.server -d target/docs-web/site 8000
set -euo pipefail
cd "$(dirname "$0")/.."
out=target/docs-web/site
rune_dir() {
  cargo metadata --format-version 1 --filter-platform wasm32-unknown-unknown | python3 -c '
import json, sys
rune = next(p for p in json.load(sys.stdin)["packages"] if p["name"] == "rune")
print(rune["manifest_path"].rsplit("/crates/rune/", 1)[0])'
}
case "${1:-}" in
  "")
    source scripts/e2e-guard.sh
    exec cargo run -q -p lointain-docs ;;
  --web)
    rune=$(rune_dir)
    export CARGO_PROFILE_RELEASE_OPT_LEVEL=z CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_PANIC=abort
    opt=()
    command -v wasm-opt >/dev/null 2>&1 && opt+=(--opt)
    "$rune/scripts/web-build.sh" lointain-docs --out "$out" --no-html ${opt[@]+"${opt[@]}"}
    rm -f "$out"/*.d.ts
    mkdir -p "$out/first"
    cp "$rune"/crates/rune/assets/web/first/Inter-*.ttf "$out/first/" ;;
  --html)
    [ -f "$out/app.js" ] || { echo "docs: no web build in $out yet: scripts/docs.sh --web" >&2; exit 1; }
    if [ ! -d "$out/first" ]; then
      rune=$(rune_dir)
      mkdir -p "$out/first"
      cp "$rune"/crates/rune/assets/web/first/Inter-*.ttf "$out/first/"
    fi ;;
  *) sed -n 's/^# //p' "$0" | head -6 >&2; exit 2 ;;
esac
cp crates/docs/assets/Gelasio-* "$out/first/"
cargo build -q -p lointain-docs
# Export every component HTML page in parallel inside a single process (the first is also index.html).
target/debug/lointain-docs --html-all "$out" crates/docs/index.html
# Cloudflare Pages cache headers: long immutable cache ONLY for static font files and
# content-hashed spell dictionaries. Unhashed app.js, app_bg.wasm, snippets/*, and *.html use
# Cloudflare's default revalidation so a later deploy never pairs stale cached JS with new WASM.
cat > "$out/_headers" <<'HDR'
/first/*
  Cache-Control: public, max-age=31536000, immutable

/Inter-*.ttf
  Cache-Control: public, max-age=31536000, immutable

/spell.*.wasm
  Cache-Control: public, max-age=31536000, immutable
HDR
python3 -I - "$out" <<'PY'
import gzip, pathlib, sys
for f in sorted(pathlib.Path(sys.argv[1]).glob("*")):
    if f.suffix in (".wasm", ".js", ".html") and not f.name.startswith("spell"):
        b = f.read_bytes()
        print(f"{f.name}: {len(b):,} bytes, {len(gzip.compress(b, 9)):,} compressed")
PY
