# The "Leave site?" dialog of a closed tab: answered Cancel (does the page come back, or live on unseen?), then Leave; another tab's dialog behind it.
NAME=33-orphan-dialog; SECS=26; URL="$PAGES/home.html"
POKE="3:open=$PAGES/break/beforeunload.html,5:click-page,6:key=cmd+w,7:shot=orphan,7.5:click-dialog=cancel,8.5:shot=after-cancel,9:check?,9.2:state?,9.4:pages?,10:open=$PAGES/break/beforeunload.html?2,12:click-page,13:key=cmd+w,14:shot=second,14.5:click-dialog=leave,15.5:shot=after-leave,16:check?,16.2:pages?,17:open=$PAGES/break/beforeunload.html?3,19:click-page,20:go=$PAGES/next.html,21.5:shot=nav-dialog,22:dump,22.5:click-dialog=leave,24:dump,24.5:check?"
EXPECT=('its "Leave site?" answered Leave')
