# Native UI from a page (prompt), opened by a real click, then Escape, a Space switch with it open, and ⌘W with it open.
NAME=37-native-prompt; SECS=16; URL="$PAGES/break/native.html?w=prompt"
POKE="4:click-page,6:shot=open,6.5:windows=open,7:dump,7.5:press=esc,8.5:dump,9:check?,9.5:click-page,11:key=ctrl+cmd+right,11.5:check?,12:key=ctrl+cmd+left,12.5:shot=back,13:key=cmd+w,13.5:check?,14:windows=after,14.5:shot=closed"
