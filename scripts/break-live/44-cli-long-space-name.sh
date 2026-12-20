# A Space made through the CLI with a 600-character name (the bar caps names at 40): how the sidebar and footer show it.
NAME=44-cli-long-space-name; SECS=14; URL="$PAGES/home.html"
export BIN="$PWD/dist/Lointain.app/Contents/MacOS/lointain"
HOOK='sleep 4; LOINTAIN_HOME="$HOME_DIR" "$BIN" spaces new "$(printf "Long%.0s" $(seq 1 150))"; LOINTAIN_HOME="$HOME_DIR" "$BIN" open "'"$PAGES"'/next.html"'
POKE="8:shot=long-name,8.5:check?,9:state?"
