# Control for 33: the same "Leave site?" dialog when navigating away (its tab still open), answered Cancel, then Leave.
NAME=34-leave-dialog-control; SECS=18; URL="$PAGES/home.html"
POKE="3:open=$PAGES/break/beforeunload.html,5:click-page,6:go=$PAGES/next.html,7.5:shot=nav-dialog,8:click-dialog=cancel,9:dump,9.5:check?,10:go=$PAGES/next.html,11.5:shot=nav-dialog-2,12:click-dialog=leave,13.5:dump,14:check?,14.5:state?"
