# Lointain

A Chromium browser for macOS with an Arc-style sidebar. Rune draws the whole window (sidebar, spaces, command bar). Real Chromium renders the pages, through CEF in Chrome style, so Chrome extensions work.

Press **⌘T** anywhere and a command bar springs in over the page. Type three letters, and the tab, site, search or command you want is on top. Press Enter.

## Run it

```sh
scripts/run.sh            # build, bundle into dist/Lointain.app, launch
scripts/run.sh --release  # the same, optimized
scripts/install.sh        # release build copied to /Applications
```

Once installed, pick Lointain in System Settings > Desktop & Dock > Default web browser, and links from other apps open as new tabs.

The first build downloads the CEF binary distribution (about 300 MB) into `cef-cache/`. It needs macOS on Apple silicon and the Rust toolchain pinned in `rust-toolchain.toml`.

Other scripts:

| Script | What it does |
|---|---|
| `scripts/bundle.sh [--release]` | Builds and signs `dist/Lointain.app` (with your Apple Development certificate if you have one, else ad hoc) without launching it |
| `scripts/live.sh [url]` | Launches the bundle, muted, against a scratch config in `target/live-home`. Your real config is never touched |
| `scripts/check-live.sh` | Runs the real app through the main flow and checks each step from its log (see Checks) |
| `scripts/snapshots.sh [dir]` | Renders every UI scene headlessly to PNG (no Chromium) |
| `scripts/shot.sh out.png` | Screenshots only Lointain's own windows, page included |

## Keys

| Key | Does |
|---|---|
| ⌘T | Command bar: tabs, history, commands, mods, a URL or a search. ⌘K is left to the page, for sites with their own palette |
| ⌘L | Edit the current address in the bar |
| ⌘F | Find in page: Enter next, ⇧Enter previous, Esc clears |
| ⌘↵ in the bar | Open the choice in a new tab |
| ⌘W / ⇧⌘T | Close tab / reopen the last closed one |
| ⌘1…⌘9 | Go to tab n |
| ⌃Tab / ⌃⇧Tab | Next / previous tab |
| ⌥⌘↓ / ⌥⌘↑ | Next / previous tab |
| ⌥⇧⌘↓ / ⌥⇧⌘↑ | Move the tab down / up (also *Move tab* in the bar) |
| ⌥⌘→ / ⌥⌘← | Next / previous space (*Delete this space* in the bar removes one) |
| ⌘S | Show or hide the sidebar (it slides; the page follows) |
| ⌘R, ⌘[, ⌘] | Reload, back, forward |
| ⇧⌘C | Copy the page URL |

## Make it yours

Everything lives in `~/Library/Application Support/Lointain/`. Save a file and the browser picks it up at once, with no restart (the `extensions` list waits for the next launch). If a file has a mistake, Lointain keeps the last good version and tells you what's wrong in the sidebar.

```
config.toml          settings (every key optional, commented)
themes/my-theme.toml a theme of your own, starting from `extends = "dusk"`
mods/*.luau          commands for the command bar
README.md            a short guide to these files (the full reference is this README)
Profile/             Chromium's profile: cookies, extensions, cache
```

### config.toml

| Key | Default | Meaning |
|---|---|---|
| `theme` | `"dusk"` | A bundled theme (`dusk`, `paper`, `moss`, `ember`) or a file name in `themes/` |
| `theme_cycle` | all four | What *Switch theme* steps through |
| `extensions` | `[]` | Unpacked extension folders to load (`~` and relative paths work). These apply at the next launch |
| `spaces` | `["Personal", "Work"]` | The spaces made on first run |
| `restore_session` | `true` | Bring back tabs and spaces at start |
| `[search] name, url` | DuckDuckGo | Search engine; `{}` is replaced by the words |
| `[sidebar] visible` | `true` | Whether the sidebar shows at start |
| `[mods] enabled` | `true` | Load `mods/*.luau` |

### Themes

Type a theme's name in the command bar ("moss", "theme paper") to switch to it. Your choice is saved to `theme = …` in config.toml, and nothing else in the file changes. *Switch theme* steps through `theme_cycle`.

A theme is a TOML file of design tokens. `extends = "<theme>"` starts from another theme, and you only write the keys you change.

