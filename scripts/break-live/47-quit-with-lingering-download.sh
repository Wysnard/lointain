# Quit one second after closing a tab whose download still runs (its page is kept for the download): the app must still quit, cleanly.
NAME=47-quit-with-lingering-download; SECS=6; URL="$DLS/"
POKE="3:go=$DLS/file.zip?q,4:downloads,4.5:key=cmd+w,5:downloads"
