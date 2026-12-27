# Ten new Spaces with ⌘N, a ride through all of them, clicks on the footer's dots, its + and its palette and gear.
NAME=14-space-spam; SECS=22; URL="$PAGES/home.html"
POKE="$(seq_steps 3 0.15 $(rep 10 key=cmd+n)),5:check?,5.2:state?,5.5:shot=spaces,$(seq_steps 6 0.05 $(rep 14 key=ctrl+cmd+right)),7:check?,7.5:click-ui=24;834,8:check?,8.5:click-ui=55;834,9:check?,9.5:click-ui=175;834,10:check?,10.5:click-ui=202;834,11:shot=palette,11.5:key=cmd+t,11.7:type=Delete space,11.9:dump,12.1:enter,12.5:accept,13:check?,13.5:click-ui=229;834,14:check?,14.5:shot=gear,15:state?,16:check?"
