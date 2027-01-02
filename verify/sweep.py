#!/usr/bin/env python3
"""Plants one bug per call site that reaches Chromium or changes what a page shows, so the
replay suite has to catch it: `verify/edits/seam-sweep.json`, run by `100x verify mutate
seam-sweep --edits verify/edits/seam-sweep.json`.

Each edit turns one call `recv.method(args)` into `{ let _ = &(args); }`: the code still compiles
and the call does nothing. Call sites, read from the code so a new one joins by itself: every
`engine.send/host/open_popover`, every `&mut self` method of `State` (state/) called on `self`
or `s`, and every function of the modules the views call (find, downloads, extensions, appearance,
overlay). It plants whole calls only: a wrong argument, a turned condition or an event handled
wrongly is not planted here (the replay tests themselves cover those cases).
A site left unchecked on purpose carries `// sweep: allow, <reason>` at the end of its line, or
on a comment line of its own directly above it, so the reason sits beside the code and moves with it: `grep -rn "sweep: allow" crates/app/src`
lists them all. Such a site gets no edit. Regenerate after changing the app:
`python3 -I verify/sweep.py`.

A call whose value is used (`root.child(f(..))`, `if f(..).is_some()`) does not compile as
a no-op. Cargo exits 101 for a compile error as for a failing test, so `100x verify mutate`
would count it as caught. Each edit is therefore compiled once (`cargo check --tests`, about a
second each, in place, the file and its time put back) and one that does not compile is left
out. A site left out or skipped (a call over several lines) without a `sweep: allow` mark makes
the script exit 1: mark it with its reason, or write the call so it can be planted.
`--no-check` skips the compile step.

The compile step writes each edit into the real source file for a moment. SIGINT and SIGTERM
are held while a file is written or put back and raise once it is whole again, so stopping the
script mid-run puts the file back (a SIGKILL cannot be caught: check `git status` after one).
"""
import functools, json, os, re, signal, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "crates/app/src"
SKIP_FILES = {"poke.rs", "main.rs"}  # the live test hook and process start: outside the seam
MODULES = [
    "find",
    "downloads",
    "downloads_drawer",
    "extensions",
    "appearance",
    "overlay",
    "tab_menu",
    "page_menu",
    "switcher",
    "nav_history",
    "zoom",
    "site_info",
    "link_preview",
    "hover_preview",
    "split",
    "private",
    "ext_bridge",
    "ext_mirror",
    "history_sweep",
    "agent_pill",
    "agent_rows",
    "agent_task",
    "report",
    "bookmark_import",
]
# Not the seam: notices on screen, and the Mac opening a file (Finder, an editor).
NOT_SEAM = {"notify", "warn", "warn_all", "open_keys", ("downloads", "reveal"), ("downloads", "open")}


def allow_reason(lines, n):
    """The reason of a `// sweep: allow, <reason>` mark at the end of line `n`, or on its own
    comment line directly above it; None when the site is not marked."""
    mark = "// sweep: allow,"
    if mark in lines[n]:
        return lines[n].split(mark)[1].strip()
    if n > 0 and lines[n - 1].strip().startswith(mark):
        return lines[n - 1].split(mark)[1].strip()
    return None


def names(path, pattern):
    return sorted(set(re.findall(pattern, path.read_text(), re.MULTILINE)))


@functools.lru_cache(maxsize=None)
def call_pattern(module=None):
    """`self.m(`/`s.m(` for State's `&mut self` methods, the engine calls, and the modules'
    functions, called as `crate::module::f(`, or bare inside their own `module`."""
    # Only actions: a function that returns a value (a query, a view) is not planted.
    # Supports `pub`, `pub(crate)`, `pub(super)`, and multi-line parameter lists.
    vis = r"(?:pub(?:\([^)]*\))?\s+)?"
    methods = sorted({
        m
        for f in sorted((SRC / "state").glob("*.rs"))
        for m in names(f, rf"^\s*{vis}fn\s+(\w+)\s*\(\s*&mut\s+self\b[^)]*\)\s*\{{")
        if m not in NOT_SEAM
    })
    funcs = {
        m: [
            f
            for f in names(SRC / f"{m}.rs", rf"^\s*{vis}fn\s+(\w+)\s*\([^)]*&mut\s+State\b[^)]*\)\s*\{{")
            if (m, f) not in NOT_SEAM
        ]
        for m in MODULES
        if (SRC / f"{m}.rs").is_file()
    }
    alt = "|".join(re.escape(m) for m in methods)
    mods = "|".join(f"crate::{m}::(?:{'|'.join(map(re.escape, fs))})" for m, fs in funcs.items() if fs)
    own = "|".join(re.escape(f) for f in funcs.get(module, [])) if module else ""
    bare = f"|(?<![\\w:.])(?:{own})" if own else ""
    return re.compile(rf"(?:(?<![\w:.])(?:(?:self|s)\.(?:engine\.(?:send|host|open_popover)|{alt})|{mods}){bare})\(")


