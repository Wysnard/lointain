#!/usr/bin/env bash
# Live break hunt: runs the bundled app in the background (LOINTAIN_BACKGROUND=1: never the
# active app, no focus taken, muted, scratch profile) through user-shaped scenarios driven by
# LOINTAIN_POKE steps (shortcuts through the page's key table, the command bar, real AppKit mouse
# input into the browser UI, real keys and clicks into pages), and judges each run from its log:
#   FAIL when the app panicked, crashed, hung (did not quit by its plan), took focus, was cut
#        short (its `quit` step never logged, or fewer step lines than planned steps), missed an
#        EXPECT or hit a REJECT line, or a `check?` step found a broken invariant (`Browser::check`,
#        overlapping modals, a page on screen that is not the active tab or its split partner).
#   KNOWN when a scenario that sets KNOWN="#N" (an open finding of the report) still shows the
#        bug: its KNOWN_EXPECT / KNOWN_EXPECT2 / KNOWN_REJECT state the right behaviour, so it stays
#        KNOWN until fixed, then reads "ok (KNOWN #N passes now: fixed?)". Anything else wrong in it
#        is still a FAIL.
# Exit status: 1 when any scenario FAILs (or a named one does not exist), else 0. A full run writes
# target/break-live/summary.tsv; a run of named scenarios writes summary-partial.tsv.
# Scenarios live in scripts/break-live/*.sh: each file sets NAME, SECS, POKE and optionally URL,
# CONFIG ("section.key = value" lines set in the default config.toml), HOOK, KILL_AT, RELAUNCH (a
# second POKE on the same profile), KNOWN and EXPECT / REJECT (fixed strings that must, or must not,
# be in the logs, hook output included).
# Usage: scripts/bundle.sh && scripts/break-live.sh [scenario-name ...]
# Outputs: target/break-live/<name>/{run-K.log,shots/}, summary in target/break-live/summary.tsv.
set -uo pipefail
cd "$(dirname "$0")/.."
bin=dist/Lointain.app/Contents/MacOS/lointain
out="$PWD/target/break-live"
[ -x "$bin" ] || { echo "build first: scripts/bundle.sh"; exit 2; }
if python3 -I scripts/screen-locked.py; then echo "screen locked: pages draw no frames" >&2; exit 2; fi
mkdir -p "$out"
port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
python3 -I -m http.server "$port" --bind 127.0.0.1 --directory "$PWD/crates/app/tests/pages" >/dev/null 2>&1 &
srv=$!
dport=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
python3 -I "$PWD/scripts/download-server.py" "$dport" >/dev/null 2>&1 &
dsrv=$!
trap 'kill $srv $dsrv 2>/dev/null' EXIT
source scripts/test-sites.sh  # any other site a scenario opens is our own page too
export PAGES="http://127.0.0.1:$port" DLS="http://127.0.0.1:$dport"

