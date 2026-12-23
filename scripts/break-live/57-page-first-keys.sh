# ⌃D, ⌃W and ⌘D on a page that leaves them: each runs once, however long it is held, also from a
# frame of another site and on a chord Chrome keeps from pages (⇧⌘W, given to ⌃W's command here).
NAME=57-page-first-keys; SECS=25; URL="$PAGES/home.html"
at() { printf '%s:open=%s,%s:folder=%s,%s:click-page,%s:title-from=again(),' "$1" "$PAGES/keys.html?m=$2" "$1.6" "$3" "$(($1 + 1)).7" "$(($1 + 2)).1"; }
HOOK='sleep 1; printf "\"folder.let_go\" = [\"ctrl+w\", \"cmd+shift+w\"]\n" > "$HOME_DIR/keys.toml"'
POKE="$(at 3 plain Plain)6:hold=ctrl+d,6.8:kept?,7:hold=ctrl+w,8:kept?,$(at 9 'frame-other&in=plain' Frame)12:hold=ctrl+d,12.8:kept?,13:hold=cmd+shift+w,14:kept?,15:open=$PAGES/keys.html?m=plain,16.7:click-page,17.2:hold=cmd+d,18:kept?,18.5:hold=cmd+shift+w,19.3:kept?,19.5:title-from=state(),20:dump,21:state?,21.5:check?"
EXPECT=('kept tab=true folder=Some(("Plain", true)) shelf=0' 'shelf=1 confirm=false' 'kept tab=true folder=Some(("Frame", true)) shelf=1' 'shelf=2 confirm=false' 'kept tab=true folder=None shelf=2 confirm=false' 'This tab is not in a folder')
REJECT=('shelf=3' 'confirm=true')
