//! Named starting states for headless snapshots (`--scene NAME`) and the demo fixtures they build.

use lointain_core::agent_row::Provider;
use lointain_core::agent_setup::{Found, Setup};
use lointain_core::agent_task::Outcome;
use lointain_core::shelf::ShelfId;
use lointain_ui::behaviour::ListKeys;
use super::*;

/// Any scene as it is on a dark Mac: `LOINTAIN_SCENE_DARK=1` beside `--scene NAME`. The app itself
/// never reads it.
pub(crate) fn dark_mac() -> bool {
    #[cfg(feature = "tooling")]
    {
        static DARK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *DARK.get_or_init(|| rune::tooling::headless_run().is_some() && std::env::var_os("LOINTAIN_SCENE_DARK").is_some())
    }
    #[cfg(not(feature = "tooling"))]
    false
}

/// Any scene with another colour on the Space it shows: `LOINTAIN_SCENE_COLOUR=#1BA39C`.
#[cfg(feature = "tooling")]
pub(crate) fn dress(s: &mut State) {
    static COLOUR: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let hex = COLOUR.get_or_init(|| rune::tooling::headless_run().and_then(|_| std::env::var("LOINTAIN_SCENE_COLOUR").ok()));
    if let Some(hex) = hex
        && !s.b.in_private()
        && s.b.current().color.as_deref() != Some(hex)
    {
        let _ = s.b.set_color(s.b.active_space, lointain_core::SpaceColor::Own(hex.clone()));
    }
}

/// Any scene at another text size: `LOINTAIN_SCENE_TEXT=largest`.
#[cfg(feature = "tooling")]
pub(crate) fn text_size(s: &mut State) {
    static SIZE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let size = SIZE.get_or_init(|| rune::tooling::headless_run().and_then(|_| std::env::var("LOINTAIN_SCENE_TEXT").ok()));
    if let Some(size) = size
        && s.config().text_size != *size
    {
        let _ = s.set_setting("text_size", lointain_core::config_edit::TomlValue::Str(size.clone()));
    }
}

