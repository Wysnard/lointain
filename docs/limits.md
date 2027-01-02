# Honest limits

[← Lointain](../README.md)

Lointain is early software with deliberate trade-offs. Here is what does not work today:

- **macOS on Apple Silicon only.** Windows and Linux would need native window glue in `crates/engine`. The Homebrew cask targets macOS Sonoma (14) or later.
- **Liquid Glass needs macOS 26.** Frame translucency uses `NSGlassEffectView` on macOS 26 and falls back to popover material on earlier macOS versions (unverified live there).
- **No DRM or proprietary codecs.** Stock CEF builds omit Widevine DRM (Netflix, Disney+) and H.264/AAC (VP9 and AV1 play fine).
- **Chrome Web Store extensions are added in the first Space.** From there they reach every Space, with the same switches and site access: a new one the next time Lointain starts, a change right away. Each Space signs in to them separately. One you add from the store while in another Space stays that Space's own, with its own switch and site access, and is not listed or docked. An update that asks for more permissions may leave an extension off in your other Spaces. Extensions other software installs for Chrome on the whole Mac arrive in your other Spaces switched off.
- **Extension popups use Lointain's panel.** Lointain loads popups in its own floating window anchored to the page and routes `chrome.tabs.query` to the page underneath. Extensions relying strictly on Chrome's `activeTab` grant (without host permissions), `chrome.action.openPopup()`, badge text, or background-only click handlers (with no popup/side panel/options page) have limited support. Bitwarden works in the popup panel; uBlock Origin Lite and 1Password have not been tried there yet. Extension popups do not open in Private browsing, because Chromium would run them with your normal profile's logins rather than the private session.
- **Extensions that need a Mac app** find it only if the app was set up for Chrome, Edge, Brave, Vivaldi, Arc or Chromium on this Mac. An app may still refuse a browser it does not know: 1Password's app has not been tried.
- **Ad-hoc signing and Keychain.** Release and ad-hoc builds use Chromium's mock keychain (a fixed key, so data at rest is not protected by your login Keychain) so macOS does not prompt on every rebuild. Signing with your own Apple Development certificate (`scripts/bundle.sh`) uses your login Keychain instead. Touch ID passkeys stored on this Mac do not work yet because Chromium requires a signed keychain access group. Passwords and hardware security keys work normally.
- **Favicons** come from `/favicon.ico` because Chrome-style CEF does not expose page `<link rel="icon">` tags. Sites without one show a clean letter mark.
- **Downloads** save straight to your configured folder with no save dialog (`name (1).ext` on collision). Lointain closes Chromium's own download bubble by its English title, so it may still show on non-English macOS.
- **Crash reports** are offered when macOS wrote a crash file for Lointain, or Lointain noted the failure itself. If it freezes and you force quit it, or it crashes before its window opens, nothing is offered.
- **Sleeping tabs** detect playing `<video>`/`<audio>` elements and modified form fields (inputs, textareas, checkboxes, radios, selects, and `contenteditable` composers, including open shadow roots). They cannot see cross-origin iframe players, Web Audio, closed shadow roots, or in-flight background requests. Right-click a tab and choose **Keep awake** to exempt it for the session, or set `[tabs] sleep_after = 0` and `[tabs] max_awake = 0` (the default) to turn automatic sleeping off.
- **Sign-in popups** open in their own small window when a page calls `window.open` with a size. Real Google or GitHub sign-in flows remain untried.
- **Tab dragging and Spaces.** You cannot tear a tab out into a new window, drag tabs while the sidebar is hidden, or drag Spaces yet. Custom engines for the bar's search picker are not configurable in `config.toml` yet.
- **Ask your agent runs Claude Code or Codex**, one task at a time in a Space, for at most 15 minutes of work. It cannot use a drop-down, a file picker or a date field, or read inside frames. An API key kept in Claude Code's `settings.json` `env` block is not carried into a run. Codex needs version 0.180 or later: its switch for “these tools only” is experimental, and Lointain gives it no task unless it says the switch is on. A connected ChatGPT account is a preview of OpenAI's, for ChatGPT Plus and Pro, one account at a time. Its model can't be chosen in Lointain, and hooks that a company manages for Codex on your Mac still run.
- **No sync and no mod store yet.**

## Roadmap (not built yet)

- **Other agents from the bar.** OpenCode, as Claude Code and Codex work today.
