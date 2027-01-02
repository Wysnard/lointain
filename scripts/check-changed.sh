#!/usr/bin/env bash
# Maps changed files to the tests, headless scenes, Chromium traces and live checks that cover
# them, and optionally runs them. Any code or default asset without a confident narrow rule falls
# back to the broad headless suite so checks are never silently skipped.
#
# Usage:
#   scripts/check-changed.sh [OPTIONS] [-- FILE ...]
#     --base REV      compare against REV (default: uncommitted changes; if clean, origin/main...HEAD, else HEAD~1)
#     --staged        inspect only staged changes
#     --plan          print selected checks and commands without running (default)
#     --run, --fast   run selected fast headless tests (cargo test, inbox tests)
#     --scenes        also run scripts/compare-scenes.sh --fail-on-diff on affected scenes
#     --traces        also run scripts/check-traces.sh on affected traces (bundles incrementally first)
#     --live          also run scripts/check-live.sh on affected live runs (bundles incrementally first)
#     --json          print the plan as JSON
set -euo pipefail
cd "$(dirname "$0")/.."

python3 -IB - "$@" <<'PY'
import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path.cwd()

# Parse arguments
base = None
staged = False
run_fast = False
run_scenes = False
run_traces = False
run_live = False
as_json = False
explicit_files = []

args = sys.argv[1:]
i = 0
while i < len(args):
    a = args[i]
    if a == "--":
        explicit_files.extend(args[i + 1:])
        break
    elif a == "--base":
        if i + 1 >= len(args):
            sys.exit("check-changed.sh: --base requires a revision argument")
        i += 1
        base = args[i]
    elif a == "--staged":
        staged = True
    elif a == "--plan":
        pass
    elif a in ("--run", "--fast"):
        run_fast = True
    elif a == "--scenes":
        run_scenes = True
    elif a == "--traces":
        run_traces = True
    elif a == "--live":
        run_live = True
    elif a == "--json":
        as_json = True
    elif a in ("-h", "--help"):
        lines = pathlib.Path("scripts/check-changed.sh").read_text().splitlines()
        for l in lines[1:]:
            if not l.startswith("#"):
                break
            print(l[2:] if l.startswith("# ") else l[1:])
        sys.exit(0)
    elif a.startswith("-"):
        sys.exit(f"check-changed.sh: unknown option {a!r} (pass '--' before file paths)")
    else:
        explicit_files.append(a)
    i += 1

if as_json and (run_fast or run_scenes or run_traces or run_live):
    sys.exit("check-changed.sh: --json prints the plan only and cannot be combined with --fast, --scenes, --traces, or --live")

def git_files():
    if explicit_files:
        cleaned = [f.removeprefix("./") for f in explicit_files]
        missing = [f for f in cleaned if not (ROOT / f).exists()]
        if missing:
            sys.exit(f"check-changed.sh: file(s) not found: {', '.join(missing)}")
        return cleaned
    if staged:
        out = subprocess.check_output(["git", "diff", "--cached", "--name-only"], text=True)
        return [l for l in out.splitlines() if l.strip()]
    if base:
        r = subprocess.run(["git", "diff", "--name-only", f"{base}...HEAD"], capture_output=True, text=True)
        if r.returncode != 0:
            err = r.stderr.strip().splitlines()[0] if r.stderr.strip() else "invalid revision"
            sys.exit(f"check-changed.sh: --base {base!r} failed ({err})")
        wt = subprocess.check_output(["git", "status", "--porcelain"], text=True)
        extra = [l[3:].split(" -> ")[-1] for l in wt.splitlines() if l.strip()]
        return sorted(set([l for l in r.stdout.splitlines() if l.strip()] + extra))
    # Default: uncommitted changes (staged + unstaged + untracked).
    wt = subprocess.check_output(["git", "status", "--porcelain"], text=True)
    files = [l[3:].split(" -> ")[-1] for l in wt.splitlines() if l.strip()]
    if not files:
        # Clean tree on a branch: compare whole branch against origin/main; fall back to HEAD~1.
        r = subprocess.run(["git", "diff", "--name-only", "origin/main...HEAD"], capture_output=True, text=True)
        if r.returncode == 0 and r.stdout.strip():
            files = [l for l in r.stdout.splitlines() if l.strip()]
        else:
            out = subprocess.check_output(["git", "diff", "--name-only", "HEAD~1..HEAD"], text=True)
            files = [l for l in out.splitlines() if l.strip()]
    return sorted(set(files))

files = git_files()
if not files:
    if as_json:
        print(json.dumps({"files": [], "reason": "no changed files"}))
    else:
        print("check-changed: no changed files found.")
    sys.exit(0)

