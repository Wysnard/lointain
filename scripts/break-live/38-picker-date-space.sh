# The date picker left open while the person switches Space, opens a tab there, and comes back; then the tab closes.
NAME=38-picker-date-space; SECS=16; URL="$PAGES/break/native.html?w=date"
POKE="4:click-page,6:shot=open,7:key=cmd+alt+right,8:open=$PAGES/home.html,9.5:shot=other-space,10:key=cmd+alt+left,11:shot=back,11.5:key=cmd+w,12.5:shot=closed,13:windows=end,13.5:check?"
