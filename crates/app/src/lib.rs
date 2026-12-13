//! Lointain: Rune draws the browser; Chromium draws the page.

pub mod ai;
pub mod appearance;
pub mod bar;
pub mod cli;
pub mod default_browser;
pub mod downloads;
pub mod drag;
pub mod extensions;
pub mod files;
pub mod find;
pub mod icons;
pub mod ipc;
pub mod look;
pub mod migrate;
pub mod mods;
pub mod moves;
pub mod overlay;
pub mod poke;
pub mod private;
pub mod settings;
pub mod split;
pub mod state;
pub mod suggest;
pub mod toast;
pub mod view;
pub mod welcome;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use lointain_engine::seam::Host;
use rune::{AppSpec, Cx, El, KeyEvent, Tx};
use state::State;


pub const WINDOW: (f32, f32) = (1320.0, 860.0);

thread_local! {
    /// The state `init` hands to Rune: built in `main` before the window exists.
    pub static INITIAL: RefCell<Option<State>> = const { RefCell::new(None) };
    pub static BAR_WINDOW: RefCell<Option<rune::WindowHandle>> = const { RefCell::new(None) };
    pub static DRAG_WINDOW: RefCell<Option<rune::WindowHandle>> = const { RefCell::new(None) };
    pub static TOAST_WINDOW: RefCell<Option<rune::WindowHandle>> = const { RefCell::new(None) };
    pub static SUGGESTER: RefCell<Option<suggest::Suggester>> = const { RefCell::new(None) };
}

/// Set from `main` once the live suggest worker is ready to be attached to `State`.
pub static HAS_SUGGESTER: AtomicBool = AtomicBool::new(false);

/// Set from the watcher thread when a config file changed.
pub static FILES_CHANGED: AtomicBool = AtomicBool::new(false);

/// Set from the watcher thread when Chromium's extension preferences changed.
pub static EXTENSIONS_CHANGED: AtomicBool = AtomicBool::new(false);

fn init() -> State {
    INITIAL.with(|i| i.borrow_mut().take()).unwrap_or_else(State::demo)
}