def _scan_tokens(s, start=0):
    """Yields `(index, ch)` for structural characters outside Rust string/char literals and comments."""
    i, n = start, len(s)
    while i < n:
        ch = s[i]
        # Line comment
        if ch == "/" and i + 1 < n and s[i + 1] == "/":
            break
        # Raw string literal: r"...", r#"..."#, br#"..."#
        if ch == "r" or (ch == "b" and i + 1 < n and s[i + 1] == "r"):
            j = i + (2 if ch == "b" else 1)
            hashes = 0
            while j < n and s[j] == "#":
                hashes += 1
                j += 1
            if j < n and s[j] == '"':
                j += 1
                end_seq = '"' + ("#" * hashes)
                k = s.find(end_seq, j)
                i = (k + len(end_seq)) if k != -1 else n
                continue
        # Normal/byte string literal
        if ch == '"' or (ch == "b" and i + 1 < n and s[i + 1] == '"'):
            i += 2 if ch == "b" else 1
            while i < n:
                if s[i] == "\\":
                    i += 2
                elif s[i] == '"':
                    i += 1
                    break
                else:
                    i += 1
            continue
        # Char literal (distinguished from lifetime `'a` by closing quote within 1..=6 chars)
        if ch == "'":
            if i + 2 < n and s[i + 1] == "\\" and i + 3 < n:
                end_q = s.find("'", i + 3)
                if end_q != -1 and end_q - i <= 8:
                    i = end_q + 1
                    continue
            elif i + 2 < n and s[i + 2] == "'":
                i += 3
                continue
        yield i, ch
        i += 1


def split_args(s):
    """The call's arguments, split at top-level commas outside string/char literals."""
    out, depth, start = [], 0, 0
    for i, ch in _scan_tokens(s):
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
        elif ch == "," and depth == 0:
            part = s[start:i].strip()
            if part:
                out.append(part)
            start = i + 1
    tail = s[start:].strip()
    if tail:
        out.append(tail)
    return out


def close_paren(s, i):
    """Matching `)` for `(` at index `i`, ignoring parens inside string/char literals."""
    depth = 0
    for j, ch in _scan_tokens(s, i):
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
            if depth == 0:
                return j
    return None

def main():
    edits, skipped, allowed, fallbacks = [], [], [], []
    for path in sorted(SRC.rglob("*.rs")):
        if path.name in SKIP_FILES:
            continue
        rel = str(path.relative_to(ROOT))
        text = path.read_text()
        lines = text.split("\n")
        # Unit tests at the end of a file are not app code.
        end = next((i for i, l in enumerate(lines) if l.strip() == "#[cfg(test)]"), len(lines))
        for n, line in enumerate(lines[:end]):
            if re.match(r"\s*(pub(\([\w:]+\))? )?fn ", line) or line.strip().startswith("//"):
                continue
            matches = list(call_pattern(path.stem if path.stem in MODULES else None).finditer(line))
            reason = allow_reason(lines, n)
            if reason is not None:
                # Only honor `// sweep: allow` when it actually guards a call site on this line.
                if matches:
                    allowed.append(f"{rel}:{n + 1}: {reason}")
                continue
            for m in matches:
                open_at = m.end() - 1
                end = close_paren(line, open_at)
                if end is None:
                    skipped.append(f"{rel}:{n + 1}: call spans lines: {line.strip()}")
                    continue
                call = line[m.start():end + 1]
                args = split_args(line[open_at + 1:end])
                noop = f"{{ let _ = ({', '.join(f'&({a})' for a in args)},); }}" if args else "{}"
                # The fallback, for arguments whose type only the call fixes (`None`, `vec![]`):
                # the call stays, type-checked as it is, and never runs.
                never = f"if false {{ {call}; }}"
                # The find text must occur once in the file: widen it with the lines around.
                lo, hi = n, n
                while text.count("\n".join(lines[lo:hi + 1])) > 1 and (lo > 0 or hi < len(lines) - 1):
                    lo, hi = max(lo - 1, 0), min(hi + 1, len(lines) - 1)
                find = "\n".join(lines[lo:hi + 1])
                why = f"{rel}:{n + 1} {call} does nothing"
                for body in (noop, never):
                    repl = "\n".join(lines[lo:n] + [line[:m.start()] + body + line[end + 1:]] + lines[n + 1:hi + 1])
                    (edits if body is noop else fallbacks).append({"file": rel, "find": find, "replace": repl, "why": why})
    broken = [] if NO_CHECK else compile_check(edits)
    if broken:
        # Try the never-run form of each edit that did not compile; keep the ones that do.
        print(f"{len(broken)} edits do not compile as a borrow; trying them as `if false`", file=sys.stderr)
        retry = [f for f in fallbacks if f["why"] in {b["why"] for b in broken}]
        still = compile_check(retry, verify_base=False)
        fixed = {f["why"]: f for f in retry if f["why"] not in {b["why"] for b in still}}
        edits = [fixed.get(e["why"], e) for e in edits]
        broken = still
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
    if skipped or broken:
        sys.exit("sites above are not planted and not marked: add `// sweep: allow, <reason>` to each, or rewrite it")