# Discover available test modules and traces dynamically
ui_flow_mods = sorted(p.stem for p in (ROOT / "crates/app/tests/ui_flows").glob("*.rs"))
replay_mods = sorted(p.stem for p in (ROOT / "crates/app/tests/engine_replay").glob("*.rs"))
all_traces = sorted(p.name for p in (ROOT / "crates/app/tests/traces").glob("*.jsonl"))

# High-confidence domain rules: regex on changed path -> affected checks.
# (pattern, core_filters, ui_flows, engine_replay, scene_globs, live_runs, traces, extra_cmds)
RULES = [
    (r"^(crates/app/src/(bar|bar_modifiers|bar_numbers|suggest)\.rs|crates/core/src/(scope|rank|commands)\.rs|crates/ui/src/(bar|result_row)\.rs)$",
     ["scope::", "commands::"],
     ["command_bar", "empty_bar", "bar_modifiers", "bar_numbers", "tab_search"],
     ["core_flows", "ui_entry"],
     ["bar*", "demo"],
     [], ["open-page.jsonl", "navigate.jsonl"], []),

    (r"^(crates/app/src/(extensions|ext_bridge|ext_manager)\.rs|crates/core/src/ext_manage\.rs|defaults/extensions/)",
     ["ext_manage::"],
     ["extensions_manager"],
     ["core_flows"],
     ["*ext*", "settings-ext*"],
     [1, 11, 22, 23], [], ["scripts/check-ext-api.sh"]),

    (r"^(crates/app/src/(history(/|\.rs)|history_store\.rs|history_sweep\.rs|history_expiry\.rs|browser_db\.rs)|crates/core/src/history)",
     ["history::"],
     ["history"],
     ["history_sweep"],
     ["*history*"],
     [13, 14, 15, 16], [], []),

    (r"^crates/app/src/split\.rs$",
     ["model::"],
     ["split_toolbar", "tab_numbers"],
     ["two_pages"],
     ["*split*"],
     [8], [], []),

    (r"^crates/app/src/(downloads|downloads_drawer)\.rs$",
     [],
     ["downloads_drawer", "downloads_panel"],
     ["core_flows"],
     ["*download*"],
     [3], [], []),

    (r"^(crates/app/src/(agent_pill|agent_proc|agent_spawn|agent_rows|agent_task|ai|chatgpt|answer|mcp)\.rs|crates/core/src/(agent_|mcp))",
     ["agent_", "mcp::"],
     ["ask_agent", "agent_rows"],
     ["agent_pages"],
     ["*agent*"],
     [17, 18], [], ["scripts/check-page-tools.sh"]),

    (r"^(crates/app/src/(cli|ipc)\.rs|crates/core/src/cli\.rs)$",
     ["cli::"],
     [],
     ["core_flows"],
     [],
     [], [], ["cargo test -p lointain-core --test cli_parse", "scripts/check-page-tools.sh"]),

    (r"^(crates/app/src/(settings/.*|settings\.rs|appearance\.rs|migrate\.rs|files\.rs)|crates/core/src/(config|keys)\.rs|defaults/(config|keys)\.toml)$",
     ["config::", "keys::"],
     ["settings", "config_reload", "dark"],
     ["prefs_notices_pdfs"],
     ["*setting*", "bar-setting*"],
     [7], [], []),

    (r"^crates/app/src/(jars|moves|confirm|private)\.rs$",
     ["model::"],
     ["space_jars", "archived_spaces", "space_create", "space_rename", "space_context_menu"],
     ["space_jars", "incognito"],
     ["*jar*", "*space*", "*private*", "move-busy*", "forget-jars*"],
     [10, 11], [], []),

    (r"^crates/app/src/(drag|selection_drag|file_drag|held|sleep|shelf|switcher|tab_menu|tab_numbers|tab_selection|sidebar_keys|sidebar_peek|space_swipe|spaces_footer)\.rs$|^crates/app/src/view/",
     ["model::"],
     ["close_and_undo", "folders", "pins", "selection_drag", "sidebar_keys", "sidebar_peek", "sidebar_scroll", "sleeping_tabs", "shelf", "space_swipe", "spaces_bar", "spaces_footer", "switcher", "tab_events", "tab_numbers", "tab_selection", "row_motion"],
     ["held_pages", "sidebar_moves"],
     ["demo", "sidebar*", "space*", "folder*", "pin*", "shelf*"],
     [5, 9, 12], [], []),

    (r"^crates/app/src/(find|zoom|nav_history|link_preview|link_status|hover_preview|page_menu|site_info|audio|copy_hint|overlay|toast|recovery)\.rs$",
     [],
     ["find", "zoom", "nav_history", "link_preview", "link_status", "hover_preview", "page_menu", "site_info", "audio_tabs", "copy_hint", "overlays", "recovery"],
     ["core_flows", "prefs_notices_pdfs"],
     ["*find*", "*zoom*", "*preview*", "*menu*", "*recovery*", "*toast*", "*overlay*"],
     [4, 6, 21], ["find.jsonl", "failed-load.jsonl"], []),

    (r"^(crates/app/src/report\.rs|crates/core/src/report\.rs|inbox/)",
     ["report::"],
     ["report"],
     [],
     ["*report*"],
     [19], [], ["node --test inbox/test/inbox.test.mjs"]),

    (r"^crates/app/src/signals\.rs$",
     [], [], [], [], [20], [], []),

    (r"^crates/app/src/(start\.rs|welcome/.*|welcome\.rs|bookmark_import\.rs)$",
     [],
     ["start_screen", "bookmark_import", "empty_states"],
     [],
     ["start*", "welcome*", "*import*"],
     [], [], []),

    (r"^crates/app/src/poke\.rs$",
     [], [], [], [], [2, 3, 6, 8, 9, 23], [], []),

    (r"^(crates/app/src/scenes\.rs|design/journeys\.toml)$",
     [], ["board"], [], [], [], [], []),

    (r"^crates/app/src/stories\.rs$",
     [], [], [], [], [], [], ["cargo test -p lointain --features tooling --lib stories"]),
]

