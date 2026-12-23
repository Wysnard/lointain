# Text typed into a page, ⌘W, then another notice takes the Undo toast's place (a copied address),
# and private browsing comes and goes. ⇧⌘T still brings the page itself back, text and all.
NAME=54-notice-after-close; SECS=20; URL="$PAGES/home.html"
POKE="3:open=$PAGES/type.html,4.5:click-page,5:type-page=draft,6:key=cmd+w,7:state?,7.5:key=cmd+shift+c,8.5:state?,9:key=cmd+shift+n,10:key=cmd+shift+n,11:state?,11.5:check?,12:key=cmd+shift+t,13:title-from=document.getElementById('note').value,14:click-page,14.5:type-page=more,15.5:title-from=document.getElementById('note').value,16.5:state?,17:check?"
EXPECT=('PAGE:draft' 'PAGE:draftmore' 'kept=[]')
REJECT=('confirm=Some(')
