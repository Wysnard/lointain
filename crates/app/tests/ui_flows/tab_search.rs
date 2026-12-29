//! Headless UI and end-to-end tests for general tab and kept-link search in the command bar (04).

use lointain::bar;
use lointain::state::{BarMode, State};
use lointain_core::commands::{Kind, Target};
use lointain_core::model::{Section, SpaceId, TabId};
use lointain_core::scope::BarScope;
use rune::{Env, Key, Runtime};

use crate::common::{press, type_text};

fn runtime_with(setup: impl FnOnce(&mut State), size: (f32, f32)) -> Runtime<State> {
    let mut s = State::demo();
    let _ = s.set_setting("search.name", lointain_core::config_edit::TomlValue::Str("Google".into()));
    let _ = s.set_setting("search.url", lointain_core::config_edit::TomlValue::Str("https://www.google.com/search?q={}".into()));
    s.bar_inline = true;
    setup(&mut s);
    let mut rt = Runtime::new(s, bar::view, size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0);
    rt
}

fn texts_in(rt: &Runtime<State>, key: &str) -> Vec<String> {
    let els = rt.elements();
    let Some((root_idx, _)) = els.iter().enumerate().find(|(_, e)| e.key.as_deref() == Some(key)) else {
        return vec![];
    };
    let mut inside = vec![false; els.len()];
    inside[root_idx] = true;
    let mut out = vec![];
    for (idx, e) in els.iter().enumerate() {
        if idx == root_idx || e.parent.is_some_and(|p| inside[p]) {
            inside[idx] = true;
            if let Some(t) = &e.text {
                out.push(t.clone());
            }
        }
    }
    out
}

struct Fixture {
    personal: SpaceId,
    work: SpaceId,
    reading: SpaceId,
    dolomites_open: TabId,
    itinerary_open: TabId,
    hotels_kept: TabId,
    trail_open: TabId,
}

fn setup_fixture(s: &mut State) -> Fixture {
    let personal = s.b.spaces[0].id;
    let work = s.b.spaces.get(1).map(|sp| sp.id).unwrap_or_else(|| s.b.new_space("Work"));
    let reading = s.b.spaces.get(2).map(|sp| sp.id).unwrap_or_else(|| s.b.new_space("Reading"));
    let archived_sp = s.b.new_space("OldTrip");

    let dolomites_open = s.b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
    s.b.tab_mut(dolomites_open).unwrap().title = "The Dolomites".into();
    s.b.tab_mut(dolomites_open).unwrap().loading = false;

    let hotels_kept = s.b.new_tab(personal, "https://booking.com/dolomites-hotels").unwrap();
    s.b.tab_mut(hotels_kept).unwrap().title = "Dolomites hotels".into();
    s.b.tab_mut(hotels_kept).unwrap().loading = false;
    s.b.keep_tab(hotels_kept).unwrap();
    s.b.close_page(hotels_kept).unwrap();

    let trail_open = s.b.new_tab(reading, "https://alpenverein.it/trail-conditions").unwrap();
    s.b.tab_mut(trail_open).unwrap().title = "Trail conditions".into();
    s.b.tab_mut(trail_open).unwrap().loading = false;

    let _ = s.b.switch_space(work);
    let itinerary_open = s.b.new_tab(work, "https://notion.so/dolomites-itinerary").unwrap();
    s.b.tab_mut(itinerary_open).unwrap().title = "Dolomites itinerary".into();
    s.b.tab_mut(itinerary_open).unwrap().loading = false;
    s.b.create_folder(work, "Italy trip", Section::Kept, &[itinerary_open]).unwrap();

    // Archived space that shares the keyword "Dolomites" and folder "Italy archive"
    let _ = s.b.switch_space(archived_sp);
    let arch_tab = s.b.new_tab(archived_sp, "https://archived.example/dolomites").unwrap();
    s.b.tab_mut(arch_tab).unwrap().title = "Dolomites archived".into();
    s.b.create_folder(archived_sp, "Italy archive", Section::Kept, &[arch_tab]).unwrap();
    let _ = s.b.switch_space(personal);
    s.history_ui.fixed_clock = Some((1_797_130_000, 0));
    s.b.archive_space(archived_sp, 1_797_125_050).unwrap();

    let _ = s.b.switch_space(personal);
    let _ = s.b.select_tab(dolomites_open);
    s.bar.open = true;
    s.bar.mode = BarMode::NewTab;

    Fixture {
        personal,
        work,
        reading,
        dolomites_open,
        itinerary_open,
        hotels_kept,
        trail_open,
    }
}