/// Named starting states for headless snapshots (`--scene NAME`).
pub const SCENES: &[(&str, fn(&mut State))] = &[
    ("demo", |_| {}),
    ("bar", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("wik");
    }),
    // Multi-word search: search row leads even with a tab and history sharing the words.
    ("bar-search", |s| {
        let sp = s.b.active_space;
        let id = s.b.new_tab(sp, "https://rust-lang.github.io/async-book/").unwrap();
        let tab = s.b.tab_mut(id).unwrap();
        tab.title = "Rust async book — Asynchronous Programming".into();
        tab.loading = false;
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("rust async");
        s.bar.last_len = s.bar.query.text.len();
    }),
    // Inline host completion from visited history ("gi" -> "github.com" with "thub.com" muted).
    ("bar-complete", |s| {
        for i in 0..8 {
            lointain_core::session::visit(&mut s.history, "https://github.com/anomalyco/rune", "anomalyco/rune: a GPU UI framework", 20 + i, 1000);
        }
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("gi");
        s.bar.last_len = s.bar.query.text.len();
    }),
    // Multi-word search with canned suggestion rows directly under the search row.
    ("bar-suggest", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("rust async");
        s.bar.last_len = s.bar.query.text.len();
        s.bar.suggestions = vec![
            "rust async trait".into(),
            "rust async await".into(),
            "rust async runtime".into(),
            "rust async book".into(),
        ];
    }),
    // Unscoped command bar with a Command as the top hit (its key cap and the ⇥ options cue).
    ("bar-command", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("new space");
        s.bar.last_len = s.bar.query.text.len();
    }),
    // Settings Tab follow-up scope in the command bar: browse & toggle/edit every config key.
    ("bar-settings", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Settings));
        s.bar.query = rune::TextEdit::new("");
    }),
    // Nested SettingEdit scope for an enum setting (Page colour scheme).
    ("bar-setting-edit", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::SettingEdit("pages.scheme")));
        s.bar.query = rune::TextEdit::new("");
    }),
    // Shortcuts Tab follow-up scope in the command bar.
    ("bar-shortcuts", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Shortcuts));
        s.bar.query = rune::TextEdit::new("");
    }),
    // Right-side sidebar layout (`[sidebar] side = "right"`) with Settings -> General open.
    ("sidebar-right", |s| {
        s.config.sidebar.side = "right".into();
        s.open_settings_section(crate::settings::Section::General);
    }),
    // Mixed results under section headings: a tab, commands with their keys, history, search.
    ("bar-new", |s| {
        let sp = s.b.active_space;
        let id = s.b.new_tab(sp, "https://blog.rust-lang.org/2026/12/11/Rust-1.92.0/").unwrap();
        let tab = s.b.tab_mut(id).unwrap();
        tab.title = "What's new in Rust 1.92".into();
        tab.loading = false;
        lointain_core::session::visit(&mut s.history, "https://news.ycombinator.com/newest", "Hacker News — newest", 20, 1000);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("new");
        s.bar.last_len = s.bar.query.text.len();
    }),
    // Search target picker after pressing Tab on an empty bar (engines, split, private).
    ("bar-scope-search", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::SearchPicker);
        s.bar.saved_query = String::new();
        s.bar.query = rune::TextEdit::new("");
    }),
    // Search target picker after pressing Esc from Wikipedia with "rust async" typed (carried query).
    ("bar-scope-search-carried", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::SearchPicker);
        s.bar.saved_query = "rust async".into();
        s.bar.query = rune::TextEdit::new("");
        s.bar.sel = 2; // Wikipedia stays highlighted
    }),
    // Search query chip after picking Wikipedia from the empty-bar Tab search picker.
    ("bar-scope-search-query", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::SearchQuery { target: lointain_core::scope::SearchTarget::Site("Wikipedia") });
        s.bar.saved_query = String::new();
        s.bar.query = rune::TextEdit::new("rust async");
        s.bar.last_len = s.bar.query.text.len();
    }),
    // Command follow-up after pressing Tab on "New space" (name input).
    ("bar-scope-new-space", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::NewSpace));
        s.bar.saved_query = "new space".into();
        s.bar.query = rune::TextEdit::new("Design");
        s.bar.last_len = s.bar.query.text.len();
    }),
    // Command follow-up after pressing Tab on "Colour and transparency".
    ("bar-scope-colour", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Appearance));
        s.bar.saved_query = "colour".into();
        s.bar.query = rune::TextEdit::new("");
        s.bar.sel = 2;
    }),
    // Command follow-up after pressing Tab on "Delete this space" (rose danger confirmation).
    ("bar-scope-delete", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::DeleteSpace));
        s.bar.saved_query = "delete this space".into();
        s.bar.query = rune::TextEdit::new("");
    }),
    // Private Night dark mode with a Command as the top hit (the lavender marker and verb).
    ("bar-private-command", |s| {
        demo_private(s);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("reload");
        s.bar.last_len = s.bar.query.text.len();
    }),
    // Private Night dark mode with a Search query as the top hit.
    ("bar-private-search", |s| {
        demo_private(s);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("rust async");
        s.bar.last_len = s.bar.query.text.len();
    }),
    // Long query inside a scoped SearchQuery chip (verifies horizontal scroll & Back button stay inside card).
    ("bar-long-scoped", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::SearchQuery { target: lointain_core::scope::SearchTarget::Site("Google") });
        s.bar.saved_query = String::new();
        s.bar.query = rune::TextEdit::new("a very long query that should scroll cleanly inside the bar without hiding the back button");
        s.bar.last_len = s.bar.query.text.len();
    }),
    // A tab held directly over its drop slot (honest real-drag alignment, not staged apart).
    ("drag-reorder", |s| {
        let t = s.b.current().tabs[2];
        s.drag = Some(drag::Drag { at: Some([128.0, 260.0]), ..drag::Drag::at(t, drag::Spot::Gap { pinned: false, gap: 0 }) });
    }),
    ("drag-pin", |s| {
        let t = s.b.current().tabs[0];
        s.drag = Some(drag::Drag { at: Some([126.0, 148.0]), ..drag::Drag::at(t, drag::Spot::Gap { pinned: true, gap: 1 }) });
    }),
    // A tab dragged over the bottom seam of a split row in today's list (landing after both split tabs).
    ("drag-split-row", |s| {
        let sp = s.b.active_space;
        let extra = s.b.new_tab(sp, "https://docs.rs/").unwrap();
        s.b.tab_mut(extra).unwrap().title = "Docs.rs — Rust docs".into();
        s.b.tab_mut(extra).unwrap().loading = false;
        let tabs: Vec<_> = s.b.current().tabs.clone();
        s.b.split(tabs[0], tabs[1], lointain_core::Side::Right).unwrap();
        // Drag the last tab (index 3) up to gap 2 (right below the split row).
        s.drag = Some(drag::Drag { at: Some([128.0, 326.0]), ..drag::Drag::at(tabs[3], drag::Spot::Gap { pinned: false, gap: 2 }) });
    }),
    // A pinned tab dragged over a pinned split pair (`pin_pair`), opening a slot beside it.
    ("drag-pin-pair", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.pin(tabs[2]).unwrap();
        s.b.split(tabs[0], tabs[1], lointain_core::Side::Right).unwrap();
        s.drag = Some(drag::Drag { at: Some([68.0, 186.0]), ..drag::Drag::at(tabs[2], drag::Spot::Gap { pinned: true, gap: 0 }) });
    }),
    ("drag-pin-empty", |s| {
        let w = s.b.spaces[1].id;
        s.b.switch_space(w).unwrap();
        let t = s.b.current().tabs[1];
        s.drag = Some(drag::Drag { at: Some([126.0, 108.0]), ..drag::Drag::at(t, drag::Spot::Gap { pinned: true, gap: 0 }) });
    }),
    ("drag-space", |s| {
        let t = s.b.current().tabs[1];
        let w = s.b.spaces[1].id;
        s.drag = Some(drag::Drag { at: Some([78.0, 834.0]), ..drag::Drag::at(t, drag::Spot::Space(w)) });
    }),
    ("bar-empty", |s| {
        s.bar.open = true;
        s.bar_inline = true;
    }),
    // Split view: Hacker News (active, right) beside the Wikipedia page.
    ("split", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Right).unwrap();
    }),
    // Two of today's tabs in a split: one row in the sidebar for the pair.
    ("split-group", |s| {
        let tabs: Vec<_> = s.b.current().tabs.clone();
        s.b.split(tabs[1], tabs[0], lointain_core::Side::Left).unwrap();
        let _ = s.b.select_tab(tabs[1]);
    }),
    ("split-stacked", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Bottom).unwrap();
    }),
    // A tab pulled horizontally to the sidebar's right edge toward the page (just before crossing
    // onto the page at x=252, a reachable live state).
    ("drag-out-of-sidebar", |s| {
        let t = s.b.current().tabs[2];
        s.drag = Some(drag::Drag { tab: t, over: None, last: None, at: Some([246.0, 260.0]), grab: [110.0, 17.0] });
    }),
    // A tab dragged over the page's right edge: the page keeps the left half.
    ("split-drop", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.drag = Some(drag::Drag { tab: tabs[2], over: None, last: None, at: Some([980.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Right));
        s.preview_t = 1.0;
    }),
    // A tab dragged near the page's top edge: stacked split preview.
    ("split-drop-top", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.drag = Some(drag::Drag { tab: tabs[2], over: None, last: None, at: Some([780.0, 90.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Top));
        s.preview_t = 1.0;
    }),
    // A third tab dragged over an existing split's right pane: replace preview.
    ("split-drop-replace", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Right).unwrap();
        s.drag = Some(drag::Drag { tab: tabs[2], over: None, last: None, at: Some([980.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Right));
        s.preview_t = 1.0;
    }),
    // A split's own partner dragged onto the opposite pane: swap preview.
    ("split-drop-swap", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Right).unwrap();
        s.drag = Some(drag::Drag { tab: tabs[1], over: None, last: None, at: Some([440.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[1], lointain_core::Side::Left));
        s.preview_t = 1.0;
    }),
    // Private dark night look split drop preview (verifies contrast on dark surfaces).
    ("split-drop-private", |s| {
        demo_private(s);
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.drag = Some(drag::Drag { tab: tabs[2], over: None, last: None, at: Some([980.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Right));
        s.preview_t = 1.0;
    }),
    // Half way through the page's move aside (static mid-slide frame for snapshots.sh).
    ("split-drop-moving", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.drag = Some(drag::Drag { tab: tabs[2], over: None, last: None, at: Some([420.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Left));
        s.preview_t = 0.55;
    }),
    // Live animated slide from 0 to 1 over PREVIEW_SECS (sample at --at 0.04, 0.10, 0.20).
    ("split-drop-slide", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.drag = Some(drag::Drag { tab: tabs[2], over: None, last: None, at: Some([420.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Left));
        s.preview_t = 0.0;
        s.preview_start = Some(f64::NAN);
    }),
    ("split-bar", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.mode = state::BarMode::SplitWith;
    }),
    ("start", |s| {
        // A space with no tabs: the start screen.
        if let Some(id) = s.b.spaces.iter().find(|sp| sp.tabs.is_empty() && sp.pinned.is_empty()).map(|sp| sp.id) {
            let _ = s.b.switch_space(id);
        }
    }),
    ("find", |s| {
        s.bar.open = true;
        s.bar.mode = state::BarMode::Find;
        s.bar.query = rune::TextEdit::new("browser");
        s.find.searched = "browser".into();
        s.find.found = Some(find::Found { count: 12, active: 3 });
        s.bar_inline = true;
    }),
    ("extensions", |s| {
        demo_extensions(s);
        // Open Bitwarden's extension page as the active tab so its sidebar tile is highlighted.
        let sp = s.b.active_space;
        if let Ok(id) = s.b.new_tab(sp, "chrome-extension://nngceckbapebfimnlniiiahkandclblb/popup/index.html") {
            if let Some(t) = s.b.tab_mut(id) {
                t.title = "Bitwarden Password Manager".into();
                t.loading = false;
            }
            let _ = s.b.select_tab(id);
        }
    }),
    ("extensions-bg", |s| {
        demo_extensions(s);
        // Open Bitwarden in the background, then stay on Figma so the bottom open-pill shows on B.
        let sp = s.b.active_space;
        let figma = s.b.current().active;
        if let Ok(id) = s.b.new_tab(sp, "chrome-extension://nngceckbapebfimnlniiiahkandclblb/popup/index.html")
            && let Some(t) = s.b.tab_mut(id)
        {
            t.title = "Bitwarden Password Manager".into();
            t.loading = false;
        }
        if let Some(f) = figma {
            let _ = s.b.select_tab(f);
        }
    }),
    ("bar-extensions", |s| {
        demo_extensions(s);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("bit");
        s.bar.last_len = s.bar.query.text.len();
    }),
    ("bar-extensions-open", |s| {
        demo_extensions(s);
        let sp = s.b.active_space;
        let figma = s.b.current().active;
        if let Ok(id) = s.b.new_tab(sp, "chrome-extension://nngceckbapebfimnlniiiahkandclblb/popup/index.html")
            && let Some(t) = s.b.tab_mut(id)
        {
            t.title = "Bitwarden Password Manager".into();
            t.loading = false;
        }
        if let Some(f) = figma {
            let _ = s.b.select_tab(f);
        }
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("bit");
        s.bar.last_len = s.bar.query.text.len();
    }),
    ("bar-scope-extensions", |s| {
        demo_extensions(s);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Extensions));
        s.bar.query = rune::TextEdit::new("");
    }),
    ("extensions-private", |s| {
        demo_private(s);
        demo_extensions(s);
    }),
    ("extensions-many", |s| {
        demo_extensions(s);
        for i in 4..12 {
            s.extensions.push(extensions::Extension {
                id: format!("{i:0>32}"),
                name: format!("Extension {i}"),
                page: Some("popup.html".into()),
                popup: true,
                icon: None,
            });
        }
    }),
    ("downloads", |s| {
        demo_extensions(s);
        demo_downloads(s);
    }),
    ("pdf-tab", |s| {
        let sp = s.b.active_space;
        if let Ok(id) = s.b.new_tab(sp, "file:///Users/you/Downloads/Quarterly%20Report.pdf") {
            if let Some(t) = s.b.tab_mut(id) {
                t.title = "Microsoft Word - Q4_Draft_FINAL.docx".into();
                t.loading = false;
            }
            let _ = s.b.select_tab(id);
        }
        demo_downloads(s);
        s.downloads.push(downloads::Item {
            id: 4,
            name: "Q4-Invoice.pdf".into(),
            path: "/Users/you/Downloads/Q4-Invoice.pdf".into(),
            received: 2_400_000,
            total: 2_400_000,
            speed: 0,
            state: lointain_engine::DownloadState::Done,
            started: std::time::Instant::now(),
            url: "https://example.com/Q4-Invoice.pdf".into(),
            private: false,
        });
    }),
    ("pdf-tab-private", |s| {
        demo_private(s);
        let sp = s.b.active_space;
        if let Ok(id) = s.b.new_tab(sp, "https://example.com/confidential-brief.pdf") {
            if let Some(t) = s.b.tab_mut(id) {
                t.title = "confidential-brief.pdf".into();
                t.loading = false;
            }
            s.secure.insert(id, true);
            let _ = s.b.select_tab(id);
        }
    }),
    ("bar-pdf", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("~/Documents/Quarterly Report 2026.pdf");
    }),
    ("settings-downloads", |s| {
        s.open_settings();
        s.settings.section = settings::Section::General;
        s.settings.search = rune::TextEdit::new("downloads");
    }),
    ("bar-keys", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("tab");
    }),
    ("small-downloads", |s| {
        demo_extensions(s);
        demo_downloads(s);
        s.notify("Transparency: Medium");
    }),
    ("keys-typo", |s| {
        let e = lointain_core::keys::Keymap::parse("sidebar.toggle = \"cmd+s+\"\n", &[]).unwrap_err();
        s.warn(e);
    }),
    ("sidebar-sliding", |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.45;
    }),
    // The palette button's panel: the space's colour and the transparency.
    ("appearance", |s| {
        s.appearance_open = true;
    }),
    // The appearance panel inside private browsing: swatches hidden, only transparency shown.
    ("appearance-private", |s| {
        demo_private(s);
        s.appearance_open = true;
    }),
    // A space in a colour of its own, the panel open on it.
    ("colour-own", |s| {
        let id = s.b.active_space;
        s.b.set_color(id, lointain_core::SpaceColor::Own("#F2A65A".into())).unwrap();
        s.appearance_open = true;
    }),
    // The second space: its palette colour washes the frame.
    ("work", |s| {
        let w = s.b.spaces[1].id;
        s.b.switch_space(w).unwrap();
    }),
    ("bar-colour", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("colour #f2a65a");
    }),
    ("bar-colour-list", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("colour");
    }),
    ("private", demo_private),
    ("private-start", |s| {
        s.b.open_private("Private");
    }),
    ("private-theme", |s| {
        s.config.private.look = "theme".into();
        demo_private(s);
    }),
    ("private-bar", |s| {
        demo_private(s);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("priv");
    }),
    ("private-no-sidebar", |s| {
        demo_private(s);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    }),
    ("private-ended", |s| {
        demo_private(s);
        s.end_private(); // sweep: allow, a headless scene's starting state, not app behaviour
    }),
    ("no-sidebar", |s| {
        demo_extensions(s);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    }),
    ("settings", |s| {
        demo_extensions(s);
        s.open_settings();
    }),
    ("settings-search", |s| {
        s.open_settings();
        s.settings.section = settings::Section::General;
    }),
    ("settings-shortcuts", |s| {
        s.open_settings();
        s.settings.section = settings::Section::Shortcuts;
    }),
    ("settings-extensions", |s| {
        demo_extensions(s);
        let sp = s.b.active_space;
        if let Ok(id) = s.b.new_tab(sp, "chrome-extension://nngceckbapebfimnlniiiahkandclblb/popup/index.html")
            && let Some(t) = s.b.tab_mut(id)
        {
            t.title = "Bitwarden Password Manager".into();
            t.loading = false;
        }
        s.open_settings();
        s.settings.section = settings::Section::Extensions;
    }),
    ("settings-private", |s| {
        demo_private(s);
        s.open_settings();
    }),
    ("settings-split", |s| {
        demo_extensions(s);
        let page = s.b.current().active.unwrap();
        s.open_settings();
        let settings_tab = s.b.current().active.unwrap();
        let _ = s.b.split(page, settings_tab, lointain_core::Side::Right);
    }),
    ("welcome", |s| {
        s.welcome.seed_demo(welcome::Step::Welcome);
    }),
    ("welcome-look", |s| {
        s.welcome.seed_demo(welcome::Step::LookAndSearch);
    }),
    ("welcome-migrate", |s| {
        s.welcome.seed_demo(welcome::Step::Migrate);
    }),
    ("welcome-ai", |s| {
        s.welcome.seed_demo(welcome::Step::Ai);
    }),
    ("welcome-default", |s| {
        s.welcome.seed_demo(welcome::Step::DefaultBrowser);
    }),
    // Bottom-center Beacon monochrome toast scenes (Light, Dark, Collapsed Sidebar).
    ("toast-light-done", |s| {
        s.notify_success("Copied the page address");
    }),
    ("toast-light-undo", |s| {
        let sp = s.b.active_space;
        let tab = s.b.current().tabs[0];
        s.undo = Some(drag::Undo { tab, space: sp, pinned: false, index: 0, active: false, note: "Moved to Work".into() });
        s.notify_undo("Moved to Work");
    }),
    ("toast-light-error", |s| {
        demo_downloads(s);
        s.warn_action("Download failed — old-invoice.pdf", lointain_core::toast::ToastAction::RetryDownload(1));
    }),
    ("toast-collapsed-error", |s| {
        demo_extensions(s);
        demo_downloads(s);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.warn_action("Download failed — old-invoice.pdf", lointain_core::toast::ToastAction::RetryDownload(1));
    }),
    ("toast-dark-scheme-error", |s| {
        s.config.pages.scheme = "dark".into();
        s.warn_config("config.toml: line 14 syntax error");
    }),
    ("toast-dark-done", |s| {
        demo_private(s);
        s.notify_success("Copied the page address");
    }),
    ("toast-dark-error", |s| {
        demo_private(s);
        s.warn_config("config.toml: line 14 syntax error");
    }),
];

