use super::*;

// ---- private browsing -------------------------------------------------------------------------

/// The private trace's pages (crates/app/tests/pages/cookie.html says in its title which cookie
/// its profile held as it loaded).
const COOKIE: &str = "127.0.0.1:47183/cookie.html";

/// Private browsing from end to end, against real Chromium's answers (private.jsonl): ⇧⌘N,
/// a private page that stores a cookie, a second private page, ⌘W twice (the last private page
/// closing ends the session), then a normal page of the same site, whose title says it saw no
/// cookie. Nothing of the private pages is left: not in history, the saved session, the reopen
/// list, the bar or the favicon folder.
#[test]
fn private_browsing_forgets_everything() {
    let (mut rt, replay) = app(trace("private.jsonl"));
    settle(&mut rt);
    let personal = rt.state.b.active_space;
    private_key(&mut rt);
    assert!(rt.state.b.in_private(), "⇧⌘N goes to a private space");
    assert!(texts(&rt).iter().any(|t| t == "PRIVATE"), "the sidebar says it is private");
    let set = format!("{COOKIE}?set=private");
    open_from_bar(&mut rt, &set);
    open_from_bar(&mut rt, HOME);
    let private: Vec<TabId> = rt.state.b.current().ordered().collect();
    assert_eq!(private.len(), 2, "both pages opened in the private space");
    assert!(private.iter().all(|t| rt.state.b.is_private(*t)));
    assert_eq!(rt.state.b.tab(private[0]).map(|t| t.title.as_str()), Some("cookie: none"), "the private jar starts empty");
    assert!(rt.state.history.is_empty(), "private pages never reach history: {:?}", rt.state.history);
    assert_eq!(rt.state.check_history(), Vec::<String>::new(), "nor its database");
    let saved = lointain_core::session::save(&rt.state.b);
    assert!(saved.spaces.iter().all(|s| s.tabs.is_empty() && s.pinned.is_empty()), "the saved session holds no private tab: {saved:?}");

    shortcut(&mut rt, &replay, "tab.close");
    assert!(rt.state.b.in_private(), "one private page left: still private");
    shortcut(&mut rt, &replay, "tab.close");
    assert!(rt.state.b.private_space().is_none(), "the last private page closing ends private browsing");
    assert_eq!(rt.state.b.active_space, personal, "and goes back where it was opened from");
    assert!(rt.state.closed.is_empty(), "⇧⌘T cannot bring a private page back: {:?}", rt.state.closed);
    assert!(texts(&rt).iter().any(|t| t.starts_with("Private browsing ended")), "it says so: {:?}", texts(&rt));

    open_from_bar(&mut rt, COOKIE);
    let normal = rt.state.b.current().active.unwrap();
    assert!(!rt.state.b.is_private(normal));
    assert_eq!(rt.state.b.tab(normal).map(|t| t.title.as_str()), Some("cookie: none"), "a normal page never sees the private cookie");
    let urls: Vec<&str> = rt.state.history.iter().map(|h| h.url.as_str()).collect();
    assert_eq!(urls, vec![format!("http://{COOKIE}").as_str()], "history holds only the normal page");
    assert_eq!(rt.state.check_history(), Vec::<String>::new(), "and its database");
    rt.state.bar.query = rune::TextEdit::new("home");
    assert!(rt.state.results().iter().all(|i| !i.subtitle.contains("home.html") && !i.title.contains("Lointain test home")), "the bar does not offer the private page");
    assert!(!rt.state.dir.join("favicons").exists() || std::fs::read_dir(rt.state.dir.join("favicons")).unwrap().next().is_none(), "no icon was kept");
    played_to_the_end(&replay, "private");
}

/// A link a private page opens in a new tab (target=_blank) is private too, and "End private
/// browsing" from the bar closes every private page at once.
#[test]
fn a_private_pages_new_tab_is_private_and_ending_closes_all() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreatePrivateTab { tab: 4, url: format!("http://{HOME}") }),
        Step::Sent(Command::FocusPage(4)),
        Step::Sent(Command::CreatePrivateTab { tab: 5, url: format!("http://{NEXT}") }),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(4)),
        Step::Sent(Command::CloseTab(4)),
        Step::Sent(Command::CloseTab(5)),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusUi),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    private_key(&mut rt);
    open_from_bar(&mut rt, HOME);
    deliver(&mut rt, &replay, Event::OpenTab { from: 4, url: format!("http://{NEXT}"), foreground: false, private: true });
    assert!(rt.state.b.is_private(TabId(5)), "the page's new tab joined the private space");
    key(&mut rt, Key::Command('t'), true);
    for c in "end private".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.b.private_space().is_none());
    assert!(rt.state.b.tabs.is_empty(), "every private page closed");
    played_to_the_end(&replay, "private-end-from-bar");
}

