# A download whose tab is closed one second in: does it go on, stop, or freeze while saying "Going"; then the same file again.
# Its page waits behind Undo at first; a second close takes that Undo's place while the download still runs, so the page
# is let go and stays, hidden, for the download alone.
NAME=41-download-tab-closed; SECS=18; URL="$DLS/"
POKE="2.6:open=$PAGES/home.html,3:open=$DLS/,3.4:go=$DLS/file.zip?a,4.4:downloads,4.6:key=cmd+w,5.4:key=cmd+w,5.8:downloads,7:downloads,9.2:downloads,9.5:open=$DLS/,10.5:go=$DLS/file.zip?b,12:downloads,16:downloads,16.5:check?"
# Both downloads end whole: the first one's tab closing must not stop it.
EXPECT=('Quarterly report.zip 6000000/6000000 Done' 'Quarterly report (1).zip 6000000/6000000 Done' "its page stays (as " "last download ended: it goes")