/// A private session with three pages, the second one active.
fn demo_private(s: &mut State) {
    let (p, _) = s.b.open_private("Private");
    for (u, t) in [("https://mail.proton.me/", "Inbox — Proton Mail"), ("https://www.bankofexample.com/login", "Sign in — Bank of Example"), ("https://en.wikipedia.org/wiki/Surprise_party", "Surprise party - Wikipedia")] {
        let id = s.b.new_tab(p, u).unwrap();
        let tab = s.b.tab_mut(id).unwrap();
        tab.title = t.into();
        tab.loading = false;
    }
    let second = s.b.current().tabs[1];
    s.b.select_tab(second).unwrap();
}

/// Realistic demo extensions (Bitwarden, Lointain Hello with real PNG icon, uBlock Origin Lite,
/// and Reader) for headless snapshots.
fn demo_extensions(s: &mut State) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../defaults/extensions/lointain-hello");
    let mut list = vec![
        extensions::Extension {
            id: "nngceckbapebfimnlniiiahkandclblb".into(),
            name: "Bitwarden Password Manager".into(),
            page: Some("popup/index.html".into()),
            popup: true,
            icon: None,
        },
    ];
    list.extend(extensions::read(&[dir]));
    list.push(extensions::Extension {
        id: "ddkjiahejlhfcafbddmgiahcphecmpfh".into(),
        name: "uBlock Origin Lite".into(),
        page: Some("popup.html".into()),
        popup: true,
        icon: None,
    });
    list.push(extensions::Extension {
        id: "reader".into(),
        name: "Reader".into(),
        page: Some("popup.html".into()),
        popup: true,
        icon: None,
    });
    s.extension_icons = extensions::load_icons(&list);
    s.extensions = list;
}

