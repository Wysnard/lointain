# Planted: a Work page put on screen behind the engine's back while Personal shows. The oracle must call it (FAIL expected).
NAME=p1-stray-page; SECS=12; URL="$PAGES/home.html"
POKE="3:space=Work,3.5:open=$PAGES/next.html,5:space=Personal,6.5:stray=Work,7:check?,9:check?"
