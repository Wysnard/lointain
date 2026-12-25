# ⌘ held while the page has the keys: the tabs' numbers come after a third of a second and go with
# it; a tap or a shortcut (⌘J, ⌘ still down) shows none.
NAME=61-tab-numbers; SECS=10
POKE="1.5:open=$PAGES/form.html,3:open=$PAGES/keys.html?m=plain,4.5:modifiers=cmd,4.6:numbers?=at-once,5.3:numbers?=held,5.5:modifiers=,5.7:numbers?=let-go,6.2:modifiers=cmd+j,7.1:numbers?=shortcut,7.3:modifiers=,8:modifiers=cmd,8.7:numbers?=again,8.9:modifiers=,9.2:check?"
EXPECT=('numbers at-once shown=false' 'numbers held shown=true' 'numbers let-go shown=false' 'numbers shortcut shown=false' 'numbers again shown=true')
