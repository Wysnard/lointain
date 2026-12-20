# The same file downloaded twice at once (two tabs, half a second apart), both left to finish: two files must land, whole.
NAME=40-same-name-downloads; SECS=16; URL="$DLS/"
POKE="3:go=$DLS/file.zip?a,3.5:open=$DLS/,4.5:go=$DLS/file.zip?b,6:downloads,13:downloads,13.5:check?"
