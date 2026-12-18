# Lointain

**A keyboard-first browser for macOS.** One command bar runs everything, every Space keeps its own logins, and real Chromium draws the web.

[Website](https://lointain.pages.dev/) · [Install](#install) · [Why Lointain](#why-lointain) · [CLI & Agents](#cli-and-agent-runs) · [Shortcuts](#keyboard-shortcuts) · [Customize](#make-it-yours) · [Honest limits](#honest-limits)

![Lointain Air command bar over a page, drawn by lointain-ui](docs/images/hero-command-bar.png)

[Rune](https://github.com/anomalyco/rune) draws the browser frame in Rust, and real Chromium (CEF) renders every page. You get an Arc-inspired sidebar with less clutter, one command bar that replaces hunting through menus, and per-commit frame budgets so scrolling stays smooth.

---

## Install

Requires **macOS on Apple Silicon**. Frame translucency uses macOS 26 Liquid Glass and falls back on earlier macOS versions.

### Build and run from source (available today)

Lointain has not cut its first GitHub Release yet. Building from source needs Rust via `rustup` (uses the toolchain pinned in `rust-toolchain.toml`), **CMake**, and **Ninja** (`brew install cmake ninja`). The first build downloads the CEF binary distribution (~300 MB) into `/Users/Shared/lointain/cef-cache` (shared across checkouts) and takes a few minutes.

Clone the repo and launch an isolated dev build:

```sh
git clone https://github.com/Wysnard/lointain.git
cd lointain
scripts/run.sh
```

The dev build keeps its config and socket in `~/Library/Application Support/Lointain-Dev`, so pass that folder when using the CLI against it: `LOINTAIN_HOME="$HOME/Library/Application Support/Lointain-Dev" dist/Lointain.app/Contents/MacOS/lointain status`.

Or build a release copy and install it to `/Applications/Lointain.app` (this uses `~/Library/Application Support/Lointain/`, matching every CLI and config path below; in-app Sparkle updates start once the first release is published):

```sh
scripts/install.sh
```

To put the `lointain` CLI on your `PATH`, run `/Applications/Lointain.app/Contents/MacOS/lointain install-cli` (links into `~/.local/bin` by default).

### Homebrew (once `v0.1.0` is published)

A Homebrew cask (`Casks/lointain.rb`, requires **macOS Sonoma 14 or later**) and EdDSA-verified Sparkle 2 updates ship with tagged releases. Once `v0.1.0` lands:

```sh
brew tap Wysnard/lointain https://github.com/Wysnard/lointain
brew install --cask lointain
```

The cask strips macOS quarantine and links the `lointain` CLI automatically. Update later with `brew upgrade --cask lointain` or in-app via **⌘T → Check for updates**.

**Switching from Arc, Chrome, Brave, Safari, or Firefox?** The welcome flow imports bookmarks and recent history. Later, **Settings → General** imports bookmark folders (Safari needs Full Disk Access, or a bookmarks file).

---

## Why Lointain

### One command bar for everything (`⌘T`)

Press **⌘T** anywhere and type a few letters. The bar ranks your open tabs, kept links, history, web search, extensions, Luau mods, and **65 built-in commands** as you type.

- **Smart ranking and inline completion.** Queries without a strong tab or command match put web search first, with live search suggestions underneath (never fetched in private browsing). Typing the start of a visited host (`gi` → `github.com`) completes inline: press **→** to accept, or **Enter** to open it at once.
- **Fast keyboard navigation.** Move through results with **↓ / ↑** or **Tab / ⇧Tab**. Press **→** on a Space, command, or empty bar to open its follow-up options. Pick another search engine (Google, Kagi, Wikipedia, GitHub, or DuckDuckGo) or search directly in a **Split** or **Private** tab. You can also move tabs, preview Space colours and glass levels live, pick a split partner, or manage extensions without touching the mouse. **Esc** steps back one level or closes the bar.
- **Quiet by default.** The bar keeps a calm ink wash for ordinary results. It reserves colour (rose) for destructive confirmations like *Delete space* and *End private*. **⌘K** stays free for web apps with their own palette.

### Spaces with their own logins

Every Space is its own Chromium profile with separate cookies, logins, site storage, saved passwords, autofill, and site permissions. Sign into GitHub in **Work** while **Personal** stays signed out, or signed into another account.

- **Switch Spaces your way.** Swipe sideways with two fingers on the sidebar, press **⌥⌘← / ⌥⌘→**, or click the Space dots at the bottom.
- **Reloads on move, asks if busy.** Moving a tab to another Space reloads it under that Space's logins. If the page is busy (in a call, playing media, downloading, or holding text you typed), Lointain asks before reloading. On a sign-in page, if another open Space already holds cookies for that site, a quiet note offers **Open there**.
- **Rename, archive, or reset.** Rename Spaces inline, or archive finished projects out of sight while keeping their URLs, pins, kept links, and folders. You can also reset a Space to sign out of every site in one step.

### Private Night (`⇧⌘N`)

Press **⇧⌘N** (or **⇧⌘↵** on any bar result) to enter Private Night. The window switches to a solid dark frame (`#0B0A10`) with a lavender Private badge so you always know where you are.

- **Isolated in-memory session.** Private tabs share one throwaway cookie jar and never write to History, suggestions, or your saved session.
- **One click to clear.** Close the last private tab, click **End**, or quit Lointain to discard every private cookie and tab.

![Lointain Private Night start screen with dark frame and isolated session](docs/images/private-night.png)

### Folders for your tasks, and for agents

A Space is a context. Inside it, folders are the single way to group tabs.

- **Kept vs. regular folders.** **Kept folders** hold links that stay, like bookmarks. **Regular folders** hold live tabs for a task you are working on now. Drag a regular folder into Kept to save every tab, or let it go when you are done.
- **Whole-folder actions.** Right-click a folder or invoke it from **⌘T** to colour it, close its tabs, split two of them, duplicate it, archive it, or search inside it.
- **Agent folders.** Agents can open a scoped regular folder via the CLI and load tabs out of your way without stealing focus. When the run finishes, the folder waits in your sidebar and **⌘T** for you to **Keep** or **Let go**.

### Split view, Link Preview, and Sleeping tabs

- **Split view (`⌥⌘T`).** Open a new tab beside the current page, pair two tabs with **Split with…**, or drag a tab onto any page edge. Flip between side-by-side and stacked with **⌥⌘\\**, and adjust the split from the hover controls beside the divider. A split pair counts as one slot in **⌘1–9**: press the same number again to jump to the other side.
- **Link Preview.** **Shift-click** any link, click an outbound link from a pinned tab, or choose **Preview link** to read in a floating card over your tab. Links opened from other macOS apps land in a standalone lightweight window so they stay out of your workspace until you promote them.
- **Sleeping tabs.** Tabs left out of view for two hours (configurable in Settings or `config.toml`) release their Chromium page while keeping their row and last snapshot. Active tabs, split partners, media, calls, downloads, private tabs, running agent folders, and forms with text you typed never sleep.

### Native settings, history, and extensions

Lointain draws its own chrome pages in Rune instead of burying you in Chromium's menus.

- **Native Settings (`⌘,`).** Opens as a regular tab (and works in split view) without spawning a Chromium page. Edits `config.toml` and `keys.toml` in place while keeping your comments, formatting, and dotfiles symlinks intact.
- **Native History (`⌘Y`).** A searchable timeline grouped by date or website. Filter by range, click to open, or drag any visit straight onto a Space dot or kept folder.
- **One extension manager.** **Settings → Extensions** is the sole place to manage extensions (`chrome://extensions` and `chrome://extensions/shortcuts` route directly there). Toggle extensions, adjust per-site access, inspect shortcuts, load unpacked folders with no restart, or install from the Chrome Web Store ("Add to Lointain"). Pin extensions to the sidebar dock and open them as floating popups over the page or as full tabs.

![Native Settings in Lointain Air with live preview, Space colour swatches, and Extensions dock](docs/images/settings.png)

![Native History timeline in Lointain showing Folders and kept links in the sidebar](docs/images/history.png)

### Daily browsing tools

- **Flexible sidebar.** Hide the sidebar with **⌘S** and pause at the window edge to peek. Place it on the left or right, hover inactive tabs for snapshots, and **⌘-click / ⇧-click** to multi-select tabs.
- **Downloads and PDFs.** Drag finished files straight out of the Downloads drawer. Preview web and local PDFs inside a tab with find, zoom, and print.
- **Page controls and import.** Mute tabs or entire sites, and inspect zoom and site permissions from the address bar. Cycle tabs with **⌃Tab**, or import bookmarks and history from **Chrome, Arc, Brave, Safari, and Firefox** in the welcome flow (and bookmark folders later in Settings).

---

## CLI and agent runs

The `lointain` CLI controls the running browser over a local Unix socket (`0600`, current user only) and also runs standalone headless Chromium sessions (`--headless` or `--session <name>`).

```sh
# Control the live browser
lointain status
lointain tabs --all
lointain open https://example.com --space Work
lointain spaces list
lointain config set tabs.sleep_after 240

# Automate a page (live tab, or add --headless / --session work)
lointain snapshot --interactive
lointain click @e3
lointain type "input[name=q]" "rust rune" --submit
lointain eval "document.title"
lointain screenshot --out page.png
```

### Scoped folders for agents

Give an agent its own folder so it can open and inspect tabs without disturbing your active tab:

```sh
lointain folders new "Flight research" --agent claude   # prints the folder id and run token
(
  export LOINTAIN_RUN_TOKEN=<token>                     # prefer env var over --token
  lointain folders open https://example.com             # opens inside the folder, out of view
  lointain eval document.title --tab <id>               # page commands work on the run's tabs
  lointain folders done                                 # hands the folder back (or `stop`)
)
lointain folders keep "Flight research"                 # you decide: keep or release
```

**What the run token is, and is not:**
- The token is 256 random bits kept in memory only. It stops working when the run ends, you keep or release the folder, or Lointain quits.
- With a token, commands can touch only that run's folder and the tabs it opened. Lointain refuses any other folder, tab, or command.
- It is a guardrail for cooperating agents, not an OS sandbox. Any process running as your macOS user can call the CLI without a token, and an agent's tabs share the Space's cookies. Run untrusted agents as another user, or not at all.

<details>
<summary><strong>CLI command reference (pass <code>--json</code> to any command for structured output)</strong></summary>

| Group | Commands |
|---|---|
| **Tabs & navigation** | `launch [urls]`, `status`, `tabs [--all \| --space NAME]`, `open <url> [--space NAME] [--private] [--background]`, `focus <id>`, `close [id]`, `action [id \| --list]` |
| **Page automation** | `goto <url>`, `snapshot [--interactive]`, `click <@ref\|css>`, `type <@ref\|css> <text> [--clear] [--submit]`, `press <key>`, `scroll <dir>`, `eval <js>`, `text [selector]`, `screenshot [--out FILE] [--full-page]`, `wait ...` |
| **Spaces & jars** | `spaces list`, `new <name>`, `switch <name>`, `delete <name> --yes`, `reset <name> --yes`, `jars`, `jars forget <id> --yes` |
| **Folders & agents** | `folders list`, `new <name> [--agent NAME] [--kept]`, `open <url>`, `tabs`, `done`, `stop`, `keep`, `release`, `close`, `let-go`, `duplicate`, `split`, `archive`, `archived`, `restore`, `forget`, `color` |
| **Config & themes** | `config path\|show\|list\|get\|set\|reset`, `keys path\|list\|get\|set\|unbind\|reset`, `theme show\|transparency\|scheme\|private-look\|space-color` |
| **Extensions & mods** | `extensions list\|add\|remove\|pin\|unpin\|info\|enable\|disable\|access\|shortcuts\|reload\|update\|uninstall --yes`, `mods list\|path\|enable\|disable` |
| **Headless sessions** | `--headless` with a URL runs once and exits; other page commands with `--headless` start a background session named `default` (stop with `lointain session stop default`), or name one with `--session <name>` (`session list\|stop\|stop-all`) |

</details>

---

## Performance

The Rune UI shares the main thread with Chromium's browser work and input. The pre-commit hook runs headless replay tests and `perf_gate` on every commit touching `crates/`. The pre-push hook reminds you to run the live scroll and video smoothness audit (`scripts/perf-audit.sh`), or blocks on it when `LOINTAIN_PUSH_AUDIT=1`:

| Metric | Budget | What it guards |
|---|---|---|
| Idle redraws | **0** | Zero UI redraws or Chromium calls while you only read |
| Frame `poll` | **< 0.5 ms** | UI share of a 16.6 ms (60 fps) frame on average |
| 200-tab redraw | **< 1.3 ms** | Full view and layout redraw with 200 tabs open |

---

## Keyboard shortcuts

Every shortcut can be rebound or cleared in **Settings → Shortcuts (`⌘,`)** or `keys.toml`. The command bar displays your current binding next to each command.

| Key | Action |
|---|---|
| `⌘T` | Open command bar (`⌘K` stays free for web apps) |
| `⌘L` | Edit the current address in the command bar |
| `Tab` / `⇧Tab`, `→` | In the bar: cycle results / accept completion or open follow-up options |
| `⌘↵` / `⇧⌘↵` | In the bar: open result in a new tab / open result in Private Night |
| `⌘F` | Find in page (`Enter` next, `⇧Enter` previous, `Esc` clear) |
| `⌘W` / `⇧⌘T` | Close tab / reopen last closed tab |
| `⌘1`…`⌘8`, `⌘9` | Jump to tab *n* (`⌘9` jumps to the last tab. A split counts as one, press again for its other side) |
| `⌃Tab` / `⌃⇧Tab`, `⌥⌘↓` / `⌥⌘↑` | Next / previous tab |
| `⌥⇧⌘↓` / `⌥⇧⌘↑` | Move tab down / up |
| `⌥⌘→` / `⌥⌘←` | Next / previous Space (or two-finger swipe on the sidebar) |
| `⌘N` / `⇧⌘N` | New Space / toggle Private browsing |
| `⌥⌘T` / `⌥⌘\` | New tab in a split / toggle side-by-side vs. stacked split |
| `⌘S` | Show or hide sidebar (pause at window edge to peek) |
| `⌘,` / `⌘Y` | Open Settings (`lointain://settings`) / History (`lointain://history`) |
| `⌘R`, `⌘[`, `⌘]` | Reload, back, forward |
| `⌘=` / `⌘-` / `⌘0` | Zoom in / out / reset |
| `⇧⌘C` | Copy current page URL |
| `⌃⌘.` | Dismiss toast notification (`Esc` when sidebar has focus) |

---

## Make it yours

Configuration lives as plain text in `~/Library/Application Support/Lointain/`. Save a file and Lointain applies it immediately with no restart (only `extensions` startup folders wait for the next launch). If a file has a syntax error, Lointain keeps the last good version and shows what went wrong in the sidebar.

```text
config.toml          all settings (optional, comment-preserving)
keys.toml            keyboard shortcuts: rebind or free any command
mods/*.luau          sandboxed Luau commands for the command bar
Profile/             Chromium profiles: Default (first Space), Jar-N (other Spaces), jars.json
```

<details>
<summary><strong>All <code>config.toml</code> settings (26 keys)</strong></summary>

| Key | Default | Meaning |
|---|---|---|
| `transparency` | `"medium"` | Desktop glass blur on the window frame: `"none"`, `"low"`, `"medium"`, `"high"`. Pages stay solid. |
| `spaces` | `["Personal", "Work"]` | Spaces created on first run. |
| `restore_session` | `true` | Restore spaces, tabs, splits, and folders at launch. |
| `home` | `""` | Optional URL opened in a new tab (empty opens the command bar). |
| `icon_labels` | `false` | Show short text captions on icon pickers in Settings and Welcome. |
| `extensions` | `[]` | Unpacked Chrome extension folders loaded at startup (applies on next launch). |
| `[search] name, url` | DuckDuckGo | Default search engine (`{}` becomes your query). |
| `[search] suggest` | engine default | OpenSearch JSON suggestions (`auto`, `false`/`""`, or custom URL with `{}`). Built-in for DuckDuckGo, Google, and Kagi, and off in private browsing. |
| `[sidebar] visible` | `true` | Show the sidebar at launch. |
| `[sidebar] side` | `"left"` | Place the sidebar on the `"left"` or `"right"` edge. |
| `[sidebar] swipe_spaces` | `true` | Two-finger sideways trackpad swipe on the sidebar switches Spaces. |
| `[sidebar] extensions` | `true` | Show installed extensions in the dock above the Spaces bar. |
| `[sidebar] extension_open` | `"popover"` | Open extensions in a floating `"popover"` over the page or a full `"tab"`. |
| `[sidebar] popup` | `"right"` | Corner for extension popups: `"right"` or `"left"`. |
| `[sidebar] pinned_extensions` | `[]` | Extension IDs kept in the dock, in order (empty shows all with a page). |
| `[tabs] sleep_after` | `120` | Minutes out of view before a tab sleeps (`0` disables sleeping). |
| `[pages] scheme` | `"system"` | Page and popup colour scheme: `"system"`, `"light"`, `"dark"`, or `"theme"`. |
| `[private] look` | `"night"` | Private browsing frame: `"night"` (solid dark `#0B0A10`) or `"theme"` (Air light). |
| `[downloads] folder` | `"~/Downloads"` | Folder where downloads save directly with no dialog. |
| `[downloads] sidebar` | `true` | Show active and recent download cards in the sidebar. |
| `[downloads] preview_pdfs` | `true` | Preview finished PDF downloads and local PDF paths in a Lointain tab. |
| `[mods] enabled` | `true` | Load `mods/*.luau` into the command bar. |
| `[ai] provider` | `""` | Linked AI provider: `"none"` (or `""`), `"openrouter"`, `"chatgpt"`, or `"ollama"`. Secrets never go in `config.toml`: macOS Keychain on builds signed with your certificate, or a `0600` `auth.json` in the config folder on ad-hoc builds (source builds without a certificate, and releases). |
| `[ai] model` | `""` | Optional model identifier for the linked AI provider. |
| `[ai] endpoint` | `""` | Optional local endpoint URL (for example `http://127.0.0.1:11434` for Ollama). |

Lointain saves window size and position in `window.json` beside these files and fits the frame to your connected displays on launch.

</details>

<details>
<summary><strong><code>keys.toml</code> syntax and bindable commands</strong></summary>

Each line maps a command name to one chord, a list of chords, or `""` to unbind it so the web page receives the key:

```toml
"sidebar.toggle" = ""                  # let web apps use ⌘S for Save
"bar.open" = ["cmd+t", "cmd+k"]
"page.dev_tools" = "cmd+alt+i"
"extension.popup" = "cmd+shift+e"      # open the first extension's popup
```

Modifiers are `cmd`, `ctrl`, `alt` (or `opt`), and `shift`. Every chord needs `cmd`, `ctrl`, or `alt` (function keys `f1`–`f20` can stand alone), so plain typing stays free. Chords match exact modifiers (`⇧⌘1` passes through to the page).

Run `lointain keys list` to see every bindable command and its current key. Default shortcuts cover the command bar (`bar.open`, `bar.edit`, `find.open`) and tabs or splits (`tab.close`, `tab.reopen`, `tab.next`, `tab.prev`, `tab.move_up`, `tab.move_down`, `tab.1`…`tab.9`, `split.new_tab`, `split.flip`). Space, chrome, and page defaults include `space.next`, `space.prev`, `space.new`, `private.open`, `sidebar.toggle`, `settings.open`, `history.open`, `toast.dismiss`, `page.reload`, `page.back`, `page.forward`, `page.copy_url`, `page.zoom_in`, `page.zoom_out`, and `page.zoom_reset`. Unbound actions include `extension.popup`, `keys.open`, `page.print`, `page.dev_tools`, `tab.pin`, `space.delete`, `private.end`, `appearance.open`, `config.open`, `downloads.open`, `extensions.manage`, `extensions.load`, `chromium.settings`, `split.focus_other`, and `app.quit`.

</details>

<details>
<summary><strong>Luau mods (<code>mods/*.luau</code>)</strong></summary>

Each `.luau` file in `mods/` runs in an isolated sandbox with no file, OS, or network access. Each call gets a 16 MB memory limit and a 250 ms time limit. Commands registered there appear in **⌘T** alongside built-in commands:

```lua
lointain.command({ id = "random", title = "Random Wikipedia article", keywords = "wiki" }, function()
  lointain.open("https://en.wikipedia.org/wiki/Special:Random")
end)
```

| Function | Does |
|---|---|
| `lointain.command({id, title, keywords?}, fn)` | Registers a command in the bar |
| `lointain.open(url)` | Opens a new tab |
| `lointain.search(words)` | Searches with your configured engine |
| `lointain.run(action)` | Runs a built-in command (`tab.close`, `tab.pin`, `page.reload`, `space.new`, `sidebar.toggle`, `appearance.open`, `history.open`, `downloads.open`, and more) |
| `lointain.notify(text)` | Shows a toast notification |
| `lointain.tabs()` | Returns current Space tabs: `{title, url, active}` |
| `lointain.space()` | Returns the current Space's name |
| `lointain.version` | `"0.1"` |

See `mods/examples.luau` in your config folder for working examples.

</details>

<details>
<summary><strong>Per-Space logins: reset, archive, delete, and unused jars</strong></summary>

- Disk layout: `Profile/Default` holds the original profile (the first Space), and each other Space gets `Profile/Jar-N`. `Profile/jars.json` maps every Space to its jar so a crash or lost session never mixes them up.
- Resetting a Space: **Reset…** (Space panel, Settings → General → Logins per Space, **⌘T → Reset this space**, or `lointain spaces reset <name> --yes`) clears cookies, site data, saved passwords, autofill, site permissions, and Space-installed extensions. On the first Space, cookies clear immediately and saved passwords/autofill clear on next launch. Its Web Store extensions and shared site storage stay intact.
- Archiving vs. deleting: Archiving keeps a Space's logins until you restore it. Deleting a Space or archive removes its logins.
- Unused jars: Lointain never deletes a Space's logins unless you explicitly delete, reset, or forget them. Orphaned jars stay on disk until you remove them in **Settings → General → Logins per Space**, **⌘T → Forget unused logins…**, or `lointain spaces jars forget <jar> --yes`.
- Upgrading: Upgrading from an older build copies your existing logins into each Space so you stay signed in, and each Space diverges from there.
- Private browsing (`⇧⌘N`): Uses an in-memory throwaway jar. Closing the last private tab, clicking **End**, or quitting wipes its cookies and history.

</details>

---

## Roadmap (not built yet)

- **An agent in the bar.** Reach an AI agent straight from **⌘T** using your linked provider (OpenRouter, ChatGPT, or local Ollama). Ask it to open tabs, read pages, and act in a browser you can watch and take back at any moment.

---

## Honest limits

Lointain is early software with deliberate trade-offs. Here is what does not work today:

- **macOS on Apple Silicon only.** Windows and Linux would need native window glue in `crates/engine`. The Homebrew cask targets macOS Sonoma (14) or later.
- **Liquid Glass needs macOS 26.** Frame translucency uses `NSGlassEffectView` on macOS 26 and falls back to popover material on earlier macOS versions (unverified live there).
- **No DRM or proprietary codecs.** Stock CEF builds omit Widevine DRM (Netflix, Disney+) and H.264/AAC (VP9 and AV1 play fine).
- **Chrome Web Store extensions live in the first Space.** Unpacked extensions in `config.toml` run in every Space. Web Store extensions install into the first Space and appear in **Settings → Extensions**. Installing from the store while in another Space is not yet listed or docked there.
- **Extension popups use Lointain's panel.** Lointain loads popups in its own floating window anchored to the page and routes `chrome.tabs.query` to the page underneath. Extensions relying strictly on Chrome's `activeTab` grant (without host permissions), `chrome.action.openPopup()`, badge text, or background-only click handlers (with no popup/side panel/options page) have limited support. Extensions in Private Night are untested and may not run there.
- **Ad-hoc signing and Keychain.** Release and ad-hoc builds use Chromium's mock keychain so macOS does not prompt for Keychain access on every rebuild. Signing with your own Apple Development certificate (`scripts/bundle.sh`) uses your login Keychain instead. Touch ID passkeys stored on this Mac do not work yet because Chromium requires a signed keychain access group. Passwords and hardware security keys work normally.
- **Favicons** come from `/favicon.ico` because Chrome-style CEF does not expose page `<link rel="icon">` tags. Sites without one show a clean letter mark.
- **Downloads** save straight to your configured folder with no save dialog (`name (1).ext` on collision). Chromium's own download bubble is closed by its English title and may still show on non-English macOS.
- **Sleeping tabs** detect playing `<video>`/`<audio>` elements and modified form fields, but cannot see cross-origin iframe players, Web Audio, shadow-root players, or rich contenteditable editors (text in rich editors is lost on sleep). Set `[tabs] sleep_after = 0` to turn sleeping off.
- **Sign-in popups** open in their own small window when a page calls `window.open` with a size, but real Google or GitHub sign-in flows have not been tried yet.
- **Tab dragging and Spaces.** You cannot yet tear a tab out into a new window, drag tabs while the sidebar is hidden, drag Spaces, or add custom engines to the bar's search target picker in `config.toml`.
- **No sync, no in-bar AI agent, and no mod store yet.**

---

## Development

Debug builds use bundle ID `app.lointain.browser.dev` (`Lointain Dev`), skip Sparkle, and store data in `~/Library/Application Support/Lointain-Dev`. You can run a dev build side by side with an installed release, or override the profile with `LOINTAIN_HOME=...`.

<details>
<summary><strong>Dev scripts and test suite</strong></summary>

| Script | What it does |
|---|---|
| `scripts/run.sh [--release]` | Builds, bundles `dist/Lointain.app`, and launches with an isolated dev profile |
| `scripts/bundle.sh [--release]` | Builds and signs `dist/Lointain.app` without launching it |
| `scripts/live.sh [url]` | Launches the bundle, muted, against a scratch config in `target/live-home` |
| `scripts/check-traces.sh` | Replays recorded Chromium traces against real, hidden Chromium (no focus) |
| `scripts/check-live.sh` | Runs live background checks against real Chromium and AppKit (no focus) |
| `scripts/check-live-focus.sh` | Runs the live checks that require keyboard focus (~25 s) |
| `scripts/perf-audit.sh` | Scrolls a video page in hidden Chromium against `verify/perf-budget.tsv` |
| `scripts/perf-live.sh [secs]` | Same scroll audit through the real app (~15 s, takes focus) |
| `scripts/snapshots.sh [dir]` | Renders every headless UI scene to PNG (no Chromium) |
| `scripts/install-hooks.sh` | Installs git hooks (replay tests + perf gate on commit) |

```sh
cargo test                                    # core model, ranking, config, session, mods, UI flows
cargo test -p lointain --test engine_replay   # headless browser flows against recorded Chromium traces
scripts/bundle.sh && scripts/check-traces.sh  # verify traces still match real hidden Chromium
scripts/bundle.sh && scripts/check-live.sh    # full live background checks
```

`run.sh`, `live.sh`, and `check-live-focus.sh` refuse to launch from an agent shell unless `LOINTAIN_E2E=1` is set so agents never steal focus.

</details>

<details>
<summary><strong>Updates, Chromium services, and release flow</strong></summary>

- App updates: Packaged releases use Sparkle 2 (`appcast.xml`, Ed25519-verified) on GitHub Releases. Merging the `release-please` PR on `main` bumps versions, updates `CHANGELOG.md`, tags `vX.Y.Z`, builds `Lointain.app`, signs `appcast.xml`, and updates `Casks/lointain.rb`.
- Chromium updates: Pinned via `cef = "=158.1.0"` in `Cargo.toml`.
- Stock Chromium services: Safe Browsing, component updates, Variations, and optimization hints stay on as in Chrome. Google sign-in and sync stay off (no Google API keys), and Lointain opens no remote debugging port.

</details>

## Workspace layout

```text
crates/core    Browser model, command ranking, Spaces/jars, config, keys, CLI parser (no UI, no Chromium)
crates/ui      Shared Air design tokens, icons, sidebar, and command bar components (browser + website)
crates/engine  CEF integration, message pump, per-Space profiles, site scripts, macOS AppKit glue
crates/app     Rune UI: sidebar, command bar, split view, Link Preview, Settings, History, CLI IPC, mods
defaults/      Bundled config, keys, Air tokens, example mods, and test extension
site/          The Lointain website (https://lointain.pages.dev/), also built in Rune
```

## License

MIT. See [LICENSE](LICENSE).
