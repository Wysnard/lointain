# Lointain: plan

*Lointain* is French for "far-off, distant". Domain: `lointain.app` (unregistered when checked on 2026-11-27; register it before announcing anything).

A stylish, customizable desktop browser. Its UI is built with [Rune](https://github.com/anomalyco/rune), it has an Arc-style Cmd+T command bar, and it is built to be driven by *your* agent (Claude Code, opencode, Codex…) instead of a built-in AI.

Status: planning. Nothing is built yet.

---

## 1. Goals

**v0 goals**
- A browser you can use daily on macOS (Apple Silicon): tabs, navigation, a vertical sidebar and a Cmd+T command bar.
- Agent-drivable from outside. Any harness can control pages and the browser UI over standard interfaces (CDP + MCP + a CLI). No model is bundled and no API key is required.
- Agent-customizable. The look and parts of the UI live in files an agent can edit, reload and verify headlessly (screenshot + element tree).
- Standard formats for customization: design tokens, TOML config, and sandboxed Luau scripts with a documented API.

**Not in v0**
- Windows and Linux builds (Rune supports them, so design for them but don't ship yet).
- Chrome extensions.
- DRM / Widevine (Netflix), sync, a built-in AI assistant.
- A store for sharing mods.

---

## 2. Key decisions

| Area | Decision | Why |
|---|---|---|
| Browser UI | **Rune** (Rust, GPU-rendered) | Native, polished motion and effects. Headless `--snap` / `--tree` / `--script` lets agents verify their own UI edits. |
| Web engine | **CEF** via [`cef` crate](https://github.com/tauri-apps/cef-rs) (tauri-apps/cef-rs, tracks Chromium stable) | Real Chromium: site compatibility, CDP for agents. WKWebView has no CDP and differs across OSes. |
| Customization layer | **rune-luau** (sandboxed Luau VMs that build Rune UI, file-watch hot reload) + tokens + TOML | Users and agents customize without a Rust toolchain or recompiling. Sandboxed with CPU-time and memory limits. |
| Agent interface | **CDP** (pages) + **MCP server** and **CLI** (browser UI) | Works with Playwright, chrome-devtools-mcp and any MCP harness on the user's own subscription. |
| Platform order | macOS first | Your machine. Rune's zero-copy `NativeSurface` (IOSurface) path is macOS. |
| Rust toolchain | Pin `1.99.1` (matches Rune's `rust-toolchain.toml`) | Rune needs edition 2024 and a recent compiler. Local `rustc` is 1.82, so rustup will fetch it. |
| Rune version | Pin a `dev` revision (last checked: `0aa3895`, 2026-11-27) plus its `[patch.crates-io]` block | Rune is pre-release. `dev` is never rewritten. Bump deliberately. |

---

## 3. Architecture

```
┌────────────────────────────── lointain (main process) ─────────────────────────────┐
│                                                                                    │
│  Rune app (UI thread)                                                              │
│   ├─ Chrome UI (Rust): window, sidebar, tab strip, command bar, toasts             │
│   ├─ Luau mods (rune-luau): sidebar widgets, panels, new-tab page  ← user/agent    │
│   ├─ Theme tokens + keybindings + commands (TOML)                  ← user/agent    │
│   └─ Web view element ── NativeSurface ◄── frames ─┐                               │
│                                                    │                               │
│  Browser core (Rust)                               │                               │
│   ├─ Tab/Space model, history, session restore     │                               │
│   ├─ Command registry (shared by bar, keys, MCP)   │                               │
│   └─ Engine adapter (trait) ──► CEF (OSR) ─────────┘   input/IME/scroll ──► CEF    │
│                                                                                    │
│  Agent bridge                                                                      │
│   ├─ MCP server (stdio + localhost HTTP, token auth)                               │
│   ├─ CLI `lointain` (talks to the running app over a local socket)                 │
│   └─ CDP passthrough: --remote-debugging-port (localhost only, opt-in)             │
└────────────────────────────────────────────────────────────────────────────────────┘
          │ CEF subprocesses: renderer / GPU / utility (macOS "Helper" app bundles)
```

**Engine adapter trait.** Keep CEF behind a small trait (`create_view`, `navigate`, `resize`, `send_input`, `on_frame`, `on_title`, `on_url`, `eval_js`…). That way the embedding strategy, or the engine itself (WKWebView or Servo later), can change without touching the UI.

### 3.1 Embedding web content: two strategies, decided by spike

**A. Off-screen rendering (OSR) with shared textures (preferred).**
CEF renders to a GPU texture (`OnAcceleratedPaint` gives an IOSurface on macOS). Wrap it as a CoreVideo buffer, push it into a Rune `NativeSurface` and draw it inside an element.
- Pros: Rune can composite over and around it (rounded corners, command bar blur over the page, transitions), and headless snapshots can include page content.
- Cons: we forward everything ourselves: mouse, keyboard, IME, scroll and gestures, cursor changes, `<select>` popups, drag-and-drop and focus. The shared-texture lifetime is only valid during the callback, so we may need a GPU copy.

**B. Windowed child view (fallback).**
CEF owns a native child `NSView` positioned over the Rune window (the "overlay slot" idea in Rune's `research/11-platform-shells.md`, which isn't built yet).
- Pros: CEF handles input and IME natively, so it's much less work.
- Cons: Rune UI can't draw over the page except as a separate overlay window, and geometry has to stay synced during resize and animation.

Exit criteria for the spike: 60 fps scrolling on a heavy page, typing with IME (Japanese input), video playback, `<select>` dropdowns, and a 2-tab switch with no flicker. If OSR fails these within the timebox, use B.

---

## 4. Features (v0)

### 4.1 Command bar (Cmd+T / Cmd+L / Cmd+K)
- One input, ranked results from several sources: open tabs, history, bookmarks/pins, URL or search detection, commands (`New space`, `Toggle sidebar`, `Reload theme`…), and mods' commands.
- Fuzzy matching with frecency ranking. Fully keyboard-driven (↑/↓, Enter, Cmd+Enter = new tab, Esc).
- Cmd+T opens in "new tab" mode. Cmd+L edits the current tab's URL.
- Every result kind is a **command** in one registry. The bar, keybindings, Luau mods and the MCP server all invoke the same registry.

### 4.2 Shell
- Vertical sidebar: spaces, pinned tabs and today's tabs. Drag to reorder.
- Back/forward/reload, find in page, zoom, downloads (basic), and permission prompts (camera, location).
- Session restore. Separate cookie profile per space (CEF request contexts).

### 4.3 Agent interface

Three layers, from lowest to highest level:

1. **CDP** (opt-in, localhost only). Playwright, `chrome-devtools-mcp` and Puppeteer can attach to the real, logged-in browser.
2. **MCP server and `lointain` CLI** for things CDP can't see:
   - `tabs.list / open / close / focus / move`, `spaces.*`
   - `commands.list / run`, `commandbar.open(query)`
   - `ui.screenshot` (the whole window, including the chrome UI), `ui.tree` (Rune element tree as JSON)
   - `mods.list / reload / errors`, `theme.get / set_token`
   - `page.read` (title, URL, readable text) and `page.eval` (gated, see 4.6)
3. **Headless dev mode.** Rune's `--snap`, `--tree` and `--script` against fixture scenes, so an agent can test UI changes without a window. Web views are stubbed with a placeholder frame.

Harness setup must be one line, for example `claude mcp add lointain -- lointain mcp`.

### 4.4 Customization (standardized)

| Layer | Format | Who edits | Reload |
|---|---|---|---|
| Theme | `theme.toml`: colors, radii, spacing, blur, motion presets, fonts | anyone | live |
| Keybindings + commands | `keys.toml`, `commands.toml` (commands can chain built-ins or call Luau) | anyone | live |
| Mods | `mods/<name>/init.luau` + `mod.toml` (name, version, permissions, slots) | anyone / agent | live (file watch) |
| Core UI | Rust in this repo | developers / agent | rebuild |

- Mods render into named **slots**: `sidebar.top`, `sidebar.bottom`, `newtab`, `panel.right`, `commandbar.results`, `statusbar`.
- `@browser` Luau API (versioned): read tabs and spaces, run commands, register commands, subscribe to events, read theme tokens. No raw page access unless the permission is granted in `mod.toml`.
- The config dir (`~/Library/Application Support/Lointain/`) is a git repo, so every edit, by agent or person, can be diffed and reverted. Holding a key at launch starts **safe mode**, which skips mods.
- Bundled default theme and mods double as documentation and examples.

### 4.5 Harness hub (agents inside the browser)

Section 4.3 lets an outside agent drive the browser. The hub is the reverse: the browser hosts *your* agent harness in its own panel. The model is [T3 Code](https://github.com/pingdotgg/t3code), which puts one UI over Claude Code, Codex, opencode and others, each running on its own login or subscription.

- **Provider adapter trait** (Rust): `start_session`, `prompt`, `cancel`, a stream of events (text deltas, tool calls, plans), `permission_request` → UI → `permission_response`, plus model and mode selection.
- **First adapter: [ACP](https://github.com/agentclientprotocol/agent-client-protocol)** (Agent Client Protocol, JSON-RPC over stdio, Rust SDK available). One adapter covers several harnesses:
  - opencode (native `opencode acp`)
  - Claude Code (via the Claude Code ACP adapter)
  - Codex (via `codex-acp`)
  - Gemini CLI and others that speak ACP
- **Native adapters later**, only where ACP loses features. T3 Code does this per provider; see `apps/server/src/orchestration-v2/Adapters/` and `ProviderAdapterRegistry.ts` in its repo.
- **Wiring the browser in:** when the hub starts a session, it passes the browser's own MCP server (4.3) to the harness. ACP sessions accept MCP servers, so the agent automatically gets `tabs.*`, `commands.*`, `ui.screenshot`, `page.read` and CDP.
- **UI:** a Rune agent panel (`panel.right` slot), plus "Ask <agent>…" in the command bar. It shows a harness picker, streaming transcript, tool-call cards and permission prompts. Rune-kit has transcript and markdown components to reuse.
- **No credentials in the browser.** Each harness uses its own CLI login. Check each provider's terms for subscription use through a third-party client.

### 4.6 Security baseline
- Mods: Luau sandbox (Rune's CPU-time and heap limits) plus declared permissions. Crashing or erroring mods render an error card and never take down the browser.
- Web content never reaches the chrome UI or Luau VMs directly. Only typed events pass through.
- Agent bridge: localhost only, a per-launch token, and a visible "agent connected" indicator with a kill switch. `page.eval`, form submission on new origins, downloads and permission grants require confirmation (configurable).
- CDP is off by default. When on, show the indicator.
- Track CEF releases. Security updates are a recurring job, not a one-off.

---

## 5. Repo layout (planned)

```
lointain/
├─ Cargo.toml              # workspace + Rune [patch.crates-io] pins
├─ rust-toolchain.toml     # 1.99.1
├─ crates/
│  ├─ app/                 # binary: Rune app, windows, wiring
│  ├─ ui/                  # chrome UI views (sidebar, command bar, tab view)
│  ├─ core/                # tabs/spaces model, history, command registry, session
│  ├─ engine/              # Engine trait + CEF adapter (OSR + input forwarding)
│  ├─ mods/                # rune-luau host: slots, @browser API, permissions
│  ├─ agent/               # MCP server, local socket protocol
│  ├─ hub/                 # harness hub: provider adapter trait, ACP adapter
│  └─ cli/                 # `lointain` CLI
├─ defaults/               # bundled theme.toml, keys.toml, example mods
├─ spikes/                 # throwaway spikes (cef-osr, …)
├─ scripts/                # bundle/sign macOS app + CEF helpers
└─ docs/                   # mod API, agent API, architecture notes
```

---

## 6. Milestones

| # | Milestone | Done when |
|---|---|---|
| M0 | **Setup** | Toolchain pinned, Rune rev pinned, `rune new` app builds and `--snap` works. CEF binaries download via the `cef` crate. |
| M1 | **Embedding spike** (timeboxed ~1 week) | One CEF page inside a Rune window, scrolling, clicking and typing. OSR vs windowed decided against the §3.1 exit criteria. |
| M2 | **Minimal shell** | Multiple tabs, vertical sidebar, navigation, window resize, macOS `.app` bundle with CEF helper processes. |
| M3 | **Command bar** | Cmd+T/L/K, tabs/history/URL/commands sources, command registry. |
| M4 | **Agent bridge** | MCP server + `lointain` CLI + opt-in CDP. Claude Code can open tabs, run commands and screenshot the UI. |
| M4b | **Harness hub** | ACP adapter + agent panel. opencode and Claude Code sessions run inside the browser with its MCP server attached, and permission prompts work. |
| M5 | **Customization** | `theme.toml` live reload, keys/commands TOML, Luau mods in slots, safe mode, config-dir git history. |
| M6 | **Daily-driver polish** | Session restore, spaces with separate profiles, downloads, permission prompts, find-in-page, crash recovery. |
| Later | | Widevine/DRM, proprietary codecs, extensions, Windows/Linux, mod sharing, auto-update. |

---

## 7. Risks and open questions

- **Rune is pre-release.** APIs change often and it takes no PRs (issues only). Mitigation: pin revs, bump on purpose, and keep Rune behind our `ui` crate.
- **CEF OSR integration is the hardest part** (input, IME, popups, texture lifetime). The M1 spike exists to bound this risk early.
- **cef-rs maturity on macOS OSR / shared textures** has not been checked yet. Verify in M1.
- **macOS packaging.** CEF needs helper app bundles, specific framework layout and code signing. Budget time in M2.
- **Video and DRM.** Stock CEF builds typically lack proprietary codecs (H.264/AAC) and Widevine, so some video sites won't play and Netflix won't work. A custom CEF build with proprietary codecs is possible. Widevine needs licensing and CDM handling. Deferred, but known.
- **App size and memory.** CEF adds roughly 200 MB+ to the bundle. Use tab discarding for background tabs.
- **Two GPU stacks** (Rune's wgpu/Metal and Chromium's GPU process) on one window. Measure frame pacing in M1.

**Decided (2026-11-27)**
- Name: **Lointain** (`lointain.app`).
- macOS-only through v0.
- Mods are local-only for v0. No sharing or registry.
- Harness support follows T3 Code's approach: one adapter layer over all harnesses, ACP first (§4.5).

**Open questions**
1. ACP coverage: how much do Claude Code and Codex lose over ACP compared with their native protocols? Study T3 Code's adapters before M4b.

---

## 8. Next step

Start **M0 + M1**: scaffold the workspace, pin the toolchain and Rune, add the `cef` crate, and build `spikes/cef-osr` to put one live web page into a Rune `NativeSurface`.
