#!/usr/bin/env bash
# Size of crates/**/*.rs at a revision (default: the working tree): files, lines, comment
# lines, doc lines, assertions, non-comment code characters (whitespace left out) and the
# files over 1,500 lines. Usage: scripts/code-size.sh [REV]
set -euo pipefail
cd "$(dirname "$0")/.."
python3 -I - "${1:-}" <<'PY'
import pathlib, re, subprocess, sys

rev = sys.argv[1]
if rev:
    out = subprocess.check_output(["git", "ls-tree", "-r", "--name-only", rev, "crates"], text=True)
    names = [n for n in out.splitlines() if n.endswith(".rs")]
    texts = [subprocess.check_output(["git", "show", f"{rev}:{n}"], text=True) for n in names]
else:
    paths = sorted(p for p in pathlib.Path("crates").rglob("*.rs") if "target" not in p.parts)
    names, texts = [str(p) for p in paths], [p.read_text() for p in paths]

lines = [l for t in texts for l in t.splitlines()]
strip = [l.strip() for l in lines]
doc = sum(s.startswith(("///", "//!")) for s in strip)
com = sum(s.startswith("//") for s in strip)
code_chars = sum(len(re.sub(r"\s+", "", l)) for l, s in zip(lines, strip) if not s.startswith("//"))
asserts = sum(len(re.findall(r"\b(?:debug_)?assert\w*!\(", t)) for t in texts)
big = sorted(((len(t.splitlines()), n) for n, t in zip(names, texts) if len(t.splitlines()) > 1500), reverse=True)
print(f"rev={rev or 'worktree'} files={len(names)} lines={len(lines)} comment_lines={com} doc_lines={doc} "
      f"assertions={asserts} code_chars={code_chars} files_over_1500={len(big)}")
for n_lines, name in big:
    print(f"  {n_lines:6} {name}")
PY
