# Settings and History (tabs drawn by the app, no page) opened, split with a page, moved, closed, reopened, slept.
NAME=09-rune-tabs; SECS=22; URL="$PAGES/home.html"
POKE="3:key=cmd+comma,3.5:check?,3.7:shot=settings,4:key=cmd+y,4.5:check?,5:key=cmd+alt+t,5.2:type=$PAGES/next.html,5.4:enter,6.5:split?,6.7:check?,7:shot=split-history,7.5:key=cmd+alt+backslash,8:key=cmd+1,8.3:key=cmd+2,8.6:key=cmd+3,9:check?,9.5:move=Work,10.5:accept,11:check?,11.2:state?,12:key=cmd+w,12.3:key=cmd+w,12.6:key=cmd+w,13:check?,13.5:key=cmd+shift+t,14:key=cmd+shift+t,14.5:key=cmd+shift+t,15.5:check?,15.7:state?,16:key=cmd+comma,16.3:key=cmd+comma,16.6:key=cmd+y,16.9:key=cmd+y,17.5:check?,17.7:state?,18:shot=end"
# Open finding #9 (⌘, closes an active Settings tab, ⌘Y keeps History) is not asserted here: which of the two is
# right is the owner's call, and either answer makes this scenario pass or fail.
