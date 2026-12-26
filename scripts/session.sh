#!/usr/bin/env bash
# Runs the bundled app as a separate session: its own profile (tabs, Spaces, history, logins,
# settings) and its own control socket, so several agents can each drive a Lointain at once
# without touching each other's, the dev profile or the installed app's. The app runs in the
# background (LOINTAIN_BACKGROUND=1: never the active app, no focus taken) and muted.
#
#   start [NAME] [URL]   start a session and print its name. With NAME its profile is kept
#                        between starts; with no NAME (or "tmp") it is a new temporary one in
#                        /tmp, deleted when it stops
#   cli NAME ARGS...     run the `lointain` CLI against it (status, open, snapshot, click, ...)
#   home [NAME]          print its LOINTAIN_HOME, made if needed, without starting anything
#                        (for scripts/run.sh, scripts/live.sh or a check of your own)
#   list                 this checkout's sessions
#   stop NAME | --all    quit it (--all: every one of this checkout); a temporary one is deleted
#   rm NAME              stop it and delete its profile
#
# Where: named ones in LOINTAIN_SESSIONS_DIR (default target/sessions, so each checkout has its
# own), temporary ones in LOINTAIN_TMP_SESSIONS_DIR (default /tmp/lointain-<uid>). A session is
# a folder there: home/ (the profile), app.log, pid.
# Any LOINTAIN_* setting given to `start` reaches the app (LOINTAIN_POKE, LOINTAIN_EXTENSIONS,
# LOINTAIN_DEBUG, ...). Not the same as the CLI's own `--session NAME`, which is Chromium alone,
# with no browser UI.
# Needs scripts/bundle.sh first; stop sessions before bundling again (it replaces the running app).
# Usage: s=$(scripts/session.sh start) && scripts/session.sh cli "$s" status; scripts/session.sh stop "$s"
set -euo pipefail
cd "$(dirname "$0")/.."
here=$(pwd -P)
bin=dist/Lointain.app/Contents/MacOS/lointain
die() { echo "session: $1" >&2; exit "${2:-1}"; }
usage() { die "usage: scripts/session.sh start [NAME] [URL] | cli NAME ARGS... | home [NAME] | list | stop NAME|--all | rm NAME" 2; }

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
stop() { # NAME
  local d pid i; d=$(existing "$1") || exit 1
  if pid=$(running "$d"); then
    # Quit as a person would, so cookies and the session are saved; then by force.
    LOINTAIN_HOME="$d/home" "$bin" --timeout 5 action app.quit >/dev/null 2>&1 || true
    for i in $(seq 1 20); do kill -0 "$pid" 2>/dev/null || break; sleep 0.5; done
    if kill -0 "$pid" 2>/dev/null; then
      echo "session: $1 did not quit by itself, killed" >&2
      kill "$pid" 2>/dev/null || true; sleep 1; kill -9 "$pid" 2>/dev/null || true
    fi
  fi
  rm -f "$d/pid"
  if is_tmp "$1"; then rm -rf "$d"; fi
}
mine() { # every session of this checkout, by name
  local d
  for d in "$named_root"/* "$tmp_root"/tmp-*; do
    if [ -d "$d/home" ] && [ "$(cat "$d/checkout" 2>/dev/null)" = "$here" ]; then basename "$d"; fi
  done
}

cmd=${1:-}; shift || true
case "$cmd" in
  start)
    [ $# -le 2 ] || usage
    [ -x "$bin" ] || die "build first: scripts/bundle.sh" 2
    [ "$(cat dist/build-profile 2>/dev/null)" != release ] || die "a release build has no command line: scripts/bundle.sh first, without --release" 2
    name=$(make "${1:-}") || exit $?
    d=$(folder "$name")
    ! pid=$(running "$d") || die "'$name' is already running (pid $pid)"
    LOINTAIN_HOME="$d/home" LOINTAIN_BACKGROUND=1 LOINTAIN_MUTE=${LOINTAIN_MUTE:-1} \
      LOINTAIN_MOCK_KEYCHAIN=${LOINTAIN_MOCK_KEYCHAIN:-1} LOINTAIN_OPEN="${2:-}" \
      nohup "$bin" >"$d/app.log" 2>&1 </dev/null &
    pid=$!; echo "$pid" >"$d/pid"
    for _ in $(seq 1 60); do
      kill -0 "$pid" 2>/dev/null || die "the app ended while starting, see $d/app.log"
      if LOINTAIN_HOME="$d/home" "$bin" --timeout 2 status >/dev/null 2>&1; then
        echo "session $name: pid $pid, $d" >&2
        echo "$name"
        exit 0
      fi
      sleep 0.5
    done
    die "'$name' runs (pid $pid) but does not answer, see $d/app.log" ;;
  cli)
    [ $# -ge 2 ] || usage
    d=$(existing "$1") || exit 1
    shift
    LOINTAIN_HOME="$d/home" exec "$bin" "$@" ;;
  home)
    [ $# -le 1 ] || usage
    name=$(make "${1:-}") || exit $?
    echo "$(folder "$name")/home" ;;
  list)
    for name in $(mine); do
      d=$(folder "$name")
      if pid=$(running "$d"); then echo "$name  running (pid $pid)  $d"; else echo "$name  stopped  $d"; fi
    done ;;
  stop)
    [ $# -eq 1 ] || usage
    if [ "$1" = --all ]; then for name in $(mine); do stop "$name"; done; else stop "$1"; fi ;;
  rm)
    [ $# -eq 1 ] || usage
    d=$(existing "$1") || exit 1
    stop "$1"
    rm -rf "$d" ;;
  *) usage ;;
esac
