# A private tab's download, the tab closed, then private browsing ended while the download still runs.
NAME=45-download-private-end; SECS=16; URL="$PAGES/home.html"
cmd() { printf 'key=cmd+t\ntype=%s\nenter\n' "$1"; }
POKE="3:key=cmd+shift+n,3.5:open=$DLS/,4.5:go=$DLS/file.zip?p,5.5:downloads,5.7:key=cmd+w,6:downloads,$(IFS=$'\n'; seq_steps 6.5 0.25 $(cmd 'End private browsing')),8:downloads,8.2:check?,12:downloads,13:check?,13.5:state?"
# Open finding #12: the person should hear when a private download they can no longer see lands.
KNOWN="#12"
KNOWN_EXPECT=('Downloaded Quarterly report.zip')
