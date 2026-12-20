# The CLI (as agents and scripts drive Lointain) against the running app: 40 opens at once, bad ids, the active Space deleted,
# huge and empty names, an eval that never returns, and an agent's token used outside its folder.
NAME=42-cli-hostile; SECS=40; URL="$PAGES/home.html"
export BIN="$PWD/dist/Lointain.app/Contents/MacOS/lointain"
HOOK='L() { echo "\$ lointain $*"; LOINTAIN_HOME="$HOME_DIR" timeout_cmd "$@"; echo "exit=$?"; }
timeout_cmd() { "$BIN" --timeout 6 "$@" 2>&1 | head -c 600; echo; }
sleep 5; L status
for i in $(seq 1 40); do LOINTAIN_HOME="$HOME_DIR" "$BIN" open "'"$PAGES"'/next.html?cli=$i" --background >/dev/null 2>&1 & done; wait; echo "40 opens done"
L tabs
L focus 999999; L close 999999; L focus abc; L close -- -1; L open ""; L open "javascript:alert(1)"
L spaces new ""; L spaces new "$(printf "x%.0s" $(seq 1 600))"; L spaces new Work; L spaces new "Wörk 🙂"
L spaces switch nowhere; L spaces delete Personal --yes; L spaces list
L --timeout 3 eval "while(true){}"; L status; L eval "1+1"
TOK=$(LOINTAIN_HOME="$HOME_DIR" "$BIN" folders new Bot --agent bot 2>&1 | tail -1); echo "token=$TOK"
L folders open "'"$PAGES"'/form.html" --token "$TOK"
L --token "$TOK" --tab 3 eval "document.title"
L --token "$TOK" --tab 3 goto "'"$PAGES"'/login.html"
L folders tabs --token "$TOK"; L folders done --token "$TOK"; L --token "$TOK" folders open "'"$PAGES"'/home.html"
L tabs --all'
POKE="4:check?,12:check?,12.2:state?,20:check?,30:check?,35:check?,35.5:state?"
