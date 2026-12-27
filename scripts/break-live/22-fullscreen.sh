# A page goes HTML5 fullscreen, then the Space changes, the tab closes, the window goes native fullscreen and back.
NAME=22-fullscreen; SECS=24; URL="$PAGES/fullscreen.html"
POKE="3:open=$PAGES/fullscreen.html?2,4:click-page,6:fs?,6.2:dump,6.5:check?,7:key=ctrl+cmd+right,8:fs?,8.2:check?,9:key=ctrl+cmd+left,10:fs?,10.5:press=esc,11.5:fs?,12:click-page,13.5:key=cmd+w,14.5:fs?,14.7:check?,15:toggle-fs,17.5:fs?,18:key=cmd+s,18.5:page-rect,19:toggle-fs,21.5:fs?,21.7:page-rect,22:check?"
