# An extension's popup open over a page, then its tab closed, then a Space switch, then private browsing: the popup must not stay.
NAME=49-ext-popup-tab-closed; SECS=16; URL="$PAGES/home.html"
EXTENSIONS="$PWD/defaults/extensions/lointain-hello"
POKE="1:keep-bar,3:open=$PAGES/next.html,5:popup,6.5:popup-place,7:key=cmd+w,8:popup-place,8.5:shot=after-close,9:popup,10:popup-place,10.5:key=ctrl+cmd+right,11.5:popup-place,12:key=cmd+shift+n,13:popup-place,13.5:shot=private,14:check?"
