//! Command bar scope chips and Tab follow-ups: pure state machine and follow-up row builders.
//!
//! Two Tab follow-up paths keep the bar calm and predictable:
//! - **Empty bar + Tab**: opens a blue Search target picker (`BarScope::SearchPicker`) to choose an
//!   engine, site, split search, or private search, then transitions to `BarScope::SearchQuery` so
//!   you can type your query directly into that target.
//! - **Command at row 0 + Tab**: locks a lilac (or rose for Delete space) Command chip
//!   (`BarScope::Command`) with a tailored follow-up (name a new space, pick colour/transparency,
//!   pick a split tab, move a tab, confirm deleting a space, etc.).
//!
//! Typing a normal search query (e.g. `"rust async"`) stays unscoped with no pill clutter and runs
//! on Enter; inline host completion (`"gi"` -> `"github.com"`) keeps `Tab` / `→` to accept.

use crate::commands::{self, Action, Item, Kind, Target};
use crate::model::{Browser, SpaceId, TabId};
use crate::url;

/// A search target chosen from `BarScope::SearchPicker`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchTarget {
    /// Configured default search engine in `config.toml`.
    Default,
    /// Configured default engine, opened beside the active tab in a split.
    Split,
    /// Configured default engine, opened in private browsing.
    Private,
    /// A built-in engine or reference site (`"DuckDuckGo"`, `"Google"`, `"Kagi"`, `"Wikipedia"`, `"GitHub"`).
    Site(&'static str),
}

/// A locked scope chip in the command bar, entered via Tab on an empty bar or a Command at row 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BarScope {
    /// Empty bar + Tab: pick a search engine, site, split search, or private search.
    SearchPicker,
    /// After picking a target from `SearchPicker`: type the query to search on `target`.
    SearchQuery { target: SearchTarget },
    /// Command at row 0 + Tab: locked to a command-specific follow-up flow.
    Command(CommandScope),
}

/// Which command follow-up flow is active inside `BarScope::Command`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandScope {
    /// Name a new space before creating it.
    NewSpace,
    /// Pick a palette colour, custom `#hex`, or transparency level.
    Appearance,
    /// Pick another tab of this space to open beside the active one.
    SplitWith,
    /// Move the active tab to another space, reorder it, or pin/unpin it.
    MoveTab,
    /// Explicit confirmation before deleting the active space.
    DeleteSpace,
    /// Pick Zoom in, Zoom out, or Actual size.
    Zoom,
    /// Jump to any normal space.
    Spaces,
    /// Open or manage extensions.
    Extensions,
    /// Single-step built-in action with a summary and explicit run/cancel confirmation.
    SingleAction(Action),
    /// Single-step mod/extension command with confirmation.
    SingleMod { id: String, title: String, subtitle: String },
}

/// What picking a follow-up row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FollowupTarget {
    /// Transition from `SearchPicker` into `SearchQuery { target }` so the user types their query.
    PickSearch(SearchTarget),
    /// Informational prompt row (e.g. while `SearchQuery` input is still empty); Enter stays open.
    Prompt,
    /// Open a search URL in a new tab (or current tab in Edit mode).
    Search(String),
    /// Open a search URL beside the active tab in a split.
    SearchSplit(String),
    /// Open a search URL in private browsing.
    SearchPrivate(String),
    /// Create a new space with the given name and switch to it.
    CreateSpace(String),
    /// Confirmed deletion of the current space.
    ConfirmDeleteSpace,
    /// Pair the active tab with this tab in a split.
    SplitWithTab(TabId),
    /// Run a built-in action.
    Action(Action),
    /// Run a mod/appearance/move/extension command by id.
    Mod(String),
    /// Switch to a space.
    Space(SpaceId),
    /// Pop one scope level back (or restore the prior query) without running anything.
    Cancel,
}

/// One row shown inside a locked `BarScope`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FollowupItem {
    pub kind: Kind,
    pub title: String,
    pub subtitle: String,
    pub action_label: &'static str,
    pub target: FollowupTarget,
    /// Short engine/command tag for filtering and visual hierarchy (e.g. `"Default"`, `"Split"`).
    pub badge: Option<&'static str>,
    /// Optional section header shown when a new group begins in the unfiltered follow-up list.
    pub group: Option<&'static str>,
    pub danger: bool,
}

/// Which visual mode the command bar is currently expressing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualMode {
    Neutral,
    Query,
    Command,
    Danger,
}

/// The active visual mode for the command bar given an optional locked scope and the currently
/// highlighted row.
pub fn visual_mode(scope: Option<&BarScope>, selected: Option<&Item>, query: &str) -> VisualMode {
    if let Some(sc) = scope {
        return match sc {
            BarScope::SearchPicker | BarScope::SearchQuery { .. } => VisualMode::Query,
            BarScope::Command(CommandScope::DeleteSpace) => VisualMode::Danger,
            BarScope::Command(_) => VisualMode::Command,
        };
    }
    if query.trim().is_empty() {
        return VisualMode::Neutral;
    }
    match selected.map(|i| (&i.kind, &i.target)) {
        Some((Kind::Search, _)) => VisualMode::Query,
        Some((Kind::Command, Target::Action(Action::DeleteSpace))) => VisualMode::Danger,
        Some((Kind::Command, _)) => VisualMode::Command,
        _ => VisualMode::Neutral,
    }
}

