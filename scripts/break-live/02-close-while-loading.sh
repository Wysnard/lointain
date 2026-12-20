# Close a tab the instant its load starts, over and over, then reopen them all.
NAME=02-close-while-loading; SECS=18; URL="$PAGES/home.html"
st=(); for i in 1 2 3 4 5 6; do st+=("open=https://en.wikipedia.org/wiki/Special:Random?$i" "key=cmd+w"); done
POKE="$(seq_steps 3 0.03 "${st[@]}"),5:check?,5.5:dump,$(seq_steps 6 0.03 $(rep 6 key=cmd+shift+t)),10:check?,10.5:dump,11:shot=after,$(seq_steps 12 0.02 $(rep 10 key=cmd+w)),14:check?,14.5:dump"
