#!/usr/bin/env bash
# Checks scripts/copy-profile.sh on throwaway profiles (never the real ones). No app, about 2 s.
# Usage: scripts/check-copy-profile.sh
set -uo pipefail
cd "$(dirname "$0")/.."
root=$(mktemp -d "${TMPDIR:-/tmp}/lointain-copy.XXXXXX")
root=$(cd "$root" && pwd -P)
holder=""
trap '[ -z "$holder" ] || kill "$holder" 2>/dev/null; rm -rf "$root"' EXIT
export LOINTAIN_INSTALLED_HOME="$root/App Support/Lointain" LOINTAIN_DEV_HOME="$root/App Support/Lointain-Dev"
I=$LOINTAIN_INSTALLED_HOME D=$LOINTAIN_DEV_HOME
fail=0
ok() { if eval "$2"; then echo "ok   $1"; else echo "FAIL $1"; fail=1; fi; }
copy() { scripts/copy-profile.sh "$@" >"$root/out" 2>&1; }
backups() { find "$root/App Support" -maxdepth 1 -name '*.backup-*' | wc -l | tr -d ' '; }
make() { # folder, word
  mkdir -p "$1/Profile/Default" "$1/Profile/Jar-1" "$1/sessions/$2"
  for f in session.json config.toml .welcome-done chatgpt.json Profile/jars.json Profile/Default/Cookies Profile/Jar-1/Cookies "sessions/$2/x"; do echo "$2" >"$1/$f"; done
  chmod 600 "$1/Profile/Default/Cookies"
  ln -s "Other-Mac-99999" "$1/Profile/SingletonLock"
  (cd "$1" && python3 -I -c 'import socket; socket.socket(socket.AF_UNIX).bind("lointain.sock")')
}
is() { [ "$(cat "$1" 2>/dev/null)" = "$2" ]; }
make "$I" installed; make "$D" dev; echo old >"$D/only-dev"

copy installed-to-dev
ok "without --yes nothing changes" 'is "$D/session.json" dev && [ "$(backups)" = 0 ]'
ok "a wrong direction is refused" '! copy sideways --yes'

sleep 60 <"$I/Profile/Default/Cookies" & holder=$!
ok "refuses while the source is in use" '! copy installed-to-dev --yes && grep -q "pid $holder" "$root/out" && is "$D/session.json" dev'
ok "refuses while the target is in use" '! copy dev-to-installed --yes && is "$I/session.json" installed'
kill "$holder"; wait "$holder" 2>/dev/null; holder=""

ok "installed-to-dev copies (a stale lock does not stop it)" 'copy installed-to-dev --yes'
ok "session, settings, dotfiles and every jar's cookies came over" 'is "$D/session.json" installed && is "$D/config.toml" installed && is "$D/.welcome-done" installed && is "$D/Profile/Default/Cookies" installed && is "$D/Profile/Jar-1/Cookies" installed'
ok "file modes are kept" '[ "$(stat -f %Lp "$D/Profile/Default/Cookies")" = 600 ]'
ok "nothing of the old profile is mixed in" '[ ! -e "$D/only-dev" ]'
ok "no lock or socket is copied" '[ ! -L "$D/Profile/SingletonLock" ] && [ ! -e "$D/lointain.sock" ]'
ok "headless sessions stay on their own side" 'is "$D/sessions/dev/x" dev && [ ! -e "$D/sessions/installed" ]'
ok "each side keeps its own ChatGPT account" 'is "$D/chatgpt.json" dev && is "$I/chatgpt.json" installed'
ok "the replaced profile is backed up whole" 'b=$(echo "$D".backup-*) && is "$b/session.json" dev && is "$b/only-dev" old'
ok "the source is untouched" 'is "$I/session.json" installed && [ -L "$I/Profile/SingletonLock" ] && [ -S "$I/lointain.sock" ]'

echo newer >"$D/session.json"
ok "dev-to-installed copies back" 'copy dev-to-installed --yes && is "$I/session.json" newer && [ "$(backups)" = 2 ]'
rm -rf "$I"
ok "a side with no profile yet is made" 'copy dev-to-installed --yes && is "$I/session.json" newer && [ "$(backups)" = 2 ]'
rm "$D/session.json"
ok "a source with no session is refused" '! copy dev-to-installed --yes && is "$I/session.json" newer'
LOINTAIN_DEV_HOME=$I
ok "one folder for both sides is refused" '! copy installed-to-dev --yes && is "$I/session.json" newer'
ok "no half-made copy is left" '[ -z "$(find "$root/App Support" -maxdepth 1 -name "*.copying-*")" ]'
exit $fail