/// Pure transition: attempts to enter a follow-up scope when the user presses `Tab`.
///
/// Preconditions:
/// - Must not already be in a scope (`current_scope.is_none()`).
/// - Must not have an active inline host completion (`!has_completion`, because `Tab` accepts it).
/// - Must be on row 0 (`sel == 0`).
/// - Either the bar input is empty (`query.trim().is_empty()` -> `BarScope::SearchPicker`),
///   or row 0 is a Command (`Kind::Command` -> `BarScope::Command`).
///
/// Typing a normal search query (`Kind::Search` with non-empty text) does NOT enter a scope on
/// `Tab` — just press `Enter` to search.
///
/// Returns `Some((new_scope, saved_query))` on success, `None` when refused.
pub fn enter_scope(
    current_scope: Option<&BarScope>,
    row0: Option<&Item>,
    query: &str,
    sel: usize,
    has_completion: bool,
) -> Option<(BarScope, String)> {
    if current_scope.is_some() || has_completion || sel != 0 {
        return None;
    }
    if query.trim().is_empty() {
        return Some((BarScope::SearchPicker, String::new()));
    }
    let item = row0?;
    let saved = query.to_string();
    match (&item.kind, &item.target) {
        (Kind::Command, Target::Action(a)) => {
            let cmd = command_scope_for_action(*a);
            Some((BarScope::Command(cmd), saved))
        }
        (Kind::Command, Target::Mod(id)) => {
            let cmd = if id.starts_with("look:") {
                CommandScope::Appearance
            } else if id.starts_with("move-tab:") {
                CommandScope::MoveTab
            } else {
                CommandScope::SingleMod {
                    id: id.clone(),
                    title: item.title.clone(),
                    subtitle: item.subtitle.clone(),
                }
            };
            Some((BarScope::Command(cmd), saved))
        }
        _ => None,
    }
}

/// Pure transition: pops one scope level on Backspace (when input is empty) or Escape.
///
/// Returns `Some((next_scope, next_input, next_saved_query))`:
/// - `SearchQuery` pops back to `SearchPicker` and preserves any non-empty `active_input` inside
///   `next_saved_query` so changing engines never throws away what the user typed.
/// - `SearchPicker` pops back to unscoped (`None`) and restores any preserved `saved_query`.
/// - `Command(_)` pops back to unscoped (`None`) and restores `saved_query` verbatim.
/// - `None` returns `None` (refused).
pub fn pop_scope(
    current_scope: Option<&BarScope>,
    active_input: &str,
    saved_query: &str,
) -> Option<(Option<BarScope>, String, String)> {
    match current_scope? {
        BarScope::SearchQuery { .. } => {
            let kept = if !active_input.trim().is_empty() {
                active_input.to_string()
            } else {
                saved_query.to_string()
            };
            Some((Some(BarScope::SearchPicker), String::new(), kept))
        }
        BarScope::SearchPicker => Some((None, saved_query.to_string(), String::new())),
        BarScope::Command(_) => Some((None, saved_query.to_string(), String::new())),
    }
}

fn command_scope_for_action(a: Action) -> CommandScope {
    match a {
        Action::NewSpace => CommandScope::NewSpace,
        Action::Appearance => CommandScope::Appearance,
        Action::SplitWith => CommandScope::SplitWith,
        Action::MoveTabUp | Action::MoveTabDown => CommandScope::MoveTab,
        Action::DeleteSpace => CommandScope::DeleteSpace,
        Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => CommandScope::Zoom,
        Action::NextSpace | Action::PrevSpace => CommandScope::Spaces,
        Action::Extensions | Action::LoadExtension => CommandScope::Extensions,
        other => CommandScope::SingleAction(other),
    }
}

/// Built-in alternative search targets offered in `SearchPicker` (never duplicating the configured
/// default engine).
const SEARCH_TARGETS: [(&str, &str, &str); 5] = [
    ("DuckDuckGo", "https://duckduckgo.com/?q={}", "duckduckgo.com"),
    ("Google", "https://www.google.com/search?q={}", "google.com"),
    ("Kagi", "https://kagi.com/search?q={}", "kagi.com"),
    ("Wikipedia", "https://en.wikipedia.org/w/index.php?search={}", "wikipedia.org"),
    ("GitHub", "https://github.com/search?q={}", "github.com"),
];

fn site_info(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    SEARCH_TARGETS.into_iter().find(|(n, _, _)| n.eq_ignore_ascii_case(name))
}

/// Short label shown inside the locked scope chip in the bar header.
pub fn chip_label(scope: &BarScope, default_name: &str, saved_query: &str) -> String {
    match scope {
        BarScope::SearchPicker => {
            let kept = saved_query.trim();
            if kept.is_empty() {
                "Search".into()
            } else if kept.chars().count() > 22 {
                let head: String = kept.chars().take(21).collect();
                format!("“{head}…”")
            } else {
                format!("“{kept}”")
            }
        }
        BarScope::SearchQuery { target } => match target {
            SearchTarget::Default => default_name.to_string(),
            SearchTarget::Split => "Split".into(),
            SearchTarget::Private => "Private".into(),
            SearchTarget::Site(name) => (*name).to_string(),
        },
        BarScope::Command(cmd) => match cmd {
            CommandScope::NewSpace => "New space".into(),
            CommandScope::Appearance => "Colour & transparency".into(),
            CommandScope::SplitWith => "Split with".into(),
            CommandScope::MoveTab => "Move tab".into(),
            CommandScope::DeleteSpace => "Delete space".into(),
            CommandScope::Zoom => "Zoom".into(),
            CommandScope::Spaces => "Switch space".into(),
            CommandScope::Extensions => "Extensions".into(),
            CommandScope::SingleAction(a) => a.title().into(),
            CommandScope::SingleMod { title, .. } => title.clone(),
        },
    }
}

