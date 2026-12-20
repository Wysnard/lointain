# 80 tabs opened at 50 ms intervals, then a ride through all of them, then ⌘W 80 times.
NAME=27-eighty-tabs; SECS=40; URL="$PAGES/home.html"
o=(); for i in $(seq 1 80); do o+=("open=$PAGES/next.html?n=$i"); done
POKE="$(seq_steps 3 0.05 "${o[@]}"),9:check?,9.5:shot=eighty,$(seq_steps 10 0.03 $(rep 90 key=ctrl+tab)),14:check?,15:dump,$(seq_steps 16 0.04 $(rep 85 key=cmd+w)),22:check?,22.5:dump,$(seq_steps 23 0.04 $(rep 30 key=cmd+shift+t)),26:check?,27:dump,28:shot=end"
