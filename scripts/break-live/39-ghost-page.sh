# A tab with unsaved work closed with ⌘W: its page must not keep running with no tab (a ghost). The page pings a server
# every 500 ms; a ping more than 3.5 s after the close (plan time 6 s, start slack included) is a GHOST. Before the
# Leave-site fix the late "Leave site?" was answered Cancel and the page pinged until quit.
NAME=39-ghost-page; SECS=20; URL="$PAGES/home.html"
GPORT=$(free_port); HOOK=$(beacon_server "$GPORT" 9.5)
POKE="3:open=$PAGES/break/beacon.html?to=http://127.0.0.1:$GPORT,5:click-page,6:key=cmd+w,7:click-dialog=cancel,7.5:dump,8:state?,14:dump,14.5:check?"
EXPECT=('its "Leave site?" answered Leave' '/ping?n=1')
REJECT=('GHOST')
