# Text typed into a page, then ⌘W: the tab goes at once, with no dialog, and its page waits behind
# Undo. Undo brings back the page itself: the text is there and the page takes keys again. Closed a
# second time and left alone, the page still waits once the Undo toast is gone (finding 6, fixed
# 2026-12-23): ⇧⌘T would bring it back.
NAME=51-close-busy-tab; SECS=23; URL="$PAGES/home.html"
POKE="3:open=$PAGES/type.html,4.5:click-page,5:type-page=draft,6:key=cmd+w,7:state?,7.5:check?,8:toast-action,9:click-page,9.5:type-page=more,10.5:title-from=document.getElementById('note').value,11.5:dump,12:check?,12.5:key=cmd+w,13.5:state?,22:state?,22.3:check?,22.5:pages?"
EXPECT=('PAGE:draftmore' 'kept=[4]' 'its page waits as' 'kept=[4]')
REJECT=('confirm=Some(')