fn demo_downloads(s: &mut State) {
    use lointain_engine::DownloadState as D;
    let at = std::time::Instant::now();
    let item = |id, name: &str, received, total, speed, state| downloads::Item { id, name: name.into(), path: format!("/Users/you/Downloads/{name}"), received, total, speed, state, started: at, url: format!("https://example.com/{name}"), private: false };
    s.downloads = vec![
        item(1, "old-invoice.pdf", 0, 0, 0, D::Failed),
        item(2, "Quarterly report.zip", 6_000_000, 6_000_000, 0, D::Done),
        item(3, "Lointain-0.2.dmg", 48_200_000, 131_000_000, 9_400_000, D::Going),
    ];
}

fn root(s: &State, cx: &mut Cx<State>) -> El {
    let main = view::view(s, cx).key("main-layer");
    let want_bar = s.bar_inline && s.bar.open;
    let want_toast = s.bar_inline && s.visible_toast().is_some();
    // With the bar inline (headless runs), the window is always this stack, the bar or not: a
    // root that became a wrapper only while the bar showed moved the whole window under a new
    // parent on every open and close, cross-fading it and painting every node afresh.
    if s.bar_inline {
        let mut stack = rune::el().key("inline-root").w_full().h_full().child(main);
        if want_toast {
            let l = if s.b.in_private() {
                crate::private::look(s)
            } else {
                look::Look::new(&s.theme, s.b.current().color(&s.theme))
            };
            if let Some(layer) = toast::inline_layer(s, &l) {
                stack = stack.child(layer.absolute(0.0, 0.0));
            }
        }
        if want_bar {
            // Headless snapshots draw the bar inside the main window (live, it has its own window).
            stack = stack.child(bar::view(s, cx).key("bar-layer").absolute(0.0, 0.0));
        }
        return stack;
    }
    main
}

