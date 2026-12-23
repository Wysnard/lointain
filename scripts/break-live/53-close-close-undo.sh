# Text typed into two pages, then ⌘W twice in a row. Undo brings back the second with its text, and
# ⇧⌘T the first with its own: neither is lost to the other's Undo.
NAME=53-close-close-undo; SECS=22; URL="$PAGES/home.html"
POKE="3:open=$PAGES/type.html?1,4.5:click-page,5:type-page=first,6:open=$PAGES/type.html?2,7.5:click-page,8:type-page=second,9:key=cmd+w,9.6:key=cmd+w,10.5:state?,10.7:check?,11:toast-action,12:title-from=document.getElementById('note').value,12.8:state?,13:check?,14:key=cmd+shift+t,15:title-from=document.getElementById('note').value + ' again',16:state?,16.5:click-page,17:type-page=er,18:title-from=document.getElementById('note').value,19:state?,19.5:check?"
EXPECT=('PAGE:first' 'PAGE:second again' 'kept=[5, 4]' 'kept=[]')
REJECT=('confirm=Some(')
