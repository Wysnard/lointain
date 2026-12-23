# A tab with unsaved work closed with ⌘W: its page waits for ⇧⌘T, but must not run on with no tab (a ghost). The page
# pings a server every 500 ms; a ping more than about 2 s after the close (plan time 6 s, start slack included) is a
# GHOST: a waiting page is frozen. Brought back, it goes on where it was, still armed.
NAME=39-ghost-page; SECS=24; URL="$PAGES/home.html"
GPORT=$(free_port); HOOK=$(beacon_server "$GPORT" 10)
POKE="3:open=$PAGES/break/beacon.html?to=http://127.0.0.1:$GPORT,5:click-page,6:key=cmd+w,7.5:dump,8:state?,20:state?,20.5:check?"
EXPECT=('/ping?n=1' 'kept=[4]')
REJECT=('GHOST')
