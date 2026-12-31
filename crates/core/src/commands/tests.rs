use super::*;
use proptest::prelude::*;

/// When the queries here are typed.
const NOW: u64 = 1_797_000_000;
const DAY: u64 = 86_400;

fn pick(q: &str, url: &str, days: u64) -> Pick {
    Pick { typed: picks::typed(q), page: session::page_key(url).into(), at: NOW - days * DAY }
}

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
    Sources { browser: b, history: h, now: NOW, picks: &[], mods: &[], search_template: "https://duckduckgo.com/?q={}", search_name: "DuckDuckGo", preview_pdfs: true }
}

#[test]
fn three_letters_find_the_tab() {
    let b = browser();
    let r = rank("wik", &src(&b, &[]));
    assert_eq!(r[0].kind, Kind::Search, "search engine leads for plain queries: {r:#?}");
    assert_eq!(r[1].kind, Kind::Tab, "{r:#?}");
    assert!(r[1].title.contains("Wikipedia"));
    let r = rank("hack", &src(&b, &[]));
    assert_eq!(r[0].kind, Kind::Search, "{r:#?}");
    assert_eq!(r[1].title, "Hacker News");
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
    // Search engine leads for plain queries; matching open tabs sit right below it.
    let mut b = browser();
    let s = b.active_space;
    let id = b.new_tab(s, "https://en.wikipedia.org/wiki/Arc_(web_browser)").unwrap();
    b.tab_mut(id).unwrap().title = "Arc (web browser) - Wikipedia".into();
    let r = rank("arc", &src(&b, &[]));
    assert_eq!(r[0].kind, Kind::Search, "{r:#?}");
    assert_eq!(r[1].target, Target::Tab(id), "{r:#?}");
}

