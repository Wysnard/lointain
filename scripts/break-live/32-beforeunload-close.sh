# A page with unsaved work (beforeunload armed by a real click, text typed) closed with ⌘W, closed by a Space delete, and navigated away.
NAME=32-beforeunload-close; SECS=20; URL="$PAGES/home.html"
POKE="3:open=$PAGES/break/beforeunload.html,5:click-page,5.5:dump,6:shot=armed,7:key=cmd+w,7.5:check?,8:windows=after-close,8.5:shot=after-close,9:state?,9.5:key=cmd+shift+t,11:dump,11.5:open=$PAGES/break/beforeunload.html?2,13:click-page,14:go=$PAGES/next.html,15.5:dump,16:shot=navigate,16.5:windows=after-nav,17:check?"
# Open finding #6: ⌘W on a page guarding unsaved changes should ask (as Chrome, Safari and Arc do), not close it.
KNOWN="#6"
KNOWN_EXPECT=('confirm=Some(')