# Validate RULES against actual modules and traces on disk so stale names fail loudly.
ui_flow_set = set(ui_flow_mods)
replay_set = set(replay_mods)
trace_set = set(all_traces)
for pat, _cf, uf, rf, _sg, _lr, tr, _ex in RULES:
    bad_u = [m for m in uf if m not in ui_flow_set]
    bad_r = [m for m in rf if m not in replay_set]
    bad_t = [t for t in tr if t not in trace_set]
    if bad_u or bad_r or bad_t:
        sys.exit(f"check-changed.sh internal error: stale rule targets for {pat}: ui_flows={bad_u} engine_replay={bad_r} traces={bad_t}")

def app_lib_module_filter(rel_path: str) -> str | None:
    """If a crates/app/src file defines inline unit tests, return its module filter."""
    p = ROOT / rel_path
    if not p.is_file():
        return None
    text = p.read_text(errors="replace")
    if "#[test]" not in text and "#[cfg(test)]" not in text:
        return None
    inner = rel_path.removeprefix("crates/app/src/").removesuffix(".rs")
    if inner == "lib":
        return ""  # all lib tests
    parts = [part for part in inner.split("/") if part != "mod"]
    return "::".join(parts) + "::" if parts else ""

core_filters = set()
ui_lib_filters = set()
app_lib_filters = set()
ui_flows = set()
replays = set()
scene_globs = set()
live_runs = set()
traces = set()
extra_cmds = set()
need_core_all = False
need_ui_lib = False
need_engine_lib = False
need_app_lib_all = False
need_perf_gate = False
need_docs = False
broad_ui = False
broad_replay = False
broad_whole_app = False
whole_app_mods = set()
broad_scenes = False
fallback_reasons = []
uncovered_files = []