pub fn spec() -> AppSpec<State> {
    AppSpec { min_size: Some((720.0, 480.0)), scenes: SCENES, poll: Some(poll), on_key: Some(on_key), ..AppSpec::new("Lointain", WINDOW, init, root) }
}

/// What the frame loop did this session (`LOINTAIN_PERF=1` prints it at quit): how often the
/// browser UI woke and redrew, and for which of Chromium's news. The perf check reads it.
#[derive(Default)]
pub struct UiPerf {
    pub polls: u64,
    pub redraws: u64,
    pub poll_us: u64,
    pub poll_max_us: u64,
    pub events: std::collections::BTreeMap<String, u64>,
}

thread_local! {
    /// The UI thread's counts (one per thread, so parallel tests keep their own).
    pub static UI_PERF: RefCell<Option<UiPerf>> = const { RefCell::new(None) };
}

/// One line on the frame loop's work, for the perf log.
pub fn ui_perf_line() -> String {
    UI_PERF.with(|g| {
    let g = g.borrow();
    let Some(p) = g.as_ref() else { return "perf: ui no polls".into() };
    let events: Vec<String> = p.events.iter().map(|(k, n)| format!("{k}:{n}")).collect();
    format!(
        "perf: ui polls={} redraws={} poll_ms={:.1} poll_max_ms={:.2} events={}",
        p.polls,
        p.redraws,
        p.poll_us as f64 / 1000.0,
        p.poll_max_us as f64 / 1000.0,
        events.join(",")
    )
    })
}

/// Every frame: Chromium's news, file reloads, the page window's place, saving.
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let start = std::time::Instant::now();
    let mut kinds: Vec<&'static str> = vec![];
    let changed = poll_inner(s, clock, tx, &mut kinds);
    let us = start.elapsed().as_micros() as u64;
    UI_PERF.with(|g| {
        let mut g = g.borrow_mut();
        let p = g.get_or_insert_with(UiPerf::default);
        p.polls += 1;
        p.redraws += changed as u64;
        p.poll_us += us;
        p.poll_max_us = p.poll_max_us.max(us);
        for k in kinds {
            *p.events.entry(k.to_string()).or_default() += 1;
        }
    });
    changed
}

fn event_kind(e: &lointain_engine::Event) -> &'static str {
    use lointain_engine::Event as E;
    match e {
        E::Url(..) => "Url",
        E::Title(..) => "Title",
        E::Loading { .. } => "Loading",
        E::Favicon(..) => "Favicon",
        E::FaviconRgba(..) => "FaviconRgba",
        E::OpenTab { .. } => "OpenTab",
        E::Shortcut(..) => "Shortcut",
        E::Found { .. } => "Found",
        E::PageFocused(..) => "PageFocused",
        E::LoadFailed(..) => "LoadFailed",
        E::Crashed(..) => "Crashed",
        E::Loaded(..) => "Loaded",
        E::OpenUrl(..) => "OpenUrl",
        E::Closed(..) => "Closed",
        E::PopoverClosed => "PopoverClosed",
        E::Download(..) => "Download",
        E::CdpResult { .. } => "CdpResult",
        E::Ready => "Ready",
    }
}

