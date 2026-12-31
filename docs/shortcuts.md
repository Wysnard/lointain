# Keyboard shortcuts

[← Lointain](../README.md)

- **To go somewhere:** `⌃⌘` with `↑` `↓` for tabs, `←` `→` or a number for Spaces.
- **To split the page:** `⌥⌘`.
- **To keep or let go:** `⌘` for the tab, `⌃` for its folder, `⇧⌘` for the Space.

The page gets `⌘D`, `⌃D` and `⌃W` first, so a web terminal or a web app keeps its own use of them, and `⌃D` still deletes forward in a text field. `⌃W` never lets go of a folder while you type in a text field. This stays true if you give these commands other keys.

Every shortcut can be rebound or cleared in **Settings → Shortcuts (`⌘,`)** or `keys.toml`. The command bar displays your current binding next to each command.

| Key | Action |
|---|---|
| `⌘T` | Open command bar (`⌘K` stays free for web apps) |
| `⌘L` | Edit the current address in the command bar |
| `Tab` / `⇧Tab`, `→` | In the bar: cycle results / accept completion or open follow-up options |
| `⌘↵` / `⇧⌘↵` | In the bar: open result in a new tab / open result in Private browsing |
| `⌥↵` | In the bar: hand what you typed to your agent. Elsewhere: open it to type, then go between it and the page. **Esc** makes it small. While it only works, a page that uses `⌥↵` keeps it |
| `⌥⇧↵` | In the bar, while your agent works: make it the next task |
| `⌘1`…`⌘9` | In the bar: run the numbered row (rows that just moved, and rows that delete something, don't answer to a number) |
| `⌘F` | Find in page (`Enter` next, `⇧Enter` previous, `Esc` clear) |
| `⌘W` / `⇧⌘T` | Close tab / bring back the last thing that left, a tab, a folder or a Space (press again to go further back) |
| `⌘D` / `⌃D` | Keep the tab / keep its folder (press again to stop keeping) |
| `⌃W` / `⇧⌘W` | Let go of the tab's folder, with Undo / let go of the Space, asking first |
| `⌘1`…`⌘8`, `⌘9` | With the bar closed: jump to tab *n* (`⌘9` jumps to the last tab. A split counts as one, press again for its other side. Tabs in a closed folder, or in one an agent works in, are skipped. Hold `⌘` to see the numbers) |
| `1`…`6` | On the start screen: open the recent page with that number, or go to its tab |
| `⌃Tab` / `⌃⇧Tab`, `⌃⌘↓` / `⌃⌘↑` | Next / previous tab |
| `⌥⇧⌘↓` / `⌥⇧⌘↑` | Move tab down / up |
| `⌃⌘→` / `⌃⌘←` | Next / previous Space (or two-finger swipe on the sidebar, above the Space dots) |
| `⌃⌘1`…`⌃⌘9` | Go to Space *n*, in the order of the dots |
| `⌘N` / `⇧⌘N` | New Space / toggle Private browsing |
| `⌥⌘T` / `⌥⌘\` | New tab in a split / toggle side-by-side vs. stacked split |
| `⌘S` | Show or hide sidebar (pause at window edge to peek) |
| `⌥⌘S` | Move the keys to the sidebar: `↑` `↓` move, `↵` opens, `K` keeps or stops keeping, `L` closes a tab or lets go of a folder or kept link (with Undo), `←` `→` close and open a folder, `Esc` or `⌥⌘S` goes back |
| `⌘,` / `⌘Y` | Open Settings (`lointain://settings`) / History, with the shelf beside the pages (`lointain://history`) |
| `⌘R`, `⌘[`, `⌘]` | Reload, back, forward |
| `⌘=` / `⌘-` / `⌘0` | Zoom in / out / reset. In Settings and History: Lointain's own text, larger / smaller / default |
| `⇧⌘C` | Copy current page URL |
| `⌃⌘.` | Dismiss toast notification (`Esc` when sidebar has focus) |