for f in files:
    # Direct test edits: run that exact test module
    m = re.match(r"crates/app/tests/ui_flows/(\w+)\.rs$", f)
    if m:
        ui_flows.add(m.group(1))
        continue
    m = re.match(r"crates/app/tests/engine_replay/(\w+)\.rs$", f)
    if m:
        replays.add(m.group(1))
        continue
    m = re.match(r"crates/app/tests/whole_app/(\w+)\.rs$", f)
    if m:
        whole_app_mods.add(m.group(1))
        continue
    if f == "crates/app/tests/whole_app.rs":
        broad_whole_app = True
        continue
    if f.startswith("crates/app/tests/common/"):
        broad_ui = True
        broad_replay = True
        broad_whole_app = True
        fallback_reasons.append(f"{f} (shared test harness -> broad ui_flows + engine_replay + whole_app)")
        continue
    if f == "crates/app/tests/perf_gate.rs":
        need_perf_gate = True
        continue
    if f.startswith("crates/app/tests/traces/") and f.endswith(".jsonl"):
        traces.add(pathlib.Path(f).name)
        broad_replay = True
        continue
    if f.startswith("crates/docs/"):
        need_docs = True
        continue
    if f.startswith("crates/trial/"):
        extra_cmds.add("cargo test --manifest-path crates/trial/Cargo.toml --target-dir target/agent-trial/build")
        continue
    if f == "design/board-math.js":
        extra_cmds.add("node verify/board-math-check.mjs")
        continue
    if f == "design/board-finder.js":
        extra_cmds.add("node verify/board-finder-check.mjs")
        continue
    if f.startswith("site/"):
        extra_cmds.add("node site/check-tour.cjs")
        extra_cmds.add("site/build.sh && python3 -I site/check-static.py target/site/index.html")
        if f.endswith((".css", ".html")):
            ui_lib_filters.add("colour_guard::")
            core_filters.add("every_colour_is_drawn")
        continue
    if f.startswith("inbox/"):
        extra_cmds.add("node --test inbox/test/inbox.test.mjs")
        continue
    if f in ("scripts/copy-profile.sh", "scripts/check-copy-profile.sh"):
        extra_cmds.add("bash scripts/check-copy-profile.sh")
        continue
    if f == "scripts/test-sites.py":
        extra_cmds.add("python3 -I verify/check-test-sites.py")
        extra_cmds.add("scripts/check-session.sh")
        continue
    if f == "scripts/session.sh":
        extra_cmds.add("scripts/check-session.sh")
        continue
    if f.startswith("docs/") or f.endswith(".md"):
        continue
    if f.startswith("scripts/"):
        uncovered_files.append(f)
        continue

    # Manifest / lock / toolchain / cargo config / global theme / core derive / shared app state: full broad check
    if (
        f in ("Cargo.toml", "Cargo.lock", ".cargo/config.toml", "rust-toolchain.toml")
        or f.endswith("/Cargo.toml")
        or f.startswith("crates/app/src/state/")
        or f.startswith("defaults/themes/")
        or f in ("crates/app/src/lib.rs", "crates/app/src/look.rs", "crates/ui/src/look.rs", "crates/core/src/derive.rs", "crates/core/src/theme.rs")
    ):
        broad_ui = True
        broad_replay = True
        broad_scenes = True
        need_perf_gate = True
        if f.startswith("crates/core/") or f.startswith("defaults/themes/") or f in ("Cargo.toml", "Cargo.lock", ".cargo/config.toml", "rust-toolchain.toml") or f.endswith("/Cargo.toml"):
            need_core_all = True
        if f.startswith("crates/ui/") or f.startswith("defaults/themes/") or f in ("Cargo.toml", "Cargo.lock", ".cargo/config.toml", "rust-toolchain.toml") or f.endswith("/Cargo.toml"):
            need_ui_lib = True
            need_docs = True
        if f in ("Cargo.toml", "Cargo.lock", ".cargo/config.toml", "rust-toolchain.toml") or f.endswith("/Cargo.toml"):
            need_engine_lib = True
            broad_whole_app = True
        if f == "crates/app/src/lib.rs":
            need_app_lib_all = True
        continue

    if f.startswith("crates/engine/"):
        need_engine_lib = True
        broad_replay = True
        need_perf_gate = True
        traces.update(all_traces)
        live_runs.update([2, 6, 8, 9, 21])
        continue

    # Record inline unit tests and repo-wide static guard tests for crates/app/src and crates/ui/src.
    if f.startswith("crates/app/src/") or f.startswith("crates/ui/src/"):
        ui_lib_filters.add("colour_guard::")
        app_lib_filters.add("every_source_file_is_named_in_the_code_map")
        app_lib_filters.add("section_banner_tests::")
    if f.startswith("crates/app/src/"):
        need_perf_gate = True
        mf = app_lib_module_filter(f)
        if mf == "":
            need_app_lib_all = True
        elif mf is not None:
            app_lib_filters.add(mf)
        # Match stem by underscore-delimited word against ui_flows / engine_replay module names
        stem = pathlib.Path(f).stem
        stem_words = set(stem.split("_"))
        for mod in ui_flow_mods:
            mod_words = set(mod.split("_"))
            if stem == mod or stem in mod_words or mod in stem_words:
                ui_flows.add(mod)
        for mod in replay_mods:
            mod_words = set(mod.split("_"))
            if stem == mod or stem in mod_words or mod in stem_words:
                replays.add(mod)

    if f in ("crates/app/src/cli.rs", "crates/app/src/ipc.rs", "crates/core/src/cli.rs"):
        whole_app_mods.add("cli_ipc")

    matched = False
    for pat, cf, uf, rf, sg, lr, tr, ex in RULES:
        if re.search(pat, f):
            matched = True
            core_filters.update(cf)
            ui_flows.update(uf)
            replays.update(rf)
            scene_globs.update(sg)
            live_runs.update(lr)
            traces.update(tr)
            extra_cmds.update(ex)

    if f.startswith("crates/ui/"):
        need_ui_lib = True
        need_docs = True
        if not matched:
            # Shared UI components (button, field, menu, popover, etc.) affect many screens.
            broad_ui = True
            broad_scenes = True
            fallback_reasons.append(f"{f} (shared UI component -> broad ui_flows + scenes)")
    elif f.startswith("crates/core/"):
        need_core_all = True
        if not matched:
            # Core model / shared rules affect UI flows, replays and scenes.
            broad_ui = True
            broad_replay = True
            broad_scenes = True
            need_perf_gate = True
            fallback_reasons.append(f"{f} (core crate -> broad ui_flows + engine_replay + scenes)")
    elif f.startswith("crates/app/src/") and not matched:
        broad_ui = True
        broad_replay = True
        broad_scenes = True
        need_app_lib_all = True
        fallback_reasons.append(f"{f} (no narrow rule -> broad suite)")
    elif f.startswith("defaults/") and not matched:
        need_core_all = True
        broad_ui = True
        broad_scenes = True
        fallback_reasons.append(f"{f} (default asset -> broad suite)")
    elif (f.startswith("crates/") or f.endswith(".rs")) and not matched:
        broad_ui = True
        broad_replay = True
        need_perf_gate = True
        if f.startswith("crates/app/tests/"):
            broad_whole_app = True
        fallback_reasons.append(f"{f} (unmatched code file -> broad suite)")
    elif not matched:
        uncovered_files.append(f)