#[test]
fn scattered_letters_do_not_match_commands() {
    // Seen live: "arc" listed Toggle sidebar, Copy page URL, Next Space….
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
fn local_pdf_row_respects_preview_pdfs_toggle_and_shows_parent_folder() {
    let b = Browser::new("Personal");
    let on = rank("/Users/me/Documents/Q4 Report.pdf", &src(&b, &[]));
    assert_eq!(on[0].title, "Q4 Report.pdf");
    assert_eq!(on[0].subtitle, "Preview PDF · Documents");

    let off_src = Sources { preview_pdfs: false, ..src(&b, &[]) };
    let off = rank("/Users/me/Documents/Q4 Report.pdf", &off_src);
    assert_eq!(off[0].title, "Q4 Report.pdf");
    assert_eq!(off[0].subtitle, "Open file · Documents");
}

#[test]
fn typing_an_open_tabs_address_offers_open_first_then_switch() {
    let b = browser();
    let r = rank("news.ycombinator.com", &src(&b, &[]));
    assert_eq!(r[0].kind, Kind::Open, "{r:#?}");
    assert_eq!(r[0].target, Target::Open("https://news.ycombinator.com".into()));
    assert_eq!(r[0].subtitle, "Open in a new tab");
    assert_eq!(r[1].kind, Kind::Tab, "{r:#?}");
    assert_eq!(r[1].title, "Hacker News");
    assert_eq!(r[1].subtitle, "Personal");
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
    assert_eq!(r[1].kind, Kind::Search);
    // Chromium's is named for what it is, under Lointain's own.
    assert_eq!(r[2].target, Target::Action(Action::ChromiumSettings), "{r:#?}");
    assert_eq!(r[3].target, Target::Action(Action::OpenConfig), "{r:#?}");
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
        ("passwords", Action::SavedPasswords),
        ("chromium settings", Action::ChromiumSettings),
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

#[test]
fn search_position_table_of_realistic_inputs() {
    let mut b = browser();
    let s = b.active_space;
    let rust_async_tab = b.new_tab(s, "https://rust-lang.github.io/async-book/").unwrap();
    b.tab_mut(rust_async_tab).unwrap().title = "Rust async book — Asynchronous Programming".into();
    let history = [
        HistoryEntry { url: "https://rust-lang.org/".into(), title: "Rust Programming Language".into(), visits: 12, last: 50 },
        HistoryEntry { url: "https://tokio.rs/tokio/tutorial".into(), title: "Rust async tutorial — Tokio".into(), visits: 8, last: 60 },
        HistoryEntry { url: "https://docs.python.org/3/".into(), title: "Python 3 Documentation".into(), visits: 10, last: 40 },
    ];
    let mods = [ModCommand { id: "look:colour:2".into(), title: "Colour: Green".into(), keywords: "colour".into() }];
    let sources = Sources { mods: &mods, ..src(&b, &history) };

    // (input, expected top kind, expected search index (None for URLs))
    let cases: &[(&str, Kind, Option<usize>)] = &[
        // Multi-word searches go FIRST even when tabs/history start with the same words.
        ("rust async", Kind::Search, Some(0)),
        ("rust programming", Kind::Search, Some(0)),
        ("best ramen in lyon", Kind::Search, Some(0)),
        ("how to write a parser", Kind::Search, Some(0)),
        ("open source browser", Kind::Search, Some(0)),
        ("history of rome", Kind::Search, Some(0)),
        ("new york times", Kind::Search, Some(0)),
        // No strong match (fuzzy-only or none): search goes FIRST.
        ("xyzzy", Kind::Search, Some(0)),
        ("rwk", Kind::Search, Some(0)),
        // Single word starting an open tab or history entry: search leads, matches sit below.
        ("rust", Kind::Search, Some(0)),
        ("hack", Kind::Search, Some(0)),
        ("wik", Kind::Search, Some(0)),
        ("python", Kind::Search, Some(0)),
        // Single word starting a command: command stays first, search is second.
        ("reload", Kind::Command, Some(1)),
        ("tab", Kind::Command, Some(1)),
        ("downloads", Kind::Command, Some(1)),
        // Explicit multi-word commands still stay first, with search second.
        ("zoom in", Kind::Command, Some(1)),
        ("colour green", Kind::Command, Some(1)),
        ("developer tools", Kind::Command, Some(1)),
        // URLs open first (no forced switch even when already open).
        ("example.com", Kind::Open, None),
        ("news.ycombinator.com", Kind::Open, None),
        ("localhost:3000", Kind::Open, None),
    ];

    for &(query, top_kind, search_idx) in cases {
        let r = rank(query, &sources);
        assert_eq!(r[0].kind, top_kind, "query {query:?}: expected top {top_kind:?}, got {r:#?}");
        let actual_search = r.iter().position(|i| i.kind == Kind::Search);
        assert_eq!(actual_search, search_idx, "query {query:?}: expected search at {search_idx:?}, got {actual_search:?} in {r:#?}");
    }
}

#[test]
fn inline_completion_completes_the_visited_host_in_use() {
    let history = vec![
        HistoryEntry { url: "https://github.com/anomalyco/rune".into(), title: "rune".into(), visits: 6, last: 50 },
        HistoryEntry { url: "https://www.github.com/rust-lang/rust".into(), title: "rust".into(), visits: 4, last: 60 },
        HistoryEntry { url: "https://gist.github.com/foo".into(), title: "gist".into(), visits: 1, last: 65 },
        HistoryEntry { url: "https://gitlab.com/org/repo".into(), title: "gitlab".into(), visits: 2, last: 40 },
        HistoryEntry { url: "http://intranet.local/docs".into(), title: "intranet".into(), visits: 3, last: 55 },
        HistoryEntry { url: "chrome://settings".into(), title: "Settings".into(), visits: 20, last: 70 },
    ];

    // Basic prefix completion: github.com aggregates visits (6+4=10) and beats gist (1) and gitlab (2).
    let c = inline_completion("gi", &history, 70).expect("completes github.com");
    assert_eq!(c, Completion { host: "github.com".into(), suffix: "thub.com".into(), url: "https://github.com".into() });

    // Case-insensitive match preserves lowercase host/url and right suffix.
    let c = inline_completion("Gi", &history, 70).expect("case-insensitive");
    assert_eq!(c.suffix, "thub.com");
    assert_eq!(c.url, "https://github.com");

    // More specific prefix picks gitlab.com.
    let c = inline_completion("gitl", &history, 70).expect("completes gitlab.com");
    assert_eq!(c, Completion { host: "gitlab.com".into(), suffix: "ab.com".into(), url: "https://gitlab.com".into() });

    // HTTP-only host keeps http://.
    let c = inline_completion("intra", &history, 70).expect("completes intranet.local");
    assert_eq!(c.url, "http://intranet.local");

    // Never completes in the middle of a host.
    assert_eq!(inline_completion("hub", &history, 70), None);
    assert_eq!(inline_completion("lab", &history, 70), None);
    assert_eq!(inline_completion("com", &history, 70), None);

    // Never completes with any space or empty query.
    assert_eq!(inline_completion("", &history, 70), None);
    assert_eq!(inline_completion(" ", &history, 70), None);
    assert_eq!(inline_completion("gi ", &history, 70), None);
    assert_eq!(inline_completion(" gi", &history, 70), None);
    assert_eq!(inline_completion("git hub", &history, 70), None);

    // Never completes exact host (nothing left to complete) or non-http(s) schemes.
    assert_eq!(inline_completion("github.com", &history, 70), None);
    assert_eq!(inline_completion("chr", &history, 70), None);

    // A host in use passes one left long ago, however often that was visited.
    let left = vec![
        HistoryEntry { url: "https://alpha.example/".into(), title: "A".into(), visits: 50, last: NOW - 300 * DAY },
        HistoryEntry { url: "https://alps.example/".into(), title: "B".into(), visits: 6, last: NOW - DAY },
    ];
    assert_eq!(inline_completion("alp", &left, NOW).unwrap().host, "alps.example");
    // Seen while the clock was years ahead: no reason to come first for years.
    let ahead = [HistoryEntry { last: NOW + 900 * DAY, ..left[0].clone() }, left[1].clone()];
    assert_eq!(inline_completion("alp", &ahead, NOW).unwrap().host, "alps.example");
}

#[test]
fn suggestions_insert_under_search_row_and_never_replace_top() {
    let b = browser();
    let tpl = "https://duckduckgo.com/?q={}";
    // Multi-word search: search is row 0, suggestions go to rows 1..
    let mut items = rank("rust async", &src(&b, &[]));
    assert_eq!(items[0].kind, Kind::Search);
    insert_suggestions(&mut items, &["rust async".into(), "rust async trait".into(), "rust async await".into()], tpl, "DuckDuckGo");
    assert_eq!(items[0].title, "rust async", "top row never replaced");
    assert_eq!(items[1].title, "rust async trait");
    assert_eq!(items[1].target, Target::Search("https://duckduckgo.com/?q=rust+async+trait".into()));
    assert_eq!(items[2].title, "rust async await");

    // Single-word tab query: search is row 0, suggestions insert directly beneath it, never replacing row 0.
    let mut items = rank("wik", &src(&b, &[]));
    assert_eq!(items[0].kind, Kind::Search);
    assert_eq!(items[1].kind, Kind::Tab);
    let top_target = items[0].target.clone();
    insert_suggestions(&mut items, &["wikipedia".into(), "wik".into(), "wiktionary".into()], tpl, "DuckDuckGo");
    assert_eq!(items[0].target, top_target, "top search row never replaced");
    assert_eq!(items[0].title, "wik");
    assert_eq!(items[1].title, "wikipedia");
    assert_eq!(items[2].title, "wiktionary");
    assert!(items.iter().any(|i| i.kind == Kind::Tab && i.title.contains("Wikipedia")));
    assert!(items.len() <= 9);

    // URL query: no search row, suggestions do nothing.
    let mut items = rank("example.com", &src(&b, &[]));
    let before = items.clone();
    insert_suggestions(&mut items, &["example.com login".into()], tpl, "DuckDuckGo");
    assert_eq!(items, before);
}

fn row(kind: Kind, title: &str) -> Item {
    Item { kind, title: title.into(), subtitle: String::new(), target: Target::Open(title.into()), score: 0, hits: vec![] }
}

#[test]
fn grouping_keeps_the_top_row_first_and_each_kind_in_rank_order() {
    let items = vec![
        row(Kind::Tab, "t1"),
        row(Kind::Command, "c1"),
        row(Kind::Search, "s1"),
        row(Kind::Command, "c2"),
        row(Kind::Tab, "t2"),
        row(Kind::History, "h1"),
    ];
    let titles: Vec<String> = group_by_kind(items.clone(), false).into_iter().map(|i| i.title).collect();
    assert_eq!(titles, ["t1", "t2", "c1", "c2", "s1", "h1"]);
    // With a top hit, the second-ranked kind stays right under it.
    let items = vec![row(Kind::Tab, "t1"), row(Kind::Search, "s1"), row(Kind::Tab, "t2"), row(Kind::Command, "c1")];
    let titles: Vec<String> = group_by_kind(items, true).into_iter().map(|i| i.title).collect();
    assert_eq!(titles, ["t1", "s1", "t2", "c1"]);
}

proptest! {
    /// Grouping only reorders: same rows, the first stays first, each kind is one run.
    #[test]
    fn grouping_is_a_reordering_into_runs(kinds in proptest::collection::vec(0usize..6, 0..20), top_hit in any::<bool>()) {
        let all = [Kind::Tab, Kind::Open, Kind::Search, Kind::History, Kind::Command, Kind::Space];
        let items: Vec<Item> = kinds.iter().enumerate().map(|(i, k)| row(all[*k], &i.to_string())).collect();
        let out = group_by_kind(items.clone(), top_hit);
        prop_assert_eq!(out.len(), items.len());
        prop_assert_eq!(out.first().map(|i| &i.title), items.first().map(|i| &i.title));
        let mut seen: Vec<Kind> = vec![];
        let grouped = if top_hit && !out.is_empty() { &out[1..] } else { &out[..] };
        for w in grouped.windows(2) {
            if w[0].kind != w[1].kind {
                seen.push(w[0].kind);
                prop_assert!(!seen.contains(&w[1].kind), "a kind split in two runs");
            }
        }
        for k in all {
            let a: Vec<_> = items.iter().filter(|i| i.kind == k).map(|i| &i.title).collect();
            let b: Vec<_> = out.iter().filter(|i| i.kind == k).map(|i| &i.title).collect();
            prop_assert_eq!(a, b);
        }
    }
}

proptest! {
    /// `score`'s early reject drops only texts `score_full` would not match: the two agree on
    /// every query and text, including capitals, punctuation, spaces and non-ASCII letters.
    #[test]
    fn score_skips_only_what_cannot_match(
        query in "[a-cA-C1: #.ΣσéÉ-]{0,6}",
        text in "[a-dA-D12: #.ΣσςéÉİ-]{0,24}",
    ) {
        prop_assert_eq!(score(&query, &text), score_full(&query, &text));
    }
}

#[test]
fn score_skips_only_what_cannot_match_on_real_titles() {
    for (q, t) in [("theme moss", "Theme: Moss"), ("set", "Settings"), ("hn", "Hacker News"), ("rust", "Rust (programming language)"), ("zzz", "Settings"), ("#c0", "colour #c0ffee")]
        .into_iter()
        // Non-ASCII text whose lowercase holds ASCII letters (U+0130, the Kelvin sign) is never skipped.
        .chain([("istanbul", "\u{130}stanbul travel"), ("ist", "www.\u{130}stanbul.example"), ("kelvin", "\u{212A}elvin scale")])
    {
        assert_eq!(score(q, t), score_full(q, t), "{q:?} in {t:?}");
        assert!(t.is_ascii() || score(q, t).is_some(), "{q:?} in {t:?}");
    }
    assert_eq!(score("zzz", "Settings"), None);
}

#[test]
fn exact_space_name_defaults_to_real_configured_search_and_survives_suggestions() {
    let mut b = browser();
    let work = b.new_space("Work");
    let _ = b.switch_space(b.spaces[0].id);
    // Add a tab, history entry, and command matching "work" so the exact Space must still sit at row 1.
    let sp = b.active_space;
    let t = b.new_tab(sp, "https://work.example.com/notes").unwrap();
    b.tab_mut(t).unwrap().title = "Work notes".into();
    let history = [HistoryEntry {
        url: "https://workday.example/login".into(),
        title: "Workday".into(),
        visits: 40,
        last: 100,
    }];
    let mods = [ModCommand {
        id: format!("move-tab:{}", work.0),
        title: "Move tab to Work".into(),
        keywords: "move tab space".into(),
    }];
    let custom_src = Sources {
        browser: &b,
        history: &history,
        now: NOW,
        picks: &[],
        mods: &mods,
        search_template: "https://kagi.example/search?q={}",
        search_name: "Kagi Custom",
        preview_pdfs: true,
    };

    let mut items = rank("Work", &custom_src);
    assert_eq!(items[0].kind, Kind::Search, "exact Space name must default to Web Search: {items:#?}");
    assert_eq!(items[0].title, "Work");
    assert_eq!(items[0].subtitle, "Search Kagi Custom");
    assert_eq!(items[0].target, Target::Search("https://kagi.example/search?q=Work".into()));
    assert_eq!(items[1].kind, Kind::Space, "exact matching Space must be row 1: {items:#?}");
    assert_eq!(items[1].target, Target::Space(work));

    // Arriving suggestions must insert AFTER the exact Space match so row 0 stays Web Search
    // and row 1 stays the exact matching Space.
    insert_suggestions(
        &mut items,
        &["work from home".into(), "workout".into(), "workday".into()],
        custom_src.search_template,
        custom_src.search_name,
    );
    let grouped = group_by_kind(items, true);
    assert_eq!(grouped[0].target, Target::Search("https://kagi.example/search?q=Work".into()));
    assert_eq!(grouped[1].target, Target::Space(work));
    assert_eq!(grouped[2].kind, Kind::Search);
    assert_eq!(grouped[2].title, "work from home");
    assert_eq!(grouped[2].target, Target::Search("https://kagi.example/search?q=work+from+home".into()));
}

#[test]
fn open_page_deduplicates_normalized_history_urls() {
    let mut b = Browser::default();
    let sp = b.active_space;
    let t = b.new_tab(sp, "https://www.example.com/guide/").unwrap();
    b.tab_mut(t).unwrap().title = "Guide".into();
    let history = [
        HistoryEntry { url: "https://example.com/guide".into(), title: "Guide".into(), visits: 25, last: 50 },
        HistoryEntry { url: "https://example.com/other".into(), title: "Guide Other".into(), visits: 5, last: 40 },
        HistoryEntry { url: "https://example.com/Guide".into(), title: "Guide".into(), visits: 5, last: 40 },
    ];
    let r = rank("guide", &src(&b, &history));
    let urls: Vec<_> = r
        .iter()
        .filter_map(|it| match &it.target {
            Target::Tab(id) => Some(("tab", b.tab(*id).unwrap().url.as_str())),
            Target::Open(u) => Some(("hist", u.as_str())),
            _ => None,
        })
        .collect();
    assert!(urls.iter().any(|(k, _)| *k == "tab"), "open tab present: {urls:?}");
    assert!(urls.contains(&("hist", "https://example.com/Guide")), "case-sensitive path must survive: {urls:?}");
    assert!(
        !urls.iter().any(|(k, u)| *k == "hist" && *u == "https://example.com/guide"),
        "normalized duplicate history entry must be deduplicated: {urls:?}"
    );
    assert!(
        urls.iter().any(|(k, u)| *k == "hist" && *u == "https://example.com/other"),
        "distinct history entry stays visible: {urls:?}"
    );
}

#[test]
fn tab_and_kept_link_search_matches_title_space_folder_url_and_isolates_private_and_archived() {
    use crate::model::Section;

    let mut b = Browser::new("Personal");
    let personal = b.active_space;
    let work = b.new_space("Work");
    let reading = b.new_space("Reading");
    let archived_sp = b.new_space("ArchivedTrip");

    // Personal: open regular tab + closed kept link
    let dolomites_tab = b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
    b.tab_mut(dolomites_tab).unwrap().title = "The Dolomites".into();

    let hotels_kept = b.new_tab(personal, "https://booking.com/dolomites-hotels").unwrap();
    b.tab_mut(hotels_kept).unwrap().title = "Dolomites hotels".into();
    b.keep_tab(hotels_kept).unwrap();
    b.close_page(hotels_kept).unwrap();

    // Reading: open regular tab
    let trail_tab = b.new_tab(reading, "https://alpenverein.it/trail-conditions").unwrap();
    b.tab_mut(trail_tab).unwrap().title = "Trail conditions".into();

    // Work: folder "Italy trip" with open kept tab + closed kept link
    let _ = b.switch_space(work);
    let itin_tab = b.new_tab(work, "https://notion.so/dolomites-itinerary").unwrap();
    b.tab_mut(itin_tab).unwrap().title = "Dolomites itinerary".into();

    let map_kept = b.new_tab(work, "https://komoot.com/seceda-map").unwrap();
    b.tab_mut(map_kept).unwrap().title = "Seceda trail map".into();
    b.create_folder(work, "Italy trip", Section::Kept, &[itin_tab, map_kept]).unwrap();
    b.close_page(map_kept).unwrap();

    // Archived space with folder and kept link (must stay completely isolated)
    let _ = b.switch_space(archived_sp);
    let arch_tab = b.new_tab(archived_sp, "https://archived.example/dolomites-secret").unwrap();
    b.tab_mut(arch_tab).unwrap().title = "Dolomites archived guide".into();
    b.create_folder(archived_sp, "Secret Vault", Section::Kept, &[arch_tab]).unwrap();
    let _ = b.switch_space(personal);
    b.archive_space(archived_sp, 100).unwrap();

    // Private space with a tab (must stay completely isolated)
    let (priv_sp, _) = b.open_private("Private");
    let priv_tab = b.new_tab(priv_sp, "https://private.example/dolomites-stealth").unwrap();
    b.tab_mut(priv_tab).unwrap().title = "Dolomites private note".into();
    let _ = b.switch_space(personal);

    // 1. Title search: Search engine leads, matching tabs & kept links follow with context labels.
    let r = rank("dolomites", &src(&b, &[]));
    assert_eq!(r[0].kind, Kind::Search);
    assert_eq!(r[0].subtitle, "Search DuckDuckGo");
    let tab_rows: Vec<_> = r.iter().filter(|i| i.kind == Kind::Tab).collect();
    assert!(tab_rows.iter().any(|i| i.target == Target::Tab(dolomites_tab) && i.subtitle == "Personal"), "{tab_rows:#?}");
    assert!(tab_rows.iter().any(|i| i.target == Target::Tab(itin_tab) && i.subtitle == "Work · Italy trip"), "{tab_rows:#?}");
    assert!(tab_rows.iter().any(|i| i.target == Target::Tab(hotels_kept) && i.subtitle == "Personal · Kept"), "{tab_rows:#?}");
    assert!(tab_rows.iter().all(|i| i.target != Target::Tab(priv_tab)), "private tab must never leak");
    assert!(tab_rows.iter().all(|i| !i.title.contains("archived")), "archived tab must never leak");

    // 2. Folder search: "Italy trip" finds both open and closed kept items in that folder.
    let r_folder = rank("Italy trip", &src(&b, &[]));
    assert_eq!(r_folder[0].kind, Kind::Search);
    assert!(r_folder.iter().any(|i| i.target == Target::Tab(itin_tab) && i.subtitle == "Work · Italy trip"), "{r_folder:#?}");
    assert!(r_folder.iter().any(|i| i.target == Target::Tab(map_kept) && i.subtitle == "Work · Italy trip · Kept"), "{r_folder:#?}");

    // 3. Space search: "Reading" puts Search first, exact Space "Reading" at row 1 (preserving Space options), and its tab below.
    let r_space = rank("Reading", &src(&b, &[]));
    assert_eq!(r_space[0].kind, Kind::Search);
    assert_eq!(r_space[1].target, Target::Space(reading), "exact Space stays at row 1: {r_space:#?}");
    assert!(r_space.iter().any(|i| i.target == Target::Tab(trail_tab) && i.subtitle == "Reading"), "{r_space:#?}");

    // 4. URL search: "alpenverein" finds the Reading tab by host.
    let r_url = rank("alpenverein", &src(&b, &[]));
    assert_eq!(r_url[0].kind, Kind::Search);
    assert!(r_url.iter().any(|i| i.target == Target::Tab(trail_tab)), "{r_url:#?}");

    // 5. Multi-word cross-field search: "work italy" and "personal kept".
    let r_multi = rank("work italy", &src(&b, &[]));
    assert_eq!(r_multi[0].kind, Kind::Search);
    assert!(r_multi.iter().any(|i| i.target == Target::Tab(itin_tab)), "{r_multi:#?}");
    let r_kept = rank("personal kept", &src(&b, &[]));
    assert_eq!(r_kept[0].kind, Kind::Search);
    assert!(r_kept.iter().any(|i| i.target == Target::Tab(hotels_kept)), "{r_kept:#?}");

    // 6. Archived folder and URL queries return zero tabs.
    assert!(rank("Secret Vault", &src(&b, &[])).iter().all(|i| i.kind != Kind::Tab));
    assert!(rank("archived.example", &src(&b, &[])).iter().all(|i| i.kind != Kind::Tab));

    // 7. Inside Private: only private tabs match; normal tabs/folders/kept links stay isolated.
    let _ = b.switch_space(priv_sp);
    let r_priv = rank("dolomites", &src(&b, &[]));
    assert_eq!(r_priv[0].kind, Kind::Search);
    let priv_tabs: Vec<_> = r_priv.iter().filter(|i| i.kind == Kind::Tab).collect();
    assert_eq!(priv_tabs.len(), 1, "only private tab should appear: {priv_tabs:#?}");
    assert_eq!(priv_tabs[0].target, Target::Tab(priv_tab));
    assert_eq!(priv_tabs[0].subtitle, "Private");
    assert!(rank("Italy trip", &src(&b, &[])).iter().all(|i| i.kind != Kind::Tab));
}

/// 200 tabs and `pages` pages of history: the time of one ranking, averaged over a few queries.
fn us_per_query(pages: usize) -> f64 {
    let mut b = Browser::new("Personal");
    let spaces = [b.active_space, b.new_space("Work"), b.new_space("Research")];
    for i in 0..200 {
        let sp = spaces[i % spaces.len()];
        let id = b.new_tab(sp, &format!("https://docs.example{}.org/guide/section-{i}/index.html", i % 25)).unwrap();
        b.tab_mut(id).unwrap().title = format!("Engineering Guide #{i} — Rust Performance & Architecture");
    }
    let history: Vec<HistoryEntry> = (0..pages)
        .map(|i| HistoryEntry {
            url: format!("https://www.site{}.example.com/articles/post-{i}/", i % 100),
            title: format!("Article {i}: Deep Dive into Browser Internals and Layout"),
            visits: (i % 40) as u32 + 1,
            last: 1_700_000_000 + i as u64,
        })
        .collect();
    // A year of picks, or so.
    let picks: Vec<_> = (0..2000).map(|i| pick(["rust", "lay", "deep", "a", "site42"][i % 5], &history[i].url, 0)).collect();
    let s = Sources { now: 1_700_000_000, picks: &picks, ..src(&b, &history) };
    if let Ok(q) = std::env::var("LOINTAIN_RANK_QUERY") {
        // One query a hundred times, to count the instructions it takes.
        (0..100).for_each(|_| drop(std::hint::black_box(rank(&q, &s))));
        return 0.0;
    }
    let queries = ["rust", "layout", "site42", "eng", "guide 120", "settings", "zzz_no_match"];
    let extra = ["a", "e", "layout browser", "deep site42 dive"];
    let time = |queries: &[&str], iters: usize| {
        let start = std::time::Instant::now();
        for _ in 0..iters {
            for q in queries {
                let _ = std::hint::black_box(rank(q, &s));
            }
        }
        start.elapsed().as_secs_f64() * 1e6 / (iters * queries.len()) as f64
    };
    // Warm up
    time(&queries, 1);
    let us = time(&queries, 50);
    eprintln!("commands::rank (200 tabs + {pages} history): {us:.1} us/query; {}", extra.map(|q| format!("{q:?} {:.0}", time(&[q], 20))).join(", "));
    assert!(!rank("rust", &s).is_empty());
    us
}

#[test]
fn rank_perf_200_tabs_2000_history() {
    let budget: f64 = std::env::var("LOINTAIN_PERF_RANK_US").ok().and_then(|v| v.parse().ok()).unwrap_or(650.0);
    let us = us_per_query(2000);
    assert!(us < budget, "commands::rank took {us:.1} us/query (budget {budget:.0} us)");
}

/// By hand: a full list. `cargo test --release -p lointain-core rank_perf_full -- --ignored --nocapture`
#[test]
#[ignore = "prints a time"]
fn rank_perf_full_list() {
    us_per_query(5000);
}

/// The history rows `rank` keeps are the ones a plain loop keeps: score every row (title with
/// its highlights, else the address 40 lower, the address on a tie), drop pages already open
/// (host case folded), sort by match, use and picks, then visits, then title, and give the places the
/// matches alone earn to the pages in that order. Only the first rows survive the bar's cut, so
/// `rank` may stop early; what it shows must be this list's prefix, highlights included.
#[test]
fn rank_history_rows_match_the_plain_full_sort() {
    // Scoring as it was before the ASCII fast reject: ASCII text on the byte path, the rest
    // lowercased in full.
    fn plain_score(pq: &PreparedQuery, text: &str, need_hits: bool) -> Option<(i64, Vec<usize>)> {
        if pq.is_empty() {
            return Some((0, vec![]));
        }
        if pq.is_ascii && text.is_ascii() { score_ascii(pq, text.as_bytes(), need_hits) } else { score_unicode(pq, text, need_hits) }
    }
    fn key(raw: &str) -> (&str, String, &str) {
        let (scheme, rest) = raw.split_once("://").unwrap_or(("", raw));
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let host = url::strip_www_ci(&rest[..end]).to_ascii_lowercase();
        let path = &rest[end..];
        (scheme, host, if path.contains(['?', '#']) { path } else { path.trim_end_matches('/') })
    }
    fn plain(q: &str, b: &Browser, history: &[HistoryEntry], picks: &[Pick]) -> Vec<(i64, String, String, Vec<usize>)> {
        let pq = PreparedQuery::new(q.trim());
        let open: std::collections::HashSet<_> = same_side(b).map(|t| key(&t.url)).collect();
        let mut out = Vec::new();
        let mut places = Vec::new();
        for h in history {
            if open.contains(&key(&h.url)) {
                continue;
            }
            let disp = url::display(&h.url);
            let title_str = if h.title.is_empty() { disp.as_str() } else { h.title.as_str() };
            let best = [plain_score(&pq, title_str, true), plain_score(&pq, &disp, false).map(|(s, _)| (s - 40, vec![]))]
                .into_iter()
                .flatten()
                .filter(|(s, _)| pq.dense(*s))
                .max_by_key(|(s, _)| *s);
            if let Some((s, hits)) = best {
                places.push(s);
                let learned = picks::learned(q, picks, NOW).get(session::page_key(&h.url)).copied().unwrap_or(0);
                let order = page_match(s) + habit_points(habit(h, NOW)) + learned;
                out.push((order, h.visits, title_str.to_string(), disp, hits));
            }
        }
        out.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)).then(a.2.cmp(&b.2)));
        places.sort_by_key(|p| std::cmp::Reverse(*p));
        places.into_iter().zip(out).map(|(place, (_, _, title, disp, hits))| (place, title, disp, hits)).collect()
    }

    let mut b = Browser::new("Personal");
    let sp = b.active_space;
    // Open: the same page as a history row, but with the host's case changed.
    b.new_tab(sp, "https://Docs.Example.org/guide").unwrap();
    let entry = |url: &str, title: &str, visits: u32| HistoryEntry { url: url.into(), title: title.into(), visits, last: NOW - url.len() as u64 * DAY };
    let mut history = vec![
        entry("https://docs.example.org/guide/", "Guide to docs", 9),
        // Title 40 characters longer than the address ("rust.example/x"): the two scores tie.
        entry("https://rust.example/x", &format!("Rust tie {}", "x".repeat(14 + 40 - 9)), 1),
        entry("https://www.İstanbul.example/", "İstanbul travel", 2),
        entry("https://kelvin.example/", "\u{212A}elvin scale", 2),
        entry("https://example.com/Path?Q=1", "", 3),
        entry("https://example.com/path?q=1", "", 3),
    ];
    for i in 0..40 {
        history.push(entry(&format!("https://site{}.example.com/post-{i}/", i % 7), &format!("Post {i}: guide notes"), (i % 5) as u32));
    }
    for q in ["guide", "rust", "ist", "istanbul", "travel", "kel", "kelvin", "path", "post 1", "site3", "notes", "docs", "q=1", "xyz"] {
        // One of the last, and least visited.
        let picks: Vec<_> = (0..4).map(|i| pick(q, "https://site0.example.com/post-35/", i)).collect();
        let r = rank(q, &Sources { picks: &picks, ..src(&b, &history) });
        let shown: Vec<_> = r.iter().filter(|i| i.kind == Kind::History).map(|i| (i.score, i.title.clone(), i.subtitle.clone(), i.hits.clone())).collect();
        let want = plain(q, &b, &history, &picks);
        assert!(shown.len() <= want.len(), "{q:?}: {shown:#?} vs {want:#?}");
        assert_eq!(shown, want[..shown.len()], "{q:?}");
        // With no tab, command or space matching, the bar fills with history.
        if !want.is_empty() && r.iter().all(|i| matches!(i.kind, Kind::History | Kind::Search)) {
            assert_eq!(shown.len(), want.len().min(r.len() - r.iter().filter(|i| i.kind == Kind::Search).count()), "{q:?}");
        }
    }
}