/// ⇧⌘↵ in the bar opens the choice as a private page from a normal space; a link from another
/// app while you are in private browsing opens in the space you came from, not privately.
#[test]
fn open_privately_from_the_bar_and_outside_links_stay_normal() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreatePrivateTab { tab: 4, url: format!("http://{HOME}") }),
        Step::Sent(Command::FocusPage(4)),
        Step::Sent(Command::CreateTab { tab: lointain_engine::LINK_PREVIEW_BASE, url: format!("http://{NEXT}"), jar: 0 }),
        Step::Sent(Command::FocusPage(lointain_engine::LINK_PREVIEW_BASE)),
        Step::Sent(Command::Activate),
        Step::Sent(Command::PromoteTab { from: lointain_engine::LINK_PREVIEW_BASE, to: 5 }),
        Step::Sent(Command::FocusPage(5)),
        Step::Sent(Command::Activate),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    let personal = rt.state.b.active_space;
    key(&mut rt, Key::Command('t'), true);
    for c in HOME.chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { cmd: true, shift: true, ..Default::default() } });
    settle(&mut rt);
    assert!(rt.state.b.in_private() && rt.state.b.is_private(TabId(4)), "⇧⌘↵ opened it privately");
    assert!(rt.state.history.is_empty(), "and kept it out of history");
    deliver(&mut rt, &replay, Event::OpenUrl(format!("http://{NEXT}")));
    assert!(rt.state.quick_preview.is_some(), "an outside HTTP(S) link opens in a normal lightweight window");
    assert!(rt.state.b.in_private(), "private browsing stays isolated and undisturbed");
    rt.state.promote_quick_preview(&mut rune::Tx::default());
    settle(&mut rt);
    assert_eq!(rt.state.b.active_space, personal, "promoting an outside link goes to the normal space");
    assert!(!rt.state.b.is_private(TabId(5)));
    assert!(rt.state.b.private_space().is_some(), "the private session stays open meanwhile");
    played_to_the_end(&replay, "open-privately");
}

/// What the bar offers around private browsing: no "Private" space beside the command; inside,
/// no command that only steps back out; "End private browsing" only when the words ask to end
/// (never the top hit for "priv"), and never with no session; outside, with a session open,
/// "Back to private browsing" with its tab count. No ⇧⌘↵ hint inside.
#[test]
fn the_bar_around_private_browsing() {
    use lointain_core::commands::{Action, Target};
    let (mut rt, _replay) = app(vec![Step::Got(Event::Ready)]);
    settle(&mut rt);
    let titles = |rt: &mut Runtime<State>, q: &str| {
        rt.state.bar.query = rune::TextEdit::new(q);
        rt.state.results().into_iter().map(|i| (i.title, i.target)).collect::<Vec<_>>()
    };
    let none = titles(&mut rt, "end private");
    assert!(none.iter().all(|(_, t)| *t != Target::Action(Action::EndPrivate)), "no session, nothing to end: {none:?}");
    let s = &mut rt.state;
    let (p, _) = s.b.open_private("Private");
    s.b.new_tab(p, "https://a.example/").unwrap();
    let inside = titles(&mut rt, "priv");
    assert!(inside.iter().all(|(_, t)| *t != Target::Space(p)), "no Private space row: {inside:?}");
    assert!(inside.iter().all(|(_, t)| *t != Target::Action(Action::NewPrivate)), "inside, no step-out command: {inside:?}");
    assert!(inside.iter().all(|(_, t)| *t != Target::Action(Action::EndPrivate)), "\"priv\" never offers to end: {inside:?}");
    let end = titles(&mut rt, "end");
    assert!(end.iter().any(|(_, t)| *t == Target::Action(Action::EndPrivate)), "\"end\" offers it: {end:?}");
    rt.state.bar.open = true;
    rt.state.bar.query = rune::TextEdit::new("x");
    rt.frame(1.0 / 60.0);
    assert!(!texts(&rt).iter().any(|t| t == "⇧⌘↵"), "inside, everything opens privately already: no ⇧⌘↵ hint");
    rt.state.bar.open = false;
    let personal = rt.state.b.spaces[0].id;
    rt.state.b.switch_space(personal).unwrap();
    let outside = titles(&mut rt, "private");
    let back = outside.iter().find(|(_, t)| *t == Target::Action(Action::NewPrivate)).expect("the command is there");
    assert_eq!(back.0, "Back to private browsing", "outside, it says it goes back to the open session");
    assert!(outside.iter().all(|(_, t)| *t != Target::Space(p)));
    // No tab moves across the private line, so the bar offers no such move, either way.
    rt.state.b.new_tab(personal, "https://n.example/").unwrap();
    let moves = titles(&mut rt, "move tab");
    assert!(moves.iter().all(|(t, _)| t != "Move tab to Private"), "{moves:?}");
    rt.state.b.switch_space(p).unwrap();
    let moves = titles(&mut rt, "move tab");
    assert!(moves.iter().all(|(t, _)| !t.starts_with("Move tab to")), "inside, no move out: {moves:?}");
}