if need_core_all:
    extra_cmds.discard("cargo test -p lointain-core --test cli_parse")

# Build structured test specs: (label, pkg, pkg_dir, build_flags, filter_args, display_cmd)
# App (`lointain`) tests pass `--features tooling` so they share artifacts with headless snapshots,
# `compare-scenes.sh`, and `pre-commit` (Cargo dev/test profiles are aligned in Cargo.toml).
test_specs = []
if need_core_all:
    test_specs.append(("core", "lointain-core", "crates/core", ["--lib", "--test", "cli_parse"], [], ["cargo", "test", "-q", "-p", "lointain-core"]))
elif core_filters:
    flts = sorted(core_filters)
    test_specs.append(("core", "lointain-core", "crates/core", ["--lib"], flts, ["cargo", "test", "-q", "-p", "lointain-core", "--lib", "--"] + flts))
# The planted defects in verify/edits quote code anywhere in crates/: any change may move one's text.
if any(f.startswith(("crates/", "verify/edits/")) for f in files):
    test_specs.append(("records", "lointain-core", "crates/core", ["--test", "verify_records"], [], ["cargo", "test", "-q", "-p", "lointain-core", "--test", "verify_records"]))

if need_ui_lib:
    test_specs.append(("ui", "lointain-ui", "crates/ui", ["--lib"], [], ["cargo", "test", "-q", "-p", "lointain-ui"]))
elif ui_lib_filters:
    flts = sorted(ui_lib_filters)
    test_specs.append(("ui-guards", "lointain-ui", "crates/ui", ["--lib"], flts, ["cargo", "test", "-q", "-p", "lointain-ui", "--lib", "--"] + flts))
if need_engine_lib:
    test_specs.append(("engine", "lointain-engine", "crates/engine", ["--lib"], [], ["cargo", "test", "-q", "-p", "lointain-engine", "--lib"]))
if need_app_lib_all:
    test_specs.append(("app-lib", "lointain", "crates/app", ["--features", "tooling", "--lib"], [], ["cargo", "test", "-q", "-p", "lointain", "--features", "tooling", "--lib"]))
elif app_lib_filters:
    flts = sorted(app_lib_filters)
    test_specs.append(("app-lib", "lointain", "crates/app", ["--features", "tooling", "--lib"], flts, ["cargo", "test", "-q", "-p", "lointain", "--features", "tooling", "--lib", "--"] + flts))
if broad_ui:
    test_specs.append(("ui_flows", "lointain", "crates/app", ["--features", "tooling", "--test", "ui_flows"], [], ["cargo", "test", "-q", "-p", "lointain", "--features", "tooling", "--test", "ui_flows"]))
elif ui_flows:
    flts = [f"{m}::" for m in sorted(ui_flows)]
    test_specs.append(("ui_flows", "lointain", "crates/app", ["--features", "tooling", "--test", "ui_flows"], flts, ["cargo", "test", "-q", "-p", "lointain", "--features", "tooling", "--test", "ui_flows", "--"] + flts))
if broad_replay:
    test_specs.append(("engine_replay", "lointain", "crates/app", ["--features", "tooling", "--test", "engine_replay"], [], ["cargo", "test", "-q", "-p", "lointain", "--features", "tooling", "--test", "engine_replay"]))
elif replays:
    flts = [f"{m}::" for m in sorted(replays)]
    test_specs.append(("engine_replay", "lointain", "crates/app", ["--features", "tooling", "--test", "engine_replay"], flts, ["cargo", "test", "-q", "-p", "lointain", "--features", "tooling", "--test", "engine_replay", "--"] + flts))
if broad_whole_app:
    test_specs.append(("whole_app", "lointain", "crates/app", ["--features", "tooling", "--test", "whole_app"], [], ["cargo", "test", "-q", "-p", "lointain", "--features", "tooling", "--test", "whole_app"]))
elif whole_app_mods:
    flts = [f"{m}::" for m in sorted(whole_app_mods)]
    test_specs.append(("whole_app", "lointain", "crates/app", ["--features", "tooling", "--test", "whole_app"], flts, ["cargo", "test", "-q", "-p", "lointain", "--features", "tooling", "--test", "whole_app", "--"] + flts))