/// A page picked again and again is listed even when nine pages in daily use match better.
#[test]
fn a_learned_page_gets_into_a_full_list() {
    let b = Browser::new("Personal");
    let page = |n: usize, title: String, visits| HistoryEntry { url: format!("https://{n}.example/"), title, visits, last: NOW };
    let mut h: Vec<_> = (0..12).map(|n| page(n, format!("Zed {n}"), 200)).collect();
    h.push(page(12, "About zed".into(), 60));
    let picks: Vec<_> = (0..5).map(|d| pick("zed", &h[12].url, d)).collect();
    let first = |picks: &[Pick]| rank("zed", &Sources { picks, ..src(&b, &h) }).into_iter().find(|i| i.kind == Kind::History).unwrap().title;
    assert_eq!((first(&[]).as_str(), first(&picks).as_str()), ("Zed 0", "About zed"));
}

/// A query of several words finds a page that has them all, in any order, in its title or its
/// address, each as a word or the start of one; pages with them side by side come first.
#[test]
fn several_words_find_a_page_in_any_order() {
    let b = Browser::new("Personal");
    let page = |url: &str, title: &str| HistoryEntry { url: url.into(), title: title.into(), visits: 1, last: NOW };
    let h = [
        page("https://www.booking.com/hotel/it/schgaguler.html", "Hotel Schgaguler, Ortisei"),
        page("https://alps.example/", "Ortisei: booking a room"),
        page("https://istanbul.example/", "\u{130}stanbul, by ferry"),
        page("https://notes.example/abc", "Overbooked in Portisei"),
    ];
    let found = |q: &str| -> Vec<(String, Vec<usize>)> { rank(q, &src(&b, &h)).into_iter().filter(|i| i.kind == Kind::History).map(|i| (i.title, i.hits)).collect() };
    let titles = |q: &str| found(q).into_iter().map(|(t, _)| t).collect::<Vec<_>>();
    let (hotel, room, ferry) = ("Hotel Schgaguler, Ortisei", "Ortisei: booking a room", "\u{130}stanbul, by ferry");
    assert_eq!(titles("booking ortisei"), [room, hotel]);
    assert_eq!(titles("Ortisei  BOOK"), [room, hotel]);
    assert_eq!(titles("ortisei booking"), [room, hotel], "side by side first");
    assert_eq!(titles("ferry - istanbul"), [ferry], "a dash is no word");
    assert_eq!(titles("schg it hotel"), [hotel]);
    assert_eq!(found("hotel book")[0], (hotel.into(), vec![0, 1, 2, 3, 4]), "what the title has is marked");
    for q in ["booking zermatt", "ooking ortisei", "htl ortisei", "ook rtisei"] {
        let words = words_of(&PreparedQuery::new(q));
        assert!(h.iter().all(|p| words_apart(&words, &p.title, url::display_str(&p.url)).is_none()), "{q}: every word, from its start");
    }
}

