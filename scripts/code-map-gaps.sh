#!/usr/bin/env bash
# Lists the source files under crates/*/src that the code map (docs/agents/code-map.md) never names, and exits 1
# when there are any. A file counts as named when its path inside src (`state/bar.rs`), its
# file name (`bar.rs`) or, for a mod.rs, its folder (`state/`) appears in its own crate's part
# of the map, or when its path from the crate (`app/src/cli.rs`) appears anywhere in the map.
# Usage: scripts/code-map-gaps.sh
set -euo pipefail
cd "$(dirname "$0")/.."
python3 -I - <<'PY'
import pathlib, re, sys

doc = pathlib.Path("docs/agents/code-map.md").read_text()
start = doc.index("**Code map**")
end = doc.index("\n**", start + 1)
code_map = doc[start:end]

# Each crate's part of the map: from its "- `crates/<name>`" bullet to the next top-level bullet.
parts, current = {}, None
for line in code_map.splitlines():
    m = re.match(r"- `crates/(\w+)`", line)
    if m:
        current = m.group(1)
    elif line.startswith("- "):
        current = None
    if current:
        parts[current] = parts.get(current, "") + line + "\n"

def mentions(text, token):
    return re.search(r"(?<![\w.-])" + re.escape(token) + r"(?![\w-])", text) is not None

missing = []
for path in sorted(pathlib.Path("crates").glob("*/src/**/*.rs")):
    crate = path.parts[1]
    rel = path.relative_to(pathlib.Path("crates", crate, "src")).as_posix()
    part = parts.get(crate, "")
    if mentions(part, rel) or f"{crate}/src/{rel}" in code_map:
        continue
    if "/" not in rel and mentions(part, path.name):
        continue
    if "/" in rel:
        # A file in a folder: the folder, then (on the same line) its file name, or for a
        # mod.rs the folder alone.
        folder = rel.rsplit("/", 1)[0] + "/"
        lines = [l[l.find(f"`{folder}`"):] for l in part.splitlines() if f"`{folder}`" in l]
        if any(path.name == "mod.rs" or mentions(l, path.name) for l in lines):
            continue
    missing.append(f"{len(path.read_text().splitlines()):6} {path}")
print("\n".join(missing))
print(f"{len(missing)} source files not named in docs/agents/code-map.md")
sys.exit(1 if missing else 0)
PY
