# Open eight tabs through the bar as fast as a person can type, close more than exist, reopen more than were closed.
NAME=01-tab-churn; SECS=22; URL="$PAGES/home.html"
opens=(); for i in 1 2 3 4 5 6 7 8; do opens+=("key=cmd+t" "type=$PAGES/next.html?$i" "enter"); done
POKE="$(seq_steps 3 0.12 "${opens[@]}"),7:check?,7.5:shot=eight,$(seq_steps 8 0.1 $(rep 12 key=cmd+w)),10:check?,10.2:dump,$(seq_steps 11 0.1 $(rep 14 key=cmd+shift+t)),14:check?,14.5:dump,15:shot=reopened,$(seq_steps 16 0.05 $(rep 20 key=ctrl+tab)),18:check?,19:state?"
