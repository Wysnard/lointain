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
    Sources { browser: b, history: h, mods: &[], search_template: "https://duckduckgo.com/?q={}", search_name: "DuckDuckGo", preview_pdfs: true }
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
    assert_eq!(r[1].kind, Kind::Search);
    assert_eq!(r[2].target, Target::Action(Action::OpenConfig), "{r:#?}");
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
        // Single word starting an open tab: tab stays first, search is second (even with multiple matches).
        ("rust", Kind::Tab, Some(1)),
        ("hack", Kind::Tab, Some(1)),
        ("wik", Kind::Tab, Some(1)),
        // Single word starting a history entry: history stays first, search is second.
        ("python", Kind::History, Some(1)),
        // Single word starting a command: command stays first, search is second.
        ("reload", Kind::Command, Some(1)),
        ("tab", Kind::Command, Some(1)),
        ("downloads", Kind::Command, Some(1)),
        // Explicit multi-word commands still stay first, with search second.
        ("zoom in", Kind::Command, Some(1)),
        ("colour green", Kind::Command, Some(1)),
        ("developer tools", Kind::Command, Some(1)),
        // URLs keep existing behaviour: open goes first, open tab goes first if already open.
        ("example.com", Kind::Open, None),
        ("news.ycombinator.com", Kind::Tab, None),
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
fn inline_completion_completes_visited_hosts_by_visits_and_recency() {
    let history = vec![
        HistoryEntry { url: "https://github.com/anomalyco/rune".into(), title: "rune".into(), visits: 6, last: 50 },
        HistoryEntry { url: "https://www.github.com/rust-lang/rust".into(), title: "rust".into(), visits: 4, last: 60 },
        HistoryEntry { url: "https://gist.github.com/foo".into(), title: "gist".into(), visits: 1, last: 65 },
        HistoryEntry { url: "https://gitlab.com/org/repo".into(), title: "gitlab".into(), visits: 2, last: 40 },
        HistoryEntry { url: "http://intranet.local/docs".into(), title: "intranet".into(), visits: 3, last: 55 },
        HistoryEntry { url: "chrome://settings".into(), title: "Settings".into(), visits: 20, last: 70 },
    ];

    // Basic prefix completion: github.com aggregates visits (6+4=10) and beats gist (1) and gitlab (2).
    let c = inline_completion("gi", &history).expect("completes github.com");
    assert_eq!(c, Completion { host: "github.com".into(), suffix: "thub.com".into(), url: "https://github.com".into() });

    // Case-insensitive match preserves lowercase host/url and right suffix.
    let c = inline_completion("Gi", &history).expect("case-insensitive");
    assert_eq!(c.suffix, "thub.com");
    assert_eq!(c.url, "https://github.com");

    // More specific prefix picks gitlab.com.
    let c = inline_completion("gitl", &history).expect("completes gitlab.com");
    assert_eq!(c, Completion { host: "gitlab.com".into(), suffix: "ab.com".into(), url: "https://gitlab.com".into() });

    // HTTP-only host keeps http://.
    let c = inline_completion("intra", &history).expect("completes intranet.local");
    assert_eq!(c.url, "http://intranet.local");

    // Never completes in the middle of a host.
    assert_eq!(inline_completion("hub", &history), None);
    assert_eq!(inline_completion("lab", &history), None);
    assert_eq!(inline_completion("com", &history), None);

    // Never completes with any space or empty query.
    assert_eq!(inline_completion("", &history), None);
    assert_eq!(inline_completion(" ", &history), None);
    assert_eq!(inline_completion("gi ", &history), None);
    assert_eq!(inline_completion(" gi", &history), None);
    assert_eq!(inline_completion("git hub", &history), None);

    // Never completes exact host (nothing left to complete) or non-http(s) schemes.
    assert_eq!(inline_completion("github.com", &history), None);
    assert_eq!(inline_completion("chr", &history), None);

    // Recency breaks ties when visits are equal.
    let tied = vec![
        HistoryEntry { url: "https://alpha.example/".into(), title: "A".into(), visits: 5, last: 10 },
        HistoryEntry { url: "https://alps.example/".into(), title: "B".into(), visits: 5, last: 25 },
    ];
    assert_eq!(inline_completion("alp", &tied).unwrap().host, "alps.example");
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

    // Single-word strong tab match: tab stays row 0, search stays row 1, suggestions go to rows 2..
    let mut items = rank("wik", &src(&b, &[]));
    assert_eq!(items[0].kind, Kind::Tab);
    assert_eq!(items[1].kind, Kind::Search);
    let top_target = items[0].target.clone();
    insert_suggestions(&mut items, &["wikipedia".into(), "wik".into(), "wiktionary".into()], tpl, "DuckDuckGo");
    assert_eq!(items[0].target, top_target, "top tab match never replaced");
    assert_eq!(items[1].title, "wik");
    assert_eq!(items[2].title, "wikipedia");
    assert_eq!(items[3].title, "wiktionary");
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
    for (q, t) in [("theme moss", "Theme: Moss"), ("set", "Settings"), ("hn", "Hacker News"), ("rust", "Rust (programming language)"), ("zzz", "Settings"), ("#c0", "colour #c0ffee")] {
        assert_eq!(score(q, t), score_full(q, t), "{q:?} in {t:?}");
    }
    assert_eq!(score("zzz", "Settings"), None);
}
