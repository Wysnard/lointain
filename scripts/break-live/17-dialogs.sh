# JavaScript dialogs (alert, confirm, prompt) in a tab that is shown, hidden, switched to another Space and closed; beforeunload on close and on quit.
NAME=17-dialogs; SECS=20; URL="$PAGES/break/alert.html"
POKE="3:windows=d1,3.5:dump,4:open=$PAGES/break/alert.html?bg,4.5:key=ctrl+cmd+right,5:key=ctrl+cmd+left,5.5:check?,6:windows=d2,6.5:shot=dialog,7:key=cmd+w,8:check?,8.5:open=$PAGES/break/beforeunload.html,10:click-page,10.5:dump,11:key=cmd+w,12:check?,12.2:dump,12.4:windows=d3,13:open=$PAGES/break/beforeunload.html?2,15:click-page,16:go=$PAGES/home.html,17:dump,17.5:check?"
