# A closed page kept for its text would ask for everything a page can ask for, over and over: dialogs,
# popups, tabs, print, a file, permissions, the camera, full screen, focus, and to leave. It is frozen
# instead (no tries), and ⇧⌘T brings it back with its text. Then quit with another one waiting.
NAME=55-clingy-closed-page; SECS=22; URL="$PAGES/home.html"
POKE="3:open=$PAGES/break/clingy.html,4.5:click-page,5:type-page=draft,6:key=cmd+w,8.2:extra-windows?,9:state?,9.3:check?,12:extra-windows?,13:key=cmd+shift+t,14.5:title-from=document.getElementById('note').value + ' tries=' + window.tries,15.5:state?,16:check?,16.5:extra-windows?,17:key=cmd+w,20:extra-windows?,20.5:state?"
EXPECT=('PAGE:draft tries=0' 'extra windows []' 'kept=[4]' 'kept=[5]')
REJECT=('extra windows [(' 'Check failed')
