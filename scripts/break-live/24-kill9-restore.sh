# The app is killed (SIGKILL, as a crash) mid-session: four tabs, a split, a tab in Work, a pinned tab. What comes back?
NAME=24-kill9-restore; SECS=30; URL="$PAGES/home.html"; KILL_AT=14
cmd() { printf 'key=cmd+t\ntype=%s\nenter\n' "$1"; }
POKE="3:open=$PAGES/next.html,3.5:open=$PAGES/form.html,4:split-open=$PAGES/login.html,6:select=3,$(IFS=$'\n'; seq_steps 6.5 0.25 $(cmd 'Pin or unpin tab')),8:space=Work,8.3:open=$PAGES/type.html,9:space=Personal,10:check?,10.5:state?"
RELAUNCH="6:check?,6.5:state?,6.8:select=5,7.3:split?,7.5:shot=after-crash,8:space=Work,8.5:check?"
RELAUNCH_SECS=10
# Held up: the five tabs (one pinned, one in Work) and the split come back after the kill.
EXPECT2=('check ok tabs=5 spaces=2' 'pinned=[3]' 'split axis=Row a=5')
