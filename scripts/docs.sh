#!/usr/bin/env bash
# The component docs (crates/docs): a Rune page whose previews are the components themselves.
# Usage: scripts/docs.sh            opens it as a Mac window, in seconds (takes focus: for a person)
#        scripts/docs.sh --web      builds the web page into target/docs-web/site (minutes the first time)
#        scripts/docs.sh --html     rewrites only its HTML pages, beside a web build made earlier
# Look at the web page over http, not as a file: python3 -m http.server -d target/docs-web/site 8000
set -euo pipefail
cd "$(dirname "$0")/.."
out=target/docs-web/site
case "${1:-}" in
  "")
    source scripts/e2e-guard.sh
    exec cargo run -q -p lointain-docs ;;
  --web)
    # Rune's own build script, from the checkout cargo uses.
    rune=$(cargo metadata --format-version 1 --filter-platform wasm32-unknown-unknown | python3 -c '
import json, sys
rune = next(p for p in json.load(sys.stdin)["packages"] if p["name"] == "rune")
print(rune["manifest_path"].rsplit("/crates/rune/", 1)[0])')
    export CARGO_PROFILE_RELEASE_OPT_LEVEL=z CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_PANIC=abort
    "$rune/scripts/web-build.sh" lointain-docs --out "$out" --no-html
    rm -f "$out"/*.d.ts ;;
  --html) [ -f "$out/app.js" ] || { echo "docs: no web build in $out yet: scripts/docs.sh --web" >&2; exit 1; } ;;
  *) sed -n 's/^# //p' "$0" | head -6 >&2; exit 2 ;;
esac
cargo build -q -p lointain-docs
template=$(mktemp "${TMPDIR:-/tmp}/lointain-docs.XXXXXX")
trap 'rm -f "$template"' EXIT
# A page of its own for each component; the first is the front page too.
sed -n '/^    Page {/,/^    },/{s/^        slug: "\(.*\)",/\1/p;s/^        title: "\(.*\)",/\1/p;}' crates/docs/src/pages.rs | while read -r slug && read -r title; do
  sed "s/__TITLE__/$title/" crates/docs/index.html > "$template"
  target/debug/lointain-docs --scene "$slug" --html "$out/$slug.html" --html-widths 320,390,640,900,1180,1280 --html-template "$template"
  [ -n "${first:-}" ] || cp "$out/$slug.html" "$out/index.html"
  first=$slug
done
python3 -I - "$out" <<'PY'
import gzip, pathlib, sys
for f in sorted(pathlib.Path(sys.argv[1]).glob("*")):
    if f.suffix in (".wasm", ".js", ".html") and not f.name.startswith("spell"):
        b = f.read_bytes()
        print(f"{f.name}: {len(b):,} bytes, {len(gzip.compress(b, 9)):,} compressed")
PY