if need_perf_gate:
    test_specs.append(("perf_gate", "lointain", "crates/app", ["--features", "tooling", "--test", "perf_gate"], [], ["cargo", "test", "-q", "-p", "lointain", "--features", "tooling", "--test", "perf_gate"]))
if need_docs:
    test_specs.append(("docs", "lointain-docs", "crates/docs", ["--lib", "--test", "export"], [], ["cargo", "test", "-q", "-p", "lointain-docs"]))

fast_cmds = [spec[5] for spec in test_specs]

scene_note = None
if base:
    scene_base = base
else:
    mb = subprocess.run(["git", "merge-base", "origin/main", "HEAD"], capture_output=True, text=True)
    if mb.returncode == 0 and mb.stdout.strip():
        mb_sha = mb.stdout.strip()[:12]
        scene_base = mb_sha
        ahead = subprocess.run(["git", "rev-list", "--count", f"{mb_sha}..origin/main"], capture_output=True, text=True)
        if ahead.returncode == 0 and ahead.stdout.strip().isdigit() and int(ahead.stdout.strip()) > 0:
            scene_note = f"Note: origin/main is {ahead.stdout.strip()} commit(s) ahead of branch base {mb_sha}; comparing scenes against branch base {mb_sha}."
    else:
        scene_base = "origin/main"
scene_cmd = None
if broad_scenes:
    scene_cmd = ["scripts/compare-scenes.sh", scene_base, "--fail-on-diff"]
elif scene_globs:
    scene_cmd = ["scripts/compare-scenes.sh", scene_base, "--fail-on-diff", "--filter", ",".join(sorted(scene_globs))]

trace_cmd = None
if traces:
    trace_cmd = ["scripts/check-traces.sh"] + [f"crates/app/tests/traces/{t}" for t in sorted(traces)]

live_cmd = None
if live_runs:
    live_cmd = ["scripts/check-live.sh"] + [str(n) for n in sorted(live_runs)]

plan = {
    "files": files,
    "fallbacks": fallback_reasons,
    "fast_tests": [" ".join(c) for c in fast_cmds],
    "extra_checks": sorted(extra_cmds),
    "scenes": " ".join(scene_cmd) if scene_cmd else None,
    "traces": " ".join(trace_cmd) if trace_cmd else None,
    "live": " ".join(live_cmd) if live_cmd else None,
}

if as_json:
    print(json.dumps(plan, indent=2))
    sys.exit(0)

print(f"Changed files ({len(files)}): {', '.join(files[:8])}{' ...' if len(files) > 8 else ''}")
if fallback_reasons:
    print("Broad fallback:")
    for r in fallback_reasons[:5]:
        print(f"  {r}")
print("\nFast headless checks:")
for c in plan["fast_tests"]:
    print(f"  {c}")
for c in plan["extra_checks"]:
    if not c.startswith("scripts/check-"):
        print(f"  {c}")
if not plan["fast_tests"] and not any(not c.startswith("scripts/check-") for c in plan["extra_checks"]):
    print("  (none)")
if plan["scenes"]:
    print(f"\nVisual scene diff:\n  {plan['scenes']}")
    if scene_note:
        print(f"  {scene_note}")
if plan["traces"]:
    print(f"\nChromium traces:\n  {plan['traces']}")
if plan["live"] or any(c.startswith("scripts/check-") for c in plan["extra_checks"]):
    print("\nLive Chromium checks (after scripts/bundle.sh):")
    if plan["live"]:
        print(f"  {plan['live']}")
    for c in plan["extra_checks"]:
        if c.startswith("scripts/check-"):
            print(f"  {c}")

if not (run_fast or run_scenes or run_traces or run_live):
    print("\nPass --fast, --scenes, --traces, or --live to execute.")
    sys.exit(0)

def load_cargo_env():
    import os, tomllib
    env = os.environ.copy()
    cfg = tomllib.loads((ROOT / ".cargo/config.toml").read_text()).get("env", {})
    for k, v in cfg.items():
        if isinstance(v, dict):
            val = v["value"]
            if v.get("relative"):
                val = str(ROOT / val)
        else:
            val = str(v)
        env.setdefault(k, val)
    return env

