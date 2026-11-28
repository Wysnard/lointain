# Lointain: plan

*Lointain* is French for "far-off, distant". Domain: `lointain.app` (unregistered when checked on 2026-11-27; register it before announcing anything).

A stylish desktop browser for people who miss Arc: a vertical sidebar, a Cmd+T command bar, real Chrome extensions, and a UI you (or your agent) can reshape. The UI is built with [Rune](https://github.com/anomalyco/rune). Pages are real Chromium via CEF. Agents drive it through [OpenCode Browse](https://github.com/anomalyco/browse), not through a bridge of our own.

Status: planning. Nothing is built yet. Revised 2026-11-27 after a review of the first draft (see §8 for what changed and why).

---

## 1. Goals

**v0 goals**
- A browser you can use daily on macOS (Apple Silicon): tabs, spaces, navigation, a vertical sidebar and a Cmd+T command bar.
- It looks and moves well. Rune draws everything except the page itself.
- Chrome extensions work: password managers, ad blockers, and OpenCode Browse.
- Agent-customizable. The look and parts of the UI live in files an agent can edit, reload and verify headlessly (screenshot + element tree).
- Standard formats for customization: design tokens, TOML config, and sandboxed Luau scripts with a documented API.

**Not in v0**
- An agent bridge of our own (MCP server, CDP proxy). OpenCode Browse covers page control.
- A harness hub (agents running inside the browser). T3 Code and the vendors' desktop apps already do this.
- Rune drawing over the page (blur over content, tab transitions inside the page area). The embedding in §3.1 rules it out.
- Windows and Linux builds, DRM / Widevine (Netflix), sync, a store for sharing mods.

---

## 2. Key decisions

| Area | Decision | Why |
|---|---|---|
| Browser UI | **Rune** (Rust, GPU-rendered) | Native, polished motion and effects. Headless `--snap` / `--tree` / `--script` lets agents verify their own UI edits. |
| Web engine | **CEF** via the [`cef` crate](https://github.com/tauri-apps/cef-rs) (CEF 158 when checked) | Real Chromium and real extensions. WKWebView has neither Chrome extensions nor CDP. |
| Embedding | **One frameless Chrome-style CEF window per tab**, attached as a child window of the Rune window | Extensions need Chrome style. On macOS, off-screen rendering and a client-provided parent view both force Alloy style, which has had no extension API since CEF M128. See §3.1. |
| Agent access | **OpenCode Browse** extension, installed like any other | Gives Claude Code, Codex, opencode and other MCP clients the real tabs and logins. It talks to its relay over a local WebSocket, so it needs no native-messaging setup. |
| Customization layer | **rune-luau** (sandboxed Luau VMs that build Rune UI, file-watch hot reload) + tokens + TOML | Users and agents customize without a Rust toolchain. CPU-time and memory limits come from Rune (250 ms, 64 MB by default). |
| Platform order | macOS first | Your machine. |
| Rust toolchain | Pin `1.99.1` (matches Rune's `rust-toolchain.toml`) | Local `rustc` is 1.82, so rustup will fetch it. |
| Rune version | Pin a `dev` revision (last checked: `0aa3895`, 2026-11-27) plus its `[patch.crates-io]` block | Rune is pre-release. `dev` is never rewritten. Bump deliberately. |

---

## 3. Architecture

```
┌──────────────────────────── lointain (main process) ────────────────────────────┐
│                                                                                 │
│  Rune main window                         Rune overlay windows (child windows)  │
│   ├─ Sidebar: spaces, pins, tabs           ├─ Command bar                       │
│   ├─ Toolbar: nav, URL, extension row      └─ Toasts, menus over the page       │
│   ├─ Luau mods in slots                                                         │
│   └─ Page slot (an empty rectangle) ◄── frame ──┐                               │
│                                                 │                               │
│  Browser core (Rust)                            │                               │
│   ├─ Tab/Space model, history, session restore  │                               │
│   ├─ Command registry (bar, keys, mods)         │                               │
│   └─ Engine adapter (trait) ──► one frameless Chrome-style CEF window per tab,  │
│                                 positioned over the page slot, below overlays   │
└─────────────────────────────────────────────────────────────────────────────────┘
          │ CEF subprocesses: renderer / GPU / utility (macOS "Helper" app bundles)
```

**Engine adapter trait.** Keep CEF behind a small trait: `create_tab`, `close_tab`, `set_frame`, `show` / `hide`, `navigate`, `on_title`, `on_url`, `on_favicon`, `extensions`, `trigger_extension_action`. The trait must not assume a texture or a child view, so the embedding can change later.

### 3.1 Embedding web content

Each tab is its own frameless CEF window showing only web content (no Chrome toolbar). We make it a child window of the Rune window and keep its frame equal to the page slot. Only the active tab's window is visible.

Why not the two strategies in the first draft:
- **Off-screen rendering into a Rune `NativeSurface`.** CEF 158's header: "Windowless rendering will always use Alloy style." No extensions.
- **A CEF child `NSView` inside the Rune window.** Same header, macOS: "Alloy style will always be used if `windowless_rendering_enabled` is true or if `parent_view` is provided." The issue tracking this (cef#3294) has been open since 2022.

What this embedding gives us for free: native input, IME, accessibility, drag-and-drop, `<select>` popups, context menus, and Chrome's own autofill and permission UI.

What it costs:
- Rune cannot draw on top of the page. Anything that floats over it (command bar, toasts, menus) is a separate Rune window ordered above the tab window.
- We resize the tab window whenever the page slot moves: window resize, sidebar collapse, split view.
- Headless snapshots show the UI with a hole where the page is.
- Extensions may see many one-tab windows instead of one window with tabs.

Reported precedent (not tested by us): the AppKit browser Cra does this on CEF 156.

### 3.2 Staying stylish without drawing over the page

- Sidebar, toolbar, tab list, hover and press states, and all motion are Rune.
- The command bar is a borderless transparent Rune window with a system-material backdrop, so it blurs the page behind it.
- Rounded page corners: round the tab window's content layer. To confirm in M1.
- Tab switches: swap window visibility, optionally with a short alpha fade.
- Sidebar collapse: animate in Rune and move the tab window's frame each frame. Jitter here is an M1 exit criterion.

---

## 4. Features (v0)

### 4.1 Command bar (Cmd+T / Cmd+L / Cmd+K)
- One input, ranked results from several sources: open tabs, history, bookmarks/pins, URL or search detection, commands (`New space`, `Toggle sidebar`, `Reload theme`…), and mods' commands.
- Fuzzy matching with frecency ranking. Fully keyboard-driven (↑/↓, Enter, Cmd+Enter = new tab, Esc).
- Cmd+T opens in "new tab" mode. Cmd+L edits the current tab's URL.
- Every result kind is a **command** in one registry. The bar, keybindings and Luau mods all invoke the same registry.

### 4.2 Shell
- Vertical sidebar: spaces, pinned tabs and today's tabs. Drag to reorder.
- Back/forward/reload, find in page, zoom, downloads (basic).
- Session restore. Separate cookie profile per space (CEF request contexts).
- Permission prompts and autofill come from Chrome style; restyle later if they clash.

### 4.3 Extensions
- Install by loading unpacked or through `chrome://extensions` first. Chrome Web Store install is unconfirmed on stock CEF; test in M1.
- A Rune-drawn extension row in the toolbar. Clicking a button fires the action through CDP `Extensions.triggerAction`; Chrome draws the popup.
- Known rough edges (reported in CEF's tracker, not tested by us): popups open about 2 s late (cef#4350, open); 1Password needs the user to add Lointain under "Connect to additional browsers".

### 4.4 Agent access
- OpenCode Browse is the bridge. Ship a one-step setup that installs the extension and runs `browse install`.
- Browse leans on `chrome.tabs.create`, `chrome.tabGroups` and `chrome.windows`. We must route extension-created tabs into our tab model, and decide what tab groups map to (a space, or a sidebar section). This is the main integration risk; test in M1.
- For UI work, agents use Rune's headless `--snap`, `--tree` and `--script` against fixture scenes. No server needed.

### 4.5 Customization (standardized)

| Layer | Format | Who edits | Reload |
|---|---|---|---|
| Theme | `theme.toml`: colors, radii, spacing, blur, motion presets, fonts | anyone | live |
| Keybindings + commands | `keys.toml`, `commands.toml` (commands can chain built-ins or call Luau) | anyone | live |
| Mods | `mods/<name>/init.luau` + `mod.toml` (name, version, permissions, slots) | anyone / agent | live (file watch) |
| Core UI | Rust in this repo | developers / agent | rebuild |

- Mods render into named **slots**: `sidebar.top`, `sidebar.bottom`, `newtab`, `panel.right`, `commandbar.results`, `statusbar`.
- `@browser` Luau API (versioned by us): read tabs and spaces, run commands, register commands, subscribe to events, read theme tokens. No page access.
- Mods also use Rune's `@rune/ui`, which is pre-release and unversioned. A Rune bump can break mods; say so in the mod docs.
- The config dir (`~/Library/Application Support/Lointain/`) is a git repo, so every edit can be diffed and reverted. Holding a key at launch starts **safe mode**, which skips mods.
- Bundled default theme and mods double as documentation and examples.

### 4.6 Security baseline
- Mods: Luau sandbox plus declared permissions. Erroring mods render an error card and never take down the browser.
- Web content never reaches the browser UI or Luau VMs directly. Only typed events pass through.
- No remote-debugging port. Agent access goes through the Browse extension, which has its own pairing, allowed-sites list and hand-back for logins and payments.
- Track CEF releases. CEF is at 158, which implies roughly two-week Chromium releases, so security updates are a standing job.

---

## 5. Repo layout (planned)

```
lointain/
├─ Cargo.toml              # workspace + Rune [patch.crates-io] pins
├─ rust-toolchain.toml     # 1.99.1
├─ crates/
│  ├─ app/                 # binary: Rune app, windows, wiring
│  ├─ ui/                  # browser UI views (sidebar, toolbar, command bar)
│  ├─ core/                # tabs/spaces model, history, command registry, session
│  ├─ engine/              # Engine trait + CEF adapter (tab windows, extensions)
│  └─ mods/                # rune-luau host: slots, @browser API, permissions
├─ defaults/               # bundled theme.toml, keys.toml, example mods
├─ spikes/                 # throwaway spikes (cef-tab-window, …)
├─ scripts/                # bundle/sign macOS app + CEF helpers
└─ docs/                   # mod API, architecture notes
```

`core`, `engine` and `mods` must not depend on Rune types beyond what `mods` needs to host scripts. That is the real protection against Rune churn; a `ui` wrapper crate is not.

---

## 6. Milestones

| # | Milestone | Done when |
|---|---|---|
| M0 | **Setup** | Toolchain pinned, Rune rev pinned, `rune new` app builds and `--snap` works. CEF binaries download via the `cef` crate. |
| M1 | **Embedding spike** (timeboxed ~2 weeks) | A bundled `.app` with CEF helpers. One frameless Chrome-style CEF window tracks a rectangle in a Rune window. All §6.1 criteria answered. |
| M2 | **Minimal shell** | Multiple tabs, vertical sidebar, navigation, window resize, fullscreen. A CI job bumps the `cef` crate, builds, smoke-tests (launch, load a page, load an extension), then signs, notarizes and publishes, so engine security updates are automatic from the first usable build. |
| M3 | **Command bar** | Cmd+T/L/K as an overlay window, tabs/history/URL/commands sources, command registry. Includes "Open in default browser" as the workaround for pages that need H.264 (stock CEF has no proprietary codecs). |
| M4 | **Extensions and agent access** | Extension row, popups, install flow, OpenCode Browse working end to end from Claude Code. |
| M5 | **Customization** | `theme.toml` live reload, keys/commands TOML, Luau mods in slots, safe mode, config-dir git history. |
| M6 | **Daily-driver polish** | Session restore, spaces with separate profiles, downloads, find-in-page, crash recovery, in-app updater (Sparkle-style, delta updates, stale-engine warning). |
| Later | | Proprietary codecs, Widevine/DRM, sync, Windows/Linux, mod sharing, a small MCP server for UI-level control (tabs, commands, theme). |

### 6.1 M1 exit criteria

Each one is a yes, a no, or a known workaround.

1. Rune's `NSApplication` (through its vendored winit) coexists with CEF, which expects the app to conform to `CefAppProtocol`. Check this first.
2. The tab window follows the page slot through window resize and an animated sidebar collapse without visible lag.
3. A Rune overlay window stays above the tab window, takes keyboard focus for the command bar, and blurs the page behind it.
4. Rounded corners on the page.
5. Fullscreen, Spaces and Mission Control treat the parent and child windows as one window.
6. uBlock Origin Lite loads and blocks. Its popup opens from a Rune-drawn button.
7. OpenCode Browse pairs, opens a tab that lands in our tab model, reads a page and clicks.
8. 1Password or Bitwarden unlocks and fills a login.
9. Chrome Web Store "Add to Chrome" works, or we know it does not.
10. Google account sign-in works. (Google has blocked sign-in from embedded browser frameworks before.)
11. An H.264 video plays, or we know it does not.
12. 120 Hz scrolling on a ProMotion display.

If 1, 2 or 7 fail with no workaround, stop and reconsider the engine (see §7, "If the spike fails").

---

## 7. Risks and open questions

- **Rune is pre-release.** It was five weeks old with 3,603 commits when checked, and takes no PRs (issues only). Mitigation: pin revs, bump on purpose, keep `core` and `engine` free of Rune.
- **Child-window embedding is the hardest part.** Geometry sync, z-order, focus and fullscreen behaviour all need to feel like one window. M1 exists to bound this.
- **Extension tab model.** One window per tab may confuse extensions that manage tabs, including Browse's use of tab groups.
- **Video.** Stock CEF builds lack proprietary codecs (H.264/AAC) and Widevine. YouTube works; much embedded video and all DRM streaming will not. A codec-enabled CEF means building Chromium ourselves for every release.
- **Google sign-in and Web Store.** Both are unverified on CEF.
- **macOS packaging.** CEF needs helper app bundles, a specific framework layout and code signing. cef-rs ships `bundle-cef-app`; use it from M1.
- **App size and memory.** CEF adds roughly 200 MB+ to the bundle. Use tab discarding for background tabs.
- **If the spike fails.** The proven route for a browser with full Chrome compatibility is a patched Chromium fork. Rune does not fit that route, so it would be a different project.

**Decided (2026-11-27)**
- Name: **Lointain** (`lointain.app`).
- macOS-only through v0.
- Chrome extensions are a v0 requirement.
- Embedding: one frameless Chrome-style CEF window per tab.
- Agent bridge: OpenCode Browse. No MCP server, CDP port or harness hub of our own in v0.
- Mods are local-only for v0. No sharing or registry.

---

## 8. What changed from the first draft

| First draft | Now | Why |
|---|---|---|
| Off-screen rendering into `NativeSurface`, child view as fallback | One Chrome-style CEF window per tab | Both original options force Alloy style on macOS, which has no extensions. |
| Extensions "not in v0" | v0 requirement | Password managers, ad blocking and Browse all depend on them. |
| Own MCP server, CLI and CDP passthrough (old M4) | OpenCode Browse | It already gives any MCP agent the real browser. A raw CDP port would also have bypassed every confirmation in the security section. |
| Harness hub (old M4b) | Dropped | A second product with no unique angle. |
| Rune composites over the page | Overlay windows | Follows from the embedding. |
| Bundling in M2 | Bundling in M1 | CEF subprocesses need the helper bundles to run at all. |

---

## 9. Next step

Prerequisites on the dev machine (checked 2026-11-27): rustup, Xcode and an arm64 Mac are present; **install `cmake` and `ninja`** (`brew install cmake ninja`), which `cef-dll-sys` needs.

Start **M0 + M1**: scaffold the workspace, pin the toolchain and Rune, add the `cef` crate, and build `spikes/cef-tab-window`. Answer §6.1 criterion 1 before anything else.