/// Placeholder text inside the follow-up input field for `scope`.
pub fn placeholder(scope: &BarScope) -> &'static str {
    match scope {
        BarScope::SearchPicker => "Choose where to search…",
        BarScope::SearchQuery { target } => match target {
            SearchTarget::Split => "Type a search to open beside…",
            SearchTarget::Private => "Type a private search…",
            SearchTarget::Default | SearchTarget::Site(_) => "Type your search…",
        },
        BarScope::Command(cmd) => match cmd {
            CommandScope::NewSpace => "Name this space…",
            CommandScope::Appearance => "Colour, #hex, or transparency…",
            CommandScope::SplitWith => "Pick a tab to open beside…",
            CommandScope::MoveTab => "Choose a space or tab action…",
            CommandScope::DeleteSpace => "Confirm or press Esc…",
            CommandScope::Zoom => "Zoom in, out, or actual size…",
            CommandScope::Spaces => "Filter spaces…",
            CommandScope::Extensions => "Pick an extension or manage…",
            CommandScope::SingleAction(_) | CommandScope::SingleMod { .. } => "Press Enter to run, or Backspace",
        },
    }
}

/// Footer hint verb shown for Tab when unscoped and row 0 can enter a scope or accept completion.
pub fn tab_hint(row0: Option<&Item>, query: &str, has_completion: bool) -> Option<&'static str> {
    if has_completion {
        return Some("complete");
    }
    if query.trim().is_empty() {
        return Some("search engines");
    }
    let item = row0?;
    match (&item.kind, &item.target) {
        (Kind::Command, Target::Action(Action::NewSpace)) => Some("name"),
        (Kind::Command, Target::Action(Action::Appearance)) => Some("pick"),
        (Kind::Command, Target::Mod(id)) if id.starts_with("look:") => Some("pick"),
        (Kind::Command, Target::Action(Action::DeleteSpace)) => Some("confirm"),
        (Kind::Command, Target::Action(Action::SplitWith | Action::MoveTabUp | Action::MoveTabDown | Action::ZoomIn | Action::ZoomOut | Action::ZoomReset | Action::NextSpace | Action::PrevSpace | Action::Extensions | Action::LoadExtension)) => Some("options"),
        (Kind::Command, Target::Mod(id)) if id.starts_with("move-tab:") => Some("options"),
        (Kind::Command, _) => Some("details"),
        _ => None,
    }
}

/// Builds the search target rows for `BarScope::SearchPicker` (entered via Tab on an empty bar).
/// Leads with alternative engines and reference sites (never duplicating the configured default
/// engine, since typing directly in the plain bar already searches it), followed by split and
/// private search modes when applicable.
pub fn search_picker_followups(
    filter: &str,
    carried_query: &str,
    default_name: &str,
    default_template: &str,
    in_private: bool,
    has_active_tab: bool,
) -> Vec<FollowupItem> {
    let default_host = url::host(default_template).unwrap_or_default().to_ascii_lowercase();
    let kept = carried_query.trim();
    let mut rows = Vec::with_capacity(8);

    // 1. Alternative engines & reference sites lead (skip the configured default engine so row 0
    //    is always a real choice, not a duplicate of typing in the plain bar).
    for (name, _tpl, host) in SEARCH_TARGETS {
        if name.eq_ignore_ascii_case(default_name) || (!default_host.is_empty() && (default_host == host || default_host.ends_with(&format!(".{host}")))) {
            continue;
        }
        let subtitle = if kept.is_empty() {
            host.to_string()
        } else {
            format!("{host} · “{kept}”")
        };
        rows.push(FollowupItem {
            kind: Kind::Search,
            title: name.to_string(),
            subtitle,
            action_label: if kept.is_empty() { "Select" } else { "Search" },
            target: FollowupTarget::PickSearch(SearchTarget::Site(name)),
            badge: None,
            group: Some("SEARCH ON"),
            danger: false,
        });
    }

    // 2. Special search modes with the default engine (split and private).
    if has_active_tab {
        let subtitle = if kept.is_empty() {
            format!("Open {default_name} results beside this tab")
        } else {
            format!("Open “{kept}” beside this tab")
        };
        rows.push(FollowupItem {
            kind: Kind::Search,
            title: "Search in a split".into(),
            subtitle,
            action_label: if kept.is_empty() { "Select" } else { "Open beside" },
            target: FollowupTarget::PickSearch(SearchTarget::Split),
            badge: None,
            group: Some("OPEN AS"),
            danger: false,
        });
    }
    if !in_private {
        let subtitle = if kept.is_empty() {
            format!("Open {default_name} results in a private tab")
        } else {
            format!("Open “{kept}” in a private tab")
        };
        rows.push(FollowupItem {
            kind: Kind::Search,
            title: "Search privately".into(),
            subtitle,
            action_label: if kept.is_empty() { "Select" } else { "Private" },
            target: FollowupTarget::PickSearch(SearchTarget::Private),
            badge: None,
            group: Some("OPEN AS"),
            danger: false,
        });
    }

    let filtered = filter_followups(rows, filter);
    let extra = filter.trim();
    if filtered.is_empty() && !extra.is_empty() {
        // Zero-dead-end fallback: if the typed words don't match an engine name, search them directly.
        let mut out = vec![FollowupItem {
            kind: Kind::Search,
            title: format!("Search {default_name} for “{extra}”"),
            subtitle: "Search directly".into(),
            action_label: "Search",
            target: FollowupTarget::Search(url::search_url(default_template, extra)),
            badge: None,
            group: None,
            danger: false,
        }];
        if !in_private {
            out.push(FollowupItem {
                kind: Kind::Search,
                title: format!("Search {default_name} privately for “{extra}”"),
                subtitle: "Open in a private tab".into(),
                action_label: "Private",
                target: FollowupTarget::SearchPrivate(url::search_url(default_template, extra)),
                badge: None,
                group: None,
                danger: false,
            });
        }
        return out;
    }
    filtered
}

