# Open finding #10: a config.toml with a key given twice. The toast should say which key (or line), not only "duplicate key".
NAME=52-config-dup-key; SECS=10; URL="$PAGES/home.html"
KNOWN="#10"
HOOK='sleep 3; cp "$HOME_DIR/config.toml" "$HOME_DIR/config.bak" 2>/dev/null; printf "\n[tabs]\nmax_awake = 3\n" >>"$HOME_DIR/config.toml"'
POKE="6:state?,7:check?"
EXPECT=('duplicate key')
KNOWN_REJECT=('("config.toml: duplicate key", ')
