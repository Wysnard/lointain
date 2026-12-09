#!/usr/bin/env python3
"""Plants one bug per call site that reaches Chromium or changes what a page shows, so the
replay suite has to catch it: `verify/edits/seam-sweep.json`, run by `100x verify mutate
seam-sweep --edits verify/edits/seam-sweep.json`.

Each edit turns one call `recv.method(args)` into `drop((args))`: the code still compiles and the
call does nothing. Call sites: every `engine.send/host/open_popover`, the State methods that
make, pick, close or load tabs and run commands, and the module functions the views call.
`verify/sweep-allow.txt` lists the sites left unchecked on purpose, one `file: text` per line
with the reason after ` # `; a listed site gets no edit. Regenerate after changing the app:
`python3 -I verify/sweep.py`.
"""
import json, re, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "crates/app/src"
SKIP_FILES = {"poke.rs", "main.rs"}  # the live test hook and process start: outside the seam
CALL = re.compile(
    r"\b(?:(?:self|s)\.(?:engine\.(?:send|host|open_popover)|ensure_engine_tab|open_tab|select|close|run|shortcut|"
    r"navigate_active|switch_space|open_bar|close_bar|choose|apply_scheme|reopen|cycle_tab)"
    r"|crate::(?:find|downloads|extensions|themes)::\w+|dismiss|toggle_popup)\("
)

def allowed():
    out = {}
    p = ROOT / "verify/sweep-allow.txt"
    if p.exists():
        for line in p.read_text().splitlines():
            if line.strip() and not line.startswith("#"):
                site, _, why = line.partition(" # ")
                f, _, text = site.partition(": ")
                out[(f.strip(), text.strip())] = why.strip()
    return out

def close_paren(s, i):
    depth = 0
    for j in range(i, len(s)):
        if s[j] == "(":
            depth += 1
        elif s[j] == ")":
            depth -= 1
            if depth == 0:
                return j
    return None

def main():
    allow = allowed()
    edits, skipped, used = [], [], set()
    for path in sorted(SRC.glob("*.rs")):
        if path.name in SKIP_FILES:
            continue
        rel = str(path.relative_to(ROOT))
        text = path.read_text()
        lines = text.split("\n")
        # Unit tests at the end of a file are not app code.
        end = next((i for i, l in enumerate(lines) if l.strip() == "#[cfg(test)]"), len(lines))
        for n, line in enumerate(lines[:end]):
            if re.match(r"\s*(pub )?fn ", line) or line.strip().startswith("//"):
                continue
            for m in CALL.finditer(line):
                open_at = m.end() - 1
                end = close_paren(line, open_at)
                if end is None:
                    skipped.append(f"{rel}:{n + 1}: call spans lines: {line.strip()}")
                    continue
                call = line[m.start():end + 1]
                key = (rel, call)
                if key in allow:
                    used.add(key)
                    continue
                new = line[:m.start()] + "drop((" + line[open_at + 1:end] + "))" + line[end + 1:]
                # The find text must occur once in the file: widen it with the lines around.
                lo, hi = n, n
                while text.count("\n".join(lines[lo:hi + 1])) > 1 and (lo > 0 or hi < len(lines) - 1):
                    lo, hi = max(lo - 1, 0), min(hi + 1, len(lines) - 1)
                find = "\n".join(lines[lo:hi + 1])
                repl = "\n".join(lines[lo:n] + [new] + lines[n + 1:hi + 1])
                edits.append({"file": rel, "find": find, "replace": repl, "why": f"{rel}:{n + 1} {call} does nothing"})
    for key in set(allow) - used:
        print(f"allow list names a site that no longer exists: {key[0]}: {key[1]}", file=sys.stderr)
    out = ROOT / "verify/edits/seam-sweep.json"
    out.write_text(json.dumps(edits, indent=1, ensure_ascii=False) + "\n")
    print(f"{len(edits)} edits to {out.relative_to(ROOT)}, {len(used)} sites allowed, {len(skipped)} skipped:")
    for s in skipped:
        print("  " + s)

main()
