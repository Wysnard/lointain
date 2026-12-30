//! Made-up histories, and the page a person would expect first for what they type. Written before
//! the ranking was changed; the held-out cases were not looked at while tuning it.
//! `cargo test -p lointain-core ranking_cases -- --nocapture` prints how many come first.

use super::*;

const NOW: u64 = 1_797_000_000;
const DAY: u64 = 86_400;

/// Address, title, visits, days since the last one.
type Page = (&'static str, &'static str, u32, u64);

const DEVELOPER: &[Page] = &[
    ("https://github.com/anomalyco/rune", "anomalyco/rune: GPU UI in Rust", 90, 0),
    ("https://github.com/anomalyco/rune/issues", "Issues · anomalyco/rune", 24, 1),
    ("https://github.com/anomalyco/rune/pulls", "Pull requests · anomalyco/rune", 31, 0),
    ("https://github.com/oldteam/billing/pulls", "Pull requests · oldteam/billing", 50, 340),
    ("https://github.com/oldteam/billing/issues", "Issues · oldteam/billing", 48, 330),
    ("https://gitlab.com/oldteam/deploy", "oldteam / deploy · GitLab", 45, 300),
    ("https://doc.rust-lang.org/std/vec/struct.Vec.html", "Vec in std::vec - Rust", 14, 2),
    ("https://doc.rust-lang.org/book/", "The Rust Programming Language", 40, 400),
    ("https://docs.rs/tokio/latest/tokio/", "tokio - Rust", 9, 3),
    ("https://tokio.rs/tokio/tutorial", "Tutorial | Tokio - An asynchronous Rust runtime", 3, 200),
    ("https://rustup.rs/", "rustup.rs - The Rust toolchain installer", 2, 500),
    ("https://news.ycombinator.com/", "Hacker News", 60, 0),
    ("https://news.ycombinator.com/item?id=41", "Hackers remember the first terminal | Hacker News", 1, 90),
    ("https://linear.app/lointain/board", "Board · Lointain – Linear", 28, 0),
    ("https://linear.app/oldteam/board", "Board · Billing – Linear", 50, 320),
    ("https://grafana.oldteam.example/d/api", "API latency - Grafana", 50, 310),
    ("https://grafana.anomaly.example/d/web", "Web vitals - Grafana", 6, 1),
    ("https://status.example.net/", "Status page", 50, 350),
    ("https://staging.anomaly.example/", "Staging – Anomaly", 8, 0),
    ("https://crates.io/crates/rusqlite", "rusqlite - crates.io: Rust Package Registry", 5, 1),
    ("https://sqlite.org/wal.html", "Write-Ahead Logging", 4, 1),
    ("https://sqlite.org/lang_upsert.html", "UPSERT", 1, 120),
];

const TRAVELLER: &[Page] = &[
    ("https://www.sbb.ch/en/timetable", "Timetable | SBB", 22, 1),
    ("https://www.booking.com/hotel/it/schgaguler.html", "Hotel Schgaguler, Ortisei – Booking.com", 4, 2),
    ("https://www.booking.com/hotel/pt/lisboa.html", "Hotel Lisboa Plaza, Lisbon – Booking.com", 35, 380),
    ("https://www.komoot.com/tour/seceda", "Seceda ridge loop | hike | Komoot", 5, 1),
    ("https://www.komoot.com/tour/sintra", "Sintra palace walk | hike | Komoot", 20, 370),
    ("https://en.wikipedia.org/wiki/Dolomites", "Dolomites - Wikipedia", 3, 3),
    ("https://en.wikipedia.org/wiki/Lisbon", "Lisbon - Wikipedia", 12, 390),
    ("https://weather.example.com/bolzano", "Bolzano weather – 10 day forecast", 7, 0),
    ("https://weather.example.com/lisbon", "Lisbon weather – 10 day forecast", 40, 375),
    ("https://maps.example.com/", "Maps", 30, 2),
    ("https://mail.example.com/inbox", "Inbox – Mail", 120, 0),
    ("https://malls.example.org/", "Mall opening hours", 1, 45),
    ("https://calendar.example.com/week", "Week – Calendar", 80, 0),
    ("https://calculator.example.org/", "Calorie calculator", 2, 100),
    ("https://translate.example.com/", "Translate", 25, 4),
    ("https://trains.example.it/tickets", "Train tickets – Trenitalia", 2, 1),
    ("https://trailers.example.org/", "Trailers this week", 18, 260),
    ("https://photos.example.com/albums/dolomites", "Dolomites 2026 – Photos", 1, 0),
    ("https://notes.example.com/packing", "Packing list – Notes", 3, 1),
    ("https://notes.example.com/lisbon-packing", "Lisbon packing list – Notes", 16, 385),
];