/// Builds the follow-up rows for `BarScope::SearchQuery { target }` as the user types their query.
pub fn search_query_followups(
    target: SearchTarget,
    query: &str,
    default_name: &str,
    default_template: &str,
) -> Vec<FollowupItem> {
    let q = query.trim();
    let (label, template, host, action_label) = match target {
        SearchTarget::Default => (
            default_name,
            default_template,
            url::host(default_template).unwrap_or_else(|| default_name.to_string()),
            "Search",
        ),
        SearchTarget::Split => (
            default_name,
            default_template,
            format!("Open beside this tab · {default_name}"),
            "Open beside",
        ),
        SearchTarget::Private => (
            default_name,
            default_template,
            format!("Open in a private tab · {default_name}"),
            "Private",
        ),
        SearchTarget::Site(name) => {
            if let Some((n, tpl, h)) = site_info(name) {
                (n, tpl, h.to_string(), "Search")
            } else {
                (default_name, default_template, default_name.to_string(), "Search")
            }
        }
    };

    if q.is_empty() {
        let prompt_title = match target {
            SearchTarget::Split => format!("Type a search to open beside ({label})"),
            SearchTarget::Private => format!("Type a private search ({label})"),
            SearchTarget::Default | SearchTarget::Site(_) => format!("Type what to search on {label}"),
        };
        return vec![
            FollowupItem {
                kind: Kind::Search,
                title: prompt_title,
                subtitle: host,
                action_label: "Type above",
                target: FollowupTarget::Prompt,
                badge: None,
                group: None,
                danger: false,
            },
            FollowupItem {
                kind: Kind::Command,
                title: "Change search target".into(),
                subtitle: "Back to engines and sites (or press Backspace)".into(),
                action_label: "Back",
                target: FollowupTarget::Cancel,
                badge: None,
                group: None,
                danger: false,
            },
        ];
    }

    let built = url::search_url(template, q);
    let (title, ft) = match target {
        SearchTarget::Split => (format!("Search {label} in a split for “{q}”"), FollowupTarget::SearchSplit(built)),
        SearchTarget::Private => (format!("Search {label} privately for “{q}”"), FollowupTarget::SearchPrivate(built)),
        SearchTarget::Default | SearchTarget::Site(_) => (format!("Search {label} for “{q}”"), FollowupTarget::Search(built)),
    };
    vec![FollowupItem {
        kind: Kind::Search,
        title,
        subtitle: host,
        action_label,
        target: ft,
        badge: None,
        group: None,
        danger: false,
    }]
}

/// Builds the follow-up rows for `CommandScope::NewSpace`, using `filter` as the space name.
pub fn new_space_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let default_n = browser.spaces.iter().filter(|s| !s.private).count() + 1;
    let typed = filter.trim();
    let name = if typed.is_empty() { format!("Space {default_n}") } else { typed.to_string() };
    vec![
        FollowupItem {
            kind: Kind::Space,
            title: format!("Create space “{name}”"),
            subtitle: if typed.is_empty() {
                "Type a name above, or press Enter for the default".into()
            } else {
                "New space, switched to immediately".into()
            },
            action_label: "Create",
            target: FollowupTarget::CreateSpace(name),
            badge: None,
            group: None,
            danger: false,
        },
        cancel_row(),
    ]
}

/// Builds the confirmation rows for `CommandScope::DeleteSpace`. Always includes Cancel.
pub fn delete_space_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let sp = browser.current();
    let n = sp.pinned.len() + sp.tabs.len();
    let only_normal = !sp.private && browser.spaces.iter().filter(|s| !s.private).count() <= 1;
    let mut rows = vec![];
    if only_normal {
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: format!("“{}” is your only space", sp.name),
            subtitle: "Create another space before deleting this one".into(),
            action_label: "Back",
            target: FollowupTarget::Cancel,
            badge: Some("Protected"),
            group: None,
            danger: false,
        });
        return rows;
    }
    let subtitle = if sp.private {
        format!("Closes {n} private tab{} and clears cookies", if n == 1 { "" } else { "s" })
    } else if n == 0 {
        "Empty space — removes it immediately".into()
    } else {
        format!("Closes {n} tab{} (⇧⌘T reopens them)", if n == 1 { "" } else { "s" })
    };
    rows.push(FollowupItem {
        kind: Kind::Command,
        title: if sp.private { "End private browsing".into() } else { format!("Delete “{}”", sp.name) },
        subtitle,
        action_label: "Delete",
        target: FollowupTarget::ConfirmDeleteSpace,
        badge: Some("Confirm"),
        group: None,
        danger: true,
    });
    rows.push(cancel_row());
    let filtered = filter_followups(rows.clone(), filter);
    if filtered.is_empty() { rows } else { filtered }
}

