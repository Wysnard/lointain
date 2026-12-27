# A messy session (split, private tabs, a Rune tab, a crashed tab, extra Spaces) quit and restored.
NAME=15-messy-relaunch; SECS=16; URL="$PAGES/home.html"
POKE="3:split-open=$PAGES/next.html,5:key=cmd+n,5.5:open=$PAGES/form.html,6:key=cmd+comma,6.5:key=cmd+shift+n,7:open=$PAGES/login.html,8:key=ctrl+cmd+right,8.5:open=$PAGES/break/history.html,10:go=chrome://crash,12:state?,12.5:check?"
RELAUNCH="7:state?,7.5:check?,8:shot=restored,8.5:split?,9:dump"
RELAUNCH_SECS=11
