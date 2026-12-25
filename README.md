# Lointain

**A keyboard-first browser for macOS.** One command bar runs everything, every Space keeps its own logins, and real Chromium draws the web.

[Website](https://lointain.pages.dev/) · [Why Lointain](#why-lointain) · [Install](#install) · [CLI and agent runs](#cli-and-agent-runs) · [Keyboard shortcuts](#keyboard-shortcuts) · [Make it yours](#make-it-yours) · [Honest limits](#honest-limits)

![Lointain Air start screen in a green Space showing its own logins and the Go anywhere command bar](docs/images/air-start.jpg)

[Rune](https://github.com/anomalyco/rune) draws the browser frame in Rust, and real Chromium (CEF) renders every page. You get an Arc-inspired sidebar with less clutter, one command bar for tabs and commands, and per-commit frame budgets so scrolling stays smooth.

```sh
# macOS Apple Silicon (needs rustup, cmake, ninja): build & install to /Applications
git clone https://github.com/Wysnard/lointain.git && cd lointain && scripts/install.sh
```

Early software: no DRM and no H.264/AAC video yet (see [Honest limits](#honest-limits)). See [Install](#install) for Homebrew and source builds.

## Why Lointain

### One command bar for everything

Press **⌘T** anywhere and type a few letters. The bar ranks your open tabs, kept links, history, web search, extensions, Luau mods, and **62 built-in commands** as you type.

- **Smart ranking and inline completion.** Queries without a strong tab or command match put web search first, with live suggestions underneath (off in private browsing). Pages from your history are ordered by how well they match and by how often and how recently you visited them, so this week's page comes before last year's. A page you pick a few times for the same letters comes first for them; the bar remembers that with your history, clears it with your history, and never learns in private browsing. Several words match in any order, in the title or the address (`booking ortisei`). Typing a visited host (`gi` → `github.com`) completes inline: press **→** to accept or **Enter** to open.
- **Fast keyboard navigation.** Cycle results with **↓ / ↑** or **Tab / ⇧Tab**. Press **→** on a Space, command, or empty bar to open follow-up options: switch search engines, search in a split or private tab, move tabs, or preview Space colours live.
- **Starts where you are.** Before you type, the bar offers what fits this tab (keep, pin, split, copy its link), then your recent tabs. Press **⌘1**…**⌘9** to run a numbered row.
- **Quiet by default.** The bar keeps a calm ink wash for ordinary results and reserves rose for destructive confirmations (*Delete space*, *End private*). **⌘K** stays free for web apps.

### Spaces with their own logins

Every Space is its own Chromium profile with separate cookies, logins, site storage, saved passwords, autofill, and permissions. Stay signed into Work and Personal GitHub side by side.

- **Switch Spaces your way.** Swipe sideways with two fingers on the sidebar, press **⌥⌘← / ⌥⌘→**, or click the Space dots at the bottom.
- **Reloads on move, asks if busy.** Moving a tab reloads it under the destination Space's logins, asking first if the page is in a call, playing media, downloading, or holding typed text. On a sign-in page, a quiet note offers **Open there** if another open Space holds cookies for that site.
- **Tint, rename, let go, or reset.** Give each Space a pastel wash or any `#hex`, rename it inline, let go of finished projects, or reset a Space to sign out of every site in one step.

![Lointain tinted with a custom peach Space colour and the command bar offering Options and Apply](docs/images/space-colour.png)

### Folders for your tasks, and for agents

A Space is a context. Inside it, folders are the single way to group tabs.

- **Kept vs. regular folders.** **Kept folders** hold links that stay, like bookmarks. **Regular folders** hold live tabs for a task you are doing now. Drag a regular folder into Kept to save every tab, or let it go when finished.
- **Whole-folder actions.** Right-click a folder or open it in **⌘T** to colour it, split two of its tabs, duplicate it, close its tabs, or search inside it. **Keep** moves it above the line, and again moves it back. **Ungroup** leaves its tabs loose.
- **Ask your agent.** Type a task in **⌘T** and press **⌥↵**: Lointain runs the [Claude Code](https://code.claude.com/docs/en/setup) you already have, and opens an Agent tab for the conversation. See [Ask your agent](#ask-your-agent).
- **Agent folders.** Agents can also open a scoped regular folder via the CLI without stealing focus. When the run finishes, the folder waits in your sidebar and **⌘T** for you to **Keep** or **Let go**.
- **The shelf.** Folders and Spaces you let go of leave the sidebar whole and wait in **⌘T → Shelf**, in one list with the tabs you closed. Find them by name, tab title, or address; **Enter** restores, **⌘⌫** deletes for good. The Space's right-click menu opens it too. Folders and Spaces stay 30 days, or as long as you choose in Settings → General (`[shelf] keep_days`); closed tabs stay until you quit. A closed page with text typed in it comes back with the text for 10 minutes (the last five).

![Lointain command bar scoped to a folder alongside kept folders and a finished Claude agent folder](docs/images/command-bar.png)

### Ask your agent

Type what you want done in **⌘T** and press **⌥↵** (or click **Ask your agent** under the results). Plain **↵** does what it always did. The Agent tab opens in your current Space. It is a tab like any other: split it with a page to follow the work while you browse.

- **What it uses.** The Claude Code installed on your Mac, signed in as you signed it in (a subscription, a Console account, a key helper, a gateway or a cloud provider; an API key set in a shell reaches it only when Lointain was started from that shell, not from Finder or the Dock). Lointain offers no login and never reads a credential.
- **What it can do.** It works in the current Space, with the accounts you are signed in to there: it can read and act on those pages, and send what it reads to any web address. It gets Lointain's ten browser tools and nothing else: no shell, no files, none of your Claude Code settings, hooks or MCP servers. It is told to ask before it buys, sends, posts or deletes anything; that is an instruction, not a guarantee.
- **What you see.** Follow recent actions, answer questions, or press **Stop**. The agent’s icon marks the web tab the agent last used. Read the full answer, copy it or ask a follow-up in the same conversation. Each request can contain up to 2,000 characters. Closing the Agent tab stops its run.
- **Downloads.** Pages the run works in save nothing. A page it left behind saves again once you click or type in it, or send it somewhere yourself.
- **Not in private browsing.** To switch it off: Settings → General, or `lointain config set agents.ask false`.

Lointain is not made or endorsed by Anthropic.

### Split view, Link Preview, and sleeping tabs

- **Split view.** Press **⌥⌘T** for a split tab, pair two tabs with **Split with…**, or drag a tab onto any page edge. Flip layouts with **⌥⌘\\**, adjust from the hover divider, and press the pair's **⌘1–8** number again to jump between sides.
- **Link Preview.** **Shift-click** any link or click an outbound link from a pinned tab to read in a floating card without adding sidebar clutter. Links opened from other macOS apps land in a standalone lightweight window.
- **Sleeping tabs.** Inactive tabs sleep after two hours (configurable), freeing Chromium memory while keeping their row and last snapshot. An optional `[tabs] max_awake` limit (off by default) can also sleep the oldest idle background tabs beyond a chosen count after 30 s. Active tabs, splits, kept/pinned tabs (for `max_awake`), unread background links, tabs marked **Keep awake**, media, calls, downloads, private tabs, running agent folders, and typed forms never sleep.

![Lointain floating Link Preview card over the browser window](docs/images/link-preview.png)

### Private browsing

Press **⇧⌘N** (or **⇧⌘↵** on any bar result) to open Private browsing. By default it uses the dark Night look (`#0B0A10`) with a lavender badge so you always know where you are.

- **Isolated in-memory session.** Private tabs share one throwaway cookie jar and never write to History, suggestions, or your saved session.
- **Quick to clear.** Close the last private tab, click **End** (with several tabs, click once more to confirm), or quit Lointain to discard every private cookie and tab.

![Lointain Private browsing start screen in the dark Night look](docs/images/private-browsing.jpg)

### Native settings, history, and extensions

Lointain draws its own chrome pages in Rune instead of burying you in Chromium's menus.

- **Native Settings (`⌘,`).** Opens as a regular tab without spawning a Chromium page. Edits `config.toml` and `keys.toml` in place while keeping your comments and dotfiles symlinks intact.
- **Native History (`⌘Y`).** Every visit, searchable, grouped by date or site: a page shows on each day you visited it. Filter by range, click to open, drag onto a Space dot or kept folder, or clear the last hour, day or week and keep older visits. Visits stay a year, or as long as you choose in Settings → General.
- **One extension manager.** **Settings → Extensions** manages your extensions (`chrome://extensions` and `chrome://extensions/shortcuts` route directly there). Toggle site access, load unpacked folders with no restart, install from the Chrome Web Store ("Add to Lointain"), and pin extensions to the sidebar dock.

![Lointain Settings showing the Extensions manager, dock pinning, and sidebar extension dock](docs/images/settings-extensions.png)

### Daily browsing tools

- **Flexible sidebar.** Hide the sidebar with **⌘S** and pause at the window edge to peek. Place it left or right, hover inactive tabs for snapshots, and **⌘-click / ⇧-click** to multi-select tabs.
- **Downloads and PDFs.** Drag finished files straight out of the Downloads drawer, and preview web or local PDFs inside a tab with find, zoom, and print.
- **Page controls and import.** Mute tabs or entire sites, control zoom and site permissions from the address bar, and cycle tabs with **⌃Tab**. Import bookmarks and recent history from **Chrome, Arc, Brave, Safari, and Firefox** in the welcome flow (or bookmark folders later in **Settings → General**; Safari needs Full Disk Access or a bookmarks file).

## Install

Requires **macOS on Apple Silicon**. Frame translucency uses macOS 26 Liquid Glass and falls back on earlier macOS versions.

[Download the latest release](https://github.com/Wysnard/lointain/releases/latest) or build from source. Building requires Rust via `rustup` (uses `rust-toolchain.toml`), **CMake**, and **Ninja** (`brew install cmake ninja`), and takes a few minutes on the first build:

```sh
git clone https://github.com/Wysnard/lointain.git
cd lointain
scripts/install.sh
```

`scripts/install.sh` builds a release copy into `/Applications/Lointain.app` (matching every CLI and config path below). Update later with `git pull && scripts/install.sh`. Add the CLI to your `PATH` with `/Applications/Lointain.app/Contents/MacOS/lointain install-cli`. Pick Lointain in **System Settings → Desktop & Dock → Default web browser** to open links from other apps in Lointain. To try an isolated dev build without touching `/Applications`, run `scripts/run.sh` instead (see [Development](#development)).

Homebrew (requires **macOS Sonoma 14+**) installs the app, strips quarantine, and links the `lointain` CLI:

```sh
brew tap Wysnard/lointain https://github.com/Wysnard/lointain
brew install --cask lointain
```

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

For scripts and agents of your own, without the bar. Give an agent its own folder so it can open and inspect tabs without disturbing your active tab:

```sh
# Create an agent folder (prints folder id and run token)
lointain folders new "Flight research" --agent claude
(
  # Prefer LOINTAIN_RUN_TOKEN over --token
  export LOINTAIN_RUN_TOKEN=<token>
  # Opens inside the folder, out of view
  lointain folders open https://example.com
  # Page commands work only on the run's tabs
  lointain eval document.title --tab <id>
  # Say what you are doing: the folder's row shows it, with the time the run has taken
  lointain folders say "comparing prices for 15 July"
  # Ask one question and wait: the row shows it with two buttons (--yes and --no name them). Prints `yes` or `no`
  answer=$(lointain folders ask "Book the 15 July bed?" --wait 600)
  # Hand the folder back (or `stop`), with one sentence about what you found
  lointain folders done "2 of 3 huts have beds on 15 July."
)
# You decide: keep or let-go
lointain folders keep "Flight research"
```

**What the folder's row shows:**
- While a run goes: a second line and the time since it started. The line is what the agent said with `say`, quoted as its own words; otherwise it comes from what the run's tabs are doing.
- A question: the agent's words and two buttons (by default Yes and No). The buttons come to life a moment and a half after you can see them, so a click or a key already on its way answers nothing; the row says for a few seconds what you answered. The answer goes to the waiting command and nothing else: Lointain enforces no permission from it. `ask` exits 1, with the reason, if the run ends, nobody answers within `--wait` seconds (30 minutes by default, 24 hours at most) or Lointain quits. One question at a time, 100 characters at most (a button's label 24): a longer one is refused, never shown cut.
- After `done` or `stop`: the sentence, with Keep and Let go, until you answer.
- A question you cannot see (the sidebar hidden, the folder scrolled away, or another Space) gets one notice with a Show button, which stays until you see or answer the question, and a dot on its Space. While a question waits, ⌥⌘S starts on the folder that asks, one arrow above its answers. No sound, no system notification.
- Words from an agent are shown on one line or a few, capped in length, with control and direction characters removed, and are never a link.

**What the run token is, and is not:**
- The token is 256 random bits kept in memory only. It stops working when the run ends, you keep or let go of the folder, or Lointain quits.
- With a token, commands can touch only that run's folder and the tabs it opened. Lointain refuses any other folder, tab, or command.
- While a run goes, its pages download nothing and open no windows of their own.
- It is a guardrail for cooperating agents, not an OS sandbox. Any process running as your macOS user can call the CLI without a token, and an agent's tabs share the Space's cookies. Run untrusted agents as another user, or not at all.

<details>
<summary><strong>CLI command reference (pass <code>--json</code> to any command for structured output)</strong></summary>

| Group | Commands |
|---|---|
| **Tabs & navigation** | `launch [urls]`, `status`, `tabs [--all \| --space NAME]`, `open <url> [--space NAME] [--private] [--background]`, `focus <id>`, `close [id]`, `action [id \| --list]` |
| **Page automation** | `goto <url>`, `snapshot [--interactive]`, `click <@ref\|css>`, `type <@ref\|css> <text> [--clear] [--submit]`, `press <key>`, `scroll <dir>`, `eval <js>`, `text [selector]`, `screenshot [--out FILE] [--full-page]`, `wait ...` |
| **Spaces & jars** | `spaces list`, `spaces new <name>`, `spaces switch <name>`, `spaces delete <name> --yes`, `spaces reset <name> --yes`, `spaces jars`, `spaces jars forget <id> --yes` |
| **Folders & agents** | `folders list`, `folders new <name> [--agent NAME] [--kept]`, `folders open <url>`, `folders tabs`, `folders say <step>`, `folders ask <question> [--yes LABEL] [--no LABEL] [--wait SECS]`, `folders done [sentence]`, `folders stop [sentence]`, `folders keep`, `folders release`, `folders close`, `folders let-go`, `folders duplicate`, `folders split`, `folders color`, `folders shelf`, `folders restore <id>`, `folders delete <id>` |
| **Config & themes** | `config` (`path`, `show`, `list`, `get`, `set`, `reset`), `keys` (`path`, `list`, `get`, `set`, `unbind`, `reset`), `theme` (`show`, `transparency`, `scheme`, `private-look`, `space-color`) |
| **Extensions & mods** | `extensions` (`list`, `add`, `remove`, `pin`, `unpin`, `info`, `enable`, `disable`, `access`, `shortcuts`, `reload`, `update`, `uninstall --yes`), `mods` (`list`, `path`, `enable`, `disable`) |
| **Headless sessions** | `--headless` with a URL runs once and exits. Other page commands with `--headless` start a background session named `default` (stop with `lointain session stop default`), or name one with `--session <name>` (`session list`, `stop`, `stop-all`) |

</details>

## Performance

The Rune UI shares the main thread with Chromium's browser work and input. The pre-commit hook runs headless replay tests and `perf_gate` on every commit touching `crates/`. The pre-push hook reminds you to run the live scroll and video smoothness audit (`scripts/perf-audit.sh`), or blocks on it when `LOINTAIN_PUSH_AUDIT=1`:

| Metric | Budget | What it guards |
|---|---|---|
| Idle redraws | **0** | Zero UI redraws or Chromium calls while you only read |
| Frame `poll` | **< 0.5 ms** | UI share of a 16.6 ms (60 fps) frame on average |
| 200-tab redraw | **< 1.3 ms** | Full view and layout redraw with 200 tabs open |

## Keyboard shortcuts

`⌘` acts on the tab, `⌃` on its folder, `⇧⌘` on the Space. The page gets `⌘D`, `⌃D` and `⌃W` first, so a web terminal or a web app keeps its own use of them, and `⌃D` still deletes forward in a text field. `⌃W` never lets go of a folder while you type in a text field. This stays true if you give these commands other keys.

Every shortcut can be rebound or cleared in **Settings → Shortcuts (`⌘,`)** or `keys.toml`. The command bar displays your current binding next to each command.

| Key | Action |
|---|---|
| `⌘T` | Open command bar (`⌘K` stays free for web apps) |
| `⌘L` | Edit the current address in the command bar |
| `Tab` / `⇧Tab`, `→` | In the bar: cycle results / accept completion or open follow-up options |
| `⌘↵` / `⇧⌘↵` | In the bar: open result in a new tab / open result in Private browsing |
| `⌥↵` | In the bar: hand what you typed to your agent |
| `⌘1`…`⌘9` | In the bar: run the numbered row (rows that just moved, and rows that delete something, don't answer to a number) |
| `⌘F` | Find in page (`Enter` next, `⇧Enter` previous, `Esc` clear) |
| `⌘W` / `⇧⌘T` | Close tab / reopen last closed tab |
| `⌘D` / `⌃D` | Keep the tab / keep its folder (press again to stop keeping) |
| `⌃W` / `⇧⌘W` | Let go of the tab's folder, with Undo / let go of the Space, asking first |
| `⌘1`…`⌘8`, `⌘9` | With the bar closed: jump to tab *n* (`⌘9` jumps to the last tab. A split counts as one, press again for its other side. Tabs in a closed folder are skipped. Hold `⌘` to see the numbers) |
| `⌃Tab` / `⌃⇧Tab`, `⌥⌘↓` / `⌥⌘↑` | Next / previous tab |
| `⌥⇧⌘↓` / `⌥⇧⌘↑` | Move tab down / up |
| `⌥⌘→` / `⌥⌘←` | Next / previous Space (or two-finger swipe on the sidebar) |
| `⌘N` / `⇧⌘N` | New Space / toggle Private browsing |
| `⌥⌘T` / `⌥⌘\` | New tab in a split / toggle side-by-side vs. stacked split |
| `⌘S` | Show or hide sidebar (pause at window edge to peek) |
| `⌥⌘S` | Move the keys to the sidebar: `↑` `↓` move, `↵` opens, `K` keeps or stops keeping, `L` closes a tab or lets go of a folder or kept link (with Undo), `←` `→` close and open a folder, `Esc` or `⌥⌘S` goes back |
| `⌘,` / `⌘Y` | Open Settings (`lointain://settings`) / History (`lointain://history`) |
| `⌘R`, `⌘[`, `⌘]` | Reload, back, forward |
| `⌘=` / `⌘-` / `⌘0` | Zoom in / out / reset |
| `⇧⌘C` | Copy current page URL |
| `⌃⌘.` | Dismiss toast notification (`Esc` when sidebar has focus) |

## Make it yours

Configuration lives as plain text in `~/Library/Application Support/Lointain/`. Save a file and Lointain applies it immediately with no restart (only `extensions` startup folders wait for the next launch). If a file has a syntax error, Lointain keeps the last good version and shows what went wrong in the sidebar.

```text
config.toml   all settings (optional, comment-preserving)
keys.toml     keyboard shortcuts: rebind or free any command
mods/*.luau   sandboxed Luau commands for the command bar
history.db    pages visited, and what you typed in the bar to pick them (SQLite; never private ones) for as long as `[history] keep_days`, written by Lointain only
Profile/      Chromium profiles: Default (first Space), Jar-N, jars.json
```

<details>
<summary><strong>All <code>config.toml</code> settings (26 keys)</strong></summary>

| Key | Default | Meaning |
|---|---|---|
| `transparency` | `"medium"` | Desktop glass blur on the frame: `"none"`, `"low"`, `"medium"`, `"high"`. Pages stay solid. |
| `spaces` | `["Personal", "Work"]` | Spaces created on first run. |
| `restore_session` | `true` | Restore spaces, tabs, splits, and folders at launch. |
| `home` | `""` | Optional URL opened in a new tab (empty opens the command bar). |
| `icon_labels` | `false` | Show short text captions on icon pickers in Settings and Welcome. |
| `extensions` | `[]` | Unpacked Chrome extension folders loaded at startup (next launch). |
| `[search] name, url` | DuckDuckGo | Default search engine (`{}` becomes your query). |
| `[search] suggest` | engine default | OpenSearch JSON suggestions: `true` (default), `false` or `""`, or a URL with `{}`. Built-in for DuckDuckGo, Google, and Kagi, and off in private browsing. |
| `[sidebar] visible` | `true` | Show the sidebar at launch. |
| `[sidebar] side` | `"left"` | Place the sidebar on the `"left"` or `"right"` edge. |
| `[sidebar] swipe_spaces` | `true` | Two-finger sideways trackpad swipe on the sidebar switches Spaces. |
| `[sidebar] extensions` | `true` | Show installed extensions in the dock above the Spaces bar. |
| `[sidebar] extension_open` | `"popover"` | Open extensions in a floating `"popover"` or a full `"tab"`. |
| `[sidebar] popup` | `"right"` | Corner for extension popups: `"right"` or `"left"`. |
| `[sidebar] pinned_extensions` | `[]` | Extension IDs kept in the dock, in order (empty shows all with a page). |
| `[tabs] sleep_after` | `120` | Minutes out of view before a tab sleeps (`0` turns off time-based sleeping). |
| `[tabs] max_awake` | `0` | Optional cap on viewed, non-kept tabs kept awake at once; oldest idle tabs past this limit sleep after 30 s (`0` = no limit). |
| `[agents] ask` | `true` | ⌥↵ in the bar hands what you typed to your agent (it runs Claude Code). |
| `[shelf] keep_days` | `30` | Whole days a folder or Space you let go stays on the shelf before it is deleted for good, a Space with its logins (`0` = never). |
| `[history] keep_days` | `365` | Whole days a visited page stays in History before it is deleted for good (`0` = forever); below 90, from Chromium's own copy too. A change takes effect at the next start, or about a day later if Lointain stays open. |
| `[pages] scheme` | `"system"` | Page and popup scheme: `"system"`, `"light"`, `"dark"`, or `"theme"`. |
| `[private] look` | `"night"` | Private browsing frame: `"night"` (dark `#0B0A10`) or `"theme"` (Air light). |
| `[downloads] folder` | `"~/Downloads"` | Folder where downloads save directly with no dialog. |
| `[downloads] sidebar` | `true` | Show active and recent download cards in the sidebar. |
| `[downloads] preview_pdfs` | `true` | Preview finished PDF downloads and local PDF paths in a Lointain tab. |
| `[mods] enabled` | `true` | Load `mods/*.luau` into the command bar. |

The `[ai]` table is unused: nothing reads it, so Settings, the bar and the CLI don't offer it. If your file has one, Lointain leaves it as it is.

Window size and position live in `window.json` beside these files and fit your connected displays on launch.

</details>

<details>
<summary><strong><code>keys.toml</code> syntax and bindable commands</strong></summary>

Each line maps a command name to one chord, a list of chords, or `""` to unbind it so the web page receives the key:

```toml
"sidebar.toggle" = ""             # let web apps use ⌘S for Save
"bar.open" = ["cmd+t", "cmd+k"]
"page.dev_tools" = "cmd+alt+i"
"extension.popup" = "cmd+shift+e" # open the first extension's popup
```

Modifiers are `cmd`, `ctrl`, `alt` (or `opt`), and `shift`. Every chord needs `cmd`, `ctrl`, or `alt` (function keys `f1`–`f20` can stand alone), so plain typing stays free. Chords match exact modifiers (`⇧⌘1` passes through to the page).

The letters and arrows that act while the keys are in the sidebar (`sidebar.focus`, `⌥⌘S`) are fixed.

Run `lointain keys list` to see every bindable command and its current key (such as `bar.open`, `sidebar.toggle`, `split.focus_other`, and `extension.popup`).

</details>

<details>
<summary><strong>Luau mods (<code>mods/*.luau</code>)</strong></summary>

Each `.luau` file in `mods/` runs in an isolated sandbox with no file, OS, or network access. Each call gets a 16 MB memory limit and a 250 ms time limit. Commands registered there appear in **⌘T** alongside built-in commands:

```lua
lointain.command(
  { id = "random", title = "Random Wikipedia article", keywords = "wiki" },
  function()
    lointain.open("https://en.wikipedia.org/wiki/Special:Random")
  end
)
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
<summary><strong>Per-Space logins: reset, let go, delete, and unused jars</strong></summary>

- Disk layout: `Profile/Default` holds the original profile (the first Space), and each other Space gets `Profile/Jar-N`. `Profile/jars.json` maps every Space to its jar so a crash or lost session never mixes them up.
- Resetting a Space: **Reset…** (Space panel, Settings → General → Logins per Space, **⌘T → Reset this space**, or `lointain spaces reset <name> --yes`) clears cookies, site data, saved passwords, autofill, site permissions, and Space-installed extensions. On the first Space, cookies clear immediately and saved passwords/autofill clear on next launch. Its Web Store extensions and shared site storage stay intact.
- Letting go vs. deleting: A Space on the shelf keeps its logins for as long as it is there. Deleting a Space, from the sidebar or the shelf, removes its logins.
- Unused jars: Lointain never deletes a Space's logins unless you explicitly delete, reset, or forget them. Orphaned jars stay on disk until you remove them in **Settings → General → Logins per Space**, **⌘T → Forget unused logins…**, or `lointain spaces jars forget <jar> --yes`.
- Upgrading: Upgrading from an older build copies your existing logins into each Space so you stay signed in, and each Space diverges from there.
- Private browsing (`⇧⌘N`): Uses an in-memory throwaway jar. Closing the last private tab, clicking **End**, or quitting wipes its cookies and history.

</details>

## Roadmap (not built yet)

- **Other agents from the bar.** Codex and OpenCode, as Claude Code works today.

## Honest limits

Lointain is early software with deliberate trade-offs. Here is what does not work today:

- **macOS on Apple Silicon only.** Windows and Linux would need native window glue in `crates/engine`. The Homebrew cask targets macOS Sonoma (14) or later.
- **Liquid Glass needs macOS 26.** Frame translucency uses `NSGlassEffectView` on macOS 26 and falls back to popover material on earlier macOS versions (unverified live there).
- **No DRM or proprietary codecs.** Stock CEF builds omit Widevine DRM (Netflix, Disney+) and H.264/AAC (VP9 and AV1 play fine).
- **Chrome Web Store extensions live in the first Space.** Unpacked extensions in `config.toml` run in every Space. Web Store extensions install into the first Space and appear in **Settings → Extensions**. Installing from the store while in another Space is not yet listed or docked there.
- **Extension popups use Lointain's panel.** Lointain loads popups in its own floating window anchored to the page and routes `chrome.tabs.query` to the page underneath. Extensions relying strictly on Chrome's `activeTab` grant (without host permissions), `chrome.action.openPopup()`, badge text, or background-only click handlers (with no popup/side panel/options page) have limited support. uBlock Origin Lite and password managers have not been tried in the popup panel yet, and extensions in Private browsing are untested and may not run there.
- **Ad-hoc signing and Keychain.** Release and ad-hoc builds use Chromium's mock keychain (a fixed key, so data at rest is not protected by your login Keychain) so macOS does not prompt on every rebuild. Signing with your own Apple Development certificate (`scripts/bundle.sh`) uses your login Keychain instead. Touch ID passkeys stored on this Mac do not work yet because Chromium requires a signed keychain access group. Passwords and hardware security keys work normally.
- **Favicons** come from `/favicon.ico` because Chrome-style CEF does not expose page `<link rel="icon">` tags. Sites without one show a clean letter mark.
- **Downloads** save straight to your configured folder with no save dialog (`name (1).ext` on collision). Lointain closes Chromium's own download bubble by its English title, so it may still show on non-English macOS.
- **Sleeping tabs** detect playing `<video>`/`<audio>` elements and modified form fields (inputs, textareas, checkboxes, radios, selects, and `contenteditable` composers, including open shadow roots). They cannot see cross-origin iframe players, Web Audio, closed shadow roots, or in-flight background requests. Right-click a tab and choose **Keep awake** to exempt it for the session, or set `[tabs] sleep_after = 0` and `[tabs] max_awake = 0` (the default) to turn automatic sleeping off.
- **Sign-in popups** open in their own small window when a page calls `window.open` with a size. Real Google or GitHub sign-in flows remain untried.
- **Tab dragging and Spaces.** You cannot tear a tab out into a new window, drag tabs while the sidebar is hidden, or drag Spaces yet. Custom engines for the bar's search picker are not configurable in `config.toml` yet.
- **Ask your agent runs Claude Code only**, one task and one answer: no follow-up messages. It cannot use a drop-down, a file picker or a date field, or read inside frames. An API key kept in Claude Code's `settings.json` `env` block is not carried into a run.
- **No sync and no mod store yet.**

## Development

The first build downloads the CEF binary distribution (~300 MB) into `/Users/Shared/lointain/cef-cache` (shared across checkouts). Debug builds (`scripts/run.sh`) use bundle ID `app.lointain.browser.dev` (`Lointain Dev`), skip Sparkle, and keep data in `~/Library/Application Support/Lointain-Dev` so you can run a dev build side by side with an installed release.

To point the CLI at a running dev build:

```sh
LOINTAIN_HOME="$HOME/Library/Application Support/Lointain-Dev" \
  dist/Lointain.app/Contents/MacOS/lointain status
```

The two profiles drift apart as you use them. To replace one with a copy of the other (tabs, Spaces, history, logins, extensions, settings), quit both apps and run:

```sh
scripts/copy-profile.sh installed-to-dev --yes   # or dev-to-installed; without --yes it only shows the plan
```

The replaced profile is kept beside it as `<folder>.backup-<date>`. Logins carry over only between builds that use the real keychain, not ad-hoc signed ones.

<details>
<summary><strong>Dev scripts and test suite</strong></summary>

| Script | What it does |
|---|---|
| `scripts/run.sh [--release]` | Builds, bundles `dist/Lointain.app`, and launches with an isolated dev profile |
| `scripts/bundle.sh [--release]` | Builds and signs `dist/Lointain.app` without launching it |
| `scripts/copy-profile.sh` | Copies the installed app's profile over the dev one, or back, with a backup |
| `scripts/session.sh start [name] [url]` | Runs a separate background session with its own profile: temporary in `/tmp`, or kept under a name (no focus) |
| `scripts/live.sh [url]` | Launches the bundle, muted, against a scratch config in `target/live-home` |
| `scripts/check-traces.sh` | Replays recorded Chromium traces against real, hidden Chromium (no focus) |
| `scripts/check-live.sh` | Runs live background checks against real Chromium and AppKit (no focus) |
| `scripts/check-live-focus.sh` | Runs the live checks that require keyboard focus (~25 s) |
| `scripts/perf-audit.sh` | Scrolls a video page in hidden Chromium against `verify/perf-budget.tsv` |
| `scripts/perf-live.sh [secs]` | Same scroll audit through the real app (~15 s, takes focus) |
| `scripts/snapshots.sh [dir]` | Renders every headless UI scene to PNG (no Chromium) |
| `scripts/install-hooks.sh` | Installs git hooks (replay tests + perf gate on commit) |

```sh
# Core model, ranking, config, session, mods, UI flows
cargo test
# Headless browser flows against recorded Chromium traces
cargo test -p lointain --test engine_replay
# Verify traces still match real hidden Chromium
scripts/bundle.sh && scripts/check-traces.sh
# Full live background checks (no focus taken)
scripts/bundle.sh && scripts/check-live.sh
```

`run.sh`, `live.sh`, and `check-live-focus.sh` refuse to launch from an agent shell unless `LOINTAIN_E2E=1` is set so agents never steal focus.

</details>

<details>
<summary><strong>Updates, Chromium services, and release flow</strong></summary>

- App updates: Packaged releases use Sparkle 2 (`appcast.xml`, Ed25519-verified) on GitHub Releases (in-app updates start once the first release is published). Releasable commits pushed to `main` automatically bump versions via `release-please`, update `CHANGELOG.md`, tag `vX.Y.Z`, build `Lointain.app`, sign `appcast.xml`, and update `Casks/lointain.rb`.
- Chromium updates: Pinned via `cef = "=158.1.1"` in `Cargo.toml`.
- Stock Chromium services: Safe Browsing, component updates, Variations, and optimization hints stay on as in Chrome. Google sign-in and sync stay off (no Google API keys), and Lointain opens no remote debugging port.

</details>

## Workspace layout

```text
crates/core    Browser model, ranking, Spaces/jars, config, keys, CLI parser
crates/ui      Shared Air design tokens, icons, sidebar, and command bar UI
crates/engine  CEF integration, message pump, Space profiles, site scripts, macOS
crates/app     Rune UI: sidebar, bar, splits, Link Preview, Settings, History, CLI
defaults/      Bundled config, keys, Air tokens, example mods, test extension
site/          Lointain website (https://lointain.pages.dev/), built in Rune
```

## License

MIT. See [LICENSE](LICENSE).
