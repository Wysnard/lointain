# A page's confirm() answered Cancel, then OK (is 34's crash every dialog's Cancel, or only "Leave site?").
NAME=36-confirm-cancel; SECS=14; URL="$PAGES/break/confirm.html"
POKE="4:click-page,5.5:shot=confirm,6:click-dialog=305;106,7:dump,8:click-page,9.5:click-dialog=390;106,10.5:dump,11:check?"
