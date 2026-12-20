# The sidebar toggled 15 times at 50 ms, zoom in 20 times, out 40 times, reset; the page must still sit on its card.
NAME=12-sidebar-zoom-spam; SECS=18; URL="$PAGES/home.html"
POKE="$(seq_steps 3 0.05 $(rep 15 key=cmd+s)),4.5:page-rect,4.7:check?,4.9:shot=sidebar-odd,5.5:key=cmd+s,6:page-rect,$(seq_steps 6.5 0.04 $(rep 20 key=cmd+=)),8:shot=zoomed,$(seq_steps 8.5 0.04 $(rep 40 key=cmd+-)),11:shot=unzoomed,11.5:key=cmd+0,12:check?,12.5:sidebar,13:page-rect,13.5:sidebar,14:page-rect,14.5:check?,15:shot=end"