/// Every way in and out of private browsing, and where the keys go each time: ⇧⌘N in (no page:
/// the browser), the start screen's "Go anywhere, privately", ⇧⌘N out (to the page you left)
/// and back in (to the private page), End in the sidebar (closes it, back to your page), Delete
/// this space inside (ends it too), and ⇧⌘↵ on a command (runs it as Enter would).
#[test]
fn every_way_in_and_out_of_private_browsing() {
    let (home, next) = (format!("http://{HOME}"), format!("http://{NEXT}"));
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreateTab { tab: 3, url: home.clone(), jar: 0 }),
        Step::Sent(Command::FocusPage(3)),
        // ⇧⌘N: an empty private space, the browser keeps the keys
        Step::Sent(Command::FocusUi),
        // "Go anywhere, privately", then a page
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreatePrivateTab { tab: 5, url: next.clone() }),
        Step::Sent(Command::FocusPage(5)),
        // ⇧⌘N out, ⇧⌘N back in
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::FocusPage(5)),
        // End
        Step::Sent(Command::CloseTab(5)),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusPage(3)),
        // ⇧⌘N, then Delete this Space inside
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusPage(3)),
        // ⇧⌘↵ on "Colour and transparency"
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(3)),
        // The command opens the bar again, on its own list.
        Step::Sent(Command::ClosePopover),
    ];
    let (mut rt, replay) = app(steps);
    open_from_bar(&mut rt, HOME);
    let personal = rt.state.b.active_space;
    private_key(&mut rt);
    assert!(rt.state.b.in_private());
    click_key(&mut rt, "private-go");
    assert!(rt.state.bar.open, "the start screen's button opens the bar");
    for c in NEXT.chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.b.is_private(TabId(5)));
    private_key(&mut rt);
    assert_eq!(rt.state.b.active_space, personal, "⇧⌘N inside steps back out");
    private_key(&mut rt);
    assert!(rt.state.b.in_private(), "and back in, to the same session");
    click_key(&mut rt, "private-end");
    settle(&mut rt);
    assert!(rt.state.b.private_space().is_none(), "End ends it");
    assert_eq!(rt.state.b.active_space, personal);
    private_key(&mut rt);
    shortcut(&mut rt, &replay, "space.delete");
    assert!(rt.state.b.private_space().is_none(), "Delete this Space inside ends private browsing");
    assert!(rt.state.b.spaces.len() == 2, "and deletes no normal space");
    key(&mut rt, Key::Command('t'), true);
    for c in "colour and transparency".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { cmd: true, shift: true, ..Default::default() } });
    settle(&mut rt);
    assert!(rt.state.bar.scope == Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Appearance)), "⇧⌘↵ on a command runs it");
    assert!(rt.state.b.private_space().is_none(), "and opens no private space");
    played_to_the_end(&replay, "every-way-in-and-out");
}

/// With several private tabs, End asks first ("Close 2?") and a second click ends it; ⇧⌘N
/// out of an empty private space ends it quietly, leaving no session behind; the ending counts
/// every page the session opened, even when the last was closed by hand.
#[test]
fn end_asks_with_several_tabs_and_an_empty_session_does_not_linger() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        // ⇧⌘N in (empty), ⇧⌘N out: ended, back to the browser, no page
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusUi),
        // ⇧⌘N again: a new session (space 4), two pages
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreatePrivateTab { tab: 5, url: format!("http://{HOME}") }),
        Step::Sent(Command::FocusPage(5)),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(5)),
        Step::Sent(Command::CreatePrivateTab { tab: 6, url: format!("http://{NEXT}") }),
        Step::Sent(Command::FocusPage(6)),
        Step::Sent(Command::CloseTab(5)),
        Step::Sent(Command::CloseTab(6)),
        Step::Sent(Command::EndPrivate),
        Step::Sent(Command::FocusUi),
    ];
    let (mut rt, replay) = app(steps);
    settle(&mut rt);
    private_key(&mut rt);
    private_key(&mut rt);
    assert!(rt.state.b.private_space().is_none(), "stepping out of an empty private space ends it");
    assert!(!texts(&rt).iter().any(|t| t.starts_with("Private browsing ended")), "quietly");
    private_key(&mut rt);
    open_from_bar(&mut rt, HOME);
    open_from_bar(&mut rt, NEXT);
    click_key(&mut rt, "private-end");
    settle(&mut rt);
    assert!(rt.state.b.private_space().is_some(), "one click with two tabs only asks");
    assert!(texts_in(&rt, "private-end").iter().any(|t| t == "Close 2?"), "and says what it will do: {:?}", texts_in(&rt, "private-end"));
    click_key(&mut rt, "private-end");
    settle(&mut rt);
    assert!(rt.state.b.private_space().is_none(), "the second click ends it");
    assert!(texts(&rt).iter().any(|t| t.contains("2 pages closed")), "{:?}", texts(&rt));
    played_to_the_end(&replay, "end-asks");
}

