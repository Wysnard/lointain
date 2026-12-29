#!/usr/bin/env bash
# Copies one Lointain profile over the other: tabs, Spaces, history, logins, extensions and
# settings. Dev builds and the installed app keep separate profiles on purpose (so both can run,
# and a broken dev build cannot hurt the daily one); this brings them back in step when asked.
#
#   installed-to-dev   the installed app's profile replaces the dev one
#   dev-to-installed   the dev profile replaces the installed app's
#
# Without --yes it only says what it would do. With it, the replaced profile is kept beside the
# new one as "<folder>.backup-<date>" (never deleted here). It refuses while anything has a file
# open in either profile: quit both apps first.
#
# Not copied: headless CLI sessions and the connected ChatGPT account (each side keeps its own: its
# token changes each time it is renewed, so two profiles with one would end it), sockets, and Chromium's
# "already running" marks. Logins open on the other side only when both builds use the real
# keychain: an ad-hoc signed build (LOINTAIN_MOCK_KEYCHAIN=1) encrypts cookies with another key.
#
# Folders: LOINTAIN_INSTALLED_HOME and LOINTAIN_DEV_HOME override the defaults.
# Usage: scripts/copy-profile.sh installed-to-dev|dev-to-installed [--yes]
set -euo pipefail

usage() { echo "usage: scripts/copy-profile.sh installed-to-dev|dev-to-installed [--yes]" >&2; exit 2; }
die() { echo "copy-profile: $1" >&2; exit 1; }

support="$HOME/Library/Application Support"
installed=${LOINTAIN_INSTALLED_HOME:-$support/Lointain}
dev=${LOINTAIN_DEV_HOME:-$support/Lointain-Dev}
[ $# -ge 1 ] && [ $# -le 2 ] || usage
case "$1" in
  installed-to-dev) src=$installed dst=$dev ;;
  dev-to-installed) src=$dev dst=$installed ;;
  *) usage ;;
esac
case "${2:-}" in "") yes=0 ;; --yes) yes=1 ;; *) usage ;; esac

# Real paths, so lsof's names match and a symlinked folder is replaced where it really is.
real() {
  if [ -d "$1" ]; then (cd "$1" && pwd -P)
  else echo "$(cd "$(dirname "$1")" && pwd -P)/$(basename "$1")"; fi
}
[ -f "$src/session.json" ] && [ -d "$src/Profile" ] || die "no profile to copy in $src"
src=$(real "$src"); dst=$(real "$dst")
case "$dst/" in "$src/"*) die "both sides are the same folder, or one is inside the other: $src" ;; esac
case "$src/" in "$dst/"*) die "both sides are the same folder, or one is inside the other: $dst" ;; esac

# Open files, not Chromium's SingletonLock: a crash or a kill leaves that behind.
refuse_if_open() {
  local open users
  open=$(lsof -w -nP -u "$(id -u)" -Fpcn 2>/dev/null) || true
  [ -n "$open" ] || die "could not list open files (lsof), so cannot tell if Lointain is running"
  users=$(printf '%s\n' "$open" | A="$src/" B="$dst/" awk '
    /^p/ { pid = substr($0, 2) } /^c/ { cmd = substr($0, 2) }
    /^n/ { f = substr($0, 2)
           if (index(f, ENVIRON["A"]) == 1 || index(f, ENVIRON["B"]) == 1) seen[cmd " (pid " pid ")"] }
    END { for (u in seen) print "  " u }')
  [ -z "$users" ] || die "a profile is in use, quit these first:
$users"
}

saved() { if [ -f "$1/session.json" ]; then stat -f 'last saved %Sm' -t '%Y-%m-%d %H:%M' "$1/session.json"; else echo "no session yet"; fi; }
echo "from  $src  ($(saved "$src"))"
echo "over  $dst  ($(saved "$dst"))"
if [ "$yes" = 0 ]; then
  echo "Nothing copied. Add --yes to do it; the replaced profile is kept as a backup."
  exit 0
fi
refuse_if_open

# Built beside the target, then swapped in, so a failed copy leaves the target as it was.
stage="$dst.copying-$$"
backup=""
if [ -e "$dst" ]; then
  backup="$dst.backup-$(date +%Y%m%d-%H%M%S)"
  [ ! -e "$backup" ] || backup="$backup-$$"
  [ ! -e "$backup" ] || die "$backup already exists"
fi
trap 'rm -rf "$stage"' EXIT
mkdir "$stage"
chmod "$(stat -f %Lp "$src")" "$stage"
shopt -s dotglob nullglob
for item in "$src"/*; do
  [ ! -S "$item" ] || continue
  case "$(basename "$item")" in sessions | chatgpt.json) continue ;; esac
  cp -cRp "$item" "$stage/"  # clones on APFS: quick, and no disk until a side changes
done
rm -f "$stage"/Profile/Singleton*
[ ! -f "$dst/chatgpt.json" ] || cp -cp "$dst/chatgpt.json" "$stage/"
if [ -d "$dst/sessions" ]; then
  mkdir "$stage/sessions"
  for item in "$dst"/sessions/*; do
    [ -S "$item" ] || cp -cRp "$item" "$stage/sessions/"
  done
fi

refuse_if_open  # an app may have started during the copy
if [ -e "$dst" ]; then
  mv "$dst" "$backup"
  mv "$stage" "$dst" || { mv "$backup" "$dst"; die "could not put the copy in place; $dst is as it was"; }
  echo "Copied. The replaced profile is in $backup"
else
  mv "$stage" "$dst"
  echo "Copied."
fi