const HOUSEHOLD: &[Page] = &[
    ("https://www.recipes.example/pizza-dough", "Pizza dough, slow rise | Recipes", 9, 5),
    ("https://www.recipes.example/pizza-sauce", "Pizza sauce in five minutes | Recipes", 2, 210),
    ("https://www.recipes.example/bread", "No-knead bread | Recipes", 14, 190),
    ("https://bank.example.ch/login", "E-banking – Sign in", 36, 4),
    ("https://bank.oldbank.example/login", "Old Bank – Sign in", 50, 420),
    ("https://electricity.example.ch/bills", "Bills – City electricity", 12, 28),
    ("https://billiards.example.org/", "Billiards club", 1, 0),
    ("https://school.example.ch/calendar", "School calendar 2026/27", 10, 6),
    ("https://school.example.ch/calendar-2024", "School calendar 2024/25", 38, 500),
    ("https://www.netflix.example/browse", "Home – Netflix", 48, 1),
    ("https://nettle-soup.example.org/", "Nettle soup", 1, 20),
    ("https://shop.example.com/orders", "Your orders – Shop", 11, 2),
    ("https://shop.example.com/garden/hose", "Garden hose, 20 m – Shop", 3, 150),
    ("https://garden.example.org/tomatoes", "When to plant tomatoes – Garden notes", 5, 230),
    ("https://garden.example.org/pruning", "Pruning roses – Garden notes", 2, 3),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    /// Came first before any change, and must stay so.
    Same,
    Recency,
    Words,
    Picks,
}
use Part::*;

struct Case {
    history: &'static [Page],
    part: Part,
    typed: &'static str,
    first: &'static str,
    /// What was typed before, the page picked for it, and how many days ago each time.
    picks: &'static [(&'static str, &'static str, &'static [u64])],
}

const fn case(part: Part, history: &'static [Page], typed: &'static str, first: &'static str) -> Case {
    Case { history, part, typed, first, picks: &[] }
}