/// A page with the words apart is no reason for a command that has them as typed to move.
#[test]
fn words_apart_come_after_what_matches_as_typed() {
    let mut b = browser();
    b.new_space("My Work Stuff");
    b.switch_space(b.spaces[0].id).unwrap(); // where there is a page to zoom
    let h = [("https://zoom.example/in", "In depth: zoom"), ("https://stuff.example/", "Stuff for work"), ("https://bookmarks.example/", "Bookmarks import, explained")]
        .map(|(url, title)| HistoryEntry { url: url.into(), title: title.into(), visits: 200, last: NOW });
    let first = |q: &str| rank(q, &src(&b, &h)).into_iter().find(|i| i.kind != Kind::Search).unwrap();
    assert_eq!(first("zoom in").target, Target::Action(Action::ZoomIn));
    assert_eq!(first("work stuff").kind, Kind::Space);
    let without = |h: &[HistoryEntry], q: &str| rank(q, &src(&b, h)).into_iter().filter(|i| i.kind != Kind::History).map(|i| i.target).collect::<Vec<_>>();
    for q in ["zoom in", "work stuff", "import bookmarks", "clear history"] {
        assert_eq!(without(&h, q), without(&[], q), "{q}");
    }
}

proptest! {
    /// However often and lately pages were visited or picked for this very query, only pages of the history change places:
    /// every other row, the web search row and what Enter does by default stay where they are.
    #[test]
    fn use_moves_no_row_but_pages_of_the_history(
        q in prop::sample::select(vec!["g", "se", "set", "del", "delete", "tab", "rust", "hack", "work", "close", "zoom in", "rust async", "async rust", "account delete", "theme dark", "theme", "github.com", "clear history"]),
        used in prop::collection::vec((0u32..400, 0u64..500, 0usize..6), 14),
    ) {
        let mut b = browser();
        b.new_space("Work");
        b.new_space("Second");
        let mods = [ModCommand { id: "look:theme:moss".into(), title: "Theme: Moss".into(), keywords: "theme dark".into() }];
        let pages = [
            ("https://delete.example/", "Delete your account"), ("https://a.example/delete", "How to delete a row"), ("https://github.com/x/y", "x/y"),
            ("https://github.com/", "GitHub"), ("https://settle.example/", "Settle the score"), ("https://a.example/settings", "Your settings"),
            ("https://rust.example/async", "Rust async"), ("https://b.example/", "Async Rust"), ("https://hack.example/", "Hacking"), ("https://tab.example/", "Tab groups"),
            ("https://close.example/", "Close to home"), ("https://zoom.example/", "Zoom in on Earth"), ("https://work.example/", "Work"), ("https://c.example/", "Theme park"),
        ];
        let rows = |used: &[(u32, u64, usize)]| {
            let h: Vec<_> = pages.iter().zip(used).map(|((url, title), (visits, days, _))| HistoryEntry { url: (*url).into(), title: (*title).into(), visits: *visits, last: NOW - days * DAY }).collect();
            let picks: Vec<_> = h.iter().zip(used).flat_map(|(h, u)| (0..u.2).map(|i| pick(q, &h.url, i as u64))).collect();
            rank(q, &Sources { mods: &mods, picks: &picks, ..src(&b, &h) }).into_iter().map(|i| if i.kind == Kind::History { None } else { Some(i.target) }).collect::<Vec<_>>()
        };
        prop_assert_eq!(rows(&used), rows(&[(0, 500, 0); 14]));
    }
}