fn poll_inner(s: &mut State, clock: f64, tx: &mut Tx, kinds: &mut Vec<&'static str>) -> bool {
    let mut changed = false;
    if s.bar_window.is_none() {
        s.bar_window = BAR_WINDOW.with(|b| b.borrow_mut().take());
        if let Some(n) = s.bar_window.as_ref().and_then(|w| w.window_number()) {
            s.engine.host(Host::ExcludeFromParent(n)); // sweep: allow, needs the bar's own window, which a headless run has none of; check-live-focus.sh run 2 and check-live.sh run 1
        }
    }
    if s.drag_window.is_none() {
        s.drag_window = DRAG_WINDOW.with(|d| d.borrow_mut().take());
        if let Some(n) = s.drag_window.as_ref().and_then(|w| w.window_number()) {
            s.engine.host(Host::ExcludeFromParent(n)); // sweep: allow, needs the drag overlay window, which a headless run has none of
        }
    }
    if s.toast_window.is_none() {
        s.toast_window = TOAST_WINDOW.with(|t| t.borrow_mut().take());
    }
    if !s.toast_excluded
        && let Some(n) = s.toast_window.as_ref().and_then(|w| w.window_number())
    {
        s.engine.host(Host::ExcludeFromParent(n)); // sweep: allow, needs the toast overlay window, which a headless run has none of
        s.toast_excluded = true;
    }
    if let Some(d) = &mut s.drag
        && let Some(at) = tx.active_app_drag().and_then(|info| info.pointer())
        && d.at != Some(at)
    {
        d.at = Some(at);
        changed = true;
    }
    if s.drag.is_some() && s.sync_drag_after_scroll() {
        changed = true;
    }
    let want_drag_overlay = s.drag.is_some_and(|d| view::lifted_crosses_sidebar(s, d)) && s.drop_preview.is_none();
    if want_drag_overlay != s.drag_overlay_shown {
        s.drag_overlay_shown = want_drag_overlay;
        s.drag_overlay_attached = false;
        if let Some(w) = &s.drag_window {
            let called = overlay::show_drag(s.engine.as_mut(), w, want_drag_overlay); // sweep: allow, needs the drag overlay window, which a headless run has none of
            s.drag_overlay_attached = want_drag_overlay && called;
        }
    } else if s.drag_overlay_shown
        && !s.drag_overlay_attached
        && let Some(w) = &s.drag_window
        && let Some(n) = w.window_number()
    {
        s.engine.host(Host::ExcludeFromParent(n)); // sweep: allow, needs the drag overlay window, which a headless run has none of
        s.engine.host(Host::DragOverlay(n, true)); // sweep: allow, needs the drag overlay window, which a headless run has none of
        s.drag_overlay_attached = true;
    }
    if HAS_SUGGESTER.swap(false, Ordering::Acquire) {
        s.suggester = SUGGESTER.with(|c| c.borrow_mut().take());
    }
    for e in s.engine.take_events() {
        kinds.push(event_kind(&e));
        changed |= s.on_engine(e, tx);
    }
    if s.engine.flush_pending() {
        s.shown = None;
    }
    follow_theme_appearance(s, tx);
    changed |= bar::settle_focus(s, clock, tx);
    changed |= ipc::poll(s, tx);
    changed |= poke::poll(s, tx);
    changed |= find::poll(s);
    changed |= suggest::poll(s);
    changed |= welcome::poll(s, tx);
    changed |= keychain_hint(s, tx);
    // With more tabs than fit, the one you are on is always in sight.
    let active = s.b.current().active;
    if active != s.revealed {
        s.revealed = active;
        if let Some(id) = active {
            tx.scroll_into_view(format!("tab-{}", id.0));
        }
    }
    // After everything that can toggle the sidebar this poll, so a toggle starts moving now.
    if s.step_sidebar(clock) | s.step_drop_preview(clock) {
        changed = true;
        tx.wake_after(Duration::ZERO);
    }
    if FILES_CHANGED.swap(false, Ordering::SeqCst) || std::mem::take(&mut s.reload_files) {
        s.reload();
        changed = true;
    }
    if EXTENSIONS_CHANGED.swap(false, Ordering::SeqCst) && s.reload_extensions() {
        changed = true;
    }
    if s.bar.open
        && s.bar.first_frame_ms.is_none()
        && let Some(t) = s.bar.opened_at
    {
        // The first frame after the key: what the person waits for.
        s.bar.first_frame_ms = Some(t.elapsed().as_secs_f64() * 1000.0);
        changed = true;
    }
    if s.toast.active().is_some() {
        if let Some(prev) = s.toast_last_clock.replace(clock) {
            let dt_ms = ((clock - prev).max(0.0) * 1000.0).round() as u64;
            if dt_ms > 0 && s.toast.tick(dt_ms) {
                s.toast_measured_size = None;
                changed = true;
            }
        }
        if let Some(wake_ms) = s.toast.next_wake_ms() {
            tx.wake_after(Duration::from_millis(wake_ms.max(16)));
        }
    } else {
        s.toast_last_clock = None;
    }
    if let Some(fb) = &s.settings.feedback
        && !fb.is_err
    {
        if fb.at.elapsed() > Duration::from_secs(3) {
            s.settings.feedback = None;
            changed = true;
        } else {
            tx.wake_after(Duration::from_millis(500));
        }
    }
    keep_window_place(s, tx);
    place_page(s);
    place_toast(s, clock, tx);
    s.save_session();
    if changed {
        tx.animated();
    }
    changed
}

/// The window's frame as last seen, written once more as the process exits.
pub static LAST_FRAME: std::sync::Mutex<Option<[f64; 4]>> = std::sync::Mutex::new(None);

/// Saves the window's place as the app quits, however it quits (⌘Q, the bar's Quit, the Dock, a
/// script): Rune's quit hook runs before the process ends, so a window moved in its last half
/// second keeps its place too.
pub fn on_quit(s: &mut State, _tx: &mut Tx) {
    ipc::stop_server();
    if std::env::var_os("LOINTAIN_PERF").is_some() {
        eprintln!("{}", ui_perf_line());
        // Here, not in `engine::shutdown`: the process ends after this hook, before main's tail.
        eprintln!("{}", lointain_engine::perf_line());
    }
    if let Some(line) = lointain_engine::background_line() {
        eprintln!("{line}");
    }
    let frame = s.engine.window_frame().or(*LAST_FRAME.lock().unwrap());
    if let (Some(f), true) = (frame, s.saver.is_some())
        && let Ok(json) = serde_json::to_vec(&lointain_core::window::Saved::from_rect(f))
    {
        let _ = std::fs::write(s.dir.join("window.json"), json);
        eprintln!("lointain: window place saved at quit {:?}", f.map(f64::round));
    }
}

/// Puts the window back where it was last run (made to fit today's screens), then keeps its
/// place in `window.json` once it has been still for half a second.
fn keep_window_place(s: &mut State, tx: &mut Tx) {
    let Some(now) = s.engine.window_frame() else { return };
    if let Some(saved) = s.saved_window.take() {
        let min = spec().min_size.map(|(w, h)| (w as f64, h as f64)).unwrap_or((720.0, 480.0));
        match lointain_core::window::fit(saved.rect(), &s.engine.screen_areas(), min) {
            Some(r) => {
                eprintln!("lointain: window placed {:?} (saved {:?})", r.map(f64::round), saved.rect().map(f64::round));
                s.engine.host(Host::SetWindowFrame(r));
                s.shown = None;
                s.window_seen = Some((r, std::time::Instant::now(), true));
            }
            None => eprintln!("lointain: saved window place {:?} not usable", saved.rect()),
        }
        return;
    }
    const STILL: Duration = Duration::from_millis(500);
    match &mut s.window_seen {
        Some((f, at, saved)) if *f == now => {
            if !*saved && at.elapsed() >= STILL {
                *saved = true;
                *LAST_FRAME.lock().unwrap() = Some(now);
                if s.saver.is_some() {
                    files::save_window(&s.dir, lointain_core::window::Saved::from_rect(now));
                    eprintln!("lointain: window place saved {:?}", now.map(f64::round));
                }
            } else if !*saved {
                tx.wake_after(STILL - at.elapsed());
            }
        }
        _ => {
            // The first sighting is the restored or default place: nothing new to save yet.
            let first = s.window_seen.is_none();
            s.window_seen = Some((now, std::time::Instant::now(), first));
            *LAST_FRAME.lock().unwrap() = Some(now);
            if !first {
                tx.wake_after(STILL);
            }
        }
    }
}

/// If no page has loaded several seconds after the first one started, Chromium is most likely
/// waiting on the macOS keychain, whose password prompt can open on another display or behind
/// a window. Say so once, instead of leaving a blank page.
fn keychain_hint(s: &mut State, tx: &mut Tx) -> bool {
    const WAIT: Duration = Duration::from_secs(8);
    let Some(at) = s.first_load else { return false };
    if !s.real_keychain || !s.nothing_loaded {
        return false;
    }
    if at.elapsed() < WAIT {
        tx.wake_after(WAIT - at.elapsed());
        return false;
    }
    s.first_load = None;
    let hint = lointain_core::toast::Toast::persistent_info(
        "Waiting on macOS Keychain: choose Always Allow (the prompt may be on another display)",
    )
    .with_source(lointain_core::toast::ToastSource::Keychain);
    s.push_toast(hint);
    eprintln!("lointain: no page loaded {}s after the first started: keychain prompt hint shown", WAIT.as_secs());
    true
}

