//! The command bar's sources and ranking. Every result is something the bar can run.

use crate::model::{Browser, SpaceId, TabId};
use crate::url::{self, Typed};

/// A built-in action the bar, keys and mods all reach by its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    NewSpace,
    NewPrivate,
    EndPrivate,
    DeleteSpace,
    NextSpace,
    PrevSpace,
    ToggleSidebar,
    /// The colour and transparency panel at the foot of the sidebar.
    Appearance,
    /// The full native Settings screen inside the page card.
    Settings,
    /// First-run welcome and setup flow (reopenable anytime).
    Welcome,
    CloseTab,
    PinTab,
    MoveTabUp,
    MoveTabDown,
    Reload,
    Back,
    Forward,
    CopyUrl,
    OpenConfig,
    LoadExtension,
    Extensions,
    History,
    Downloads,
    ChromiumSettings,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Print,
    DevTools,
    SplitWith,
    NewTabInSplit,
    FlipSplit,
    SwapSplit,
    Unsplit,
    DismissToast,
    ToastAction,
    Quit,
}

impl Action {
    pub const ALL: [Action; 37] = [
        Action::NewSpace,
        Action::NewPrivate,
        Action::EndPrivate,
        Action::DeleteSpace,
        Action::NextSpace,
        Action::PrevSpace,
        Action::ToggleSidebar,
        Action::Appearance,
        Action::Settings,
        Action::Welcome,
        Action::CloseTab,
        Action::PinTab,
        Action::MoveTabUp,
        Action::MoveTabDown,
        Action::Reload,
        Action::Back,
        Action::Forward,
        Action::CopyUrl,
        Action::OpenConfig,
        Action::LoadExtension,
        Action::Extensions,
        Action::History,
        Action::Downloads,
        Action::ChromiumSettings,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomReset,
        Action::Print,
        Action::DevTools,
        Action::SplitWith,
        Action::NewTabInSplit,
        Action::FlipSplit,
        Action::SwapSplit,
        Action::Unsplit,
        Action::DismissToast,
        Action::ToastAction,
        Action::Quit,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Action::NewSpace => "space.new",
            Action::NewPrivate => "private.open",
            Action::EndPrivate => "private.end",
            Action::DeleteSpace => "space.delete",
            Action::NextSpace => "space.next",
            Action::PrevSpace => "space.prev",
            Action::ToggleSidebar => "sidebar.toggle",
            Action::Appearance => "appearance.open",
            Action::Settings => "settings.open",
            Action::Welcome => "welcome.open",
            Action::CloseTab => "tab.close",
            Action::PinTab => "tab.pin",
            Action::MoveTabUp => "tab.move_up",
            Action::MoveTabDown => "tab.move_down",
            Action::Reload => "page.reload",
            Action::Back => "page.back",
            Action::Forward => "page.forward",
            Action::CopyUrl => "page.copy_url",
            Action::OpenConfig => "config.open",
            Action::LoadExtension => "extensions.load",
            Action::Extensions => "extensions.manage",
            Action::History => "history.open",
            Action::Downloads => "downloads.open",
            Action::ChromiumSettings => "chromium.settings",
            Action::ZoomIn => "page.zoom_in",
            Action::ZoomOut => "page.zoom_out",
            Action::ZoomReset => "page.zoom_reset",
            Action::Print => "page.print",
            Action::DevTools => "page.dev_tools",
            Action::SplitWith => "split.with",
            Action::NewTabInSplit => "split.new_tab",
            Action::FlipSplit => "split.flip",
            Action::SwapSplit => "split.swap",
            Action::Unsplit => "split.end",
            Action::DismissToast => "toast.dismiss",
            Action::ToastAction => "toast.action",
            Action::Quit => "app.quit",
        }
    }
    pub fn from_id(id: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|a| a.id() == id)
    }
    pub fn title(self) -> &'static str {
        match self {
            Action::NewSpace => "New space",
            Action::NewPrivate => "Private browsing",
            Action::EndPrivate => "End private browsing",
            Action::DeleteSpace => "Delete this space",
            Action::NextSpace => "Next space",
            Action::PrevSpace => "Previous space",
            Action::ToggleSidebar => "Toggle sidebar",
            Action::Appearance => "Colour and transparency",
            Action::Settings => "Settings",
            Action::Welcome => "Welcome and setup",
            Action::CloseTab => "Close tab",
            Action::PinTab => "Pin or unpin tab",
            Action::MoveTabUp => "Move tab up",
            Action::MoveTabDown => "Move tab down",
            Action::Reload => "Reload page",
            Action::Back => "Go back",
            Action::Forward => "Go forward",
            Action::CopyUrl => "Copy page URL",
            Action::OpenConfig => "Open config folder",
            Action::LoadExtension => "Load unpacked extension",
            Action::Extensions => "Manage extensions",
            Action::History => "History",
            Action::Downloads => "Downloads",
            Action::ChromiumSettings => "Passwords and privacy",
            Action::ZoomIn => "Zoom in",
            Action::ZoomOut => "Zoom out",
            Action::ZoomReset => "Actual size",
            Action::Print => "Print",
            Action::DevTools => "Developer tools",
            Action::SplitWith => "Split with…",
            Action::NewTabInSplit => "New tab in split",
            Action::FlipSplit => "Flip split: side by side or stacked",
            Action::SwapSplit => "Swap split sides",
            Action::Unsplit => "Separate split tabs",
            Action::DismissToast => "Dismiss notification",
            Action::ToastAction => "Run notification action",
            Action::Quit => "Quit Lointain",
        }
    }
    pub fn keywords(self) -> &'static str {
        match self {
            Action::NewSpace => "create workspace profile",
            Action::NewPrivate => "incognito private secret anonymous",
            Action::EndPrivate => "incognito close private session forget",
            Action::DeleteSpace => "remove close workspace",
            Action::NextSpace | Action::PrevSpace => "workspace switch",
            Action::ToggleSidebar => "hide show collapse",
            Action::Appearance => "color colors colour colours appearance theme glass translucent palette look",
            Action::Settings => "preferences customize options config shortcuts search",
            Action::Welcome => "onboarding setup migrate import browser ai openrouter chatgpt ollama",
            Action::CloseTab => "remove",
            Action::PinTab => "favorite keep",
            Action::MoveTabUp | Action::MoveTabDown => "reorder order sort",
            Action::Reload => "refresh",
            Action::Back | Action::Forward => "history navigate",
            Action::CopyUrl => "link clipboard share",
            Action::OpenConfig => "settings preferences options customize toml mods",
            Action::LoadExtension => "addon plugin install unpacked",
            Action::Extensions => "addon plugin chrome://extensions",
            Action::History => "visited pages past chrome://history",
            Action::Downloads => "files saved chrome://downloads",
            Action::ChromiumSettings => "chromium cookies site permissions autofill chrome://settings",
            Action::ZoomIn => "bigger larger magnify",
            Action::ZoomOut => "smaller",
            Action::ZoomReset => "zoom reset 100",
            Action::Print => "pdf printer",
            Action::DevTools => "dev inspect console debug devtools",
            Action::SplitWith => "split view side by side two pages pair",
            Action::NewTabInSplit => "split view open beside pair",
            Action::FlipSplit => "split rotate horizontal vertical stacked side by side layout",
            Action::SwapSplit => "split switch left right top bottom",
            Action::Unsplit => "split unsplit close single one page",
            Action::DismissToast => "toast notice close clear hide",
            Action::ToastAction => "toast notice undo retry open reload show",
            Action::Quit => "exit app",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Tab(TabId),
    Open(String),
    Search(String),
    Action(Action),
    /// A command a mod registered, by its id.
    Mod(String),
    Space(SpaceId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Tab,
    Open,
    Search,
    History,
    Command,
    Space,
}

impl Kind {
    /// The bar's section heading for rows of this kind.
    pub fn section(self) -> &'static str {
        match self {
            Kind::Tab => "Tabs",
            Kind::Open => "Go to",
            Kind::Search => "Search",
            Kind::History => "History",
            Kind::Command => "Commands",
            Kind::Space => "Spaces",
        }
    }
}