/// Folder commands act on the active tab's folder: outside one they are not ranked at all, so a
/// query like "tab" keeps every row for what it matches; inside one they are offered.
#[test]
fn folder_commands_rank_only_inside_a_folder() {
    let mut b = browser();
    let folder_actions = |b: &Browser, q: &str| -> Vec<Action> {
        rank(q, &src(b, &[]))
            .into_iter()
            .filter_map(|it| match it.target {
                Target::Action(a) if a.id().starts_with("folder.") && !matches!(a, Action::NewKeptFolder | Action::NewRegularFolder) => Some(a),
                _ => None,
            })
            .collect()
    };
    assert!(folder_actions(&b, "this folder").is_empty());
    assert!(folder_actions(&b, "tab").is_empty());
    let s = b.active_space;
    let tabs: Vec<TabId> = b.current().tabs.clone();
    let f = b.create_folder(s, "Read", crate::model::Section::Regular, &tabs[..2]).unwrap();
    b.select_tab(tabs[0]).unwrap();
    let got = folder_actions(&b, "this folder");
    for a in [Action::KeepFolder, Action::SearchInFolder, Action::SplitInFolder, Action::DuplicateFolder] {
        assert!(got.contains(&a), "{a:?} offered inside a folder: {got:?}");
    }
    assert!(!got.contains(&Action::ReleaseFolder), "Keep does both, and is listed once");
    let keep = |b: &Browser| rank("keep", &src(b, &[])).into_iter().filter(|it| it.target == Target::Action(Action::KeepFolder)).map(|it| it.title).collect::<Vec<_>>();
    assert_eq!(keep(&b), ["Keep “Read”"]);
    b.convert_folder(s, f, crate::model::Section::Kept).unwrap();
    assert_eq!(keep(&b), ["Stop keeping “Read”"], "one command, whose words say what it does now");
}

