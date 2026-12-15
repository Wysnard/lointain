#!/usr/bin/env bash
# The Chromium side of Settings → Extensions: plays the very calls Settings makes (turn off and
# on, site access, sites, private browsing, file access, errors, reload, keyboard shortcuts,
# developer mode, Load unpacked of crates/app/tests/pages/ext-probe-two through Chromium's own
# folder dialog, and removal's consent) into real Chromium's chrome.developerPrivate /
# chrome.management, hidden, on the do-nothing extension in crates/app/tests/pages/ext-probe,
# and checks Chromium did each one. Removal is checked as far as consent: Chromium refuses it
# without the person's gesture and, with one, shows its own dialog and waits (nobody answers
# a hidden one, so nothing is removed).
# Chromium runs hidden in a process that cannot become the active app: agents may run it.
# Run it after a Chromium (CEF) upgrade or a change to crates/core/src/ext_manage.rs.
# Usage: scripts/bundle.sh && scripts/check-ext-api.sh
set -uo pipefail
cd "$(dirname "$0")/.."
bin=dist/Lointain.app/Contents/MacOS/lointain
[ -x "$bin" ] || { echo "build first: scripts/bundle.sh"; exit 2; }
if [ -n "$(find crates -name '*.rs' -newer "$bin" -print -quit)" ]; then
  echo "warning: crates/ has changes newer than the bundle; run scripts/bundle.sh first, or this checks old code" >&2
fi
mkdir -p target
LOINTAIN_HIDDEN_EXTENSIONS="$PWD/crates/app/tests/pages/ext-probe" LOINTAIN_HIDDEN_LOAD="$PWD/crates/app/tests/pages/ext-probe-two" "$bin" --check-ext-api 2> >(grep -v cv_display_link >> target/check-ext-api.log)
