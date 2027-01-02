# shellcheck shell=bash disable=SC2034,SC2016  # sourced by scripts/break-live.sh; the hook is expanded later
# An agent's question from `folders ask`, answered while the app runs: it is on the agent's pill, an answer before
# the 1.5 s wait is over is not taken, a later one is, and the waiting command prints it. A press on the pill would
# bring the app forward, so `reply=` answers as its buttons do, and `answers-seen` says they are on screen, which a
# covered window never draws. No live check presses an answer button itself.
NAME=60-answer-an-ask; SECS=18; URL="$PAGES/home.html"
export BIN="$PWD/dist/Lointain.app/Contents/MacOS/lointain"
# The run's token stays in the hook's variables: nothing prints it.
HOOK='A() { LOINTAIN_HOME="$HOME_DIR" "$BIN" "$@" 2>&1; }
for _ in $(seq 1 40); do A status >/dev/null && break; sleep 0.2; done
TOK=$(A folders new Huts --agent claude | grep -oE "[0-9a-f]{64}" | head -1)
[ -n "$TOK" ] && echo "run started"
A folders open "'"$PAGES"'/form.html" --token "$TOK" >/dev/null
echo "ask got: $(A folders ask "Fill in the dates on rifugionuvolau.it?" --yes "Yes, fill them in" --no "Not now" --wait 20 --token "$TOK" | tr -d " \n")"'
POKE="10:pill?,10.2:answers-seen,10.4:reply=yes,13:reply=no,14.5:state?,15:check?"
EXPECT=('Fill in the dates on rifugionuvolau.it?' '[poke] answers on screen: 1' '[poke] answered: false' '[poke] answered: true' 'ask got: no')
