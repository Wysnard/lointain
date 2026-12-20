# A page with a Leave-site guard armed is left until it sleeps (max_awake 1): no dialog may come up for a page nobody sees.
NAME=48-sleep-leave-site; SECS=48; URL="$PAGES/break/beforeunload.html"
CONFIG=$'tabs.max_awake = 1\ntabs.sleep_after = 1'
POKE="3:click-page,4:dump,5:open=$PAGES/home.html,6:open=$PAGES/next.html,42:shot=after-sleep,42.5:windows=after-sleep,43:check?,43.5:select=3,45:dump,45.5:check?"
EXPECT=('its "Leave site?" answered Leave')
REJECT=('260.0, 226.0]')
