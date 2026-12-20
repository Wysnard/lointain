# A download whose tab is closed one second in: does it go on, stop, or freeze while saying "Going"; then the same file again.
NAME=41-download-tab-closed; SECS=18; URL="$DLS/"
POKE="3:go=$DLS/file.zip?a,4:downloads,4.2:key=cmd+w,5:downloads,7:downloads,9:downloads,9.5:open=$DLS/,10.5:go=$DLS/file.zip?b,12:downloads,16:downloads,16.5:check?"
# Both downloads end whole: the first one's tab closing must not stop it.
EXPECT=('Quarterly report.zip 6000000/6000000 Done' 'Quarterly report (1).zip 6000000/6000000 Done' "its page stays until the download ends" "last download ended: its page goes")
