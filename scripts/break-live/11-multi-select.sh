# Real ⌘-clicks and ⇧-clicks select several sidebar rows; then ⌘W, a Space move, Ctrl-Tab, a double click and a right click act on the selection.
# (Mouse drags are out of reach: a synthetic drag never starts Rune's drag, see the report.)
NAME=11-multi-select; SECS=24; URL="$PAGES/home.html"
POKE="3:open=$PAGES/next.html,3.4:open=$PAGES/form.html,3.8:open=$PAGES/login.html,4.2:open=$PAGES/type.html,5.5:check?,6:click-ui=120;214,6.5:cmd-click-ui=120;286,7:cmd-click-ui=120;322,7.5:shot=selected,8:check?,8.5:key=cmd+w,9.5:check?,9.7:state?,10:key=cmd+shift+t,10.5:key=cmd+shift+t,11:check?,11.5:click-ui=120;214,12:shift-click-ui=120;322,12.5:shot=range,13:check?,13.5:rclick-ui=120;250,14:shot=menu-on-selection,14.5:check?,15:esc,15.5:key=ctrl+tab,16:check?,16.5:dclick-ui=120;214,17:shot=dclick,17.5:check?,18:dclick-ui=112;104,18.5:shot=dclick-space,19:check?,19.5:state?"
# Open finding #8: ⌘W with form and Sign in selected should close those two, leaving Home, next and type here.
KNOWN="#8"
KNOWN_EXPECT=('order=[3, 4, 7]')
