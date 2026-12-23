# ⌃W and ⌃D in pages that use them, or where someone is typing, and in one that answers too late:
# no folder is kept or let go of. Every folder is still there, unkept, with nothing on the shelf.
NAME=58-page-used-keys; SECS=44; URL="$PAGES/home.html"
at() { local t=$1; printf '%s:open=%s,%s.6:folder=%s,%s.7:click-page,%s.1:title-from=again(),%s.4:hold=ctrl+w,%s:press=ctrl+d,%s.6:kept?,' "$t" "$PAGES/keys.html?m=$2" "$t" "$3" "$((t + 1))" "$((t + 2))" "$((t + 2))" "$((t + 3))" "$((t + 3))"; }
POKE="$(at 3 term Term)$(at 7 'frame-other&in=term' FrameTerm)$(at 11 prevent Takes)$(at 15 input-end Field)$(at 19 editable Editable)$(at 23 slow Slow)34:kept?,34.5:title-from=state(),35:dump,$(at 36 hang Hung)42:kept?,43:check?"
EXPECT=()
for f in Term FrameTerm Takes Field Editable Slow Hung; do EXPECT+=("folder=Some((\"$f\", false)) shelf=0 confirm=false"); done
REJECT=('shelf=1' ', true)) shelf')
