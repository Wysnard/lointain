# Sourced by the check scripts, from the repo's root: every https and http address Lointain opens
# in a check is then answered by our own pages on this Mac (scripts/test-sites.py), so a check
# needs no network and leans on nobody's site. The server ends with the script that sourced this.
_sites=$(mktemp)
python3 -I scripts/test-sites.py >"$_sites" &
disown $!
for _ in $(seq 1 100); do [ -s "$_sites" ] && break; sleep 0.1; done
[ -s "$_sites" ] || { echo "the test sites did not start (scripts/test-sites.py)" >&2; rm -f "$_sites"; exit 2; }
LOINTAIN_TEST_SITES=$(cat "$_sites"); rm -f "$_sites"
export LOINTAIN_TEST_SITES
