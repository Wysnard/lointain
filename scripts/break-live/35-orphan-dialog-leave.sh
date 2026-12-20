# The "Leave site?" dialog of a tab closed with ⌘W, answered Leave (33 answers Cancel).
NAME=35-orphan-dialog-leave; SECS=14; URL="$PAGES/home.html"
POKE="3:open=$PAGES/break/beforeunload.html,5:click-page,6:key=cmd+w,7:shot=orphan,7.5:click-dialog=leave,8.5:shot=after-leave,9:check?,9.2:state?,10:open=$PAGES/next.html,11.5:check?"
