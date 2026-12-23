# ⌥⌘S from the page, then real keys into the browser window through AppKit: K keeps the row, L held
# down closes one tab and no more, Escape ends it, and after that a letter does nothing. A page
# still loading when the keys leave it never gets a letter back.
NAME=59-sidebar-keys; SECS=11
POKE="1.5:open=$PAGES/keys.html?m=plain,2.5:open=$PAGES/keys.html?m=input,3.5:open=$PAGES/form.html,4.5:key=cmd+alt+s,5:sidebar-keys?,5.4:press-window=k,5.8:sidebar-keys?,6.2:press-window=down,6.6:hold-window=l,7.2:sidebar-keys?,7.6:check?,8:press-window=esc,8.4:press-window=l,8.8:sidebar-keys?,9.4:check?"
EXPECT=('tabs=3 kept=0' 'row=Some(Tab(TabId(5))) focused=Some("tab-5") page_is_key=false sidebar=true tabs=2 kept=1' 'row=Some(Tab(TabId(4))) focused=Some("tab-4") page_is_key=false sidebar=true tabs=1 kept=1' 'row=None focused=None page_is_key=false sidebar=true tabs=1 kept=1')
REJECT=('sidebar=true tabs=0')
