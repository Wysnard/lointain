# Make it yours

[← Lointain](../README.md)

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
| `transparency` | `"medium"` | Desktop glass blur on the frame, and how much shows through a right-click menu: `"none"`, `"low"`, `"medium"`, `"high"`. Pages stay solid. |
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
| `[pages] scheme` | `"system"` | Light or dark for the whole of Lointain, websites and extension popups too: `"system"` (follows the Mac while Lointain runs), `"light"` or `"dark"`. [Why the key has this name](#light-or-dark). |
| `[private] look` | `"night"` | Private browsing frame: `"night"` (dark `#0B0A10`) or `"theme"` (Lointain's own look, light or dark, with the private marks). |
| `[downloads] folder` | `"~/Downloads"` | Folder where downloads save directly with no dialog. |
| `[downloads] sidebar` | `true` | Show active and recent download cards in the sidebar. |
| `[downloads] preview_pdfs` | `true` | Preview finished PDF downloads and local PDF paths in a Lointain tab. |
| `[mods] enabled` | `true` | Load `mods/*.luau` into the command bar. |

The `[ai]` table is unused: nothing reads it, so Settings, the bar and the CLI don't offer it. If your file has one, Lointain leaves it as it is.

Window size and position live in `window.json` beside these files and fit your connected displays on launch.

</details>

## Light or dark

One choice covers the window, websites and extension popups: System, Light or Dark, in Settings → Appearance, in the command bar, or as `[pages] scheme` in `config.toml`. System is the default, and Lointain turns when your Mac does, with no restart. You pick one colour per Space. In the dark Lointain works out a deep version of it, so a blue Space becomes navy. Private browsing keeps its own Night look either way.

The key is called `[pages] scheme` because it once set websites only. It kept its name so that your file still loads as it is, there is one place that says it, and an older Lointain can read it too. What you had written carries over:

| In your file | Then | Now |
|---|---|---|
| `"system"` | websites followed the Mac | so does the window |
| `"light"` | light websites | and a light window: nothing changes |
| `"dark"` | dark websites in a light window | a dark window too |
| `"theme"` | websites matched Lointain | the same as `"system"`: they always match now |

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

Settings → Shortcuts lists every command and its current key. In `keys.toml` each goes by its id (such as `bar.open`, `sidebar.toggle`, `split.focus_other`, and `extension.popup`).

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
- Resetting a Space: **Reset…** (the Space’s menu, Settings → General → Logins per Space, or **⌘T → Reset this Space’s logins and site data**) clears cookies, site data, saved passwords, autofill, site permissions, and Space-installed extensions. On the first Space, cookies clear immediately and saved passwords/autofill clear on next launch. Its Web Store extensions and shared site storage stay intact.
- Letting go vs. deleting: A Space on the shelf keeps its logins for as long as it is there. Deleting a Space, from the sidebar or the shelf, removes its logins.
- Unused jars: Lointain never deletes a Space's logins unless you explicitly delete, reset, or forget them. Orphaned jars stay on disk until you remove them in **Settings → General → Logins per Space** or with **⌘T → Forget unused logins…**.
- Upgrading: Upgrading from an older build copies your existing logins into each Space so you stay signed in, and each Space diverges from there.
- Private browsing (`⇧⌘N`): Uses an in-memory throwaway jar. Closing the last private tab, clicking **End**, or quitting wipes its cookies and history.

</details>