/// Builds follow-up rows for `CommandScope::SplitWith` (other open tabs of this space).
pub fn split_with_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let active = browser.current().active;
    let mut tabs: Vec<_> = browser
        .current()
        .ordered()
        .filter(|t| Some(*t) != active)
        .filter_map(|t| browser.tab(t))
        .collect();
    tabs.sort_by_key(|t| std::cmp::Reverse(t.last_active));
    let mut rows: Vec<FollowupItem> = tabs
        .into_iter()
        .map(|t| FollowupItem {
            kind: Kind::Tab,
            title: t.label(),
            subtitle: url::display(&t.url),
            action_label: "Open beside",
            target: FollowupTarget::SplitWithTab(t.id),
            badge: Some("Tab"),
            group: None,
            danger: false,
        })
        .collect();
    if rows.is_empty() {
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: "New tab in split".into(),
            subtitle: "No other tabs in this space — open a new page beside this one".into(),
            action_label: "Open",
            target: FollowupTarget::Action(Action::NewTabInSplit),
            badge: Some("Split"),
            group: None,
            danger: false,
        });
        rows.push(cancel_row());
        return rows;
    }
    filter_followups(rows, filter)
}

/// Builds follow-up rows for `CommandScope::MoveTab`.
pub fn move_tab_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let mut rows = vec![];
    if browser.current().active.is_some() {
        for sp in &browser.spaces {
            if sp.id != browser.active_space && sp.private == browser.in_private() {
                rows.push(FollowupItem {
                    kind: Kind::Space,
                    title: format!("Move tab to {}", sp.name),
                    subtitle: "Send the active tab to this space".into(),
                    action_label: "Move",
                    target: FollowupTarget::Mod(format!("move-tab:{}", sp.id.0)),
                    badge: None,
                    group: Some("MOVE TO SPACE"),
                    danger: false,
                });
            }
        }
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: Action::MoveTabUp.title().into(),
            subtitle: "Move one slot up in this space".into(),
            action_label: "Move",
            target: FollowupTarget::Action(Action::MoveTabUp),
            badge: None,
            group: Some("THIS SPACE"),
            danger: false,
        });
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: Action::MoveTabDown.title().into(),
            subtitle: "Move one slot down in this space".into(),
            action_label: "Move",
            target: FollowupTarget::Action(Action::MoveTabDown),
            badge: None,
            group: Some("THIS SPACE"),
            danger: false,
        });
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: Action::PinTab.title().into(),
            subtitle: "Pin or unpin the active tab".into(),
            action_label: "Toggle",
            target: FollowupTarget::Action(Action::PinTab),
            badge: None,
            group: Some("THIS SPACE"),
            danger: false,
        });
    } else {
        rows.push(cancel_row());
    }
    filter_followups(rows, filter)
}

/// Builds follow-up rows for `CommandScope::Zoom`.
pub fn zoom_followups(filter: &str) -> Vec<FollowupItem> {
    let rows = vec![
        FollowupItem {
            kind: Kind::Command,
            title: Action::ZoomIn.title().into(),
            subtitle: "Make page larger".into(),
            action_label: "Run",
            target: FollowupTarget::Action(Action::ZoomIn),
            badge: Some("+"),
            group: None,
            danger: false,
        },
        FollowupItem {
            kind: Kind::Command,
            title: Action::ZoomOut.title().into(),
            subtitle: "Make page smaller".into(),
            action_label: "Run",
            target: FollowupTarget::Action(Action::ZoomOut),
            badge: Some("−"),
            group: None,
            danger: false,
        },
        FollowupItem {
            kind: Kind::Command,
            title: Action::ZoomReset.title().into(),
            subtitle: "Reset page zoom to 100%".into(),
            action_label: "Run",
            target: FollowupTarget::Action(Action::ZoomReset),
            badge: Some("100%"),
            group: None,
            danger: false,
        },
    ];
    filter_followups(rows, filter)
}

/// Builds follow-up rows for `CommandScope::Spaces`.
pub fn space_followups(browser: &Browser, filter: &str) -> Vec<FollowupItem> {
    let mut rows: Vec<FollowupItem> = browser
        .spaces
        .iter()
        .filter(|s| !s.private)
        .map(|s| {
            let n = s.pinned.len() + s.tabs.len();
            let here = s.id == browser.active_space;
            FollowupItem {
                kind: Kind::Space,
                title: s.name.clone(),
                subtitle: if here {
                    format!("Current space · {n} tab{}", if n == 1 { "" } else { "s" })
                } else {
                    format!("{n} tab{}", if n == 1 { "" } else { "s" })
                },
                action_label: if here { "Current" } else { "Switch" },
                target: FollowupTarget::Space(s.id),
                badge: Some("Space"),
                group: None,
                danger: false,
            }
        })
        .collect();
    rows.push(FollowupItem {
        kind: Kind::Command,
        title: Action::NewSpace.title().into(),
        subtitle: "Create a new space".into(),
        action_label: "Create",
        target: FollowupTarget::Action(Action::NewSpace),
        badge: Some("New"),
        group: None,
        danger: false,
    });
    filter_followups(rows, filter)
}

