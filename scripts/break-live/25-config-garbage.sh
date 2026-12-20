# config.toml and keys.toml edited while the app runs: garbage, a key bound twice, ⌘W rebound to the bar, the file deleted, a theme that does not exist.
NAME=25-config-garbage; SECS=24; URL="$PAGES/home.html"
HOOK='sleep 4; cp "$HOME_DIR/config.toml" "$HOME_DIR/config.bak" 2>/dev/null; printf "this is [[[ not toml = \n" >"$HOME_DIR/config.toml";
sleep 3; printf "\"tab.close\" = \"cmd+t\"\n\"bar.open\" = \"cmd+w\"\n\"tab.next\" = \"cmd+zz\"\n\"space.new\" = [\"cmd+n\", \"cmd+n\", \"\"]\n" >"$HOME_DIR/keys.toml";
sleep 4; rm -f "$HOME_DIR/keys.toml" "$HOME_DIR/config.toml";
sleep 3; printf "theme = \"does-not-exist\"\n[sidebar]\nwidth = -5\n[tabs]\nmax_awake = -1\nsleep_after = 99999999999999999999\n" >"$HOME_DIR/config.toml"'
POKE="3:dump,5.5:dump,5.7:check?,6:key=cmd+w,6.5:check?,8.5:dump,9:key=cmd+t,9.5:check?,9.7:dump,10:key=cmd+w,10.5:check?,10.7:dump,12.5:dump,13:key=cmd+w,13.5:key=cmd+t,14:check?,16:dump,16.5:check?,17:shot=bad-config,17.5:key=cmd+s,18:page-rect,18.5:check?,19:key=cmd+comma,20:shot=settings-bad-config,20.5:check?,21:state?"
