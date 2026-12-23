# An agent's question answered by a real click in the sidebar, through AppKit: a click on Yes
# before the 1.5 s wait is over does nothing, a later one on No answers, and the waiting
# `folders ask` prints that answer. A covered window never draws, so `answers-seen` says the
# buttons are on screen; where they are, the wait, the click and the reply are the app's own.
# The words are those of the scene agent-asks, whose layout gives the places (1320x860, folder
# header at y=197): the answers at y=300 and y=330.
NAME=60-answer-by-click; SECS=18; URL="$PAGES/home.html"
export BIN="$PWD/dist/Lointain.app/Contents/MacOS/lointain"
# The run's token stays in the hook's variables: nothing prints it.
HOOK='A() { LOINTAIN_HOME="$HOME_DIR" "$BIN" "$@" 2>&1; }
for _ in $(seq 1 40); do A status >/dev/null && break; sleep 0.2; done
TOK=$(A folders new Huts --agent claude | grep -oE "[0-9a-f]{64}" | head -1)
[ -n "$TOK" ] && echo "run started"
A folders open "'"$PAGES"'/form.html" --token "$TOK" >/dev/null
echo "ask got: $(A folders ask "Fill in the dates on rifugionuvolau.it?" --yes "Yes, fill them in" --no "Not now" --wait 20 --token "$TOK" | tr -d " \n")"'
POKE="10:answers-seen,10.5:click-ui=150;300,11:state?,13.5:click-ui=150;330,14.5:state?,15:check?"
EXPECT=('[poke] answers on screen: 1' 'ask got: no')
