cask "lointain" do
  version "0.7.0"
  sha256 "92759f51ea7b1554629acc1815f8f5da7dc3eace2cae2d12fab0102dae6ac5bd"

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