#[test]
fn tab_and_kept_link_search_renders_context_labels_switch_open_and_switches_or_reopens() {
    let mut ids = None;
    let mut rt = runtime_with(
        |s| {
            ids = Some(setup_fixture(s));
        },
        (1320.0, 860.0),
    );
    let f = ids.unwrap();

    type_text(&mut rt, "dolomites");
    let rows = rt.state.results();
    assert_eq!(rows[0].kind, Kind::Search, "search engine must lead: {rows:#?}");
    assert_eq!(rows[0].subtitle, "Search Google");

    let tab_rows: Vec<_> = rows.iter().filter(|r| r.kind == Kind::Tab).collect();
    assert!(tab_rows.iter().any(|r| r.target == Target::Tab(f.dolomites_open) && r.subtitle == "Personal"));
    assert!(tab_rows.iter().any(|r| r.target == Target::Tab(f.itinerary_open) && r.subtitle == "Work · Italy trip"));
    assert!(tab_rows.iter().any(|r| r.target == Target::Tab(f.hotels_kept) && r.subtitle == "Personal · Kept"));
    assert!(tab_rows.iter().all(|r| !r.title.contains("archived")));

    let bar_text = texts_in(&rt, "bar");
    assert!(!bar_text.iter().any(|t| t == "TOP HIT"), "no redundant TOP HIT heading: {bar_text:?}");
    assert!(bar_text.iter().any(|t| t == "TABS AND KEPT LINKS"), "section heading: {bar_text:?}");
    assert!(bar_text.iter().any(|t| t == "Work · Italy trip"), "folder context label: {bar_text:?}");
    assert!(bar_text.iter().any(|t| t == "Personal · Kept"), "kept context label: {bar_text:?}");
    // Trailing actions appear only on the highlighted row (currently row 0 = Search).
    assert!(bar_text.iter().any(|t| t == "Search"), "Search cue on highlighted top row: {bar_text:?}");
    assert!(!bar_text.iter().any(|t| t == "Switch"), "no Switch cue on unselected tab rows: {bar_text:?}");
    assert!(!bar_text.iter().any(|t| t == "Open"), "no Open cue on unselected kept link rows: {bar_text:?}");

    // Arrow down to Work · Italy trip open tab and press Enter -> switches to Work Space and that tab.
    let itin_idx = rows.iter().position(|r| r.target == Target::Tab(f.itinerary_open)).unwrap();
    for _ in 0..itin_idx {
        press(&mut rt, Key::Down);
    }
    assert!(texts_in(&rt, &format!("result-{itin_idx}")).iter().any(|t| t == "Switch"), "highlighted open tab shows Switch");
    assert!(texts_in(&rt, "bar-foot").iter().any(|t| t == "Switch"), "footer enter verb should be Switch");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.b.active_space, f.work);
    assert_eq!(rt.state.b.current().active, Some(f.itinerary_open));

    // Reopen bar, search "dolomites", select closed kept link "Dolomites hotels" -> row and footer say Open, Enter reopens it in Personal.
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "dolomites");
    let rows2 = rt.state.results();
    let kept_idx = rows2.iter().position(|r| r.target == Target::Tab(f.hotels_kept)).unwrap();
    for _ in 0..kept_idx {
        press(&mut rt, Key::Down);
    }
    assert!(texts_in(&rt, &format!("result-{kept_idx}")).iter().any(|t| t == "Open"), "highlighted closed kept link shows Open");
    assert!(texts_in(&rt, "bar-foot").iter().any(|t| t == "Open"), "footer enter verb should be Open for closed kept link");
    press(&mut rt, Key::Enter);
    assert_eq!(rt.state.b.active_space, f.personal);
    assert_eq!(rt.state.b.current().active, Some(f.hotels_kept));
    assert!(rt.state.b.tab(f.hotels_kept).unwrap().open, "closed kept link reopened");
}

#[test]
fn search_by_space_folder_url_preserves_space_options_and_private_isolation() {
    let mut ids = None;
    let mut rt = runtime_with(
        |s| {
            ids = Some(setup_fixture(s));
        },
        (1320.0, 860.0),
    );
    let f = ids.unwrap();

    // 1. Typing Space name "Work" keeps Search at row 0, Space "Work" at row 1, and Right enters Space options.
    type_text(&mut rt, "Work");
    let rows = rt.state.results();
    assert_eq!(rows[0].kind, Kind::Search);
    assert_eq!(rows[1].target, Target::Space(f.work));
    assert!(texts_in(&rt, "result-1").iter().any(|t| t == "Switch to Space"));
    assert!(rows.iter().any(|r| r.target == Target::Tab(f.itinerary_open)), "tabs in Work also match");
    press(&mut rt, Key::Down);
    press(&mut rt, Key::Right);
    assert_eq!(rt.state.bar.scope, Some(BarScope::Space(f.work)), "Space options preserved");

    // 2. Folder search "Italy trip" finds the foldered tab, while archived folder "Italy archive" returns none.
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "Italy trip");
    let folder_rows = rt.state.results();
    assert_eq!(folder_rows[0].kind, Kind::Search);
    assert!(folder_rows.iter().any(|r| r.target == Target::Tab(f.itinerary_open)));

    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "Italy archive");
    assert!(rt.state.results().iter().all(|r| r.kind != Kind::Tab));

    // 3. URL search "alpenverein" finds Reading tab.
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "alpenverein");
    let url_rows = rt.state.results();
    assert_eq!(url_rows[0].kind, Kind::Search);
    assert!(url_rows.iter().any(|r| r.target == Target::Tab(f.trail_open) && r.subtitle == "Reading"));
    let _ = f.reading;

    // 4. Private isolation: private tab stays isolated from normal search, and normal tabs never appear in Private.
    let priv_tab = {
        let (priv_sp, _) = rt.state.b.open_private("Private");
        let pt = rt.state.b.new_tab(priv_sp, "https://private.example/dolomites").unwrap();
        rt.state.b.tab_mut(pt).unwrap().title = "Dolomites private".into();
        pt
    };
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "dolomites");
    let priv_rows = rt.state.results();
    assert_eq!(priv_rows[0].kind, Kind::Search);
    let priv_tabs: Vec<_> = priv_rows.iter().filter(|r| r.kind == Kind::Tab).collect();
    assert_eq!(priv_tabs.len(), 1);
    assert_eq!(priv_tabs[0].target, Target::Tab(priv_tab));
    assert_eq!(priv_tabs[0].subtitle, "Private");

    // Back in Personal, private tab must not appear.
    let _ = rt.state.b.switch_space(f.personal);
    rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt.frame(1.0 / 60.0);
    type_text(&mut rt, "dolomites");
    assert!(rt.state.results().iter().all(|r| r.target != Target::Tab(priv_tab)));
}