def build_and_run_parallel(specs):
    """Compiles selected targets per package with --no-run (one call for all lointain targets),
    then runs all compiled test binaries side by side. Returns (rc, failed_names, summary_text)."""
    import time
    from concurrent.futures import ThreadPoolExecutor, as_completed

    t_all = time.monotonic()
    # Group cargo --no-run builds by package so `--lib` on one crate never links another crate's lib.
    by_pkg = {}
    for label, pkg, pkg_dir, bflags, flts, dcmd in specs:
        by_pkg.setdefault(pkg, []).extend(bflags)

    # Deduplicate flags cleanly per package while keeping flag+value pairs intact.
    executables = {}  # (pkg, target_kind, target_name) -> path
    t_build = time.monotonic()
    for pkg, raw_flags in by_pkg.items():
        dedup = []
        seen_single = set()
        seen_pairs = set()
        idx = 0
        while idx < len(raw_flags):
            f = raw_flags[idx]
            if f in ("--test", "--features") and idx + 1 < len(raw_flags):
                pair = (f, raw_flags[idx + 1])
                if pair not in seen_pairs:
                    seen_pairs.add(pair)
                    dedup.extend(pair)
                idx += 2
            else:
                if f not in seen_single:
                    seen_single.add(f)
                    dedup.append(f)
                idx += 1
        cmd = ["cargo", "test", "--no-run", "--message-format=json-render-diagnostics", "-p", pkg] + dedup
        # Let Cargo build progress stream live to stderr while capturing JSON artifacts on stdout.
        r = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=None, text=True)
        if r.returncode != 0:
            return r.returncode, [f"build({pkg})"], f"build({pkg}) failed"
        for line in r.stdout.splitlines():
            if not line.startswith("{"):
                continue
            try:
                msg = json.loads(line)
            except json.JSONDecodeError:
                continue
            if msg.get("reason") == "compiler-artifact" and msg.get("profile", {}).get("test") and msg.get("executable"):
                tgt = msg.get("target", {})
                kinds = tgt.get("kind", [])
                kind = "lib" if any(k in ("lib", "cdylib", "rlib") for k in kinds) else (kinds[0] if kinds else "test")
                executables[(pkg, kind, tgt.get("name", ""))] = msg["executable"]
    build_s = time.monotonic() - t_build

    # Map each spec to concrete (label, cwd, exe, filter_args, display_cmd) runs.
    runs = []
    for label, pkg, pkg_dir, bflags, flts, dcmd in specs:
        matched_exes = []
        has_lib = "--lib" in bflags
        test_names = [bflags[idx + 1] for idx, f in enumerate(bflags) if f == "--test" and idx + 1 < len(bflags)]
        multi_target = (int(has_lib) + len(test_names)) > 1
        if has_lib:
            for (epkg, ekind, ename), path in executables.items():
                if epkg == pkg and ekind == "lib":
                    matched_exes.append((label, path))
        for tname in test_names:
            for (epkg, ekind, ename), path in executables.items():
                if epkg == pkg and ekind == "test" and ename == tname:
                    matched_exes.append((f"{label}:{tname}" if multi_target else label, path))
        for rlabel, exe in matched_exes:
            runs.append((rlabel, ROOT / pkg_dir, exe, flts, dcmd))

    env = load_cargo_env()

    # Separate the wall-clock ranking benchmark from the parallel batch so CPU contention
    # from sibling suites never causes false failures against its 650 us budget.
    isolated_runs = []
    parallel_runs = []
    for rlabel, cwd, exe, flts, dcmd in runs:
        is_core_lib = (rlabel == "core")
        touches_rank_perf = (not flts) or any("commands::" in f or "rank_perf" in f for f in flts)
        if is_core_lib and touches_rank_perf and len(runs) > 1:
            parallel_runs.append((rlabel, cwd, exe, flts + ["--skip", "rank_perf_200_tabs_2000_history"], dcmd, bool(flts)))
            isolated_runs.append(("core:rank_perf", cwd, exe, ["rank_perf_200_tabs_2000_history"], ["cargo", "test", "-q", "-p", "lointain-core", "--lib", "rank_perf_200_tabs_2000_history"], True))
        else:
            parallel_runs.append((rlabel, cwd, exe, flts, dcmd, bool(flts)))

    def run_one(item):
        rlabel, cwd, exe, flts, dcmd, check_nonempty = item
        t0 = time.monotonic()
        r = subprocess.run([exe, "-q"] + flts, cwd=str(cwd), env=env, capture_output=True, text=True)
        code, out, err = r.returncode, r.stdout, r.stderr
        if code == 0 and check_nonempty and re.search(r"test result: ok\. 0 passed; 0 failed; 0 ignored;", out):
            code = 1
            err = (err + "\n" if err else "") + f"check-changed.sh: filter {flts!r} matched 0 tests in {rlabel}"
        return rlabel, code, time.monotonic() - t0, out, err, dcmd

    failed = []
    timings = []
    with ThreadPoolExecutor(max_workers=min(len(parallel_runs) or 1, 6)) as pool:
        futs = [pool.submit(run_one, item) for item in parallel_runs]
        for fut in as_completed(futs):
            rlabel, code, dt, out, err, dcmd = fut.result()
            timings.append(f"{rlabel} {dt:.1f}s")
            print(f"  {'done' if code == 0 else 'FAIL'} {rlabel} ({dt:.1f}s)", flush=True)
            if code != 0:
                failed.append((rlabel, out, err, dcmd))

    for item in isolated_runs:
        rlabel, code, dt, out, err, dcmd = run_one(item)
        timings.append(f"{rlabel} {dt:.1f}s")
        print(f"  {'done' if code == 0 else 'FAIL'} {rlabel} ({dt:.1f}s)", flush=True)
        if code != 0:
            failed.append((rlabel, out, err, dcmd))

    if failed:
        for rlabel, out, err, dcmd in failed:
            print(f"\n=== {rlabel} FAILED ===", file=sys.stderr)
            text = (out + "\n" + err).strip()
            blocks = re.findall(r"---- (\S+) stdout ----\n(.*?)(?=\n---- |\nfailures:\n|\Z)", text, re.S)
            if blocks:
                for name, body in blocks[:5]:
                    print(f"  FAIL {name}", file=sys.stderr)
                    for l in [x for x in body.splitlines() if x.strip()][:10]:
                        print(f"    {l}", file=sys.stderr)
            else:
                for l in text.splitlines()[-20:]:
                    print(f"  {l}", file=sys.stderr)
            print(f"  rerun: {' '.join(dcmd)}", file=sys.stderr)
        return 1, [r[0] for r in failed], f"build {build_s:.1f}s | {', '.join(timings)}"

    total_s = time.monotonic() - t_all
    return 0, [], f"build {build_s:.1f}s | {', '.join(timings)} — total {total_s:.1f}s"

