# Find in page, then the page navigates away, find-next on the new page, the tab closes with find open, find on a Rune tab.
NAME=07-find-navigation; SECS=20; URL="$PAGES/home.html"
POKE="3:key=cmd+f,3.3:type=orbit,3.6:dump,4:find-next,4.5:dump,5:go=$PAGES/next.html,6.5:find-next,7:dump,7.5:check?,8:key=cmd+f,8.2:type=Home,8.4:key=cmd+w,9:dump,9.2:check?,10:key=cmd+comma,10.5:key=cmd+f,10.7:type=zzz,11:dump,11.2:check?,12:key=cmd+y,12.4:key=cmd+f,12.6:type=a,13:dump,13.5:check?,14:shot=end,15:state?"
