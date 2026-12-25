cask "lointain" do
  version "0.3.0"
  sha256 "b42c3cf15861f5c3398ed4c841a0fc030a2eecc45872706bd4b6d59680a90e5c"

  url "https://github.com/Wysnard/lointain/releases/download/v#{version}/Lointain-#{version}-arm64.zip"
  name "Lointain"
  desc "Minimal, keyboard-first Chromium browser for macOS"
  homepage "https://lointain.pages.dev/"

  livecheck do
    url :url
    strategy :github_latest
  end

  auto_updates true
  depends_on arch: :arm64
  depends_on macos: ">= :sonoma"

  app "Lointain.app"
  binary "#{appdir}/Lointain.app/Contents/MacOS/lointain"

  # Ad-hoc signed builds carry macOS quarantine unless stripped on install.
  postflight do
    system_command "/usr/bin/xattr",
                   args: ["-dr", "com.apple.quarantine", "#{appdir}/Lointain.app"],
                   sudo: false
  end

  zap trash: [
    "~/Library/Application Support/Lointain",
    "~/Library/Caches/Lointain",
    "~/Library/Preferences/app.lointain.browser.plist",
  ]
end
