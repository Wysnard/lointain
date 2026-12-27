# The same address typed again while it is open, in another Space, in private; the bar reopened 30 times in a row; Enter on nothing.
NAME=29-duplicate-and-bar; SECS=22; URL="$PAGES/home.html"
st=(); for i in 1 2 3; do st+=("key=cmd+t" "type=$PAGES/home.html" "dump" "enter" "check?"); done
POKE="$(seq_steps 3 0.3 "${st[@]}"),8:key=ctrl+cmd+right,8.5:key=cmd+t,8.7:type=$PAGES/home.html,8.9:dump,9.1:enter,9.5:check?,10:key=cmd+shift+n,10.5:key=cmd+t,10.7:type=$PAGES/home.html,10.9:dump,11.1:enter,11.5:check?,$(seq_steps 12 0.03 $(rep 30 key=cmd+t)),13.5:check?,13.7:dump,14:esc,14.2:key=cmd+l,14.4:type=,14.6:enter,15:check?,15.2:key=cmd+l,15.4:esc,15.6:key=cmd+l,15.8:key=cmd+f,16:key=cmd+l,16.2:key=cmd+t,16.4:dump,16.6:esc,17:check?,17.5:state?"
