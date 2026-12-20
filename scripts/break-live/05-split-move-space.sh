# A split's active side moved to another Space, then the other side moved too, then both brought back.
NAME=05-split-move-space; SECS=20; URL="$PAGES/home.html"
POKE="3:split-open=$PAGES/next.html,5:split?,5.5:move=Work,6.5:accept,7:check?,7.2:state?,7.5:split?,8:space=Personal,8.5:check?,8.7:split?,9:move=Work,10:accept,10.5:check?,11:space=Work,11.5:check?,11.7:split?,12:shot=work,12.5:move=Personal,13.5:accept,14:select=4,14.2:move=Personal,15:accept,15.5:space=Personal,16:check?,16.2:split?,16.5:state?,17:shot=end"
