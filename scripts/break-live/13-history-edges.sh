# Back and forward past both ends of a fresh tab's history, then on a page that pushed 400 entries.
NAME=13-history-edges; SECS=20; URL="$PAGES/home.html"
POKE="$(seq_steps 3 0.05 $(rep 6 "key=cmd+[")),3.5:dump,$(seq_steps 4 0.05 $(rep 6 "key=cmd+]")),4.5:dump,5:go=$PAGES/break/history.html,7:dump,$(seq_steps 7.5 0.03 $(rep 30 "key=cmd+[")),9:dump,9.2:check?,$(seq_steps 9.5 0.03 $(rep 30 "key=cmd+]")),11:dump,11.5:back,12:back,13:dump,13.5:check?,14:shot=end"