const fn picked(history: &'static [Page], typed: &'static str, first: &'static str, picks: &'static [(&'static str, &'static str, &'static [u64])]) -> Case {
    Case { history, part: Picks, typed, first, picks }
}

const TUNING: &[Case] = &[
    case(Same, DEVELOPER, "hacker news", "https://news.ycombinator.com/"),
    case(Same, DEVELOPER, "rusqlite", "https://crates.io/crates/rusqlite"),
    case(Same, DEVELOPER, "upsert", "https://sqlite.org/lang_upsert.html"),
    case(Same, DEVELOPER, "rustup", "https://rustup.rs/"),
    case(Same, TRAVELLER, "translate", "https://translate.example.com/"),
    case(Same, TRAVELLER, "seceda", "https://www.komoot.com/tour/seceda"),
    case(Same, TRAVELLER, "hotel lisboa", "https://www.booking.com/hotel/pt/lisboa.html"),
    case(Same, HOUSEHOLD, "no-knead", "https://www.recipes.example/bread"),
    case(Same, HOUSEHOLD, "pruning roses", "https://garden.example.org/pruning"),
    case(Recency, DEVELOPER, "pull", "https://github.com/anomalyco/rune/pulls"),
    case(Recency, DEVELOPER, "issues", "https://github.com/anomalyco/rune/issues"),
    case(Recency, DEVELOPER, "board", "https://linear.app/lointain/board"),
    case(Recency, DEVELOPER, "grafana", "https://grafana.anomaly.example/d/web"),
    case(Recency, DEVELOPER, "sta", "https://staging.anomaly.example/"),
    case(Recency, DEVELOPER, "rust", "https://github.com/anomalyco/rune"),
    case(Recency, TRAVELLER, "hotel", "https://www.booking.com/hotel/it/schgaguler.html"),
    case(Recency, TRAVELLER, "komoot", "https://www.komoot.com/tour/seceda"),
    case(Recency, TRAVELLER, "weather", "https://weather.example.com/bolzano"),
    case(Recency, TRAVELLER, "ma", "https://mail.example.com/inbox"),
    case(Recency, TRAVELLER, "cal", "https://calendar.example.com/week"),
    case(Recency, HOUSEHOLD, "school", "https://school.example.ch/calendar"),
    case(Recency, HOUSEHOLD, "bank", "https://bank.example.ch/login"),
    case(Recency, HOUSEHOLD, "bill", "https://electricity.example.ch/bills"),
    case(Words, DEVELOPER, "rune issues", "https://github.com/anomalyco/rune/issues"),
    case(Words, DEVELOPER, "github rune pull", "https://github.com/anomalyco/rune/pulls"),
    case(Words, DEVELOPER, "lointain linear", "https://linear.app/lointain/board"),
    case(Words, DEVELOPER, "sqlite logging", "https://sqlite.org/wal.html"),
    case(Words, TRAVELLER, "booking ortisei", "https://www.booking.com/hotel/it/schgaguler.html"),
    case(Words, TRAVELLER, "packing notes", "https://notes.example.com/packing"),
    case(Words, HOUSEHOLD, "recipes pizza", "https://www.recipes.example/pizza-dough"),
    case(Words, HOUSEHOLD, "calendar school", "https://school.example.ch/calendar"),
    // Looked for now and then, never the most visited page of that name.
    picked(DEVELOPER, "ru", "https://doc.rust-lang.org/std/vec/struct.Vec.html", &[("ru", "https://doc.rust-lang.org/std/vec/struct.Vec.html", &[1, 3, 4, 8])]),
    picked(DEVELOPER, "tok", "https://tokio.rs/tokio/tutorial", &[("toki", "https://tokio.rs/tokio/tutorial", &[0, 1, 2])]),
    picked(TRAVELLER, "ho", "https://www.booking.com/hotel/pt/lisboa.html", &[("hot", "https://www.booking.com/hotel/pt/lisboa.html", &[0, 2, 5, 9])]),
    picked(HOUSEHOLD, "gard", "https://shop.example.com/garden/hose", &[("ga", "https://shop.example.com/garden/hose", &[1, 2, 6])]),
    // One accident, and a habit of last year.
    picked(TRAVELLER, "ma", "https://mail.example.com/inbox", &[("ma", "https://malls.example.org/", &[0])]),
    picked(DEVELOPER, "pull", "https://github.com/anomalyco/rune/pulls", &[("pull", "https://github.com/oldteam/billing/pulls", &[340, 341, 342, 345, 350, 351])]),
];

const HELD_OUT: &[Case] = &[
    case(Same, TRAVELLER, "packing list", "https://notes.example.com/packing"),
    case(Same, DEVELOPER, "write-ahead", "https://sqlite.org/wal.html"),
    case(Same, HOUSEHOLD, "nettle", "https://nettle-soup.example.org/"),
    case(Recency, DEVELOPER, "git", "https://github.com/anomalyco/rune"),
    case(Recency, TRAVELLER, "tra", "https://translate.example.com/"),
    case(Recency, TRAVELLER, "dolomites", "https://photos.example.com/albums/dolomites"),
    case(Recency, HOUSEHOLD, "garden", "https://garden.example.org/pruning"),
    case(Recency, HOUSEHOLD, "ne", "https://www.netflix.example/browse"),
    case(Words, DEVELOPER, "grafana web", "https://grafana.anomaly.example/d/web"),
    case(Words, TRAVELLER, "wikipedia dolo", "https://en.wikipedia.org/wiki/Dolomites"),
    case(Words, HOUSEHOLD, "shop orders", "https://shop.example.com/orders"),
    picked(HOUSEHOLD, "piz", "https://www.recipes.example/pizza-sauce", &[("pizza", "https://www.recipes.example/pizza-sauce", &[0, 3, 7])]),
    picked(HOUSEHOLD, "bill", "https://electricity.example.ch/bills", &[("bill", "https://billiards.example.org/", &[0])]),
];

/// What a host's first letters complete to.
const HOSTS: &[(&[Page], &str, &str)] = &[
    (DEVELOPER, "gi", "github.com"),
    (DEVELOPER, "gr", "grafana.anomaly.example"),
    (DEVELOPER, "sta", "staging.anomaly.example"),
    (TRAVELLER, "ma", "mail.example.com"),
    (HOUSEHOLD, "ba", "bank.example.ch"),
];

fn entries(pages: &[Page]) -> Vec<HistoryEntry> {
    pages.iter().map(|&(url, title, visits, days)| HistoryEntry { url: url.into(), title: title.into(), visits, last: NOW - days * DAY }).collect()
}

/// Where the expected page is among the pages listed, from 0.
fn place(c: &Case) -> Option<usize> {
    let b = Browser::new("Personal");
    let history = entries(c.history);
    let pick = |&(typed, url, days): &(&str, &str, &[u64])| -> Vec<Pick> { days.iter().map(|d| Pick { typed: typed.into(), page: session::page_key(url).into(), at: NOW - d * DAY }).collect() };
    let picks: Vec<Pick> = c.picks.iter().flat_map(pick).collect();
    let items = rank(c.typed, &Sources { browser: &b, history: &history, now: NOW, picks: &picks, mods: &[], search_template: "https://s.example/?q={}", search_name: "S", preview_pdfs: true });
    items.iter().filter(|i| i.kind == Kind::History).position(|i| i.target == Target::Open(c.first.into()))
}

/// The parts whose tuning cases must all come first.
const DONE: &[Part] = &[Same, Recency, Words, Picks];

fn report(name: &str, cases: &[Case]) -> usize {
    let mut all = 0;
    for part in [Same, Recency, Words, Picks] {
        let of: Vec<_> = cases.iter().filter(|c| c.part == part).map(|c| (c, place(c))).collect();
        let first = of.iter().filter(|(_, p)| *p == Some(0)).count();
        let three = of.iter().filter(|(_, p)| p.is_some_and(|p| p < 3)).count();
        eprintln!("{name:9} {:8} first {first:2} of {:2}, in the first three {three:2}", format!("{part:?}"), of.len());
        of.iter().filter(|(_, p)| *p != Some(0)).for_each(|(c, p)| eprintln!("    {:?} wants {}: {p:?}", c.typed, c.first));
        all += first;
        assert!(name != "tuning" || !DONE.contains(&part) || first == of.len(), "{part:?}: {first} of {} come first", of.len());
    }
    all
}

#[test]
fn expected_pages_come_first() {
    let tuned = report("tuning", TUNING);
    let held = report("held out", HELD_OUT);
    let hosts = HOSTS.iter().filter(|(h, typed, host)| inline_completion(typed, &entries(h), NOW).is_some_and(|c| c.host == *host)).count();
    eprintln!("hosts     first {hosts} of {}", HOSTS.len());
    assert_eq!(hosts, HOSTS.len());
    eprintln!("all: {tuned} of {}, held out {held} of {}", TUNING.len(), HELD_OUT.len());
    assert!(held >= 12, "held-out ranking regressed: {held} of {} came first (floor 12)", HELD_OUT.len());
}