/// ⌘N makes a new space and goes to it, as ⇧⌘N makes the private one; the bar shows ⌘N beside
/// "New Space".
#[test]
fn cmd_n_makes_a_new_space() {
    let (mut rt, replay) = app(vec![Step::Got(Event::Ready), Step::Sent(Command::SetColorScheme(None))]);
    settle(&mut rt);
    let before = rt.state.b.spaces.len();
    key(&mut rt, Key::Command('n'), true);
    settle(&mut rt);
    assert_eq!(rt.state.b.spaces.len(), before + 1, "⌘N made a space");
    assert_eq!(rt.state.b.current().name, "Space 3");
    assert!(!rt.state.b.in_private(), "a normal one");
    // Open the bar's view on "new space" without ⌘T, which would talk to the page.
    rt.update(|s, _| {
        s.bar.open = true;
        s.bar.query = rune::TextEdit::new("new space");
    });
    settle(&mut rt);
    let at = rt.state.results().iter().position(|i| i.title == "New Space").expect("New space is offered");
    let caps = texts_in(&rt, &format!("result-{at}"));
    assert!(caps.iter().any(|t| t == "⌘N"), "the bar shows the key beside it: {caps:?}");
    played_to_the_end(&replay, "cmd-n");
}

/// Quick new tab with search: multi-word queries put Search on top even over matching tabs,
/// single-word prefix matches keep the tab on top with Search second, inline completion opens
/// the completed host, and debounced suggestions appear under the search row without shifting
/// what Enter runs.
#[test]
fn quick_new_tab_search_completion_and_suggestions() {
    use std::time::{Duration, Instant};

    let search_url = lointain_core::url::search_url(&Config::default().search.url, "rust async");
    let suggestion_url = lointain_core::url::search_url(&Config::default().search.url, "rust async trait");
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        Step::Sent(Command::CreateTab { tab: 3, url: "https://rust-lang.github.io/async-book/".into(), jar: 0 }),
        // Multi-word search "rust async" opens search URL even with matching tab and history.
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::CreateTab { tab: 4, url: search_url, jar: 0 }),
        Step::Sent(Command::FocusPage(4)),
        // Single-word "rust" matches the open tab first and switches to it.
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(4)),
        Step::Sent(Command::FocusPage(3)),
        // Inline completion "gi" -> Enter opens https://github.com.
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::CreateTab { tab: 5, url: "https://github.com".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(5)),
        // Typing "rust async", waiting for suggestions, pressing Down + Enter opens the suggestion search.
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(5)),
        Step::Sent(Command::CreateTab { tab: 6, url: suggestion_url, jar: 0 }),
        Step::Sent(Command::FocusPage(6)),
    ];

    let (mut rt, replay) = app_with(steps, World::default(), |s| {
        let sp = s.b.active_space;
        let id = s.b.new_tab(sp, "https://rust-lang.github.io/async-book/").unwrap();
        s.b.tab_mut(id).unwrap().title = "Rust async book — Asynchronous Programming".into();
        for i in 0..5 {
            lointain_core::session::visit(&mut s.history, "https://github.com/anomalyco/rune", "rune", 10 + i, 1000);
        }
        lointain_core::session::visit(&mut s.history, "https://docs.rs/tokio", "Rust async tutorial — Tokio", 20, 1000);
        s.suggester = Some(lointain::suggest::Suggester::with_fetcher(Duration::from_millis(15), || {}, |_url, q| {
            vec![format!("{q} trait"), format!("{q} await")]
        }));
    });
    settle(&mut rt);

    // 1. Multi-word search goes first.
    run_from_bar(&mut rt, "rust async");

    // 2. Single-word query defaults to Search first, with matching open tab directly below (Down + Enter switches to it).
    key(&mut rt, Key::Command('t'), true);
    for c in "rust".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    let rows = rt.state.results();
    assert_eq!(rows[0].kind, lointain_core::commands::Kind::Search);
    assert_eq!(rows[1].kind, lointain_core::commands::Kind::Tab);
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().active, Some(TabId(3)));

    // 3. Inline completion "gi" completes github.com and Enter opens https://github.com.
    key(&mut rt, Key::Command('t'), true);
    for c in "gi".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    assert_eq!(rt.state.inline_completion().map(|c| c.suffix), Some("thub.com".into()));
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);

    // 4. Suggestions arrive after debounce under the search row; Down + Enter opens the suggestion.
    key(&mut rt, Key::Command('t'), true);
    for c in "rust async".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) && rt.state.bar.suggestions.is_empty() {
        std::thread::sleep(Duration::from_millis(5));
        rt.frame(1.0 / 60.0);
    }
    assert_eq!(rt.state.bar.suggestions, vec!["rust async trait", "rust async await"]);
    let bar_texts = texts_in(&rt, "bar");
    assert!(bar_texts.iter().any(|t| t == "rust async trait"), "suggestion rendered in bar: {bar_texts:?}");
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);

    played_to_the_end(&replay, "quick-new-tab-search");
}