/// Light themes get the light system appearance and dark themes the dark one, so the bar's
/// frosted material reads as the theme's surface instead of the Mac's own setting.
fn follow_theme_appearance(s: &mut State, tx: &mut Tx) {
    let dark = s.theme.dark();
    if s.scheme == Some(dark) {
        return;
    }
    let scheme = if dark { rune::ColorScheme::Dark } else { rune::ColorScheme::Light };
    tx.set_color_scheme(scheme);
    let Some(bar) = &s.bar_window else { return };
    bar.set_color_scheme(scheme);
    s.scheme = Some(dark);
}

/// Where the card is this frame. The laid-out slot is a frame old while the sidebar slides, so
/// the card is worked out from this frame's slide, as the view lays it out; the page then moves
/// with the card instead of trailing it. At rest it equals the laid-out slot; debug runs log
/// `[place] mismatch` when it does not.
fn card_rect(s: &State, laid: [f32; 4]) -> [f32; 4] {
    let g = s.theme.layout.gutter;
    let v = s.sidebar_shown.clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32| a + (b - a) * v;
    let on_right = view::sidebar_on_right(s);
    let right_pad = if on_right { s.theme.layout.sidebar_width * v + lerp(g, 0.0) } else { g };
    // The window's real size when known: right after a resize (the restored place, say) the
    // laid-out slot is a frame old, and Rune draws no frame at all while the screen is locked.
    let (win_w, win_h) = match s.engine.window_frame() {
        Some([_, _, w, h]) => (w as f32, h as f32),
        None => (laid[0] + laid[2] + right_pad, laid[1] + laid[3] + g),
    };
    if on_right {
        let x = g;
        let y = 38.0;
        [x, y, (win_w - x - right_pad).max(1.0), (win_h - y - g).max(1.0)]
    } else {
        let x = s.theme.layout.sidebar_width * v + lerp(g, 0.0);
        let y = lerp(38.0, g);
        [x, y, (win_w - x - g).max(1.0), (win_h - y - g).max(1.0)]
    }
}

fn place_toast(s: &mut State, clock: f64, tx: &mut Tx) {
    let active_want = if s.visible_toast().is_some() && !s.bar_inline && !s.welcome.open {
        let laid = s.slot.unwrap_or([0.0, 0.0, WINDOW.0, WINDOW.1]);
        let card = card_rect(s, laid);
        Some(toast::overlay_rect(card, s.toast_measured_size))
    } else {
        None
    };
    let want = match active_want {
        Some(r) => {
            s.toast_exit_until = None;
            Some(r)
        }
        None => {
            // Keep the live panel up for 220ms after the toast clears so its opacity fade-out
            // finishes smoothly instead of blinking off on the same frame.
            if let Some(prev_rect) = s.toast_overlay_rect {
                let until = *s.toast_exit_until.get_or_insert(clock + 0.22);
                if clock < until {
                    let rem_ms = ((until - clock) * 1000.0).ceil().max(16.0) as u64;
                    tx.wake_after(Duration::from_millis(rem_ms));
                    Some(prev_rect)
                } else {
                    s.toast_exit_until = None;
                    None
                }
            } else {
                s.toast_exit_until = None;
                None
            }
        }
    };
    let need_attach = want.is_some() && !s.toast_overlay_attached;
    if want != s.toast_overlay_rect || need_attach {
        let attached = if let Some(w) = &s.toast_window {
            overlay::show_toast(s.engine.as_mut(), w, want) // sweep: allow, needs the toast overlay window, which a headless run has none of
        } else {
            false
        };
        if want.is_some() {
            s.toast_overlay_attached = attached;
            if attached {
                s.toast_overlay_rect = want;
            }
        } else {
            s.toast_overlay_attached = false;
            s.toast_overlay_rect = None;
        }
    }
}

fn place_page(s: &mut State) {
    if !s.engine_live {
        return;
    }
    if s.welcome.open {
        let hidden = (None, [0.0, 0.0, 1.0, 1.0], None);
        if s.shown != Some(hidden) {
            s.engine.host(Host::Show(None, [0.0, 0.0, 1.0, 1.0], None));
            s.shown = Some(hidden);
        }
        return;
    }
    let Some(laid) = s.slot else { return };
    // A split's other page is made when it first comes on screen, as the active one is (a
    // restored split, or switching back to a space with one).
    if let Some(p) = s.b.active_split().zip(s.b.current().active).and_then(|(sp, a)| sp.partner(a)) {
        s.ensure_engine_tab(p);
    }
    let [x, y, w, h] = card_rect(s, laid);
    if s.sidebar_anim.is_none()
        && [x, y, w, h].iter().zip(laid).any(|(a, b)| (a - b).abs() > 0.5)
        && std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty())
    {
        eprintln!("[place] mismatch card={:?} laid={laid:?}", [x, y, w, h]);
    }
    // Inside the card's border (1 pt for the usual hairline, more for a thicker theme edge),
    // so the edge stays visible around the page.
    let i = s.theme.borders.page.width.max(1.0);
    let inset = |[x, y, w, h]: [f32; 4]| [x + i, y + i, w - 2.0 * i, h - 2.0 * i];
    // A split shares the card between two pages; a dragged tab's preview leaves one half empty.
    // Native Settings tabs (`lointain://settings`) are filtered out by `split::place`.
    let (main, mine, partner) = split::place(s, [x, y, w, h]);
    let rect = inset(mine);
    let partner = partner.map(|(t, r)| (t, inset(r)));
    let target = (main.filter(|t| s.created.contains(t)), rect, partner);
    if s.shown != Some(target) {
        if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
            eprintln!("[place] sidebar={:.3} rect={:?} partner={partner:?}", s.sidebar_shown, rect.map(|v| v.round()));
        }
        let switched_page = s.shown.as_ref().map(|p| (p.0, p.2.map(|x| x.0))) != Some((target.0, target.2.map(|x| x.0)));
        s.engine.host(Host::ParentFromKeyWindowOnce);
        s.engine.host(Host::Show(target.0.map(|t| t.0), rect.map(|v| v as f64), partner.map(|(t, r)| (t.0, r.map(|v| v as f64)))));
        s.shown = Some(target);
        // Switching to a different page window re-adopts it above sibling child windows; mark the
        // toast panel for re-raising on the same frame (without re-parenting on sidebar slide).
        if switched_page && s.toast_overlay_rect.is_some() {
            s.toast_overlay_attached = false;
        }
    }
}