sys.stdout.flush()
rc = 0
if run_fast:
    fast_failed = []
    fast_summary = ""
    if test_specs:
        frc, fnames, fast_summary = build_and_run_parallel(test_specs)
        if frc != 0:
            rc = frc
            fast_failed.extend(fnames)
    fast_extras = [c for c in sorted(extra_cmds) if not c.startswith("scripts/check-")]
    for cmd in fast_extras:
        print(f"\n>>> {cmd}", flush=True)
        r = subprocess.run(cmd, shell=True)
        if r.returncode != 0:
            if rc == 0:
                rc = r.returncode
            fast_failed.append(cmd)

    skipped = []
    if scene_cmd and not run_scenes:
        skipped.append("scenes")
    if trace_cmd and not run_traces:
        skipped.append("traces")
    if live_cmd and not run_live:
        skipped.append(" ".join(live_cmd))
    if not run_live:
        for c in sorted(extra_cmds):
            if c.startswith("scripts/check-"):
                skipped.append(c)

    uncovered_note = ""
    if uncovered_files:
        shown = ", ".join(uncovered_files[:6])
        if len(uncovered_files) > 6:
            shown += f" (+{len(uncovered_files) - 6} more)"
        uncovered_note = f" No check covers: {shown}."

    if fast_failed:
        sys.stdout.flush()
        print(f"\ncheck-changed --fast: FAILED ({', '.join(fast_failed)}).{uncovered_note}", file=sys.stderr)
    elif not test_specs and not fast_extras:
        if skipped:
            print(f"\ncheck-changed --fast: ok (no fast checks). Not run: {', '.join(skipped)}.{uncovered_note}")
        else:
            print(f"\ncheck-changed --fast: no automatic check covers: {', '.join(files)}")
    else:
        detail = fast_summary or f"{len(fast_extras)} extra check(s)"
        not_run = f" Not run: {', '.join(skipped)}." if skipped else ""
        print(f"\ncheck-changed --fast: ok ({detail}).{not_run}{uncovered_note}")

if run_scenes and scene_cmd:
    print(f"\n>>> {' '.join(scene_cmd)}", flush=True)
    r = subprocess.run(scene_cmd)
    if r.returncode != 0:
        rc = r.returncode

if (run_traces and trace_cmd) or (run_live and (live_cmd or any(c.startswith("scripts/check-") for c in extra_cmds))):
    print("\n>>> scripts/bundle.sh", flush=True)
    r = subprocess.run(["scripts/bundle.sh"])
    if r.returncode != 0:
        sys.exit(r.returncode)
    if run_traces and trace_cmd:
        print(f"\n>>> {' '.join(trace_cmd)}", flush=True)
        r = subprocess.run(trace_cmd)
        if r.returncode != 0:
            rc = r.returncode
    if run_live:
        if live_cmd:
            print(f"\n>>> {' '.join(live_cmd)}", flush=True)
            r = subprocess.run(live_cmd)
            if r.returncode != 0:
                rc = r.returncode
        for cmd in sorted(extra_cmds):
            if cmd.startswith("scripts/check-"):
                print(f"\n>>> {cmd}", flush=True)
                r = subprocess.run(cmd, shell=True)
                if r.returncode != 0:
                    rc = r.returncode

sys.exit(rc)
PY
