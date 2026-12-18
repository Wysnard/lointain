# Lointain

A minimal, opinionated browser for macOS that you drive from the keyboard. It is made for people who would rather type than click, and, next, for the agents they work with.

**Website:** [lointain.pages.dev](https://lointain.pages.dev/)

The command bar is the interface: tabs, pages, searches and commands are all reached from it. Press **⌘T** anywhere and type a few letters: the tab, page, search or command you want comes to the top. Press Enter. The sidebar is there to glance at, not to manage.

Lointain makes choices for you: one clear way to do each thing, a few settings that matter, nothing on screen that isn't helping. Rune draws the browser around the page; real Chromium renders the pages, through CEF in Chrome style, with unpacked Chrome extensions (see the limits below for what stock CEF leaves out).

## What it stands for

- **Keyboard first.** Built-in commands live in the bar, and every built-in command or shortcut can have a key in `keys.toml`.
- **Fast.** The interface shares the main thread with Chromium's browser work and page input, so changes to `crates/` are tested against a headless budget (no work while you only read, under 0.5 ms per frame of `poll`, under 3 ms to redraw 200 tabs) and audited live for scroll and video smoothness before merging (see `AGENTS.md`, Performance).
- **Minimal.** An Arc-style sidebar, with less in it.
- **People and agents (Next).** An agent should browse in Lointain the way you do, with you able to watch and take over. Not built yet.

## Where it's going

None of this is in the app yet:

- **An agent in the bar.** ⌘T reaches an AI agent as directly as a tab or a command: ask it from the bar, and it opens tabs, reads pages and acts on them in a browser you can see and take back.

## What it does today

Press ⌘T for the bar, ⌘L to edit the address. Installed extensions appear in a dock above the Spaces bar and as first-class commands in ⌘T (type `ext` or the extension's name): clicking one opens an Arc-style floating popup window over the active page by default (`[sidebar] extension_open = "popover"`), or its full extension page in a reused tab when set to `"tab"`. PDFs preview inside a tab — web PDFs, downloaded PDFs from the sidebar card, local paths typed in the bar, or files opened from Finder — with find, zoom, and print. Downloads show up in the sidebar, the window opens where you left it, and tabs live in spaces you switch with ⌥⌘← and ⌥⌘→.

## Install & update

### Homebrew (recommended for releases)

```sh
brew tap Wysnard/lointain https://github.com/Wysnard/lointain
brew install --cask lointain
```

To update later, run `brew upgrade --cask lointain` — or let Lointain update itself in-app via Sparkle (**⌘T → Check for updates**, or **Settings → General → Updates**). Release builds are ad-hoc signed with EdDSA-verified Sparkle updates; the cask strips macOS quarantine automatically on install.

To cut a new release, merge the auto-maintained **Release PR** that `release-please` opens on `main` (from conventional commits like `feat:` / `fix:`). Merging that PR bumps `Cargo.toml`, updates `CHANGELOG.md`, tags `vX.Y.Z`, and runs `.github/workflows/release.yml` to build an Apple Silicon `Lointain.app`, sign `appcast.xml` with `SPARKLE_PRIVATE_KEY`, publish the GitHub Release, and update `Casks/lointain.rb`. Manual `v*` tags and **Actions → Release → Run workflow** also work.

## Run from source

```sh
scripts/run.sh            # build, bundle into dist/Lointain.app, launch (isolated dev profile)
scripts/run.sh --release  # the same, optimized
scripts/install.sh        # release build copied to /Applications
```

Debug builds automatically use bundle ID `app.lointain.browser.dev` (`Lointain Dev`), skip Sparkle, and default `scripts/run.sh` (and Finder launches of `dist/Lointain.app`) to `~/Library/Application Support/Lointain-Dev` so you can keep a released `/Applications/Lointain.app` installed and running alongside development. Pass `LOINTAIN_HOME=...` to target a different profile.

Once installed, pick Lointain in System Settings > Desktop & Dock > Default web browser, and links from other apps open as new tabs.

The first build downloads the CEF binary distribution (about 300 MB) into `/Users/Shared/lointain/cef-cache`, shared by every checkout (`.cargo/config.toml`). It needs macOS on Apple silicon and the Rust toolchain pinned in `rust-toolchain.toml`.

Other scripts:

| Script | What it does |
|---|---|
| `scripts/bundle.sh [--release]` | Builds and signs `dist/Lointain.app` (with your Apple Development certificate if you have one, else ad hoc) without launching it |
| `scripts/live.sh [url]` | Launches the bundle, muted, against a scratch config in `target/live-home`. Your real config is never touched |
| `scripts/check-live.sh` | Runs the real app in the background (no focus taken) through what only live Chromium and AppKit show, checking each step from its log (see Checks) |
| `scripts/check-live-focus.sh` | The live checks that need focus: real keys into the page, the bar holding at start (takes focus about 25 s) |
| `scripts/install-hooks.sh` | Turns on the hooks: commits that touch `crates/` must pass the replay tests and the headless perf gate; pushes remind you to run the perf audit (`LOINTAIN_PUSH_AUDIT=1` makes them block on it) |
| `scripts/perf-audit.sh` | Scrolls a YouTube-shaped page with a real video in hidden-behind-everything Chromium and checks smoothness against `verify/perf-budget.tsv` (no focus taken; refuses a locked screen); writes `target/perf-report.html` |
| `scripts/perf-live.sh [secs]` | The same scroll through the real app, UI included (takes focus about 15 s) |
| `scripts/check-traces.sh [trace ...]` | Plays recorded Chromium traces into real, hidden Chromium and checks its events still match (no window, no focus taken) |
| `scripts/snapshots.sh [dir]` | Renders every UI scene headlessly to PNG (no Chromium) |
| `scripts/shot.sh out.png` | Screenshots only Lointain's own windows, page included |

`run.sh`, `live.sh` and `check-live-focus.sh` open the real app in front, which takes focus, so they refuse to start from an agent's shell unless `LOINTAIN_E2E=1` is set. Agents check UI headlessly instead: see `AGENTS.md`.

## Command bar

Press **⌘T** to open the bar, **⌘L** to edit the current address.

- **Search first, addresses and tabs when they match.** Queries with no strong match—and multi-word queries that do not match the start of a command or tab—put the search row first; a word or phrase that starts the name of an open tab, visited page, or command keeps that match on top with search second. Typing the start of a visited host (like `gi` → `github.com`) completes inline: **→** or **Tab** accepts it, **Backspace** drops the completion before deleting a letter, and **Enter** opens it directly. Search suggestions from `[search] suggest` appear under the search row without replacing row 0 (never fetched in private browsing).
- **Query vs command at a glance.** Search queries take a calm Air Blue hairline, round search badge, and blue selection (with no extra pill when just typing). Commands take Air Lilac (amber-gold in Private Night, rose for *Delete this space*) with a squared command badge and a right-hand **Command** badge (plus a separate **⇥** cue when that command has a follow-up). URLs, tabs, and the empty bar stay neutral Air.
- **Tab follow-ups.**
  - **Space names** keep web search first. For example, type `Work` and press **Enter** to search with your configured engine. Press **↓** to select the matching Space, then **Enter** to switch or **Tab** to see its actions, open tabs and kept links. **Esc** restores the query and selection. Keeping a page leaves the original tab in place. Moving a regular tab keeps it regular, and its page reloads with the other Space's logins (see below).
  - **Empty bar + Tab** opens the search target picker: pick another engine or site (Google, Kagi, Wikipedia, GitHub, or DuckDuckGo when another engine is default) or **Search in a split** / **Search privately**, then type your query and press **Enter** (or **⇧⌘↵** for private search on any engine target). Pressing **Esc** while typing returns to the picker with your query carried in the chip and the prior engine highlighted; pressing **Esc** again keeps your words in the plain bar.
  - **Selected command + Tab** (at any row) locks a command chip for commands that take a second step: name a **New space**, pick a **Colour and transparency** swatch/`#hex`/glass level with live preview, pick a **Split with** partner tab, open a **New tab in split**, **Move tab** to another space or reorder it, review **Delete this space** (with Cancel), step **Zoom**, switch **Spaces**, or manage **Extensions**. One-step commands (such as *Reload page*) run directly on **Enter**.
  - **Backspace** on an empty follow-up input (or **Esc**) pops one level cleanly; another **Esc** closes the bar.
  - Limit: the built-in search target picker offers Google, Kagi, Wikipedia, GitHub, DuckDuckGo (when not the default), Split, and Private; custom extra picker engines are not yet configurable in `config.toml`.

## Each Space has its own logins

Every Space is its own Chromium profile: its own cookies, logins, site storage, saved passwords, autofill and site permissions. Sign in to GitHub in Work and Personal stays signed out, or signed in as someone else. The site panel says whose data a page uses ("Site data in Work"), and an empty Space says so under its name.

- **Moving a tab** to another Space reloads its page there, with that Space's logins ("Moved to Work · reloaded with Work's logins"). A page that is busy (in a call, playing media, holding text you typed, downloading) asks first: "Move and reload <title>?", with Cancel focused. This holds for dragging, the bar's "Move to", the tab menu and moving a folder.
- **Signed in elsewhere:** on a sign-in page in one Space, for a site another Space has cookies for, a quiet note says "You may be signed in to github.com in Personal", with **Open there**. Lointain only checks whether that Space holds any cookie for the site (a visit without signing in counts too), and only Spaces opened since Lointain started; it never copies logins between Spaces. Never in private browsing.
- **Reset…** (the Space panel behind the palette button, Settings → General → Logins per Space, ⌘T "reset this space", or `lointain spaces reset <name> --yes`) signs a Space out of every site. It lists what goes: cookies and site data, saved passwords and autofill, site permissions, and extensions added in that Space. Other Spaces keep theirs. The first Space (the one on Chromium's original profile, where Web Store extensions live) is emptied in place instead: its cookies at once (sign-ins made after the reset stay), its saved passwords and autofill at the next start, including any saved until then. Its extensions, site permissions and sites' own storage stay (extensions keep their data in that storage too), so a site that keeps its sign-in there may stay signed in; the dialog says so.
- **Archiving** keeps a Space's logins for when you restore it; **deleting** a Space (or an archive) removes them. Deleting the first Space removes its cookies, saved passwords and autofill; the original profile is then never given to a Space again, and keeps only what its Web Store extensions need: the extensions and their storage stay, with the storage and permissions sites kept there, used by no Space. The dialog says so.
- **Unused logins:** a Space's logins are only ever deleted when you delete, reset or forget them. When no Space uses a set any more (a Space renamed in `config.toml` with `restore_session = false`, a start that could not restore your session), Lointain keeps it, and never gives it to another Space by itself, not even a new one of the same name. Settings → General → Logins per Space lists each with **Forget…**; the bar has "Forget unused logins…"; `lointain spaces jars` lists them and `lointain spaces jars forget <jar> --yes` forgets one. A forgotten set is deleted at the next start.
- **Extensions** from your config folder run in every Space. Web Store extensions belong to the first Space: Get extensions opens the store there, and Settings → Extensions lists and switches that Space's. An extension added from the store while in another Space is installed in that Space, and is not listed or shown in the dock there yet.
- **Upgrading** from a version without this keeps you signed in: every Space starts as a copy of your logins and then goes its own way.
- **Private browsing** keeps its own throwaway jar, as before.

On disk: `Profile/Default` is the original profile (the first Space), each other Space is `Profile/Jar-N`, and `Profile/jars.json` records which Space has which (rewritten with every save of your session), what was let go and what is kept, so a crash, a lost session or an older build's save never mixes them up.

## Archive a Space

Press **⌘T**, type the Space name, select its row and press **Tab**. Choose **Archive Space…** and confirm. Save any edits first. Archiving closes the pages and keeps their URLs, pins, kept links and folders. Use **Undo** to bring the Space back immediately.

Archived Spaces disappear from the sidebar and ordinary command-bar results, even if you type the exact name. A page you visited can still appear independently in History.

To restore a project, type `Archived Spaces` in the command bar and select the command. Filter by name, select a Space and press **Enter**. Archives stay until you restore them or use the trash button and confirm permanent deletion. Deleting an archive leaves History intact.

## Folders

A space is a context; inside it, folders are the one way to group tabs. A folder's section says how long it lasts: a **kept** folder holds links that stay, like bookmarks, and a **regular** folder holds live tabs for a task you are doing now.

- **Keep or let go of a whole folder.** Drag a regular folder among the kept folders, or choose **Keep this folder** in its menu or in ⌘T: every tab in it becomes a kept link. **Move folder to regular tabs** turns it back. **Let go** closes a regular folder's tabs and removes it (Undo puts it back; ⇧⌘T reopens its pages one by one). A kept folder is let go by **Archive folder**: its links wait in *Archived folders*.
- **Act on the whole folder.** From its menu (right-click or `…`) or from ⌘T while a tab in it is selected, where each command names the folder (*Archive “Transit”*): close all its tabs, split two of them, duplicate it, archive it. *Archived folders* in ⌘T lists them; Enter brings one back to its old place (or into the current space if its own is gone); its trash button or ⌘⌫ deletes one, after asking.
- **Search in this folder.** The command opens ⌘T on that folder alone: type to find one of its tabs, Enter to switch, and its whole-folder commands below.
- **A colour of its own.** A folder takes its space's colour until you give it one from its menu (*Folder colour*, the palette), from ⌘T (*Folder colour*, also `#hex`) or the CLI. Its folder glyph and the guide line beside its rows take the tint; the rows themselves stay as they are.
- **Folders for agents.** An agent can make a regular folder for its run and open its tabs there, out of your way: your tab stays selected. While the run is on the folder shows a small spark and the agent's name; once the agent hands it back, a check. Point at the folder (or reach it with the keyboard) for **Keep** and **Let go** on its row; an empty ⌘T leads with *Keep “<name>”* and *Let go of “<name>”*; *Keep the waiting folder* and *Let go of the waiting folder* are commands you can give a key in `keys.toml`. A folder still running when Lointain quits comes back handed back:

  ```sh
  lointain folders new "Flight research" --agent claude   # prints the folder and the run's token
  (                                                       # the agent, with the token in its environment (or --token)
    export LOINTAIN_RUN_TOKEN=<token>
    lointain folders open https://example.com             # a tab inside it, loading out of view
    lointain eval document.title --tab <id>               # page commands on the tabs the run opened
    lointain folders done                                 # hand it back (or `stop`)
  )
  lointain folders keep "Flight research"                 # you, with no token: or let-go
  ```

  **What the token is, and what it is not.** It is a label that keeps a cooperating agent inside its run, not a sandbox:
  - With the token, a command reaches only the run's folder and the tabs the run opened in it (a tab you drag into the folder stays yours). A wrong token, another run's folder, and your folders and tabs all get the same refusal. Any other command given a token is refused rather than run as you.
  - The token is 256 random bits, kept in memory only and never saved or logged. It stops working once the run is handed back or stopped, once you keep, let go of or archive the folder, or once Lointain quits.
  - Prefer `LOINTAIN_RUN_TOKEN` to `--token`: other programs can read a command's arguments, but not its environment.
  - **Any program running as your macOS user can act as you without a token.** The CLI's socket only keeps out other users: it is 0600, and connections from them are closed. Run an agent you don't trust as another user, or not at all.
  - **An agent's tabs share the space's cookies.** In its folder, an agent can read any site you are signed into in that space. A folder an agent is still working in stays in its space (moving it would reload its pages under another space's sign-ins); once handed back it moves like any folder.

  `lointain folders` lists every folder; `close`, `archive`, `duplicate`, `split`, `release` and `color <folder> <space|name|#hex>` do the rest; `archived`, `restore <archive-id>` and `forget <archive-id>` manage the folder archive. A folder is named by its name in the current space, or by its id (`#12`). In ⌘T, *Archived folders* restores one.

Folders, their colours and agents, and archived folders are saved with the session (never the private space's).

## Peek at the sidebar

Press **⌘S** to hide the sidebar. Pause at the window edge on the sidebar’s side to bring it over the page. The page keeps its width, even in split view.

Move back onto the page to dismiss the sidebar after a short delay. Selecting a tab, clicking the page or pressing **Esc** dismisses it immediately. If a menu is open, **Esc** closes the menu first.

To keep the sidebar open, click the sidebar button in the title strip or press **⌘S** while peeking.

## Preview a tab

Pause over an inactive sidebar tab to see its title, site and a snapshot when available. Move directly to another tab for a faster preview. A split shows both pages together. Closed kept links and sleeping tabs are never loaded for a preview, and Private Night shows no page images.

Right-click a tab at any time to open its menu without switching pages. This cancels the preview, even if it hasn't appeared yet. Press **Esc** to dismiss the menu. Move off the tab and back to preview it again.

## Sleeping tabs

A tab you have not looked at for two hours goes to sleep: its page is let go and its row stays, dimmed like a closed kept link. Click it, or reach it any other way, to wake it. The page loads again at its address; scroll position and back history are gone, as after a restart. Tabs restored at launch start asleep until you first show them.

The tab on screen and its split partner never sleep. Neither does a page that is playing sound or video, using the camera or the microphone, downloading a file, still loading, or holding a form field whose text differs from the page's own (text you typed, or a script filled in), nor any private tab, nor the tabs of a folder whose agent run is still going. Text in a rich editor (mail, chat, documents) is not seen and is lost on sleep. Lointain asks the page before letting it go and looks again ten minutes later.

Right-click a tab for **Put to sleep**, **Wake tab** or **Sleep other tabs**. *Sleep other tabs* is also in the command bar. These act without asking the page. Just before a tab sleeps, Lointain takes one last snapshot of its page (never of a private tab), so pausing over a sleeping tab shows the page as you left it and when you last saw it.

To change the wait, open Settings → General → **Sleep tabs after** (Never, 30 min, 1 h, 2 h, 4 h, 12 h), type `sleep tabs` in the command bar, or run `lointain config set tabs.sleep_after 240`. Any whole number of minutes works in `config.toml`, and `0` means never.

## Drag tabs

Drag a tab up or down the sidebar to reorder it. Drag it into the tiles at the top to pin it, or out to unpin it. A line or slot shows where it will land. Drop a tab on a page edge to open a split. Press **Esc** to cancel.

Space dots stay in one row at the bottom of the sidebar. When they overflow, scroll over the dots or use the arrows to reveal more Spaces. New Space, Appearance and Settings stay in place.

To move a tab, drop it on a Space dot. If the destination is out of view, hold the tab over an arrow until the dot appears, then drop it on the dot. Regular tabs stay regular, kept links stay kept, and pins stay pinned. Choose **Undo** to reverse the move.

Not there yet: dragging a tab out to a window of its own, or while the sidebar is hidden; dragging spaces. *Move tab to Work* in the command bar does the space move by keyboard.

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
| ⌘N / ⇧⌘N | New space / private browsing (a private space, see below) |
| ⌘, | Open or close the Settings tab (`lointain://settings`): appearance, search, startup, downloads, shortcuts, and extensions |
| ⌘S | Show or hide the sidebar (it slides; the page follows) |
| ⌥⌘T | New tab in a split, beside the page on screen. *Split with…* in the bar pairs two open tabs; dragging a tab from the sidebar onto the page's left, right, top or bottom edge puts it there |
| ⌥⌘\ | Split side by side or stacked (*Swap split sides* and *Separate split tabs* are in the bar). Closing either tab ends the split; splits are saved with the session |
| ⌘R, ⌘[, ⌘] | Reload, back, forward |
| ⇧⌘C | Copy the page URL |
| ⌃⌘. | Dismiss the notification (`Esc` when the sidebar has the keys) |

Every key above can be changed or turned off in Settings (**⌘,** → Shortcuts) or directly in `keys.toml` (see below). The command bar shows each command's current key beside its name.

## History

Open `lointain://history` from the command bar. The timeline lists each page by its most recent visit. Search by title or URL, narrow the date range, or group pages by website.

Click a result to open it in a new regular tab in the current Space. Select the History tab in the sidebar to resume where you left off. To keep a page for later, drag it to a Space dot or a kept folder, or right-click it and choose **Keep in Space**. Removing a history entry leaves kept links intact.

## Settings

Press **⌘,** (or click the gear icon at the bottom of the sidebar, or open `lointain://settings`) to open the native Settings tab. It lives as a regular tab in your sidebar (and works in split view beside a page) without launching a Chromium page.

Settings edits your `config.toml` and `keys.toml` in place—keeping comments, line endings, permissions, and dotfiles symlinks intact—and applies changes live across Appearance, General (search, startup, sidebar, downloads, privacy, reset), Shortcuts, and Extensions. Passwords, cookies, and site permissions stay in Chromium settings (`chrome://settings`), linked directly from General and the sidebar rail; they open for the current Space, since each Space keeps its own.

## Private browsing

Press **⇧⌘N** (or *Private browsing* in the bar). From any space, **⇧⌘↵** on a bar result opens it privately. The window goes dark, the sidebar says **PRIVATE**, and every page you open there, and every tab those pages open, is private:

- **Its own cookies.** Private pages share one cookie jar, kept in memory only. Your normal tabs never see it, and it never sees theirs: sign in to a second account, or to nothing at all.
- **No history.** Private pages never enter history, the command bar's suggestions or the start screen.
- **Nothing saved.** The private space and its tabs are never written to the saved session, and their icons are never kept on disk.
- **Gone when you end it.** Close the last private tab, click **End** in the sidebar (with several tabs it asks *Close 3?*: click again), or run *End private browsing* from the bar: every private page closes, ⇧⌘T cannot bring one back, and the cookie jar is thrown away. The next ⇧⌘N starts an empty one. Quitting ends it too.

⇧⌘N from inside the private space takes you back to the space you came from; press it again to return to the same private session, until you end it. ⇧⌘N out of a private space with no tabs simply ends it. Outside it, a filled mask among the space dots (and a *Private · N tabs* pill with the sidebar hidden) shows a session is still open.

Mods run on the tabs of the space you are in: a mod you run inside private browsing sees the private tabs' titles and addresses. `[private] look = "theme"` in config.toml keeps Lointain's light look instead of the dark frame.

Inside private browsing the bar only offers private tabs, and outside it only normal ones, so a private page never shows up in your normal search and typing an address never jumps out of private.

What it does not hide: downloads you save stay in your downloads folder (Lointain forgets where they came from), and your network, employer or the sites themselves still see you as usual. Extensions are not checked in private tabs yet: Chromium normally keeps extensions out of private profiles, so yours may not run there.

## Make it yours

Everything lives in `~/Library/Application Support/Lointain/`. Save a file and the browser picks it up at once, with no restart (the `extensions` list waits for the next launch). If a file has a mistake, Lointain keeps the last good version and tells you what's wrong in the sidebar.

```
config.toml          settings (every key optional, commented)
keys.toml            keyboard shortcuts: rebind or free any of them
mods/*.luau          commands for the command bar
README.md            a short guide to these files (the full reference is this README)
Profile/             Chromium's profiles: Default (the first Space), Jar-N (each other Space), jars.json
```

### config.toml

| Key | Default | Meaning |
|---|---|---|
| `transparency` | `"medium"` | How much of the desktop shows through the window frame, blurred: `"none"`, `"low"`, `"medium"` or `"high"`. The page always stays solid |
| `extensions` | `[]` | Unpacked extension folders to load (`~` and relative paths work). These apply at the next launch |
| `spaces` | `["Personal", "Work"]` | The spaces made on first run |
| `restore_session` | `true` | Bring back tabs and spaces at start |
| `[search] name, url` | DuckDuckGo | Search engine; `{}` is replaced by the words |
| `[search] suggest` | engine default | Search suggestions as you type (OpenSearch JSON `[query, [suggestions...]]`). Defaults are built in for DuckDuckGo, Google and Kagi; unknown engines show none unless you give a URL template with `{}`. Set to `false` or `""` to turn off. Fetched directly by Lointain (outside Chromium's proxy settings) only when typing a search—never in private browsing, for addresses, when a command is on top, or when an inline host completion is active |
| `[sidebar] visible` | `true` | Whether the sidebar shows at start |
| `[mods] enabled` | `true` | Load `mods/*.luau` |
| `[sidebar] extensions` | `true` | Show installed extensions in the dock above the Spaces bar (and compact buttons when collapsed) |
| `[sidebar] extension_open` | `"popover"` | How extensions open when clicked or run from the bar: `"popover"` (Arc-style floating popup window over the active page) or `"tab"` (full extension page, reuses an open tab in this space) |
| `[sidebar] popup` | `"right"` | Where an extension's popup opens in popover mode: the page's top `"right"` corner, or `"left"` |
| `[tabs] sleep_after` | `120` | Minutes a tab stays out of view before it goes to sleep (its page is let go, its row stays). A whole number; `0` = never |
| `[pages] scheme` | `"system"` | Light or dark mode for pages and extension popups: `"system"` (the Mac's, so sites use their own dark mode on a dark Mac), `"light"`, `"dark"`, or `"theme"` (the Lointain theme's) |
| `[private] look` | `"night"` | How the private space looks: `"night"` (its own solid dark frame) or `"theme"` (Lointain's light look, with the private marks) |
| `[downloads] folder` | `"~/Downloads"` | Where downloads go, straight away with no dialog. Relative paths are under the config folder |
| `[downloads] sidebar` | `true` | Show downloads as cards in the sidebar |
| `[downloads] preview_pdfs` | `true` | Preview finished PDF downloads and local PDF paths in a Lointain tab instead of opening them in your system app. Inline web PDFs always preview in-tab |

The window's size and place are kept in `window.json` beside these files and come back at the next launch, made to fit the screens you have then (a window left on a display that is gone opens on one that is there). Delete the file to start at the default size.

### keys.toml

Each line names a command (quotes optional) and gives it a chord, a list of chords, or `""` for none. A command you leave out keeps its default. Save the file and the new keys work at once, whether the page or the sidebar has focus. A mistake keeps the last good keys and says what is wrong in the sidebar.

```toml
"sidebar.toggle" = ""                  # ⌘S goes to the page again (a web app's Save)
"bar.open" = ["cmd+t", "cmd+k"]
"page.dev_tools" = "cmd+alt+i"
"extension.popup" = "cmd+shift+e"      # the first extension's popup
```

Modifiers are `cmd`, `ctrl`, `alt` (or `opt`) and `shift`. Keys are letters, digits, `[` `]` `=` `-` `,` `.` `/` `;` `'` `\` and the backquote, `up down left right tab enter esc space backspace delete home end pageup pagedown` and `f1` to `f20`. A chord needs cmd, ctrl or alt (F keys can stand alone), so plain typing is never taken. Giving a chord to a command takes it from the command that had it by default; giving one chord to two commands in the file is a mistake. A chord matches only the modifiers it names: ⇧⌘1 is not ⌘1, so chords with an extra modifier (⇧⌘1 to ⇧⌘9) now reach the page, where before keys.toml they ran the command. ⌥⌘T opens a new tab in a split. Write a shifted symbol as itself or with shift: `cmd++` and `cmd+shift+=` are the same chord.

Commands: `bar.open`, `bar.edit`, `find.open`, `tab.close`, `tab.reopen`, `tab.next`, `tab.prev`, `tab.move_up`, `tab.move_down`, `tab.1` … `tab.9`, `space.next`, `space.prev`, `space.new`, `private.open`, `split.new_tab`, `split.flip`, `page.reload`, `page.back`, `page.forward`, `page.copy_url`, `sidebar.toggle`, `extension.popup`, `keys.open`, and every command bar action (`page.zoom_in`, `page.print`, `page.dev_tools`, `tab.pin`, `appearance.open`, `app.quit` and the rest listed under Mods). *Keyboard shortcuts* in the bar opens the file.

### Colour and transparency

Lointain has one light look, Air. Each space washes the translucent window frame in its own colour around a solid white page.

Click the palette button at the foot of the sidebar (or run *Colour and transparency* in ⌘T) to open the panel. Pick one of six colours (Blue, Pink, Green, Sand, Lilac, Stone), or click `#` to type a hex colour. You can also set frame transparency (`None`, `Low`, `Medium`, `High`). The same choices appear as rows in ⌘T: type `colour green`, `colour #A1B2C3`, or `transparency high`.

Lointain saves each space's colour with the session. It saves transparency to `transparency = …` in `config.toml` and leaves every other line and comment intact. Private browsing keeps its own solid dark frame unless `[private] look = "theme"` is set.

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
| `lointain.run(action)` | Runs a built-in command: `tab.close`, `tab.pin`, `page.reload`, `page.back`, `page.forward`, `page.copy_url`, `space.new`, `space.next`, `space.prev`, `sidebar.toggle`, `appearance.open`, `config.open`, `extensions.load`, `extensions.manage`, `history.open`, `downloads.open`, `chromium.settings` |
| `lointain.notify(text)` | Shows a short note in the notification pill |
| `lointain.tabs()` | The tabs of the current space: `{title, url, active}` |
| `lointain.space()` | The current space's name |
| `lointain.version` | `"0.1"` |

`mods/examples.luau` holds two working examples and two more, commented out, to copy from.

### Extensions

Unpacked extensions load from `extensions` in config.toml, or for one run from `LOINTAIN_EXTENSIONS=/path/a:/path/b`. `chrome://extensions` also works in a tab. `defaults/extensions/lointain-hello` is a tiny test extension: it puts a "✓ extension running" pill on every page, and its popup names the site and turns the pill off there.

Each enabled extension (from Chromium's profile or `config.toml`; one from the Web Store only in the first Space) with a popup, side panel, or options page gets a round button in the dock above the Spaces bar (one row; when they don't all fit, the chevrons, the wheel, a trackpad swipe or the arrow keys scroll it one icon at a time, and opening an extension scrolls to its button) and appears in ⌘T when you type its name or `ext`. Clicking a button or pressing Return on it opens its popup by default (`[sidebar] extension_open = "popover"`); set `"tab"` (in Settings, ⌘T, or CLI) to open its extension page as a full tab instead, reusing an already-open tab in the current space. An open extension page is a tab row like any other (its ⌘ number never changes when the dock scrolls); close it from its row, ⌘W, or a middle click on its button. The dock shows no tooltips: resting on a button or a Space dot for a quarter of a second (or reaching it with the keyboard, at once) puts its name in the dock's heading, and the heading itself opens the Extensions page. There every extension in the dock reads as pinned; unpinning one there (or with `[sidebar] pinned_extensions`) takes only that one out of the dock. Popups open in a panel pinned to the page's corner where `chrome.tabs.query({active: true, currentWindow: true})` answers with the page under it. Extensions are hidden in private browsing.

## Checks

```sh
cargo test                              # core model, ranking, config, appearance, session, mods
cargo test -p lointain --test engine_replay   # every browser flow, headless, against Chromium's recorded answers
scripts/bundle.sh && scripts/check-traces.sh   # those recorded answers still come from real (hidden) Chromium
scripts/bundle.sh && scripts/check-live.sh     # the whole app, live, in the background (no focus taken)
scripts/check-live-focus.sh                    # the few checks that need focus (takes it for about 25 s)
```

The live checks launch the real bundled app, muted, with a scratch profile. They drive it with `LOINTAIN_POKE`, a test hook that runs the same code paths a key press does (macOS won't let scripts type into other apps), and post real key and click events into the app itself (`press=cmd+s`, `click-page`) where the path through AppKit and Chromium is what is being checked. Each step is checked from the log. Most runs load public sites (Wikipedia, gnu.org, badssl.com), so the checks need a network. They check only what the headless replay tests and the traces cannot: pages, titles, navigation, find, the bar's rows and appearance are proven there.

`check-live.sh` runs the app in the background (`LOINTAIN_BACKGROUND=1`): it can't become the active app, its window stays behind every other window, and each run fails if it ever took focus. About 50 s (9 checks, 4 at a time; `LOINTAIN_CHECK_JOBS=1` runs them one by one):

- the test extension's content script runs, and its marker is absent with no extension (the control)
- an extension's popup opens over the page, at its top-right corner, follows it, its tab query answers with the page, and a click on the page closes it
- the page window lands exactly on the card, with the sidebar shown and collapsed
- a download lands whole in the folder, its card runs to Done, and no Chromium bubble shows
- a sign-in popup opens as its own window of the size asked, reports back to the page and closes
- a tab you leave draws no frames, says it is hidden, and its prompts wait for it
- the lock follows Chromium on http and on a certificate error, and a crashed page is marked
- tabs and the window's place come back after quit and relaunch

`check-live-focus.sh` needs the app to be the active app, so it takes focus:

- a real ⌘S hides the sidebar; after keys.toml frees it, the page's own listener gets it; a typo keeps the last good keys
- the bar reaches its first UI turn under 100 ms after the key (not a presented frame), and holds while the app starts and while a page loads

`verify/ledger.tsv` records the model and ranking properties. Each one has been shown to catch a planted defect.

## What does not work (honest limits)

- **macOS only.** Windows and Linux would need their own window glue in `crates/engine` (`mac/`).
- **Frame transparency needs macOS 26.** Transparency uses macOS 26's Liquid Glass (`NSGlassEffectView`). On earlier macOS it falls back to the popover material, which has not been verified live there and may look solid.
- **No DRM.** Netflix, Disney+ and other Widevine sites won't play. CEF ships without Widevine.
- **H.264 and AAC video do not play.** Stock CEF builds leave out proprietary codecs (`MediaSource.isTypeSupported` is false for both; VP9 and AV1 play), so sites that only serve MP4 fail.
- **Chrome Web Store installs are unverified.** Unpacked extensions are tested. Installing from the store page may or may not work.
- **Keychain and signing.** `scripts/bundle.sh` signs with your Apple Development certificate when you have one, so macOS sees the same app after every rebuild: answer "Always Allow" to the "Chromium Safe Storage" prompt once and cookies stay under your login keychain. Without a certificate the build is ad-hoc signed, which changes every rebuild, so that build keeps cookies with Chromium's mock keychain instead (a fixed key), however it is opened (`run.sh`, Finder or the `install.sh` copy), rather than leaving pages waiting on a prompt. `LOINTAIN_SIGN=<identity or ->` and `LOINTAIN_MOCK_KEYCHAIN=0|1` override either choice.
- **Favicons** come from the site's `/favicon.ico`, because Chrome-style CEF doesn't report the page's own icon links. Sites without one show a letter.
- **The extension popup is Lointain's panel, not Chrome's.** Chrome opens an action popup only in a window with its own toolbar, and CEF gives every embedded browser a toolbar-less window (`chrome.action.openPopup()` answers "Browser window has no toolbar"). So Lointain loads the popup page itself and points its tab questions at the page. Inside the popup, a query for "the active tab" with no window named also answers with the page under it (each Lointain tab is its own Chromium window), and the popup never lists itself as a tab. What that does not give: Chrome's `activeTab` grant, and the extension's background worker is not told: a worker asking for the last focused window gets the popup's. An extension that sees a site only through `activeTab` (no host permission for it) gets the page's tab but not its address. `chrome.action.openPopup()` from an extension does nothing, and the popup's badge text is not shown. uBlock Origin Lite and a password manager have not been tried in the panel yet. The popup page follows the Mac's light or dark mode (Chromium takes its colour scheme from the system), so a dark Mac shows a dark popup over Air unless `[pages] scheme` is `"light"`.
- **Sites follow the Mac's light or dark mode** (`[pages] scheme = "system"`). In dark mode CEF repaints each page view with its theme's grey, so a page with no background of its own (plain HTML, folder listings) showed black text on dark grey; `on_theme_changed` in `crates/engine/src/lib.rs` keeps it white, as in Chrome.
- **Only extensions with a popup, side panel, or options page get a dock button.** Extensions whose action only runs a background click handler (no page in `manifest.json`) run in Chromium but have no button or bar row. In full-tab mode (`extension_open = "tab"`), the extension page runs in its own tab rather than over the active web page, so per-site actions that inspect the current tab need `"popover"` mode.
- **Downloads go straight to the folder.** No save dialog; a name already taken becomes `name (1).ext`. Chromium's own download bubble is closed as it appears (no setting turns it off in this CEF; it is found by its English title, so on a Mac in another language it may still show); the cards are only in this session, and `chrome://downloads` keeps the full list.
- **A sleeping tab cannot see every player.** Before a tab sleeps, Lointain asks its page whether a `video` or `audio` element is playing. A player embedded from another site (a cross-origin frame), sound made without a media element (Web Audio) and a player inside a shadow root are not seen, so such a tab can go to sleep while it plays. Set `[tabs] sleep_after = 0` to turn sleeping off. Checked against real Chromium for a page that is not playing (it sleeps, and wakes when selected); a page that is playing sound is not yet checked live, because sound only starts after a real click.
- **Sign-in popups** (a page's `window.open` with a size) open as their own small window and keep their link to the page, so they can report back and close; other new windows open as tabs. No real Google or GitHub sign-in has been tried yet.
- Spaces can't be renamed from the app yet. *Delete this space* removes one; ⇧⌘T brings its tabs back.
- **Passkeys stored on this Mac (Touch ID) don't work**: Chromium needs a keychain access group the build is not signed with. Passwords and security keys are unaffected; a phone's passkey is untried.
- No sync, no agent bridge, no mod store yet.

## Updates and what Chromium talks to

- **App updates:** Packaged releases (`Lointain.app`) include Sparkle 2 and check GitHub Releases (`appcast.xml`, Ed25519-verified) automatically, or on demand via **⌘T → Check for updates** / **Settings → General → Updates**. You can also update via `brew upgrade --cask lointain`, or from source with `git pull && scripts/install.sh`.
- **Chromium updates:** Chromium is pinned by the `cef` crate version in the workspace `Cargo.toml` (`=158.1.0` now). To take a Chromium security update, raise that pin to the newer `cef` release and cut a new release (or run `scripts/install.sh`).
- **Chromium's stock services stay on**, as in Chrome: Safe Browsing checks, component updates (certificate revocation lists, Safe Browsing lists and similar data files), field-trial settings ("Variations") and optimization hints. These talk to Google's servers. Google sign-in and sync are off: the build has no Google API keys.
- No remote debugging port is opened.

## Layout

```
crates/core    the browser model, command ranking, Air tokens, config, keys.toml, window place, session (no UI, no Chromium)
crates/engine  CEF: start-up, the message pump, one Chromium window per tab placed over the page card,
               the extension popup panel, downloads; bin/helper.rs points a popup's tab queries at its page
crates/app     the Rune app: sidebar, command bar window, appearance, mods, files, session saving
defaults/      bundled Air tokens, config, keys, example mods, the test extension
site/          the Lointain website, hosted at https://lointain.pages.dev/
```

## License

MIT. See `LICENSE`.
