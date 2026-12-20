# Sleeping tabs forced hard (max_awake 1, sleep after 1 min): switch among 8 tabs fast, one with a half-typed form.
NAME=21-sleep-churn; SECS=58; URL="$PAGES/home.html"
CONFIG=$'tabs.max_awake = 1\ntabs.sleep_after = 1'
POKE="3:open=$PAGES/next.html,3.5:open=$PAGES/form.html,4:open=$PAGES/login.html,4.5:open=$PAGES/type.html,5:open=$PAGES/break/history.html,5.5:open=$PAGES/break/longtitle.html,6:open=$PAGES/next.html?8,40:check?,40.2:state?,40.5:pages?,$(seq_steps 41 0.15 select=3 select=4 select=5 select=6 select=7 select=8 select=9 select=10 select=5 select=3),43:check?,43.5:pages?,44:shot=awake,$(seq_steps 45 0.05 $(rep 16 key=ctrl+tab)),47:check?,47.5:state?,48:pages?,50:dump,52:check?,53:pages?"