/// Right follow-ups for Empty-bar Search and Command rows through the full replay loop:
/// - Empty bar -> Right -> "goog" -> Enter -> "rust async" -> Enter searches Google;
/// - Empty bar -> Right -> "split" -> Enter -> "cats" -> Enter opens DuckDuckGo beside the active tab;
/// - Empty bar -> Right -> "goog" -> Enter -> "secret" -> ⇧⌘↵ searches Google in private browsing;
/// - Empty bar -> Right -> "cats" -> Down -> Enter (private fallback) opens privately;
/// - Empty bar -> Right -> "priv" -> Enter -> "rust async" -> Enter searches privately in a private tab;
/// - Command ("new space") -> Right -> "Design" -> Enter creates and switches to "Design";
/// - Command ("delete this space") -> Enter -> confirm deletes "Design" and returns to Personal.
#[test]
fn tab_followups_for_query_and_commands() {
    let steps = vec![
        Step::Got(Event::Ready),
        Step::Sent(Command::SetColorScheme(None)),
        // 1. Empty bar -> Right -> Google -> "rust async"
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreateTab { tab: 3, url: "https://www.google.com/search?q=rust+async".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(3)),
        // 2. Empty bar -> Right -> Search in a split -> "cats" -> Enter (opens beside tab 3)
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(3)),
        Step::Sent(Command::CreateTab { tab: 4, url: "https://duckduckgo.com/?q=cats".into(), jar: 0 }),
        Step::Sent(Command::FocusPage(4)),
        // 3. Empty bar -> Right -> Google -> "secret" -> ⇧⌘↵ (private search on Google)
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(4)),
        Step::Sent(Command::CreatePrivateTab { tab: 6, url: "https://www.google.com/search?q=secret".into() }),
        Step::Sent(Command::FocusPage(6)),
        // 4. Empty bar -> Right -> Private -> "rust async" (inside private already)
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(6)),
        Step::Sent(Command::CreatePrivateTab { tab: 7, url: "https://duckduckgo.com/?q=rust+async".into() }),
        Step::Sent(Command::FocusPage(7)),
        // 5. Command -> New space "Design"
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(7)),
        Step::Sent(Command::FocusUi),
        // 6. Empty bar -> Right -> "cats" -> Down (private fallback row) -> Enter
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::CreatePrivateTab { tab: 9, url: "https://duckduckgo.com/?q=cats".into() }),
        Step::Sent(Command::FocusPage(9)),
        // 7. Switch back to Design -> Command -> Delete "Design" (confirmed via modal)
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusPage(9)),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::ClosePopover),
        Step::Sent(Command::FocusUi),
        Step::Sent(Command::FocusUi),
        // Design's cookie jar (jar 2: Personal 0, Work 1) goes with it.
        Step::Sent(Command::DropJar(2)),
    ];

    let (mut rt, replay) = app(steps);
    settle(&mut rt);

    // 1. Empty bar -> Right -> Google -> type "rust async" -> Enter.
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Right, false);
    for c in "goog".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    for c in "rust async".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);

    // 2. Empty bar -> Right -> Search in a split -> type "cats" -> Enter.
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Right, false);
    for c in "split".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    for c in "cats".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.b.active_split().is_some(), "Search in a split must pair the new search beside the active tab");

    // 3. Empty bar -> Right -> Google -> type "secret" -> ⇧⌘↵ (private search on any engine).
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Right, false);
    for c in "goog".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    for c in "secret".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    rt.key(rune::KeyEvent { key: Key::Enter, mods: rune::Mods { cmd: true, shift: true, ..Default::default() } });
    settle(&mut rt);
    assert!(rt.state.b.in_private(), "⇧⌘↵ in SearchQuery must open in private browsing");

    // 4. Empty bar -> Right -> "rust async" -> Enter (inside private browsing).
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Right, false);
    for c in "rust async".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.b.in_private());

    // 5. Command follow-up -> New space "Design".
    key(&mut rt, Key::Command('t'), true);
    for c in "new space".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Right, false);
    for c in "Design".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().name, "Design");

    // 6. Empty bar -> Right -> "cats" -> Down (private fallback row) -> Enter opens privately.
    key(&mut rt, Key::Command('t'), true);
    key(&mut rt, Key::Right, false);
    for c in "cats".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert!(rt.state.b.in_private(), "picker private fallback row must open in private browsing");

    // 7. Return to Design via Space switch (↓ Enter below default Web Search), then Command follow-up -> Delete "Design" confirmed.
    key(&mut rt, Key::Command('t'), true);
    for c in "Design".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Down, false);
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    assert_eq!(rt.state.b.current().name, "Design");

    key(&mut rt, Key::Command('t'), true);
    for c in "delete this space".chars() {
        key(&mut rt, Key::Text(c.to_string()), false);
    }
    key(&mut rt, Key::Enter, false);
    settle(&mut rt);
    rt.click("confirm-primary");
    settle(&mut rt);
    assert_ne!(rt.state.b.current().name, "Design");

    played_to_the_end(&replay, "tab-followups");
}

