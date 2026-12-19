cask "lointain" do
  version "0.2.1"
  sha256 "4945e71d492dd393eef19179c370eef8407c9badb8b031d7c6bde696212cd2aa"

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