/// Named starting states for headless snapshots (`--scene NAME`).
pub const SCENES: &[(&str, fn(&mut State))] = &[
    // ---- Demo & command bar ---------------------------------------------------------------------
    ("demo", |_| {}),
    // ⌘ held over the page: the tabs' numbers.
    ("sidebar-command-held", |s| s.tab_numbers.show_now()),
    ("sidebar-command-held-split", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Right).unwrap();
        s.tab_numbers.show_now();
    }),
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
    // 04: General tab & kept-link search across Spaces and folders (Search first, context labels, Switch/Open).
    ("bar-tab-search", |s| {
        demo_tab_search(s, 0);
    }),
    // 04: Same search with a closed kept link selected (Open ↵ cue).
    ("bar-tab-search-kept", |s| {
        demo_tab_search(s, 1);
    }),
    // 04: Private Night dark mode tab search (verifies Private Night styling and private isolation).
    ("bar-tab-search-private", |s| {
        demo_tab_search(s, 0);
        demo_private(s);
        let priv_sp = s.b.active_space;
        let pt = s.b.new_tab(priv_sp, "https://fieldnotes.co/private-notes").unwrap();
        let tab = s.b.tab_mut(pt).unwrap();
        tab.title = "Dolomites private notes".into();
        tab.loading = false;
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("dolomites");
        s.bar.last_len = s.bar.query.text.len();
        s.bar.sel = 1;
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
    // Nested SettingEdit scope for an enum setting (Light or dark).
    ("bar-setting-edit", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::SettingEdit("pages.scheme")));
        s.bar.query = rune::TextEdit::new("");
    }),
    // The same scope for the search engine: the presets, each with its own icon.
    ("bar-setting-search", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::SettingEdit("search.name")));
        s.bar.query = rune::TextEdit::new("");
    }),
    // Native 12: Settings → General showing the Import bookmarks entry card.
    ("settings-general-import", |s| {
        s.open_settings_section(settings::Section::General);
    }),
    // Settings searched for the per-Space logins card (each Space is its own cookie jar).
    ("settings-logins", |s| {
        s.open_settings_section(settings::Section::Spaces);
        s.settings.search = rune::TextEdit::new("logins");
        // A jar no Space uses now (a renamed Space's): its row offers Forget….
        s.jar_map.kept = vec![("Side".into(), 4)];
    }),
    // Forgetting kept logins asks first (Settings → Spaces and logins, the bar).
    ("forget-jars-confirm", |s| {
        s.bar_inline = true;
        s.confirm = Some(crate::confirm::SpaceConfirm::ForgetJars { jars: vec![("Side".into(), 4)], return_focus: None });
    }),
    // A move between Spaces that would reload a busy page asks first (jars.rs).
    ("move-busy-confirm", |s| {
        s.bar_inline = true;
        let tab = s.b.current().active.expect("demo has an active tab");
        let work = s.b.spaces.iter().find(|sp| sp.name == "Work").map(|sp| sp.id).expect("demo has Work");
        let title = s.b.tab(tab).map(|t| t.label()).unwrap_or_default();
        s.confirm = Some(crate::confirm::SpaceConfirm::MoveBusy {
            op: crate::jars::MoveOp::Menu(tab, work),
            title,
            why: "playing media".into(),
            dst: "Work".into(),
            others: 0,
        });
    }),
    // A sign-in page in one Space for a site another Space is signed in to: the quiet note.
    ("sign-in-hint", |s| {
        let work = s.b.spaces.iter().find(|sp| sp.name == "Work").map(|sp| sp.id).expect("demo has Work");
        let personal = s.b.spaces[0].id;
        let id = s.b.new_tab(work, "https://github.com/login").expect("a tab in Work");
        s.b.switch_space(work).expect("Work");
        s.b.select_tab(id).expect("select");
        if let Some(t) = s.b.tab_mut(id) {
            t.title = "Sign in to GitHub".into();
        }
        // sweep: allow, a demo scene's notice, which no flow reaches
        s.push_toast(
            lointain_core::toast::Toast::info("You may be signed in to github.com in Personal")
                .with_action(lointain_core::toast::ToastAction::OpenInSpace { space: personal.0, url: "https://github.com/login".into() }),
        );
    }),
    // Signing a Space out of every site asks first (Space panel, bar, Settings).
    ("sign-out-confirm", |s| {
        s.bar_inline = true;
        s.confirm = Some(crate::confirm::SpaceConfirm::SignOut { space: s.b.active_space, return_focus: None });
    }),
    // Native 12: Settings → General → Import inline folder preview & Space destination picker.
    ("settings-general-import-preview", |s| {
        s.open_settings_section(settings::Section::General);
        bookmark_import::seed_demo_preview(s);
    }),
    // Settings → General → Import with Search Browser selected, showing Pinned and bookmark folders.
    ("settings-general-import-search", |s| {
        s.open_settings_section(settings::Section::General);
        bookmark_import::seed_demo_preview(s);
        s.bookmark_import.source = bookmark_import::ImportSource::Browser(lointain_core::import::BrowserKind::Search);
        s.bookmark_import.preview = lointain_core::bookmark_import::BookmarkPreview {
            folders: vec![
                lointain_core::bookmark_import::FolderPreview {
                    name: "Pinned".into(),
                    bookmarks: (1..=4)
                        .map(|i| lointain_core::import::ImportedBookmark {
                            title: format!("Pinned site {i}"),
                            url: format!("https://pin.example/{i}"),
                            folder: Some("Pinned".into()),
                        })
                        .collect(),
                    selected: true,
                },
                lointain_core::bookmark_import::FolderPreview {
                    name: "Reading".into(),
                    bookmarks: (1..=7)
                        .map(|i| lointain_core::import::ImportedBookmark {
                            title: format!("Reading note {i}"),
                            url: format!("https://reading.example/{i}"),
                            folder: Some("Reading".into()),
                        })
                        .collect(),
                    selected: true,
                },
                lointain_core::bookmark_import::FolderPreview {
                    name: "Reference".into(),
                    bookmarks: (1..=5)
                        .map(|i| lointain_core::import::ImportedBookmark {
                            title: format!("Reference doc {i}"),
                            url: format!("https://ref.example/{i}"),
                            folder: Some("Reference".into()),
                        })
                        .collect(),
                    selected: true,
                },
            ],
            unread: Vec::new(),
        };
        bookmark_import::seed_found(s);
    }),
    // The same page with its dropdown of browsers open.
    ("settings-general-import-menu", |s| {
        s.open_settings_section(settings::Section::General);
        bookmark_import::seed_demo_preview(s);
        s.open_menu.open("settings-import-source");
    }),
    // Native 12: Settings → General → Import post-import confirmation ("Kept in …").
    ("settings-general-import-done", |s| {
        s.open_settings_section(settings::Section::General);
        bookmark_import::seed_demo_done(s);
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
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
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
    // Command follow-up after pressing Tab on "New Space" (name input).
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
    // A destructive command bar scope for the shared component sheet.
    ("bar-scope-reset", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::ResetSettings));
    }),
    ("confirm-delete-space", |s| {
        s.bar_inline = true;
        s.confirm = Some(crate::confirm::SpaceConfirm::DeleteSpace { space: s.b.active_space, return_focus: None });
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
    // ---- Sidebar drag & drop --------------------------------------------------------------------
    // A tab held directly over its drop slot (honest real-drag alignment, not staged apart).
    ("drag-reorder", |s| {
        let t = s.b.current().tabs[2];
        s.drag = Some(drag::Drag { at: Some([128.0, 256.0]), ..drag::Drag::at(t, drag::Spot::Gap { pinned: false, gap: 0 }) });
    }),
    ("drag-pin", |s| {
        let t = s.b.current().tabs[0];
        s.drag = Some(drag::Drag { at: Some([126.0, 147.0]), ..drag::Drag::at(t, drag::Spot::Gap { pinned: true, gap: 1 }) });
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
        s.drag = Some(drag::Drag { at: Some([128.0, 336.0]), ..drag::Drag::at(tabs[3], drag::Spot::Gap { pinned: false, gap: 2 }) });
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
        s.drag = Some(drag::Drag { at: Some([126.0, 113.0]), ..drag::Drag::at(t, drag::Spot::Gap { pinned: true, gap: 0 }) });
    }),
    // The same Space keeps nothing either: the New tab row is the place to keep the tab.
    ("drag-keep-empty", |s| {
        let w = s.b.spaces[1].id;
        s.b.switch_space(w).unwrap();
        let t = s.b.current().tabs[1];
        s.drag = Some(drag::Drag { at: Some([126.0, 164.0]), ..drag::Drag::at(t, drag::Spot::KeptGap(0)) });
    }),
    ("drag-space", |s| {
        let t = s.b.current().tabs[1];
        let w = s.b.spaces[1].id;
        s.drag = Some(drag::Drag { at: Some([60.0, 834.0]), ..drag::Drag::at(t, drag::Spot::Space(w)) });
    }),
    // Hovering the third horizontal Space dot (Reading — green halo + enlarged dot + favicon above).
    ("drag-space-reading", |s| {
        let t = s.b.current().tabs[1];
        let r = s.b.spaces[2].id;
        s.drag = Some(drag::Drag { at: Some([92.0, 834.0]), ..drag::Drag::at(t, drag::Spot::Space(r)) });
    }),
    // Right-side sidebar hovering Work's horizontal Space dot.
    ("drag-space-right", |s| {
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        let t = s.b.current().tabs[1];
        let w = s.b.spaces[1].id;
        s.drag = Some(drag::Drag { at: Some([1128.0, 834.0]), ..drag::Drag::at(t, drag::Spot::Space(w)) });
    }),
    // Right-side sidebar reordering in today's list.
    ("drag-reorder-right", |s| {
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        let t = s.b.current().tabs[2];
        s.drag = Some(drag::Drag { at: Some([1194.0, 256.0]), ..drag::Drag::at(t, drag::Spot::Gap { pinned: false, gap: 0 }) });
    }),
    // Private Night dark mode sidebar reorder (verifies dark/private insertion line & dot invariants).
    ("drag-private", |s| {
        demo_private(s);
        let t = s.b.current().tabs[2];
        s.drag = Some(drag::Drag { at: Some([128.0, 224.0]), ..drag::Drag::at(t, drag::Spot::Gap { pinned: false, gap: 0 }) });
    }),
    // The empty bar: this tab's own actions, then recent tabs. After it: the keys on an action, a
    // kept tab that moved on, a tab in a folder beside one an agent handed back, a split, Settings,
    // private browsing, and a first run with nothing open.
    ("bar-empty", demo_empty_bar),
    ("bar-empty-action", |s| {
        demo_empty_bar(s);
        s.bar.sel = 1;
    }),
    ("bar-empty-kept", |s| {
        demo_markers(s);
        demo_empty_bar(s);
    }),
    ("bar-empty-folder", |s| {
        let (_, transit) = demo_folders(s, true);
        let tab = s.b.current().folder(transit).unwrap().tabs[0];
        let _ = s.b.select_tab(tab);
        demo_empty_bar(s);
    }),
    ("bar-empty-split", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Right).unwrap();
        demo_empty_bar(s);
    }),
    ("bar-empty-settings", |s| {
        s.open_settings();
        demo_empty_bar(s);
    }),
    ("bar-empty-private", |s| {
        demo_private(s);
        demo_empty_bar(s);
    }),
    ("bar-empty-first-run", |s| {
        s.b = lointain_core::Browser::new_profile();
        demo_empty_bar(s);
    }),
    // ---- Split view -----------------------------------------------------------------------------
    // Split view: Hacker News (active, right) beside the Wikipedia page.
    ("split", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Right).unwrap();
    }),
    ("split-controls", |s| {
        let tabs = s.b.current().tabs.clone();
        s.b.split(tabs[0], tabs[1], lointain_core::Side::Right).unwrap();
        s.split_hover.grip = true;
    }),
    ("split-controls-stacked", |s| {
        let tabs = s.b.current().tabs.clone();
        s.b.split(tabs[0], tabs[1], lointain_core::Side::Bottom).unwrap();
        s.split_hover.grip = true;
    }),
    // Two of today's tabs in a split: one row in the sidebar for the pair (right pane focused).
    ("split-group", |s| {
        let tabs: Vec<_> = s.b.current().tabs.clone();
        s.b.split(tabs[1], tabs[0], lointain_core::Side::Left).unwrap();
        let _ = s.b.select_tab(tabs[1]);
    }),
    // Two of today's tabs in a split with the left pane focused.
    ("split-group-left", |s| {
        let tabs: Vec<_> = s.b.current().tabs.clone();
        s.b.split(tabs[1], tabs[0], lointain_core::Side::Left).unwrap();
    }),
    // Two of today's tabs stacked (top pane focused).
    ("split-group-stacked", |s| {
        let tabs: Vec<_> = s.b.current().tabs.clone();
        s.b.split(tabs[0], tabs[1], lointain_core::Side::Bottom).unwrap();
        let _ = s.b.select_tab(tabs[0]);
    }),
    // Private Night dark mode split view (verifies dark/private contrast).
    ("split-private", |s| {
        demo_private(s);
        let tabs: Vec<_> = s.b.current().tabs.clone();
        s.b.split(tabs[0], tabs[1], lointain_core::Side::Right).unwrap();
    }),
    // Work space (pink pastel) split view (verifies dynamic space colour tokens).
    ("split-work", |s| {
        let w = s.b.spaces[1].id;
        s.b.switch_space(w).unwrap();
        let tabs: Vec<_> = s.b.current().tabs.clone();
        s.b.split(tabs[0], tabs[1], lointain_core::Side::Right).unwrap();
    }),
    ("split-stacked", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Bottom).unwrap();
    }),
    // A tab pulled horizontally to the sidebar's right edge toward the page (just before crossing
    // onto the page at x=252, a reachable live state).
    ("drag-out-of-sidebar", |s| {
        let t = s.b.current().tabs[2];
        s.drag = Some(drag::Drag { item: drag::DragItem::Tab(t), tab: t, over: None, last: None, at: Some([246.0, 260.0]), grab: [110.0, 17.0] });
    }),
    // A tab dragged over the page's right edge: the page keeps the left half.
    ("split-drop", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.drag = Some(drag::Drag { item: drag::DragItem::Tab(tabs[2]), tab: tabs[2], over: None, last: None, at: Some([980.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Right));
        s.preview_t = 1.0;
    }),
    // A tab dragged near the page's top edge: stacked split preview.
    ("split-drop-top", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.drag = Some(drag::Drag { item: drag::DragItem::Tab(tabs[2]), tab: tabs[2], over: None, last: None, at: Some([780.0, 90.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Top));
        s.preview_t = 1.0;
    }),
    // A third tab dragged over an existing split's right pane: replace preview.
    ("split-drop-replace", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Right).unwrap();
        s.drag = Some(drag::Drag { item: drag::DragItem::Tab(tabs[2]), tab: tabs[2], over: None, last: None, at: Some([980.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Right));
        s.preview_t = 1.0;
    }),
    // A split's own partner dragged onto the opposite pane: swap preview.
    ("split-drop-swap", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Right).unwrap();
        s.drag = Some(drag::Drag { item: drag::DragItem::Tab(tabs[1]), tab: tabs[1], over: None, last: None, at: Some([440.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[1], lointain_core::Side::Left));
        s.preview_t = 1.0;
    }),
    // Private dark night look split drop preview (verifies contrast on dark surfaces).
    ("split-drop-private", |s| {
        demo_private(s);
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.drag = Some(drag::Drag { item: drag::DragItem::Tab(tabs[2]), tab: tabs[2], over: None, last: None, at: Some([980.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Right));
        s.preview_t = 1.0;
    }),
    // Half way through the page's move aside (static mid-slide frame for snapshots.sh).
    ("split-drop-moving", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.drag = Some(drag::Drag { item: drag::DragItem::Tab(tabs[2]), tab: tabs[2], over: None, last: None, at: Some([420.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Left));
        s.preview_t = 0.55;
    }),
    // Live animated slide from 0 to 1 over PREVIEW_SECS (sample at --at 0.04, 0.10, 0.20).
    ("split-drop-slide", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.drag = Some(drag::Drag { item: drag::DragItem::Tab(tabs[2]), tab: tabs[2], over: None, last: None, at: Some([420.0, 420.0]), grab: [110.0, 17.0] });
        s.drop_preview = Some((tabs[2], lointain_core::Side::Left));
        s.preview_t = 0.0;
        s.preview_start = Some(f64::NAN);
    }),
    ("split-bar", |s| {
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.mode = state::BarMode::SplitWith;
    }),
    // A Space with no tab open: the start screen, with the pages visited there.
    ("start", |s| {
        start_visits(s);
        go_empty_space(s);
    }),
    // The same in a Space where nothing was visited yet.
    ("start-new", go_empty_space),
    // ---- Find -----------------------------------------------------------------------------------
    ("find", |s| {
        s.bar.open = true;
        s.bar.mode = state::BarMode::Find;
        s.bar.query = rune::TextEdit::new("browser");
        s.find.searched = "browser".into();
        s.find.found = Some(find::Found { count: 12, active: 3 });
        s.bar_inline = true;
    }),
    ("focused-find", |s| {
        demo_extensions(s);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        if let Some(id) = s.b.current().active {
            s.pages.set_secure(id, true);
            s.pages.set_nav(id, state::Nav { back: true, forward: false });
        }
        s.bar.open = true;
        s.bar.mode = state::BarMode::Find;
        s.bar.query = rune::TextEdit::new("light");
        s.find.searched = "light".into();
        s.find.found = Some(find::Found { count: 3, active: 1 });
        s.bar_inline = true;
    }),
    ("focused-find-empty", |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        if let Some(id) = s.b.current().active {
            s.pages.set_secure(id, true);
        }
        s.bar.open = true;
        s.bar.mode = state::BarMode::Find;
        s.bar.query = rune::TextEdit::new("");
        s.find.searched.clear();
        s.find.found = None;
        s.bar_inline = true;
    }),
    ("focused-find-no-matches", |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        if let Some(id) = s.b.current().active {
            s.pages.set_secure(id, true);
        }
        s.bar.open = true;
        s.bar.mode = state::BarMode::Find;
        s.bar.query = rune::TextEdit::new("quartz");
        s.find.searched = "quartz".into();
        s.find.found = Some(find::Found { count: 0, active: 0 });
        s.bar_inline = true;
    }),
    ("private-focused-find", |s| {
        demo_private(s);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        if let Some(id) = s.b.current().active {
            s.pages.set_secure(id, true);
            s.pages.set_nav(id, state::Nav { back: true, forward: false });
        }
        s.bar.open = true;
        s.bar.mode = state::BarMode::Find;
        s.bar.query = rune::TextEdit::new("light");
        s.find.searched = "light".into();
        s.find.found = Some(find::Found { count: 3, active: 1 });
        s.bar_inline = true;
    }),
    // ---- Extensions -----------------------------------------------------------------------------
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
    ("extensions-many", many_extensions),
    // The dock stepped to its far end (12 extensions, 7 fit at 252pt).
    ("extensions-dock-end", |s| {
        many_extensions(s);
        s.ext_dock.scroll.first = usize::MAX;
    }),
    // A narrow 180pt sidebar with nine Spaces: both strips overflow, the dock's first button
    // still sits on the first Space dot.
    ("extensions-dock-narrow", |s| {
        many_extensions(s);
        s.theme.layout.sidebar_width = 180.0;
        while s.b.spaces.len() < 9 {
            let n = s.b.spaces.len();
            s.b.new_space(&format!("Space {n}"));
        }
        s.ext_dock.scroll.first = 2;
    }),
    // Extension popups over the page on screen (headless: Lointain's own popup panel).
    ("ext-manager-popup", |s| {
        ext_manager::seed_demo_extensions(s, Some("https://fieldnotes.co/dolomites"), Some(0));
    }),
    ("ext-manager-popup-left", |s| {
        ext_manager::seed_demo_extensions(s, Some("https://fieldnotes.co/dolomites"), Some(1));
        let _ = s.set_setting("sidebar.popup", lointain_core::config_edit::TomlValue::Str("left".into()));
    }),
    ("ext-manager-private", |s| {
        demo_private(s);
        ext_manager::seed_demo_extensions(s, Some("https://fieldnotes.co/dolomites"), Some(1));
    }),
    // ---- Settings → Extensions: the one extension manager ---------------------------------------
    // The list as Chromium reads it: three store extensions and a turned-off unpacked one.
    ("settings-extensions-09", |s| {
        ext_manager::seed_demo_extensions(s, Some("https://fieldnotes.co/dolomites"), None);
        s.open_settings_section(settings::Section::Extensions);
    }),
    // `chrome://extensions/?id=<Readwise>` typed in the bar: Settings, Readwise's details open
    // (site access on specific sites, its granted site, private browsing, Remove).
    ("settings-extensions-details", |s| {
        ext_manager::seed_demo_extensions(s, Some("https://fieldnotes.co/dolomites"), None);
        let id = s.extensions[1].id.clone();
        s.open_tab(&format!("chrome://extensions/?id={id}"));
    }),
    // Developer mode on: Load unpacked and Update now, and the unpacked extension's id, folder,
    // errors and Reload.
    ("settings-extensions-developer", |s| {
        ext_manager::seed_demo_extensions(s, Some("https://fieldnotes.co/dolomites"), None);
        s.ext_bridge.snapshot = Some(ext_manager::demo_snapshot(s, true));
        s.open_extensions_settings(Some("kbfnbcaeplbcioakkpcpgfkobkghlhen"));
    }),
    // Remove pressed: Chromium asks in its own dialog over the window, and Settings says so,
    // with "Keep it" to close Chromium's question.
    ("settings-extensions-remove", |s| {
        ext_manager::seed_demo_extensions(s, Some("https://fieldnotes.co/dolomites"), None);
        let id = s.extensions[0].id.clone();
        s.open_extensions_settings(Some(&id));
        s.ext_manager.removing = Some(id);
    }),
    // Keyboard shortcuts (`chrome://extensions/shortcuts`): uBlock's popup shortcut set, one of
    // Readwise's recording, another set to work everywhere.
    ("settings-extensions-shortcuts", |s| {
        ext_manager::seed_demo_extensions(s, Some("https://fieldnotes.co/dolomites"), None);
        s.open_tab("chrome://extensions/shortcuts");
        let rw = s.extensions[1].id.clone();
        s.ext_manager.recording_shortcut = Some((rw, "save-page".into()));
    }),
    // Chromium's refusal shown in place (here: a policy-held extension the person tried to change).
    ("settings-extensions-error", |s| {
        ext_manager::seed_demo_extensions(s, Some("https://fieldnotes.co/dolomites"), None);
        s.open_settings_section(settings::Section::Extensions);
        s.ext_bridge.error = Some("Chromium could not do it: this extension is managed by your organization".into());
    }),
    // ---- Downloads & PDFs -----------------------------------------------------------------------
    ("downloads", |s| {
        demo_extensions(s);
        demo_downloads(s);
    }),
    // Approved Air Refined downloads panel + failure Beacon pill (desktop & compact 720×480).
    ("downloads-air-fail", |s| {
        demo_extensions(s);
        demo_downloads_showcase(s, false);
        let toast = lointain_core::toast::Toast::error("Download failed · Alta Via.gpx")
            .with_source(lointain_core::toast::ToastSource::Download(1))
            .with_action(lointain_core::toast::ToastAction::RetryDownload(1));
        s.push_toast(toast);
    }),
    // Approved Air Refined downloads panel + success Beacon pill with Show in Finder.
    ("downloads-air-done", |s| {
        demo_extensions(s);
        demo_downloads_showcase(s, false);
        let toast = lointain_core::toast::Toast::success("Downloaded Trail guide.pdf")
            .with_source(lointain_core::toast::ToastSource::Download(2))
            .with_action(lointain_core::toast::ToastAction::RevealDownload(2));
        s.push_toast(toast);
    }),
    // Approved Private Night downloads panel + dark Beacon failure pill with coral icon.
    ("downloads-private-fail", |s| {
        demo_private(s);
        demo_downloads_showcase(s, true);
        let toast = lointain_core::toast::Toast::error("Download failed · Alta Via.gpx")
            .with_source(lointain_core::toast::ToastSource::Download(1))
            .with_private(true);
        s.push_toast(toast);
    }),
    // Approved Private Night downloads panel + dark Beacon success pill with Show in Finder.
    ("downloads-private-done", |s| {
        demo_private(s);
        demo_downloads_showcase(s, true);
        let toast = lointain_core::toast::Toast::success("Downloaded Trail guide.pdf")
            .with_source(lointain_core::toast::ToastSource::Download(2))
            .with_action(lointain_core::toast::ToastAction::RevealDownload(2))
            .with_private(true);
        s.push_toast(toast);
    }),
    // Overflow downloads list (>3 items) showing grouped panel + Show all downloads footer.
    ("downloads-overflow", |s| {
        demo_extensions(s);
        demo_downloads_showcase(s, false);
        let at = std::time::Instant::now();
        for (id, name, bytes) in [
            (4, "Field notes 2026.pdf", 4_200_000),
            (5, "Elevation-profile.svg", 640_000),
            (6, "Quarterly-report-for-the-board-meeting-2026.zip", 18_400_000),
        ] {
            s.downloads.insert(
                0,
                downloads::Item {
                    id,
                    name: name.into(),
                    path: format!("/Users/you/Downloads/{name}"),
                    received: bytes,
                    total: bytes,
                    speed: 0,
                    state: lointain_engine::DownloadState::Done,
                    started: at,
                    started_unix: downloads::now_unix(),
                    url: format!("https://example.com/{name}"),
                    private: false,
                },
            );
        }
    }),
    // In-place Downloads sidebar view (approved 11 downloads.html) — Air light, Paused, Search, Empty, Private Night.
    ("downloads-drawer", |s| {
        demo_downloads_drawer(s, false, false);
    }),
    ("downloads-drawer-paused", |s| {
        demo_downloads_drawer(s, false, true);
    }),
    ("downloads-drawer-search", |s| {
        demo_downloads_drawer(s, false, false);
        s.downloads_drawer.query = rune::TextEdit::new("pdf");
    }),
    ("downloads-drawer-empty", |s| {
        s.downloads.clear();
        s.downloads_drawer.open = true;
    }),
    ("downloads-drawer-private", |s| {
        demo_private(s);
        demo_downloads_drawer(s, true, false);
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
            started_unix: downloads::now_unix(),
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
            s.pages.set_secure(id, true);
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
    // ---- A Space's menu & its colour -------------------------------------------------------------
    // A click on the Space's name: everything to do with the Space, in one menu.
    ("space-menu", |s| demo_space_menu(s, false)),
    // The same from the keyboard, the keys on a swatch.
    ("space-menu-keys", |s| {
        demo_space_menu(s, true);
        if let Some(m) = &mut s.tab_menu {
            m.keys = ListKeys::on(1);
            m.swatch = 3;
        }
    }),
    // The custom colour picker open in it, with a draft the window already shows.
    ("space-menu-custom", |s| {
        demo_space_menu(s, false);
        s.appearance.open_for(s.b.active_space, "#C8C8C8");
        s.appearance.picked.set_hue(300.0);
    }),
    // The picker after a click on a swatch (Pink): it stays open, on that colour.
    ("space-menu-preset-open", |s| {
        demo_space_menu(s, false);
        let pink = s.theme.space_color(1).to_string();
        s.appearance.open_for(s.b.active_space, &pink);
    }),
    // What was typed in the picker is no colour.
    ("space-menu-error", |s| {
        demo_space_menu(s, false);
        s.appearance.open_for(s.b.active_space, "#C8C8C8");
        s.appearance.picked.typed = rune::TextEdit::new("#12");
        s.appearance.picked.error = true;
    }),
    // The sidebar on the right, the picker open.
    ("space-menu-right", |s| {
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        demo_space_menu(s, false);
        s.appearance.open_for(s.b.active_space, "#C8C8C8");
        s.appearance.picked.set_hue(160.0);
    }),
    // The private Space's name: its menu has the one way out.
    ("space-menu-private", |s| {
        demo_private(s);
        demo_space_menu(s, false);
    }),
    // A Space in a colour of its own, its menu open.
    ("colour-own", |s| {
        let id = s.b.active_space;
        s.b.set_color(id, lointain_core::SpaceColor::Own("#F2A65A".into())).unwrap();
        demo_space_menu(s, false);
    }),
    // A folder in every colour, one with a colour of its own and one with none.
    ("folders-colours", demo_folder_colours),
    // ---- In the dark ----------------------------------------------------------------------------
    // The Mac is dark, or Dark is picked: every Space keeps its one colour, deep.
    ("dark-sidebar", |s| dark(s, "demo", BLUE)),
    ("dark-start", |s| dark(s, "start", BLUE)),
    ("dark-history", |s| dark(s, "history", BLUE)),
    ("dark-history-pink", |s| dark(s, "history", PINK)),
    ("dark-history-green", |s| dark(s, "history", GREEN)),
    ("dark-history-sand", |s| dark(s, "history", SAND)),
    ("dark-history-lilac", |s| dark(s, "history", LILAC)),
    ("dark-history-stone", |s| dark(s, "history", STONE)),
    ("dark-history-grey", |s| dark(s, "history", GREY)),
    ("dark-history-own", |s| dark(s, "history", lointain_core::SpaceColor::Own("#1BA39C".into()))),
    ("dark-bar", |s| dark(s, "bar-empty", GREEN)),
    ("dark-menu", |s| dark(s, "tab-menu", SAND)),
    ("dark-settings", |s| dark(s, "settings", PINK)),
    ("dark-downloads", |s| dark(s, "downloads-drawer", GREEN)),
    ("dark-notice", |s| dark(s, "toast-light-undo", STONE)),
    ("dark-confirm", |s| dark(s, "confirm-delete-space", PINK)),
    ("dark-agent", |s| dark(s, "agent-pill", GREEN)),
    ("dark-agent-card", |s| dark(s, "agent-card-asks", LILAC)),
    ("dark-link-preview", |s| dark(s, "link-preview", BLUE)),
    ("dark-recovery", |s| dark(s, "recovery-offline", BLUE)),
    ("dark-welcome", |s| dark(s, "welcome", BLUE)),
    ("dark-folders", |s| dark(s, "folders-colours", BLUE)),
    ("dark-folders-green", |s| dark(s, "folders-colours", GREEN)),
    ("dark-folders-grey", |s| dark(s, "folders-colours", GREY)),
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
    // ---- Private --------------------------------------------------------------------------------
    ("private", demo_private),
    ("private-start", |s| {
        s.b.open_private("Private");
    }),
    ("private-start-expanded", |s| {
        s.b.open_private("Private");
        s.private_info_open = true;
    }),
    ("private-start-collapsed", |s| {
        s.b.open_private("Private");
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    }),
    ("private-start-collapsed-expanded", |s| {
        s.b.open_private("Private");
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.private_info_open = true;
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
    ("downloads-private-ended", |s| {
        demo_downloads_showcase(s, false);
        demo_private(s);
        s.end_private(); // sweep: allow, a headless scene's starting state, not app behaviour
        if let Some(&id) = s.b.current().tabs.iter().find(|&&id| Some(id) != s.b.current().active) {
            let url = s.b.tab(id).map(|t| t.url.clone()).unwrap_or_default();
            s.pages.set_recovery(id, recovery::RecoveryState::unavailable(url));
        }
    }),
    ("no-sidebar", |s| {
        demo_extensions(s);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    }),
    // The Space's name in the strip opens the same menu.
    ("no-sidebar-space-menu", |s| {
        let work = s.b.spaces[1].id;
        s.b.switch_space(work).unwrap();
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.bar_inline = true;
        s.open_space_menu_at(work, [165.0, 6.0, 74.0, 27.0], tab_menu::STRIP_SPACE, false);
    }),
    // The window in macOS full screen: its three buttons are Lointain's own.
    ("full-screen", |s| s.full_screen_scene = true),
    ("full-screen-no-sidebar", |s| {
        s.full_screen_scene = true;
        s.sidebar = false;
        s.sidebar_shown = 0.0;
    }),
    ("full-screen-right", |s| {
        s.full_screen_scene = true;
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
    }),
    ("full-screen-private", |s| {
        s.b.open_private("Private");
        s.full_screen_scene = true;
    }),
    // ---- Settings & welcome ---------------------------------------------------------------------
    ("settings", |s| {
        demo_extensions(s);
        s.open_settings_section(settings::Section::Look);
    }),
    // The colour picker open under the swatches, on a colour that is only tried.
    ("settings-colour", |s| {
        demo_extensions(s);
        s.open_settings_section(settings::Section::Look);
        s.settings.picker.open_for(s.b.active_space, "#6E9AE8");
    }),
    // The same with the swatches' names shown, on a colour of the space's own.
    ("settings-colour-named", |s| {
        let _ = s.set_setting("icon_labels", lointain_core::config_edit::TomlValue::Bool(true));
        let id = s.b.active_space;
        s.b.set_color(id, lointain_core::SpaceColor::Own("#F2A65A".into())).unwrap();
        s.open_settings_section(settings::Section::Look);
        s.settings.picker.open_for(id, "#F2A65A");
        s.settings.picker.picked.typed = rune::TextEdit::new("#12");
        s.settings.picker.picked.error = true;
    }),
    ("settings-general", |s| s.open_settings()),
    ("settings-search", |s| s.open_settings_section(settings::Section::Search)),
    ("settings-history", |s| {
        s.open_settings();
        s.settings.search = rune::TextEdit::new("keep history");
    }),
    // Settings → Agent: Claude Code here and signed in, and the one thing left to do when not.
    ("settings-agent", |s| {
        s.open_settings_section(settings::Section::Agent);
        s.welcome.agent = Setup::seeded(Some(Found::Ready), false);
    }),
    ("settings-agent-sign-in", |s| {
        s.open_settings_section(settings::Section::Agent);
        s.welcome.agent = Setup::seeded(Some(Found::SignedOut), false);
    }),
    ("settings-agent-install", |s| {
        s.open_settings_section(settings::Section::Agent);
        s.welcome.agent = Setup::seeded(Some(Found::NotInstalled), false);
    }),
    ("settings-agent-looking", |s| {
        s.open_settings_section(settings::Section::Agent);
        s.welcome.agent = Setup::default();
    }),
    ("settings-agent-waiting", |s| {
        s.open_settings_section(settings::Section::Agent);
        s.welcome.agent = Setup::seeded(Some(Found::NotInstalled), true);
    }),
    ("settings-agent-unsure", |s| {
        s.open_settings_section(settings::Section::Agent);
        s.welcome.agent = Setup::seeded(Some(Found::Unsure), false);
    }),
    ("settings-agent-trouble", |s| {
        s.open_settings_section(settings::Section::Agent);
        s.welcome.agent = Setup::seeded(Some(Found::NotInstalled), false);
        s.welcome.agent_trouble = Some(crate::agent_task::no_terminal_install(Provider::Claude));
    }),
    // Private browsing, where an agent never works: no keys, and why.
    ("settings-agent-private", |s| {
        demo_private(s);
        s.open_settings_section(settings::Section::Agent);
        s.welcome.agent = Setup::seeded(Some(Found::Ready), false);
    }),
    // Codex chosen instead.
    ("settings-agent-codex", |s| {
        s.open_settings_section(settings::Section::Agent);
        demo_codex(s, Found::Ready, false);
    }),
    ("settings-agent-codex-install", |s| {
        s.open_settings_section(settings::Section::Agent);
        demo_codex(s, Found::NotInstalled, false);
    }),
    // A ChatGPT account in the place of Codex's own sign-in: while it is connected, connected, ended.
    ("settings-agent-chatgpt-signing-in", |s| demo_chatgpt(s, Found::Ready, crate::chatgpt::ChatGpt::seeded(false, false, None, true))),
    ("settings-agent-chatgpt", |s| demo_chatgpt(s, Found::Ready, crate::chatgpt::ChatGpt::seeded(true, true, Some("mira@example.com"), false))),
    ("settings-agent-chatgpt-ended", |s| demo_chatgpt(s, Found::SignedOut, crate::chatgpt::ChatGpt::seeded(true, false, Some("mira@example.com"), false))),
    ("settings-agent-chatgpt-again", |s| {
        demo_chatgpt(s, Found::Ready, crate::chatgpt::ChatGpt::seeded(false, false, Some("mira@example.com"), false));
        s.chatgpt.trouble = Some(crate::chatgpt::Trouble::OtherAccount);
    }),
    ("settings-agent-off", |s| {
        let _ = s.set_setting("agents.ask", lointain_core::config_edit::TomlValue::Bool(false));
        s.open_settings_section(settings::Section::Agent);
        s.welcome.agent = Setup::seeded(Some(Found::Ready), false);
    }),
    ("settings-tabs", |s| s.open_settings_section(settings::Section::Tabs)),
    ("settings-spaces", |s| {
        s.open_settings_section(settings::Section::Spaces);
        s.jar_map.kept = vec![("Side".into(), 4)];
    }),
    // A value that can't be used: the reason stands under the field, and the saved one stays.
    ("settings-field-error", |s| {
        s.open_settings_section(settings::Section::Search);
        s.settings.search_url = rune::TextEdit::new("https://kagi.com/search");
        settings::save_field(s, &settings::FeedbackField::SearchUrl);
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
        s.open_settings_section(settings::Section::Look);
    }),
    ("settings-split", |s| {
        demo_extensions(s);
        let page = s.b.current().active.unwrap();
        s.open_settings_section(settings::Section::Look);
        let settings_tab = s.b.current().active.unwrap();
        let _ = s.b.split(page, settings_tab, lointain_core::Side::Right);
    }),
    ("welcome", |s| {
        s.welcome.seed_demo(welcome::Step::Welcome);
    }),
    ("welcome-sidebar", |s| {
        s.welcome.seed_demo(welcome::Step::Welcome);
        s.welcome.demo = welcome::DemoView::Sidebar;
    }),
    ("welcome-split", |s| {
        s.welcome.seed_demo(welcome::Step::Welcome);
        s.welcome.demo = welcome::DemoView::Split;
    }),
    ("welcome-agent", |s| {
        s.welcome.seed_demo(welcome::Step::Welcome);
        s.welcome.demo = welcome::DemoView::Agent;
    }),
    ("welcome-motion", |s| {
        s.welcome.seed_demo(welcome::Step::Welcome);
        s.welcome.demo = welcome::DemoView::Split;
        s.welcome.trigger_reveal(welcome::RevealKind::Split);
    }),
    ("welcome-look", |s| {
        s.welcome.seed_demo(welcome::Step::MakeItYours);
    }),
    ("welcome-look-blue", |s| {
        s.welcome.seed_demo(welcome::Step::MakeItYours);
        let id = welcome::personal_space_id(s);
        let _ = s.b.set_color(id, lointain_core::SpaceColor::Palette(0));
    }),
    ("welcome-look-menu", |s| {
        s.welcome.seed_demo(welcome::Step::MakeItYours);
        s.open_menu.open("welcome-search");
    }),
    // The agent's row: what is missing, the wait while the person is in Terminal, and done.
    ("welcome-setup", |s| demo_agent_setup(s, Found::NotInstalled, false)),
    ("welcome-setup-waiting", |s| demo_agent_setup(s, Found::NotInstalled, true)),
    ("welcome-setup-sign-in", |s| demo_agent_setup(s, Found::SignedOut, false)),
    ("welcome-setup-looking", |s| {
        demo_agent_setup(s, Found::Ready, false);
        s.welcome.agent = Setup::default();
    }),
    ("welcome-setup-unsure", |s| demo_agent_setup(s, Found::Unsure, false)),
    ("welcome-setup-trouble", |s| {
        demo_agent_setup(s, Found::NotInstalled, false);
        s.welcome.agent_trouble = Some(crate::agent_task::no_terminal_install(Provider::Claude));
    }),
    ("welcome-setup-ready", |s| demo_agent_setup(s, Found::Ready, false)),
    // Nothing chosen yet: the first time, the page asks and Start browsing waits.
    ("welcome-setup-choose", |s| {
        demo_agent_setup(s, Found::Ready, false);
        s.welcome.agent_chosen = false;
        s.welcome.agents_said[Provider::Codex as usize] = Some(Found::NotInstalled);
        s.open_menu.open("welcome-agent");
    }),
    ("welcome-setup-unchosen", |s| {
        demo_agent_setup(s, Found::Ready, false);
        s.welcome.agent_chosen = false;
    }),
    ("welcome-setup-codex", |s| {
        demo_agent_setup(s, Found::SignedOut, false);
        demo_codex(s, Found::SignedOut, false);
    }),
    ("welcome-passwords-menu", |s| {
        s.welcome.seed_demo(welcome::Step::MakeItYours);
        s.open_menu.open("welcome-passwords");
    }),
    // ---- Toasts ---------------------------------------------------------------------------------
    // Space-tinted feedback in Air, Private Night and focused mode.
    ("toast-light-done", |s| {
        s.b.set_color(s.b.active_space, lointain_core::SpaceColor::Palette(4)).unwrap();
        s.notify_success("Link copied");
    }),
    ("toast-space-tint", |s| {
        s.b.set_color(s.b.active_space, lointain_core::SpaceColor::Palette(4)).unwrap();
        if let Some(id) = s.b.current().tabs.last().copied() {
            s.close(id);
        }
    }),
    ("toast-light-undo", |s| {
        let tab = s.b.current().tabs[0];
        s.undo = Some(s.snapshot_undo("Moved to Work", Some(tab)));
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
    // Dark is picked, so the window and its notice are dark too.
    ("toast-dark-scheme-error", |s| {
        let _ = s.set_setting("pages.scheme", lointain_core::config_edit::TomlValue::Str("dark".into()));
        s.warn_config("config.toml: line 14 syntax error");
    }),
    ("toast-dark-done", |s| {
        demo_private(s);
        s.notify_success("Link copied");
    }),
    ("toast-dark-error", |s| {
        demo_private(s);
        s.warn_config("config.toml: line 14 syntax error");
    }),
    // ---- Tab menu & site info -------------------------------------------------------------------
    // Native sidebar tab context menu scenes (Air, pinned, submenus, Private Night, right sidebar).
    ("tab-menu", |s| {
        let target = s.b.current().tabs[2];
        s.open_tab_menu_at(target, tab_menu::Section::Root, [10.0, 311.0, 232.0, 34.0], format!("tab-{}", target.0), false);
    }),
    // In a Space with a colour of its own, which the menu takes.
    ("tab-menu-work", |s| {
        let w = s.b.spaces[1].id;
        s.b.switch_space(w).unwrap();
        let target = s.b.current().tabs[0];
        s.open_tab_menu_at(target, tab_menu::Section::Root, [10.0, 260.0, 232.0, 34.0], format!("tab-{}", target.0), false);
    }),
    ("tab-menu-pinned", |s| {
        let target = s.b.current().pinned[0];
        s.open_tab_menu_at(target, tab_menu::Section::Root, [10.0, 126.0, 113.0, 42.0], format!("pin-{}", target.0), false);
    }),
    ("tab-menu-space", |s| {
        let target = s.b.current().tabs[2];
        s.open_tab_menu_at(target, tab_menu::Section::MoveToSpace, [10.0, 311.0, 232.0, 34.0], format!("tab-{}", target.0), true);
    }),
    ("tab-menu-split", |s| {
        let target = s.b.current().tabs[2];
        s.open_tab_menu_at(target, tab_menu::Section::SplitWith, [10.0, 311.0, 232.0, 34.0], format!("tab-{}", target.0), true);
    }),
    ("tab-menu-private", |s| {
        demo_private(s);
        let target = s.b.current().tabs[2];
        s.open_tab_menu_at(target, tab_menu::Section::Root, [10.0, 265.0, 232.0, 34.0], format!("tab-{}", target.0), false);
    }),
    ("tab-menu-right", |s| {
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        let target = s.b.current().tabs[2];
        s.open_tab_menu_at(target, tab_menu::Section::Root, [1078.0, 311.0, 232.0, 34.0], format!("tab-{}", target.0), false);
    }),
    // Site Information & Permissions (Variant 01 — Sidebar) scenes: Air, Insecure, Site Data,
    // inline permission selector, Private Night, and right sidebar.
    ("site-info", |s| {
        demo_site_tab(s, "https://fieldwork.press/dolomites", "The Dolomites — Fieldwork", true);
        let perms = lointain_engine::SitePermissions {
            camera: lointain_engine::PermissionSetting::Ask,
            microphone: lointain_engine::PermissionSetting::Ask,
            location: lointain_engine::PermissionSetting::Allow,
            notifications: lointain_engine::PermissionSetting::Block,
        };
        s.seed_site_info(site_info::Step::Overview, true, Some(perms), Some(Some(4)), Some(Some(2_516_582)), false, None);
    }),
    ("site-info-insecure", |s| {
        demo_site_tab(s, "http://archive.local/notes", "Field archive — local mirror", false);
        s.seed_site_info(site_info::Step::Overview, false, Some(Default::default()), Some(Some(3)), Some(Some(0)), false, None);
    }),
    ("site-info-select", |s| {
        demo_site_tab(s, "https://fieldwork.press/dolomites", "The Dolomites — Fieldwork", true);
        let perms = lointain_engine::SitePermissions {
            camera: lointain_engine::PermissionSetting::Ask,
            microphone: lointain_engine::PermissionSetting::Ask,
            location: lointain_engine::PermissionSetting::Allow,
            notifications: lointain_engine::PermissionSetting::Block,
        };
        s.seed_site_info(
            site_info::Step::Overview,
            true,
            Some(perms),
            Some(Some(4)),
            Some(Some(2_516_582)),
            false,
            Some(lointain_engine::SitePermission::Location),
        );
    }),
    ("site-info-data", |s| {
        demo_site_tab(s, "https://fieldwork.press/dolomites", "The Dolomites — Fieldwork", true);
        let perms = lointain_engine::SitePermissions {
            camera: lointain_engine::PermissionSetting::Ask,
            microphone: lointain_engine::PermissionSetting::Ask,
            location: lointain_engine::PermissionSetting::Allow,
            notifications: lointain_engine::PermissionSetting::Block,
        };
        s.seed_site_info(site_info::Step::SiteData, true, Some(perms), Some(Some(4)), Some(Some(2_516_582)), false, None);
    }),
    // The moment of per-space cookie jars: a page in Work names Work's own cookies.
    ("site-info-work", |s| {
        let work = s.b.spaces.iter().find(|sp| sp.name == "Work").map(|sp| sp.id).expect("demo has Work");
        let id = s.b.new_tab(work, "https://github.com/").expect("a tab in Work");
        s.b.switch_space(work).expect("Work");
        s.b.select_tab(id).expect("select");
        demo_site_tab(s, "https://github.com/", "GitHub", true);
        s.seed_site_info(site_info::Step::Overview, true, Some(Default::default()), Some(Some(6)), Some(Some(0)), false, None);
    }),
    ("site-info-data-cleared", |s| {
        demo_site_tab(s, "https://fieldwork.press/dolomites", "The Dolomites — Fieldwork", true);
        s.seed_site_info(site_info::Step::SiteData, true, Some(Default::default()), Some(Some(0)), Some(Some(0)), true, None);
    }),
    ("site-info-private", |s| {
        demo_private(s);
        let perms = lointain_engine::SitePermissions {
            camera: lointain_engine::PermissionSetting::Ask,
            microphone: lointain_engine::PermissionSetting::Ask,
            location: lointain_engine::PermissionSetting::Block,
            notifications: lointain_engine::PermissionSetting::Block,
        };
        s.seed_site_info(site_info::Step::Overview, true, Some(perms), Some(Some(2)), Some(Some(131_072)), false, None);
    }),
    ("site-info-private-data", |s| {
        demo_private(s);
        s.seed_site_info(site_info::Step::SiteData, true, Some(Default::default()), Some(Some(2)), Some(Some(131_072)), false, None);
    }),
    ("site-info-right", |s| {
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        demo_site_tab(s, "https://fieldwork.press/dolomites", "The Dolomites — Fieldwork", true);
        let perms = lointain_engine::SitePermissions {
            camera: lointain_engine::PermissionSetting::Ask,
            microphone: lointain_engine::PermissionSetting::Ask,
            location: lointain_engine::PermissionSetting::Allow,
            notifications: lointain_engine::PermissionSetting::Block,
        };
        s.seed_site_info(site_info::Step::Overview, true, Some(perms), Some(Some(4)), Some(Some(2_516_582)), false, None);
    }),
    // ---- Zoom & markers -------------------------------------------------------------------------
    // Page Zoom scenes (approved zoom.html): Air 125% popover, Private Night 125% popover, Air 100% default.
    ("zoom-air", |s| {
        demo_site_tab(s, "https://fieldnotes.travel/dolomites", "The Dolomites", true);
        s.seed_zoom(125, true, true, true);
    }),
    ("zoom-private", |s| {
        demo_private(s);
        s.seed_zoom(125, true, true, true);
    }),
    ("zoom-default", |s| {
        demo_site_tab(s, "https://fieldnotes.travel/dolomites", "The Dolomites", true);
        s.seed_zoom(100, true, true, false);
    }),
    // Approved Markers scenes: Air, Private Night, menus, inline folder editor, and command bar folder scope.
    ("markers-air", |s| {
        demo_markers(s);
    }),
    ("markers-air-collapsed", |s| {
        let (_, kf, _) = demo_markers(s);
        let sp = s.b.active_space;
        let _ = s.b.set_folder_open(sp, kf, false);
        let reg_ids: Vec<_> = s.b.current().folders_in(lointain_core::Section::Regular).map(|f| f.id).collect();
        for rf in reg_ids {
            let _ = s.b.set_folder_open(sp, rf, false);
        }
    }),
    ("markers-private", |s| {
        demo_markers_private(s);
    }),
    ("markers-private-collapsed", |s| {
        demo_markers_private(s);
        let sp = s.b.active_space;
        let fids: Vec<_> = s.b.current().folders.iter().map(|f| f.id).collect();
        for fid in fids {
            let _ = s.b.set_folder_open(sp, fid, false);
        }
    }),
    // The keys in the sidebar (⌥⌘S): on a tab beside the one on screen, on a kept folder, on the tab
    // on screen itself, on a pinned tile, and in private browsing.
    ("sidebar-keys", |s| {
        demo_folders(s, false);
        let row = s.b.current().tabs.iter().copied().find(|t| Some(*t) != s.b.current().active).unwrap();
        sidebar_keys::show_on(s, sidebar_keys::Row::Tab(row));
    }),
    ("sidebar-keys-folder", |s| {
        let (_, kf, _) = demo_markers(s);
        sidebar_keys::show_on(s, sidebar_keys::Row::Folder(kf));
    }),
    ("sidebar-keys-current", |s| {
        demo_markers(s);
        let row = s.b.current().active.unwrap();
        sidebar_keys::show_on(s, sidebar_keys::Row::Tab(row));
    }),
    ("sidebar-keys-pin", |s| {
        let row = s.b.current().pinned[0];
        sidebar_keys::show_on(s, sidebar_keys::Row::Tab(row));
    }),
    ("sidebar-keys-private", |s| {
        demo_markers_private(s);
        let row = s.b.current().tabs.iter().copied().find(|t| Some(*t) != s.b.current().active).unwrap();
        sidebar_keys::show_on(s, sidebar_keys::Row::Tab(row));
    }),
    ("markers-folder-menu", |s| {
        let (_, kf, _) = demo_markers(s);
        s.open_folder_menu_at(kf, tab_menu::Section::Root, [10.0, 218.0, 232.0, 34.0], format!("folder-{}", kf.0), false);
    }),
    ("markers-tab-menu", |s| {
        let (away_kept, _, _) = demo_markers(s);
        s.open_tab_menu_at(away_kept, tab_menu::Section::Root, [10.0, 180.0, 232.0, 34.0], format!("tab-{}", away_kept.0), false);
    }),
    ("markers-inline-editor", |s| {
        demo_markers(s);
        s.folder_editor = Some(state::FolderEditor {
            space: s.b.active_space,
            folder: None,
            section: lointain_core::Section::Kept,
            initial_tabs: vec![],
            input: rune::TextEdit::new("Refuges"),
            error: None,
        });
    }),
    ("markers-bar-folder", |s| {
        demo_markers(s);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::NewKeptFolder));
        s.bar.query = rune::TextEdit::new("Alpine Passes");
        s.bar.last_len = s.bar.query.text.len();
    }),
    // Folders as the one grouping unit: an agent's folder while its run is on and once handed
    // back (with the person's Keep / Let go menu), a folder with its own colour and the colour
    // submenu, the bar searching one folder, the folder commands, the bar's colour picker.
    ("folders-agent", |s| {
        demo_folders(s, false);
    }),
    // The same Space with the agent's last tab on screen, for a window too short to show it all
    // (`scripts/snapshots.sh` draws a `-short` scene 640 pt tall): the sidebar's list has scrolled
    // to it, whole rows between its faded edges.
    ("folders-agent-short", |s| {
        let (agent, _) = demo_folders(s, false);
        let last = *s.b.current().folder(agent).unwrap().tabs.last().unwrap();
        let _ = s.b.select_tab(last);
    }),
    // A run from outside Lointain, on its pill (`agent_pill.rs`): what the agent says it is doing, a
    // question with its two answers, what it found, and the question seen from another Space and
    // from private browsing.
    // Nothing said: the line comes from what a tab is doing.
    ("agent-reading", |s| {
        let (agent, _) = demo_folders(s, false);
        let tab = s.b.current().folder(agent).unwrap().tabs[1];
        if let Some(t) = s.b.tab_mut(tab) {
            t.loading = true;
        }
    }),
    ("agent-said", |s| {
        let (agent, _) = demo_folders(s, false);
        if let Some(log) = s.runs.log_mut(agent) {
            log.said = Some("comparing prices for 15 July".into());
        }
    }),
    // Two at work in one Space: the pill says there is another, and shows it at a press.
    ("agent-two", |s| {
        demo_folders(s, false);
        if let Ok(second) = s.b.create_agent_folder(s.b.active_space, "Ferries", "codex") {
            s.runs.start(second, &[9; 32]);
        }
    }),
    ("agent-asks", |s| {
        let (agent, _) = demo_folders(s, false);
        demo_question(s, agent);
    }),
    // The longest words a run can put on its pill, one of them with nowhere to break.
    ("agent-asks-long", |s| {
        let (agent, _) = demo_folders(s, false);
        let (reply, _) = std::sync::mpsc::channel();
        let question = "Fill in and send https://www.rifugionuvolau.it/prenotazioni/disponibilita for 14–16 July?";
        crate::agent_rows::ask(s, agent, question, Some("WWWW WWWWWWWWW WWWW WWWW"), Some("全部サイトで許可しないでください今は"), 3600, 0.0, reply, Default::default());
    }),
    // Just answered: the pill says which button the press landed on.
    ("agent-answered", |s| {
        let (agent, _) = demo_folders(s, false);
        demo_question(s, agent);
        let id = s.agent_rows.desk.on(agent).map(|q| q.id).unwrap_or_default();
        s.agent_rows.desk.see(agent, true, 0);
        crate::agent_rows::answer(s, agent, id, true, 2.0);
    }),
    ("agent-asks-keys", |s| {
        let (agent, _) = demo_folders(s, false);
        demo_question(s, agent);
        demo_card(s);
        crate::agent_pill::scene_chosen(s, 0);
    }),
    ("agent-handed-back", |s| {
        let (agent, _) = demo_folders(s, true);
        let id = s.b.current().folder(agent).unwrap().tabs[0];
        let _ = s.b.select_tab(id);
    }),
    ("agent-asks-other-space", |s| {
        let (agent, _) = demo_folders(s, false);
        demo_question(s, agent);
        let other = s.b.spaces.iter().find(|x| x.id != s.b.active_space && !x.private).map(|x| x.id).unwrap();
        s.switch_space(other);
    }),
    // A task handed to the person's own agent from the bar (`agent_task.rs`): the bar's offer,
    // the run as it goes and asks, its answer short and in full, and each way it can fail.
    ("ask-bar", |s| {
        demo_ask_bar(s);
    }),
    // The same with ⌥ held: the agent's line has the selection. And ⌘ held over a search.
    ("ask-bar-option", |s| {
        demo_ask_bar(s);
        s.bar.held = crate::bar_modifiers::Held::Option;
    }),
    ("bar-command-held", |s| {
        demo_ask_bar(s);
        s.bar.query = rune::TextEdit::new("rune");
        s.bar.last_len = 4;
        s.bar.held = crate::bar_modifiers::Held::Command;
    }),
    ("ask-bar-private", |s| {
        demo_private(s);
        demo_ask_bar(s);
    }),
    ("ask-starting", |s| {
        demo_task(s);
    }),
    ("ask-running", |s| {
        let fid = demo_task_at_work(s);
        crate::agent_rows::say(s, fid, "reading the ferry times");
    }),
    ("ask-asking", |s| {
        let fid = demo_task_at_work(s);
        let (reply, _) = std::sync::mpsc::channel();
        crate::agent_rows::ask(s, fid, "Send the booking form for Sunday?", Some("Yes, send it"), Some("Not now"), 3600, 0.0, reply, Default::default());
    }),
    // The person's agent as its pill (`agent_pill.rs`): at work, asking, made small, over; the card
    // opened with ⌥↵; and one the person moved.
    ("agent-pill", |s| {
        demo_agent(s);
    }),
    // Moved out of the way, near the page's upper right corner.
    ("agent-pill-moved", |s| {
        demo_agent(s);
        demo_moved(s);
    }),
    ("agent-pill-asks", |s| {
        demo_agent_asks(s);
    }),
    ("agent-pill-put-off", |s| {
        demo_agent_asks(s);
        crate::agent_pill::shrink_now(s);
    }),
    // A press Lointain holds, in its own words.
    ("agent-pill-held", |s| {
        let fid = demo_agent(s);
        let (reply, _) = std::sync::mpsc::channel();
        demo_on(s, fid, "Mill Street Hall");
        crate::agent_rows::hold(s, fid, "Press “Confirm booking” on millstreethall.example?", 0.0, reply, Default::default());
        let id = s.agent_rows.desk.on(fid).map(|q| q.id).unwrap_or_default();
        s.agent_rows.desk.explain(fid, id, "£280");
    }),
    // Something the agent read could go to another site with this.
    ("agent-pill-sends", |s| {
        let fid = demo_agent(s);
        let (reply, _) = std::sync::mpsc::channel();
        demo_on(s, fid, "Mill Street Hall");
        let sent = "https://millstreethall.example/book?date=12-july&guest=Ada+Lovelace";
        crate::agent_rows::hold_send(s, fid, "Send data to millstreethall.example?", sent, 0.0, reply, Default::default());
    }),
    ("agent-pill-answered", |s| {
        demo_agent_answers(s);
    }),
    // The answer collapsed back to a one-line pill over the page.
    ("agent-pill-answered-collapsed", |s| {
        demo_agent_answers(s);
        crate::agent_pill::shrink_now(s);
    }),
    // The folder opened: its answer is one press away, not said twice.
    ("agent-pill-folder", |s| {
        let fid = demo_agent_answers(s);
        let space = s.b.active_space;
        let _ = s.b.set_folder_open(space, fid, true);
    }),
    // The answer closed: its folder is on the shelf.
    ("agent-pill-closed", |s| {
        demo_agent_answers(s);
        crate::agent_pill::scene_closed(s);
    }),
    ("agent-pill-signed-out", |s| demo_failed(s, Outcome::NotSignedIn, None)),
    // A notice makes room for the pill.
    ("agent-pill-notice", |s| {
        demo_agent(s);
        s.notify_success("Link copied");
    }),
    ("agent-pill-split", |s| {
        demo_agent(s);
        let tabs: Vec<_> = s.b.current().tabs.clone();
        let _ = s.b.split(tabs[0], tabs[1], lointain_core::Side::Right);
    }),
    ("agent-card", |s| {
        let fid = demo_agent(s);
        crate::agent_task::add(s, fid, "only ones with parking");
        demo_card(s);
    }),
    ("agent-card-draft", |s| {
        demo_agent(s);
        demo_card(s);
        crate::agent_pill::scene_draft(s, "only ones with parking");
    }),
    ("agent-card-asks", |s| {
        demo_agent_asks(s);
        demo_card(s);
    }),
    ("agent-card-answered", |s| {
        demo_agent_answers(s);
        demo_card(s);
    }),
    // The card beside what the person reads: they moved it, and the page has the keys.
    ("agent-card-moved", |s| {
        demo_agent_answers(s);
        demo_moved(s);
    }),
    ("agent-card-long", |s| {
        demo_long_answer(s);
        demo_card(s);
    }),
    ("agent-card-failed", |s| {
        demo_failed(s, Outcome::Offline, None);
        demo_card(s);
    }),
    // Words typed in the bar while it is on a task: they join it, or come next.
    ("ask-bar-busy", |s| {
        demo_agent(s);
        demo_ask_bar(s);
        s.bar.query = rune::TextEdit::new("only ones with parking");
        s.bar.last_len = s.bar.query.text.len();
        s.bar.held = crate::bar_modifiers::Held::Option;
    }),
    ("ask-answered", |s| {
        let fid = demo_task_at_work(s);
        crate::agent_task::tell(s, fid, crate::agent_proc::Msg::Over(Ok("The last Sunday ferry to Morrowmere leaves at 17:45.".into())));
        demo_task_over(s);
    }),
    // The notice an answer arrives with, over whatever the person is doing.
    ("ask-notice", |s| {
        let fid = demo_task_at_work(s);
        crate::agent_task::tell(s, fid, crate::agent_proc::Msg::Over(Ok("The last Sunday ferry to Morrowmere leaves at 17:45.".into())));
        crate::agent_rows::settle_buttons(s);
        s.bar_inline = true;
    }),
    // The same with the sidebar away: the notice stays until the answer is seen.
    ("ask-notice-hidden", |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        let fid = demo_task_at_work(s);
        crate::agent_task::tell(s, fid, crate::agent_proc::Msg::Over(Ok("The last Sunday ferry to Morrowmere leaves at 17:45.".into())));
        s.bar_inline = true;
    }),
    ("ask-answered-long", |s| {
        demo_long_answer(s);
    }),
    ("ask-answer", |s| {
        let fid = demo_long_answer(s);
        s.confirm = Some(crate::confirm::SpaceConfirm::Answer { folder: fid });
        s.bar_inline = true;
    }),
    ("ask-kept", |s| {
        let fid = demo_long_answer(s);
        s.convert_folder(fid, lointain_core::Section::Kept);
        demo_task_over(s);
    }),
    ("ask-not-installed", |s| demo_failed(s, Outcome::NotInstalled, None)),
    ("ask-signed-out", |s| demo_failed(s, Outcome::NotSignedIn, None)),
    ("ask-limit", |s| demo_failed(s, Outcome::PlanLimit, Some("You’ve hit your limit · resets 3pm"))),
    // The same with the other agent on this Mac too: the task can go on with it.
    ("ask-limit-other", |s| {
        s.tasks.here = Provider::ALL.to_vec();
        demo_failed(s, Outcome::PlanLimit, Some("You’ve hit your limit · resets 3pm"));
    }),
    // A task Codex is on.
    ("ask-codex", |s| {
        demo_codex(s, Found::Ready, false);
        let fid = demo_task_at_work(s);
        crate::agent_rows::say(s, fid, "reading the ferry times");
    }),
    ("ask-offline", |s| demo_failed(s, Outcome::Offline, None)),
    ("ask-busy", |s| demo_failed(s, Outcome::Busy, None)),
    ("ask-too-new", |s| {
        demo_codex(s, Found::Ready, false);
        demo_failed(s, Outcome::TooNew, None);
    }),
    ("ask-codex-outdated", |s| {
        demo_codex(s, Found::Ready, false);
        demo_failed(s, Outcome::Outdated, None);
    }),
    // Signed out, with the other agent on this Mac too.
    ("ask-signed-out-other", |s| {
        s.tasks.here = Provider::ALL.to_vec();
        demo_failed(s, Outcome::NotSignedIn, None);
    }),
    ("ask-failed", |s| demo_failed(s, Outcome::Failed, Some("API Error: 529 Overloaded. This is a server-side issue, usually temporary."))),
    ("ask-stopped", |s| {
        let fid = demo_task_at_work(s);
        crate::agent_task::stop(s, fid);
        demo_task_over(s);
    }),
    // The source of the welcome's preview of a task (`assets/welcome/Agent.jpg`): its answer, in
    // the Space of the other previews (`scripts/welcome-agent-preview.sh`).
    ("welcome-agent-preview", |s| {
        demo_welcome_task(s);
    }),
    ("welcome-agent-preview-codex", |s| {
        let _ = s.set_setting("agents.program", lointain_core::config_edit::TomlValue::Str(Provider::Codex.key().into()));
        demo_welcome_task(s);
    }),
    // The website's picture of a task (`site/horizon/ask.webp`): a run at work, in the window
    // the other pictures there have (1040x620 at scale 2).
    ("site-agent", |s| {
        let fid = demo_welcome_run(s);
        crate::agent_rows::say(s, fid, "comparing the Sunday trains");
        // The site draws its own page over the window's: the agent is where that leaves it seen.
        crate::agent_pill::shrink_now(s);
    }),
    ("agent-asks-private", |s| {
        let (agent, _) = demo_folders(s, false);
        demo_question(s, agent);
        s.open_private();
    }),
    ("folders-agent-done-menu", |s| {
        let (agent, _) = demo_folders(s, true);
        s.open_folder_menu_at(agent, tab_menu::Section::Root, [10.0, 330.0, 232.0, 34.0], format!("folder-{}", agent.0), false);
    }),
    // The menu of the folder holding the tab on screen: the only one that shows the folder keys.
    ("folders-current-menu", |s| {
        let (_, transit) = demo_folders(s, true);
        let tab = s.b.current().folder(transit).unwrap().tabs[0];
        let _ = s.b.select_tab(tab);
        s.open_folder_menu_at(transit, tab_menu::Section::Root, [10.0, 300.0, 232.0, 34.0], format!("folder-{}", transit.0), false);
    }),
    // Folders at rest, open and closed, with their own colours and pages that have icons.
    ("folders-peek", demo_folder_peek),
    ("folders-colour-menu", |s| {
        let (_, transit) = demo_folders(s, true);
        s.open_folder_menu_at(transit, tab_menu::Section::FolderColour, [10.0, 300.0, 232.0, 34.0], format!("folder-{}", transit.0), false);
    }),
    ("folders-bar-scope", |s| {
        let (_, transit) = demo_folders(s, true);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Folder(transit));
    }),
    ("folders-bar-commands", |s| {
        demo_folders(s, true);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("this folder");
        s.bar.last_len = s.bar.query.text.len();
    }),
    ("folders-bar-colour", |s| {
        let (_, transit) = demo_folders(s, true);
        s.colour_folder = Some(transit);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::FolderColour));
    }),
    // ---- History & space search in the bar ------------------------------------------------------
    // Native History Timeline (Variant 01 — Timeline) scenes: Air, Private Night, select/bulk,
    // custom range, by-site grouping, context menu, modals, drag-to-keep, and split view.
    ("history", |s| {
        demo_history(s);
    }),
    ("history-private", |s| {
        demo_markers_private(s);
        history::seed_demo_scene(s);
        history::seed_busy_scene(s);
        s.hovered = None;
        s.open_history();
    }),
    ("history-select", |s| {
        demo_history(s);
        s.history_ui.select_mode(true);
        for title in ["The Dolomites — Fieldwork", "Lago di Braies loop"] {
            let row = s.history_ui.listing.shown.as_ref().and_then(|l| l.rows.iter().find(|r| r.title == title).cloned());
            s.history_ui.pick(&row.expect("a page of the demo's today"));
        }
    }),
    ("history-custom-range", |s| {
        demo_history(s);
        s.history_ui.date = lointain_core::history::DateFilter::Custom;
        s.history_ui.from = rune::TextEdit::new("2026-12-10");
        s.history_ui.to = rune::TextEdit::new("2026-12-13");
    }),
    // The Shelf view: folders and Spaces let go, the pointer on one; found by a tab inside; empty;
    // out of reach in private browsing; in a narrow pane.
    ("history-shelf", |s| {
        demo_history_shelf(s);
        let kyoto = s.b.archived.iter().find(|a| a.name == "Kyoto").map(|a| a.id).expect("Kyoto let go");
        s.history_ui.hovered_row = Some(history::shelf::row_key(ShelfId::Space(kyoto)));
    }),
    ("history-shelf-search", |s| {
        demo_history_shelf(s);
        s.history_ui.search = rune::TextEdit::new("ski pass");
    }),
    ("history-shelf-empty", |s| {
        s.open_history();
        s.show_history_shelf(true);
    }),
    ("history-shelf-private", |s| {
        demo_shelf(s);
        demo_private(s);
        s.open_history();
        s.show_history_shelf(true);
    }),
    ("history-shelf-split", |s| {
        demo_history_shelf(s);
        let (hist, page) = (s.b.current().active.unwrap(), s.b.current().tabs[0]);
        s.b.split(page, hist, lointain_core::Side::Right).unwrap();
    }),
    ("history-by-site", |s| {
        demo_history(s);
        s.history_ui.group = lointain_core::history::HistoryGroup::ByWebsite;
        s.history_ui.sort = lointain_core::history::HistorySort::MostVisited;
    }),
    ("history-context", |s| {
        demo_history(s);
        // Its page is on another day too.
        let key = demo_history_row(s);
        s.history_ui.open_menu(&key, [260.0, 178.0], false);
    }),
    ("history-keep-modal", |s| {
        demo_history(s);
        s.history_ui.modal = Some(history::HistoryModal::KeepInSpace {
            entries: vec![(
                "https://fieldwork.press/dolomites".into(),
                "The Dolomites — Fieldwork".into(),
            )],
        });
    }),
    ("history-clear", |s| {
        demo_history(s);
        s.history_ui.modal = Some(history::HistoryModal::ClearHistory {
            range: lointain_core::history::ClearRange::Today });
    }),
    // Two of today's pages were visited before too: the dialog says those visits stay.
    ("history-clear-older", |s| {
        demo_history(s);
        let now = s.history_ui.fixed_clock.map_or(0, |c| c.0);
        let again = s.history.iter().filter(|h| h.last < now - 86_400).take(2).cloned().map(|h| lointain_core::commands::HistoryEntry { last: now - 60, ..h }).collect();
        s.history_store.add(again);
        s.history_ui.modal = Some(history::HistoryModal::ClearHistory { range: lointain_core::history::ClearRange::Today });
        s.open_menu.open("history-clear-range-btn");
    }),
    ("history-drag-space", |s| {
        demo_history(s);
        let work = s.b.spaces[1].id;
        s.history_drag = vec![(
            "https://fieldwork.press/dolomites".into(),
            "The Dolomites — Fieldwork".into(),
        )];
        s.history_ui.dragged = Some(demo_history_row(s));
        s.drag = Some(drag::Drag {
            at: Some([60.0, 834.0]),
            ..drag::Drag::history_at(1, drag::Spot::Space(work))
        });
    }),
    ("history-drag-kept", |s| {
        demo_history(s);
        s.history_drag = vec![(
            "https://fieldwork.press/dolomites".into(),
            "The Dolomites — Fieldwork".into(),
        )];
        s.history_ui.dragged = Some(demo_history_row(s));
        s.drag = Some(drag::Drag {
            at: Some([126.0, 210.0]),
            ..drag::Drag::history_at(1, drag::Spot::KeptGap(1))
        });
    }),
    ("history-split", |s| {
        let (_, _, reg) = demo_markers(s);
        history::seed_demo_scene(s);
        history::seed_busy_scene(s);
        s.hovered = None;
        s.open_history();
        let hist = s.b.current().active.unwrap();
        let _ = s.b.split(reg, hist, lointain_core::Side::Right);
    }),
    // Spaces in command bar: typing exact Space name "Work" keeps Web Search selected on row 0,
    // with exact matching Space "Work" directly below on row 1.
    ("bar-space-query", |s| {
        demo_space_bar(s);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("Work");
        s.bar.last_len = s.bar.query.text.len();
        s.bar.sel = 0;
    }),
    // Typing "Work" + Down selects Space "Work" with Space dot, ⇥ Options, and Switch to Space ↵.
    ("bar-space-selected", |s| {
        demo_space_bar(s);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("Work");
        s.bar.last_len = s.bar.query.text.len();
        s.bar.sel = 1;
    }),
    // Pressing Tab / Options on "Work" locks the scoped Work Space pill with actions, open tabs,
    // and kept links (including a closed kept link).
    ("bar-space-scope", |s| {
        let work = demo_space_bar(s);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Space(work));
        s.bar.saved_query = "Work".into();
        s.bar.saved_sel = 1;
        s.bar.query = rune::TextEdit::new("");
        s.bar.sel = 0;
    }),
    // Current Space ("Personal") scoped pill showing useful current-Space actions, open tabs, and kept links.
    ("bar-space-current", |s| {
        let _ = demo_space_bar(s);
        let personal = s.b.active_space;
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Space(personal));
        s.bar.saved_query = "Personal".into();
        s.bar.saved_sel = 1;
        s.bar.query = rune::TextEdit::new("");
        s.bar.sel = 0;
    }),
    // Private Night dark mode typing "Work" + Down: Web Search leads, Space "Work" offers Switch
    // only (no ⇥ Options / no cross-private keep or move).
    ("bar-space-private", |s| {
        demo_private(s);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("Work");
        s.bar.last_len = s.bar.query.text.len();
        s.bar.sel = 1;
    }),
    // ---- Hover preview --------------------------------------------------------------------------
    // Snapshot 02 tab hover preview: open ordinary tab with cached thumbnail on Air.
    ("hover-preview", |s| {
        let (_, _, reg) = demo_markers(s);
        s.hovered = Some(reg);
        let url = s.b.tab(reg).unwrap().url.clone();
        let (px, bytes) = demo_scene_thumb_alps();
        s.hover_preview.seed_thumbnail(reg, url, px, bytes);
        s.hover_preview.show_at(hover_preview::PreviewTarget::Tab(reg), reg, [10.0, 410.0, 232.0, 34.0]);
    }),
    // Snapshot 02 tab hover preview: closed kept link (text-only with "· Kept link").
    ("hover-preview-kept", |s| {
        let _ = demo_markers(s);
        let closed_kept = s
            .b
            .current()
            .folders_in(lointain_core::Section::Kept)
            .flat_map(|f| f.tabs.iter().copied())
            .find(|&id| s.b.tab(id).is_some_and(|t| !t.open))
            .unwrap();
        s.hovered = Some(closed_kept);
        s.hover_preview.show_at(
            hover_preview::PreviewTarget::Tab(closed_kept),
            closed_kept,
            [10.0, 290.0, 216.0, 34.0],
        );
    }),
    // Snapshot 02 tab hover preview: open ordinary tab with unavailable snapshot (text-only).
    ("hover-preview-unavailable", |s| {
        let (_, _, reg) = demo_markers(s);
        s.hovered = Some(reg);
        s.hover_preview.show_at(hover_preview::PreviewTarget::Tab(reg), reg, [10.0, 410.0, 232.0, 34.0]);
    }),
    // Snapshot 02 tab hover preview: non-active split pair showing both panes and twin thumbnails.
    ("hover-preview-split", |s| {
        let (active, _, _) = demo_markers(s);
        let sp = s.b.active_space;
        let a = s.b.new_tab(sp, "https://www.sbb.ch/en/timetable").unwrap();
        if let Some(t) = s.b.tab_mut(a) {
            t.title = "Zürich HB to Bolzano — Timetable".into();
            t.loading = false;
        }
        let b = s.b.new_tab(sp, "https://www.notion.so/dolomites-notes").unwrap();
        if let Some(t) = s.b.tab_mut(b) {
            t.title = "Trip notes · December".into();
            t.loading = false;
        }
        let _ = s.b.split(a, b, lointain_core::Side::Right);
        let _ = s.b.select_tab(active);
        let split = *s.b.current().split_of(a).unwrap();
        let (px_a, bytes_a) = demo_scene_thumb_alps();
        let (px_b, bytes_b) = demo_scene_thumb_note();
        s.hover_preview.seed_thumbnail(a, s.b.tab(a).unwrap().url.clone(), px_a, bytes_a);
        s.hover_preview.seed_thumbnail(b, s.b.tab(b).unwrap().url.clone(), px_b, bytes_b);
        s.hovered = Some(a);
        s.hover_preview.show_at(hover_preview::PreviewTarget::Split(split), a, [10.0, 480.0, 232.0, 34.0]);
    }),
    // Snapshot 02 tab hover preview: Private Night (strictly text-only, no thumbnail).
    ("hover-preview-private", |s| {
        demo_private(s);
        let bg = s.b.current().tabs[2];
        s.hovered = Some(bg);
        s.hover_preview.show_at(hover_preview::PreviewTarget::Tab(bg), bg, [10.0, 280.0, 232.0, 34.0]);
    }),
    // Snapshot 02 tab hover preview with right-side sidebar (anchored left of the sidebar).
    ("hover-preview-right", |s| {
        let (_, _, reg) = demo_markers(s);
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        s.hovered = Some(reg);
        let url = s.b.tab(reg).unwrap().url.clone();
        let (px, bytes) = demo_scene_thumb_alps();
        s.hover_preview.seed_thumbnail(reg, url, px, bytes);
        s.hover_preview.show_at(hover_preview::PreviewTarget::Tab(reg), reg, [1038.0, 410.0, 232.0, 34.0]);
    }),
    // Right-click after hover: preview dismissed immediately and full tab_menu open for target.
    ("hover-preview-menu", |s| {
        let (_, _, reg) = demo_markers(s);
        s.hovered = Some(reg);
        s.open_tab_menu_at(reg, tab_menu::Section::Root, [10.0, 410.0, 232.0, 34.0], format!("tab-{}", reg.0), false);
    }),
    // ---- Spaces footer: overflow, reorder & archive ---------------------------------------------
    // Approved horizontal Spaces footer overflow scenes (4 fits unchanged, 6 & 10 with chevrons,
    // scrolled window, drag-over-arrow armed, Private Night, right sidebar, and compact width).
    ("spaces-overflow-4", |s| {
        demo_spaces_overflow(s, 4);
    }),
    ("spaces-overflow-6", |s| {
        demo_spaces_overflow(s, 6);
    }),
    ("spaces-overflow-10", |s| {
        demo_spaces_overflow(s, 10);
    }),
    ("spaces-picker", |s| {
        demo_spaces_overflow(s, 10);
        s.bar_inline = true;
        s.bar.open = true;
        s.enter_command_scope(lointain_core::scope::CommandScope::Spaces);
        s.bar.from_space_header = true;
    }),
    ("spaces-overflow-scrolled", |s| {
        demo_spaces_overflow(s, 10);
        spaces_footer::step_manual(s, 3);
    }),
    ("spaces-overflow-drag-arrow", |s| {
        demo_spaces_overflow(s, 10);
        let tab = s.b.current().tabs[0];
        s.drag = Some(drag::Drag {
            item: drag::DragItem::Tab(tab),
            tab,
            over: None,
            last: None,
            at: Some([149.0, 998.0]),
            grab: [15.0, 15.0],
        });
        s.spaces_footer.drag_arrow = Some(spaces_footer::DragArrowHold {
            dir: 1,
            since: 0.80,
            repeated: false,
        });
    }),
    ("spaces-overflow-private", |s| {
        demo_spaces_overflow(s, 8);
        demo_private(s);
        spaces_footer::reveal_active(s);
    }),
    ("spaces-overflow-right", |s| {
        demo_spaces_overflow(s, 10);
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        spaces_footer::step_manual(s, 2);
    }),
    ("spaces-overflow-compact", |s| {
        demo_spaces_overflow(s, 10);
        s.theme.layout.sidebar_width = 208.0;
        spaces_footer::reveal_active(s);
    }),
    // Swiping sideways on the sidebar (`space_swipe.rs`): Personal sliding left as Work comes in,
    // past half way (the colour mostly Work's), the rubber band before the first Space, and Work
    // landing after the switch.
    ("space-swipe", |s| {
        let w = s.theme.layout.sidebar_width;
        space_swipe::pose(s, -w * 0.38);
    }),
    ("space-swipe-far", |s| {
        let w = s.theme.layout.sidebar_width;
        space_swipe::pose(s, -w * 0.7);
    }),
    ("space-swipe-edge", |s| {
        space_swipe::pose(s, 160.0);
    }),
    // A Space with kept and regular folders sliding in all the way, beside the same Space at
    // rest: the two must match where it lands, or the content jumps when the swipe lands.
    ("space-swipe-folders-in", |s| {
        demo_folders(s, true);
        let personal = s.b.active_space;
        let work = s.b.spaces[1].id;
        s.switch_space(work);
        s.switch_space(personal);
        s.switch_space(work);
        let w = s.theme.layout.sidebar_width;
        space_swipe::pose(s, w);
    }),
    ("space-swipe-folders-landed", |s| {
        demo_folders(s, true);
        let personal = s.b.active_space;
        let work = s.b.spaces[1].id;
        s.switch_space(work);
        s.switch_space(personal);
    }),
    ("space-swipe-back", |s| {
        let w = s.theme.layout.sidebar_width;
        let work = s.b.spaces[1].id;
        s.switch_space(work);
        space_swipe::pose(s, w * 0.3);
    }),
    // Approved horizontal Space dot reordering scenes (lifted dot + tooltip + shifted neighbors,
    // Undo toast after drop, compact sidebar, overflowing strip, and Private Night).
    ("space-reorder-drag", |s| {
        demo_spaces_overflow(s, 4);
        let work = s.b.spaces[1].id;
        spaces_footer::pose_reorder(s, work, 10.0, [115.0, 834.0]);
    }),
    ("space-reorder-undo", |s| {
        demo_spaces_overflow(s, 4);
        s.bar_inline = true;
        let work = s.b.spaces[1].id;
        s.commit_space_reorder(work, 3);
    }),
    ("space-reorder-compact", |s| {
        demo_spaces_overflow(s, 4);
        s.theme.layout.sidebar_width = 208.0;
        spaces_footer::reveal_active(s);
        let work = s.b.spaces[1].id;
        spaces_footer::pose_reorder(s, work, 26.0, [92.0, 454.0]);
    }),
    ("space-reorder-overflow", |s| {
        demo_spaces_overflow(s, 10);
        let work = s.b.spaces[1].id;
        spaces_footer::pose_reorder(s, work, 28.0, [122.0, 834.0]);
    }),
    ("space-reorder-private", |s| {
        demo_spaces_overflow(s, 4);
        demo_private(s);
        spaces_footer::reveal_active(s);
        let work = s.b.spaces[1].id;
        spaces_footer::pose_reorder(s, work, 28.0, [98.0, 834.0]);
    }),
    // The shelf: letting a Space go (confirm, Undo toast), a Space let go staying out of ordinary
    // search, the one list (folders, Spaces and closed tabs, one with its text still there), found
    // by a tab inside, empty, deleting from it, and out of reach in private browsing.
    ("let-go-space-confirm", |s| {
        let dolomites = demo_let_go_spaces(s, false);
        s.bar_inline = true;
        s.confirm = Some(crate::confirm::SpaceConfirm::Archive { space: dolomites, return_focus: None });
    }),
    ("let-go-space-toast", |s| {
        let dolomites = demo_let_go_spaces(s, false);
        s.archive_space(dolomites); // sweep: allow, headless scene starting state, not app behaviour
    }),
    ("let-go-normal-search", |s| {
        let _ = demo_let_go_spaces(s, true);
        demo_type(s, "Dolomites");
    }),
    ("shelf", |s| {
        demo_shelf(s);
        demo_scope(s, "Shelf", lointain_core::scope::CommandScope::Shelf);
    }),
    ("shelf-search", |s| {
        demo_shelf(s);
        demo_scope(s, "Shelf", lointain_core::scope::CommandScope::Shelf);
        s.bar.query = rune::TextEdit::new("ski pass");
        s.bar.last_len = s.bar.query.text.len();
    }),
    ("shelf-command", |s| {
        demo_shelf(s);
        demo_type(s, "archive");
    }),
    ("shelf-empty", |s| demo_scope(s, "Shelf", lointain_core::scope::CommandScope::Shelf)),
    ("shelf-delete-confirm", |s| {
        demo_shelf(s);
        let kyoto = s.b.archived.iter().find(|a| a.name == "Kyoto").map(|a| a.id).expect("Kyoto let go");
        s.bar_inline = true;
        s.confirm = Some(confirm::SpaceConfirm::DeleteShelved { item: ShelfId::Space(kyoto), return_filter: Some(String::new()), return_focus: None });
    }),
    ("shelf-delete-folder-confirm", |s| {
        demo_shelf(s);
        let winter = s.b.archived_folders[0].id;
        s.bar_inline = true;
        s.confirm = Some(confirm::SpaceConfirm::DeleteShelved { item: ShelfId::Folder(winter), return_filter: Some(String::new()), return_focus: None });
    }),
    // ⇧⌘T after a folder was let go and its Undo went: the folder is back, not an older tab.
    ("shelf-reopened", |s| {
        demo_markers(s);
        s.bar_inline = true;
        let transit = s.b.current().folders.iter().find(|f| f.name == "Transit").map(|f| f.id).unwrap();
        s.let_go_folder(transit); // sweep: allow, headless scene starting state, not app behaviour
        s.toast = Default::default();
        s.reopen(); // sweep: allow, headless scene starting state, not app behaviour
    }),
    ("shelf-private", |s| {
        demo_shelf(s);
        demo_private(s);
        demo_type(s, "Shelf");
    }),
    // ---- Peek, sleeping tabs & audio ------------------------------------------------------------
    // Auto-reveal floating sidebar ("peek") scenes for focused mode (`target/peek-native/`).
    ("peek-focused", |s| {
        let _ = demo_markers(s);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.bar_inline = true;
    }),
    ("peek-air", |s| {
        let _ = demo_markers(s);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.bar_inline = true;
        s.peek.show_sticky();
    }),
    ("peek-right", |s| {
        let _ = demo_markers(s);
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.bar_inline = true;
        s.peek.show_sticky();
    }),
    ("peek-private", |s| {
        demo_private(s);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.bar_inline = true;
        s.peek.show_sticky();
    }),
    ("peek-split", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Right).unwrap();
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.bar_inline = true;
        s.peek.show_sticky();
    }),
    ("peek-menu", |s| {
        let (_, _, reg) = demo_markers(s);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.bar_inline = true;
        s.peek.show_sticky();
        s.open_tab_menu_at(reg, tab_menu::Section::Root, [16.0, 392.0, 232.0, 34.0], format!("tab-{}", reg.0), false);
    }),
    ("peek-hover", |s| {
        let (_, _, reg) = demo_markers(s);
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.bar_inline = true;
        s.peek.show_sticky();
        s.hovered = Some(reg);
        let url = s.b.tab(reg).unwrap().url.clone();
        let (px, bytes) = demo_scene_thumb_alps();
        s.hover_preview.seed_thumbnail(reg, url, px, bytes);
        s.hover_preview.show_at(hover_preview::PreviewTarget::Tab(reg), reg, [16.0, 392.0, 232.0, 34.0]);
    }),
    // Sleeping tabs, the quiet look (`target/tabs-review/sleeping.html`): one space with the tab
    // in view, two sleeping tabs, an awake one and a closed kept link. A sleeping row dims
    // exactly as the resting link does (faded icon, muted title) and gets no icon of its own.
    ("sleeping-tabs", |s| {
        let _ = demo_sleeping(s);
    }),
    // The Snapshot of a sleeping tab: its cached thumbnail, faded, and "Asleep · last seen 2 h ago".
    ("sleeping-tabs-preview", |s| {
        let (asleep, _) = demo_sleeping(s);
        s.hovered = Some(asleep);
        let url = s.b.tab(asleep).unwrap().url.clone();
        let (px, bytes) = demo_scene_thumb_alps();
        s.hover_preview.seed_thumbnail(asleep, url, px, bytes);
        s.hover_preview.show_at(hover_preview::PreviewTarget::Tab(asleep), asleep, [10.0, 232.0, 232.0, 34.0]);
    }),
    // The right-click menu of an awake tab out of view: "Put to sleep" and "Sleep other tabs".
    ("sleeping-tabs-menu", |s| {
        let (_, awake) = demo_sleeping(s);
        s.hovered = Some(awake);
        s.open_tab_menu_at(awake, tab_menu::Section::Root, [10.0, 270.0, 232.0, 34.0], format!("tab-{}", awake.0), false);
    }),
    // Tab audio controls on Air: playing & muted kept/regular rows, silent rows with no gutter,
    // playing pin (favicon slot), and a split pair with one playing half.
    ("audio-tabs", |s| {
        let sp = s.b.active_space;
        let pins = s.b.current().pinned.clone();
        let regs = s.b.current().tabs.clone();
        if let Some(&pin0) = pins.first() {
            s.audio.seed_playing(pin0);
        }
        if let Some(&t0) = regs.first() {
            if let Some(t) = s.b.tab_mut(t0) {
                t.url = "https://www.nts.live/".into();
                t.title = "NTS Radio".into();
                t.loading = false;
            }
            let _ = s.b.keep_tab(t0);
            s.audio.seed_playing(t0);
        }
        if let Some(&t1) = regs.get(1) {
            if let Some(t) = s.b.tab_mut(t1) {
                t.url = "https://studio.example.com/session".into();
                t.title = "Studio session".into();
                t.loading = false;
            }
            let _ = s.b.keep_tab(t1);
            s.audio.seed_site_muted("studio.example.com", false);
        }
        let active_id = regs.get(2).copied().unwrap_or_else(|| s.b.new_tab(sp, "https://en.wikipedia.org/wiki/Horizon").unwrap());
        if let Some(t) = s.b.tab_mut(active_id) {
            t.url = "https://en.wikipedia.org/wiki/Horizon".into();
            t.title = "Horizon — Wikipedia".into();
            t.loading = false;
        }
        let sc = s.b.new_tab(sp, "https://soundcloud.com/discover").unwrap();
        if let Some(t) = s.b.tab_mut(sc) {
            t.title = "SoundCloud".into();
            t.loading = false;
        }
        s.audio.seed_playing(sc);
        let notes = s.b.new_tab(sp, "https://notes.example.com/field").unwrap();
        if let Some(t) = s.b.tab_mut(notes) {
            t.title = "Field notes".into();
            t.loading = false;
        }
        let sp_a = s.b.new_tab(sp, "https://radio.garden/").unwrap();
        if let Some(t) = s.b.tab_mut(sp_a) {
            t.title = "Radio Garden".into();
            t.loading = false;
        }
        s.audio.seed_playing(sp_a);
        let sp_b = s.b.new_tab(sp, "https://docs.rs/").unwrap();
        if let Some(t) = s.b.tab_mut(sp_b) {
            t.title = "Docs.rs".into();
            t.loading = false;
        }
        let _ = s.b.split(sp_a, sp_b, lointain_core::Side::Right);
        let _ = s.b.select_tab(active_id);
        s.hovered = Some(sc);
    }),
    // Right-click exact target tab menu on a site-muted kept tab while other tabs are audible.
    ("audio-menu", |s| {
        let sp = s.b.active_space;
        let regs = s.b.current().tabs.clone();
        let nts = regs[0];
        if let Some(t) = s.b.tab_mut(nts) {
            t.url = "https://www.nts.live/".into();
            t.title = "NTS Radio".into();
            t.loading = false;
        }
        let _ = s.b.keep_tab(nts);
        s.audio.seed_playing(nts);

        let studio = regs[1];
        if let Some(t) = s.b.tab_mut(studio) {
            t.url = "https://studio.example.com/session".into();
            t.title = "Studio session".into();
            t.loading = false;
        }
        let _ = s.b.keep_tab(studio);
        s.audio.seed_site_muted("studio.example.com", false);

        let active_id = regs[2];
        if let Some(t) = s.b.tab_mut(active_id) {
            t.url = "https://en.wikipedia.org/wiki/Horizon".into();
            t.title = "Horizon — Wikipedia".into();
            t.loading = false;
        }
        let sc = s.b.new_tab(sp, "https://soundcloud.com/discover").unwrap();
        if let Some(t) = s.b.tab_mut(sc) {
            t.title = "SoundCloud".into();
            t.loading = false;
        }
        s.audio.seed_playing(sc);
        let _ = s.b.select_tab(active_id);
        s.hovered = Some(studio);
        s.open_tab_menu_at(studio, tab_menu::Section::Root, [10.0, 224.0, 232.0, 34.0], format!("tab-{}", studio.0), false);
    }),
    // Tab audio controls in Private Night: lavender speaker glyphs, isolated private session.
    ("audio-private", |s| {
        s.open_private();
        let sp = s.b.active_space;
        let nts = s.b.new_tab(sp, "https://www.nts.live/").unwrap();
        if let Some(t) = s.b.tab_mut(nts) {
            t.title = "NTS Radio".into();
            t.loading = false;
        }
        let _ = s.b.keep_tab(nts);
        s.audio.seed_playing(nts);

        let studio = s.b.new_tab(sp, "https://studio.example.com/session").unwrap();
        if let Some(t) = s.b.tab_mut(studio) {
            t.title = "Studio session".into();
            t.loading = false;
        }
        let _ = s.b.keep_tab(studio);
        s.audio.seed_muted(studio);

        let active_id = s.b.new_tab(sp, "https://en.wikipedia.org/wiki/Horizon").unwrap();
        if let Some(t) = s.b.tab_mut(active_id) {
            t.title = "Horizon — Wikipedia".into();
            t.loading = false;
        }
        let sc = s.b.new_tab(sp, "https://soundcloud.com/discover").unwrap();
        if let Some(t) = s.b.tab_mut(sc) {
            t.title = "SoundCloud".into();
            t.loading = false;
        }
        s.audio.seed_playing(sc);
        let notes = s.b.new_tab(sp, "https://notes.example.com/field").unwrap();
        if let Some(t) = s.b.tab_mut(notes) {
            t.title = "Field notes".into();
            t.loading = false;
        }
        let _ = s.b.select_tab(active_id);
        s.hovered = Some(sc);
    }),
    // ---- Recovery, link preview, link status & nav history --------------------------------------
    // Native 01 Horizon page recovery scenes (Air light, split, focused mode, Private Night).
    ("recovery-unavailable", |s| {
        if let Some(id) = s.b.current().active {
            if let Some(t) = s.b.tab_mut(id) {
                t.url = "https://fieldnotes.travel/dolomites".into();
                t.title = "The Dolomites".into();
                t.loading = false;
            }
            let mut rec = recovery::RecoveryState::unavailable("https://fieldnotes.travel/dolomites");
            rec.apply_load_detail("https://fieldnotes.travel/dolomites", -105, "ERR_NAME_NOT_RESOLVED");
            s.pages.set_recovery(id, rec);
        }
    }),
    ("recovery-offline", |s| {
        if let Some(id) = s.b.current().active {
            if let Some(t) = s.b.tab_mut(id) {
                t.url = "https://fieldnotes.travel/dolomites".into();
                t.title = "The Dolomites".into();
                t.loading = false;
            }
            let rec = recovery::RecoveryState::offline("https://fieldnotes.travel/dolomites");
            s.pages.set_recovery(id, rec);
        }
    }),
    ("recovery-crashed", |s| {
        if let Some(id) = s.b.current().active {
            if let Some(t) = s.b.tab_mut(id) {
                t.url = "https://fieldnotes.travel/dolomites".into();
                t.title = "The Dolomites".into();
                t.loading = false;
            }
            let rec = recovery::RecoveryState::crashed("https://fieldnotes.travel/dolomites");
            s.pages.set_recovery(id, rec);
        }
    }),
    ("recovery-details", |s| {
        if let Some(id) = s.b.current().active {
            if let Some(t) = s.b.tab_mut(id) {
                t.url = "https://fieldnotes.travel/dolomites".into();
                t.title = "The Dolomites".into();
                t.loading = false;
            }
            let mut rec = recovery::RecoveryState::unavailable("https://fieldnotes.travel/dolomites");
            rec.apply_load_detail("https://fieldnotes.travel/dolomites", -105, "ERR_NAME_NOT_RESOLVED");
            rec.details_open = true;
            s.pages.set_recovery(id, rec);
        }
    }),
    ("recovery-split", |s| {
        let tabs: Vec<_> = s.b.current().ordered().collect();
        if tabs.len() >= 2 {
            let left = tabs[0];
            let right = tabs[1];
            let _ = s.b.split(left, right, lointain_core::Side::Right);
            if let Some(t) = s.b.tab_mut(right) {
                t.url = "https://fieldnotes.travel/dolomites".into();
                t.title = "The Dolomites".into();
                t.loading = false;
            }
            let mut rec = recovery::RecoveryState::unavailable("https://fieldnotes.travel/dolomites");
            rec.apply_load_detail("https://fieldnotes.travel/dolomites", -105, "ERR_NAME_NOT_RESOLVED");
            s.pages.set_recovery(right, rec);
            let _ = s.b.select_tab(right);
        }
    }),
    ("recovery-focused", |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        if let Some(id) = s.b.current().active {
            if let Some(t) = s.b.tab_mut(id) {
                t.url = "https://fieldnotes.travel/dolomites".into();
                t.title = "The Dolomites".into();
                t.loading = false;
            }
            let mut rec = recovery::RecoveryState::unavailable("https://fieldnotes.travel/dolomites");
            rec.apply_load_detail("https://fieldnotes.travel/dolomites", -105, "ERR_NAME_NOT_RESOLVED");
            s.pages.set_recovery(id, rec);
        }
    }),
    ("recovery-private", |s| {
        demo_private(s);
        if let Some(id) = s.b.current().active {
            if let Some(t) = s.b.tab_mut(id) {
                t.url = "https://fieldnotes.travel/dolomites".into();
                t.title = "The Dolomites".into();
                t.loading = false;
            }
            let rec = recovery::RecoveryState::crashed("https://fieldnotes.travel/dolomites");
            s.pages.set_recovery(id, rec);
        }
    }),
    ("link-preview", |s| {
        s.bar_inline = true;
        let sp = s.b.active_space;
        let src = s.b.current().active;
        s.link_preview = Some(crate::link_preview::LinkPreview {
            jar: 0,
            key: lointain_engine::PageKey::Preview(0),
            source_tab: src,
            source_space: sp,
            private: false,
            url: "https://www.valgardena.it/en/seceda-ridge-trail".into(),
            title: "Seceda ridge trail".into(),
            loading: false,
            secure: true,
            failed: false,
            demo: Some(crate::link_preview::DemoPreviewContent {
                kicker: "VAL GARDENA  /  HIKING".into(),
                heading: "Seceda ridge trail".into(),
                meta: "6.2 km  ·  2 h 30 min  ·  Moderate".into(),
                paragraphs: vec![
                    "Follow the path east from the upper cable car station. The first lookout is a short walk across open grassland, with views of the entire ridge.".into(),
                    "At the fork, take the lower path toward Pieralongia and follow the signs for Col Raiser.".into(),
                ],
            }),
        });
    }),
    ("link-preview-compact", |s| {
        s.bar_inline = true;
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        let sp = s.b.active_space;
        let src = s.b.current().active;
        s.link_preview = Some(crate::link_preview::LinkPreview {
            jar: 0,
            key: lointain_engine::PageKey::Preview(0),
            source_tab: src,
            source_space: sp,
            private: false,
            url: "https://www.valgardena.it/en/seceda-ridge-trail".into(),
            title: "Seceda ridge trail".into(),
            loading: false,
            secure: true,
            failed: false,
            demo: Some(crate::link_preview::DemoPreviewContent {
                kicker: "VAL GARDENA  /  HIKING".into(),
                heading: "Seceda ridge trail".into(),
                meta: "6.2 km  ·  2 h 30 min  ·  Moderate".into(),
                paragraphs: vec![
                    "Follow the path east from the upper cable car station. The first lookout is a short walk across open grassland, with views of the entire ridge.".into(),
                ],
            }),
        });
    }),
    ("link-preview-private", |s| {
        s.bar_inline = true;
        demo_private(s);
        let pid = s.b.active_space;
        let src = s.b.current().active;
        s.link_preview = Some(crate::link_preview::LinkPreview {
            jar: 0,
            key: lointain_engine::PageKey::Preview(0),
            source_tab: src,
            source_space: pid,
            private: true,
            url: "https://www.valgardena.it/en/seceda-ridge-trail".into(),
            title: "Seceda ridge trail".into(),
            loading: false,
            secure: true,
            failed: false,
            demo: Some(crate::link_preview::DemoPreviewContent {
                kicker: "VAL GARDENA  /  HIKING".into(),
                heading: "Seceda ridge trail".into(),
                meta: "6.2 km  ·  2 h 30 min  ·  Moderate".into(),
                paragraphs: vec![
                    "Private preview stays in-memory and isolated from history, session, and normal spaces.".into(),
                ],
            }),
        });
    }),
    ("quick-preview-window", |s| {
        s.bar_inline = true;
        s.quick_preview = Some(crate::link_preview::QuickPreview {
            jar: 0,
            key: lointain_engine::PageKey::Preview(1),
            url: "https://www.valgardena.it/en/seceda-ridge-trail".into(),
            title: "Seceda ridge trail".into(),
            loading: false,
            secure: true,
            failed: false,
            frame: [220.0, 110.0, crate::link_preview::QUICK_DEFAULT_W, crate::link_preview::QUICK_DEFAULT_H],
            demo: Some(crate::link_preview::DemoPreviewContent {
                kicker: "VAL GARDENA  /  HIKING".into(),
                heading: "Seceda ridge trail".into(),
                meta: "6.2 km  ·  2 h 30 min  ·  Moderate".into(),
                paragraphs: vec![
                    "Opened from another macOS app in a lightweight window. Promote into a tab anytime, or press Escape to dismiss.".into(),
                ],
            }),
        });
    }),
    // Approved 01 Page corner hovered link destination pill (Air, bottom-left).
    ("link-status", |s| {
        s.bar_inline = true;
        if let Some(id) = s.b.current().active {
            s.link_status.set_demo(id, "https://www.valgardena.it/en/hiking/seceda-ridge-trail/", false);
        }
    }),
    // Hovered link destination pill dodged to bottom-right when pointer overlaps bottom-left.
    ("link-status-right", |s| {
        s.bar_inline = true;
        if let Some(id) = s.b.current().active {
            s.link_status.set_demo(id, "https://en.wikipedia.org/wiki/Val_Gardena?oldid=42#Geography", true);
        }
    }),
    // Hovered link destination pill in Focused Mode (sidebar hidden).
    ("link-status-focused", |s| {
        s.bar_inline = true;
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        if let Some(id) = s.b.current().active {
            s.pages.set_secure(id, true);
            s.link_status.set_demo(id, "https://www.seceda.it/en/timetable-and-prices", false);
        }
    }),
    // Hovered link destination pill inside the right pane of a Split View.
    ("link-status-split", |s| {
        s.bar_inline = true;
        let tabs: Vec<_> = s.b.current().ordered().collect();
        s.b.split(tabs[3], tabs[1], lointain_core::Side::Right).unwrap();
        s.link_status.set_demo(tabs[1], "https://docs.rs/tokio/latest/tokio/sync/struct.Mutex.html", false);
    }),
    // Hovered link destination pill in Private Night dark mode.
    ("link-status-private", |s| {
        demo_private(s);
        s.bar_inline = true;
        if let Some(id) = s.b.current().active {
            s.link_status.set_demo(id, "https://www.valgardena.it/en/hiking/seceda-ridge-trail/", false);
        }
    }),
    // Very long URL truncated cleanly within bounds (desktop & compact 720×480).
    ("link-status-long", |s| {
        s.bar_inline = true;
        if let Some(id) = s.b.current().active {
            s.link_status.set_demo(
                id,
                "https://analytics.example.org/reports/2026/q4/regional-trails/dolomites/seceda-ridge-elevation-profile?utm_source=fieldnotes&region=south-tyrol&format=detailed#elevation-chart",
                false,
            );
        }
    }),
    // Hover-driven Back/Forward tab navigation history popover (Air light, left sidebar).
    ("nav-history-back", |s| {
        s.bar_inline = true;
        if let Some(id) = s.b.current().active {
            s.pages.set_nav(id, state::Nav { back: true, forward: true });
            s.nav_history.seed_open(id, nav_history::NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, demo_nav_stack(), 4);
        }
    }),
    // Forward history popover (Air light, left sidebar).
    ("nav-history-forward", |s| {
        s.bar_inline = true;
        if let Some(id) = s.b.current().active {
            s.pages.set_nav(id, state::Nav { back: true, forward: true });
            s.nav_history.seed_open(id, nav_history::NavDirection::Forward, [194.0, 5.0, 30.0, 28.0], false, demo_nav_stack(), 4);
        }
    }),
    // Back history popover in Private Night dark mode.
    ("nav-history-private", |s| {
        demo_private(s);
        s.bar_inline = true;
        if let Some(id) = s.b.current().active {
            s.pages.set_nav(id, state::Nav { back: true, forward: true });
            s.nav_history.seed_open(id, nav_history::NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, demo_nav_stack(), 4);
        }
    }),
    // Back history popover in focused mode (collapsed top strip).
    ("nav-history-strip", |s| {
        s.bar_inline = true;
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        if let Some(id) = s.b.current().active {
            s.pages.set_nav(id, state::Nav { back: true, forward: true });
            s.nav_history.seed_open(id, nav_history::NavDirection::Back, [105.0, 5.0, 27.0, 27.0], true, demo_nav_stack(), 4);
        }
    }),
    // Back history popover with sidebar on the right (clamped within right window edge).
    ("nav-history-right", |s| {
        s.bar_inline = true;
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        if let Some(id) = s.b.current().active {
            s.pages.set_nav(id, state::Nav { back: true, forward: true });
            s.nav_history.seed_open(id, nav_history::NavDirection::Back, [1184.0, 5.0, 30.0, 28.0], false, demo_nav_stack(), 4);
        }
    }),
    // Long scrollable Back history list (tests scroll clamping on desktop and 720×480).
    ("nav-history-long", |s| {
        s.bar_inline = true;
        if let Some(id) = s.b.current().active {
            s.pages.set_nav(id, state::Nav { back: true, forward: false });
            let mut stack = demo_nav_stack();
            for i in 1..=10 {
                stack.push(lointain_engine::NavHistoryEntry {
                    id: 100 + i,
                    url: format!("https://stage{i}.dolomites.guide/trail-{i}"),
                    title: format!("Dolomites Stage {i} — High Route Notes"),
                });
            }
            let cur = stack.len() - 1;
            s.nav_history.seed_open(id, nav_history::NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, stack, cur);
        }
    }),
    // Back history popover over a split view.
    ("nav-history-split", |s| {
        s.bar_inline = true;
        let sp = s.b.active_space;
        let a = s.b.current().active.unwrap();
        let b = s.b.new_tab(sp, "https://www.valgardena.it/en/").unwrap();
        if let Some(t) = s.b.tab_mut(b) {
            t.title = "Val Gardena trails".into();
            t.loading = false;
        }
        let _ = s.b.split(a, b, lointain_core::Side::Right);
        let _ = s.b.select_tab(a);
        s.pages.set_nav(a, state::Nav { back: true, forward: true });
        s.nav_history.seed_open(a, nav_history::NavDirection::Back, [162.0, 5.0, 30.0, 28.0], false, demo_nav_stack(), 4);
    }),
    // The card that sends a crash report or feedback (`report.rs`).
    ("report-crash", demo_crash),
    ("report-read", |s| {
        demo_crash(s);
        s.reports.card.as_mut().unwrap().reading = true;
    }),
    ("report-read-long", |s| {
        demo_crash(s);
        let mut c = report::Card::demo_long();
        c.reading = true;
        s.reports.card = Some(c);
    }),
    // A crash put aside can still be reported from the feedback card.
    ("report-feedback-crash", |s| {
        demo_crash(s);
        s.reports.put_aside_demo();
    }),
    ("report-failed", |s| {
        demo_crash(s);
        let c = s.reports.card.as_mut().unwrap();
        c.note = rune::TextEdit::new("I closed a split while a download was finishing. The page on the right was a video, and I think it was still playing. It has happened twice today.");
        c.problem = Some("Could not send it. Check your connection and try again.".into());
    }),
    ("report-feedback", |s| {
        s.bar_inline = true;
        s.reports.card = Some(report::Card::demo_feedback());
    }),
    ("report-feedback-failures", |s| {
        s.bar_inline = true;
        s.reports.card = Some(report::Card::demo_feedback_failures());
    }),
    ("report-signal", |s| {
        demo_crash(s);
        let mut c = report::Card::demo_signal_crash();
        c.reading = true;
        s.reports.card = Some(c);
    }),
    ("report-page", |s| {
        SCENES.iter().find(|(n, _)| *n == "recovery-crashed").unwrap().1(s);
        s.bar_inline = true;
        s.reports.card = Some(report::Card::demo_page());
    }),
    ("report-page-read", |s| {
        SCENES.iter().find(|(n, _)| *n == "recovery-crashed").unwrap().1(s);
        s.bar_inline = true;
        let mut c = report::Card::demo_page_helper();
        c.reading = true;
        s.reports.card = Some(c);
    }),
    ("report-private", |s| {
        demo_private(s);
        s.bar_inline = true;
        s.reports.card = Some(report::Card::demo_feedback_private());
    }),
    // ---- Copy hint & tab selection --------------------------------------------------------------
    // Quiet noninteractive "Copy link" shortcut discovery tooltip (inline on short domain, Air light).
    ("copy-hint", |s| {
        if let Some(t) = s.b.active_tab().map(|t| (t.id, t.url.clone())) {
            s.pages.set_secure(t.0, true);
            s.copy_hint.show_for_scene(t.0, t.1);
        }
    }),
    // "Copy link" above-address fallback on a long domain (Air light, keeping Space name visible).
    ("copy-hint-long", |s| {
        if let Some(id) = s.b.current().active {
            if let Some(tab) = s.b.tab_mut(id) {
                tab.url = "https://fieldnotes.travel/italy/the-dolomites".into();
                tab.title = "The Dolomites — Field Notes".into();
            }
            s.pages.set_secure(id, true);
            s.copy_hint.show_for_scene(id, "https://fieldnotes.travel/italy/the-dolomites");
        }
    }),
    // "Copy link" shortcut discovery tooltip in Private Night dark mode (long domain -> above-address fallback).
    ("copy-hint-private", |s| {
        demo_private(s);
        if let Some(t) = s.b.active_tab().map(|t| (t.id, t.url.clone())) {
            s.pages.set_secure(t.0, true);
            s.copy_hint.show_for_scene(t.0, t.1);
        }
    }),
    // "Copy link" inline hint in Private Night dark mode on a short domain.
    ("copy-hint-private-short", |s| {
        demo_private(s);
        if let Some(first) = s.b.current().tabs.first().copied() {
            let _ = s.b.select_tab(first);
            if let Some(tab) = s.b.tab_mut(first) {
                tab.url = "https://proton.me/".into();
            }
            s.pages.set_secure(first, true);
            s.copy_hint.show_for_scene(first, "https://proton.me/");
        }
    }),
    // "Copy link" tooltip reflecting a customized page.copy_url shortcut (⌥⌘K).
    ("copy-hint-custom", |s| {
        let actions: Vec<&str> = lointain_core::commands::Action::ALL.iter().map(|a| a.id()).collect();
        let km = lointain_core::keys::Keymap::parse("\"page.copy_url\" = \"cmd+alt+k\"\n", &actions).unwrap();
        s.set_keymap(km);
        if let Some(t) = s.b.active_tab().map(|t| (t.id, t.url.clone())) {
            s.pages.set_secure(t.0, true);
            s.copy_hint.show_for_scene(t.0, t.1);
        }
    }),
    // "Copy link" tooltip with sidebar on the right.
    ("copy-hint-right", |s| {
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        if let Some(t) = s.b.active_tab().map(|t| (t.id, t.url.clone())) {
            s.pages.set_secure(t.0, true);
            s.copy_hint.show_for_scene(t.0, t.1);
        }
    }),
    // "Copy link" tooltip inside the peeking sidebar in focused mode.
    ("copy-hint-peek", |s| {
        s.bar_inline = true;
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.peek.show_sticky();
        if let Some(t) = s.b.active_tab().map(|t| (t.id, t.url.clone())) {
            s.pages.set_secure(t.0, true);
            s.copy_hint.show_for_scene(t.0, t.1);
        }
    }),
    // Multi-tab sidebar selection on Air light mode (active white tab distinct from 3 grey selected tabs + tray).
    ("selection-air", |s| {
        setup_selection_scene(s, false);
    }),
    // Multi-tab sidebar selection with right-click bulk context menu open.
    ("selection-menu", |s| {
        setup_selection_scene(s, false);
        s.bar_inline = true;
        let mut tx = rune::Tx::default();
        s.open_selection_menu_at(tab_menu::Section::Root, [10.0, 290.0, 232.0, 34.0], "tab-4", false, &mut tx);
    }),
    // Multi-tab sidebar selection in Private Night dark mode (Move to Space guarded/disabled).
    ("selection-night", |s| {
        setup_selection_scene(s, true);
    }),
    // Multi-tab sidebar selection with sidebar placed on the right.
    ("selection-right", |s| {
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        setup_selection_scene(s, false);
    }),
    // Multi-tab sidebar selection inside the floating peeking sidebar in focused mode.
    ("selection-peek", |s| {
        s.bar_inline = true;
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.peek.show_sticky();
        setup_selection_scene(s, false);
    }),
    // Mixed Kept + Regular multi-selection showing New folder guarded/disabled while Move stays enabled.
    ("selection-mixed", |s| {
        setup_selection_scene(s, false);
        let sp = s.b.active_space;
        if let Some(&kept_id) = s.b.current().kept.first() {
            s.tab_selection.tabs.insert(kept_id);
            s.tab_selection.space = Some(sp);
        }
    }),
    // Multi-tab drag over the Work Space dot (stacked 30pt badge + count, haloed dot, dimmed sources, hidden tray).
    ("selection-drag-space", |s| {
        setup_selection_drag_scene(s, false, false);
        let work = s.b.spaces[1].id;
        let ordered = s.ordered_selected_tabs();
        let lead = ordered[0];
        s.drag_tabs = ordered.clone();
        s.drag = Some(drag::Drag {
            at: Some([56.0, 826.0]),
            ..drag::Drag::tabs_at(lead, ordered.len(), drag::Spot::Space(work))
        });
    }),
    // Multi-tab drag over a collapsed eligible regular folder ("Summer trip") with dashed highlight.
    ("selection-drag-folder", |s| {
        let fid = setup_selection_drag_scene(s, false, true).expect("folder");
        let ordered = s.ordered_selected_tabs();
        let lead = ordered[0];
        s.drag_tabs = ordered.clone();
        s.drag = Some(drag::Drag {
            at: Some([178.0, 316.0]),
            ..drag::Drag::tabs_at(lead, ordered.len(), drag::Spot::FolderTab { folder: fid, gap: 1, on_header: true })
        });
    }),
    // Multi-tab drag reordering selected tabs with thin 2pt insertion guide + 6pt dot and dimmed sources.
    ("selection-drag-reorder", |s| {
        setup_selection_drag_scene(s, false, false);
        let ordered = s.ordered_selected_tabs();
        let lead = ordered[0];
        let gap = s.b.current().tabs.len().saturating_sub(1);
        s.drag_tabs = ordered.clone();
        s.drag = Some(drag::Drag {
            at: Some([178.0, 544.0]),
            ..drag::Drag::tabs_at(lead, ordered.len(), drag::Spot::Gap { pinned: false, gap })
        });
    }),
    // Compact-window multi-tab drag reorder (fits 720×480 cleanly).
    ("selection-drag-compact", |s| {
        setup_selection_drag_scene(s, false, false);
        let ordered = s.ordered_selected_tabs();
        let lead = ordered[0];
        s.drag_tabs = ordered.clone();
        s.drag = Some(drag::Drag {
            at: Some([178.0, 326.0]),
            ..drag::Drag::tabs_at(lead, ordered.len(), drag::Spot::Gap { pinned: false, gap: 2 })
        });
    }),
    // Multi-tab drag in Private Night dark mode (lavender count badge & insertion guide, private isolation).
    ("selection-drag-night", |s| {
        setup_selection_drag_scene(s, true, false);
        let ordered = s.ordered_selected_tabs();
        let lead = ordered[0];
        let gap = s.b.current().tabs.len().saturating_sub(1);
        s.drag_tabs = ordered.clone();
        s.drag = Some(drag::Drag {
            at: Some([178.0, 340.0]),
            ..drag::Drag::tabs_at(lead, ordered.len(), drag::Spot::Gap { pinned: false, gap })
        });
    }),
    // Multi-tab drag with sidebar placed on the right over the Work Space dot.
    ("selection-drag-right", |s| {
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        setup_selection_drag_scene(s, false, false);
        let work = s.b.spaces[1].id;
        let ordered = s.ordered_selected_tabs();
        let lead = ordered[0];
        s.drag_tabs = ordered.clone();
        s.drag = Some(drag::Drag {
            at: Some([1124.0, 826.0]),
            ..drag::Drag::tabs_at(lead, ordered.len(), drag::Spot::Space(work))
        });
    }),
    // ---- Space rename, create, confirm & context ------------------------------------------------
    // Inline Space rename in the sidebar header (preselected text, dot preserved, compact check button).
    ("space-rename-inline", |s| {
        let sp = s.b.active_space;
        let mut ed = rune::TextEdit::new("Dolomites trip");
        ed.set_selection(0, ed.text.len());
        ed.focused = true;
        s.renaming = Some((sp, ed));
    }),
    // Command bar Rename Space scope with prefilled/typed new name.
    ("space-rename-bar", |s| {
        let sp = s.b.active_space;
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.scope = Some(lointain_core::scope::BarScope::Command(
            lointain_core::scope::CommandScope::RenameSpace { space: Some(sp), from_space_scope: false },
        ));
        s.bar.saved_query = "rename space".into();
        s.bar.query = rune::TextEdit::new("Dolomites trip");
        s.bar.last_len = s.bar.query.text.len();
    }),
    // Space renamed confirmation toast with targeted Undo button.
    ("space-rename-toast", |s| {
        let sp = s.b.active_space;
        let _ = s.rename_space_to(sp, "Dolomites trip");
    }),
    // Right-side sidebar inline Space rename.
    ("space-rename-right", |s| {
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        let sp = s.b.active_space;
        let mut ed = rune::TextEdit::new("Dolomites trip");
        ed.set_selection(0, ed.text.len());
        ed.focused = true;
        s.renaming = Some((sp, ed));
    }),
    // Collapsed sidebar peek held open during inline Space rename.
    ("space-rename-peek", |s| {
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.bar_inline = true;
        s.peek.phase = sidebar_peek::Phase::Visible;
        let sp = s.b.active_space;
        let mut ed = rune::TextEdit::new("Dolomites trip");
        ed.set_selection(0, ed.text.len());
        ed.focused = true;
        s.renaming = Some((sp, ed));
    }),
    // Inline New Space creation in the sidebar header (opened by footer +, empty placeholder, next automatic palette dot).
    ("space-create-inline", |s| {
        let mut ed = rune::TextEdit::new("");
        ed.focused = true;
        s.creating_space = Some(ed);
    }),
    // Inline New Space creation with typed name ready to commit on Enter or checkmark.
    ("space-create-typed", |s| {
        let mut ed = rune::TextEdit::new("Italy trip");
        ed.focused = true;
        s.creating_space = Some(ed);
    }),
    // Inline New Space creation opened from Private Night (previews next normal Space palette dot).
    ("space-create-private", |s| {
        let _ = s.b.open_private("Private");
        let mut ed = rune::TextEdit::new("Research");
        ed.focused = true;
        s.creating_space = Some(ed);
    }),
    // Right-side sidebar inline New Space creation.
    ("space-create-right", |s| {
        let _ = s.set_setting("sidebar.side", lointain_core::config_edit::TomlValue::Str("right".into()));
        let mut ed = rune::TextEdit::new("Italy trip");
        ed.focused = true;
        s.creating_space = Some(ed);
    }),
    // Spec 14: single tab closed immediately with small Undo notification pill (Air).
    ("confirm-tab-closed", |s| {
        if let Some(id) = s.b.current().tabs.last().copied() {
            s.close(id);
        }
    }),
    // Spec 14: 3 tabs bulk-closed immediately with small Undo notification pill (Air).
    ("confirm-bulk-closed", |s| {
        let sp = s.b.active_space;
        let t1 = s.b.new_tab(sp, "https://fieldnotes.travel/dolomites").unwrap();
        let t2 = s.b.new_tab(sp, "https://trenitalia.it/bolzano").unwrap();
        let t3 = s.b.new_tab(sp, "https://valgardena.it/trail-conditions").unwrap();
        s.tab_selection.space = Some(sp);
        s.tab_selection.tabs.extend([t1, t2, t3]);
        s.close_selected_tabs();
    }),
    // Spec 14: compact confirmation popup for letting a Space go, with truthful consequences (Air).
    ("confirm-let-go-space", |s| {
        let sp = s.b.active_space;
        s.confirm = Some(confirm::SpaceConfirm::Archive { space: sp, return_focus: None });
    }),
    // Spec 14: compact confirmation popup for deleting a Space from the shelf with truthful counts (Air).
    ("confirm-delete-shelved", |s| {
        let trip = s.b.new_space("Italy trip");
        let _ = s.b.set_color(trip, lointain_core::SpaceColor::Own("#8CCB9B".into()));
        for i in 1..=12 {
            let _ = s.b.add_kept_link(trip, &format!("https://italy.example/link-{i}"), &format!("Kept link {i}"), None, None);
        }
        for i in 1..=3 {
            let tid = s.b.new_tab(trip, &format!("https://italy.example/tab-{i}")).unwrap();
            if let Some(t) = s.b.tab_mut(tid) {
                t.title = format!("Italy tab {i}");
                t.loading = false;
            }
        }
        s.history_ui.fixed_clock = Some((1_797_130_000, 0));
        if let Ok((aid, _, _)) = s.b.archive_space(trip, 1_797_125_000) {
            let personal = s.b.spaces[0].id;
            let _ = s.b.switch_space(personal);
            s.confirm = Some(confirm::SpaceConfirm::DeleteShelved {
                item: ShelfId::Space(aid),
                return_filter: None,
                return_focus: None,
            });
        }
    }),
    // Spec 14: Private Night tab closed immediately with private-lane Undo notification pill.
    ("confirm-tab-closed-private", |s| {
        let (priv_id, _) = s.b.open_private("Private");
        let _ = s.b.new_tab(priv_id, "https://private.example/notes");
        let extra = s.b.new_tab(priv_id, "https://private.example/draft").unwrap();
        s.close(extra);
    }),
    // Right-click active Space dot context menu (its whole menu).
    ("space-context-dot", |s| {
        s.bar_inline = true;
        let sp = s.b.active_space;
        s.open_space_menu_at(sp, [10.0, 820.0, 28.0, 28.0], format!("space-{}", sp.0), false);
    }),
    // Right-click background Space dot context menu targeting Work while Personal stays active.
    ("space-context-bg-dot", |s| {
        s.bar_inline = true;
        let work = s.b.spaces[1].id;
        s.open_space_menu_at(work, [42.0, 820.0, 28.0, 28.0], format!("space-{}", work.0), false);
    }),
    // Right-click the private Space's dot, inside it: one way out, on the key that lets a Space go.
    ("space-context-private-dot", |s| {
        demo_private(s);
        s.bar_inline = true;
        let sp = s.b.active_space;
        s.open_space_menu_at(sp, [106.0, 820.0, 28.0, 28.0], format!("space-{}", sp.0), false);
    }),
    // ⇧⌘W in private browsing: ending it is asked like letting any Space go.
    ("confirm-end-private", |s| {
        demo_private(s);
        s.confirm = Some(confirm::SpaceConfirm::EndPrivate { return_focus: None });
    }),
    // The colour picker in the menu of Work, a Space in the background: Personal keeps its colour.
    ("space-context-bg-colour", |s| {
        s.bar_inline = true;
        let work = s.b.spaces[1].id;
        s.open_space_menu_at(work, [42.0, 820.0, 28.0, 28.0], format!("space-{}", work.0), false);
        s.appearance.open_for(work, "#6E9AE8");
    }),
    // ---- Empty states & duplicate tabs ----------------------------------------------------------
    // Expanded empty Kept folder showing the subtle "Drag tabs here" drop hint.
    ("empty-folder", |s| {
        let sp = s.b.active_space;
        let _ = s.b.create_folder(sp, "Italy trip", lointain_core::Section::Kept, &[]);
    }),
    // Dragging a tab directly over an expanded empty folder's "Drag tabs here" hint.
    ("empty-folder-drag", |s| {
        let sp = s.b.active_space;
        if let Ok(fid) = s.b.create_folder(sp, "Italy trip", lointain_core::Section::Kept, &[])
            && let Some(&tab) = s.b.current().tabs.first()
        {
            s.drag = Some(drag::Drag {
                at: Some([120.0, 260.0]),
                ..drag::Drag::at(tab, drag::Spot::FolderTab { folder: fid, gap: 0, on_header: false })
            });
        }
    }),
    // History tab with a non-matching search query showing "No pages found" and "Clear search".
    ("history-no-match", |s| {
        history::seed_demo_scene(s);
        s.open_history();
        s.history_ui.search = rune::TextEdit::new("Venice");
    }),
    // Truly empty History tab showing "No browsing history yet." with no filter-reset controls.
    ("history-empty", |s| {
        s.use_history(crate::history_store::HistoryStore::in_memory(&[]));
        s.open_history();
    }),
    // 05 Duplicate tabs (Air light): exact already-open URL offers Open in a new tab first,
    // then Already open / Switch rows with Space context.
    ("bar-duplicate", |s| {
        let personal = s.b.active_space;
        let t1 = s.b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
        let tab = s.b.tab_mut(t1).unwrap();
        tab.title = "The Dolomites".into();
        tab.loading = false;
        let _ = s.b.select_tab(t1);
        if let Some(work) = s.b.spaces.iter().find(|sp| sp.name == "Work").map(|sp| sp.id) {
            let t2 = s.b.new_tab(work, "https://fieldnotes.co/dolomites").unwrap();
            let tab2 = s.b.tab_mut(t2).unwrap();
            tab2.title = "The Dolomites — Notes".into();
            tab2.loading = false;
            let _ = s.b.create_folder(work, "Italy trip", lointain_core::Section::Regular, &[t2]);
        }
        let _ = s.b.switch_space(personal);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("fieldnotes.co/dolomites");
        s.bar.last_len = s.bar.query.text.len();
        s.bar.sel = 0;
    }),
    // 05 Duplicate tabs (Air light): Down arrow selects the Already open row ("Switch ↵").
    ("bar-duplicate-switch", |s| {
        let personal = s.b.active_space;
        let t1 = s.b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
        let tab = s.b.tab_mut(t1).unwrap();
        tab.title = "The Dolomites".into();
        tab.loading = false;
        let _ = s.b.select_tab(t1);
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("fieldnotes.co/dolomites");
        s.bar.last_len = s.bar.query.text.len();
        s.bar.sel = 1;
    }),
    // 05 Duplicate tabs (Private Night): isolated to private tabs only, with "Private" Space context.
    ("bar-duplicate-private", |s| {
        let personal = s.b.active_space;
        let n1 = s.b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
        s.b.tab_mut(n1).unwrap().title = "Personal Dolomites (hidden)".into();
        let (priv_sp, _) = s.b.open_private("Private");
        let p1 = s.b.new_tab(priv_sp, "https://fieldnotes.co/dolomites").unwrap();
        let tab = s.b.tab_mut(p1).unwrap();
        tab.title = "The Dolomites".into();
        tab.loading = false;
        s.bar.open = true;
        s.bar_inline = true;
        s.bar.query = rune::TextEdit::new("fieldnotes.co/dolomites");
        s.bar.last_len = s.bar.query.text.len();
        s.bar.sel = 0;
    }),
    // ---- Switcher & page menu -------------------------------------------------------------------
    // 06 Lightweight Ctrl+Tab switcher (Air desktop & compact): cached preview + lightweight cards.
    ("switcher", |s| {
        let sp = s.b.active_space;
        // Build the 3 Study 06 tabs in MRU order: "The Dolomites" (active, cached Alps preview),
        // "Train to Bolzano" (selected next MRU), "Trail conditions".
        let t3 = s.b.new_tab(sp, "https://fieldnotes.co/trail-conditions").unwrap();
        s.b.tab_mut(t3).unwrap().title = "Trail conditions".into();
        s.b.tab_mut(t3).unwrap().loading = false;
        s.pages.attach_live(t3, s.b.tab_jar(t3));
        let t2 = s.b.new_tab(sp, "https://www.trenitalia.com/bolzano").unwrap();
        s.b.tab_mut(t2).unwrap().title = "Train to Bolzano".into();
        s.b.tab_mut(t2).unwrap().loading = false;
        s.pages.attach_live(t2, s.b.tab_jar(t2));
        let t1 = s.b.new_tab(sp, "https://fieldnotes.co/dolomites").unwrap();
        s.b.tab_mut(t1).unwrap().title = "The Dolomites".into();
        s.b.tab_mut(t1).unwrap().loading = false;
        s.pages.attach_live(t1, s.b.tab_jar(t1));
        let (px, bytes) = demo_scene_thumb_alps();
        s.hover_preview.seed_thumbnail(t1, "https://fieldnotes.co/dolomites", px, bytes);
        // Keep only these three open so the 3-card Study 06 grid is crystal clear.
        let keep = [t1, t2, t3];
        let others: Vec<_> = s.b.current().ordered().filter(|id| !keep.contains(id)).collect();
        for id in others {
            let _ = s.b.close_tab(id);
        }
        let _ = s.b.select_tab(t1);
        switcher::show_for_scene(s, 1);
    }),
    // 06 Lightweight Ctrl+Tab switcher (Private Night): strictly no thumbnails, lavender focus rim.
    ("switcher-private", |s| {
        demo_private(s);
        switcher::show_for_scene(s, 1);
    }),
    // 06 Lightweight Ctrl+Tab switcher with a sleeping tab: shows sleeping state without waking.
    ("switcher-sleeping", |s| {
        s.engine_live = true;
        let sp = s.b.active_space;
        let t3 = s.b.new_tab(sp, "https://fieldnotes.co/trail-conditions").unwrap();
        s.b.tab_mut(t3).unwrap().title = "Trail conditions".into();
        s.b.tab_mut(t3).unwrap().loading = false;
        // t3 intentionally NOT live in s.pages => sleeping!
        let t2 = s.b.new_tab(sp, "https://www.trenitalia.com/bolzano").unwrap();
        s.b.tab_mut(t2).unwrap().title = "Train to Bolzano".into();
        s.b.tab_mut(t2).unwrap().loading = false;
        s.pages.attach_live(t2, s.b.tab_jar(t2));
        let t1 = s.b.new_tab(sp, "https://fieldnotes.co/dolomites").unwrap();
        s.b.tab_mut(t1).unwrap().title = "The Dolomites".into();
        s.b.tab_mut(t1).unwrap().loading = false;
        s.pages.attach_live(t1, s.b.tab_jar(t1));
        let (px, bytes) = demo_scene_thumb_alps();
        s.hover_preview.seed_thumbnail(t1, "https://fieldnotes.co/dolomites", px, bytes);
        let keep = [t1, t2, t3];
        let others: Vec<_> = s.b.current().ordered().filter(|id| !keep.contains(id)).collect();
        for id in others {
            let _ = s.b.close_tab(id);
        }
        let _ = s.b.select_tab(t1);
        switcher::show_for_scene(s, 2);
    }),
    // 07: Native Air & Private Night web page and link context menus above CEF.
    ("page-menu", |s| {
        let t = s.b.current().active.unwrap();
        s.pages.set_nav(t, state::Nav { back: true, forward: false });
        s.page_menu = Some(page_menu::PageMenu {
            ctx: lointain_engine::PageContextMenu {
                req: 1,
                tab: t.into(),
                pos: [520.0, 200.0],
                page_x: 260,
                page_y: 180,
                private: false,
                can_back: true,
                can_forward: false,
                is_loading: false,
                zoom_percent: 100,
                zoom_can_in: true,
                zoom_can_out: true,
                page_url: "https://fieldnotes.co/dolomites".into(),
                link_url: String::new(),
                source_url: String::new(),
                selection_text: String::new(),
                is_editable: false,
                has_image: false,
                media_type: 0,
                native_items: vec![],
            },
            tab: t,
            section: page_menu::Section::Root,
            keys: ListKeys::default(),
            blurred: None,
        });
    }),
    ("page-menu-link", |s| {
        let t = s.b.current().active.unwrap();
        s.page_menu = Some(page_menu::PageMenu {
            ctx: lointain_engine::PageContextMenu {
                req: 2,
                tab: t.into(),
                pos: [520.0, 210.0],
                page_x: 260,
                page_y: 190,
                private: false,
                can_back: true,
                can_forward: false,
                is_loading: false,
                zoom_percent: 100,
                zoom_can_in: true,
                zoom_can_out: true,
                page_url: "https://fieldnotes.co/dolomites".into(),
                link_url: "https://fieldnotes.co/seceda-ridge".into(),
                source_url: String::new(),
                selection_text: String::new(),
                is_editable: false,
                has_image: false,
                media_type: 0,
                native_items: vec![],
            },
            tab: t,
            section: page_menu::Section::Root,
            keys: ListKeys::on(0),
            blurred: None,
        });
    }),
    ("page-menu-zoom", |s| {
        let t = s.b.current().active.unwrap();
        s.pages.set_zoom(t, zoom::ZoomLevel { percent: 125, can_in: true, can_out: true });
        s.page_menu = Some(page_menu::PageMenu {
            ctx: lointain_engine::PageContextMenu {
                req: 3,
                tab: t.into(),
                pos: [520.0, 200.0],
                page_x: 260,
                page_y: 180,
                private: false,
                can_back: true,
                can_forward: true,
                is_loading: false,
                zoom_percent: 125,
                zoom_can_in: true,
                zoom_can_out: true,
                page_url: "https://fieldnotes.co/dolomites".into(),
                link_url: String::new(),
                source_url: String::new(),
                selection_text: String::new(),
                is_editable: false,
                has_image: false,
                media_type: 0,
                native_items: vec![],
            },
            tab: t,
            section: page_menu::Section::Zoom,
            keys: ListKeys::on(1),
            blurred: None,
        });
    }),
    ("page-menu-edit", |s| {
        let t = s.b.current().active.unwrap();
        s.page_menu = Some(page_menu::PageMenu {
            ctx: lointain_engine::PageContextMenu {
                req: 4,
                tab: t.into(),
                pos: [520.0, 180.0],
                page_x: 260,
                page_y: 160,
                private: false,
                can_back: true,
                can_forward: false,
                is_loading: false,
                zoom_percent: 100,
                zoom_can_in: true,
                zoom_can_out: true,
                page_url: "https://fieldnotes.co/dolomites".into(),
                link_url: String::new(),
                source_url: String::new(),
                selection_text: "Seceda ridge".into(),
                is_editable: true,
                has_image: false,
                media_type: 0,
                native_items: vec![
                    lointain_engine::ContextMenuItem { command_id: 110, label: "Undo".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                    lointain_engine::ContextMenuItem { command_id: 112, label: "Cut".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                    lointain_engine::ContextMenuItem { command_id: 113, label: "Copy".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                    lointain_engine::ContextMenuItem { command_id: 114, label: "Paste".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                    lointain_engine::ContextMenuItem { command_id: 117, label: "Select All".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                ],
            },
            tab: t,
            section: page_menu::Section::Root,
            keys: ListKeys::on(0),
            blurred: None,
        });
    }),
    ("page-menu-private", |s| {
        let (p, _) = s.b.open_private("Private");
        let t = s.b.new_tab(p, "https://fieldnotes.co/dolomites").unwrap();
        if let Some(tab) = s.b.tab_mut(t) {
            tab.title = "The Dolomites".into();
            tab.loading = false;
        }
        s.pages.set_nav(t, state::Nav { back: true, forward: false });
        s.page_menu = Some(page_menu::PageMenu {
            ctx: lointain_engine::PageContextMenu {
                req: 5,
                tab: t.into(),
                pos: [520.0, 200.0],
                page_x: 260,
                page_y: 180,
                private: true,
                can_back: true,
                can_forward: false,
                is_loading: false,
                zoom_percent: 100,
                zoom_can_in: true,
                zoom_can_out: true,
                page_url: "https://fieldnotes.co/dolomites".into(),
                link_url: "https://fieldnotes.co/seceda-ridge".into(),
                source_url: String::new(),
                selection_text: String::new(),
                is_editable: false,
                has_image: false,
                media_type: 0,
                native_items: vec![],
            },
            tab: t,
            section: page_menu::Section::Root,
            keys: ListKeys::on(0),
            blurred: None,
        });
    }),
    ("page-menu-split", |s| {
        let sp = s.b.active_space;
        let left = s.b.current().active.unwrap();
        let right = s.b.new_tab(sp, "https://www.trenitalia.com/bolzano").unwrap();
        if let Some(tab) = s.b.tab_mut(right) {
            tab.title = "Train to Bolzano".into();
            tab.loading = false;
        }
        let _ = s.b.split(left, right, lointain_core::Side::Right);
        let _ = s.b.select_tab(left);
        s.pages.set_nav(right, state::Nav { back: true, forward: true });
        s.page_menu = Some(page_menu::PageMenu {
            ctx: lointain_engine::PageContextMenu {
                req: 6,
                tab: right.into(),
                pos: [860.0, 210.0],
                page_x: 140,
                page_y: 170,
                private: false,
                can_back: true,
                can_forward: true,
                is_loading: false,
                zoom_percent: 110,
                zoom_can_in: true,
                zoom_can_out: true,
                page_url: "https://www.trenitalia.com/bolzano".into(),
                link_url: String::new(),
                source_url: String::new(),
                selection_text: String::new(),
                is_editable: false,
                has_image: false,
                media_type: 0,
                native_items: vec![],
            },
            tab: right,
            section: page_menu::Section::Root,
            keys: ListKeys::on(0),
            blurred: None,
        });
    }),
    ("settings-shortcuts-conflict", |s| {
        s.open_settings();
        s.settings.section = settings::Section::Shortcuts;
        s.settings.search = rune::TextEdit::new("sidebar");
        let _ = settings::apply_shortcut_from_bar(s, "find.open", Some(vec!["cmd+s".into()]), true);
        s.dismiss_toast();
        settings::reset_key(s, "sidebar.toggle");
    }),
    // A password manager picked: its store page opens as the setup ends.
    ("welcome-passwords", |s| {
        s.welcome.seed_demo(welcome::Step::MakeItYours);
        s.welcome.password_manager = Some(welcome::PasswordManager::Bitwarden);
    }),
    // Welcome Make it yours with a finished Search Browser migration (pins, bookmarks, tabs, archive, Spaces, history).
    ("welcome-look-search-done", |s| {
        s.welcome.seed_demo(welcome::Step::MakeItYours);
        s.welcome.selected_source = lointain_core::import::BrowserKind::Search;
        s.welcome.last_imported = Some(lointain_core::import::BrowserKind::Search);
        s.welcome.import_state.insert(
            lointain_core::import::BrowserKind::Search,
            welcome::ImportState::Done {
                summary: lointain_core::import::ImportSummary {
                    bookmarks_added: 67,
                    pinned_added: 4,
                    history_added: 300,
                    tabs_added: 4,
                    archived_added: 9,
                    spaces_added: 1,
                    folders_added: 6,
                    ..Default::default()
                },
                bookmarks_only: false,
                unread: Vec::new(),
            },
        );
    }),
    // `ask-bar` with a longer task: the field grows with it. New scenes go last, as the dark
    // check gives each a colour by its place.
    ("ask-bar-long", |s| {
        demo_ask_bar(s);
        demo_type(s, DEMO_LONG_TASK);
    }),
    // Settings → General → Move in from Safari, which macOS keeps to itself until the person allows it.
    ("settings-general-import-safari", |s| {
        s.open_settings_section(settings::Section::General);
        bookmark_import::seed_demo_preview(s);
        s.bookmark_import.only_bookmarks = false;
        for b in s.bookmark_import.browsers.iter_mut().filter(|b| b.kind == lointain_core::import::BrowserKind::Safari) {
            b.needs_permission = true;
        }
    }),
    // Settings → General → Move in: what will come from Arc, before it is asked for.
    ("settings-general-import-plan", |s| {
        s.open_settings_section(settings::Section::General);
        demo_move_in_plan(s);
    }),
    // Arc a second time: what is new, what is kept in another Space already, what was removed since.
    ("settings-general-import-again", |s| {
        s.open_settings_section(settings::Section::General);
        demo_move_in_again(s);
    }),
    // The same afterwards: the Spaces that came.
    ("settings-general-import-moved", |s| {
        s.open_settings_section(settings::Section::General);
        demo_moved_in(s);
    }),
    // Welcome Make it yours after moving in from Arc: the preview shows the person's own Space.
    ("welcome-look-arc-done", |s| {
        use lointain_core::import::BrowserKind;
        s.b = lointain_core::Browser::new_profile();
        demo_moved_in(s);
        s.bookmark_import.active = false;
        let moved = s.bookmark_import.moved.take().expect("the scene moves in");
        s.welcome.seed_demo(welcome::Step::MakeItYours);
        s.welcome.selected_source = BrowserKind::Arc;
        s.welcome.last_imported = Some(BrowserKind::Arc);
        s.welcome.import_state.insert(BrowserKind::Arc, welcome::ImportState::Done { summary: moved.summary, bookmarks_only: false, unread: vec![] });
    }),
    // Welcome Make it yours with Safari, which macOS keeps to itself until the person allows it.
    ("welcome-look-safari", |s| {
        s.welcome.seed_demo(welcome::Step::MakeItYours);
        s.welcome.selected_source = lointain_core::import::BrowserKind::Safari;
        for b in s.welcome.browsers.iter_mut().filter(|b| b.kind == lointain_core::import::BrowserKind::Safari) {
            b.needs_permission = true;
        }
    }),
    // Welcome Make it yours with Arc chosen: its line says what comes.
    ("welcome-look-arc", |s| {
        s.welcome.seed_demo(welcome::Step::MakeItYours);
        s.welcome.selected_source = lointain_core::import::BrowserKind::Arc;
    }),
    // Text at its largest: where it is chosen, and a page of Lointain's own.
    ("settings-text-largest", |s| {
        s.open_settings_section(settings::Section::Look);
        let _ = s.set_setting("text_size", lointain_core::config_edit::TomlValue::Str("largest".into()));
    }),
    ("history-text-largest", |s| {
        (SCENES.iter().find(|(n, _)| *n == "history").expect("a scene of History").1)(s);
        let _ = s.set_setting("text_size", lointain_core::config_edit::TomlValue::Str("largest".into()));
    }),
];

// ---- Fixtures: tab selection --------------------------------------------------------------------

fn setup_selection_drag_scene(s: &mut State, private: bool, with_folder: bool) -> Option<lointain_core::FolderId> {
    setup_selection_scene(s, private);
    if !with_folder {
        return None;
    }
    let sp = s.b.active_space;
    let prev_active = s.b.current().active;
    let note_tab = s.b.new_tab(sp, "https://notes.local/field-notes").unwrap();
    if let Some(t) = s.b.tab_mut(note_tab) {
        t.title = "Field notes".into();
        t.loading = false;
    }
    let fid = s.b.create_folder(sp, "Summer trip", lointain_core::Section::Regular, &[note_tab]).unwrap();
    let _ = s.b.set_folder_open(sp, fid, false);
    if let Some(a) = prev_active {
        let _ = s.b.select_tab(a);
    }
    Some(fid)
}

fn setup_selection_scene(s: &mut State, private: bool) {
    if private {
        let (pid, _) = s.b.open_private("Private");
        let tabs = [
            ("https://fieldnotes.travel/dolomites", "The Dolomites"),
            ("https://seceda.it/ridge-trail", "Seceda ridge trail"),
            ("https://maps.google.com/val-gardena", "Val Gardena map"),
            ("https://trenitalia.com/bolzano", "Train times"),
            ("https://rifugiofirenze.com/", "Rifugio Firenze"),
        ];
        let mut ids = Vec::new();
        for (u, title) in tabs {
            let id = s.b.new_tab(pid, u).unwrap();
            let t = s.b.tab_mut(id).unwrap();
            t.title = title.into();
            t.loading = false;
            ids.push(id);
        }
        s.b.select_tab(ids[0]).unwrap();
        s.tab_selection.tabs.extend([ids[1], ids[2], ids[4]]);
        s.tab_selection.anchor = Some(ids[1]);
        s.tab_selection.space = Some(pid);
        return;
    }
    let sp = s.b.active_space;
    let kept_id = s.b.new_tab(sp, "https://fieldnotes.travel/italy").unwrap();
    if let Some(t) = s.b.tab_mut(kept_id) {
        t.title = "Italy itinerary".into();
        t.loading = false;
    }
    let _ = s.b.keep_tab(kept_id);
    let extra = [
        ("https://fieldnotes.travel/dolomites", "The Dolomites"),
        ("https://seceda.it/ridge-trail", "Seceda ridge trail"),
        ("https://maps.google.com/val-gardena", "Val Gardena map"),
        ("https://trenitalia.com/bolzano", "Train times"),
        ("https://rifugiofirenze.com/", "Rifugio Firenze"),
    ];
    let mut ids = Vec::new();
    for (u, title) in extra {
        let id = s.b.new_tab(sp, u).unwrap();
        let t = s.b.tab_mut(id).unwrap();
        t.title = title.into();
        t.loading = false;
        ids.push(id);
    }
    let _ = s.b.new_space_background("Reading");
    s.b.select_tab(ids[0]).unwrap();
    s.tab_selection.tabs.extend([ids[1], ids[2], ids[4]]);
    s.tab_selection.anchor = Some(ids[1]);
    s.tab_selection.space = Some(sp);
}

// ---- Fixtures: nav history, sleeping tabs & spaces ----------------------------------------------

fn demo_nav_stack() -> Vec<lointain_engine::NavHistoryEntry> {
    vec![
        lointain_engine::NavHistoryEntry { id: 1, url: "https://notes.local/south-tyrol".into(), title: "South Tyrol itinerary".into() },
        lointain_engine::NavHistoryEntry { id: 2, url: "https://suedtirolmobil.info/bolzano-ortisei".into(), title: "Bolzano to Ortisei".into() },
        lointain_engine::NavHistoryEntry { id: 3, url: "https://en.wikipedia.org/wiki/Val_Gardena".into(), title: "Val Gardena".into() },
        lointain_engine::NavHistoryEntry { id: 4, url: "https://valgardena.it/summer-hiking-routes".into(), title: "Summer hiking routes".into() },
        lointain_engine::NavHistoryEntry { id: 5, url: "https://fieldnotes.travel/dolomites".into(), title: "The Dolomites".into() },
        lointain_engine::NavHistoryEntry { id: 6, url: "https://valgardena.it/seceda-ridge".into(), title: "Seceda ridge trail".into() },
        lointain_engine::NavHistoryEntry { id: 7, url: "https://seceda.it/timetable".into(), title: "Cable car timetable".into() },
    ]
}

/// One space ("Dolomites") as the sleeping-tabs prototype has it: a closed kept link, the tab in
/// view, an awake tab out of view, and two sleeping tabs (one seen two hours ago, one restored
/// asleep). Chromium counts as running, with pages for the two awake tabs only. Returns the tab
/// asleep since two hours ago and the awake tab out of view.
fn demo_sleeping(s: &mut State) -> (lointain_core::TabId, lointain_core::TabId) {
    let sp = s.b.active_space;
    let existing: Vec<lointain_core::TabId> = s.b.current().ordered().collect();
    for id in existing {
        let _ = s.b.close_tab(id);
    }
    let _ = s.b.rename_space(sp, "Dolomites");
    let _ = s.b.set_color(sp, lointain_core::SpaceColor::Palette(lointain_core::theme::DEFAULT_SPACE_HUE));
    let make = |s: &mut State, url: &str, title: &str| {
        let id = s.b.new_tab(sp, url).unwrap();
        if let Some(t) = s.b.tab_mut(id) {
            t.title = title.into();
            t.loading = false;
        }
        s.pages.set_secure(id, true);
        id
    };
    let kept = make(s, "https://www.schgaguler.com/en/", "Hotel Schgaguler");
    let _ = s.b.keep_tab(kept);
    let _ = s.b.close_page(kept);
    let active = make(s, "https://fieldwork.press/alta-via-1", "Alta Via 1 — Trail notes");
    let asleep = make(s, "https://rifugiolagazuoi.com/EN/booking", "Rifugio Lagazuoi — Booking");
    let awake = make(s, "https://www.trenitalia.com/en.html", "Trenitalia — Bolzano");
    let _restored = make(s, "https://meteo.example/cortina", "Weather — Cortina d’Ampezzo");
    let _ = s.b.select_tab(active);
    s.hovered = None;
    // Chromium runs: the tab in view and the awake one have their pages, the others none.
    s.engine_live = true;
    s.pages.attach_live(active, s.b.tab_jar(active));
    s.pages.attach_live(awake, s.b.tab_jar(awake));
    // Last in view two hours before the snapshot's clock; `restored` was never seen this session.
    s.sleep.seed_last_seen(asleep, -7200.0);
    (asleep, awake)
}

/// The bar open with `text` typed.
/// The bar opened with nothing typed, its selection where it starts.
fn demo_empty_bar(s: &mut State) {
    s.bar.open = true;
    s.bar_inline = true;
    s.bar.sel = s.first_sel();
}

fn demo_type(s: &mut State, text: &str) {
    s.bar.open = true;
    s.bar_inline = true;
    s.bar.query = rune::TextEdit::new(text);
    s.bar.last_len = s.bar.query.text.len();
    s.bar.sel = 0;
}

/// The bar open in `scope`, reached by typing `from`.
fn demo_scope(s: &mut State, from: &str, scope: lointain_core::scope::CommandScope) {
    demo_type(s, "");
    s.bar.saved_query = from.into();
    s.bar.scope = Some(lointain_core::scope::BarScope::Command(scope));
}

/// The Shelf view of the History tab, on [`demo_shelf`].
fn demo_history_shelf(s: &mut State) {
    demo_shelf(s);
    s.open_history();
    s.show_history_shelf(true);
}

/// A shelf with some of everything: three Spaces, a kept folder, a regular one let go weeks ago, an
/// agent's, and two closed tabs, the last still holding its text.
fn demo_shelf(s: &mut State) {
    const NOW: u64 = 1_797_130_000;
    let _ = demo_let_go_spaces(s, true);
    s.history_ui.fixed_clock = Some((NOW, 0));
    let sp = s.b.active_space;
    let mut folder = |name: &str, section, tabs: &[(&str, &str)], ago: u64| {
        let ids: Vec<_> = tabs
            .iter()
            .map(|(url, title)| {
                let id = s.b.new_tab(sp, url).unwrap();
                s.b.tab_mut(id).unwrap().title = (*title).into();
                id
            })
            .collect();
        let f = s.b.create_folder(sp, name, section, &ids).unwrap();
        let _ = s.b.archive_folder(sp, f, NOW - ago);
    };
    let regular = lointain_core::Section::Regular;
    folder("Winter ideas", regular, &[("https://www.dolomiti-ski.it/", "Dolomiti Ski"), ("https://www.skipass-dolomiti.com/", "Ski pass prices")], 27 * 86_400);
    folder("Recipes", lointain_core::Section::Kept, &[("https://www.seriouseats.com/risotto", "Risotto, step by step"), ("https://www.kingarthurbaking.com/focaccia", "Focaccia"), ("https://smittenkitchen.com/lemon-cake", "Lemon cake")], 3 * 3_600);
    folder("Flights", regular, &[("https://www.skyscanner.net/zrh-kix", "Zurich to Osaka")], 40 * 60);
    for (url, title, why) in [("https://www.meteoswiss.admin.ch/", "MeteoSwiss", ""), ("https://forum.example.org/t/huts", "Reply: huts open in May", "typing")] {
        let t = s.b.new_tab(sp, url).unwrap();
        s.b.tab_mut(t).unwrap().title = title.into();
        s.pages.attach_live(t, s.b.tab_jar(t));
        s.close(t); // sweep: allow, headless scene starting state, not app behaviour
        s.closed.last_mut().expect("just closed").closed_at = NOW - 60;
        let (tab, req) = (s.closed.last().and_then(|c| c.page).expect("a page kept for its text"), 1);
        s.on_engine(lointain_engine::Event::BusyReason { tab: tab.into(), req, why: why.into() }, &mut Tx::default());
        s.on_engine(lointain_engine::Event::Busy { tab: tab.into(), req, busy: !why.is_empty() }, &mut Tx::default());
    }
    s.toast = Default::default();
}

/// Seeds the approved `archived-spaces.html` scenario (Personal, Work, Dolomites with kept folder
/// & tabs, Research, plus Kyoto and Studio move let go). When `let_go_dolomites` is true,
/// Dolomites is let go too and independent history remains available.
fn demo_let_go_spaces(s: &mut State, let_go_dolomites: bool) -> lointain_core::SpaceId {
    s.history_ui.fixed_clock = Some((1_797_130_000, 0));
    let first = s.b.spaces[0].id;
    let _ = s.b.rename_space(first, "Personal");
    while s.b.spaces.len() > 1 {
        let id = s.b.spaces.last().unwrap().id;
        let _ = s.b.close_space(id);
    }

    let work = s.b.new_space("Work");
    let _ = s.b.set_color(work, lointain_core::SpaceColor::Own("#E7A3B1".into()));
    let w1 = s.b.new_tab(work, "https://github.com/lointain/issues").unwrap();
    if let Some(t) = s.b.tab_mut(w1) {
        t.title = "Lointain · Issues".into();
        t.loading = false;
    }
    let _ = s.b.add_kept_link(work, "https://www.figma.com/design/air-components", "Air · Component library", None, None);

    let dolomites = s.b.new_space("Dolomites");
    let _ = s.b.set_color(dolomites, lointain_core::SpaceColor::Own("#B8B3A8".into()));
    let d_kept1 = s.b.add_kept_link(dolomites, "https://fieldwork.press/the-dolomites", "The Dolomites — Fieldwork", None, None).unwrap();
    let d_stay1 = s.b.add_kept_link(dolomites, "https://forestis.it/rooms", "Forestis — Rooms and suites", None, None).unwrap();
    let d_stay2 = s.b.add_kept_link(dolomites, "https://schgaguler.com/hotel", "Hotel Schgaguler", None, None).unwrap();
    let _ = s.b.create_folder(dolomites, "Places to stay", lointain_core::Section::Kept, &[d_stay1, d_stay2]);
    let _ = d_kept1;
    for (u, title) in [
        ("https://fieldwork.press/alps-guide", "A guide to the Alps"),
        ("https://notion.so/trip-notes-december", "Trip notes · December"),
        ("https://sbb.ch/zurich-bolzano", "Zürich HB to Bolzano"),
    ] {
        let tid = s.b.new_tab(dolomites, u).unwrap();
        if let Some(t) = s.b.tab_mut(tid) {
            t.title = title.into();
            t.loading = false;
        }
    }

    let research = s.b.new_space("Research");
    let _ = s.b.set_color(research, lointain_core::SpaceColor::Own("#8FB3E6".into()));
    let r1 = s.b.new_tab(research, "https://are.na/designing-for-focus").unwrap();
    if let Some(t) = s.b.tab_mut(r1) {
        t.title = "Designing for focus".into();
        t.loading = false;
    }

    // Let go first: Studio move (older) and Kyoto (newer).
    let studio = s.b.new_space("Studio move");
    let _ = s.b.set_color(studio, lointain_core::SpaceColor::Own("#89BBA7".into()));
    let st1 = s.b.new_tab(studio, "https://github.com/lointain/studio").unwrap();
    if let Some(t) = s.b.tab_mut(st1) {
        t.title = "Studio floorplan".into();
        t.loading = false;
    }
    let _ = s.b.add_kept_link(studio, "https://developer.apple.com/hig", "Human Interface Guidelines", None, None);
    let _ = s.b.archive_space(studio, 1_797_100_000);

    let kyoto = s.b.new_space("Kyoto");
    let _ = s.b.set_color(kyoto, lointain_core::SpaceColor::Own("#DF9E88".into()));
    let k1 = s.b.new_tab(kyoto, "https://schgaguler.com/kyoto-ryokan").unwrap();
    if let Some(t) = s.b.tab_mut(k1) {
        t.title = "Kyoto Ryokan notes".into();
        t.loading = false;
    }
    let _ = s.b.add_kept_link(kyoto, "https://fonts.google.com/specimen/Inter", "Inter — Google Fonts", None, None);
    let _ = s.b.add_kept_link(kyoto, "https://github.com/lointain/kyoto", "Kyoto itinerary", None, None);
    let _ = s.b.archive_space(kyoto, 1_797_110_000);

    // Independent browsing history stays available even after Spaces are let go.
    s.history.clear();
    lointain_core::session::visit(&mut s.history, "https://fieldwork.press/the-dolomites", "The Dolomites — Fieldwork", 1_797_120_000, 1000);
    lointain_core::session::visit(&mut s.history, "https://komoot.com/lago-di-braies-loop", "Lago di Braies loop", 1_797_119_000, 1000);

    let _ = s.b.switch_space(dolomites);
    if let_go_dolomites {
        let _ = s.b.archive_space(dolomites, 1_797_125_000);
        let _ = s.b.switch_space(first);
    }
    s.hovered = None;
    spaces_footer::reveal_active(s);
    dolomites
}

fn demo_spaces_overflow(s: &mut State, count: usize) {
    let _ = demo_markers(s);
    let extra = [
        ("Work", "#E7A3B1"),
        ("Dolomites", "#B8B3A8"),
        ("Research", "#8FB3E6"),
        ("Reading", "#8CCB9B"),
        ("Studio", "#B9A3E3"),
        ("Kyoto", "#E2C27F"),
        ("Garden", "#649A87"),
        ("Music", "#E28D6D"),
        ("Writing", "#88ABC9"),
    ];
    let first = s.b.spaces[0].id;
    let _ = s.b.rename_space(first, "Personal");
    // Remove extra demo spaces beyond index 0 first so the list is exact and deterministic.
    while s.b.spaces.len() > 1 {
        let id = s.b.spaces.last().unwrap().id;
        let _ = s.b.close_space(id);
    }
    for (name, hex) in extra.iter().take(count.saturating_sub(1)) {
        let id = s.b.new_space(name);
        let _ = s.b.set_color(id, lointain_core::SpaceColor::Own((*hex).into()));
    }
    let active_idx = if count >= 3 { 2 } else { 0 };
    let target = s.b.spaces[active_idx].id;
    let _ = s.b.switch_space(target);
    let tab = s.b.new_tab(target, "https://fieldwork.press/dolomites").unwrap();
    if let Some(t) = s.b.tab_mut(tab) {
        t.title = "The Dolomites — Fieldwork".into();
        t.loading = false;
    }
    s.pages.set_secure(tab, true);
    let _ = s.b.select_tab(tab);
    s.hovered = None;
    spaces_footer::reveal_active(s);
}

// ---- Fixtures: thumbnails, space bar, history & markers -----------------------------------------

/// Tooling/scene-only thumbnail decoded from bundled `assets/start/alps.jpg` for headless snapshots.
fn demo_scene_thumb_alps() -> (rune::Pixels, usize) {
    let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    let img = cache.load_scaled(start::ALPS_JPG, hover_preview::PREVIEW_W, 2.0);
    let _ = img.wait();
    if let Some((w, h, rgba)) = img.to_rgba() {
        let bytes = rgba.len();
        return (rune::Pixels::from_rgba(w, h, rgba), bytes);
    }
    demo_scene_thumb_note()
}

/// Tooling/scene-only clean editorial card bitmap for headless split-pair snapshots.
fn demo_scene_thumb_note() -> (rune::Pixels, usize) {
    let (w, h) = (300u32, 180u32);
    let mut rgba = vec![255u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let (r, g, b) = if y < 34 {
                (245, 246, 248)
            } else if y == 34 {
                (226, 228, 232)
            } else if (52..62).contains(&y) && (22..164).contains(&x) {
                (38, 42, 50)
            } else if ((78..84).contains(&y) && (22..252).contains(&x))
                || ((98..104).contains(&y) && (22..224).contains(&x))
                || ((118..124).contains(&y) && (22..240).contains(&x))
                || ((138..144).contains(&y) && (22..192).contains(&x))
            {
                (172, 176, 184)
            } else {
                (255, 255, 255)
            };
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = 255;
        }
    }
    let bytes = rgba.len();
    (rune::Pixels::from_rgba(w, h, rgba), bytes)
}

fn demo_space_bar(s: &mut State) -> lointain_core::SpaceId {
    let work = s.b.spaces[1].id;
    let _ = s.b.add_kept_link(work, "https://www.figma.com/design/air-components", "Air · Component library", None, None);
    let _ = s.b.add_kept_link(work, "https://developer.apple.com/design/human-interface-guidelines/", "Human Interface Guidelines", None, None);
    let personal = s.b.active_space;
    let _ = s.b.add_kept_link(personal, "https://fieldwork.press/dolomites", "The Dolomites — Fieldwork", None, None);
    work
}

/// The key of the newest row of [`demo_history`].
fn demo_history_row(s: &State) -> String {
    s.history_ui.listing.shown.as_ref().and_then(|l| Some(l.row_key(l.rows.first()?))).expect("the demo's history is read")
}

fn demo_history(s: &mut State) {
    demo_markers(s);
    history::seed_demo_scene(s);
    history::seed_busy_scene(s);
    s.hovered = None;
    s.open_history();
    history::read_now(s);
}

fn demo_markers(s: &mut State) -> (lointain_core::TabId, lointain_core::FolderId, lointain_core::TabId) {
    let sp = s.b.active_space;
    // Clear default demo tabs in Personal and build a clean Dolomites Markers space.
    let existing: Vec<lointain_core::TabId> = s.b.current().ordered().collect();
    for id in existing {
        let _ = s.b.close_tab(id);
    }
    let _ = s.b.rename_space(sp, "Dolomites");
    let _ = s.b.set_color(sp, lointain_core::SpaceColor::Palette(lointain_core::theme::DEFAULT_SPACE_HUE));

    let make = |s: &mut State, url: &str, title: &str| {
        let id = s.b.new_tab(sp, url).unwrap();
        if let Some(t) = s.b.tab_mut(id) {
            t.title = title.into();
            t.loading = false;
        }
        s.pages.set_secure(id, true);
        id
    };

    // Pinned tiles: 2 open + 1 resting (muted closed).
    let p1 = make(s, "https://meteo.provincia.bz.it/default_e.asp", "South Tyrol Weather");
    let p2 = make(s, "https://www.openstreetmap.org/#map=12/46.54/12.13", "Cortina Topo");
    let p3 = make(s, "https://www.suedtirolmobil.info/en/", "Südtirolmobil");
    let _ = s.b.pin(p1);
    let _ = s.b.pin(p2);
    let _ = s.b.pin(p3);
    let _ = s.b.close_page(p3);

    // Loose kept link navigated away (active tab, shows return arrow + minus).
    let away = make(s, "https://fieldwork.press/dolomites", "Fieldwork — Dolomites");
    let _ = s.b.keep_tab(away);
    if let Some(t) = s.b.tab_mut(away) {
        t.url = "https://fieldwork.press/dolomites/ridgeline".into();
        t.title = "Walking the ridgeline".into();
    }

    // Open kept folder ("Huts") with 1 open + 1 muted closed member.
    let h1 = make(s, "https://rifugiolagazuoi.com/EN/", "Rifugio Lagazuoi");
    let h2 = make(s, "https://rifugionuvolau.it/", "Rifugio Nuvolau");
    let kf_open = s.b.create_folder(sp, "Huts", lointain_core::Section::Kept, &[h1, h2]).unwrap();
    let _ = s.b.close_page(h2);

    // Collapsed kept folder ("Passes") with 2 members (shows their icons).
    let m1 = make(s, "https://passogiau.it/", "Passo Giau");
    let m2 = make(s, "https://passofalzarego.it/", "Passo Falzarego");
    let kf_closed = s.b.create_folder(sp, "Passes", lointain_core::Section::Kept, &[m1, m2]).unwrap();
    let _ = s.b.close_page(m1);
    let _ = s.b.close_page(m2);
    let _ = s.b.set_folder_open(sp, kf_closed, false);

    // Open regular folder ("Transit") with 1 regular tab.
    let r_fold = make(s, "https://www.trenitalia.com/en.html", "Trenitalia — Bolzano");
    let _ = s.b.create_folder(sp, "Transit", lointain_core::Section::Regular, &[r_fold]).unwrap();

    // Loose regular tabs (hover one so hover outline bookmark + × can be verified).
    let r1 = make(s, "https://www.cai.it/sentieri/", "Alta Via 1 Trail Notes");
    let r2 = make(s, "https://www.dolomiti.org/en/cortina/", "Cortina d'Ampezzo");
    let _ = s.b.select_tab(away);
    s.hovered = Some(r1);
    s.pages.set_nav(away, state::Nav { back: true, forward: false });
    let _ = r2;
    (away, kf_open, r1)
}

/// Makes folder `agent`'s run a live one, started `ago_ms` before the scene's first frame, its
/// tabs its own.
fn demo_run(s: &mut State, agent: lointain_core::FolderId, ago_ms: i64) {
    s.runs.start(agent, &[7; 32]);
    let tabs: Vec<_> = s.b.current().folder(agent).map(|f| f.tabs.clone()).unwrap_or_default();
    for t in tabs {
        s.runs.opened(agent, t);
    }
    if let Some(log) = s.runs.log_mut(agent) {
        log.started_ms = -ago_ms;
    }
}

/// The run of `demo_folders` with a question open, asked long enough ago to be answered.
const DEMO_TASK: &str = "Find the last Sunday ferry to Morrowmere and tell me when it leaves";

/// A task of several lines.
const DEMO_LONG_TASK: &str = "Find the last Sunday ferry to Morrowmere, check that the museum is still open when it lands, and look for a quiet place to stay near the harbour for two nights, under 120 a night, with breakfast";

fn demo_ask_bar(s: &mut State) {
    s.bar.open = true;
    s.bar_inline = true;
    s.bar.query = rune::TextEdit::new(DEMO_TASK);
    s.bar.last_len = DEMO_TASK.len();
}

/// The task handed over in the Space on screen: nothing is started for it in a scene.
fn demo_task(s: &mut State) -> lointain_core::FolderId {
    // The pill is a window of its own live, and inside the main one in a scene.
    s.bar_inline = true;
    crate::agent_task::ask(s, DEMO_TASK, 0.0).expect("a task in the demo")
}

/// The same with two pages its agent opened.
fn demo_task_at_work(s: &mut State) -> lointain_core::FolderId {
    let fid = demo_task(s);
    crate::agent_task::tell(s, fid, crate::agent_proc::Msg::Locked);
    // A minute in, as the person would first look up at it.
    if let Some(log) = s.runs.log_mut(fid) {
        log.started_ms = -64_000;
    }
    let sp = s.b.active_space;
    for (url, title) in [("https://www.morrowmere.example/museum", "Morrowmere museum"), ("https://ferries.example/sunday", "Sunday ferries")] {
        let id = s.b.new_tab_in_folder(sp, fid, url).expect("the folder");
        s.runs.opened(fid, id);
        if let Some(t) = s.b.tab_mut(id) {
            t.title = title.into();
            t.loading = false;
        }
        crate::agent_rows::note(s, fid, id, lointain_core::agent_row::Verb::Read, -20.0);
    }
    fid
}

/// An agent two minutes into a task over several tabs, one of them the person's.
fn demo_agent(s: &mut State) -> lointain_core::FolderId {
    use lointain_core::agent_row::Verb;
    s.bar_inline = true;
    let sp = s.b.active_space;
    let fid = crate::agent_task::ask(s, "Find a hall for 40 people in March", 0.0).expect("a task in the demo");
    crate::agent_task::tell(s, fid, crate::agent_proc::Msg::Locked);
    if let Some(log) = s.runs.log_mut(fid) {
        log.started_ms = -124_000;
    }
    let mine = s.b.new_tab(sp, "https://notes.example/team-day").expect("a tab");
    if let Some(t) = s.b.tab_mut(mine) {
        t.title = "Team day, plan".into();
        t.loading = false;
    }
    crate::agent_rows::note(s, fid, mine, Verb::Read, 0.0);
    crate::agent_rows::say(s, fid, "budget is £300");
    for (url, title, said) in [
        ("https://northgate.example/hire", "Northgate Rooms", Some("free 14 March, £320")),
        ("https://millstreethall.example/prices", "Mill Street Hall", Some("free 14 March, £280")),
        ("https://oldlibrary.example/book", "The Old Library", Some("too small: 25 people")),
        ("https://quayside.example/studio", "Quayside Studio", None),
    ] {
        let id = s.b.new_tab_in_folder(sp, fid, url).expect("the folder");
        s.runs.opened(fid, id);
        if let Some(t) = s.b.tab_mut(id) {
            t.title = title.into();
            t.loading = false;
        }
        crate::agent_rows::note(s, fid, id, Verb::Read, 0.0);
        if let Some(words) = said {
            crate::agent_rows::say(s, fid, words);
        }
    }
    if let Some(log) = s.runs.log_mut(fid) {
        log.said = Some("comparing four halls".into());
    }
    fid
}

/// The agent of `fid` goes back to its page titled `title`.
fn demo_on(s: &mut State, fid: lointain_core::FolderId, title: &str) {
    let tab = s.b.current().folder(fid).and_then(|f| f.tabs.iter().copied().find(|&t| s.b.tab(t).is_some_and(|t| t.title == title))).expect("one of its tabs");
    crate::agent_rows::note(s, fid, tab, lointain_core::agent_row::Verb::Click, 0.0);
}

fn demo_agent_asks(s: &mut State) {
    let fid = demo_agent(s);
    demo_on(s, fid, "Mill Street Hall");
    let (reply, _) = std::sync::mpsc::channel();
    crate::agent_rows::ask(s, fid, "Book Mill Street Hall for £280?", Some("Yes, book it"), Some("Not now"), 3600, 0.0, reply, Default::default());
    crate::agent_rows::explain(s, fid, "Saturday 14 March, 10:00 to 17:00. It can be cancelled until 1 March.");
}

fn demo_agent_answers(s: &mut State) -> lointain_core::FolderId {
    let fid = demo_agent(s);
    crate::agent_task::tell(s, fid, crate::agent_proc::Msg::Over(Ok("Mill Street Hall is free on Saturday 14 March for £280. It seats 50 and is inside your £300 budget. Northgate Rooms is free too, for £320.".into())));
    crate::agent_rows::settle_buttons(s);
    fid
}

/// The pill where the person dragged it.
fn demo_moved(s: &mut State) {
    use lointain_core::agent_place::{Across, Down, Place};
    s.pills.place = Some(Place { across: Across::Right, x: 28.0, down: Down::Top, y: 84.0 });
}

/// The agent's card, open with the keys as ⌥↵ opens it.
fn demo_card(s: &mut State) {
    s.bar_inline = true;
    crate::agent_pill::scene_met(s);
    crate::agent_pill::scene_card(s);
}

fn demo_agent_setup(s: &mut State, found: Found, waiting: bool) {
    s.welcome.seed_demo(welcome::Step::MakeItYours);
    s.welcome.agent = Setup::seeded(Some(found), waiting);
}

/// Codex is the agent tasks go to.
fn demo_codex(s: &mut State, found: Found, waiting: bool) {
    let _ = s.set_setting("agents.program", lointain_core::config_edit::TomlValue::Str(Provider::Codex.key().into()));
    s.welcome.agent_is = Provider::Codex;
    s.welcome.agent = Setup::seeded(Some(found), waiting);
}

fn demo_chatgpt(s: &mut State, found: Found, chatgpt: crate::chatgpt::ChatGpt) {
    s.open_settings_section(settings::Section::Agent);
    demo_codex(s, found, false);
    s.chatgpt = chatgpt;
}

fn demo_welcome_task(s: &mut State) {
    let fid = demo_welcome_run(s);
    for (id, said) in s.b.current().folder(fid).map(|f| f.tabs.clone()).unwrap_or_default().into_iter().zip(["bus 180 until 23:10", "last train at 22:32"]) {
        crate::agent_rows::note(s, fid, id, lointain_core::agent_row::Verb::Read, 0.0);
        crate::agent_rows::say(s, fid, said);
    }
    crate::agent_task::tell(s, fid, crate::agent_proc::Msg::Over(Ok("The last train back leaves Bolzano at 22:32 on Sunday. The one before it is at 21:32. From the station, bus 180 reaches the trailhead car park until 23:10.".into())));
    demo_task_over(s);
    demo_card(s);
}

/// The other previews' Space with a task at work beside its article.
fn demo_welcome_run(s: &mut State) -> lointain_core::FolderId {
    let sp = s.b.active_space;
    let existing: Vec<lointain_core::TabId> = s.b.current().ordered().collect();
    for id in existing {
        let _ = s.b.close_tab(id);
    }
    let make = |s: &mut State, url: &str, title: &str| {
        let id = s.b.new_tab(sp, url).expect("a tab");
        if let Some(t) = s.b.tab_mut(id) {
            t.title = title.into();
            t.loading = false;
        }
        s.pages.set_secure(id, true);
        id
    };
    let article = make(s, "https://fieldwork.press/dolomites", "The Dolomites");
    make(s, "https://fieldwork.press/notes", "Trail notes");
    let _ = s.b.select_tab(article);
    let fid = crate::agent_task::ask(s, "When does the last train back from Bolzano leave on Sunday?", 0.0).expect("a task");
    for (url, title) in [("https://www.suedtirolmobil.info/en/", "Südtirolmobil timetables"), ("https://www.trenitalia.com/en.html", "Sunday trains from Bolzano")] {
        let id = s.b.new_tab_in_folder(sp, fid, url).expect("the folder");
        s.runs.opened(fid, id);
        if let Some(t) = s.b.tab_mut(id) {
            t.title = title.into();
            t.loading = false;
        }
    }
    crate::agent_task::tell(s, fid, crate::agent_proc::Msg::Locked);
    fid
}

/// Drawn a moment after the run ended: its new buttons take a press.
fn demo_task_over(s: &mut State) {
    crate::agent_rows::settle_buttons(s);
    s.toast = Default::default();
}

fn demo_long_answer(s: &mut State) -> lointain_core::FolderId {
    let fid = demo_task_at_work(s);
    let answer = "The last Sunday ferry to Morrowmere leaves at 17:45 from Pier 2.\n\nThe day’s sailings:\n- 09:10\n- 13:30\n- 17:45, the last\n\nThe museum closes at 17:00, so a visit and that ferry both fit. Tickets are sold on board; the ferry page says bikes travel free.";
    crate::agent_task::tell(s, fid, crate::agent_proc::Msg::Over(Ok(answer.into())));
    demo_task_over(s);
    fid
}

fn demo_failed(s: &mut State, outcome: Outcome, detail: Option<&str>) {
    let fid = demo_task(s);
    crate::agent_task::tell(s, fid, crate::agent_proc::Msg::Over(Err((outcome, detail.map(Into::into)))));
    demo_task_over(s);
}

fn demo_question(s: &mut State, agent: lointain_core::FolderId) {
    // The command that would be waiting: nobody reads its answer in a scene.
    let (reply, _) = std::sync::mpsc::channel();
    crate::agent_rows::ask(s, agent, "Fill in the dates on rifugionuvolau.it?", Some("Yes, fill them in"), Some("Not now"), 3600, 0.0, reply, Default::default());
}

/// Two kept folders and two regular ones, one of each open, whose pages have icons of their own.
fn demo_folder_peek(s: &mut State) {
    use lointain_core::Section::{Kept, Regular};
    demo_markers(s);
    let sp = s.b.active_space;
    for f in s.b.current().folders.iter().map(|f| f.id).collect::<Vec<_>>() {
        let _ = s.b.remove_folder_and_tabs(sp, f);
    }
    let mut on = None;
    for (name, section, hue, open, pages) in [
        ("Reading", Kept, Some(3), false, &[("en.wikipedia.org", "Alpine club"), ("github.com", "Trail notes"), ("duckduckgo.com", "Hut history"), ("openrouter.ai", "Models"), ("brave.com", "Brave")][..]),
        ("Maps", Kept, Some(2), true, &[("en.wikipedia.org", "Dolomites"), ("github.com", "Alta Via 1 maps")]),
        ("Trains", Regular, Some(4), true, &[("www.google.com", "Bolzano to Cortina"), ("duckduckgo.com", "Bus timetables"), ("www.perplexity.ai", "Night trains")]),
        ("Invoices and receipts from the huts", Regular, None, false, &[("github.com", "Billing"), ("kagi.com", "Receipts")]),
    ] {
        let ids: Vec<_> = pages
            .iter()
            .map(|(host, title)| {
                let id = s.b.new_tab(sp, &format!("https://{host}/")).unwrap();
                if let Some(t) = s.b.tab_mut(id) {
                    t.title = (*title).into();
                    t.loading = false;
                }
                s.pages.set_secure(id, true);
                id
            })
            .collect();
        let f = s.b.create_folder(sp, name, section, &ids).unwrap();
        let _ = s.b.set_folder_color(sp, f, hue.map(lointain_core::SpaceColor::Palette));
        let _ = s.b.set_folder_open(sp, f, open);
        if name == "Trains" {
            on = Some(ids[1]);
        }
    }
    if let Some(id) = on {
        let _ = s.b.select_tab(id);
    }
    s.hovered = None;
}

/// The Markers space plus an agent's Regular folder ("Hut availability", by claude) holding three
/// live tabs, its run on or handed back (`done`), and "Transit" in a lilac of its own with a
/// second tab, the active tab inside it. Returns the agent's folder and Transit.
fn demo_folders(s: &mut State, done: bool) -> (lointain_core::FolderId, lointain_core::FolderId) {
    demo_markers(s);
    let sp = s.b.active_space;
    let agent = s.b.create_agent_folder(sp, "Hut availability", "claude").unwrap();
    for (url, title) in [
        ("https://www.rifugi.it/availability?hut=lagazuoi", "Lagazuoi · 14–16 July"),
        ("https://www.rifugi.it/availability?hut=nuvolau", "Nuvolau · 15 July"),
        ("https://www.rifugi.it/availability?hut=averau", "Averau · full"),
    ] {
        let id = s.b.new_tab_in_folder(sp, agent, url).unwrap();
        if let Some(t) = s.b.tab_mut(id) {
            t.title = title.into();
            t.loading = false;
        }
        s.pages.set_secure(id, true);
    }
    if done {
        let _ = s.b.hand_back_folder(sp, agent);
        let _ = s.b.set_folder_result(sp, agent, "2 of 3 huts have beds on 15 July. Averau is full.");
        crate::agent_pill::ended(s, agent);
    } else {
        demo_run(s, agent, 134_000);
    }
    let transit = s.b.current().folders.iter().find(|f| f.name == "Transit").map(|f| f.id).unwrap();
    let _ = s.b.set_folder_color(sp, transit, Some(lointain_core::SpaceColor::Palette(4)));
    let extra = s.b.new_tab_in_folder(sp, transit, "https://www.sad.it/en/timetables").unwrap();
    if let Some(t) = s.b.tab_mut(extra) {
        t.title = "SAD bus timetables".into();
        t.loading = false;
    }
    let first = s.b.current().folder(transit).unwrap().tabs[0];
    let _ = s.b.select_tab(first);
    s.hovered = None;
    (agent, transit)
}

fn demo_markers_private(s: &mut State) {
    let (sp, _) = s.b.open_private("Private");
    let make = |s: &mut State, url: &str, title: &str| {
        let id = s.b.new_tab(sp, url).unwrap();
        if let Some(t) = s.b.tab_mut(id) {
            t.title = title.into();
            t.loading = false;
        }
        s.pages.set_secure(id, true);
        id
    };
    let p1 = make(s, "https://proton.me/mail", "Proton Mail");
    let p2 = make(s, "https://vault.bitwarden.com/", "Bitwarden Vault");
    let _ = s.b.pin(p1);
    let _ = s.b.pin(p2);
    let _ = s.b.close_page(p2);

    let k1 = make(s, "https://bankofexample.com/statements", "Account Statements");
    let _ = s.b.keep_tab(k1);
    if let Some(t) = s.b.tab_mut(k1) {
        t.url = "https://bankofexample.com/statements/2026".into();
        t.title = "2026 Tax Summary".into();
    }

    let f1 = make(s, "https://docs.example.org/contracts", "Lease Agreement");
    let f2 = make(s, "https://docs.example.org/insurance", "Travel Insurance");
    let _ = s.b.create_folder(sp, "Documents", lointain_core::Section::Kept, &[f1, f2]).unwrap();
    let _ = s.b.close_page(f2);

    let c1 = make(s, "https://flight.example/booking", "Flight Confirmation");
    let c2 = make(s, "https://hotel.example/receipt", "Hotel Receipt");
    let kf_c = s.b.create_folder(sp, "Receipts", lointain_core::Section::Kept, &[c1, c2]).unwrap();
    let _ = s.b.close_page(c1);
    let _ = s.b.close_page(c2);
    let _ = s.b.set_folder_open(sp, kf_c, false);

    let r1 = make(s, "https://search.example/?q=private+check", "Search — Private check");
    let _ = s.b.select_tab(k1);
    s.hovered = Some(r1);
    s.pages.set_nav(k1, state::Nav { back: true, forward: false });
}

// ---- Fixtures: site tabs, tab search & private --------------------------------------------------

fn demo_site_tab(s: &mut State, url: &str, title: &str, secure: bool) {
    let sp = s.b.active_space;
    let active = s.b.current().active;
    if let Some(id) = active {
        if let Some(t) = s.b.tab_mut(id) {
            t.url = url.into();
            t.title = title.into();
            t.loading = false;
        }
        s.pages.set_secure(id, secure);
    }
    // Add extra sidebar tabs below the floating 232pt panel so Air/right screenshots clearly show
    // the card anchored inside the live sidebar list rather than over empty space.
    for (u, t) in [
        ("https://www.openstreetmap.org/", "OpenStreetMap"),
        ("https://developer.mozilla.org/en-US/docs/Web/API/Permissions_API", "Permissions API — MDN"),
        ("https://linear.app/changelog", "Linear Changelog"),
    ] {
        if let Ok(extra) = s.b.new_tab(sp, u) {
            if let Some(tab) = s.b.tab_mut(extra) {
                tab.title = t.into();
                tab.loading = false;
            }
            s.pages.set_secure(extra, true);
        }
    }
    if let Some(id) = active {
        let _ = s.b.select_tab(id);
    }
}

/// Demo setup for 04: general tab and kept-link search across Spaces and folders.
fn demo_tab_search(s: &mut State, sel: usize) {
    let personal = s.b.spaces[0].id;
    let work = s.b.spaces.get(1).map(|sp| sp.id).unwrap_or_else(|| s.b.new_space("Work"));
    let reading = s.b.spaces.get(2).map(|sp| sp.id).unwrap_or_else(|| s.b.new_space("Reading"));

    let dolomites = s.b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
    if let Some(t) = s.b.tab_mut(dolomites) {
        t.title = "The Dolomites".into();
        t.loading = false;
    }

    let hotels = s.b.new_tab(personal, "https://booking.com/dolomites-hotels").unwrap();
    if let Some(t) = s.b.tab_mut(hotels) {
        t.title = "Dolomites hotels".into();
        t.loading = false;
    }
    let _ = s.b.keep_tab(hotels);
    let _ = s.b.close_page(hotels);

    let trail = s.b.new_tab(reading, "https://alpenverein.it/trail-conditions").unwrap();
    if let Some(t) = s.b.tab_mut(trail) {
        t.title = "Trail conditions".into();
        t.loading = false;
    }

    let _ = s.b.switch_space(work);
    let itin = s.b.new_tab(work, "https://notion.so/dolomites-itinerary").unwrap();
    if let Some(t) = s.b.tab_mut(itin) {
        t.title = "Dolomites itinerary".into();
        t.loading = false;
    }
    let _ = s.b.create_folder(work, "Italy trip", lointain_core::model::Section::Kept, &[itin]);

    let _ = s.b.switch_space(personal);
    let _ = s.b.select_tab(dolomites);
    let _ = s.set_setting("search.name", lointain_core::config_edit::TomlValue::Str("Google".into()));
    let _ = s.set_setting("search.url", lointain_core::config_edit::TomlValue::Str("https://www.google.com/search?q={}".into()));
    s.bar.open = true;
    s.bar_inline = true;
    s.bar.query = rune::TextEdit::new("dolomites");
    s.bar.last_len = s.bar.query.text.len();
    s.bar.sel = sel;
}

// The palette's colours, by their place in `air.toml`.
const BLUE: lointain_core::SpaceColor = lointain_core::SpaceColor::Palette(0);
const PINK: lointain_core::SpaceColor = lointain_core::SpaceColor::Palette(1);
const GREEN: lointain_core::SpaceColor = lointain_core::SpaceColor::Palette(2);
const SAND: lointain_core::SpaceColor = lointain_core::SpaceColor::Palette(3);
const LILAC: lointain_core::SpaceColor = lointain_core::SpaceColor::Palette(4);
const STONE: lointain_core::SpaceColor = lointain_core::SpaceColor::Palette(5);
const GREY: lointain_core::SpaceColor = lointain_core::SpaceColor::Palette(6);

/// The scene called `name` in the dark, its Space in `colour`.
fn dark(s: &mut State, name: &str, colour: lointain_core::SpaceColor) {
    (SCENES.iter().find(|(n, _)| *n == name).expect("a scene to darken").1)(s);
    let _ = s.set_setting("pages.scheme", lointain_core::config_edit::TomlValue::Str("dark".into()));
    let _ = s.b.set_color(s.b.active_space, colour);
}

fn demo_folder_colours(s: &mut State) {
    use lointain_core::SpaceColor::{Own, Palette};
    let sp = s.b.active_space;
    for id in s.b.current().ordered().collect::<Vec<_>>() {
        let _ = s.b.close_tab(id);
    }
    let _ = s.b.rename_space(sp, "Dolomites");
    let folders = [
        ("Trains", Some(Palette(0)), true),
        ("Hotels", Some(Palette(1)), true),
        ("Huts", Some(Palette(2)), true),
        ("Maps", Some(Palette(3)), true),
        ("Food", Some(Palette(4)), false),
        ("Archive", Some(Palette(5)), false),
        ("Papers", Some(Palette(6)), false),
        ("Ideas", Some(Own("#1BA39C".into())), false),
        ("No colour", None, true),
    ];
    let mut first = None;
    for (name, colour, open) in folders {
        let site = name.to_lowercase().replace(' ', "");
        let tabs = ["Timetable and stops", "Notes"].map(|title| {
            let id = s.b.new_tab(sp, &format!("https://{site}.example/{}", title.len())).unwrap();
            let tab = s.b.tab_mut(id).unwrap();
            tab.title = title.into();
            tab.loading = false;
            id
        });
        first = first.or(Some(tabs[0]));
        let folder = s.b.create_folder(sp, name, lointain_core::Section::Regular, &tabs).unwrap();
        s.b.set_folder_color(sp, folder, colour).unwrap();
        let _ = s.b.set_folder_open(sp, folder, open);
    }
    s.select(first.unwrap());
}

/// The menu of the Space on screen, opened from its name.
fn demo_space_menu(s: &mut State, keyboard: bool) {
    s.bar_inline = true;
    let (key, y, h) = if s.b.in_private() { ("private-name", 88.0, 34.0) } else { ("space-name", 93.0, 22.0) };
    s.open_space_menu_at(s.b.active_space, [10.0, y, 232.0, h], key, keyboard);
}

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

// ---- Fixtures: extensions & downloads -----------------------------------------------------------

/// The demo extensions plus eight icon-less ones with distinct names (12 in all, 7 fit at
/// 252pt), so a scrolled dock shows which ones moved.
fn many_extensions(s: &mut State) {
    demo_extensions(s);
    let names = ["Reader View", "Tab Saver", "Lingo Translate", "Colour Picker", "Session Notes", "Quick QR", "Focus Timer", "Hover Zoom"];
    for (i, name) in names.iter().enumerate() {
        let n = i + 4;
        s.extensions.push(extensions::Extension { id: format!("{n:0>32}"), name: (*name).into(), page: Some("popup.html".into()), popup: true, icon: None });
    }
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
    // Chromium's id for an unpacked extension hashes its folder, so the demo one takes a fixed
    // fake id and folder: the scenes then draw the same on every checkout.
    const DEMO_HELLO_ID: &str = "lointainhellodemoextension000000";
    let mut loaded = extensions::read(&[dir]);
    let mut icons = extensions::load_icons(&loaded);
    for ext in &mut loaded {
        if let Some(px) = icons.remove(&ext.id) {
            icons.insert(DEMO_HELLO_ID.into(), px);
        }
        ext.id = DEMO_HELLO_ID.into();
        if ext.icon.is_some() {
            ext.icon = Some("~/Extensions/lointain-hello/icon.png".into());
        }
    }
    list.extend(loaded);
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
    s.extension_icons = icons;
    s.extensions = list;
}

fn demo_downloads(s: &mut State) {
    use lointain_engine::DownloadState as D;
    let at = std::time::Instant::now();
    let now = downloads::now_unix();
    let item = |id, name: &str, received, total, speed, state| downloads::Item { id, name: name.into(), path: format!("/Users/you/Downloads/{name}"), received, total, speed, state, started: at, started_unix: now, url: format!("https://example.com/{name}"), private: false };
    s.downloads = vec![
        item(1, "old-invoice.pdf", 0, 0, 0, D::Failed),
        item(2, "Quarterly report.zip", 6_000_000, 6_000_000, 0, D::Done),
        item(3, "Lointain-0.2.dmg", 48_200_000, 131_000_000, 9_400_000, D::Going),
    ];
    if let Some(jar) = s.b.spaces.iter().find(|sp| !sp.private).map(|sp| sp.jar) {
        s.download_jars.insert(1, jar);
    }
}

fn demo_downloads_drawer(s: &mut State, private: bool, paused: bool) {
    use lointain_engine::DownloadState as D;
    let at = std::time::Instant::now();
    let now = downloads::now_unix();
    let yesterday = now.saturating_sub(86_400);
    let make = |id, name: &str, received, total, speed, state, started_unix, is_priv: bool| downloads::Item {
        id,
        name: name.into(),
        path: format!("/Users/you/Downloads/{name}"),
        received,
        total,
        speed,
        state,
        started: at,
        started_unix,
        url: if is_priv { String::new() } else { format!("https://example.com/{name}") },
        private: is_priv,
    };
    s.downloads = vec![
        make(1, "Alta Via.gpx", 0, 18_400, 0, D::Failed, yesterday, private),
        make(2, "Route notes.txt", 1_240, 1_240, 0, D::Done, yesterday, private),
        make(3, "Train tickets.pdf", 316_000, 316_000, 0, D::Done, now, private),
        make(4, "Hotel booking.pdf", 142_000, 142_000, 0, D::Done, now, private),
        make(5, "Seceda ridge.jpg", 94_000, 94_000, 0, D::Done, now, private),
        make(
            6,
            "Trail maps.zip",
            12_000_000,
            26_000_000,
            if paused { 0 } else { 2_400_000 },
            if paused { D::Paused } else { D::Going },
            now,
            private,
        ),
    ];
    if !private && let Some(jar) = s.b.spaces.iter().find(|sp| !sp.private).map(|sp| sp.jar) {
        s.download_jars.insert(1, jar);
    }
    s.downloads_drawer.open = true;
}

fn demo_downloads_showcase(s: &mut State, private: bool) {
    use lointain_engine::DownloadState as D;
    let at = std::time::Instant::now();
    let now = downloads::now_unix();
    let item = |id, name: &str, received, total, speed, state| downloads::Item {
        id,
        name: name.into(),
        path: format!("/Users/you/Downloads/{name}"),
        received,
        total,
        speed,
        state,
        started: at,
        started_unix: now,
        url: if private { String::new() } else { format!("https://example.com/{name}") },
        private,
    };
    // Newest last in Vec (sidebar renders newest first): active .zip, finished .pdf, failed .gpx.
    s.downloads = vec![
        item(1, "Alta Via.gpx", 0, 1_200_000, 0, D::Failed),
        item(2, "Trail guide.pdf", 8_100_000, 8_100_000, 0, D::Done),
        item(3, "Dolomites.zip", 48_500_000, 131_000_000, 11_800_000, D::Going),
    ];
    if !private && let Some(jar) = s.b.spaces.iter().find(|sp| !sp.private).map(|sp| sp.jar) {
        s.download_jars.insert(1, jar);
    }
}

/// The start after a crash.
fn demo_crash(s: &mut State) {
    s.bar_inline = true;
    s.reports.card = Some(report::Card::demo_crash());
}

/// Switches to the demo's Space with no tabs.
fn go_empty_space(s: &mut State) {
    if let Some(id) = s.b.spaces.iter().find(|sp| sp.tabs.is_empty() && sp.pinned.is_empty()).map(|sp| sp.id) {
        let _ = s.b.switch_space(id);
    }
}

/// Pages visited in the demo's empty Space, and one in Work.
pub(crate) fn start_visits(s: &mut State) {
    let visits = [
        ("Reading", "https://en.wikipedia.org/wiki/Alta_Via_1", "Alta Via 1 - Wikipedia"),
        ("Reading", "https://www.are.na/block/2041", "Paper and ink, a channel"),
        ("Reading", "https://craigmod.com/essays/walking/", "Walking as a platform"),
        ("Reading", "https://doc.rust-lang.org/book/", "The Rust Programming Language"),
        ("Work", "https://linear.app/roadmap", "Roadmap for the spring"),
        ("Reading", "https://fieldwork.press/dolomites", "The Dolomites, hut to hut in eleven days with a tent"),
        ("Reading", "https://news.ycombinator.com/", "Hacker News"),
    ];
    let mut store = crate::history_store::HistoryStore::in_memory(&[]);
    for (i, (space, url, title)) in visits.into_iter().enumerate() {
        if let Some(sp) = s.b.spaces.iter().find(|sp| sp.name == space) {
            store.add_visit(url, title, 1_800_000_000 + i as u64 * 600, sp.jar);
        }
    }
    s.use_history(store);
}

// ---- Moving in from Arc ----------------------------------------------------------------------

/// Arc, read and not moved in yet: made up.
fn demo_move_in_plan(s: &mut State) {
    use lointain_core::import::{ImportBundle, ImportedBookmark, ImportedGroup, ImportedHistory, ImportedSpace, ImportedTab};
    bookmark_import::seed_demo_preview(s);
    s.bookmark_import.only_bookmarks = false;
    s.bookmark_import.dest_space = None;
    s.bookmark_import.source = bookmark_import::ImportSource::Browser(lointain_core::import::BrowserKind::Arc);
    let link = |title: &str, folder: Option<&str>| ImportedBookmark {
        title: title.into(),
        url: format!("https://{}.example/", title.to_lowercase().replace(' ', "-")),
        folder: folder.map(str::to_string),
    };
    let tab = |title: &str| ImportedTab { title: title.into(), url: link(title, None).url };
    let pins = vec![link("Mail", None), link("Calendar", None), link("Notes", None), link("Music", None)];
    let own = |hex: &str| Some(lointain_core::SpaceColor::Own(hex.into()));
    let bundle = ImportBundle {
        spaces: vec![
            ImportedSpace {
                source: "arc/1".into(),
                name: "Studio".into(),
                colour: own("#E0708A"),
                pins: pins.clone(),
                kept: vec![link("Moodboard", None), link("Client portal", None)],
                bookmarks: vec![link("Type specimens", Some("Reference")), link("Grid systems", Some("Reference")), link("March invoice", Some("Invoices"))],
                tabs: vec![tab("Poster draft"), tab("Paper samples")],
                ..Default::default()
            },
            ImportedSpace {
                source: "arc/2".into(),
                name: "Kitchen".into(),
                colour: own("#5FA777"),
                pins,
                kept: vec![link("Sourdough", None)],
                groups: vec![ImportedGroup { name: "Sunday lunch".into(), colour: None, tabs: vec![tab("Braised leeks"), tab("Lemon tart")] }],
                ..Default::default()
            },
        ],
        history: (0..4210).map(|i| ImportedHistory { url: format!("https://visited.example/{i}"), title: format!("Page {i}"), visits: 1, last: 1_797_000_000 - i }).collect(),
        archive: (0..12).map(|i| tab(&format!("Closed {i}"))).collect(),
        archive_name: "Arc Archive",
        left_out: 2,
        ..Default::default()
    };
    s.bookmark_import.found = Some(Ok(bundle));
    crate::move_in::replan(s);
}

/// The same, moved in.
fn demo_moved_in(s: &mut State) {
    demo_move_in_plan(s);
    crate::move_in::move_in(s);
}

/// Arc once more: since the first move, one link was removed, another folder came up there, and its
/// links are kept in Work already.
fn demo_move_in_again(s: &mut State) {
    use lointain_core::import::ImportedBookmark;
    demo_move_in_plan(s);
    let Some(Ok(mut found)) = s.bookmark_import.found.clone() else { return };
    crate::move_in::move_in(s);
    s.bookmark_import.moved = None;
    if let Some(&id) = s.b.tabs.iter().find(|(_, t)| t.title == "Moodboard").map(|(id, _)| id) {
        let _ = s.b.close_tab(id);
    }
    let work = s.b.spaces.iter().find(|sp| sp.name == "Work").map(|sp| sp.id);
    for i in 1..=4 {
        let link = ImportedBookmark { title: format!("Font foundry {i}"), url: format!("https://foundry{i}.example/"), folder: Some("Foundries".into()) };
        if let Some(work) = work {
            let _ = s.b.add_kept_link(work, &link.url, &link.title, None, None);
        }
        found.spaces[0].bookmarks.push(link);
    }
    s.bookmark_import.found = Some(Ok(found));
    crate::move_in::replan(s);
}
