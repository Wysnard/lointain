# Probe: does each kind of input reach the live app (bar, shortcut keys, UI clicks, shots)?
# Sidebar geometry at the default 1320x860 window (points): tab rows from y=214, 36 apart;
# "New tab" row y=164; Spaces footer y=834 (dots x=24, 55; + x=175, palette x=202, gear x=229).
NAME=00-probe
SECS=16
URL="$PAGES/home.html"
POKE="4:check?,5.5:key=cmd+t,6:dump,6.5:type=$PAGES/next.html,7:enter,9:dump,9.5:check?,10:click-ui=120;214,11:dump,11.5:rclick-ui=120;250,12.5:shot=menu,13:state?,14:check?"