# launch DIR K SECS POKE [URL] [KILL_AT] [HOOK]: one background run, quit by its plan at SECS, or
# killed with SIGKILL at KILL_AT seconds (a crash, as the person sees it). HOOK is shell run beside
# the app (with $HOME_DIR set to its profile), for what happens outside it: a config file edited.
launch() {
  local dir=$1 k=$2 secs=$3 poke=$4 url=${5:-} kill_at=${6:-} hook=${7:-} log="$1/run-$2.log" pid hpid="" app
  touch "$dir/started-$k"
  # The app runs inside a subshell that writes its exit status: the shell's own line about a
  # process killed by a signal (with the whole environment) then goes to shell-K.log, not here.
  ( LOINTAIN_HOME="$dir/home" LOINTAIN_MUTE=1 LOINTAIN_MOCK_KEYCHAIN=1 LOINTAIN_BACKGROUND=1 \
    LOINTAIN_EXTENSIONS="${EXTENSIONS:-}" LOINTAIN_DEBUG=1 LOINTAIN_SHOTS="$dir/shots" LOINTAIN_DOWNLOADS="$dir/downloads" \
    LOINTAIN_POKE="$poke,$secs:quit" LOINTAIN_OPEN="$url" "$bin" >"$log" 2>&1; echo $? >"$dir/status-$k" ) 2>>"$dir/shell-$k.log" &
  pid=$!
  for _ in 1 2 3 4 5 6 7 8 9 10; do app=$(pgrep -P "$pid" | head -1); [ -n "$app" ] && break; sleep 0.1; done
  app=${app:-$pid}
  [ -n "$hook" ] && { HOME_DIR="$dir/home" bash -c "$hook" >>"$dir/hook-$k.log" 2>&1 & hpid=$!; }
  if [ -n "$kill_at" ]; then
    sleep "$kill_at"; kill -9 "$app" 2>/dev/null; wait "$pid" 2>/dev/null
    [ -n "$hpid" ] && { kill "$hpid"; wait "$hpid"; } 2>/dev/null
    grep -n "panicked at" "$log" | head -3 | sed 's/^/PANIC: /' >>"$dir/verdict"
    grep -F '[poke] check BAD' "$log" | head -5 | sed 's/^/INVARIANT: /' >>"$dir/verdict"
    grep -q 'background: Lointain became the active app' "$log" && echo "FOCUS: the app became the active app" >>"$dir/verdict"
    return
  fi
  for _ in $(seq 1 $(((secs + 25) * 10))); do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
  if kill -0 "$pid" 2>/dev/null; then
    sample "$app" 2 -file "$dir/stuck-$k.txt" >/dev/null 2>&1
    kill "$app" 2>/dev/null; sleep 1; kill -9 "$app" 2>/dev/null
    echo "HUNG: did not quit by its plan (stack: stuck-$k.txt)" >>"$dir/verdict"
  fi
  wait "$pid" 2>/dev/null; local st; st=$(cat "$dir/status-$k" 2>/dev/null || echo 0)
  [ -n "$hpid" ] && { kill "$hpid"; wait "$hpid"; } 2>/dev/null
  [ "$st" -gt 128 ] && echo "CRASH: exit status $st (signal $((st - 128)))" >>"$dir/verdict"
  # A planted crash leaves no file behind: macOS keeps 25 a name, then writes none for a real one.
  # It takes seconds, minutes when the Mac is busy. Only this run's own is deleted, by its pid.
  if [ "$st" -gt 128 ] && [[ "$poke" == *crash-plant* ]]; then
    local file="" waited=0
    until file=$(find "$HOME/Library/Logs/DiagnosticReports" -name 'lointain-*.ips' -newer "$dir/started-$k" -exec grep -l "\"pid\" : $app," {} + 2>/dev/null | head -1); [ -n "$file" ] || [ $((waited += 1)) -gt 60 ]; do sleep 1; done
    if [ -n "$file" ]; then rm -f -- "$file"; else echo "      (macOS wrote no crash file for the planted crash in a minute; a late one is in ~/Library/Logs/DiagnosticReports)"; fi
  fi
  grep -n "panicked at" "$log" | head -3 | sed 's/^/PANIC: /' >>"$dir/verdict"
  grep -q 'background: took_focus=true' "$log" && echo "FOCUS: the app became the active app" >>"$dir/verdict"
  grep -q 'showed_window=true' "$log" && echo "SHOWN: a window showed above the desktop picture" >>"$dir/verdict"
  grep -q 'background: took_focus=' "$log" || echo "NO-END: the run ended without its background line" >>"$dir/verdict"
  grep -F '[poke] check BAD' "$log" | head -5 | sed 's/^/INVARIANT: /' >>"$dir/verdict"
  # The plan's last step is the quit the harness adds, and only it says "[poke] quit": a run
  # that never got there was cut short. Every planned step must also have logged its line.
  grep -qF "[poke] quit" "$log" || echo "SHORT: the plan never reached its quit" >>"$dir/verdict"
  # Each planned step logs "[poke] <step>" as it runs: one missing was cut short or never ran,
  # and a step poke does not know is a fault of the scenario, not a pass.
  POKE_PLAN="$poke,$secs:quit" python3 -I - "$log" >>"$dir/verdict" <<'PY'
import os, re, sys, collections
plan = []
for raw in os.environ["POKE_PLAN"].split(","):
    p = raw.strip()
    if not p:
        continue
    step = p.split(":", 1)[1].strip() if ":" in p else p
    if step:
        plan.append(step)
logged = collections.Counter()
for l in open(sys.argv[1], errors="replace"):
    if not l.startswith("[poke] "):
        continue
    body = l[len("[poke] "):].rstrip("\n")
    logged[body] += 1
    m = re.match(r"^(wait-[^\s]+)\s+ok\s+\(", body)
    if m:
        logged[m.group(1)] += 1
missing = collections.Counter(plan) - logged
if missing:
    print("SHORT: %d planned step(s) never logged: %s" % (sum(missing.values()), ", ".join(list(missing)[:4])))
unknown = [l.strip() for l in open(sys.argv[1], errors="replace") if l.startswith(("[poke] unknown step", "[poke] unknown wait", "[poke] malformed step"))]
if unknown:
    print("UNKNOWN-STEP: " + unknown[0])
timed_out = [l.strip() for l in open(sys.argv[1], errors="replace") if l.startswith("[poke] ") and ("TIMEOUT" in l or "FAILED" in l or "keys lost:" in l or ("deadline " in l and "exceeded" in l))]
if timed_out:
    print("WAIT-FAIL: " + timed_out[0])
PY
}