/// The keys.toml chord for a key pressed in a Lointain window.
pub fn chord_of(ev: &KeyEvent) -> Option<lointain_core::keys::Chord> {
    use lointain_core::keys::{Chord, Key as K, unshift};
    let key = match &ev.key {
        // The US shifted pairs only apply with shift held: on another layout ⌘& (the 1 key on
        // AZERTY) is not ⌘7, and matches nothing, as before keys.toml.
        rune::Key::Command(c) => K::Char(if ev.mods.shift { unshift(*c) } else { c.to_ascii_lowercase() }),
        rune::Key::Text(t) if t == " " => K::Space,
        rune::Key::Text(t) if t.chars().count() == 1 => {
            let c = t.chars().next()?;
            K::Char(if ev.mods.shift { unshift(c) } else { c.to_ascii_lowercase() })
        }
        rune::Key::Up => K::Up,
        rune::Key::Down => K::Down,
        rune::Key::Left => K::Left,
        rune::Key::Right => K::Right,
        rune::Key::Tab => K::Tab,
        rune::Key::Enter => K::Enter,
        rune::Key::Escape => K::Escape,
        rune::Key::Backspace => K::Backspace,
        rune::Key::Delete => K::Delete,
        rune::Key::Home => K::Home,
        rune::Key::End => K::End,
        rune::Key::PageUp => K::PageUp,
        rune::Key::PageDown => K::PageDown,
        rune::Key::Function(n) if (1..=20).contains(n) => K::F(*n),
        _ => return None,
    };
    let m = ev.mods;
    let c = Chord { cmd: m.cmd, ctrl: m.ctrl, alt: m.alt, shift: m.shift, key };
    // Letters and digits only count as shortcuts with a modifier (typing in a field is not one).
    (c.cmd || c.ctrl || c.alt || matches!(key, K::F(_))).then_some(c)
}

/// Keys that reach the browser window itself (the page has its own handler in the engine).
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == rune::Key::Escape && s.bar.open {
        s.close_bar(tx); // sweep: allow, Escape reaches the window only when the bar field lost the keys; the field's own Escape is tested
        return true;
    }
    if settings::on_key(s, ev, tx) {
        return true;
    }
    if welcome::on_key(s, ev, tx) {
        return true;
    }
    if ev.key == rune::Key::Escape && s.appearance_open {
        s.close_appearance();
        tx.animated();
        return true;
    }
    if ev.key == rune::Key::Escape && s.visible_toast().is_some() {
        s.dismiss_toast();
        tx.animated();
        return true;
    }
    let Some(id) = chord_of(ev).and_then(|c| s.keymap.lookup(&c).map(str::to_string)) else { return false };
    s.shortcut(&id, tx);
    true
}

/// The command bar's window, sharing the browser's state.
pub fn bar_window() -> rune::SharedWindowSpec<State> {
    rune::SharedWindowSpec::new(overlay::KEY, "Lointain command bar", WINDOW, bar::view)
        .options(rune::WindowOptions::launcher_panel())
        .on_key(bar::on_key)
        .on_focus(bar::on_focus)
}

/// The click-through drag overlay window, sharing the browser's state so a dragged tab card floats
/// visibly above live Chromium page windows without taking focus.
///
/// Uses a plain click-through window (not `nonactivating_panel`): Rune's `Panel::show` runs
/// `pointer.observe`, which flips `ignoresMouseEvents` back to `false` and would block AppKit's
/// `windowNumberAtPoint:` hit-test for the entire browser window on the next drag move.
pub fn drag_window() -> rune::SharedWindowSpec<State> {
    rune::SharedWindowSpec::new(overlay::DRAG_KEY, "Lointain drag overlay", WINDOW, view::drag_overlay)
        .options(
            rune::WindowOptions::default()
                .visible(false)
                .borderless(true)
                .transparent(true)
                .click_through(true)
                .resizable(false)
                .min_size((0.0, 0.0)),
        )
}

/// The non-activating toast overlay panel, sharing the browser's state so the bottom-center
/// monochrome toast pill floats above live Chromium page windows without stealing keyboard focus
/// or blocking pointer events outside its rounded capsule bounds.
pub fn toast_window() -> rune::SharedWindowSpec<State> {
    rune::SharedWindowSpec::new(overlay::TOAST_KEY, "Lointain toast", (360.0, 40.0), toast::overlay_view)
        .options(
            rune::WindowOptions::default()
                .visible(false)
                .borderless(true)
                .transparent(true)
                .resizable(false)
                .min_size((0.0, 0.0))
                .macos(|m| m.nonactivating_panel(true).corner_radius(20.0).shadow(true)),
        )
}

#[cfg(test)]
mod toast_overlay_tests {
    use super::*;

    #[test]
    fn place_page_reraises_toast_only_on_real_page_switch() {
        let mut s = State::demo();
        s.engine_live = true;
        s.slot = Some([252.0, 10.0, 1058.0, 840.0]);
        let tabs: Vec<lointain_core::TabId> = s.b.current().tabs.clone();
        assert!(tabs.len() >= 2, "demo state has at least two tabs");
        let t1 = tabs[0];
        let t2 = tabs[1];
        s.created.insert(t1);
        s.created.insert(t2);
        s.b.select_tab(t1).unwrap();

        // First placement establishes shown tab t1.
        place_page(&mut s);
        s.toast_overlay_rect = Some([500.0, 790.0, 260.0, 40.0]);
        s.toast_overlay_attached = true;

        // Sidebar slide changes rect while staying on t1: must NOT mark toast for re-parenting (M3).
        s.sidebar_shown = 0.5;
        place_page(&mut s);
        assert!(s.toast_overlay_attached, "sidebar slide must not re-parent toast overlay");

        // Switching to a different page tab t2 MUST mark toast for re-raising above the new page (M2).
        s.b.select_tab(t2).unwrap();
        place_page(&mut s);
        assert!(!s.toast_overlay_attached, "switching page tab must mark toast overlay to re-raise");
    }
}