/// Closing the last private tabs via folder deletion or multi-select bulk close ends private
/// browsing and emits `Command::EndPrivate` after closing the tabs.
#[test]
fn closing_last_private_tabs_via_folder_or_multi_select_ends_private_browsing() {
    // 1. Folder close of the only tabs in Private ends private browsing.
    let (mut rt, replay) = app_with(
        vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::SetColorScheme(None)),
            Step::Sent(Command::FocusUi),
            Step::Sent(Command::CreatePrivateTab { tab: 4, url: format!("http://{HOME}") }),
            Step::Sent(Command::FocusPage(4)),
            Step::Sent(Command::CreatePrivateTab { tab: 5, url: format!("http://{NEXT}") }),
            Step::Sent(Command::FocusPage(5)),
            Step::Sent(Command::CloseTab(4)),
            Step::Sent(Command::CloseTab(5)),
            Step::Sent(Command::EndPrivate),
            Step::Sent(Command::FocusUi),
        ],
        World::default(),
        |_| {},
    );
    settle(&mut rt);
    rt.state.open_private();
    settle(&mut rt);
    let t1 = rt.state.open_new_tab(&format!("http://{HOME}")).unwrap();
    let t2 = rt.state.open_new_tab(&format!("http://{NEXT}")).unwrap();
    let psp = rt.state.b.active_space;
    let fid = rt.state.b.create_folder(psp, "Temp", lointain_core::Section::Regular, &[t1, t2]).unwrap();
    settle(&mut rt);
    rt.state.let_go_folder(fid);
    settle(&mut rt);
    assert!(rt.state.b.private_space().is_none(), "closing last private folder ends private browsing");
    assert!(rt.state.b.archived_folders.is_empty(), "private folders never land on the shelf");
    played_to_the_end(&replay, "private-folder-close");

    // 2. Multi-select bulk close of all private tabs ends private browsing.
    let (mut rt2, replay2) = app_with(
        vec![
            Step::Got(Event::Ready),
            Step::Sent(Command::SetColorScheme(None)),
            Step::Sent(Command::FocusUi),
            Step::Sent(Command::CreatePrivateTab { tab: 4, url: format!("http://{HOME}") }),
            Step::Sent(Command::FocusPage(4)),
            Step::Sent(Command::CreatePrivateTab { tab: 5, url: format!("http://{NEXT}") }),
            Step::Sent(Command::FocusPage(5)),
            Step::Sent(Command::HoldTab { tab: 4, hold: lointain_engine::HELD_BASE + 1, req: 1 }),
            Step::Sent(Command::CloseTab(5)),
            Step::Sent(Command::CloseTab(lointain_engine::HELD_BASE + 1)),
            Step::Sent(Command::EndPrivate),
            Step::Sent(Command::FocusUi),
        ],
        World::default(),
        |_| {},
    );
    settle(&mut rt2);
    rt2.state.open_private();
    settle(&mut rt2);
    let p1 = rt2.state.open_new_tab(&format!("http://{HOME}")).unwrap();
    let p2 = rt2.state.open_new_tab(&format!("http://{NEXT}")).unwrap();
    settle(&mut rt2);
    rt2.update(move |s, tx| {
        s.click_sidebar_tab(p1, Mods { cmd: true, ..Mods::default() }, tx);
        s.click_sidebar_tab(p2, Mods { cmd: true, ..Mods::default() }, tx);
    });
    assert_eq!(rt2.state.tab_selection.len(), 2);
    rt2.state.close_selected_tabs();
    settle(&mut rt2);
    assert!(rt2.state.b.private_space().is_none(), "bulk closing all private tabs ends private browsing");
    assert!(rt2.state.tab_selection.is_empty());
    played_to_the_end(&replay2, "private-multiselect-close");
}

