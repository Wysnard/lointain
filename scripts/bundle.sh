#!/usr/bin/env bash
# Builds Lointain.app into dist/: the main binary, Chromium (CEF) and its helper apps.
# Usage: scripts/bundle.sh [--release]
set -euo pipefail
cd "$(dirname "$0")/.."
profile=debug
flag=""
if [[ "${1:-}" == "--release" ]]; then profile=release; flag="--release"; fi
cargo build $flag -p lointain -p lointain-engine --bins
# The bundler runs outside cargo, so it gets CEF_PATH from .cargo/config.toml's [env] line here.
CEF_PATH=$(sed -n 's/^CEF_PATH = "\(.*\)"$/\1/p' .cargo/config.toml)
[ -n "$CEF_PATH" ] || { echo "bundle.sh: no CEF_PATH line in .cargo/config.toml" >&2; exit 1; }
export CEF_PATH
version=${LOINTAIN_VERSION:-$(awk -F'"' '/^version = "/ {print $2; exit}' Cargo.toml)}
version=${version#v}
build_number=${LOINTAIN_BUILD_NUMBER:-$(git rev-list --count HEAD 2>/dev/null || echo 1)}
# Debug builds use a separate dev identity (and skip Sparkle by default) so they can coexist
# with an installed /Applications/Lointain.app without colliding on LaunchServices, Sparkle
# preferences, or the daily-driver profile. Override any of these via env vars if needed.
if [[ "$profile" == "release" ]]; then
  bundle_id=${LOINTAIN_BUNDLE_ID:-app.lointain.browser}
  bundle_name=${LOINTAIN_BUNDLE_NAME:-Lointain}
  default_sparkle=1
else
  bundle_id=${LOINTAIN_BUNDLE_ID:-app.lointain.browser.dev}
  bundle_name=${LOINTAIN_BUNDLE_NAME:-Lointain Dev}
  default_sparkle=0
fi
export LOINTAIN_VERSION="$version"
export LOINTAIN_BUNDLE_ID="$bundle_id"
export LOINTAIN_BUNDLE_NAME="$bundle_name"
rm -rf dist/.stage dist/Lointain.app
app=$(./target/$profile/lointain-bundle "target/$profile" dist/.stage | tail -1)
# A friendlier bundle name than the binary's (the filesystem ignores case, so stage it first).
mv "$app" dist/Lointain.app
# What turns the addresses in a crash report into lines of code (scripts/reports.sh decode).
rm -rf dist/Lointain.dSYM
if [[ "$profile" == "release" ]]; then ditto "$(python3 -Ic 'import os,sys; print(os.path.realpath(sys.argv[1]))' target/release/lointain.dSYM)" dist/Lointain.dSYM; fi
# Which build this is (debug or release): the perf audit files its numbers under it.
echo "$profile" > dist/build-profile
git rev-parse --short HEAD > dist/build-sha 2>/dev/null || echo unknown > dist/build-sha
rm -rf dist/.stage
# What macOS reads about the app: its name, its icon, and that it opens web links (so it can be
# the default browser and other apps can hand it a link).
plist=dist/Lointain.app/Contents/Info.plist
pb() { /usr/libexec/PlistBuddy -c "$1" "$plist" >/dev/null 2>&1 || true; }
if [ ! -f target/Lointain.icns ] || [ scripts/icon.swift -nt target/Lointain.icns ]; then
  rm -rf target/Lointain.iconset
  swift scripts/icon.swift target/Lointain.iconset && iconutil -c icns target/Lointain.iconset -o target/Lointain.icns
fi
mkdir -p dist/Lointain.app/Contents/Resources
cp target/Lointain.icns dist/Lointain.app/Contents/Resources/Lointain.icns
pb "Set :CFBundleName '$bundle_name'"
pb "Delete :CFBundleDisplayName"; pb "Add :CFBundleDisplayName string '$bundle_name'"
pb "Delete :CFBundleShortVersionString"; pb "Add :CFBundleShortVersionString string $version"
pb "Delete :CFBundleVersion"; pb "Add :CFBundleVersion string $build_number"
pb "Delete :CFBundleIconFile"; pb "Add :CFBundleIconFile string Lointain"
pb "Delete :CFBundleURLTypes"
pb "Add :CFBundleURLTypes array"
pb "Add :CFBundleURLTypes:0 dict"
pb "Add :CFBundleURLTypes:0:CFBundleURLName string Web site URL"
pb "Add :CFBundleURLTypes:0:CFBundleTypeRole string Viewer"
pb "Add :CFBundleURLTypes:0:CFBundleURLSchemes array"
pb "Add :CFBundleURLTypes:0:CFBundleURLSchemes:0 string http"
pb "Add :CFBundleURLTypes:0:CFBundleURLSchemes:1 string https"
pb "Delete :CFBundleDocumentTypes"
pb "Add :CFBundleDocumentTypes array"
pb "Add :CFBundleDocumentTypes:0 dict"
pb "Add :CFBundleDocumentTypes:0:CFBundleTypeName string HTML document"
pb "Add :CFBundleDocumentTypes:0:CFBundleTypeRole string Viewer"
pb "Add :CFBundleDocumentTypes:0:LSHandlerRank string Alternate"
pb "Add :CFBundleDocumentTypes:0:LSItemContentTypes array"
pb "Add :CFBundleDocumentTypes:0:LSItemContentTypes:0 string public.html"
pb "Add :CFBundleDocumentTypes:1 dict"
pb "Add :CFBundleDocumentTypes:1:CFBundleTypeName string PDF document"
pb "Add :CFBundleDocumentTypes:1:CFBundleTypeRole string Viewer"
pb "Add :CFBundleDocumentTypes:1:LSHandlerRank string Alternate"
pb "Add :CFBundleDocumentTypes:1:LSItemContentTypes array"
pb "Add :CFBundleDocumentTypes:1:LSItemContentTypes:0 string com.adobe.pdf"
pb "Set :NSCameraUsageDescription 'A site in Lointain wants to use the camera.'"
pb "Set :NSMicrophoneUsageDescription 'A site in Lointain wants to use the microphone.'"
pb "Set :NSBluetoothAlwaysUsageDescription 'A site in Lointain wants to use a Bluetooth device.'"
pb "Set :NSWebBrowserPublicKeyCredentialUsageDescription 'A site in Lointain wants to use a passkey.'"

# Embed Sparkle.framework for in-app updates (on for --release, off for debug; override with LOINTAIN_SPARKLE=0|1).
sparkle_embedded=0
if [[ "${LOINTAIN_SPARKLE:-$default_sparkle}" != "0" ]]; then
  sparkle_dir=$(scripts/fetch-sparkle.sh)
  mkdir -p dist/Lointain.app/Contents/Frameworks
  rm -rf dist/Lointain.app/Contents/Frameworks/Sparkle.framework
  ditto "$sparkle_dir/Sparkle.framework" dist/Lointain.app/Contents/Frameworks/Sparkle.framework
  feed_url=${LOINTAIN_FEED_URL:-https://github.com/Wysnard/lointain/releases/latest/download/appcast.xml}
  sparkle_key=${LOINTAIN_SPARKLE_PUBLIC_KEY:-}
  if [[ -z "$sparkle_key" && -f defaults/sparkle-public-key ]]; then
    sparkle_key=$(tr -d '[:space:]' < defaults/sparkle-public-key)
  fi
  pb "Delete :SUFeedURL"; pb "Add :SUFeedURL string $feed_url"
  pb "Delete :SUEnableAutomaticChecks"; pb "Add :SUEnableAutomaticChecks bool true"
  pb "Delete :SUAutomaticallyUpdate"; pb "Add :SUAutomaticallyUpdate bool false"
  if [[ -n "$sparkle_key" ]]; then
    pb "Delete :SUPublicEDKey"; pb "Add :SUPublicEDKey string $sparkle_key"
  fi
  sparkle_embedded=1
fi

sign_sparkle() {
  local identity="$1"
  local fw="dist/Lointain.app/Contents/Frameworks/Sparkle.framework"
  [[ "$sparkle_embedded" == "1" && -d "$fw" ]] || return 0
  codesign --force --sign "$identity" "$fw/Versions/B/XPCServices/Downloader.xpc" >/dev/null 2>&1 || true
  codesign --force --sign "$identity" "$fw/Versions/B/XPCServices/Installer.xpc" >/dev/null 2>&1 || true
  codesign --force --sign "$identity" "$fw/Versions/B/Updater.app" >/dev/null 2>&1 || true
  codesign --force --sign "$identity" "$fw/Versions/B/Autoupdate" >/dev/null 2>&1 || true
  codesign --force --sign "$identity" "$fw" >/dev/null 2>&1 || true
}

if [[ "$profile" == "debug" ]]; then
  # When launched via Finder or `open dist/Lointain.app`, keep dev data out of the installed app's profile.
  dev_home=${LOINTAIN_DEV_HOME:-$HOME/Library/Application Support/Lointain-Dev}
  pb "Add :LSEnvironment dict"
  pb "Delete :LSEnvironment:LOINTAIN_HOME"
  pb "Add :LSEnvironment:LOINTAIN_HOME string '$dev_home'"
fi

# Sign with a stable identity when there is one (LOINTAIN_SIGN, else the first Apple Development
# certificate in the keychain): macOS then sees the same app after every rebuild, so the keychain
# remembers "Always Allow". Without one, an ad-hoc signature (CEF's helpers need at least that
# on Apple Silicon), which changes each build. LOINTAIN_SIGN=- forces ad-hoc.
id=${LOINTAIN_SIGN:-$(security find-identity -v -p codesigning 2>/dev/null | awk '/Apple Development/ {print $2; exit}')}
if [[ -n "$id" && "$id" != "-" ]] && sign_sparkle "$id" && codesign --force --deep --sign "$id" dist/Lointain.app >/dev/null 2>&1; then
  echo "signed with a stable identity" >&2
else
  # An ad-hoc build changes signature every time, so the keychain would ask again after each
  # rebuild and pages would wait on it: the app itself (opened from Finder or /Applications too)
  # keeps cookies with Chromium's fixed key instead.
  pb "Add :LSEnvironment:LOINTAIN_MOCK_KEYCHAIN string 1"
  sign_sparkle "-"
  codesign --force --deep --sign - dist/Lointain.app >/dev/null 2>&1 || true
fi
echo "$PWD/dist/Lointain.app"
