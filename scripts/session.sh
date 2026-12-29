#!/usr/bin/env bash
# Runs the bundled app as a separate session: its own profile (tabs, Spaces, history, logins,
# settings) and its own control socket, so several agents can each drive a Lointain at once
# without touching each other's, the dev profile or the installed app's. By default the app runs
# in the background (LOINTAIN_BACKGROUND=1: never the active app, no focus taken) and muted.
#
#   start [OPTS] [NAME] [URL]   start a session and print its name. With NAME its profile is kept
#                               between starts; with no NAME (or "tmp") it is a new temporary one
#                               in /tmp, deleted when it stops.
#                               OPTS: --rebuild (run incremental bundle.sh first),
#                                     --test-sites (route test domains to local test-sites.py),
#                                     --foreground (visible window; needs LOINTAIN_E2E=1; restores
#                                                   the user's frontmost app on stop)
#   cli NAME ARGS...            run the `lointain` CLI against it (status, open, snapshot, click, ...)
#   poke NAME STEP [STEP...]    run one or more live poke steps (or wait-* gates) on the running
#                               session without restarting Chromium, and print the new log lines
#   inspect NAME                one-shot diagnostic dump (state?, focus?, split?, overlays?, windows, check?)
#   shot NAME [PREFIX]          window-server screenshot of browser + page + overlay windows (no focus)
#   log NAME [LINES]            print the last N lines of the session's app.log (default 40)
#   home [NAME]                 print its LOINTAIN_HOME, made if needed, without starting anything
#   list                        this checkout's sessions
#   stop NAME | --all           quit it (--all: every one of this checkout); a temporary one is deleted
#   rm NAME                     stop it and delete its profile
#
# Where: named ones in LOINTAIN_SESSIONS_DIR (default target/sessions, so each checkout has its
# own), temporary ones in LOINTAIN_TMP_SESSIONS_DIR (default /tmp/lointain-<uid>). A session is
# a folder there: home/ (the profile), shots/, app.log, pid.
# Any LOINTAIN_* setting given to `start` reaches the app (LOINTAIN_POKE, LOINTAIN_EXTENSIONS,
# LOINTAIN_DEBUG, ...). Not the same as the CLI's own `--session NAME`, which is Chromium alone,
# with no browser UI.
# Usage: s=$(scripts/session.sh start) && scripts/session.sh poke "$s" 'state?' windows; scripts/session.sh stop "$s"
set -euo pipefail
cd "$(dirname "$0")/.."
here=$(pwd -P)
bin=dist/Lointain.app/Contents/MacOS/lointain
die() { echo "session: $1" >&2; exit "${2:-1}"; }
usage() { die "usage: scripts/session.sh start [--rebuild] [--test-sites] [--foreground] [NAME] [URL] | cli NAME ARGS... | poke NAME STEP... | inspect NAME | shot NAME [PREFIX] | log NAME [N] | home [NAME] | list | stop NAME|--all | rm NAME" 2; }

tmp_root=${LOINTAIN_TMP_SESSIONS_DIR:-/tmp/lointain-$(id -u)}
named_root=${LOINTAIN_SESSIONS_DIR:-target/sessions}
# Private to this user: /tmp is shared, and a profile holds cookies.
mkdir -p "$named_root"
mkdir -p -m 700 "$tmp_root"
[ ! -L "$tmp_root" ] && [ -O "$tmp_root" ] || die "$tmp_root is not a folder of yours"
chmod 700 "$tmp_root"
# Real paths: under a symlink (/tmp is one) Chromium falls back to an in-memory profile.
tmp_root=$(cd "$tmp_root" && pwd -P); named_root=$(cd "$named_root" && pwd -P)