/// Combined private teardown invariant: when live private tabs, a held private page, an open
/// private LinkPreview, private downloads, find state, and bar query are all active alongside
/// normal-space live/held/QuickPreview/download/history state, `end_private()` closes every
/// private page (preview, live, and held) strictly BEFORE `Command::EndPrivate`, purges all
/// private state, ignores late private downloads while private is closed, and leaves all
/// normal-space state intact. (Reopening a fresh private session while an ended session's
/// download still fires updates leaks that download into the new session; pinned separately in
/// `known_bug_reopening_private_session_leaks_prior_sessions_download` for PR A4.)
#[test]
fn end_private_tears_down_live_held_and_preview_pages_before_end_private_while_preserving_normal_state() {
    use lointain_engine::{Download, DownloadState, HELD_BASE, LINK_PREVIEW_BASE};

    let (mut rt, replay) = app(vec![Step::Got(Event::Ready)]);
    settle(&mut rt);

    // 1. Seed normal-space state: live tab, held page, QuickPreview, normal download, history.
    let normal_live = rt.state.open_new_tab(&format!("http://{HOME}")).unwrap();
    let normal_held = rt.state.open_new_tab(&format!("http://{NEXT}")).unwrap();
    settle(&mut rt);
    rt.state.close(normal_held);
    for s in busy_with(1, "typing") {
        let Step::Got(e) = s else { unreachable!() };
        deliver(&mut rt, &replay, e);
    }
    deliver(&mut rt, &replay, Event::OpenUrl("https://external.example/article".into()));
    let quick_key = rt.state.quick_preview.as_ref().expect("normal QuickPreview open").key;
    assert_eq!(quick_key, LINK_PREVIEW_BASE);
    deliver(
        &mut rt,
        &replay,
        Event::Download(Download {
            id: 801,
            tab: normal_live.0,
            name: "normal.pdf".into(),
            path: "/tmp/normal.pdf".into(),
            received: 50,
            total: 100,
            speed: 10,
            state: DownloadState::Going,
            url: "https://normal.example/normal.pdf".into(),
            private: false,
        }),
    );
    let normal_history_before = rt.state.history.clone();

    // 2. Enter private browsing with 2 live tabs, 1 held private page, 1 private LinkPreview,
    //    1 private download, find query, and bar query.
    rt.state.open_private();
    let p_live1 = rt.state.open_new_tab("https://secret.example/1").unwrap();
    let p_live2 = rt.state.open_new_tab("https://secret.example/2").unwrap();
    let p_held = rt.state.open_new_tab("https://secret.example/3").unwrap();
    settle(&mut rt);
    rt.state.close(p_held);
    for s in busy_with(2, "typing") {
        let Step::Got(e) = s else { unreachable!() };
        deliver(&mut rt, &replay, e);
    }
    deliver(&mut rt, &replay, Event::LinkPreview { from: p_live2.0, url: "https://secret-preview.example/".into(), private: true });
    let priv_preview_key = rt.state.link_preview.as_ref().expect("private LinkPreview open").key;
    assert_eq!(priv_preview_key, LINK_PREVIEW_BASE + 1);
    deliver(
        &mut rt,
        &replay,
        Event::Download(Download {
            id: 802,
            tab: p_live1.0,
            name: "secret.zip".into(),
            path: "/tmp/secret.zip".into(),
            received: 20,
            total: 100,
            speed: 10,
            state: DownloadState::Going,
            url: "https://secret.example/secret.zip".into(),
            private: true,
        }),
    );
    rt.state.find.tab = Some(p_live1);
    rt.state.find.searched = "secret-word".into();
    rt.state.bar.query = rune::TextEdit::new("https://secret.example/1");

    // 3. End private browsing and inspect exact command ordering.
    let from = replay.borrow().sent.len();
    rt.state.end_private();
    settle(&mut rt);
    let sent = replay.borrow().sent[from..].to_vec();

    let pos = |cmd: &Command| sent.iter().position(|c| c == cmd).unwrap_or_else(|| panic!("{cmd:?} missing in {sent:?}"));
    let end_idx = pos(&Command::EndPrivate);
    assert!(pos(&Command::CloseTab(priv_preview_key)) < end_idx, "private LinkPreview must close before EndPrivate: {sent:?}");
    assert!(pos(&Command::CloseTab(p_live1.0)) < end_idx, "live private tab 1 must close before EndPrivate: {sent:?}");
    assert!(pos(&Command::CloseTab(p_live2.0)) < end_idx, "live private tab 2 must close before EndPrivate: {sent:?}");
    assert!(pos(&Command::CloseTab(HELD_BASE + 2)) < end_idx, "held private page must close before EndPrivate: {sent:?}");
    assert!(!sent.contains(&Command::CloseTab(HELD_BASE + 1)), "normal held page must not close: {sent:?}");
    assert!(!sent.contains(&Command::CloseTab(quick_key)), "normal QuickPreview must not close: {sent:?}");

    // 4. Zero private leakage; all normal-space state preserved.
    assert!(rt.state.b.private_space().is_none());
    assert!(rt.state.link_preview.is_none());
    assert_eq!(rt.state.quick_preview.as_ref().map(|q| q.key), Some(quick_key), "normal QuickPreview survives");
    assert_eq!(rt.state.held.tabs(), vec![normal_held], "normal held page survives");
    assert!(rt.state.closed.iter().all(|c| c.tab.id == normal_held), "private closed tabs purged");
    assert_eq!(rt.state.downloads.iter().map(|d| d.id).collect::<Vec<_>>(), vec![801], "only normal download survives");
    assert!(rt.state.find.tab.is_none() && rt.state.find.searched.is_empty(), "private find cleared");
    assert!(rt.state.bar.query.text.is_empty(), "private bar query cleared");
    assert_eq!(rt.state.history, normal_history_before, "history untouched by private session");

    // 5. Late private download event arriving while no private session is open is ignored.
    deliver(
        &mut rt,
        &replay,
        Event::Download(Download {
            id: 802,
            tab: p_live1.0,
            name: "secret.zip".into(),
            path: "/tmp/secret.zip".into(),
            received: 80,
            total: 100,
            speed: 10,
            state: DownloadState::Going,
            url: "https://secret.example/secret.zip".into(),
            private: true,
        }),
    );
    assert_eq!(rt.state.downloads.iter().map(|d| d.id).collect::<Vec<_>>(), vec![801], "late private download must not reappear while private is closed");
}