/// The words of earlier builds still lead to the commands that took their place, first; each is
/// listed once; and private browsing, which has no shelf, promises none.
#[test]
fn old_words_and_old_ids_lead_to_let_go_and_the_shelf() {
    let mut b = browser();
    b.new_space("Work");
    b.switch_space(b.spaces[0].id).unwrap();
    let s = b.active_space;
    let tabs: Vec<TabId> = b.current().tabs.clone();
    b.create_folder(s, "Trip", crate::model::Section::Regular, &tabs[..2]).unwrap();
    b.select_tab(tabs[0]).unwrap();
    let found = |b: &Browser, q: &str| -> Vec<(Action, String)> {
        rank(q, &src(b, &[])).into_iter().filter_map(|it| if let Target::Action(a) = it.target { Some((a, it.title)) } else { None }).collect()
    };
    for q in ["archive", "let go", "stow"] {
        let got: Vec<Action> = found(&b, q).into_iter().map(|(a, _)| a).collect();
        for a in [Action::LetGoFolder, Action::ArchiveSpace, Action::Shelf] {
            assert_eq!(got.iter().filter(|x| **x == a).count(), 1, "{q}: {a:?} in {got:?}");
        }
    }
    for (q, a, title) in [
        ("archived spaces", Action::Shelf, "Shelf"),
        ("archived folders", Action::Shelf, "Shelf"),
        ("restore", Action::Shelf, "Shelf"),
        ("closed tabs", Action::Shelf, "Shelf"),
        ("archive trip", Action::LetGoFolder, "Let go of “Trip”"),
        ("archive this folder", Action::LetGoFolder, "Let go of “Trip”"),
        ("keep link", Action::KeepTab, "Keep tab"),
        ("close all tabs in this folder", Action::CloseFolderTabs, "Close tabs in “Trip”"),
    ] {
        let got = found(&b, q);
        assert_eq!(got.first(), Some(&(a, title.to_string())), "{q}: {got:?}");
    }
    assert!(found(&b, "forget").iter().any(|(a, _)| *a == Action::Shelf), "Forget is Delete on the shelf now");
    let space = format!("Let go of {} Space", b.current().name);
    assert_eq!(found(&b, "archive this space").first(), Some(&(Action::ArchiveSpace, space)));
    b.keep_tab(tabs[0]).unwrap();
    assert_eq!(found(&b, "move to regular tabs").first(), Some(&(Action::KeepTab, "Stop keeping tab".into())));

    for (old, now) in OLD_IDS {
        assert_eq!(Action::from_id(old).map(Action::id), Some(now));
        assert!(Action::ALL.iter().all(|a| a.id() != old), "{old} is not listed");
    }
    assert_eq!((Action::from_id("tab.release"), Action::from_id("folder.release")), (Some(Action::ReleaseTab), Some(Action::ReleaseFolder)));

    let (p, _) = b.open_private("Private");
    let t = b.new_tab(p, "https://secret.example").unwrap();
    b.create_folder(p, "Hidden", crate::model::Section::Regular, &[t]).unwrap();
    b.select_tab(t).unwrap();
    let got = found(&b, "archive");
    assert_eq!(got, [(Action::LetGoFolder, "Close “Hidden” for good".to_string())], "no shelf there, and no word of one");
}

