use super::*;
use proptest::prelude::*;

fn browser() -> Browser {
    let mut b = Browser::default();
    let s = b.active_space;
    for (u, t) in [
        ("https://en.wikipedia.org/wiki/Rust", "Rust (programming language) - Wikipedia"),
        ("https://news.ycombinator.com/", "Hacker News"),
        ("https://github.com/anomalyco/rune", "anomalyco/rune: GPU UI"),
    ] {
        let id = b.new_tab(s, u).unwrap();
        b.tab_mut(id).unwrap().title = t.into();
    }
    b
}

fn src<'a>(b: &'a Browser, h: &'a [HistoryEntry]) -> Sources<'a> {
    Sources { browser: b, history: h, mods: &[], search_template: "https://duckduckgo.com/?q={}", search_name: "DuckDuckGo" }
}

#[test]
fn three_letters_find_the_tab() {
    let b = browser();
    let r = rank("wik", &src(&b, &[]));
    assert_eq!(r[0].kind, Kind::Tab, "{r:#?}");
    assert!(r[0].title.contains("Wikipedia"));
    let r = rank("hack", &src(&b, &[]));
    assert_eq!(r[0].title, "Hacker News");
}

#[test]
fn a_typed_domain_opens_first() {
    let b = browser();
    let r = rank("example.com", &src(&b, &[]));
    assert_eq!(r[0].target, Target::Open("https://example.com".into()));
}

#[test]
fn unmatched_words_search() {
    let b = browser();
    let r = rank("best ramen in lyon", &src(&b, &[]));
    assert_eq!(r[0].kind, Kind::Search);
    assert_eq!(r[0].target, Target::Search("https://duckduckgo.com/?q=best+ramen+in+lyon".into()));
}

#[test]
fn commands_are_found_by_keyword() {
    let b = browser();
    let r = rank("glass", &src(&b, &[]));
    assert!(r.iter().any(|i| i.target == Target::Action(Action::Appearance)), "{r:#?}");
}

#[test]
fn empty_query_lists_recent_tabs_of_space() {
    let mut b = browser();
    let first = b.current().tabs[0];
    let second = b.current().tabs[1];
    b.select_tab(first).unwrap();
    b.select_tab(second).unwrap();
    let r = rank("", &src(&b, &[]));
    // The tab you are on is left out; the one before it comes first.
    assert_eq!(r[0].target, Target::Tab(first));
    assert!(r.iter().all(|i| i.kind == Kind::Tab && i.target != Target::Tab(second)));
}

#[test]
fn open_tabs_are_not_repeated_from_history() {
    let b = browser();
    let h = [HistoryEntry { url: "https://news.ycombinator.com/".into(), title: "Hacker News".into(), visits: 9, last: 1 }];
    let r = rank("hacker", &src(&b, &h));
    assert_eq!(r.iter().filter(|i| i.title == "Hacker News").count(), 1);
}

#[test]
fn a_strong_tab_match_still_offers_search() {
    // Seen live: "arc" matched the Arc tab by prefix and the search row was cut off.
    let mut b = browser();
    let s = b.active_space;
    let id = b.new_tab(s, "https://en.wikipedia.org/wiki/Arc_(web_browser)").unwrap();
    b.tab_mut(id).unwrap().title = "Arc (web browser) - Wikipedia".into();
    let r = rank("arc", &src(&b, &[]));
    assert_eq!(r[0].target, Target::Tab(id), "{r:#?}");
    let at = r.iter().position(|i| i.kind == Kind::Search).expect("a search row");
    // Right after the strong (prefix) matches, before anything weaker.
    let strong = r.iter().take_while(|i| i.score >= WORD).count();
    assert_eq!(at, strong, "search at {at}: {r:#?}");
}

#[test]
fn scattered_letters_do_not_match_commands() {
    // Seen live: "arc" listed Toggle sidebar, Copy page URL, Next space….
    let b = browser();
    let r = rank("arc", &src(&b, &[]));
    for a in [Action::ToggleSidebar, Action::CopyUrl, Action::NextSpace, Action::PrevSpace] {
        assert!(!r.iter().any(|i| i.target == Target::Action(a)), "{a:?} in {r:#?}");
    }
    // Letters strewn across a title: c…y…l in "Copy page URL".
    let r = rank("cyl", &src(&b, &[]));
    assert!(!r.iter().any(|i| i.target == Target::Action(Action::CopyUrl)), "{r:#?}");
}

