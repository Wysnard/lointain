# The color picker left open while the person switches Space, opens a tab there, and comes back; then the tab closes.
NAME=38-picker-color-space; SECS=18; URL="$PAGES/break/native.html?w=color"
POKE="4:click-page,6:shot=open,7:key=cmd+alt+right,8:open=$PAGES/home.html,9.5:shot=other-space,10:key=cmd+alt+left,11:shot=back,11.5:key=cmd+w,12.5:shot=closed,13:click-ui=120;300,13.5:shot=after-click,14:click-dialog=100;100,14.5:shot=after-box-click,15:key=cmd+t,15.2:esc,15.5:shot=end,16:check?"
