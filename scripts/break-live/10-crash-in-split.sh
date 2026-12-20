# One side of a split crashes; the other keeps working; the crashed side recovers; then crash, close, reopen.
NAME=10-crash-in-split; SECS=24; URL="$PAGES/home.html"
POKE="3:split-open=$PAGES/next.html,5:go=chrome://crash,7:dump,7.2:split?,7.4:check?,7.6:shot=crashed,8:click-partner,8.5:split?,9:select=4,9.2:retry-recovery,11:dump,11.2:check?,12:go=chrome://crash,13.5:key=cmd+w,14:check?,14.2:split?,15:key=cmd+shift+t,17:dump,17.2:check?,17.4:shot=reopened,18:go=chrome://gpucrash,20:dump,20.2:check?,21:state?"
