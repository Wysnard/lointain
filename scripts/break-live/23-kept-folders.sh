# Pin and keep tabs through the bar, close kept tabs, archive a Space with kept tabs, restore it.
NAME=23-kept-folders; SECS=24; URL="$PAGES/home.html"
cmd() { printf 'key=cmd+t\ntype=%s\nenter\n' "$1"; }
POKE="3:open=$PAGES/next.html,3.5:open=$PAGES/form.html,$(IFS=$'\n'; seq_steps 4 0.25 $(cmd 'Pin or unpin tab') $(cmd 'Keep link')),6:check?,6.2:state?,6.4:shot=pinned,$(seq_steps 7 0.2 $(rep 4 key=cmd+w)),8:check?,8.2:state?,$(IFS=$'\n'; seq_steps 9 0.3 $(cmd 'Archive this space')),10.5:accept,11:check?,11.2:state?,11.5:key=cmd+t,11.7:type=Archived Spaces,11.9:dump,12.1:enter,13:check?,13.2:state?,14:shot=end,$(IFS=$'\n'; seq_steps 15 0.3 $(cmd 'New kept folder')),17:check?,17.5:dump"
