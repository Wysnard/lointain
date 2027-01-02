# shellcheck shell=bash disable=SC2034  # sourced by scripts/break-live.sh
# A closed tab's page with unsaved work (a "Leave site?" guard armed by a real click) waits hidden for what can bring
# the tab back, so nothing is asked. When the page is let go (here a private session ends with it) its dialog is
# answered Leave with nothing shown. (The session keeps a second tab, so that closing the guarded one does not end
# it.) An open tab's own dialog stays Chromium's and can be answered.
NAME=33-orphan-dialog; SECS=24; URL="$PAGES/home.html"
POKE="3:key=cmd+shift+n,3.5:open=$PAGES/home.html?kept,4:open=$PAGES/break/beforeunload.html,5:click-page,6:key=cmd+w,7.5:check?,8:pages?,9:key=cmd+t,9.2:type=End private,9.4:enter,10.5:extra-windows?,11:check?,11.2:pages?,12:open=$PAGES/break/beforeunload.html?2,14:click-page,15:go=$PAGES/next.html,16.5:shot=nav-dialog,17.5:click-dialog=leave,19:dump,19.5:check?"
EXPECT=('[hold] tab ' 'its "Leave site?" answered Leave' '[poke] click-dialog leave -> window Some(' 'active title="Lointain test next"')
REJECT=('extra windows [(')
