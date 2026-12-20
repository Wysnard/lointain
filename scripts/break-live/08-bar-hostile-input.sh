# The command bar fed what people (and attackers) paste: script and file URLs, data URLs, internal pages, 4000 characters, RTL and emoji, blank.
NAME=08-bar-hostile-input; SECS=30; URL="$PAGES/home.html"
long=$(printf 'a%.0s' $(seq 1 4000))
inputs=("javascript:document.title='PWNED'" "file:///etc/passwd" "chrome://settings" "chrome://flags" "lointain://settings" "lointain://history" "about:blank" "   " "$long" "‮gnp.exe‬🙂 مرحبا" "http://[::1]:99999/" "view-source:$PAGES/home.html" "devtools://devtools/bundled/inspector.html" "%00%0a")
st=(); for x in "${inputs[@]}"; do st+=("key=cmd+t" "type=$x" "dump" "enter" "check?"); done
POKE="$(seq_steps 3 0.35 "${st[@]}"),29:state?"
REJECT=('title="PWNED"')
# Open finding #13: a view-source: tab should keep view-source: in its address (a restore would load the plain page).
KNOWN="#13"
KNOWN_EXPECT=('home.html" url=view-source:')