/// Known P1 bug (owner: PR A4): if the user ends Private browsing and opens a fresh Private
/// session while a download from the ended session still reports progress, `events.rs` only guards
/// `d.private && self.b.private_space().is_none()`, so the ended session's download leaks into the
/// new Private session's downloads list.
#[test]
fn known_bug_reopening_private_session_leaks_prior_sessions_download() {
    use lointain_engine::{Download, DownloadState};
    let (mut rt, replay) = app(vec![Step::Got(Event::Ready)]);
    settle(&mut rt);
    rt.state.open_private();
    settle(&mut rt);
    let p_tab = rt.state.open_new_tab("https://secret.example/1").unwrap();
    settle(&mut rt);
    deliver(
        &mut rt,
        &replay,
        Event::Download(Download {
            id: 802,
            tab: p_tab.0,
            name: "secret.zip".into(),
            path: "/tmp/secret.zip".into(),
            received: 20,
            total: 100,
            speed: 10,
            state: DownloadState::Going,
            url: "https://secret.example/secret.zip".into(),
            private: true,
        }),
    );
    rt.state.end_private();
    settle(&mut rt);
    assert!(rt.state.downloads.is_empty());

    // Open a fresh private session and deliver an update for the ended session's download.
    rt.state.open_private();
    settle(&mut rt);
    deliver(
        &mut rt,
        &replay,
        Event::Download(Download {
            id: 802,
            tab: p_tab.0,
            name: "secret.zip".into(),
            path: "/tmp/secret.zip".into(),
            received: 100,
            total: 100,
            speed: 0,
            state: DownloadState::Done,
            url: "https://secret.example/secret.zip".into(),
            private: true,
        }),
    );
    assert_eq!(
        rt.state.downloads.iter().map(|d| d.id).collect::<Vec<_>>(),
        vec![802],
        "This A4 P1 bug looks fixed! Ended private session's download no longer leaks into a new private session. Flip this assertion to assert!(rt.state.downloads.is_empty()), rename this test, and update verify/ledger.tsv."
    );
}
