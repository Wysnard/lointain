# Chromium and AppKit (`crates/engine`)

The rules for the whole repo are in the root `AGENTS.md`. These are the ones for this folder. Before changing Chromium's pump or the pointer code in `mac/mod.rs`: "Performance" in `crates/app/AGENTS.md`.

## Flows that involve Chromium: replay a trace

**Read `docs/agents/chromium-traces.md` before adding or changing a flow that reaches Chromium, a trace, or `crates/engine`.** The rules most tasks need:

- While it runs, the app reaches Chromium only through `lointain_engine::Engine` (`crates/engine/src/seam.rs`), so a whole flow runs headlessly against Chromium's recorded answers: `cargo test -p lointain --test engine_replay --test ui_flows`.
- After a Chromium (CEF) upgrade or a change in `crates/engine`: `scripts/bundle.sh`, then `scripts/check-traces.sh` (hidden, agents may run it).
- After a CEF upgrade or a change to `crates/core/src/ext_manage.rs`: `scripts/check-ext-api.sh`, the same way.
- A trace holds addresses, page titles, typed text and local paths: check it before committing it.
- Recording through the real app takes focus: only with the owner's OK.

## Pages hosted in the browser window (`LOINTAIN_HOST_VIEW=1`, off by default)

`mac/hosted.rs` says why and how. A page is still named by its `CefNSWindow`, but with the switch on that window is a stub nobody sees, so code in this folder:

- never calls `makeKeyWindow` or `isKeyWindow` on a page's window: `mac::focus` and `mac::is_key`.
- never reads `event.windowNumber()` to know which page an event is for: `hosted::page_number`.
- never takes a page's `contentView` or `alphaValue`: `hosted::place`, `mac::on_screen`, `mac::set_visible`, `mac::set_alpha`.

A change to pages, focus, keys or the pointer is checked both ways: every live check takes the switch, `LOINTAIN_HOST_VIEW=1 scripts/check-live.sh`. When the switch goes, so do `DisplaySyncState` and the pointer routing it replaces.
