# A page with a Leave-site guard armed by a real click is left while max_awake = 1 sends others to sleep: it is busy
# ("guarded") and must stay awake, its work kept, with no "Leave site?" for a page nobody sees.
NAME=48-sleep-leave-site; SECS=48; URL="$PAGES/break/beforeunload.html"
CONFIG=$'tabs.max_awake = 1\ntabs.sleep_after = 1'
POKE="3:click-page,4:dump,5:open=$PAGES/home.html,6:open=$PAGES/next.html,42:shot=after-sleep,42.5:extra-windows?,43:check?,43.5:select=3,45:dump,45.5:check?"
EXPECT=('"value":"guarded"' 'active title="leave? armed"')
REJECT=('[sleep] tab=3 asleep' 'extra windows [(')