/// Inside a folder, "folder" leads with Search in this folder (it changes nothing) and "close"
/// keeps Close tab ahead of closing the whole folder.
#[test]
fn folder_commands_never_outrank_the_safe_choice() {
    let mut b = browser();
    let s = b.active_space;
    let tabs: Vec<TabId> = b.current().tabs.clone();
    b.create_folder(s, "Read", crate::model::Section::Kept, &tabs[..2]).unwrap();
    b.select_tab(tabs[0]).unwrap();
    let first_command = |q: &str| rank(q, &src(&b, &[])).into_iter().find(|it| it.kind == Kind::Command).map(|it| it.target);
    let first = first_command("folder");
    assert!(!matches!(first, Some(Target::Action(a)) if is_bulk_folder_action(a)), "{first:?}");
    let order: Vec<Target> = rank("folder", &src(&b, &[])).into_iter().map(|it| it.target).collect();
    let at = |a: Action| order.iter().position(|t| *t == Target::Action(a)).unwrap_or(usize::MAX);
    assert!(at(Action::SearchInFolder) != usize::MAX, "{order:?}");
    assert!(at(Action::SearchInFolder) < at(Action::LetGoFolder));
    assert_eq!(first_command("close"), Some(Target::Action(Action::CloseTab)));
}

/// The empty bar's actions fit the tab on screen: its kind, its folder, a split, an address to copy.
#[test]
fn the_empty_bar_offers_what_fits_the_tab_on_screen() {
    use crate::model::{Section, Side};
    let mut b = browser();
    let s = b.active_space;
    let t: Vec<TabId> = b.current().tabs.clone();
    b.select_tab(t[0]).unwrap();
    let got = |b: &Browser| here_actions(b, true).into_iter().map(|i| i.title).collect::<Vec<_>>();
    assert_eq!(got(&b), ["Keep", "Pin", "Split", "Copy link"]);
    assert!(here_actions(&b, false).iter().all(|i| i.target != Target::Action(Action::CopyUrl)), "Settings has no link to copy");

    b.split(t[0], t[1], Side::Right).unwrap();
    assert_eq!(got(&b), ["Keep", "Pin", "Separate split", "Copy link"]);
    b.unsplit(t[0]).unwrap();
    b.select_tab(t[0]).unwrap();

    b.pin(t[0]).unwrap();
    assert_eq!(got(&b), ["Unpin", "Split", "Copy link"]);
    b.unpin(t[0]).unwrap();

    b.keep_tab(t[0]).unwrap();
    assert_eq!(got(&b), ["Stop keeping", "Pin", "Split", "Copy link"]);
    b.tab_mut(t[0]).unwrap().url = "https://elsewhere.example/".into();
    assert_eq!(got(&b), ["Return to original", "Stop keeping", "Split", "Copy link"], "a kept link that moved on");

    // In a folder the folder's own Keep takes Pin's place; a kept folder has nothing left to keep.
    b.create_folder(s, "Trip", Section::Regular, &[t[1]]).unwrap();
    b.select_tab(t[1]).unwrap();
    assert_eq!(got(&b), ["Keep", "Keep folder", "Split", "Copy link"]);
    let f = b.active_folder().unwrap().id;
    b.convert_folder(s, f, Section::Kept).unwrap();
    assert_eq!(got(&b), ["Stop keeping", "Split", "Copy link"]);
    // One an agent handed back asks its question in rows of its own.
    let g = b.create_agent_folder(s, "Huts", "claude").unwrap();
    let a = b.new_tab_in_folder(s, g, "https://a.example/").unwrap();
    b.select_tab(a).unwrap();
    assert_eq!(got(&b), ["Keep", "Keep folder", "Split", "Copy link"]);
    b.hand_back_folder(s, g).unwrap();
    assert_eq!(got(&b), ["Keep", "Split", "Copy link"]);

    b.open_private("Private");
    assert!(got(&b).is_empty(), "no tab, nothing to do to it");
}