def compile_check(edits, verify_base=True):
    """The edits that do not compile, each tried in place and put back."""
    check = ["cargo", "check", "-q", "-p", "lointain", "--tests"]
    if verify_base and subprocess.run(check, cwd=ROOT, capture_output=True).returncode != 0:
        sys.exit("cargo check fails on the code as it is: fix that first, or pass --no-check")
    broken = []
    held = {signal.SIGINT, signal.SIGTERM}
    for i, e in enumerate(edits):
        path = ROOT / e["file"]
        original = path.read_text()
        st = path.stat()
        planted = False
        try:
            # Held while the file is written, so a stop never leaves half an edit behind.
            signal.pthread_sigmask(signal.SIG_BLOCK, held)
            try:
                path.write_text(original.replace(e["find"], e["replace"], 1))
                planted = True
            finally:
                signal.pthread_sigmask(signal.SIG_UNBLOCK, held)
            if subprocess.run(check, cwd=ROOT, capture_output=True).returncode != 0:
                broken.append(e)
        finally:
            signal.pthread_sigmask(signal.SIG_BLOCK, held)
            try:
                if planted:
                    path.write_text(original)
                    # Put the time back too: a newer source makes check-traces.sh call the bundle stale.
                    os.utime(path, ns=(st.st_atime_ns, st.st_mtime_ns))
            finally:
                signal.pthread_sigmask(signal.SIG_UNBLOCK, held)
        print(f"\rcompiling edits {i + 1}/{len(edits)}", end="", file=sys.stderr, flush=True)
    print(file=sys.stderr)
    return broken


# ---- `--events`: what the app does with Chromium's events (verify/edits/seam-events-sweep.json)
# Two kinds of edit, each compiled once like the calls: every arm of `State::on_engine` emptied
# (the event ignored), and every plain `if` in the event handling turned round (on_engine, the
# download and find handlers). A site left as it is on purpose carries `// sweep: allow, <reason>`
# on its line or on a comment line directly above it.
EVENT_SCOPES = [("crates/app/src/state/events.rs", "pub fn on_engine("), ("crates/app/src/downloads.rs", "pub fn on_event("),
                ("crates/app/src/downloads.rs", "pub fn dismiss("), ("crates/app/src/find.rs", "pub fn poll("),
                ("crates/app/src/find.rs", "pub fn on_found("), ("crates/app/src/find.rs", "pub fn field_key(")]


def fn_lines(lines, start):
    """The lines of the function starting at `start`, to its closing brace at the same indent."""
    indent = len(lines[start]) - len(lines[start].lstrip())
    for j in range(start + 1, len(lines)):
        if lines[j].startswith(" " * indent + "}") and len(lines[j]) - len(lines[j].lstrip()) == indent:
            return range(start, j + 1)
    return range(start, start + 1)


def unique_edit(text, lines, lo, hi, new_lines, rel, why):
    while text.count("\n".join(lines[lo:hi + 1])) > 1 and (lo > 0 or hi < len(lines) - 1):
        lo, hi = max(lo - 1, 0), min(hi + 1, len(lines) - 1)
    return {"file": rel, "find": "\n".join(lines[lo:hi + 1]), "replace": "\n".join(new_lines(lo, hi)), "why": why}