run_one() {
  local f=$1 NAME SECS POKE URL CONFIG RELAUNCH RELAUNCH_SECS EXPECT EXPECT2 REJECT EXTENSIONS KILL_AT HOOK HOOK2 KNOWN KNOWN_EXPECT KNOWN_EXPECT2 KNOWN_REJECT
  NAME=""; SECS=10; POKE=""; URL=""; CONFIG=""; RELAUNCH=""; RELAUNCH_SECS=10; EXPECT=(); EXPECT2=(); REJECT=(); KNOWN_EXPECT=(); KNOWN_EXPECT2=(); KNOWN_REJECT=(); EXTENSIONS=""; KILL_AT=""; HOOK=""; HOOK2=""; KNOWN=""
  [ -f "$f" ] || { echo "FAIL  no scenario $f"; printf '%s\tFAIL\tno such scenario\n' "$f" >>"$summary"; return 1; }
  # shellcheck disable=SC1090
  . scripts/break-live/_lib.sh; . "$f"
  # An empty name would make the folder below target/break-live itself, and wipe every log.
  [ -n "$NAME" ] || { echo "FAIL  $f sets no NAME"; printf '%s\tFAIL\tno NAME\n' "$f" >>"$summary"; return 1; }
  local dir="$out/$NAME"
  rm -rf "$dir"; mkdir -p "$dir/home" "$dir/downloads"; : >"$dir/verdict"
  # CONFIG: "section.key = value" lines, set in a copy of the default config.toml.
  if [ -n "$CONFIG" ]; then CONFIG="$CONFIG" python3 -I -c '
import os, re, sys
text = open(sys.argv[1]).read()
for line in os.environ["CONFIG"].splitlines():
    if not line.strip(): continue
    key, val = (x.strip() for x in line.split("=", 1))
    sec, name = key.rsplit(".", 1)
    m = re.search(r"(?m)^\[" + re.escape(sec) + r"\]\s*$", text)
    if not m: text += "\n[%s]\n%s = %s\n" % (sec, name, val); continue
    end = re.search(r"(?m)^\[", text[m.end():]); end = m.end() + (end.start() if end else len(text) - m.end())
    body = text[m.end():end]
    if re.search(r"(?m)^" + re.escape(name) + r"\s*=", body): body = re.sub(r"(?m)^" + re.escape(name) + r"\s*=.*$", name + " = " + val, body)
    else: body = "\n" + name + " = " + val + body
    text = text[:m.end()] + body + text[end:]
open(sys.argv[2], "w").write(text)' defaults/config.toml "$dir/home/config.toml"; fi
  launch "$dir" 1 "$SECS" "$POKE" "$URL" "$KILL_AT" "$HOOK"
  [ -n "$RELAUNCH" ] && launch "$dir" 2 "${RELAUNCH_SECS:-10}" "$RELAUNCH" "" "" "$HOOK2"
  cat "$dir"/run-*.log "$dir"/hook-*.log >"$dir/all.log" 2>/dev/null
  local e
  for e in ${EXPECT[@]+"${EXPECT[@]}"}; do grep -qF -- "$e" "$dir/all.log" || echo "MISSING: $e" >>"$dir/verdict"; done
  : >"$dir/known"
  for e in ${KNOWN_EXPECT[@]+"${KNOWN_EXPECT[@]}"}; do grep -qF -- "$e" "$dir/all.log" || echo "MISSING: $e" >>"$dir/known"; done
  for e in ${KNOWN_EXPECT2[@]+"${KNOWN_EXPECT2[@]}"}; do grep -qF -- "$e" "$dir/run-2.log" 2>/dev/null || echo "MISSING after relaunch: $e" >>"$dir/known"; done
  for e in ${KNOWN_REJECT[@]+"${KNOWN_REJECT[@]}"}; do grep -qF -- "$e" "$dir/all.log" && echo "UNWANTED: $e" >>"$dir/known"; done
  for e in ${EXPECT2[@]+"${EXPECT2[@]}"}; do grep -qF -- "$e" "$dir/run-2.log" 2>/dev/null || echo "MISSING after relaunch: $e" >>"$dir/verdict"; done
  for e in ${REJECT[@]+"${REJECT[@]}"}; do grep -qF -- "$e" "$dir/all.log" && echo "UNWANTED: $e" >>"$dir/verdict"; done
  # KNOWN_EXPECT/KNOWN_REJECT carry a scenario's open bug; anything else that goes wrong (a crash,
  # a hang, focus taken, a short run, a plain EXPECT or REJECT) is a FAIL even in a KNOWN scenario.
  if [ -s "$dir/verdict" ]; then
    printf '%s\tFAIL\t%s\n' "$NAME" "$(head -1 "$dir/verdict")" >>"$summary"
    echo "FAIL  $NAME"; sed 's/^/        /' "$dir/verdict"
    local poke_tail
    poke_tail=$(grep -F '[poke] ' "$dir/all.log" 2>/dev/null | tail -5)
    if [ -n "$poke_tail" ]; then
      echo "        last [poke] lines:"
      printf '%s\n' "$poke_tail" | sed 's/^/          /'
    fi
  elif [ -s "$dir/known" ]; then
    printf '%s\tKNOWN\t%s: %s\n' "$NAME" "$KNOWN" "$(head -1 "$dir/known")" >>"$summary"
    echo "KNOWN $NAME  (open finding $KNOWN still reproduces)"; sed 's/^/        /' "$dir/known"
  elif [ -n "$KNOWN" ]; then
    printf '%s\tok\tKNOWN %s passes now\n' "$NAME" "$KNOWN" >>"$summary"; echo "ok    $NAME  (KNOWN $KNOWN passes now: fixed?)"
  else
    printf '%s\tok\t\n' "$NAME" >>"$summary"; echo "ok    $NAME"
  fi
  # Keys that had to wait for their page, or met it loading: said even when the run passes.
  grep -h '^\[poke\] keys' "$dir/all.log" 2>/dev/null | sed "s/^/        $NAME: /"
  return 0
}

files=()
if [ $# -gt 0 ]; then summary="$out/summary-partial.tsv"; else summary="$out/summary.tsv"; fi
: >"$summary"
if [ $# -gt 0 ]; then for n in "$@"; do files+=("scripts/break-live/$n.sh"); done
else files=(scripts/break-live/[0-9]*.sh); fi
jobs=${LOINTAIN_CHECK_JOBS:-3}
for f in "${files[@]}"; do
  while [ "$(jobs -rp | wc -l)" -gt "$((jobs + 1))" ]; do sleep 0.3; done
  run_one "$f" &
done
wait $(jobs -rp | grep -vx "$srv" | grep -vx "$dsrv")
total=$(wc -l <"$summary" | tr -d ' ')
fails=$(grep -c $'\tFAIL\t' "$summary")
known=$(grep -c $'\tKNOWN\t' "$summary")
echo; echo "$((total - fails - known)) ok, $known KNOWN (open findings still reproduce), $fails FAIL of $total scenarios (logs: target/break-live/<name>/, summary: ${summary#$PWD/})"
[ "$fails" -eq 0 ]