/// Rows of the same kind side by side, so the bar can show them under one heading. The kinds
/// keep the order of their best row and the rows keep their order inside a kind. With
/// `top_hit`, the first row stays apart as the top hit and only the rest are grouped, so what
/// ranked second ("Search" under a one-word tab match) is still one step down.
pub fn group_by_kind(items: Vec<Item>, top_hit: bool) -> Vec<Item> {
    let mut rest = items;
    let mut out = Vec::with_capacity(rest.len());
    if top_hit && !rest.is_empty() {
        out.push(rest.remove(0));
    }
    let mut order: Vec<Kind> = Vec::new();
    for it in &rest {
        if !order.contains(&it.kind) {
            order.push(it.kind);
        }
    }
    for k in order {
        let (mine, others): (Vec<Item>, Vec<Item>) = rest.into_iter().partition(|it| it.kind == k);
        out.extend(mine);
        rest = others;
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: Kind,
    pub title: String,
    pub subtitle: String,
    pub target: Target,
    pub score: i64,
    /// Character indices of `title` that matched, for highlighting.
    pub hits: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub visits: u32,
    pub last: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModCommand {
    pub id: String,
    pub title: String,
    pub keywords: String,
}

pub struct Sources<'a> {
    pub browser: &'a Browser,
    pub history: &'a [HistoryEntry],
    pub mods: &'a [ModCommand],
    pub search_template: &'a str,
    pub search_name: &'a str,
    /// Whether `[downloads] preview_pdfs` is enabled (controls local PDF row labels).
    pub preview_pdfs: bool,
}

/// How well `query` matches `text`. Exact prefix of the text or of a word scores far above a
/// subsequence. `None` when the letters are not all there in order.
pub fn score(query: &str, text: &str) -> Option<(i64, Vec<usize>)> {
    // Every match `score_full` finds needs the query's letters and digits in the text, in order.
    // Most texts lack them (the bar scores every command on each key), so reject those before
    // its costlier passes. `score_skips_only_what_cannot_match` checks the two agree.
    let (q, t) = (query.to_lowercase(), text.to_lowercase());
    let mut rest = t.chars();
    if !q.chars().filter(|c| c.is_alphanumeric()).all(|qc| rest.any(|tc| tc == qc)) {
        return None;
    }
    score_full(query, text)
}

/// [`score`] without its early reject.
fn score_full(query: &str, text: &str) -> Option<(i64, Vec<usize>)> {
    let q: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if q.is_empty() {
        return Some((0, vec![]));
    }
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let ql: String = query.trim().to_lowercase();
    let tl: String = t.iter().collect();
    // Prefix of the whole text.
    if tl.starts_with(&ql) {
        let hits = (0..ql.chars().count()).collect();
        return Some((PREFIX + 100 - t.len().min(100) as i64, hits));
    }
    // The same, ignoring punctuation: "theme moss" is a prefix of "Theme: Moss".
    let (nt, map) = loose(&t);
    let nq = loose(&ql.chars().collect::<Vec<_>>()).0;
    if !nq.is_empty() && nt.len() >= nq.len() && nt[..nq.len()] == nq[..] {
        let hits = map[..nq.len()].iter().zip(&nq).filter(|(_, c)| **c != ' ').map(|(i, _)| *i).collect();
        return Some((PREFIX + 100 - t.len().min(100) as i64 - 1, hits));
    }
    // Prefix of a word.
    let mut start = 0usize;
    for (ci, c) in t.iter().enumerate() {
        let boundary = ci == 0 || !t[ci - 1].is_alphanumeric();
        if boundary && c.is_alphanumeric() {
            let rest: String = t[ci..].iter().collect();
            if rest.starts_with(&ql) {
                let hits = (ci..ci + ql.chars().count()).collect();
                return Some((WORD + 100 - ci.min(100) as i64, hits));
            }
        }
        start = ci;
    }
    let _ = start;
    // Subsequence, rewarding runs and word starts.
    let mut hits = Vec::with_capacity(q.len());
    let mut qi = 0;
    let mut s = 0i64;
    let mut run = 0i64;
    for (ci, c) in t.iter().enumerate() {
        if qi < q.len() && *c == q[qi] {
            let boundary = ci == 0 || !t[ci - 1].is_alphanumeric();
            run = if hits.last().is_some_and(|l: &usize| *l + 1 == ci) { run + 1 } else { 0 };
            s += 10 + run * 8 + if boundary { 12 } else { 0 };
            hits.push(ci);
            qi += 1;
        }
    }
    if qi < q.len() {
        return None;
    }
    let spread = (hits.last().unwrap() - hits[0]) as i64;
    Some((s - spread, hits))
}

/// Fuzzy-only matches never reach this, so any prefix match outranks any fuzzy one.
pub const WORD: i64 = 10_000;
pub const PREFIX: i64 = 20_000;

/// Ranks every source for `query`. An empty query lists the current space's tabs, most recent
/// first, then the commands.
pub fn rank(query: &str, src: &Sources) -> Vec<Item> {
    let q = query.trim();
    let mut out: Vec<Item> = vec![];
    let b = src.browser;

    if q.is_empty() {
        // The tab you are on is not somewhere to go.
        let here = b.current().active;
        let mut tabs: Vec<_> = b.current().ordered().filter(|id| Some(*id) != here).filter_map(|id| b.tab(id)).collect();
        tabs.sort_by_key(|t| std::cmp::Reverse(t.last_active));
        for t in tabs.into_iter().take(8) {
            out.push(Item {
                kind: Kind::Tab,
                title: t.label(),
                subtitle: url::display(&t.url),
                target: Target::Tab(t.id),
                score: t.last_active as i64,
                hits: vec![],
            });
        }
        return out;
    }

    // Typed URL or search goes first when the input reads as a URL; as a fallback otherwise.
    let typed = url::interpret(q);

    for t in same_side(b) {
        let label = t.label();
        // Scattered letters across a long URL are not a match: same rule as commands.
        let best = [score(q, &label), score(q, &url::display(&t.url)).map(|(s, _)| (s - 50, vec![]))]
            .into_iter()
            .flatten()
            .filter(|(s, _)| dense(q, *s))
            .max_by_key(|(s, _)| *s);
        if let Some((s, hits)) = best {
            let space_bonus = if t.space == b.active_space { 30 } else { 0 };
            let sp = b.space(t.space).map(|s| s.name.clone()).unwrap_or_default();
            out.push(Item {
                kind: Kind::Tab,
                title: label,
                subtitle: if t.space == b.active_space { url::display(&t.url) } else { format!("{} · {}", sp, url::display(&t.url)) },
                target: Target::Tab(t.id),
                score: s + 60 + space_bonus + recency(t.last_active, b),
                hits,
            });
        }
    }

    let open_urls: Vec<&str> = same_side(b).map(|t| t.url.as_str()).collect();
    for h in src.history {
        if open_urls.contains(&h.url.as_str()) {
            continue;
        }
        let title = if h.title.is_empty() { url::display(&h.url) } else { h.title.clone() };
        let best = [score(q, &title), score(q, &url::display(&h.url)).map(|(s, _)| (s - 40, vec![]))]
            .into_iter()
            .flatten()
            .filter(|(s, _)| dense(q, *s))
            .max_by_key(|(s, _)| *s);
        if let Some((s, hits)) = best {
            out.push(Item {
                kind: Kind::History,
                title,
                subtitle: url::display(&h.url),
                target: Target::Open(h.url.clone()),
                score: s + (h.visits.min(50) as i64) * 4,
                hits,
            });
        }
    }

    // Lowercased once per key, not once per command: this loop runs on every key typed.
    let ql = q.trim().to_lowercase();
    for a in Action::ALL {
        // Destructive: only for the whole word, never a guess from a few letters.
        if a == Action::DeleteSpace && !ql.split_whitespace().any(|w| w == "delete") {
            continue;
        }
        let words = format!("{} {}", a.title(), a.keywords());
        if let Some((s, hits)) = command_score_lower(q, &ql, a.title(), &words) {
            out.push(Item { kind: Kind::Command, title: a.title().into(), subtitle: "Command".into(), target: Target::Action(a), score: s, hits });
        }
    }
    for m in src.mods {
        let words = format!("{} {}", m.title, m.keywords);
        if let Some((s, hits)) = command_score_lower(q, &ql, &m.title, &words) {
            let subtitle = if m.id.starts_with("look:") {
                "Appearance"
            } else if m.id.starts_with("ext:") {
                "Extension"
            } else {
                "Command"
            };
            out.push(Item { kind: Kind::Command, title: m.title.clone(), subtitle: subtitle.into(), target: Target::Mod(m.id.clone()), score: s, hits });
        }
    }
    for s in &b.spaces {
        if let Some((sc, hits)) = score(q, &s.name) {
            out.push(Item { kind: Kind::Space, title: s.name.clone(), subtitle: "Space".into(), target: Target::Space(s.id), score: sc - 100, hits });
        }
    }

    out.sort_by(|a, b| b.score.cmp(&a.score).then(a.kind.cmp(&b.kind)).then(a.title.cmp(&b.title)));
    out.truncate(9);

    match typed {
        Some(Typed::Url(u)) => {
            // Typing the address of a page that is already open goes to that tab; opening it again
            // is the second row (or ⌘↵).
            let same = |t: &str| url::display(t).trim_end_matches('/') == url::display(&u).trim_end_matches('/');
            let open_tab = same_side(b).filter(|t| same(&t.url)).max_by_key(|t| (t.space == b.active_space, t.last_active)).map(|t| t.id);
            let (title, open_sub, open_new_sub) = if url::is_file(&u) {
                let name = url::decode_file_name(&u).unwrap_or_else(|| url::display(&u));
                let dir = url::decode_parent_dir(&u);
                let with_dir = |label: &str| match &dir {
                    Some(d) => format!("{label} · {d}"),
                    None => label.to_string(),
                };
                if url::is_pdf_url(&u) && src.preview_pdfs {
                    (name, with_dir("Preview PDF"), with_dir("Preview PDF in a new tab"))
                } else {
                    (name, with_dir("Open file"), with_dir("Open file in a new tab"))
                }
            } else {
                (url::display(&u), "Open".into(), "Open in a new tab".into())
            };
            let open = Item { kind: Kind::Open, title, subtitle: open_new_sub, target: Target::Open(u), score: i64::MAX, hits: vec![] };
            match open_tab {
                Some(id) => {
                    let tab = match out.iter().position(|i| i.target == Target::Tab(id)) {
                        Some(i) => out.remove(i),
                        None => {
                            let t = b.tab(id).expect("listed tab exists");
                            Item { kind: Kind::Tab, title: t.label(), subtitle: url::display(&t.url), target: Target::Tab(id), score: i64::MAX, hits: vec![] }
                        }
                    };
                    out.insert(0, tab);
                    out.insert(1, open);
                }
                None => out.insert(0, Item { subtitle: open_sub, ..open }),
            }
        }
        Some(Typed::Search(words)) => {
            let item = Item {
                kind: Kind::Search,
                title: words.clone(),
                subtitle: format!("Search {}", src.search_name),
                target: Target::Search(url::search_url(src.search_template, &words)),
                score: 0,
                hits: vec![],
            };
            let pos = search_position(q, &out);
            out.insert(pos, item);
        }
        None => {}
    }
    out.truncate(9);
    out
}

/// Where the search row goes among the already-sorted non-URL `items` (`0` = top row, `1` = second).
///
/// - No strong match (`score < WORD`): search goes first (`0`).
/// - Several words: search goes first (`0`), unless the input is a strong match on a command
///   (such as `"zoom in"` or `"colour green"`) or an exact title match on an open tab.
/// - Single word with a strong match (prefix or word-prefix of an open tab, history entry,
///   command or space): that match stays on top and search goes second (`1`), keeping any
///   contiguous group of appearance picker rows (`look:`) together before search.
pub fn search_position(query: &str, items: &[Item]) -> usize {
    let q = query.trim();
    let Some(top) = items.first() else { return 0 };
    if top.score < WORD {
        return 0;
    }
    if q.split_whitespace().count() > 1 {
        let command = top.kind == Kind::Command;
        let exact_tab = top.kind == Kind::Tab && top.title.trim().eq_ignore_ascii_case(q);
        return usize::from(command || exact_tab);
    }
    let look_group = items[1..]
        .iter()
        .take_while(|i| i.score >= WORD && matches!(&i.target, Target::Mod(id) if id.starts_with("look:")))
        .count();
    (1 + look_group).min(8)
}

/// Inserts search suggestion rows directly under the `Kind::Search` row in `items`, never
/// replacing row 0. Duplicates of the search query or earlier suggestions are skipped, and the
/// result stays within the bar's 9-row cap.
pub fn insert_suggestions(items: &mut Vec<Item>, suggestions: &[String], search_template: &str, search_name: &str) {
    if suggestions.is_empty() {
        return;
    }
    let Some(pos) = items.iter().position(|i| i.kind == Kind::Search) else {
        return;
    };
    let query_lower = items[pos].title.trim().to_lowercase();
    let subtitle = format!("Search {search_name}");
    let mut seen: Vec<String> = vec![query_lower];
    let mut rows: Vec<Item> = Vec::with_capacity(suggestions.len().min(crate::suggest::MAX_SUGGESTIONS));
    for s in suggestions {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_lowercase();
        if seen.iter().any(|p| p == &lower) {
            continue;
        }
        seen.push(lower);
        rows.push(Item {
            kind: Kind::Search,
            title: trimmed.to_string(),
            subtitle: subtitle.clone(),
            target: Target::Search(url::search_url(search_template, trimmed)),
            score: 0,
            hits: vec![],
        });
        if rows.len() >= crate::suggest::MAX_SUGGESTIONS {
            break;
        }
    }
    if rows.is_empty() {
        return;
    }
    items.splice(pos + 1..pos + 1, rows);
    items.truncate(9);
}

/// An inline host completion from visited history (e.g. `"gi"` → `"github.com"` with suffix
/// `"thub.com"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub host: String,
    pub suffix: String,
    pub url: String,
}

