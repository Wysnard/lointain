# A page opens 12 popups and 12 _blank tabs at once after a real click.
NAME=16-popup-storm; SECS=18; URL="$PAGES/break/popups.html"
POKE="4:click-page,7:dump,7.2:check?,7.4:state?,7.6:windows=pop,8:shot=storm,$(seq_steps 9 0.1 $(rep 26 key=cmd+w)),13:check?,13.5:dump,14:windows=after"
# Held up: Chromium's blocker lets one popup through per click.
EXPECT=('popups opened 1')
REJECT=('popups opened 2')