| Table | Keys |
|---|---|
| top level | `name`, `appearance` (`dark` or `light`), `spaces` (the colour for each space, in order) |
| `[colors]` | `frame` (window background), `tint` (0–1: how much of the space colour the frame takes on), `surface`, `ink` (text), `muted`, `line`, `accent` (the command bar's icon, selected row, caret and focus rings), `page` (behind a loading page), `scrim` (behind the bar). Hex: `#RGB`, `#RRGGBB` or `#RRGGBBAA` |
| `[radius]` | `page`, `control`, `bar` (points) |
| `[layout]` | `sidebar_width`, `gutter`, `row_height`, `bar_width` |
| `[motion]` | `bar`, `sidebar` (seconds) |
| `[effects]` | `bar_blur` (system blur behind the bar) |
| `[font]` | `family` (empty means the system font), `size` |

### Mods (Luau)

Each `.luau` file in `mods/` runs in its own sandbox. It has no file, OS or network access, a 16 MB memory limit, and a 250 ms time limit per call. Commands registered there show up in the command bar beside the built-in commands.

```lua
lointain.command({ id = "random", title = "Random Wikipedia article", keywords = "wiki" }, function()
  lointain.open("https://en.wikipedia.org/wiki/Special:Random")
end)
```

| Function | Does |
|---|---|
| `lointain.command({id, title, keywords?}, fn)` | Adds a command to the bar |
| `lointain.open(url)` | Opens a new tab |
| `lointain.search(words)` | Searches with the configured engine |
| `lointain.run(action)` | Runs a built-in command: `tab.close`, `tab.pin`, `page.reload`, `page.back`, `page.forward`, `page.copy_url`, `space.new`, `space.next`, `space.prev`, `sidebar.toggle`, `theme.next`, `theme.reload`, `config.open`, `extensions.load`, `extensions.manage`, `history.open`, `downloads.open`, `chromium.settings` |
| `lointain.notify(text)` | Shows a note in the sidebar |
| `lointain.tabs()` | The tabs of the current space: `{title, url, active}` |
| `lointain.space()` | The current space's name |
| `lointain.version` | `"0.1"` |

`mods/examples.luau` holds two working examples and two more, commented out, to copy from.

### Extensions

Unpacked extensions load from `extensions` in config.toml, or for one run from `LOINTAIN_EXTENSIONS=/path/a:/path/b`. `chrome://extensions` also works in a tab. `defaults/extensions/lointain-hello` is a tiny test extension: it puts a "✓ extension running" pill on every page.

## Checks

```sh
cargo test                              # core model, ranking, config, themes, session, mods
scripts/bundle.sh && scripts/check-live.sh
```

`check-live.sh` launches the real bundled app, muted, with a scratch profile. It drives the app with `LOINTAIN_POKE`, a test hook that runs the same code paths a key press does, because macOS won't let scripts send keystrokes. Each step is checked from the log. The checks:

- a page loads
- the bar reaches its first UI turn under 100 ms after the key (not a presented frame), finds the tab and keeps a search row
- the test extension's content script runs, and its marker is absent with no extension (the control)
- navigate, then back
- a typed domain opens a new tab
- tabs come back after quit and relaunch
- a theme typo keeps the last good theme

`verify/ledger.tsv` records the model and ranking properties. Each one has been shown to catch a planted defect.

## What does not work (honest limits)

- **macOS only.** Windows and Linux would need their own window glue in `crates/engine` (`mac.rs`).
- **No DRM.** Netflix, Disney+ and other Widevine sites won't play. CEF ships without Widevine.
- **H.264 and AAC video do not play.** Stock CEF builds leave out proprietary codecs (`MediaSource.isTypeSupported` is false for both; VP9 and AV1 play), so sites that only serve MP4 fail.
- **Chrome Web Store installs are unverified.** Unpacked extensions are tested. Installing from the store page may or may not work.
- **Keychain and signing.** `scripts/bundle.sh` signs with your Apple Development certificate when you have one, so macOS sees the same app after every rebuild: answer "Always Allow" to the "Chromium Safe Storage" prompt once and cookies stay under your login keychain. Without a certificate the build is ad-hoc signed, which changes every rebuild, so that build keeps cookies with Chromium's mock keychain instead (a fixed key), however it is opened (`run.sh`, Finder or the `install.sh` copy), rather than leaving pages waiting on a prompt. `LOINTAIN_SIGN=<identity or ->` and `LOINTAIN_MOCK_KEYCHAIN=0|1` override either choice.
- **Favicons** come from the site's `/favicon.ico`, because Chrome-style CEF doesn't report the page's own icon links. Sites without one show a letter.
- **Shortcuts are fixed.** There is no `keys.toml` yet; the keys above are the only ones.
- **No extension toolbar.** Content scripts and background pages run. Each extension's popup (or options page) opens as a tab from the bar: type its name, *Open Bitwarden*. uBlock Origin Lite loads and blocks ads and trackers. Its popup, opened as a tab, cannot see the page you were on, so per-site switches don't work; a password manager's "fill this page" from its popup meets the same wall. No password manager has been tried yet.
- **Sign-in popups** (a page's `window.open` with a size) open as their own small window and keep their link to the page, so they can report back and close; other new windows open as tabs. No real Google or GitHub sign-in has been tried yet.
- Spaces can't be renamed from the app yet. *Delete this space* removes one; ⇧⌘T brings its tabs back.
- **Passkeys stored on this Mac (Touch ID) don't work**: Chromium needs a keychain access group the build is not signed with. Passwords and security keys are unaffected; a phone's passkey is untried.
- No sync, no agent bridge, no mod store yet.

## Chromium updates and what it talks to

- **Updates come with a rebuild.** Chromium is pinned by the `cef` crate version in the workspace `Cargo.toml` (`=158.1.0` now). To take a security update, raise that pin to the newer `cef` release and run `scripts/install.sh` again. Lointain does not update itself.
- **Chromium's stock services stay on**, as in Chrome: Safe Browsing checks, component updates (certificate revocation lists, Safe Browsing lists and similar data files), field-trial settings ("Variations") and optimization hints. These talk to Google's servers. Google sign-in and sync are off: the build has no Google API keys.
- No remote debugging port is opened.

## Layout

```
crates/core    the browser model, command ranking, themes, config, session (no UI, no Chromium)
crates/engine  CEF: start-up, the message pump, one Chromium window per tab placed over the page card
crates/app     the Rune app: sidebar, command bar window, themes, mods, files, session saving
defaults/      bundled themes, config, example mods, the test extension
```

## License

MIT. See `LICENSE`.