/// Completes `query` from the start of a visited `http`/`https` host, ranked by visits and
/// recency. Never completes empty input, input with whitespace, exact matches (empty suffix), or
/// matches in the middle of a host.
pub fn inline_completion(query: &str, history: &[HistoryEntry]) -> Option<Completion> {
    if query.is_empty()
        || history.is_empty()
        || query.chars().any(char::is_whitespace)
        || query.bytes().any(|b| matches!(b, b'/' | b'?' | b'#' | b':'))
    {
        return None;
    }
    let ql = query.to_lowercase();
    let newest = history.iter().map(|h| h.last).max().unwrap_or(0);
    let mut by_host: std::collections::HashMap<String, (u32, u64, bool)> = std::collections::HashMap::new();
    for h in history {
        let https = if h.url.starts_with("https://") {
            true
        } else if h.url.starts_with("http://") {
            false
        } else {
            continue;
        };
        let Some(host) = url::host(&h.url) else { continue };
        let host = host.to_lowercase();
        if !host.starts_with(&ql) || host.len() <= ql.len() {
            continue;
        }
        let entry = by_host.entry(host).or_insert((0, 0, false));
        entry.0 = entry.0.saturating_add(h.visits.max(1));
        entry.1 = entry.1.max(h.last);
        entry.2 |= https;
    }
    let (host, (_, _, https)) = by_host.into_iter().max_by(|(ha, (va, la, _)), (hb, (vb, lb, _))| {
        let rank_score = |v: u32, l: u64| (v as u64).saturating_mul(4) + 20u64.saturating_sub(newest.saturating_sub(l));
        rank_score(*va, *la)
            .cmp(&rank_score(*vb, *lb))
            .then(va.cmp(vb))
            .then(la.cmp(lb))
            .then(hb.len().cmp(&ha.len()))
            .then(hb.cmp(ha))
    })?;
    let suffix = host.strip_prefix(&ql)?.to_string();
    let url = format!("{}://{host}", if https { "https" } else { "http" });
    Some(Completion { host, suffix, url })
}

