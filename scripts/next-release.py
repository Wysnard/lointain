#!/usr/bin/env python3
"""What the next release would be, read from the commits since the last one.

    python3 -I scripts/next-release.py [--rev origin/main]    the version, then the notes
    python3 -I scripts/next-release.py --write                also writes them: Cargo.toml, Cargo.lock,
                                                              CHANGELOG.md, .release-please-manifest.json

scripts/release.sh shows it to the person; the `cut-release` job of release.yml writes it. A
breaking change makes it a major version, else a feat a minor one, else a patch. Also:
- a subject that is not a conventional commit, as before #151, counts when it touches what ships:
  "Fix ..." as a fix, anything else as a change (minor);
- when nothing a person would notice changed, the release is a patch that says so.
Exit status 3: no commit since the last release.
"""
import argparse
import json
import re
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

REPO = "https://github.com/Wysnard/lointain"
MANIFEST = ".release-please-manifest.json"
SHIPPED = ("crates/core/", "crates/ui/", "crates/engine/", "crates/app/src/", "defaults/")
SECTIONS = {"feat": "Features", "change": "Changes", "fix": "Bug Fixes",
            "perf": "Performance Improvements", "revert": "Reverts"}
QUIET = {"refactor", "docs", "test", "build", "ci", "chore", "style"}
SUBJECT = re.compile(r"^(\w+)(?:\(([^()\s]+)\))?(!)?: +(.+)$")


def git(*args):
    return subprocess.run(("git",) + args, check=True, stdout=subprocess.PIPE,
                          encoding="utf-8").stdout


def commits(since, rev):
    """(sha, subject, body, files) for each commit, newest first, without the release's own."""
    out = git("log", "--no-merges", "--name-only", "--format=%x1e%H%x1f%s%x1f%b%x1f", f"{since}..{rev}")
    for record in out.split("\x1e")[1:]:
        sha, subject, body, files = record.split("\x1f")
        if not re.match(r"chore\((release|main)\): ", subject):
            yield sha, subject, body, files.split()


def entry(sha, scope, text):
    text = re.sub(r"\(#(\d+)\)$", rf"([#\1]({REPO}/issues/\1))", text)
    return f"* {f'**{scope}:** ' if scope else ''}{text} ([{sha[:7]}]({REPO}/commit/{sha}))"


def plan(rev):
    last = json.loads(git("show", f"{rev}:{MANIFEST}"))["."]
    found = {kind: [] for kind in SECTIONS}
    breaking, any_commit = [], False
    for sha, subject, body, files in commits(f"v{last}", rev):
        any_commit = True
        parts = SUBJECT.match(subject)
        if parts and parts[1] in SECTIONS.keys() | QUIET:
            kind, scope, bang, text = parts.groups()
            note = re.search(r"^BREAKING[ -]CHANGE: +(.+)$", body, re.M)
            if bang or note:
                breaking.append(entry(sha, scope, note[1] if note else text))
        elif any(f.startswith(SHIPPED) for f in files):
            kind, scope, text = "fix" if subject.startswith("Fix ") else "change", None, subject
        else:
            continue
        if kind in SECTIONS:
            found[kind].append(entry(sha, scope, text))
    if not any_commit:
        return last, None, None

    major, minor, patch = map(int, last.split("."))
    if breaking:
        version = f"{major + 1}.0.0"
    elif found["feat"] or found["change"]:
        version = f"{major}.{minor + 1}.0"
    else:
        version = f"{major}.{minor}.{patch + 1}"

    sections = [("⚠ BREAKING CHANGES", breaking)] + [(SECTIONS[k], found[k]) for k in SECTIONS]
    body = "\n\n\n".join(f"### {title}\n\n" + "\n".join(lines) for title, lines in sections if lines)
    today = datetime.now(timezone.utc).date().isoformat()
    notes = (f"## [{version}]({REPO}/compare/v{last}...v{version}) ({today})\n\n\n"
             + (body or "Nothing you would notice: only work under the hood.") + "\n")
    return last, version, notes


def replace(path, pattern, new):
    """Exactly what was meant, or an error: a release must not go out half bumped."""
    old = Path(path).read_text(encoding="utf-8")
    text, count = re.subn(pattern, lambda m: m[1] + new, old, flags=re.M)
    if not count:
        sys.exit(f"next-release.py: nothing to change in {path}")
    Path(path).write_text(text, encoding="utf-8")


def write(last, version, notes):
    was = re.escape(last)
    replace(MANIFEST, rf'("\.": "){was}(?=")', version)
    replace("Cargo.toml", rf'(^\[workspace\.package\]\n(?:[^\[].*\n|\n)*?version = "){was}(?=")', version)
    # The workspace's own crates are the ones with no `source`. Left behind, every build with
    # --locked fails, the pull requests' `test` check first (both workspace and crates/trial).
    replace("Cargo.lock", rf'(^\[\[package\]\]\nname = "[^"]+"\nversion = "){was}(?="\n(?!source))', version)
    replace("crates/trial/Cargo.lock", rf'(^\[\[package\]\]\nname = "lointain-[^"]+"\nversion = "){was}(?="\n(?!source))', version)
    replace("CHANGELOG.md", r"(\A# Changelog\n\n)", notes + "\n")


if __name__ == "__main__":
    args = argparse.ArgumentParser()
    args.add_argument("--rev", default="HEAD")
    args.add_argument("--write", action="store_true")
    args = args.parse_args()
    last, version, notes = plan(args.rev)
    if not version:
        print(f"No commit since v{last}.", file=sys.stderr)
        sys.exit(3)
    if args.write:
        write(last, version, notes)
    print(f"{version}\n{notes}", end="")
