# The same page with a download running when it closes: it is not frozen (a page may be making its file), so it does
# ask, over and over, unseen. Nothing shows, nothing opens, it takes no focus, it cannot leave, and the download ends
# whole. ⇧⌘T brings it back with its text.
NAME=56-clingy-downloading; SECS=22; URL="$PAGES/home.html"
POKE="3:open=$PAGES/break/clingy.html,4.5:click-page,5:type-page=draft,5.6:go=$DLS/file.zip?c,6.6:key=cmd+w,8.2:extra-windows?,9:state?,9.3:check?,10:key=cmd+shift+c,12:extra-windows?,13:check?,13.5:downloads,14:key=cmd+shift+t,15.5:title-from=document.getElementById('note').value + ' asked=' + (window.tries > 3) + ' got=[' + window.got + ']',16.5:state?,17:check?"
EXPECT=('PAGE:draft asked=true got=[]' 'extra windows []' 'kept=[4]' 'Quarterly report.zip 6000000/6000000 Done')
REJECT=('extra windows [(' 'from-closed' '?left' '?popup' 'Check failed')