/// `t` with punctuation dropped and spaces collapsed, plus where each kept char came from.
fn loose(t: &[char]) -> (Vec<char>, Vec<usize>) {
    let mut out = Vec::with_capacity(t.len());
    let mut map = Vec::with_capacity(t.len());
    for (i, c) in t.iter().enumerate() {
        if c.is_alphanumeric() {
            out.push(*c);
            map.push(i);
        } else if c.is_whitespace() && out.last().is_some_and(|l: &char| *l != ' ') {
            out.push(' ');
            map.push(i);
        }
    }
    while out.last() == Some(&' ') {
        out.pop();
        map.pop();
    }
    (out, map)
}

/// A command matches on its title, or on a keyword that starts with the query. Scattered
/// letters across keywords ("arc" in "toggle sidebar … recent") are noise, not a match.
/// [`command_score`] with the query already trimmed and lowercased (`ql`), once per key.
fn command_score_lower(q: &str, ql: &str, title: &str, words: &str) -> Option<(i64, Vec<usize>)> {
    // A whole keyword ("settings" for Open config folder) is as strong as a title prefix.
    // The whole title typed ("history") beats a command that only lists it as a keyword.
    let tl = if ql.len() >= 3 { title.to_lowercase() } else { String::new() };
    if ql.len() >= 3 && tl == ql {
        return Some((WORD + 100, vec![]));
    }
    // A whole word of the title ("paper" in "Theme: Paper") beats a command that only has it
    // as a keyword.
    if ql.len() >= 3 && tl.split(|c: char| !c.is_alphanumeric()).any(|w| w == ql) {
        let hits = score(q, title).map(|(_, h)| h).unwrap_or_default();
        return Some((WORD + 75, hits));
    }
    if ql.len() >= 3 && words.to_lowercase().split_whitespace().any(|w| w == ql) {
        return Some((WORD + 50, vec![]));
    }
    score(q, title).filter(|(s, _)| dense(q, *s)).or_else(|| score(q, words).filter(|(s, _)| *s >= WORD).map(|(s, _)| (s - 200, vec![])))
}

/// A subsequence match counts when most typed letters land on word starts or in runs.
fn dense(q: &str, s: i64) -> bool {
    let n = q.chars().filter(|c| !c.is_whitespace()).count() as i64;
    n < 2 || s >= WORD || s >= 18 * n
}

fn recency(last: u64, b: &Browser) -> i64 {
    let newest = b.tabs.values().map(|t| t.last_active).max().unwrap_or(0);
    40 - (newest.saturating_sub(last) as i64).min(40)
}

#[cfg(test)]
mod tests;

/// The open tabs on the current space's side of the private line: from the private space only
/// private tabs, from a normal space only normal ones. A private page never shows in a normal
/// space's bar, and typing an address in private never jumps out to a signed-in normal tab.
fn same_side(b: &Browser) -> impl Iterator<Item = &crate::model::Tab> {
    // One lookup for the private space, then an id compare per tab: this runs on every key.
    let private = b.private_space();
    let inside = private.is_some_and(|p| p == b.active_space);
    b.tabs.values().filter(move |t| (Some(t.space) == private) == inside)
}
