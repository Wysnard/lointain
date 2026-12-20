# Planted: the old crash (Cancel on "Leave site?") forced through an unknown selector sent to NSApp. FAIL expected.
NAME=p2-crash; SECS=10; URL="$PAGES/home.html"
POKE="3:crash-plant,5:check?"
