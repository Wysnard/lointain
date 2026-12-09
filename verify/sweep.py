#!/usr/bin/env python3
"""Plants one bug per call site that reaches Chromium or changes what a page shows, so the
replay suite has to catch it: `verify/edits/seam-sweep.json`, run by `100x verify mutate
seam-sweep --edits verify/edits/seam-sweep.json`.

Each edit turns one call `recv.method(args)` into `drop((args))`: the code still compiles and the
call does nothing. Call sites: every `engine.send/host/open_popover`, the State methods that
make, pick, close or load tabs and run commands, and the module functions the views call.
A site left unchecked on purpose carries `// sweep: allow, <reason>` at the end of its line, so
the reason sits beside the code and moves with it: `grep -rn "sweep: allow" crates/app/src`
lists them all. Such a site gets no edit. Regenerate after changing the app:
`python3 -I verify/sweep.py`.

A call whose value is used (`root.child(f(..))`, `if f(..).is_some()`) does not compile as
`drop(..)`. Cargo exits 101 for a compile error as for a failing test, so `100x verify mutate`
would count it as caught. Each edit is therefore compiled once (`cargo check --tests`, about a
second each) and one that does not compile is left out and listed. `--no-check` skips that.
"""
import json, re, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "crates/app/src"
SKIP_FILES = {"poke.rs", "main.rs"}  # the live test hook and process start: outside the seam
CALL = re.compile(
    r"\b(?:(?:self|s)\.(?:engine\.(?:send|host|open_popover)|ensure_engine_tab|open_tab|select|close|run|shortcut|"
    r"navigate_active|switch_space|open_bar|close_bar|choose|apply_scheme|reopen|cycle_tab)"
    r"|crate::(?:find|downloads|extensions|themes)::\w+|dismiss|toggle_popup)\("
)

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
    edits, skipped, allowed = [], [], []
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
            if "// sweep: allow," in line:
                allowed.append(f"{rel}:{n + 1}: {line.split('// sweep: allow,')[1].strip()}")
                continue
            for m in CALL.finditer(line):
                open_at = m.end() - 1
                end = close_paren(line, open_at)
                if end is None:
                    skipped.append(f"{rel}:{n + 1}: call spans lines: {line.strip()}")
                    continue
                call = line[m.start():end + 1]
                new = line[:m.start()] + "drop((" + line[open_at + 1:end] + "))" + line[end + 1:]
                # The find text must occur once in the file: widen it with the lines around.
                lo, hi = n, n
                while text.count("\n".join(lines[lo:hi + 1])) > 1 and (lo > 0 or hi < len(lines) - 1):
                    lo, hi = max(lo - 1, 0), min(hi + 1, len(lines) - 1)
                find = "\n".join(lines[lo:hi + 1])
                repl = "\n".join(lines[lo:n] + [new] + lines[n + 1:hi + 1])
                edits.append({"file": rel, "find": find, "replace": repl, "why": f"{rel}:{n + 1} {call} does nothing"})
    broken = [] if "--no-check" in sys.argv else compile_check(edits)
    edits = [e for e in edits if e["why"] not in {b["why"] for b in broken}]
    out = ROOT / "verify/edits/seam-sweep.json"
    out.write_text(json.dumps(edits, indent=1, ensure_ascii=False) + "\n")
    print(f"{len(edits)} edits to {out.relative_to(ROOT)}; {len(allowed)} sites allowed:")
    for a in allowed:
        print("  " + a)
    print(f"{len(skipped)} skipped (a call over several lines):")
    for s in skipped:
        print("  " + s)
    print(f"{len(broken)} left out (does not compile: the call's value is used):")
    for b in broken:
        print("  " + b["why"])

def compile_check(edits):
    """The edits that do not compile, each tried in place and put back."""
    check = ["cargo", "check", "-q", "-p", "lointain", "--tests"]
    if subprocess.run(check, cwd=ROOT, capture_output=True).returncode != 0:
        sys.exit("cargo check fails on the code as it is: fix that first, or pass --no-check")
    broken = []
    for i, e in enumerate(edits):
        path = ROOT / e["file"]
        original = path.read_text()
        try:
            path.write_text(original.replace(e["find"], e["replace"], 1))
            if subprocess.run(check, cwd=ROOT, capture_output=True).returncode != 0:
                broken.append(e)
        finally:
            path.write_text(original)
        print(f"\rcompiling edits {i + 1}/{len(edits)}", end="", file=sys.stderr, flush=True)
    print(file=sys.stderr)
    return broken

main()
