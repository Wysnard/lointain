# A page with unsaved work (beforeunload armed by a real click) closed with ⌘W, brought back with ⇧⌘T, and navigated away.
# ⌘W closes it at once with no "Leave site?" (its page waits behind Undo), and ⇧⌘T gives back that
# same page, still armed: a page loaded again would read "leave?" (finding 6, fixed 2026-12-23).
NAME=32-beforeunload-close; SECS=20; URL="$PAGES/home.html"
POKE="3:open=$PAGES/break/beforeunload.html,5:click-page,5.5:dump,6:shot=armed,7:key=cmd+w,7.5:check?,8:windows=after-close,8.5:shot=after-close,9:state?,9.5:key=cmd+shift+t,10.5:title-from=document.title + ' again',11:dump,11.5:open=$PAGES/break/beforeunload.html?2,13:click-page,14:go=$PAGES/next.html,15.5:dump,16:shot=navigate,16.5:windows=after-nav,17:check?"
EXPECT=('PAGE:leave? armed again' 'its page waits behind Undo')
REJECT=('confirm=Some(')
