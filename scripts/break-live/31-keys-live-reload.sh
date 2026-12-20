# keys.toml rewritten while the app runs, valid this time (⌘W → nothing, ⌘E closes the tab), then with one bad chord among good ones.
NAME=31-keys-live-reload; SECS=16; URL="$PAGES/home.html"
HOOK='sleep 4; printf "\"tab.close\" = \"cmd+e\"\n" >"$HOME_DIR/keys.toml"; sleep 4; printf "\"tab.close\" = \"cmd+j\"\n\"tab.next\" = \"cmd+zz\"\n" >"$HOME_DIR/keys.toml"'
POKE="3:open=$PAGES/next.html,3.5:open=$PAGES/form.html,6:dump,6.5:key=cmd+w,7:key=cmd+e,7.5:check?,10:dump,10.5:key=cmd+j,11:key=cmd+e,11.5:key=cmd+w,12:check?,12.5:state?,13:shot=end"
