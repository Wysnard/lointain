#!/usr/bin/env bash
# The component docs (crates/docs): a Rune page whose previews are the components themselves.
# Usage: scripts/docs.sh            opens it as a Mac window, in seconds (takes focus: for a person)
#        scripts/docs.sh --web      builds the web page into target/docs-web/site (minutes the first time)
#        scripts/docs.sh --html     rewrites only its HTML copy, beside a web build made earlier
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
    rev=$(sed -n 's/^rune = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml)
    rune=$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/git/checkouts/rune-*/"${rev:0:7}" | head -1)
    export CARGO_PROFILE_RELEASE_OPT_LEVEL=z CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_PANIC=abort
    "$rune/scripts/web-build.sh" lointain-docs --out "$out" --no-html
    rm -f "$out"/*.d.ts ;;
  --html) [ -f "$out/app.js" ] || { echo "docs: no web build in $out yet: scripts/docs.sh --web" >&2; exit 1; } ;;
  *) sed -n 's/^# //p' "$0" | head -6 >&2; exit 2 ;;
esac
cargo run -q -p lointain-docs -- --html "$out/index.html" --html-widths 320,390,640,1000,1200 --html-template crates/docs/index.html
python3 -I - "$out" <<'PY'
import gzip, pathlib, sys
for f in ("app_bg.wasm", "app.js", "index.html"):
    b = (pathlib.Path(sys.argv[1]) / f).read_bytes()
    print(f"{f}: {len(b):,} bytes, {len(gzip.compress(b, 9)):,} compressed")
PY