valid() { [[ "$1" =~ ^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$ ]] || die "invalid name '$1': 1-64 letters, digits, '-' or '_'" 2; }
is_tmp() { [[ "$1" == tmp-* ]]; }
folder() { if is_tmp "$1"; then echo "$tmp_root/$1"; else echo "$named_root/$1"; fi; }
existing() { # NAME: its folder; one another checkout made is left alone
  valid "$1"
  local d; d=$(folder "$1")
  [ -d "$d/home" ] || die "no session '$1' (scripts/session.sh list)"
  [ "$(cat "$d/checkout" 2>/dev/null)" = "$here" ] || die "'$1' belongs to another checkout: $(cat "$d/checkout" 2>/dev/null)"
  echo "$d"
}
make() { # [NAME]: makes it if needed, prints its name
  local name=${1:-tmp} d
  if [ "$name" = tmp ]; then
    d=$(mktemp -d "$tmp_root/tmp-XXXXXX"); name=$(basename "$d")
  else
    valid "$name"; d=$(folder "$name")
    if is_tmp "$name" || [ -d "$d" ]; then existing "$name" >/dev/null; echo "$name"; return; fi
    mkdir -m 700 "$d"
  fi
  mkdir "$d/home"; echo "$here" >"$d/checkout"
  echo "$name"
}
# The pid, if it is still this session's app (a pid is reused): it has files open in the profile.
running() { # FOLDER
  local pid; pid=$(cat "$1/pid" 2>/dev/null) || return 1
  kill -0 "$pid" 2>/dev/null || return 1
  lsof -w -nP -a -p "$pid" -Fn 2>/dev/null | grep -F "n$1/" >/dev/null || return 1
  echo "$pid"
}
frontmost_bundle_id() {
  osascript -e 'tell application "System Events" to get bundle identifier of first application process whose frontmost is true' 2>/dev/null || true
}
restore_prev_app() { # FOLDER
  local prev
  prev=$(cat "$1/prev-app" 2>/dev/null || true)
  rm -f "$1/prev-app"
  # Skip only the dev app we launched; restore the installed browser (app.lointain.browser) too.
  if [ -n "$prev" ] && [ "$prev" != "app.lointain.browser.dev" ]; then
    open -b "$prev" >/dev/null 2>&1 || true
  fi
}
stop_test_sites() { # FOLDER
  local spid
  spid=$(cat "$1/test-sites.pid" 2>/dev/null || true)
  if [ -n "$spid" ]; then
    case "$(ps -p "$spid" -o command= 2>/dev/null)" in
      *test-sites.py*) kill "$spid" 2>/dev/null || true ;;
    esac
    rm -f "$1/test-sites.pid" "$1/test-sites.env"
  fi
}
stop() { # NAME
  local d pid i; d=$(existing "$1") || exit 1
  if pid=$(running "$d"); then
    # Quit as a person would, so cookies and the session are saved; then by force.
    LOINTAIN_HOME="$d/home" "$bin" --timeout 5 action app.quit >/dev/null 2>&1 || true
    for i in $(seq 1 100); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
    if kill -0 "$pid" 2>/dev/null; then
      echo "session: $1 did not quit by itself, killed" >&2
      kill "$pid" 2>/dev/null || true
      for i in $(seq 1 20); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
      kill -9 "$pid" 2>/dev/null || true
    fi
  fi
  stop_test_sites "$d"
  restore_prev_app "$d"
  rm -f "$d/pid"
  if is_tmp "$1"; then rm -rf "$d"; fi
}
mine() { # every session of this checkout, by name
  local d
  for d in "$named_root"/* "$tmp_root"/tmp-*; do
    if [ -d "$d/home" ] && [ "$(cat "$d/checkout" 2>/dev/null)" = "$here" ]; then basename "$d"; fi
  done
}
run_poke_steps() { # FOLDER STEP [STEP...]
  local d=$1; shift
  local log="$d/app.log" step before after rc
  local steps=("$@")
  local total=${#steps[@]}
  local idx=0
  for step in "${steps[@]}"; do
    idx=$((idx + 1))
    before=$(stat -f %z "$log" 2>/dev/null || echo 0)
    if [[ "$step" == wait-* ]]; then
      rc=0
      LOINTAIN_HOME="$d/home" "$bin" poke "$step" || rc=$?
      if [ "$rc" -ne 0 ]; then
        if [ "$idx" -lt "$total" ]; then
          local rest=("${steps[@]:$idx}") rest_s
          printf -v rest_s '%s, ' "${rest[@]}"
          echo "session: stopped at step $idx of $total; not run: ${rest_s%, }" >&2
        fi
        return "$rc"
      fi
      continue
    fi
    rc=0
    LOINTAIN_HOME="$d/home" "$bin" poke "$step" >/dev/null || rc=$?
    # Brief settle so stderr lines emitted on the main thread flush into app.log.
    sleep 0.05
    after=$(stat -f %z "$log" 2>/dev/null || echo 0)
    if [ "$after" -gt "$before" ]; then
      tail -c "+$((before + 1))" "$log" | grep -E '^\[poke\]|^\[win|^\[popover\]|^lointain:|^panicked at' || true
    fi
    if [ "$rc" -ne 0 ]; then
      if [ "$idx" -lt "$total" ]; then
        local rest=("${steps[@]:$idx}") rest_s
        printf -v rest_s '%s, ' "${rest[@]}"
        echo "session: stopped at step $idx of $total; not run: ${rest_s%, }" >&2
      fi
      return "$rc"
    fi
  done
}

cmd=${1:-}; shift || true
case "$cmd" in
  -h|--help|help)
    awk 'NR>1 && /^#/{sub(/^# ?/,""); print; next} NR>1{exit}' "$0"
    exit 0 ;;
  start)
    rebuild=0
    use_test_sites=0
    foreground=0
    pos=()
    while [ $# -gt 0 ]; do
      case "$1" in
        --rebuild) rebuild=1; shift ;;
        --test-sites) use_test_sites=1; shift ;;
        --foreground) foreground=1; shift ;;
        --) shift; pos+=("$@"); break ;;
        -*) die "unknown option '$1' for start" 2 ;;
        *) pos+=("$1"); shift ;;
      esac
    done
    [ "${#pos[@]}" -le 2 ] || usage
    if [ "$foreground" = 1 ]; then
      source scripts/e2e-guard.sh
    fi
    if [ "$rebuild" = 1 ]; then
      scripts/bundle.sh >&2
    fi
    [ -x "$bin" ] || die "build first: scripts/bundle.sh" 2
    [ "$(cat dist/build-profile 2>/dev/null)" != release ] || die "a release build has no command line: scripts/bundle.sh first, without --release" 2
    if [ "$rebuild" = 0 ] && [ -n "$(find crates -name '*.rs' -newer "$bin" -print -quit 2>/dev/null)" ]; then
      echo "session: warning: crates/ has changes newer than dist/Lointain.app (pass --rebuild or run scripts/bundle.sh)" >&2
    fi
    # If one positional argument looks like a URL, treat it as URL with an automatic temp session.
    arg_name=""
    arg_url=""
    if [ "${#pos[@]}" -eq 1 ]; then
      if [[ "${pos[0]}" == *://* || "${pos[0]}" == about:* ]]; then
        arg_url="${pos[0]}"
      else
        arg_name="${pos[0]}"
      fi
    elif [ "${#pos[@]}" -eq 2 ]; then
      arg_name="${pos[0]}"
      arg_url="${pos[1]}"
    fi
    name=$(make "$arg_name") || exit $?
    d=$(folder "$name")
    ! pid=$(running "$d") || die "'$name' is already running (pid $pid)"
    mkdir -p "$d/shots"
    if [ "$foreground" = 1 ]; then
      frontmost_bundle_id >"$d/prev-app"
    fi
    extra_test_sites="${LOINTAIN_TEST_SITES:-}"
    if [ "$use_test_sites" = 1 ] && [ -z "$extra_test_sites" ]; then
      stop_test_sites "$d"
      rm -f "$d/pid"
      nohup python3 -I scripts/test-sites.py --watch-pid-file "$d/pid" >"$d/test-sites.env" 2>>"$d/app.log" </dev/null &
      ts_pid=$!
      echo "$ts_pid" >"$d/test-sites.pid"
      for _ in $(seq 1 50); do
        [ -s "$d/test-sites.env" ] && break
        kill -0 "$ts_pid" 2>/dev/null || break
        sleep 0.05
      done
      extra_test_sites=$(head -1 "$d/test-sites.env" 2>/dev/null || true)
      if [ -z "$extra_test_sites" ] || ! kill -0 "$ts_pid" 2>/dev/null; then
        stop_test_sites "$d"
        if [ -s "$d/app.log" ]; then
          echo "session: test-sites.py log:" >&2
          tail -n 15 "$d/app.log" >&2
        fi
        if is_tmp "$name"; then
          rm -rf "$d"
          die "test-sites.py failed to start (temporary session removed)"
        fi
        die "test-sites.py failed to start (see $d/app.log)"
      fi
    fi
    bg_val=1
    if [ "$foreground" = 1 ]; then bg_val=0; fi
    LOINTAIN_HOME="$d/home" LOINTAIN_BACKGROUND="$bg_val" LOINTAIN_MUTE=${LOINTAIN_MUTE:-1} \
      LOINTAIN_MOCK_KEYCHAIN=${LOINTAIN_MOCK_KEYCHAIN:-1} LOINTAIN_SHOTS="${LOINTAIN_SHOTS:-$d/shots}" \
      LOINTAIN_TEST_SITES="$extra_test_sites" LOINTAIN_OPEN="$arg_url" \
      nohup "$bin" >"$d/app.log" 2>&1 </dev/null &
    pid=$!; echo "$pid" >"$d/pid"
    for _ in $(seq 1 300); do
      kill -0 "$pid" 2>/dev/null || die "the app ended while starting, see $d/app.log"
      if LOINTAIN_HOME="$d/home" "$bin" --timeout 2 status >/dev/null 2>&1; then
        echo "session $name: pid $pid, $d" >&2
        echo "$name"
        exit 0
      fi
      sleep 0.1
    done
    die "'$name' runs (pid $pid) but does not answer, see $d/app.log" ;;
  cli)
    [ $# -ge 2 ] || usage
    d=$(existing "$1") || exit 1
    shift
    LOINTAIN_HOME="$d/home" exec "$bin" "$@" ;;
  poke)
    if [ "${1:-}" = "--list" ] || [ "${1:-}" = "-l" ] || [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
      [ -x "$bin" ] || die "build first: scripts/bundle.sh" 2
      exec "$bin" poke --list
    fi
    [ $# -ge 2 ] || die "usage: scripts/session.sh poke NAME STEP [STEP...] (or: scripts/session.sh poke --list)" 2
    d=$(existing "$1") || exit 1
    shift
    run_poke_steps "$d" "$@" ;;
  inspect)
    [ $# -eq 1 ] || die "usage: scripts/session.sh inspect NAME" 2
    d=$(existing "$1") || exit 1
    inspect_rc=0
    run_poke_steps "$d" "status?" || inspect_rc=$?
    run_poke_steps "$d" "state?" "focus?" "split?" "overlays?=now" "windows" "check?" || inspect_rc=$?
    exit "$inspect_rc" ;;
  shot)
    [ $# -ge 1 ] && [ $# -le 2 ] || die "usage: scripts/session.sh shot NAME [PREFIX]" 2
    d=$(existing "$1") || exit 1
    prefix=${2:-shot-$(date +%H%M%S)}
    mkdir -p "$d/shots"
    run_poke_steps "$d" "status?" >&2 || true
    before=$(stat -f %z "$d/app.log" 2>/dev/null || echo 0)
    LOINTAIN_HOME="$d/home" "$bin" poke "shot=$prefix" >/dev/null
    # Wait up to 2s for spawned screencapture processes to finish writing non-empty PNGs.
    files=()
    for _ in $(seq 1 40); do
      sleep 0.05
      after=$(stat -f %z "$d/app.log" 2>/dev/null || echo 0)
      if [ "$after" -gt "$before" ]; then
        paths=$(tail -c "+$((before + 1))" "$d/app.log" | sed -n 's/^\[poke\] shot \(\/.*\.png\)$/\1/p')
        if [ -n "$paths" ]; then
          all_ready=1
          files=()
          while IFS= read -r p; do
            [ -n "$p" ] || continue
            files+=("$p")
            [ -s "$p" ] || all_ready=0
          done <<<"$paths"
          [ "$all_ready" = 1 ] && break
        fi
      fi
    done
    if [ "${#files[@]}" -eq 0 ]; then
      die "no screenshot files captured (check $d/app.log)"
    fi
    # Deduplicate byte-identical captures (in background mode macOS WindowServer often returns the
    # same occluded window-group image for ui, page, and child windows).
    unique_files=()
    seen_hashes=""
    for f in "${files[@]}"; do
      h=$(shasum -a 256 "$f" 2>/dev/null | awk '{print $1}')
      if [ -n "$h" ] && printf '%s\n' "$seen_hashes" | grep -qxF "$h"; then
        rm -f "$f"
        continue
      fi
      seen_hashes="${seen_hashes}${h}"$'\n'
      unique_files+=("$f")
    done
    if [ ! -f "$d/prev-app" ]; then
      echo "session: note: in a background session macOS skips redrawing occluded Rune UI windows, so the sidebar, address bar, and native recovery screens ('This page didn't load') can be stale or blank in these PNGs. Use 'session.sh inspect' for live UI/recovery state, 'lointain --scene <name> --snap' for Rune UI pixels, or '--foreground' (LOINTAIN_E2E=1) for live UI shots." >&2
    fi
    printf '%s\n' "${unique_files[@]}" ;;
  log)
    [ $# -ge 1 ] && [ $# -le 2 ] || die "usage: scripts/session.sh log NAME [LINES]" 2
    d=$(existing "$1") || exit 1
    n=${2:-40}
    [[ "$n" =~ ^[1-9][0-9]*$ ]] || die "log: invalid line count '$n' (want positive integer)" 2
    tail -n "$n" "$d/app.log" ;;
  home)
    [ $# -le 1 ] || die "usage: scripts/session.sh home [NAME]" 2
    name=$(make "${1:-}") || exit $?
    echo "$(folder "$name")/home" ;;
  list)
    for name in $(mine); do
      d=$(folder "$name")
      if pid=$(running "$d"); then echo "$name  running (pid $pid)  $d"; else echo "$name  stopped  $d"; fi
    done ;;
  stop)
    [ $# -eq 1 ] || die "usage: scripts/session.sh stop NAME | --all" 2
    if [ "$1" = --all ]; then for name in $(mine); do stop "$name"; done; else stop "$1"; fi ;;
  rm)
    [ $# -eq 1 ] || die "usage: scripts/session.sh rm NAME" 2
    d=$(existing "$1") || exit 1
    stop "$1"
    rm -rf "$d" ;;
  *) usage ;;
esac
