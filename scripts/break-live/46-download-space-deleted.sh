# A download from Work (its own cookie jar), its tab closed, then Work deleted while the download still runs.
NAME=46-download-space-deleted; SECS=16; URL="$PAGES/home.html"
cmd() { printf 'key=cmd+t\ntype=%s\nenter\n' "$1"; }
POKE="3:space=Work,3.5:open=$DLS/,4.5:go=$DLS/file.zip?w,5.5:downloads,5.7:key=cmd+w,6:downloads,$(IFS=$'\n'; seq_steps 6.5 0.25 $(cmd 'Delete this space')),7.1:accept,7.5:state?,8:downloads,8.2:check?,12:downloads,13:check?,13.5:state?"
# Its page is let go with Work's logins, and stays, hidden, for the download alone.
EXPECT=("its page stays (as " "last download ended: it goes")
