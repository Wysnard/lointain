#!/usr/bin/env bash
# Builds a release Lointain.app and copies it to /Applications (or $1), so it opens from the
# Dock, Spotlight and Finder like any app, and can be chosen as the default browser in
# System Settings > Desktop & Dock > Default web browser.
# Usage: scripts/install.sh [folder]
set -euo pipefail
cd "$(dirname "$0")/.."
dest=${1:-/Applications}
app=$(scripts/bundle.sh --release | tail -1)
rm -rf "$dest/Lointain.app"
cp -R "$app" "$dest/Lointain.app"
# Tell Launch Services about the new copy, so its link types and icon are known at once.
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$dest/Lointain.app" >/dev/null 2>&1 || true
echo "Installed $dest/Lointain.app"
