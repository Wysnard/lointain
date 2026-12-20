# A download whose tab closes mid-way, a second one, the app quitting mid-download, then the downloads after relaunch.
NAME=26-download-interrupt; SECS=9; URL="$DLS/"
POKE="3:go=$DLS/file.zip?1,4:downloads,4.5:key=cmd+w,5:downloads,5.2:check?,5.5:open=$DLS/,6.5:go=$DLS/file.zip?2,7.5:downloads,8:check?"
RELAUNCH="5:downloads,5.5:check?,6:dump,6.5:shot=after"
RELAUNCH_SECS=8