def events():
    edits, allowed, skipped = [], [], []
    for rel, head in EVENT_SCOPES:
        text = (ROOT / rel).read_text()
        lines = text.split("\n")
        start = next(i for i, l in enumerate(lines) if head in l)
        for n in fn_lines(lines, start):
            line = lines[n]
            if line.strip().startswith("//"):
                continue
            reason = allow_reason(lines, n)
            if reason is not None:
                allowed.append(f"{rel}:{n + 1}: {reason}")
                continue
            arm = re.match(r"(\s*)(E::\w+(?:\s*\{[^}]*\}|\([^)]*\))?)\s*=>\s*(.*)$", line)
            if arm and rel.endswith("state/events.rs"):
                pad, pat, rest = arm.groups()
                if rest == "{":
                    body = fn_lines(lines, n)
                    end = body[-1]
                    edits.append(unique_edit(text, lines, n, end, lambda lo, hi, n=n, end=end, pad=pad, pat=pat: lines[lo:n] + [f"{pad}{pat} => {{}}"] + lines[end + 1:hi + 1], rel, f"{rel}:{n + 1} {pat.strip()} ignored"))
                else:
                    edits.append(unique_edit(text, lines, n, n, lambda lo, hi, n=n, pad=pad, pat=pat: lines[lo:n] + [f"{pad}{pat} => {{}}"] + lines[n + 1:hi + 1], rel, f"{rel}:{n + 1} {pat.strip()} ignored"))
                continue
            cond = re.match(r"(\s*(?:\} else )?if )(?!let )(.+?)( \{)\s*$", line)
            if cond and " let " not in cond.group(2):
                new = f"{cond.group(1)}!({cond.group(2)}){cond.group(3)}"
                edits.append(unique_edit(text, lines, n, n, lambda lo, hi, n=n, new=new: lines[lo:n] + [new] + lines[n + 1:hi + 1], rel, f"{rel}:{n + 1} if {cond.group(2).strip()} turned round"))
            elif not cond and re.match(r"\s*(?:\} else )?if (?!let )", line):
                # A condition over several lines: read it to its `{`. A let chain is not planted
                # (as on one line); any other is a guard the sweep cannot turn round.
                j = n
                while j < len(lines) - 1 and not lines[j].rstrip().endswith("{"):
                    j += 1
                whole = " ".join(l.strip() for l in lines[n:j + 1])
                if not re.search(r"(?:^|\s|&&\s*)let ", whole[whole.index("if ") + 3:]):
                    skipped.append(f"{rel}:{n + 1}: condition spans lines: {line.strip()}")
    # What this cannot plant (a routing arm, a `let … else` guard) is written into the list by
    # hand, marked `"hand": true`: it stays, and is compiled with the rest.
    out = ROOT / "verify/edits/seam-events-sweep.json"
    edits += [e for e in json.loads(out.read_text()) if e.get("hand")] if out.exists() else []
    broken = [] if NO_CHECK else compile_check(edits)
    edits = [e for e in edits if e["why"] not in {b["why"] for b in broken}]
    out.write_text(json.dumps(edits, indent=1, ensure_ascii=False) + "\n")
    print(f"{len(edits)} edits to {out.relative_to(ROOT)}; {len(allowed)} sites allowed:")
    for a in allowed:
        print("  " + a)
    print(f"{len(skipped)} skipped (a condition over several lines):")
    for s in skipped:
        print("  " + s)
    print(f"{len(broken)} left out (does not compile):")
    for b in broken:
        print("  " + b["why"])
    if skipped or broken:
        sys.exit("sites above are not planted and not marked: add `// sweep: allow, <reason>` to each, or rewrite it")


USAGE = """usage: python3 -I verify/sweep.py [--events] [--no-check]

Writes verify/edits/seam-sweep.json (or, with --events, verify/edits/seam-events-sweep.json)
from the code. Unless --no-check is given, it compiles each edit once by writing it into the
real source file and putting the file back.

  --events     build the event-handling list instead of the call-site list
  --no-check   skip the compile step (no source file is touched)
  -h, --help   print this and exit"""


def stop(signum, _frame):
    # SIGTERM raises like SIGINT does, so the `finally` in compile_check puts the file back.
    raise SystemExit(128 + signum)


if __name__ == "__main__":
    args = sys.argv[1:]
    if "-h" in args or "--help" in args:
        print(USAGE)
        sys.exit(0)
    unknown = [a for a in args if a not in ("--events", "--no-check")]
    if unknown:
        print(f"sweep.py: unknown argument {unknown[0]!r}\n\n{USAGE}", file=sys.stderr)
        sys.exit(2)
    NO_CHECK = "--no-check" in args
    signal.signal(signal.SIGTERM, stop)
    if "--events" in args:
        events()
    else:
        main()