#[test]
fn punctuation_does_not_break_a_prefix() {
    let b = browser();
    let mods = [ModCommand { id: "look:colour:2".into(), title: "Colour: Green".into(), keywords: "colour".into() }];
    let r = rank("colour green", &Sources { mods: &mods, ..src(&b, &[]) });
    assert_eq!(r[0].target, Target::Mod("look:colour:2".into()), "{r:#?}");
    assert_eq!(r[0].subtitle, "Appearance");
    assert_eq!(r[1].kind, Kind::Search, "search right after the strong match");
}

proptest! {
    /// A prefix match (of the text or of one of its words) always ranks above a match that is
    /// only a scattered subsequence.
    #[test]
    fn prefix_beats_fuzzy(word in "[a-z]{3,8}", pad in "[a-z]{0,6}", other in "[a-z ]{0,10}") {
        let q = &word[..3];
        let prefix_text = format!("{other} {word}{pad}");
        // '0' is never a query letter, so the query is a true scattered subsequence here.
        let fuzzy_text: String = q.chars().flat_map(|c| [c, '0']).collect::<String>() + &pad;
        let (p, _) = score(q, &prefix_text).unwrap();
        if let Some((f, _)) = score(q, &fuzzy_text) {
            prop_assert!(p > f, "prefix {p} <= fuzzy {f} for {q:?} in {prefix_text:?} vs {fuzzy_text:?}");
        }
    }

    /// Every hit index points at a character equal to a query letter, in order.
    #[test]
    fn hits_point_at_query_letters(q in "[a-c]{1,4}", t in "[a-d ]{0,20}") {
        if let Some((_, hits)) = score(&q, &t) {
            let tc: Vec<char> = t.to_lowercase().chars().collect();
            let qc: Vec<char> = q.chars().collect();
            prop_assert_eq!(hits.len(), qc.len());
            for (h, c) in hits.iter().zip(qc.iter()) {
                prop_assert_eq!(tc[*h], *c);
            }
            prop_assert!(hits.windows(2).all(|w| w[0] < w[1]));
        }
    }
}

#[test]
fn typing_an_open_tabs_address_switches_to_it() {
    let b = browser();
    let r = rank("news.ycombinator.com", &src(&b, &[]));
    assert_eq!(r[0].kind, Kind::Tab, "{r:#?}");
    assert_eq!(r[0].title, "Hacker News");
    assert_eq!(r[1].target, Target::Open("https://news.ycombinator.com".into()));
    assert_eq!(r.iter().filter(|i| i.title == "Hacker News").count(), 1, "the tab is listed once");
}

#[test]
fn letters_scattered_across_a_url_do_not_match_a_tab() {
    let b = browser();
    // d, a, r, k appear in order in "en.wikipedia.org/wiki/Rust" only as scattered letters.
    let r = rank("dark", &src(&b, &[]));
    assert!(r.iter().all(|i| i.kind != Kind::Tab), "{r:#?}");
}

#[test]
fn a_whole_keyword_finds_its_command_before_searching() {
    let b = browser();
    let r = rank("settings", &src(&b, &[]));
    assert_eq!(r[0].target, Target::Action(Action::Settings), "{r:#?}");
    assert_eq!(r[1].target, Target::Action(Action::OpenConfig), "{r:#?}");
    assert_eq!(r[2].kind, Kind::Search);
    let r = rank("toml", &src(&b, &[]));
    assert_eq!(r[0].target, Target::Action(Action::OpenConfig), "{r:#?}");
    assert_eq!(r[1].kind, Kind::Search);
}

#[test]
fn deleting_a_space_needs_the_whole_word() {
    let b = browser();
    for q in ["del", "dele", "space"] {
        assert!(rank(q, &src(&b, &[])).iter().all(|i| i.target != Target::Action(Action::DeleteSpace)), "{q}");
    }
    assert!(rank("delete", &src(&b, &[])).iter().any(|i| i.target == Target::Action(Action::DeleteSpace)));
}

#[test]
fn the_words_for_chromiums_own_pages_find_them() {
    let b = browser();
    for (q, a) in [
        ("history", Action::History),
        ("downloads", Action::Downloads),
        ("passwords", Action::ChromiumSettings),
        ("quit", Action::Quit),
        ("print", Action::Print),
        ("devtools", Action::DevTools),
        ("zoom in", Action::ZoomIn),
    ] {
        let r = rank(q, &src(&b, &[]));
        assert_eq!(r[0].target, Target::Action(a), "{q}: {r:#?}");
    }
}

#[test]
fn a_colours_name_finds_the_colour_not_a_keyword() {
    let b = browser();
    let colours = [ModCommand { id: "look:colour:3".into(), title: "Colour: Sand".into(), keywords: "light".into() }];
    let r = rank("sand", &Sources { mods: &colours, ..src(&b, &[]) });
    assert_eq!(r[0].title, "Colour: Sand", "{r:#?}");
    assert_eq!(r[0].subtitle, "Appearance");
}
