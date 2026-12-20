# max_awake = 1: a page with text typed into it, one with a dirty form, then switching away for 40 s: no typed text may be lost.
NAME=28-busy-sleep; SECS=52; URL="$PAGES/type.html"
CONFIG=$'tabs.max_awake = 1\ntabs.sleep_after = 1'
POKE="3:click-page,3.5:type-page=hello world,4.5:title-from=document.getElementById('note').value,5:dump,5.5:open=$PAGES/form.html,6:open=$PAGES/next.html,6.5:open=$PAGES/home.html,7:open=$PAGES/login.html,45:pages?,45.5:state?,46:select=3,48:title-from=document.getElementById('note').value,48.5:dump,49:check?,50:select=4,51:dump"
# Held up: the page with typed text is busy, never sleeps, and keeps its text.
EXPECT=('PAGE:hello world' '"value":"typing"')
REJECT=('[sleep] tab=3 asleep')
