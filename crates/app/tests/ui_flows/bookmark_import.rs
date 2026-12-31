//! Focused fixture-only tests for Settings → General bookmark-folder import (native 12).
//!
//! Never reads `$HOME` or real user browser profiles; every browser/file source is built
//! inside an isolated temporary directory.

use std::path::PathBuf;

use lointain::bookmark_import;
use lointain::settings::Section as SettingsSection;
use lointain::state::State;
use lointain::view::view;
use lointain_core::Section as TabSection;
use lointain_core::bookmark_import::{BookmarkImportError, apply_bookmark_import};
use lointain_core::import::{BrowserKind, ImportBundle, ImportedBookmark, ImportedSpace, Origins, apply_import};
use lointain_engine::seam::{Command as EngineCmd, Replay};
use rune::{Env, Runtime};

use crate::common::{has_key, press, settled_scene};

fn temp_fixture_dir(tag: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("lointain-12-test-{tag}-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fresh_state() -> State {
    let engine = Replay::new(vec![]);
    let mut s = State::demo();
    s.engine = Box::new(engine);
    s
}

#[test]
fn chromium_profile_fixture_previews_selects_and_imports_kept_folders_without_opening_pages() {
    let dir = temp_fixture_dir("chromium");
    let bm_json = r#"{
        "roots": {
            "bookmark_bar": {
                "name": "Bookmarks Bar",
                "type": "folder",
                "children": [
                    {
                        "type": "folder",
                        "name": "Hiking routes",
                        "children": [
                            { "type": "url", "name": "Seceda Ridge", "url": "https://fieldnotes.co/seceda" },
                            { "type": "url", "name": "Alta Via 1", "url": "https://fieldnotes.co/altavia1" },
                            { "type": "url", "name": "Internal", "url": "chrome://settings" }
                        ]
                    },
                    {
                        "type": "folder",
                        "name": "Hotels",
                        "children": [
                            { "type": "url", "name": "Forestis", "url": "https://forestis.it/" }
                        ]
                    }
                ]
            }
        }
    }"#;
    std::fs::write(dir.join("Bookmarks"), bm_json).unwrap();

    let mut s = fresh_state();
    let dest = s.b.new_space("Italy trip");

    s.open_settings_section(SettingsSection::General);
    let active_space_before = s.b.active_space;
    let active_tab_before = s.b.current().active;
    let open_tabs_before: usize = s.b.tabs.values().filter(|t| t.open).count();
    bookmark_import::load_browser_profile_sync(&mut s, BrowserKind::Chrome, &dir).unwrap();
    bookmark_import::select_dest_space(&mut s, dest);

    // Preview has 2 folders (Hiking routes: 2 valid links, Hotels: 1 valid link; chrome:// skipped).
    assert_eq!(s.bookmark_import.preview.folders.len(), 2);
    assert_eq!(s.bookmark_import.preview.folders[0].name, "Hiking routes");
    assert_eq!(s.bookmark_import.preview.folders[0].len(), 2);
    assert_eq!(s.bookmark_import.preview.folders[1].name, "Hotels");
    assert_eq!(s.bookmark_import.preview.folders[1].len(), 1);
    assert_eq!(s.bookmark_import.preview.selected_links(), 3);

    // Uncheck Hotels so only Hiking routes is imported.
    s.bookmark_import.preview.toggle_folder(1);
    assert_eq!(s.bookmark_import.preview.selected_links(), 2);

    assert!(bookmark_import::run_import(&mut s));

    // Kept folder + resting links created in Italy trip; ZERO pages opened; active space/tab unchanged.
    assert_eq!(s.b.active_space, active_space_before);
    assert_eq!(s.b.current().active, active_tab_before);
    let open_tabs_after: usize = s.b.tabs.values().filter(|t| t.open).count();
    assert_eq!(open_tabs_after, open_tabs_before, "import must not open any pages");

    let sp = s.b.space(dest).unwrap();
    let kept_folders: Vec<_> = sp.folders_in(TabSection::Kept).collect();
    assert_eq!(kept_folders.len(), 1);
    assert_eq!(kept_folders[0].name, "Hiking routes");
    assert_eq!(kept_folders[0].tabs.len(), 2);
    for &tid in &kept_folders[0].tabs {
        let tab = s.b.tab(tid).unwrap();
        assert!(!tab.open);
        assert!(!tab.loading);
        assert_eq!(tab.saved_url.as_deref(), Some(tab.url.as_str()));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn netscape_html_and_safari_plist_and_firefox_sqlite_fixtures_import_folders() {
    let dir = temp_fixture_dir("multi");

    // 1. Netscape HTML bookmark export
    let html_path = dir.join("bookmarks.html");
    std::fs::write(
        &html_path,
        r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<DL><p>
  <DT><H3>Train tickets</H3>
  <DL><p>
    <DT><A HREF="https://trenitalia.com/bolzano">Bolzano &amp; Brenner</A>
    <DT><A HREF="javascript:void(0)">Skip me</A>
  </DL><p>
</DL><p>"#,
    )
    .unwrap();
    let mut s = fresh_state();
    let dest = s.b.new_space("Trips");
    bookmark_import::load_file_sync(&mut s, &html_path).unwrap();
    bookmark_import::select_dest_space(&mut s, dest);
    assert_eq!(s.bookmark_import.preview.folders.len(), 1);
    assert_eq!(s.bookmark_import.preview.folders[0].name, "Train tickets");
    assert_eq!(s.bookmark_import.preview.folders[0].bookmarks[0].title, "Bolzano & Brenner");
    assert!(bookmark_import::run_import(&mut s));
    assert_eq!(s.b.space(dest).unwrap().folders_in(TabSection::Kept).count(), 1);

    // 2. Safari Bookmarks.plist fixture 
    {
        let safari_dir = dir.join("safari");
        std::fs::create_dir_all(&safari_dir).unwrap();
        let plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>WebBookmarkType</key><string>WebBookmarkTypeList</string>
  <key>Children</key>
  <array>
    <dict>
      <key>WebBookmarkType</key><string>WebBookmarkTypeList</string>
      <key>Title</key><string>Maps</string>
      <key>Children</key>
      <array>
        <dict>
          <key>WebBookmarkType</key><string>WebBookmarkTypeLeaf</string>
          <key>URLString</key><string>https://komoot.com/dolomites</string>
          <key>URIDictionary</key><dict><key>title</key><string>Komoot Dolomites</string></dict>
        </dict>
      </array>
    </dict>
  </array>
</dict>
</plist>"#;
        std::fs::write(safari_dir.join("Bookmarks.plist"), plist).unwrap();
        bookmark_import::load_browser_profile_sync(&mut s, BrowserKind::Safari, &safari_dir).unwrap();
        assert_eq!(s.bookmark_import.preview.folders.len(), 1);
        assert_eq!(s.bookmark_import.preview.folders[0].name, "Maps");
        assert_eq!(s.bookmark_import.preview.folders[0].len(), 1);
    }

    // 3. Firefox places.sqlite fixture (its log: the tests of `migrate.rs`)
    let ff_dir = dir.join("firefox");
    std::fs::create_dir_all(&ff_dir).unwrap();
    let places = ff_dir.join("places.sqlite");
    let sql = "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT, title TEXT);
CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER, position INTEGER, title TEXT);
INSERT INTO moz_places VALUES (1, 'https://alpenverein.it/huts', 'Alpenverein Huts');
INSERT INTO moz_bookmarks VALUES (10, 2, NULL, 1, 0, 'Mountain Huts');
INSERT INTO moz_bookmarks VALUES (11, 1, 1, 10, 0, 'Alpenverein Huts');";
    rusqlite::Connection::open(&places).unwrap().execute_batch(sql).unwrap();
    // A file that is something else is said in words.
    let zip = dir.join("export.zip");
    std::fs::write(&zip, [0x50, 0x4b, 3, 4, 0xff, 0xfe, 0x9c]).unwrap();
    assert!(bookmark_import::load_file_sync(&mut s, &zip).unwrap_err().starts_with("This is not a bookmarks file."));
    bookmark_import::load_browser_profile_sync(&mut s, BrowserKind::Firefox, &ff_dir).unwrap();
    assert_eq!(s.bookmark_import.preview.folders.len(), 1);
    assert_eq!(s.bookmark_import.preview.folders[0].name, "Mountain Huts");
    assert_eq!(s.bookmark_import.preview.folders[0].len(), 1);

    // 4. SearchBrowser pins.json + nested bookmarks.json fixture
    let search_dir = dir.join("search");
    std::fs::create_dir_all(&search_dir).unwrap();
    std::fs::write(
        search_dir.join("pins.json"),
        r#"{"00000000-0000-0000-0000-000000000001":[{"id":"p1","home":"https://maps.example/","title":"Maps","letter":"M","titled":true}]}"#,
    )
    .unwrap();
    std::fs::write(
        search_dir.join("bookmarks.json"),
        r#"[{"id":"f1","title":"Guides","children":[{"id":"b1","title":"Alta Via","url":"https://altavia.example/1"}]}]"#,
    )
    .unwrap();
    bookmark_import::load_browser_profile_sync(&mut s, BrowserKind::Search, &search_dir).unwrap();
    assert_eq!(s.bookmark_import.preview.folders.len(), 2);
    assert_eq!(s.bookmark_import.preview.folders[0].name, "Pinned");
    assert_eq!(s.bookmark_import.preview.folders[1].name, "Guides");
    assert!(s.bookmark_import.preview.unread.is_empty());

    // Partial failure in Search Browser: corrupt bookmarks.json still previews Pinned and flags unread.
    std::fs::write(search_dir.join("bookmarks.json"), "{corrupt").unwrap();
    bookmark_import::load_browser_profile_sync(&mut s, BrowserKind::Search, &search_dir).unwrap();
    assert_eq!(s.bookmark_import.preview.folders.len(), 1);
    assert_eq!(s.bookmark_import.preview.folders[0].name, "Pinned");
    assert_eq!(s.bookmark_import.preview.unread, vec!["bookmarks"]);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn private_space_is_never_a_destination_and_no_private_leak_occurs() {
    let mut s = fresh_state();
    let (priv_sp, _) = s.b.open_private("Private");
    assert!(s.b.in_private());

    s.open_settings_section(SettingsSection::General);
    bookmark_import::seed_demo_preview(&mut s);

    // Default destination resolved to a normal Space, never Private.
    let dest = bookmark_import::resolved_dest_space(&s).unwrap();
    assert_ne!(dest, priv_sp);
    assert!(!s.b.space(dest).unwrap().private);

    // Explicitly trying to select Private Space is ignored.
    bookmark_import::select_dest_space(&mut s, priv_sp);
    assert_ne!(bookmark_import::resolved_dest_space(&s), Some(priv_sp));

    // Core model also refuses Private Space directly.
    let err = apply_bookmark_import(&mut s.b, priv_sp, "Safari", &s.bookmark_import.preview).unwrap_err();
    assert_eq!(err, BookmarkImportError::PrivateSpace);
    assert!(s.b.space(priv_sp).unwrap().folders.is_empty());
}

#[test]
fn settings_general_only_and_headless_interactive_flow_works() {
    let mut s = fresh_state();
    s.open_settings_section(SettingsSection::General);
    let mut rt = Runtime::new(s, view, (1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0);

    // Entry card is present in Settings → General.
    assert!(rt.find("settings-card-import-bookmarks").is_some());
    assert!(rt.find("settings-open-import").is_some());

    // Not present in Appearance, Shortcuts, or Extensions.
    for other in [SettingsSection::Look, SettingsSection::Shortcuts, SettingsSection::Extensions] {
        let mut s2 = fresh_state();
        s2.open_settings_section(other);
        let mut rt2 = Runtime::new(s2, view, (1320.0, 860.0), Env::new(true, 1.0));
        rt2.frame(0.0);
        rt2.frame(1.0);
        assert!(rt2.find("settings-card-import-bookmarks").is_none());
        assert!(rt2.find("settings-general-import").is_none());
    }

    // Back to General with deterministic preview seeded; test toggling folders + importing.
    let mut s3 = fresh_state();
    s3.open_settings_section(SettingsSection::General);
    bookmark_import::seed_demo_preview(&mut s3);
    let mut rt = Runtime::new(s3, view, (1320.0, 860.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0);

    assert!(rt.find("settings-general-import").is_some());
    assert!(rt.find("settings-import-folder-0").is_some());
    assert!(rt.find("settings-import-folder-1").is_some());
    assert!(rt.find("settings-import-folder-2").is_some());

    // Uncheck all 3 folders -> can_import becomes false.
    rt.click("settings-import-folder-0");
    rt.click("settings-import-folder-1");
    rt.click("settings-import-folder-2");
    rt.frame(1.3);
    assert!(!rt.state.bookmark_import.preview.can_import());

    // Re-check folder 0 (8 links) and click Import.
    rt.click("settings-import-folder-0");
    rt.frame(1.4);
    assert_eq!(rt.state.bookmark_import.preview.selected_links(), 8);

    rt.click("settings-import-confirm");
    rt.frame(1.5);
    assert!(rt.find("settings-import-done").is_some());
    assert_eq!(rt.state.bookmark_import.outcome.as_ref().unwrap().links_added, 8);

    // Click Back to General button -> returns cleanly to General.
    rt.click("settings-import-back");
    rt.frame(1.7);
    assert!(!rt.state.bookmark_import.active);
    assert!(rt.find("settings-card-import-bookmarks").is_some());
}

#[test]
fn onboarding_apply_import_remains_intact() {
    let mut b = lointain_core::Browser::new("Personal");
    let sp = b.active_space;
    let bundle = ImportBundle {
        home: ImportedSpace {
            bookmarks: vec![ImportedBookmark {
                title: "Rust".into(),
                url: "https://www.rust-lang.org/".into(),
                folder: Some("Dev".into()),
            }],
            ..Default::default()
        },
        ..Default::default()
    };
    let (summary, pages) = apply_import(&mut b, sp, &bundle, &mut Origins::default());
    assert_eq!(summary.bookmarks_added, 1);
    assert_eq!(b.current().folders[0].name, "Dev");
    assert_eq!(pages.len(), 1, "and a page for history");
    let _ = EngineCmd::ClosePopover;
}

/// How a dropdown opens, moves and closes is the component's own test (`crates/docs`); here, that
/// the page's two are wired up, and that Escape closes the menu before it leaves the page.
#[test]
fn the_two_dropdowns_choose_the_browser_and_the_space() {
    let mut rt = settled_scene("settings-general-import-preview", (1280.0, 860.0));
    let step = |rt: &mut Runtime<State>, key: &str| {
        rt.click(key);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
    };
    step(&mut rt, "settings-import-dest");
    let other = rt.state.b.spaces.iter().filter(|sp| !sp.private).last().unwrap().id;
    step(&mut rt, &format!("settings-import-dest-{}", other.0));
    assert_eq!(rt.state.bookmark_import.dest_space, Some(other));
    assert!(!has_key(&rt, "settings-import-dest-menu"));

    step(&mut rt, "settings-import-source");
    assert!(has_key(&rt, "settings-import-source-menu"));
    press(&mut rt, rune::Key::Escape);
    rt.frame(1.0 / 60.0);
    assert!(!has_key(&rt, "settings-import-source-menu"), "the first Escape closes the menu");
    assert!(rt.state.bookmark_import.active, "and stays on the page");
    press(&mut rt, rune::Key::Escape);
    assert!(!rt.state.bookmark_import.active, "the second one leaves it");
}

/// A page that is reading the made-up Chrome in `dir`.
fn looking_at_chrome(dir: &std::path::Path) -> Runtime<State> {
    let mut rt = settled_scene("settings-general-import-plan", (1280.0, 860.0));
    for b in rt.state.bookmark_import.browsers.iter_mut().filter(|b| b.kind == BrowserKind::Chrome) {
        b.profile_path = Some(dir.to_path_buf());
    }
    rt.update(|s, _| bookmark_import::select_browser(s, BrowserKind::Chrome));
    rt
}

fn wait_until_read(rt: &mut Runtime<State>) {
    for _ in 0..400 {
        rt.frame(1.0 / 60.0);
        if !rt.state.bookmark_import.loading {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    rt.frame(1.0 / 60.0);
}

fn chrome_with(tag: &str, folders: usize) -> PathBuf {
    let dir = temp_fixture_dir(tag);
    let folders: Vec<String> = (0..folders).map(|i| format!(r#"{{"type":"folder","name":"Huts {i}","children":[{{"type":"url","name":"Hut","url":"https://hut{i}.example/"}}]}}"#)).collect();
    let bar = format!(r#"{{"type":"url","name":"Loose","url":"https://loose.example/"}},{}"#, folders.join(","));
    std::fs::write(dir.join("Bookmarks"), format!(r#"{{"roots":{{"bookmark_bar":{{"name":"Bar","type":"folder","children":[{bar}]}}}}}}"#)).unwrap();
    dir
}

/// The page says what will come before it is asked for, Move in does it, and the page then leads there.
#[test]
fn moving_in_from_settings_is_said_first_then_done() {
    let dir = chrome_with("everything", 2);
    let mut rt = looking_at_chrome(&dir);
    let before = rt.state.b.clone();
    wait_until_read(&mut rt);
    let plan = rt.state.bookmark_import.plan.clone().unwrap();
    assert_eq!((plan.bookmarks_added, plan.folders_added, plan.spaces.len()), (3, 2, 1));
    assert!(!has_key(&rt, "settings-import-folders"), "bookmarks only is a closed list");
    assert!(rt.state.b.same_but_for_page_news(&before), "reading does nothing yet");

    rt.click("settings-import-only");
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "settings-import-folders") && !has_key(&rt, "settings-import-everything"), "one way at a time");
    assert_eq!(rt.state.bookmark_import.preview.selected_links(), 0, "and nothing ticked");
    rt.click("settings-import-only");
    rt.frame(1.0 / 60.0);

    let (space, active) = (rt.state.b.active_space, rt.state.b.current().active);
    rt.click("settings-import-everything");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.bookmark_import.moved.as_ref().unwrap().summary, plan, "and it is what was said");
    assert!(has_key(&rt, "settings-import-moved-list") && !has_key(&rt, "settings-import-moved-go"), "it came to the Space on screen");
    let sp = rt.state.b.space(space).unwrap();
    assert!(sp.kept.iter().any(|&id| rt.state.b.tab(id).unwrap().url == "https://loose.example/"));
    assert!(sp.folders_in(TabSection::Kept).any(|f| f.name == "Huts 1"));
    assert_eq!(rt.state.b.current().active, active, "nothing is opened");
    rt.click("settings-import-moved-done");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.bookmark_import.active);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A crowd of folders is offered a Space of its own; the person can say otherwise, and the plan follows.
#[test]
fn a_crowd_goes_to_a_space_of_its_own_unless_the_person_says_otherwise() {
    let dir = chrome_with("crowd", 9);
    let mut rt = looking_at_chrome(&dir);
    wait_until_read(&mut rt);
    let name = |rt: &Runtime<State>| rt.state.bookmark_import.plan.as_ref().unwrap().spaces[0].name.clone();
    let here = rt.state.b.current().name.clone();
    assert_eq!(name(&rt), "Chrome");
    let step = |rt: &mut Runtime<State>, key: &str| {
        rt.click(key);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0 / 60.0);
    };
    let id = rt.state.b.active_space.0;
    step(&mut rt, "settings-import-rest");
    step(&mut rt, &format!("settings-import-rest-{id}"));
    assert_eq!(name(&rt), here);
    step(&mut rt, "settings-import-rest");
    step(&mut rt, "settings-import-rest-new");
    assert_eq!(name(&rt), "Chrome");

    step(&mut rt, "settings-import-everything");
    let chrome = rt.state.b.spaces.iter().find(|sp| sp.name == "Chrome").unwrap();
    let (chrome, folders) = (chrome.id, chrome.folders.len());
    assert_eq!((folders, rt.state.b.active_space.0), (9, id));
    step(&mut rt, "settings-import-moved-go");
    assert_eq!(rt.state.b.active_space, chrome, "the main button leads to what came");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Leaving the page while the browser is still being read brings nothing afterwards.
#[test]
fn leaving_while_it_reads_brings_nothing() {
    let dir = chrome_with("left", 1);
    for escape in [false, true] {
        let mut rt = looking_at_chrome(&dir);
        let before = rt.state.b.clone();
        assert!(rt.state.bookmark_import.loading);
        // Before a frame could take what was read.
        rt.update(move |s, tx| {
            if escape {
                bookmark_import::on_key(s, &rune::KeyEvent { key: rune::Key::Escape, mods: Default::default() }, tx);
            } else {
                bookmark_import::close(s);
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        for i in 0..20 {
            rt.frame(1.0 + i as f64 / 60.0);
        }
        assert!(rt.state.b.same_but_for_page_news(&before));
        let st = &rt.state.bookmark_import;
        assert!(!st.active && !st.loading && st.found.is_none() && st.moved.is_none());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Safari is a way through System Settings, not a fault; and what could not be read is said first.
#[test]
fn safari_leads_to_system_settings_and_a_part_that_failed_can_be_tried_again() {
    let rt = settled_scene("settings-general-import-safari", (1280.0, 860.0));
    assert!(has_key(&rt, "settings-import-allow") && has_key(&rt, "settings-import-safari-file"));
    assert!(!has_key(&rt, "settings-import-error") && !has_key(&rt, "settings-import-everything"));

    let mut rt = settled_scene("settings-general-import-plan", (1280.0, 860.0));
    rt.update(|s, _| {
        if let Some(Ok(found)) = &mut s.bookmark_import.found {
            found.unread = vec!["archive"];
        }
    });
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "settings-import-plan-unread") && has_key(&rt, "settings-import-again"));
    rt.click("settings-import-everything");
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "settings-import-moved-partial-note") && has_key(&rt, "settings-import-again"));
}

/// Bookmarks first, everything later: the second goes where the first went, and brings none of it
/// again. And a move in can be taken back.
#[test]
fn bookmarks_first_and_everything_later_brings_nothing_twice_and_can_be_undone() {
    let dir = chrome_with("later", 9);
    let home = temp_fixture_dir("later-home");
    let mut rt = looking_at_chrome(&dir);
    rt.state.dir = home.clone();
    wait_until_read(&mut rt);
    assert_eq!(rt.state.bookmark_import.plan.as_ref().unwrap().spaces[0].name, "Chrome");
    let here = rt.state.b.active_space;
    rt.update(|s, _| {
        s.bookmark_import.preview.select_all();
        assert!(bookmark_import::run_import(s));
    });
    let kept = rt.state.b.tabs.len();
    rt.update(|s, _| bookmark_import::select_browser(s, BrowserKind::Chrome));
    wait_until_read(&mut rt);
    let plan = rt.state.bookmark_import.plan.clone().unwrap();
    assert_eq!((plan.spaces.len(), plan.bookmarks_added, plan.already, rt.state.b.tabs.len()), (0, 0, 10, kept), "all of it is here");
    // Which can be taken back as well, and then all of it would come again.
    assert!(lointain::migrate::can_take_back(&rt.state));

    // Into a new Space all the same, then back.
    rt.update(|s, _| {
        s.bookmark_import.dest_new = true;
        s.bookmark_import.origins = Default::default();
        std::fs::remove_file(s.dir.join("imports.json")).unwrap();
        lointain::move_in::replan(s);
    });
    rt.frame(1.0 / 60.0);
    let before = rt.state.b.clone();
    rt.click("settings-import-everything");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.spaces.iter().any(|sp| sp.name == "Chrome"));
    rt.click("settings-import-moved-undo");
    rt.frame(1.0 / 60.0);
    assert_eq!((rt.state.b.spaces.len(), rt.state.b.tabs.len(), rt.state.b.active_space), (before.spaces.len(), before.tabs.len(), here));
    assert!(rt.state.bookmark_import.moved.is_none());
    for d in [dir, home] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// What stays behind is counted on both screens of the move.
#[test]
fn what_stays_behind_is_said_before_and_after() {
    for scene in ["settings-general-import-plan", "settings-general-import-moved"] {
        let rt = settled_scene(scene, (1280.0, 860.0));
        let said = rt.elements().iter().any(|e| e.text.as_deref().is_some_and(|t| t.starts_with("2 bookmarks do not come")));
        assert!(said, "{scene}");
    }
    let mut rt = settled_scene("settings-general-import-plan", (720.0, 480.0));
    rt.update(|s, _| {
        if let Some(Ok(found)) = &mut s.bookmark_import.found {
            found.locked = vec!["bookmarks", "open tabs"];
        }
    });
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "settings-import-locked"));
    // In sight in the smallest window.
    rt.click("settings-import-everything");
    rt.frame(1.0 / 60.0);
    assert!(has_key(&rt, "settings-import-locked") && has_key(&rt, "settings-import-moved-list"));
}

/// Everything first, then one folder by hand elsewhere: the next move in goes where the first went.
/// And after Undo a move in comes out the same as the first time, names and all.
#[test]
fn a_move_in_after_a_folder_by_hand_and_after_undo_comes_out_the_same() {
    let dir = chrome_with("again", 9);
    let home = temp_fixture_dir("again-home");
    let mut rt = looking_at_chrome(&dir);
    rt.state.dir = home.clone();
    wait_until_read(&mut rt);
    rt.click("settings-import-everything");
    rt.frame(1.0 / 60.0);
    rt.update(|s, _| {
        bookmark_import::select_browser(s, BrowserKind::Chrome);
    });
    wait_until_read(&mut rt);
    let work = rt.state.b.spaces.iter().find(|sp| sp.name == "Work").unwrap().id;
    rt.update(move |s, _| {
        s.bookmark_import.preview.toggle_folder(1);
        bookmark_import::select_dest_space(s, work);
        assert!(bookmark_import::run_import(s));
        s.bookmark_import.dest_space = None;
        bookmark_import::select_browser(s, BrowserKind::Chrome);
    });
    wait_until_read(&mut rt);
    let plan = rt.state.bookmark_import.plan.clone().unwrap();
    assert_eq!((plan.spaces.len(), plan.bookmarks_added), (0, 0), "Chrome is still in its own Space");

    // Arc, into a profile nobody has used.
    let mut rt = settled_scene("settings-general-import-plan", (1280.0, 860.0));
    std::fs::remove_file(home.join("imports.json")).unwrap();
    rt.state.dir = home.clone();
    rt.state.b = lointain_core::Browser::new_profile();
    let found = rt.state.bookmark_import.found.clone();
    let names = |rt: &Runtime<State>| rt.state.b.spaces.iter().map(|sp| sp.name.clone()).collect::<Vec<_>>();
    rt.update(|s, _| {
        lointain::move_in::replan(s);
        lointain::move_in::move_in(s);
    });
    let came = names(&rt);
    assert_eq!(came, ["Studio", "Work", "Kitchen"]);
    rt.update(|s, _| s.undo_move());
    assert_eq!(names(&rt), ["Personal", "Work"]);
    rt.update(move |s, _| {
        s.bookmark_import.found = found;
        lointain::move_in::replan(s);
        lointain::move_in::move_in(s);
    });
    assert_eq!(names(&rt), came);
    // Going to look at what came is no change: it can still be taken back from there.
    let kitchen = rt.state.b.spaces[2].id;
    rt.update(move |s, _| lointain::migrate::go_and_offer(s, kitchen));
    assert!(rt.state.b.active_space == kitchen && lointain::migrate::can_take_back(&rt.state));
    rt.update(|s, _| s.undo_move());
    assert_eq!(names(&rt), ["Personal", "Work"]);
    for d in [dir, home] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// A file is the browser's own only when that is the one way to read it: Safari without access.
#[test]
fn a_file_counts_as_the_browsers_only_when_the_browser_cannot_be_read() {
    let home = temp_fixture_dir("file-home");
    let file = home.join("bookmarks.html");
    std::fs::write(&file, r#"<DL><DT><H3>Edge things</H3><DL><DT><A HREF="https://edge.example/">E</A></DL></DL>"#).unwrap();
    for (kind, locked) in [(BrowserKind::Chrome, false), (BrowserKind::Safari, true)] {
        let mut rt = settled_scene("settings-general-import-plan", (1280.0, 860.0));
        rt.state.dir = home.clone();
        let (file, profile) = (file.clone(), home.join("Safari"));
        rt.update(move |s, _| {
            for b in s.bookmark_import.browsers.iter_mut().filter(|b| b.kind == kind) {
                (b.needs_permission, b.profile_path) = (locked, Some(profile.clone()));
            }
            s.bookmark_import.file_of = Some(kind);
            bookmark_import::load_file_sync(s, &file).unwrap();
            assert!(bookmark_import::run_import(s));
        });
        assert_eq!(home.join("imports.json").exists(), locked, "{kind:?}");
    }
    let _ = std::fs::remove_dir_all(&home);
}

/// What the person removed stays away, the page says so, and one button brings it back.
#[test]
fn what_was_removed_stays_away_until_asked_for() {
    let dir = chrome_with("removed", 2);
    let home = temp_fixture_dir("removed-home");
    let mut rt = looking_at_chrome(&dir);
    rt.state.dir = home.clone();
    wait_until_read(&mut rt);
    rt.click("settings-import-everything");
    rt.frame(1.0 / 60.0);
    rt.update(|s, _| {
        let id = *s.b.tabs.iter().find(|(_, t)| t.url == "https://loose.example/").unwrap().0;
        s.b.close_tab(id).unwrap();
        bookmark_import::select_browser(s, BrowserKind::Chrome);
    });
    wait_until_read(&mut rt);
    let added = |rt: &Runtime<State>| rt.state.bookmark_import.plan.as_ref().map(|p| (p.bookmarks_added, p.removed)).unwrap();
    assert_eq!(added(&rt), (0, 1));
    rt.click("settings-import-again-removed");
    rt.frame(1.0 / 60.0);
    assert_eq!(added(&rt), (1, 0));
    rt.click("settings-import-everything");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.tabs.values().any(|t| t.url == "https://loose.example/"));
    for d in [dir, home] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// Bookmarks that an older Lointain brought, with nothing noted, are found in the other Space: the page
/// says so and brings no copies, unless the person wants them.
#[test]
fn bookmarks_of_an_older_lointain_are_found_and_not_copied() {
    let dir = chrome_with("older", 9);
    let mut rt = looking_at_chrome(&dir);
    wait_until_read(&mut rt);
    let work = rt.state.b.spaces.iter().find(|sp| sp.name == "Work").unwrap().id;
    rt.update(move |s, _| {
        s.bookmark_import.preview.select_all();
        let preview = s.bookmark_import.preview.clone();
        apply_bookmark_import(&mut s.b, work, "Chrome", &preview).unwrap();
        bookmark_import::select_browser(s, BrowserKind::Chrome);
    });
    wait_until_read(&mut rt);
    // They are in Work, so that is where the rest goes.
    let plan = |rt: &Runtime<State>| rt.state.bookmark_import.plan.clone().unwrap();
    assert_eq!((plan(&rt).bookmarks_added, plan(&rt).already, plan(&rt).spaces.len()), (0, 10, 0));
    let here = rt.state.b.active_space;
    rt.update(move |s, _| bookmark_import::select_dest_space(s, here));
    rt.frame(1.0 / 60.0);
    let said = |rt: &Runtime<State>, words: &str| rt.elements().iter().any(|e| e.text.as_deref() == Some(words));
    assert!(said(&rt, "10 links from Chrome are kept in Work already, and do not come again."));
    assert_eq!(rt.state.bookmark_import.plan.as_ref().unwrap().bookmarks_added, 0);
    rt.click("settings-import-copies");
    rt.frame(1.0 / 60.0);
    assert!(said(&rt, "10 links from Chrome are kept in Work already, and come here too."));
    assert_eq!(rt.state.bookmark_import.plan.as_ref().unwrap().bookmarks_added, 10);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Chrome and then Arc with the same links in it: Arc's Spaces come whole.
#[test]
fn arc_comes_whole_after_a_chrome_with_the_same_links() {
    let home = temp_fixture_dir("both-home");
    let mut rt = settled_scene("settings-general-import-plan", (1280.0, 860.0));
    rt.state.dir = home.clone();
    rt.update(|s, _| {
        let arc = s.bookmark_import.found.clone().unwrap().unwrap();
        let links = arc.spaces.iter().flat_map(|a| a.kept.iter().chain(&a.bookmarks)).cloned().collect();
        let chrome = ImportBundle { home: ImportedSpace { source: "chrome/Default".into(), bookmarks: links, ..Default::default() }, ..Default::default() };
        let rest = lointain::migrate::Rest::In(s.b.active_space);
        lointain::migrate::bring(s, &rest, &chrome);
        lointain::move_in::replan(s);
    });
    let plan = rt.state.bookmark_import.plan.clone().unwrap();
    rt.frame(1.0 / 60.0);
    rt.click("settings-import-everything");
    rt.frame(1.0 / 60.0);
    let sum = &rt.state.bookmark_import.moved.as_ref().unwrap().summary;
    assert_eq!((sum, sum.bookmarks_added, sum.elsewhere_stay), (&plan, 6, false));
    let studio = rt.state.b.spaces.iter().find(|sp| sp.name == "Studio").unwrap();
    assert!(studio.folders.iter().any(|f| f.name == "Reference") && studio.folders.iter().any(|f| f.name == "Invoices"));
    let _ = std::fs::remove_dir_all(&home);
}