/// What Return does for everyday words: the first row, with the tab on screen a website and no split.
#[test]
fn everyday_words_lead_with_the_everyday_command() {
    let mut b = browser();
    let t = b.current().tabs[0];
    b.select_tab(t).unwrap();
    // As the app offers it: one more command that has "dark" in its title.
    let mods = [ModCommand { id: "setting:open:pages.scheme".into(), title: "Light or dark: System".into(), keywords: "dark mode light mode".into() }, ModCommand { id: "move-tab:2".into(), title: "Move tab to Work".into(), keywords: "move send tab space workspace".into() }];
    let top = |b: &Browser, q: &str| rank(q, &Sources { mods: &mods, ..src(b, &[]) }).remove(0).target;
    // Pages in daily use whose title starts with the word, has it or goes on from it.
    let visited = |q: &str| -> Vec<HistoryEntry> {
        let title = |i: usize| match i % 3 { 0 => format!("{q} explained"), 1 => format!("How to {q} a thing"), _ => format!("{q}le tennis") };
        (0..30).map(|i| HistoryEntry { url: format!("https://{i}.example/"), title: title(i), visits: 200, last: NOW }).collect()
    };
    for (q, a) in [
        ("page", Action::FindInPage),
        ("new", Action::NewTab),
        ("tab", Action::CloseTab),
        ("tabs", Action::CloseTab),
        ("new tab", Action::NewTab),
        ("close", Action::CloseTab),
        ("sidebar", Action::ToggleSidebar),
        ("shortcuts", Action::Shortcuts),
        ("shortcut", Action::Shortcuts),
        ("keyboard", Action::Shortcuts),
        ("find", Action::FindInPage),
        ("find in page", Action::FindInPage),
        ("find on page", Action::FindInPage),
        ("mute", Action::MuteTab),
        ("mute tab", Action::MuteTab),
        ("unmute", Action::MuteTab),
        ("unmute tab", Action::MuteTab),
        ("clear", Action::ClearHistory),
        ("clear history", Action::ClearHistory),
        ("clear browsing data", Action::ClearHistory),
        ("delete history", Action::ClearHistory),
        ("import", Action::ImportBookmarks),
        ("import bookmarks", Action::ImportBookmarks),
        ("bookmarks", Action::ImportBookmarks),
        ("bookmark", Action::KeepTab),
        ("bookmark this page", Action::KeepTab),
        ("extension", Action::Extensions),
        ("extensions", Action::Extensions),
        ("split", Action::SplitWith),
        // The commands for many tabs still answer to their own words.
        ("sleep", Action::SleepOthers),
        ("suspend", Action::SleepOthers),
    ] {
        assert_eq!(top(&b, q), Target::Action(a), "{q}");
        let r = rank(q, &src(&b, &visited(q)));
        // "extension" and "sleep" are no everyday names: with pages they search, and stay listed.
        let everyday = !["extension", "extensions", "sleep", "suspend"].contains(&q);
        assert!(if everyday { r[0].target == Target::Action(a) } else { r.iter().any(|i| i.target == Target::Action(a)) }, "{q}, with pages: {r:#?}");
    }
    // What does not lead is still listed, after the search.
    for (q, a) in [("book", Action::ImportBookmarks), ("memory", Action::SleepOthers), ("sideb", Action::ToggleSidebar)] {
        assert!(rank(q, &src(&b, &[])).iter().any(|i| i.target == Target::Action(a)), "{q}");
    }
    assert_eq!(top(&b, "dark"), Target::Mod("setting:open:pages.scheme".into()));
    // Nothing duplicates a tab, and searches that only begin like a command are searches.
    for q in ["duplicate", "duplicate tab", "news", "find a flat in lyon", "clear skin", "new tab chrome", "mute swan", "import duty", "dark matter", "history of rome", "chrome", "safari", "word", "text", "volume", "sound", "data", "blank", "book", "boo", "ta", "short", "pass", "sideb", "silence", "erase", "other", "memory", "background", "discard", "open a", "search in", "delete browsing", "for", "the", "and", "with"] {
        assert!(matches!(top(&b, q), Target::Search(_)), "{q}");
    }

    // On a kept tab "bookmark" is the same command, as its key is; the import does not take its place.
    b.keep_tab(t).unwrap();
    assert_eq!(top(&b, "bookmark"), Target::Action(Action::KeepTab));
    assert!(matches!(top(&b, "bookmark this page"), Target::Search(_)), "it is one");
    b.release_tab(t).unwrap();

    // With a split on screen, its commands are there, and still do not lead for "tabs".
    let has = |b: &Browser, q: &str, a: Action| rank(q, &src(b, &[])).iter().any(|i| i.target == Target::Action(a));
    assert!(!has(&b, "separate", Action::Unsplit) && !has(&b, "swap", Action::SwapSplit));
    let other = b.current().tabs[1];
    b.split(t, other, crate::model::Side::Right).unwrap();
    assert!(has(&b, "separate", Action::Unsplit) && has(&b, "swap", Action::SwapSplit));
    assert_eq!(top(&b, "tabs"), Target::Action(Action::CloseTab));
}

/// A command with nothing to act on is not offered: a page of Lointain's own has no sound and no
/// text to find, and private browsing keeps no bookmarks.
#[test]
fn commands_with_nothing_to_act_on_are_not_offered() {
    let mut b = browser();
    let has = |b: &Browser, q: &str, a: Action| rank(q, &src(b, &[])).iter().any(|i| i.target == Target::Action(a));
    // A website that is no kept link gone elsewhere.
    b.select_tab(b.current().tabs[0]).unwrap();
    assert!(!has(&b, "return", Action::ReturnToOriginal) && !has(&b, "update", Action::UpdateSavedUrl));
    let s = b.active_space;
    let t = b.new_tab(s, url::HISTORY_URL).unwrap();
    b.select_tab(t).unwrap();
    assert!(!has(&b, "mute", Action::MuteTab) && !has(&b, "find", Action::FindInPage));
    assert!(has(&b, "close", Action::CloseTab) && has(&b, "import", Action::ImportBookmarks));
    for (q, a) in [("reload", Action::Reload), ("print", Action::Print), ("copy", Action::CopyUrl), ("zoom", Action::ZoomIn), ("developer", Action::DevTools)] {
        assert!(!has(&b, q, a), "{q}, on a page of Lointain's own");
    }
    b.open_private("Private");
    for (q, a) in [("page", Action::Reload), ("split", Action::SplitWith), ("move", Action::MoveTabUp), ("back", Action::Back), ("import", Action::ImportBookmarks), ("mute", Action::MuteTab), ("find", Action::FindInPage), ("close", Action::CloseTab), ("sleep", Action::SleepOthers)] {
        assert!(!has(&b, q, a), "{q}, in private browsing with no tab");
    }
}
