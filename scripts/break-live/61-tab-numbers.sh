# ⌘ held while the page has the keys: the tabs' numbers show at once and go when it is let go.
NAME=61-tab-numbers; SECS=10
POKE="1.5:open=$PAGES/form.html,3:open=$PAGES/keys.html?m=plain,4.5:modifiers=cmd,4.6:numbers?=at-once,5.5:modifiers=,5.7:numbers?=let-go,6.2:modifiers=cmd+j,6.4:numbers?=with-key,6.6:modifiers=,6.8:numbers?=after-key,8:modifiers=cmd,8.2:numbers?=again,8.5:modifiers=,9.2:check?"
EXPECT=('numbers at-once shown=true' 'numbers let-go shown=false' 'numbers with-key shown=true' 'numbers after-key shown=false' 'numbers again shown=true')
