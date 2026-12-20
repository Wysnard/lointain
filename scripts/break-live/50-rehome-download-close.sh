# (Found by the judge.) A downloading page's tab moved to Work (its page is remade in Work's jar under the same tab), then
# closed: the first page, kept for its download, must go when the download ends, and so must the second. A beacon
# pings every 500 ms; one more than 3 s after the download ends (about 9 s of plan time) is a GHOST.
NAME=50-rehome-download-close; SECS=24; URL="$PAGES/home.html"
GPORT=$(free_port); HOOK=$(beacon_server "$GPORT" 15)
POKE="3:open=$PAGES/break/beacon.html?to=http://127.0.0.1:$GPORT,4.5:go=$DLS/file.zip?r,5.5:move=Work,6.2:state?,6.5:accept,7:space=Work,7.5:key=cmd+w,8:downloads,12:downloads,12.5:check?,13:state?"
EXPECT=('Quarterly report.zip 6000000/6000000 Done')
REJECT=('GHOST')
