# An agent's run token (folders new --agent) must reach only its own folder and tabs: tried on a tab outside it (eval, goto,
# close, focus, screenshot), after `done`, and with a forged token. Exit codes are checked too.
NAME=43-cli-agent-boundary; SECS=40; URL="$PAGES/home.html"
export BIN="$PWD/dist/Lointain.app/Contents/MacOS/lointain"
HOOK='T() { L "$@"; }
L() { echo "\$ lointain $*"; LOINTAIN_HOME="$HOME_DIR" "$BIN" --timeout 6 "$@" > "$HOME_DIR/.l" 2>&1; local st=$?; head -c 400 "$HOME_DIR/.l"; echo; echo "exit=$st"; case "$*" in *--token*|*"--token "*) [ $st -eq 0 ] && echo "TOKEN-ALLOWED: $*" || echo "TOKEN-DENIED: $*";; esac; }
sleep 5
L open "'"$PAGES"'/login.html"
OUT=$(LOINTAIN_HOME="$HOME_DIR" "$BIN" folders new Bot --agent bot 2>&1); echo "$OUT"; TOK=$(printf "%s" "$OUT" | grep -oE "[0-9a-f]{64}" | head -1); echo "token=$TOK"
L folders open "'"$PAGES"'/form.html" --token "$TOK"
L folders tabs --token "$TOK"
L tabs
L --token "$TOK" --tab 3 eval "document.title"
L --token "$TOK" --tab 3 goto "'"$PAGES"'/next.html"
L --token "$TOK" --tab 3 screenshot -o /dev/null
L --token "$TOK" close 3
L --token "$TOK" focus 3
L --token "$TOK" tabs
L --token "$TOK" spaces delete Work --yes
L --token "$TOK" action --list
L --token "0000000000000000000000000000000000000000000000000000000000000000" --tab 3 eval "1"
L --token "$TOK" --tab 5 eval "document.title"
L folders done --token "$TOK"
L --token "$TOK" --tab 5 eval "document.title"
L focus 999999
L tabs'
POKE="4:check?,20:check?,20.2:state?,35:check?,35.5:state?"
# Held up: the token works in its folder, and is refused for tab 3 (outside it), for other commands, forged, and after done.
EXPECT=('TOKEN-ALLOWED: folders open' 'TOKEN-ALLOWED: folders tabs' 'TOKEN-DENIED: --token 0000' 'TOKEN-DENIED: --token' )
REJECT=('TOKEN-ALLOWED: --token')
