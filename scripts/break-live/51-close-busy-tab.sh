# Open finding #6: text typed into a page, then ⌘W. Lointain knows the page is busy (typing), as sleep and Space moves
# do; closing should ask first (a confirm, as MoveBusy does) instead of throwing the text away.
NAME=51-close-busy-tab; SECS=12; URL="$PAGES/home.html"
KNOWN="#6"
POKE="3:open=$PAGES/type.html,4.5:click-page,5:type-page=draft,6.5:title-from=document.getElementById('note').value,7:dump,7.5:key=cmd+w,8.5:state?,9:check?"
EXPECT=('PAGE:draft')
KNOWN_EXPECT=('confirm=Some(')
