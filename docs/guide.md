# What Lointain does

[← Lointain](../README.md)

![Lointain Air start screen in a green Space with the Go anywhere command bar and the pages last visited in that Space](images/air-start.jpg)

[Rune](https://github.com/anomalyco/rune) draws the browser frame in Rust, and real Chromium (CEF) renders every page. You get an Arc-inspired sidebar with less clutter, one command bar for tabs and commands, and an interface that does no work while you only read, so scrolling stays smooth.

## One command bar for everything

Press **⌘T** anywhere and type a few letters. The bar ranks your open tabs, kept links, history, web search, extensions, and **68 built-in commands** as you type.

- **Smart ranking and inline completion.** Queries without a strong tab or command match put web search first, with live suggestions underneath (off in private browsing). Pages from your history are ordered by how well they match and by how often and how recently you visited them, so this week's page comes before last year's. A page you pick a few times for the same letters comes first for them; the bar remembers that with your history, clears it with your history, and never learns in private browsing. Several words match in any order, in the title or the address (`booking ortisei`). Typing a visited host (`gi` → `github.com`) completes inline: press **→** to accept or **Enter** to open.
- **Fast keyboard navigation.** Cycle results with **↓ / ↑** or **Tab / ⇧Tab**. Press **→** on a Space, command, or empty bar to open follow-up options: switch search engines, search in a split or private tab, move tabs, or preview Space colours live.
- **Starts where you are.** Before you type, the bar offers what fits this tab (keep, pin, split, copy its link), then your recent tabs. Press **⌘1**…**⌘9** to run a numbered row.
- **Quiet by default.** The bar keeps a calm ink wash for ordinary results and reserves rose for destructive confirmations (*Delete this Space*, *End private*). **⌘K** stays free for web apps.

## Spaces with their own logins

Every Space is its own Chromium profile with separate cookies, logins, site storage, saved passwords, autofill, and permissions. Stay signed into Work and Personal GitHub side by side.

- **Switch Spaces your way.** Swipe sideways with two fingers on the sidebar, press **⌃⌘← / ⌃⌘→**, go straight to one with **⌃⌘1**…**⌃⌘9**, or click the Space dots at the bottom. With more Spaces than fit there, the arrows beside the dots and a swipe over them show the others, and a small mark under an arrow says the Space you are in is that way.
- **A start screen of its own.** With no tab open, a Space shows the last pages you visited in it, never another Space's. Press **1** to **6** to open one; if it is already open there, you go to its tab. Pages imported from another browser show up once you open them in that Space.
- **Reloads on move, asks if busy.** Moving a tab reloads it under the destination Space's logins, asking first if the page is in a call, playing media, downloading, or holding typed text. On a sign-in page, a quiet note offers **Open there** if another open Space holds cookies for that site.
- **One menu for a Space.** Click its name at the top of the sidebar, or right-click the name or its dot, to rename it, give it a pastel wash or any `#hex`, reset its logins to sign out of every site in one step, open the shelf, let it go, or delete it. A double-click on the name renames it at once. With the sidebar hidden, the Space's name stays in the strip at the top and opens the same menu.

- **Light and dark, from one colour.** When your Mac turns dark, all of Lointain goes with it: a blue Space becomes deep navy, from the sidebar to History, and is still the same Space. You pick one colour, and Lointain works out both. Settings → Look has the one choice, for Lointain and websites together: System, Light or Dark.
- **Text as large as you like it.** Settings → Look → Text size makes everything Lointain writes larger, in three steps: Default, Large and Largest. In Settings and History, **⌘+**, **⌘-** and **⌘0** do the same. Websites are left alone: there those keys zoom the page.

![Lointain tinted with a custom peach Space colour and the command bar offering Options and Apply](images/space-colour.png)

## Folders for your tasks, and for agents

A Space is a context. Inside it, folders are the single way to group tabs.

- **Kept vs. regular folders.** **Kept folders** hold links that stay, like bookmarks. **Regular folders** hold live tabs for a task you are doing now. Drag a regular folder into Kept to save every tab, or let it go when finished.
- **Whole-folder actions.** Right-click a folder or open it in **⌘T** to colour it, split two of its tabs, duplicate it, close its tabs, or search inside it. **Keep** moves it above the line, and again moves it back. **Ungroup** leaves its tabs loose.
- **Ask your agent.** Type a task in **⌘T** and press **⌥↵**: Lointain runs the [Claude Code](https://code.claude.com/docs/en/setup) or [Codex](https://github.com/openai/codex#quickstart) you already have, and it works beside you, in a small pill over the page that you can drag anywhere. See [Ask your agent](#ask-your-agent).
- **The shelf.** Folders and Spaces you let go of leave the sidebar whole and wait in **⌘T → Shelf**, in one list with the tabs you closed. Find them by name, tab title, or address; **Enter** restores, **⌘⌫** deletes for good. The Space's menu opens it too, and **Shelf** on the History page (**⌘Y**) lists the folders and Spaces by day: click one to bring it back. **⇧⌘T** brings back the last thing that left without opening it, whatever it was, and pressed again goes further back. Folders and Spaces stay 30 days, or as long as you choose in Settings → Tabs (`[shelf] keep_days`); closed tabs stay until you quit. A closed page with text typed in it comes back with the text for 10 minutes (the last five).

![Lointain command bar scoped to a folder alongside kept folders and a finished Claude agent folder](images/folders.png)

## Ask your agent

Type what you want done in **⌘T** and press **⌥↵** (or click **Ask your agent** under the results). A long task wraps as you write it. Plain **↵** does what it always did. You stay on your page. Each Space has one agent at a time, and another Space can have its own.

- **What it uses.** The Claude Code or Codex installed on your Mac, signed in as you signed it in (a subscription, an API account, a gateway or a cloud provider; an API key set in a shell reaches it only when Lointain was started from that shell, not from Finder or the Dock). The welcome asks which of the two it is to be, or neither for now; change it in Settings → Agent (typing “codex” in **⌘T** finds the choice too). Until you choose, it is Claude Code. Lointain never reads the agent's own credentials. The welcome says whether your agent is installed and signed in, and opens Terminal on its own installer or sign-in when it is not (nothing is installed until you type y there); to see that again, open Settings → Agent.
- **Codex on your ChatGPT plan.** Instead of Codex's own sign-in, you can connect your ChatGPT account to Lointain: Settings → Agent → Codex → **Continue with ChatGPT**, for ChatGPT Plus and Pro. OpenAI's page opens in a tab, and you allow Lointain to use your plan there; it gets no access to your conversations. Codex still has to be installed. Your tasks then count toward your plan, and **Manage usage** opens the page where you see that and limit it. The connection is kept in a file only your user can read (`chatgpt.json`, in the config folder), not in your Keychain. **Disconnect** deletes it, stops the tasks that use it, and puts Codex back on its own sign-in. If the connection ends, a task says so: it never goes on with another account by itself.
- **What it can do.** It works in the current Space, with the accounts you are signed in to there: it can read and act on those pages, and send what it reads to any web address. It gets Lointain's ten browser tools and nothing else: no shell, no files, none of your own settings for it, instructions, hooks or MCP servers. Codex has to confirm that before it is given a task, which needs version 0.180 or later. Hooks that a company manages on your Mac may still run.
- **Which model.** Claude Code runs its Sonnet model. Codex runs the newest of its everyday “Sol” models, or, with a model provider of your own, the model you set for it.
- **When one can't.** If your agent has used up its plan, is signed out, missing, busy or out of date, and the other one is on your Mac too, the card offers to go on with that one. It is for this task, and a notice lets you use it for every task.
- **When it asks you.** It decides by itself what to open, read, compare or fill in, and is told to ask before it pays, books, sends, posts, deletes or cancels. Lointain also holds a click on a button that says so (in English, French, German, Spanish or Italian), and any form that takes a card, until you say yes. That is a safety net, not a guarantee: a button can be named anything, and a page's own scripts can do more than its words say.
- **What you see.** A small pill over the page says what it is doing. Drag it wherever you like: it stays there, in every Space and the next time you open Lointain. It opens by itself with a question or its answer, and never takes the keyboard when it does. Press it, or **⌥↵**, to open it and type at once; it stays open beside the page while you browse. **⌥↵** again goes back to the page, and its **−** or **Esc** makes it small. While you type there, go to its tabs with **⌘1** to **⌘9**, stop it, answer in your own words, or add to the task while it works. A question waits for you, up to a day. The tabs it opens are in a folder named after the task; its icon marks the tab it is on. Its folder sits under your own tabs, and **⌘1** to **⌘9** in the sidebar never count its tabs. Close the answer with its **×** and the folder goes to the shelf, with Undo; the tab you are looking at stays.
- **Asking again.** While it works, **⌥↵** in the bar adds to its task and **⌥⇧↵** makes it the next one. What waits is lost if Lointain quits, and **Stop** drops it. Each request can contain up to 2,000 characters.
- **Downloads.** Pages the run works in save nothing. A page it left behind saves again once you click or type in it, or send it somewhere yourself.
- **Not in private browsing.** To switch it off: Settings → Agent.

Lointain is not made or endorsed by Anthropic or OpenAI.

## Split view, Link Preview, and sleeping tabs

- **Split view.** Press **⌥⌘T** for a split tab, pair two tabs with **Split with…**, or drag a tab onto any page edge. Flip layouts with **⌥⌘\\**, adjust from the hover divider, and press the pair's **⌘1–8** number again to jump between sides.
- **Link Preview.** **Shift-click** any link or click an outbound link from a pinned tab to read in a floating card without adding sidebar clutter. Links opened from other macOS apps land in a standalone lightweight window.
- **Sleeping tabs.** Inactive tabs sleep after two hours (configurable), freeing Chromium memory while keeping their row and last snapshot. An optional `[tabs] max_awake` limit (off by default) can also sleep the oldest idle background tabs beyond a chosen count after 30 s. Active tabs, splits, kept/pinned tabs (for `max_awake`), unread background links, tabs marked **Keep awake**, media, calls, downloads, private tabs, running agent folders, and typed forms never sleep.

![Lointain floating Link Preview card over the browser window](images/link-preview.png)

## Private browsing

Press **⇧⌘N** (or **⇧⌘↵** on any bar result) to open Private browsing. The lights go off: the window turns nearly black, on a light or a dark Mac and whatever your Spaces' colours are, with a lavender badge so you always know where you are.

- **Isolated in-memory session.** Private tabs share one throwaway cookie jar and never write to History, suggestions, or your saved session.
- **Quick to clear.** Close the last private tab, click **End** (with several tabs, click once more to confirm), or quit Lointain to discard every private cookie and tab.

![Lointain Private browsing start screen, nearly black](images/private-browsing.jpg)

## Native settings, history, and extensions

Lointain draws its own chrome pages in Rune instead of burying you in Chromium's menus.

- **Native Settings (`⌘,`).** Opens as a regular tab without spawning a Chromium page. Edits `config.toml` and `keys.toml` in place while keeping your comments and dotfiles symlinks intact.
- **Native History (`⌘Y`).** Every visit has its own row, searchable, grouped by date or site. Filter by range, click to open, drag onto a Space dot or kept folder, or clear the last hour, day or week and keep older visits. Visits stay a year, or as long as you choose in Settings → General.
- **One extension manager.** **Settings → Extensions** manages your extensions (`chrome://extensions` and `chrome://extensions/shortcuts` route directly there). Toggle site access, load unpacked folders with no restart, install from the Chrome Web Store ("Add to Lointain"), and pin extensions to the sidebar dock.
- **Passwords are your password manager's job.** Chromium no longer offers to save them: get Bitwarden or 1Password from the welcome or **Settings → Extensions**, and it runs in every Space. Passwords Chromium saved before stay, are still filled in, and can be exported from **Settings → Spaces and logins → Saved passwords**. **Offer to save passwords** there brings the offer back.
- **Password managers and their Mac apps.** When it starts, Lointain finds the apps you already connected to Chrome, Edge, Brave, Vivaldi, Arc or Chromium, so an extension such as Bitwarden can reach its own app. Connected one just now? Restart Lointain.

![Lointain Settings showing the Extensions manager, dock pinning, and sidebar extension dock](images/settings-extensions.png)

## Daily browsing tools

- **Flexible sidebar.** Hide the sidebar with **⌘S** and pause at the window edge to peek. Place it left or right, hover inactive tabs for snapshots, and **⌘-click / ⇧-click** to multi-select tabs.
- **Downloads and PDFs.** Drag finished files straight out of the Downloads drawer, and preview web or local PDFs inside a tab with find, zoom, and print.
- **Page controls and import.** Mute tabs or entire sites, control zoom and site permissions from the address bar, and cycle tabs with **⌃Tab**. Move in from another browser: [Move in from another browser](#move-in-from-another-browser).

## Move in from another browser

In the welcome, or later with **Settings → General → Move in…**. That page reads the other browser first and says which Spaces will come and how much of the rest, before you press **Move in**; then it leads you to them, and **Undo**, on that page and again when you go to a Space that came, takes it all back but the history, until you change something else. Each thing goes to what does the same in Lointain. No page is opened, tabs load when you go to them, and doing it again brings only what is new: Lointain remembers what came, and does not bring it twice, wherever you have sorted it since. What you removed here stays away unless you press **Bring back**; a whole Space you let go of comes again, and the page names it before you press **Move in**. Links you had brought before Lointain kept note (0.8.0 and older), or as a plain list of Arc's folders, are found in whichever Space they are kept and stay there; the page says so, and one button brings them all the same. A Space you use already stays yours: another "Work" comes in beside it, as "Work 2".

| There | Here |
|---|---|
| Arc Spaces, Search Browser Spaces, other Chrome, Brave and Firefox profiles, Firefox containers with open tabs | Spaces, with their name, and their colour where the browser has one Lointain can read |
| Arc favorites (in each Space of their profile), pinned tabs of Chrome, Brave and Firefox, Search Browser pins | Pins |
| Arc pinned tabs, the bookmarks bar, Safari's Favorites (more than 12 loose ones go in a folder) | Kept links |
| Arc folders, bookmark folders, Safari's Reading List | Kept folders. A folder inside another becomes a folder of its own, two of the same name stay two ("Clients (2)"), and a folder joins one you have of its name |
| Tab groups | Regular folders, with the nearest colour |
| Open tabs, Arc's tabs of today | Tabs |
| Arc and Chrome splits | Splits |
| Tabs Arc or Search Browser had archived (Arc: the newest 200) | A kept folder |
| History, up to the last 20,000 pages | History |

What had no Space there (Chrome's, Firefox's or Safari's own bookmarks, pins and tabs) goes into the Space on screen. With more than 8 folders of bookmarks it gets a new Space named after the browser, so that they do not push New tab out of sight; on the page in Settings you can choose either.

Logins, passwords and extensions do not come: sign in again in each Space, and get your password manager from the welcome or **Settings → Extensions**. Also left behind: Safari's open tabs, tab groups and other profiles, what Chrome keeps only in encrypted files (it is named when there is any), Chrome's reading list, closed saved tab groups, Firefox's tags, Arc's easels, notes, boosts and Space icons, and bookmarks that are no web pages (bookmarklets, files), which are counted when it is done. Folder names are cut at 32 characters. **Only bookmarks**, on the same page, lists the folders of the browser's main profile; **Move in** takes every profile. Safari needs Full Disk Access, which **Move in** leads you to in System Settings; a bookmarks file works without it, but brings no history and no Reading List.

## When something goes wrong

- **After a crash.** Lointain opens again with your tabs, and a card in the corner soon offers to send a report. Press **Send report**, or close it and carry on: it is offered once for each crash, and until you quit you can still report it from **Send feedback**. A tab that stopped working has **Send a report** too.
- **Feedback.** Type *feedback* in **⌘T**, or use **Settings → General → Feedback**, to say what is broken or what you would like.
- **You see what is sent.** Nothing leaves your Mac before you press Send. **Read it all** shows the exact text: where Lointain stopped or how a page closed, any recent internal failures when you report something broken, what Lointain was doing in the last minutes (such as `tab.close` or `page loaded`), and your Lointain, macOS and Mac versions. Ideas send only your setup. It holds no page addresses, no page titles, nothing typed in a page, and nothing from private browsing. What you write yourself, and your email address if you give one, go with it.
- **Who reads it.** Only Lointain's maker, and the coding agent that helps them. Reports are deleted after 90 days.

## Install

Requires **macOS on Apple Silicon**. Frame translucency uses macOS 26 Liquid Glass and falls back on earlier macOS versions.

Download the `.dmg` from the [latest release](https://github.com/Wysnard/lointain/releases/latest), open it and drag Lointain onto Applications. Lointain is not notarized by Apple, so macOS stops it the first time you open it: go to **System Settings → Privacy & Security** and press **Open Anyway**. Homebrew, below, avoids that step.

Or build from source. Building requires Rust via `rustup` (uses `rust-toolchain.toml`), **CMake**, and **Ninja** (`brew install cmake ninja`), and takes a few minutes on the first build:

```sh
git clone https://github.com/Wysnard/lointain.git
cd lointain
scripts/install.sh
```

`scripts/install.sh` builds a release copy into `/Applications/Lointain.app`. Update later with `git pull && scripts/install.sh`. Pick Lointain in **System Settings → Desktop & Dock → Default web browser** to open links from other apps in Lointain. To try an isolated dev build without touching `/Applications`, run `scripts/run.sh` instead (see [Development](development.md)).

Homebrew (requires **macOS Sonoma 14+**) installs the app and strips quarantine:

```sh
brew tap Wysnard/lointain https://github.com/Wysnard/lointain
brew install --cask lointain
```