/// Builds follow-up rows for a single-step built-in action or mod command.
pub fn single_command_followups(
    title: String,
    subtitle: String,
    target: FollowupTarget,
) -> Vec<FollowupItem> {
    vec![
        FollowupItem {
            kind: Kind::Command,
            title: format!("Run “{title}”"),
            subtitle,
            action_label: "Run",
            target,
            badge: None,
            group: None,
            danger: false,
        },
        cancel_row(),
    ]
}

fn cancel_row() -> FollowupItem {
    FollowupItem {
        kind: Kind::Command,
        title: "Cancel".into(),
        subtitle: "Return to your previous query (or press Esc)".into(),
        action_label: "Back",
        target: FollowupTarget::Cancel,
        badge: None,
        group: None,
        danger: false,
    }
}

/// Filters `rows` by `filter` using the command bar's own scorer, preserving order on ties.
pub fn filter_followups(rows: Vec<FollowupItem>, filter: &str) -> Vec<FollowupItem> {
    let q = filter.trim();
    if q.is_empty() {
        return rows.into_iter().take(12).collect();
    }
    let mut scored: Vec<(i64, usize, FollowupItem)> = rows
        .into_iter()
        .enumerate()
        .filter_map(|(idx, it)| {
            let text = format!("{} {} {}", it.title, it.subtitle, it.badge.unwrap_or(""));
            let (s, _) = commands::score(q, &text)?;
            Some((s, idx, it))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(12).map(|(_, _, it)| it).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{Sources, rank};
    use proptest::prelude::*;

    fn sample_browser() -> Browser {
        let mut b = Browser::first_run(&["Personal".into(), "Work".into()]);
        let sp = b.active_space;
        let t1 = b.new_tab(sp, "https://example.com").unwrap();
        b.tab_mut(t1).unwrap().title = "Example".into();
        let t2 = b.new_tab(sp, "https://docs.rs").unwrap();
        b.tab_mut(t2).unwrap().title = "Docs.rs".into();
        b
    }

    fn rank_one(b: &Browser, q: &str) -> Vec<Item> {
        let src = Sources {
            browser: b,
            history: &[],
            mods: &[],
            search_template: "https://duckduckgo.com/?q={}",
            search_name: "DuckDuckGo",
        };
        rank(q, &src)
    }

    #[test]
    fn enter_scope_allows_empty_bar_and_command_row0_only() {
        let b = sample_browser();

        // Empty bar -> enters SearchPicker (choose engine/site/split/private).
        let empty_rows = rank_one(&b, "");
        let (sc, saved) = enter_scope(None, empty_rows.first(), "", 0, false).expect("empty bar enters search picker");
        assert_eq!(sc, BarScope::SearchPicker);
        assert_eq!(saved, "");

        // Typed search query -> refused on Tab (just press Enter to search, no search follow-up).
        let rows = rank_one(&b, "rust async");
        assert_eq!(rows[0].kind, Kind::Search);
        assert_eq!(enter_scope(None, rows.first(), "rust async", 0, false), None);
        assert_eq!(tab_hint(rows.first(), "rust async", false), None);

        // Command row 0 -> enters Command scope.
        let rows = rank_one(&b, "new space");
        assert_eq!(rows[0].kind, Kind::Command);
        let (sc, saved) = enter_scope(None, rows.first(), "new space", 0, false).expect("command enters scope");
        assert_eq!(sc, BarScope::Command(CommandScope::NewSpace));
        assert_eq!(saved, "new space");
        assert_eq!(tab_hint(rows.first(), "new space", false), Some("name"));

        // Refused when inline completion is active (Tab accepts completion instead).
        assert_eq!(enter_scope(None, rows.first(), "gi", 0, true), None);

        // Refused when already scoped (no nested scopes).
        assert_eq!(enter_scope(Some(&sc), rows.first(), "x", 0, false), None);

        // Refused when sel != 0 (including on empty bar).
        assert_eq!(enter_scope(None, empty_rows.first(), "", 1, false), None);
        assert_eq!(enter_scope(None, rows.first(), "new space", 1, false), None);

        // Refused for URL (Kind::Open) or Tab (Kind::Tab).
        let url_rows = rank_one(&b, "github.com");
        assert_eq!(url_rows[0].kind, Kind::Open);
        assert_eq!(enter_scope(None, url_rows.first(), "github.com", 0, false), None);
        let tab_rows = rank_one(&b, "docs");
        assert_eq!(tab_rows[0].kind, Kind::Tab);
        assert_eq!(enter_scope(None, tab_rows.first(), "docs", 0, false), None);
    }

    #[test]
    fn search_picker_and_query_followups_dedup_default_and_respect_private_mode() {
        // DuckDuckGo configured, normal mode, active tab open: leads with alternative engines
        // (no redundant default engine row), followed by Split and Private.
        let rows = search_picker_followups("", "", "DuckDuckGo", "https://duckduckgo.com/?q={}", false, true);
        assert_eq!(rows[0].title, "Google");
        assert!(rows.iter().all(|r| r.title != "DuckDuckGo"), "configured default omitted from picker");
        assert!(rows.iter().any(|r| r.target == FollowupTarget::PickSearch(SearchTarget::Split)));
        assert!(rows.iter().any(|r| r.target == FollowupTarget::PickSearch(SearchTarget::Private)));
        assert!(rows.iter().any(|r| r.target == FollowupTarget::PickSearch(SearchTarget::Site("Google"))));
        assert!(rows.iter().any(|r| r.target == FollowupTarget::PickSearch(SearchTarget::Site("Kagi"))));
        assert!(rows.iter().any(|r| r.target == FollowupTarget::PickSearch(SearchTarget::Site("Wikipedia"))));
        assert!(rows.iter().any(|r| r.target == FollowupTarget::PickSearch(SearchTarget::Site("GitHub"))));

        // Private mode omits "Search privately".
        let priv_rows = search_picker_followups("", "", "DuckDuckGo", "https://duckduckgo.com/?q={}", true, true);
        assert!(priv_rows.iter().all(|r| r.target != FollowupTarget::PickSearch(SearchTarget::Private)));

        // Filtering narrows to Wikipedia and keeps carried query visible in the subtitle.
        let filtered = search_picker_followups("wiki", "rust async", "DuckDuckGo", "https://duckduckgo.com/?q={}", false, true);
        assert_eq!(filtered[0].title, "Wikipedia");
        assert!(filtered[0].subtitle.contains("rust async"));
        assert_eq!(filtered[0].target, FollowupTarget::PickSearch(SearchTarget::Site("Wikipedia")));

        // Google configured -> Google omitted, DuckDuckGo leads alternatives.
        let g_rows = search_picker_followups("", "", "Google", "https://www.google.com/search?q={}", false, false);
        assert_eq!(g_rows[0].title, "DuckDuckGo");
        assert!(g_rows.iter().all(|r| r.title != "Google"));
        assert!(g_rows.iter().all(|r| r.target != FollowupTarget::PickSearch(SearchTarget::Split)), "no split when no active tab");

        // Unmatched filter text searches directly instead of hitting an empty dead end.
        let direct = search_picker_followups("rust async", "", "DuckDuckGo", "https://duckduckgo.com/?q={}", false, true);
        assert_eq!(direct[0].target, FollowupTarget::Search("https://duckduckgo.com/?q=rust+async".into()));

        // SearchQuery with empty input prompts without launching an empty search, and offers Back.
        let empty_q = search_query_followups(SearchTarget::Site("Wikipedia"), "", "DuckDuckGo", "https://duckduckgo.com/?q={}");
        assert_eq!(empty_q[0].target, FollowupTarget::Prompt);
        assert_eq!(empty_q[1].target, FollowupTarget::Cancel);

        // SearchQuery with typed text builds the target URL.
        let typed_q = search_query_followups(SearchTarget::Site("Wikipedia"), "rust async", "DuckDuckGo", "https://duckduckgo.com/?q={}");
        assert_eq!(typed_q[0].target, FollowupTarget::Search("https://en.wikipedia.org/w/index.php?search=rust+async".into()));

        // Pop transitions unwind cleanly and preserve typed text across SearchQuery -> SearchPicker -> None.
        let (next, input1, kept1) = pop_scope(Some(&BarScope::SearchQuery { target: SearchTarget::Site("Wikipedia") }), "rust async", "").unwrap();
        assert_eq!(next, Some(BarScope::SearchPicker));
        assert_eq!(input1, "");
        assert_eq!(kept1, "rust async");
        let (next2, input2, kept2) = pop_scope(next.as_ref(), "", &kept1).unwrap();
        assert_eq!(next2, None);
        assert_eq!(input2, "rust async");
        assert_eq!(kept2, "");
    }

    #[test]
    fn command_followups_build_tailored_options() {
        let b = sample_browser();

        // New space: empty defaults to Space 3, typed uses custom name.
        let ns_empty = new_space_followups(&b, "");
        assert_eq!(ns_empty[0].target, FollowupTarget::CreateSpace("Space 3".into()));
        let ns_named = new_space_followups(&b, "  Design  ");
        assert_eq!(ns_named[0].target, FollowupTarget::CreateSpace("Design".into()));

        // Delete space: confirms + always offers Cancel.
        let del = delete_space_followups(&b, "");
        assert_eq!(del[0].target, FollowupTarget::ConfirmDeleteSpace);
        assert!(del[0].danger);
        assert!(del.iter().any(|r| r.target == FollowupTarget::Cancel));

        // Only space left -> protected, no ConfirmDeleteSpace.
        let solo = Browser::new("Personal");
        let del_solo = delete_space_followups(&solo, "");
        assert!(del_solo.iter().all(|r| r.target != FollowupTarget::ConfirmDeleteSpace));

        // Split with: lists the other tab (not active).
        let sp = split_with_followups(&b, "");
        assert_eq!(sp.len(), 1);
        assert_eq!(sp[0].title, "Example");

        // Move tab: offers Work space + reorder + pin.
        let mv = move_tab_followups(&b, "");
        assert!(mv.iter().any(|r| r.title == "Move tab to Work"));
        assert!(mv.iter().any(|r| r.target == FollowupTarget::Action(Action::PinTab)));

        // Zoom: offers all three levels.
        let zm = zoom_followups("");
        assert_eq!(zm.len(), 3);
    }

    #[test]
    fn visual_mode_distinguishes_query_command_danger_and_neutral() {
        let b = sample_browser();
        let search = rank_one(&b, "rust async");
        assert_eq!(visual_mode(None, search.first(), "rust async"), VisualMode::Query);

        let cmd = rank_one(&b, "reload");
        assert_eq!(visual_mode(None, cmd.first(), "reload"), VisualMode::Command);

        let del = rank_one(&b, "delete this space");
        assert_eq!(visual_mode(None, del.first(), "delete this space"), VisualMode::Danger);

        let url = rank_one(&b, "github.com");
        assert_eq!(visual_mode(None, url.first(), "github.com"), VisualMode::Neutral);
        assert_eq!(visual_mode(None, search.first(), "   "), VisualMode::Neutral);

        // Locked scopes keep their visual mode even when the follow-up input is empty.
        assert_eq!(visual_mode(Some(&BarScope::SearchPicker), None, ""), VisualMode::Query);
        assert_eq!(visual_mode(Some(&BarScope::SearchQuery { target: SearchTarget::Default }), None, ""), VisualMode::Query);
        assert_eq!(visual_mode(Some(&BarScope::Command(CommandScope::NewSpace)), None, ""), VisualMode::Command);
        assert_eq!(visual_mode(Some(&BarScope::Command(CommandScope::DeleteSpace)), None, ""), VisualMode::Danger);
    }

    proptest! {
        /// Property check across arbitrary queries (including empty), privacy modes, and engines:
        /// - enter_scope succeeds iff unscoped, no completion, sel == 0, and either query is empty
        ///   (SearchPicker) or row0 is a Command; never on a non-empty typed search query;
        /// - pop_scope restores saved_query verbatim for Command scopes and unwinds any Search
        ///   scope back to None in at most 2 pops;
        /// - SearchPicker never duplicates the configured engine, never offers private search
        ///   inside private browsing, and never offers split search without an active tab.
        #[test]
        fn scope_state_machine_properties(
            query in "[a-z0-9 ]{0,24}",
            sel in 0usize..4,
            has_completion in any::<bool>(),
            in_private in any::<bool>(),
            has_active_tab in any::<bool>(),
            engine_idx in 0usize..4,
        ) {
            let (ename, etpl) = match engine_idx {
                0 => ("DuckDuckGo", "https://duckduckgo.com/?q={}"),
                1 => ("Google", "https://www.google.com/search?q={}"),
                2 => ("Kagi", "https://kagi.com/search?q={}"),
                _ => ("Custom", "https://search.example/?q={}"),
            };
            let b = sample_browser();
            let src = Sources { browser: &b, history: &[], mods: &[], search_template: etpl, search_name: ename };
            let items = rank(&query, &src);
            let row0 = items.first();
            let entered = enter_scope(None, row0, &query, sel, has_completion);
            let empty = query.trim().is_empty();
            let allowed = !has_completion
                && sel == 0
                && (empty || row0.is_some_and(|r| r.kind == Kind::Command));
            prop_assert_eq!(entered.is_some(), allowed);

            if let Some((scope, saved)) = entered {
                // Nesting is always refused.
                prop_assert_eq!(enter_scope(Some(&scope), row0, "follow", 0, false), None);

                match &scope {
                    BarScope::SearchPicker => {
                        prop_assert!(empty);
                        let fups = search_picker_followups("", "", ename, etpl, in_private, has_active_tab);
                        prop_assert!(!fups.is_empty());
                        prop_assert!(fups.iter().all(|r| r.title != ename), "configured default not duplicated in picker");
                        if in_private {
                            prop_assert!(fups.iter().all(|r| r.target != FollowupTarget::PickSearch(SearchTarget::Private)));
                        }
                        if !has_active_tab {
                            prop_assert!(fups.iter().all(|r| r.target != FollowupTarget::PickSearch(SearchTarget::Split)));
                        }
                        // Pop from SearchPicker returns straight to None.
                        let (next, restored, kept) = pop_scope(Some(&scope), "", &saved).unwrap();
                        prop_assert_eq!(next, None);
                        prop_assert_eq!(restored, "");
                        prop_assert_eq!(kept, "");
                        // Picking any target, typing text, then popping twice preserves typed text back to unscoped.
                        if let FollowupTarget::PickSearch(target) = fups[0].target {
                            let sq = BarScope::SearchQuery { target };
                            let (p1, i1, k1) = pop_scope(Some(&sq), "hello", "").unwrap();
                            prop_assert_eq!(p1.as_ref(), Some(&BarScope::SearchPicker));
                            prop_assert_eq!(i1, "");
                            prop_assert_eq!(k1.as_str(), "hello");
                            let (p2, i2, k2) = pop_scope(p1.as_ref(), "", &k1).unwrap();
                            prop_assert_eq!(p2, None);
                            prop_assert_eq!(i2, "hello");
                            prop_assert_eq!(k2, "");
                        }
                    }
                    BarScope::Command(_) => {
                        prop_assert_eq!(&saved, &query);
                        let (next, restored, kept) = pop_scope(Some(&scope), "", &saved).unwrap();
                        prop_assert_eq!(next, None);
                        prop_assert_eq!(restored, query);
                        prop_assert_eq!(kept, "");
                    }
                    BarScope::SearchQuery { .. } => prop_assert!(false, "enter_scope never jumps straight to SearchQuery"),
                }
            }
        }
    }
}
