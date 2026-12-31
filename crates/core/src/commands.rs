//! The command bar's sources and ranking. Every result is something the bar can run.

use std::sync::OnceLock;

use crate::model::{Browser, SpaceId, TabId};
use crate::picks::{self, Pick};
use crate::session;
use crate::url::{self, Typed};

// ---- Actions: ids, titles & keywords ------------------------------------------------------------

/// A built-in action the bar, keys and mods all reach by its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    NewSpace,
    RenameSpace,
    NewPrivate,
    EndPrivate,
    DeleteSpace,
    /// Lets this Space go: it leaves the sidebar for the shelf (after a confirm).
    ArchiveSpace,
    /// The shelf: let-go folders and Spaces and closed tabs, to restore or delete.
    Shelf,
    /// Resets this space's logins and site data: it starts a new, empty cookie jar (after a
    /// confirm that lists what goes).
    SignOutSpace,
    ForgetUnusedLogins,
    NextSpace,
    PrevSpace,
    ToggleSidebar,
    /// Gives the keys to the sidebar's rows (arrows move, K keeps, L lets go), or takes them back.
    FocusSidebar,
    /// The colour and transparency panel at the foot of the sidebar.
    Appearance,
    /// The full native Settings screen inside the page card.
    Settings,
    /// First-run welcome and setup flow (reopenable anytime).
    Welcome,
    /// The empty bar, as ⌘T opens it: what is typed there opens in a new tab.
    NewTab,
    CloseTab,
    PinTab,
    /// Mutes the active tab, or lets it sound again.
    MuteTab,
    /// Keeps the active tab above the line; on a kept one, moves it back to regular tabs.
    KeepTab,
    /// Only moves a kept tab back. Not listed ([`Action::UNLISTED`]): [`Action::KeepTab`] does both.
    ReleaseTab,
    ReturnToOriginal,
    UpdateSavedUrl,
    NewKeptFolder,
    NewRegularFolder,
    /// Keeps the active tab's folder: its tabs become kept links (and an agent's run ends). On a
    /// kept one, moves it back to regular tabs.
    KeepFolder,
    /// Only moves a kept folder back. Not listed, as [`Action::ReleaseTab`].
    ReleaseFolder,
    /// Closes every tab in the active tab's folder (a kept folder keeps its links).
    CloseFolderTabs,
    /// Lets the active tab's folder go whole, to the shelf (in private browsing it closes for good).
    LetGoFolder,
    /// Shows two tabs of the active tab's folder side by side.
    SplitInFolder,
    /// Duplicates the active tab's folder.
    DuplicateFolder,
    /// Searches only the active tab's folder (a bar scope).
    SearchInFolder,
    /// Picks the active tab's folder's colour.
    FolderColour,
    MoveTabUp,
    MoveTabDown,
    Reload,
    Back,
    Forward,
    CopyUrl,
    FindInPage,
    /// The Keyboard shortcuts page of Settings.
    Shortcuts,
    OpenConfig,
    LoadExtension,
    /// Turns Chromium's extension Developer mode on or off (Settings → Extensions).
    ExtensionDeveloperMode,
    ExtensionShortcuts,
    Extensions,
    History,
    /// The History page's dialog that asks how much to clear. Clears nothing itself.
    ClearHistory,
    /// The import of bookmarks in Settings → General.
    ImportBookmarks,
    Downloads,
    ChromiumSettings,
    /// The passwords Chromium saved, in the current Space.
    SavedPasswords,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Print,
    DevTools,
    SplitWith,
    NewTabInSplit,
    FlipSplit,
    SwapSplit,
    /// Gives the keys to the other page of the split in view.
    FocusOtherSplit,
    Unsplit,
    /// Puts every tab of this space but the ones in view to sleep (their pages are let go).
    SleepOthers,
    DismissToast,
    ToastAction,
    CheckForUpdates,
    /// The card that sends feedback, or what is broken, to Lointain's maker.
    Feedback,
    Quit,
}

/// Command ids of earlier builds and the ones that took their place: keys.toml, mods and scripts
/// may still name them.
pub const OLD_IDS: [(&str, &str); 4] =
    [("folder.archive", "folder.let_go"), ("space.archive", "space.let_go"), ("space.archived", "shelf.open"), ("folder.archived", "shelf.open")];

/// Command ids of earlier builds with nothing in their place: a line for one in keys.toml does
/// nothing, and does not fail the rest of the file.
pub const GONE_IDS: [&str; 2] = ["folder.keep_waiting", "folder.let_go_waiting"];

/// Today's id for `id`: itself, unless an earlier build called the command that.
pub fn current_id(id: &str) -> &str {
    OLD_IDS.iter().find(|(old, _)| *old == id).map_or(id, |(_, now)| now)
}

impl Action {
    /// Every command the bar, Settings, keys.toml and the CLI list.
    pub const ALL: [Action; 68] = [
        Action::NewSpace,
        Action::RenameSpace,
        Action::NewPrivate,
        Action::EndPrivate,
        Action::DeleteSpace,
        Action::ArchiveSpace,
        Action::Shelf,
        Action::SignOutSpace,
        Action::ForgetUnusedLogins,
        Action::NextSpace,
        Action::PrevSpace,
        Action::ToggleSidebar,
        Action::FocusSidebar,
        Action::Appearance,
        Action::Settings,
        Action::Welcome,
        Action::NewTab,
        Action::CloseTab,
        Action::PinTab,
        Action::MuteTab,
        Action::KeepTab,
        Action::ReturnToOriginal,
        Action::UpdateSavedUrl,
        Action::NewKeptFolder,
        Action::NewRegularFolder,
        Action::KeepFolder,
        Action::CloseFolderTabs,
        Action::LetGoFolder,
        Action::SplitInFolder,
        Action::DuplicateFolder,
        Action::SearchInFolder,
        Action::FolderColour,
        Action::MoveTabUp,
        Action::MoveTabDown,
        Action::Reload,
        Action::Back,
        Action::Forward,
        Action::CopyUrl,
        Action::FindInPage,
        Action::Shortcuts,
        Action::OpenConfig,
        Action::LoadExtension,
        Action::Extensions,
        Action::ExtensionDeveloperMode,
        Action::ExtensionShortcuts,
        Action::History,
        Action::ClearHistory,
        Action::ImportBookmarks,
        Action::Downloads,
        Action::ChromiumSettings,
        Action::SavedPasswords,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::ZoomReset,
        Action::Print,
        Action::DevTools,
        Action::SplitWith,
        Action::NewTabInSplit,
        Action::FlipSplit,
        Action::SwapSplit,
        Action::FocusOtherSplit,
        Action::Unsplit,
        Action::SleepOthers,
        Action::DismissToast,
        Action::ToastAction,
        Action::CheckForUpdates,
        Action::Feedback,
        Action::Quit,
    ];
    /// Commands still run by id (a key, a mod, a script) but listed nowhere: another does the same
    /// and more.
    pub const UNLISTED: [Action; 2] = [Action::ReleaseTab, Action::ReleaseFolder];
    /// What people reach for most, the likeliest first: among commands that match what was typed
    /// equally well, these come first, in this order. A whole word of their name also leads over
    /// the pages that have it: "tab" does the same after a visit to "Table tennis".
    const EVERYDAY: [Action; 17] = [
        Action::CloseTab,
        Action::NewTab,
        Action::FindInPage,
        Action::CopyUrl,
        Action::Reload,
        Action::Settings,
        Action::Shortcuts,
        Action::History,
        Action::Downloads,
        Action::ToggleSidebar,
        Action::KeepTab,
        Action::SplitWith,
        Action::PinTab,
        Action::MuteTab,
        Action::ClearHistory,
        Action::ImportBookmarks,
        Action::NewSpace,
    ];
    /// Its place in [`Action::EVERYDAY`]; every other command shares the one after the last.
    fn everyday(self) -> usize {
        Action::EVERYDAY.iter().position(|a| *a == self).unwrap_or(Action::EVERYDAY.len())
    }
    pub fn id(self) -> &'static str {
        match self {
            Action::NewSpace => "space.new",
            Action::RenameSpace => "space.rename",
            Action::NewPrivate => "private.open",
            Action::EndPrivate => "private.end",
            Action::DeleteSpace => "space.delete",
            Action::ArchiveSpace => "space.let_go",
            Action::Shelf => "shelf.open",
            Action::SignOutSpace => "space.reset",
            Action::ForgetUnusedLogins => "space.forget-unused",
            Action::NextSpace => "space.next",
            Action::PrevSpace => "space.prev",
            Action::ToggleSidebar => "sidebar.toggle",
            Action::FocusSidebar => "sidebar.focus",
            Action::Appearance => "appearance.open",
            Action::Settings => "settings.open",
            Action::Welcome => "welcome.open",
            Action::NewTab => "bar.open",
            Action::CloseTab => "tab.close",
            Action::MuteTab => "tab.mute",
            Action::PinTab => "tab.pin",
            Action::KeepTab => "tab.keep",
            Action::ReleaseTab => "tab.release",
            Action::ReturnToOriginal => "tab.return_original",
            Action::UpdateSavedUrl => "tab.update_saved",
            Action::NewKeptFolder => "folder.new_kept",
            Action::NewRegularFolder => "folder.new_regular",
            Action::KeepFolder => "folder.keep",
            Action::ReleaseFolder => "folder.release",
            Action::CloseFolderTabs => "folder.close_tabs",
            Action::LetGoFolder => "folder.let_go",
            Action::SplitInFolder => "folder.split",
            Action::DuplicateFolder => "folder.duplicate",
            Action::SearchInFolder => "folder.search",
            Action::FolderColour => "folder.colour",
            Action::MoveTabUp => "tab.move_up",
            Action::MoveTabDown => "tab.move_down",
            Action::Reload => "page.reload",
            Action::Back => "page.back",
            Action::Forward => "page.forward",
            Action::CopyUrl => "page.copy_url",
            Action::FindInPage => "find.open",
            Action::Shortcuts => "keys.open",
            Action::OpenConfig => "config.open",
            Action::LoadExtension => "extensions.load",
            Action::Extensions => "extensions.manage",
            Action::ExtensionDeveloperMode => "extensions.developer_mode",
            Action::ExtensionShortcuts => "extensions.shortcuts",
            Action::History => "history.open",
            Action::ClearHistory => "history.clear",
            Action::ImportBookmarks => "bookmarks.import",
            Action::Downloads => "downloads.open",
            Action::ChromiumSettings => "chromium.settings",
            Action::SavedPasswords => "chromium.passwords",
            Action::ZoomIn => "page.zoom_in",
            Action::ZoomOut => "page.zoom_out",
            Action::ZoomReset => "page.zoom_reset",
            Action::Print => "page.print",
            Action::DevTools => "page.dev_tools",
            Action::SplitWith => "split.with",
            Action::NewTabInSplit => "split.new_tab",
            Action::FlipSplit => "split.flip",
            Action::SwapSplit => "split.swap",
            Action::FocusOtherSplit => "split.focus_other",
            Action::Unsplit => "split.end",
            Action::SleepOthers => "tabs.sleep_others",
            Action::DismissToast => "toast.dismiss",
            Action::ToastAction => "toast.action",
            Action::CheckForUpdates => "app.check_updates",
            Action::Feedback => "app.feedback",
            Action::Quit => "app.quit",
        }
    }
    /// The command an id names, under today's name or an earlier one ([`current_id`]).
    pub fn from_id(id: &str) -> Option<Action> {
        let id = current_id(id);
        Action::ALL.into_iter().chain(Action::UNLISTED).find(|a| a.id() == id)
    }
    pub fn title(self) -> &'static str {
        match self {
            Action::NewSpace => "New Space",
            Action::RenameSpace => "Rename Space",
            Action::NewPrivate => "Private browsing",
            Action::EndPrivate => "End private browsing",
            Action::DeleteSpace => "Delete this Space",
            Action::ArchiveSpace => "Let go of this Space",
            Action::Shelf => "Shelf",
            Action::SignOutSpace => "Reset this Space's logins and site data",
            Action::ForgetUnusedLogins => "Forget unused logins…",
            Action::NextSpace => "Next Space",
            Action::PrevSpace => "Previous Space",
            Action::ToggleSidebar => "Toggle sidebar",
            Action::FocusSidebar => "Move the keys to the sidebar",
            Action::Appearance => "Colour and transparency",
            Action::Settings => "Settings",
            Action::Welcome => "Welcome and setup",
            Action::NewTab => "New tab",
            Action::CloseTab => "Close tab",
            Action::MuteTab => "Mute tab",
            Action::PinTab => "Pin or unpin tab",
            Action::KeepTab => "Keep tab",
            Action::ReleaseTab => "Stop keeping tab",
            Action::ReturnToOriginal => "Return to original URL",
            Action::UpdateSavedUrl => "Update saved URL",
            Action::NewKeptFolder => "New kept folder",
            Action::NewRegularFolder => "New regular folder",
            Action::KeepFolder => "Keep this folder",
            Action::ReleaseFolder => "Stop keeping this folder",
            Action::CloseFolderTabs => "Close tabs in this folder",
            Action::LetGoFolder => "Let go of this folder",
            Action::SplitInFolder => "Split two tabs in this folder",
            Action::DuplicateFolder => "Duplicate this folder",
            Action::SearchInFolder => "Search in this folder",
            Action::FolderColour => "Folder colour",
            Action::MoveTabUp => "Move tab up",
            Action::MoveTabDown => "Move tab down",
            Action::Reload => "Reload page",
            Action::Back => "Go back",
            Action::Forward => "Go forward",
            Action::CopyUrl => "Copy page URL",
            Action::FindInPage => "Find in page",
            Action::Shortcuts => "Keyboard shortcuts",
            Action::OpenConfig => "Open config folder",
            Action::LoadExtension => "Load unpacked extension",
            Action::Extensions => "Manage extensions",
            Action::ExtensionDeveloperMode => "Toggle extension developer mode",
            Action::ExtensionShortcuts => "Extension keyboard shortcuts",
            Action::History => "History",
            Action::ClearHistory => "Clear history",
            Action::ImportBookmarks => "Import bookmarks",
            Action::Downloads => "Downloads",
            Action::ChromiumSettings => "Chromium settings",
            Action::SavedPasswords => "Saved passwords",
            Action::ZoomIn => "Zoom in",
            Action::ZoomOut => "Zoom out",
            Action::ZoomReset => "Actual size",
            Action::Print => "Print",
            Action::DevTools => "Developer tools",
            Action::SplitWith => "Split with…",
            Action::NewTabInSplit => "New tab in split",
            Action::FlipSplit => "Flip split: side by side or stacked",
            Action::SwapSplit => "Swap split sides",
            Action::FocusOtherSplit => "Focus other side of split",
            Action::Unsplit => "Separate split tabs",
            Action::SleepOthers => "Sleep other tabs",
            Action::DismissToast => "Dismiss notification",
            Action::ToastAction => "Run notification action",
            Action::CheckForUpdates => "Check for updates",
            Action::Feedback => "Send feedback",
            Action::Quit => "Quit Lointain",
        }
    }
    /// Whether `ql`, in lower case, is its title, another one, or a word that says something of its
    /// title.
    fn is_named(self, ql: &str) -> bool {
        let title = self.title().to_lowercase();
        title == ql || self.other_titles().contains(&ql) || (ql.len() >= 3 && !is_small(ql) && title.split(|c: char| !c.is_alphanumeric()).any(|w| w == ql))
    }
    /// What earlier builds and other browsers call the command, in lower case. Someone who types
    /// that gets the command first.
    fn other_titles(self) -> &'static [&'static str] {
        match self {
            Action::ArchiveSpace => &["archive this space", "archive space"],
            Action::LetGoFolder => &["archive this folder", "archive folder"],
            Action::Shelf => &["archived spaces", "archived folders"],
            Action::KeepTab => &["keep link", "bookmark", "bookmark tab", "bookmark this tab", "bookmark this page"],
            Action::CloseTab => &["tabs"],
            Action::Shortcuts => &["shortcut"],
            Action::Extensions => &["extension"],
            Action::ReleaseTab => &["move to regular tabs"],
            Action::ReleaseFolder => &["move folder to regular tabs"],
            Action::CloseFolderTabs => &["close all tabs in this folder"],
            Action::NewTab => &["open new tab", "open a new tab"],
            Action::MuteTab => &["unmute", "unmute tab", "mute this tab", "unmute this tab", "silence tab"],
            Action::FindInPage => &["find on page", "find in this page", "search in page", "search this page"],
            Action::ClearHistory => &["clear browsing history", "clear browsing data", "delete history", "delete browsing history", "erase history"],
            Action::ImportBookmarks => &["import favorites", "import favourites"],
            _ => &[],
        }
    }
    /// One of these typed whole runs the command on Return, before a web search. So none is a word
    /// people search for by itself ("chrome", "volume").
    pub fn keywords(self) -> &'static str {
        match self {
            Action::NewSpace => "create workspace profile",
            Action::RenameSpace => "rename space title name label workspace",
            Action::NewPrivate => "incognito private secret anonymous",
            Action::EndPrivate => "incognito close private session forget",
            Action::DeleteSpace => "remove close workspace",
            Action::ArchiveSpace => "let go archive this space stow hide workspace shelf",
            Action::Shelf => "archive archives archived spaces archived folders restore unarchive stowed hidden spaces folders let go forget delete closed tabs reopen recently",
            Action::SignOutSpace => "logins cookies cookie jar site data clear sign out log out logout account profile container workspace",
            Action::ForgetUnusedLogins => "forget unused kept old logins cookies jars site data renamed deleted space",
            Action::NextSpace | Action::PrevSpace => "workspace switch",
            Action::ToggleSidebar => "hide show collapse",
            Action::FocusSidebar => "focus keyboard navigate arrows rows tabs list",
            Action::Appearance => "color colors colour colours appearance theme glass translucent palette look",
            Action::Settings => "preferences customize options config shortcuts search",
            Action::Welcome => "onboarding setup migrate import browser",
            Action::NewTab => "tabs",
            Action::CloseTab => "remove",
            Action::MuteTab => "",
            Action::PinTab => "favorite tile",
            Action::KeepTab => "keep link preserve bookmark save marker",
            Action::ReleaseTab => "keep link release unkeep unpreserve bookmark move to regular tabs",
            Action::ReturnToOriginal => "back origin reset saved link preserved",
            Action::UpdateSavedUrl => "save replace origin link preserved",
            Action::NewKeptFolder => "create group folder preserved bookmark links",
            Action::NewRegularFolder => "create group folder regular tabs",
            Action::KeepFolder => "folder keep preserve bookmark save links group adopt agent",
            Action::ReleaseFolder => "folder keep release unkeep move folder to regular tabs group",
            Action::CloseFolderTabs => "folder close all tabs in this folder group",
            Action::LetGoFolder => "folder let go archive this folder stow hide delete remove close discard group agent shelf",
            Action::SplitInFolder => "folder split view side by side two pages pair group",
            Action::DuplicateFolder => "folder duplicate copy clone group",
            Action::SearchInFolder => "folder search find filter tabs inside within group",
            Action::FolderColour => "folder color colour tint palette hex group",
            Action::MoveTabUp | Action::MoveTabDown => "reorder order sort",
            Action::Reload => "refresh",
            Action::Back | Action::Forward => "history navigate",
            Action::CopyUrl => "link clipboard share",
            Action::FindInPage => "",
            Action::Shortcuts => "keys.toml rebind hotkeys shortcuts keyboard bindings",
            Action::OpenConfig => "settings preferences options customize toml",
            Action::LoadExtension => "addon plugin install unpacked",
            Action::Extensions => "addon plugin chrome://extensions lointain://extensions remove uninstall disable enable site access permissions",
            Action::ExtensionDeveloperMode => "addon plugin extensions developer mode unpacked reload inspect",
            Action::ExtensionShortcuts => "addon plugin extensions keyboard shortcuts keys commands hotkeys",
            Action::History => "visited pages past lointain://history chrome://history",
            Action::ClearHistory => "delete remove browsing",
            Action::ImportBookmarks => "favorites favourites",
            Action::Downloads => "files saved chrome://downloads",
            Action::ChromiumSettings => "privacy cookies site permissions autofill chrome://settings",
            Action::SavedPasswords => "passwords and privacy chromium logins export password manager",
            Action::ZoomIn => "bigger larger magnify",
            Action::ZoomOut => "smaller",
            Action::ZoomReset => "zoom reset 100",
            Action::Print => "pdf printer",
            Action::DevTools => "dev inspect console debug devtools",
            Action::SplitWith => "split view side by side two pages pair",
            Action::NewTabInSplit => "split view open beside pair",
            Action::FlipSplit => "split rotate horizontal vertical stacked side by side layout",
            Action::SwapSplit => "split switch left right top bottom",
            Action::FocusOtherSplit => "split pane half switch jump go to move keys left right top bottom",
            Action::Unsplit => "split unsplit close single one page",
            Action::SleepOthers => "asleep put to sleep unload discard suspend memory background tabs",
            Action::DismissToast => "toast notice close clear hide",
            Action::ToastAction => "toast notice undo retry open reload show",
            Action::CheckForUpdates => "update upgrade release version sparkle new",
            Action::Feedback => "report a bug problem issue broken crash idea suggestion contact support help",
            Action::Quit => "exit app",
        }
    }
}

// ---- Bar rows & sources -------------------------------------------------------------------------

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
    /// Something to do to the tab on screen, on an empty bar ([`here_actions`]).
    Here,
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
            Kind::Here => "This tab",
        }
    }
}

impl Item {
    /// What Return does with it, as its row says it. `open`: its tab has a page now; `here`: it is
    /// the Space on screen.
    pub fn verb(&self, open: bool, here: bool) -> &'static str {
        match (self.kind, &self.target) {
            (Kind::Tab, _) if open => "Switch",
            (Kind::Tab | Kind::Open | Kind::History, _) => "Open",
            (Kind::Search, _) => "Search",
            (Kind::Command, Target::Action(Action::Shelf)) => "Open",
            (Kind::Command, Target::Action(Action::ArchiveSpace)) => "Review",
            (Kind::Command, Target::Action(Action::RenameSpace)) => "Rename",
            (Kind::Command | Kind::Here, _) => "Run command",
            (Kind::Space, _) if here => "Show actions",
            (Kind::Space, _) => "Switch to Space",
        }
    }

    /// What its row says beside the title: not what the heading over it or its verb say already.
    pub fn detail(&self, selected: bool, here: bool) -> &str {
        match (self.kind, self.subtitle.as_str()) {
            (Kind::Command, "Command") => "",
            (Kind::Space, "Space") => if here { "Current" } else { "" },
            (Kind::Open, "Open") if selected => "",
            (_, words) => words,
        }
    }
}

/// What the bar says of private browsing for `query`: reached by its own command, never as a Space
/// named "Private", and ended only when there is something to end and the words ask for it.
pub fn settle_private(items: &mut Vec<Item>, b: &Browser, query: &str) {
    const END: Target = Target::Action(Action::EndPrivate);
    let Some(p) = b.private_space() else {
        items.retain(|it| it.target != END);
        return;
    };
    items.retain(|it| it.target != Target::Space(p));
    // Ending closes every private page at once: never as the top hit for "priv".
    let q = query.to_lowercase();
    let asks_to_end = ["end", "close", "stop", "leave", "exit", "forget"].iter().any(|w| q.split_whitespace().any(|t| t.len() >= 2 && w.starts_with(t)));
    // Inside, a longer query that matches the command ("private", "incognito") offers it too,
    // below everything else.
    let inside_match = b.in_private() && q.trim().chars().count() >= 5;
    items.retain(|it| it.target != END || asks_to_end || inside_match);
    if inside_match && !asks_to_end && let Some(i) = items.iter().position(|it| it.target == END) {
        let end = items.remove(i);
        items.push(end);
    }
    if b.in_private() {
        // Inside, "Private browsing" would only step back out.
        items.retain(|it| it.target != Target::Action(Action::NewPrivate));
    } else if let Some(p) = b.space(p) {
        let n = p.pinned.len() + p.kept.len() + p.tabs.len() + p.folders.iter().map(|f| f.tabs.len()).sum::<usize>();
        for it in items.iter_mut().filter(|it| it.target == Target::Action(Action::NewPrivate)) {
            it.title = "Back to private browsing".into();
            it.subtitle = it.subtitle.replacen("Command", &format!("{n} private tab{}", if n == 1 { "" } else { "s" }), 1);
        }
    }
}

/// Puts the address offered in the field first, so Return opens what the field shows: its tab when
/// one is open, on the same side of private browsing, else the address.
pub fn lead_with_completion(items: &mut Vec<Item>, b: &Browser, comp: &Completion) {
    let same = |t: &str| url::display_str(t).trim_end_matches('/').eq_ignore_ascii_case(&comp.host);
    let private = b.private_space();
    let inside = private.is_some_and(|p| p == b.active_space);
    let open_tab = b
        .tabs
        .values()
        .filter(|t| (Some(t.space) == private) == inside && same(&t.url))
        .max_by_key(|t| (t.space == b.active_space, t.last_active));
    let first = match open_tab {
        Some(t) => match items.iter().position(|it| it.target == Target::Tab(t.id)) {
            Some(i) => items.remove(i),
            None => Item { kind: Kind::Tab, title: t.label(), subtitle: url::display(&t.url), target: Target::Tab(t.id), score: i64::MAX, hits: vec![] },
        },
        None => {
            items.retain(|it| !matches!(&it.target, Target::Open(u) if same(u)));
            Item { kind: Kind::Open, title: comp.host.clone(), subtitle: "Open".into(), target: Target::Open(comp.url.clone()), score: i64::MAX, hits: vec![] }
        }
    };
    items.insert(0, first);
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
    /// The time (unix seconds) that [`HistoryEntry::last`] is compared with.
    pub now: u64,
    /// The pages picked before, and for what.
    pub picks: &'a [Pick],
    pub mods: &'a [ModCommand],
    pub search_template: &'a str,
    pub search_name: &'a str,
    /// Whether `[downloads] preview_pdfs` is enabled (controls local PDF row labels).
    pub preview_pdfs: bool,
}

// ---- Scoring one text ---------------------------------------------------------------------------

/// Query preprocessed once per `rank` call so scoring every tab, history entry, action and mod
/// avoids repeating allocations and case conversions.
struct PreparedQuery {
    ql: String,
    ql_chars: Vec<char>,
    q_nospace: Vec<char>,
    nq: Vec<char>,
    /// Necessary ASCII subsequence (all alphanumeric bytes of `ql`, or all non-whitespace bytes
    /// when `ql` has no alphanumerics) for an allocation-free early reject on ASCII candidates.
    ascii_req: Vec<u8>,
    /// The bytes of `ascii_req` as a set, to skip a candidate missing one without scanning it.
    ascii_req_mask: u128,
    ql_bytes: Vec<u8>,
    q_nospace_bytes: Vec<u8>,
    nq_bytes: Vec<u8>,
    is_ascii: bool,
}

/// The set of ASCII-lowercased bytes in `s`, one bit each.
fn ascii_mask(s: &[u8]) -> u128 {
    let mut m = 0u128;
    for &b in s {
        let lo = b.to_ascii_lowercase();
        if lo < 128 {
            m |= 1u128 << lo;
        }
    }
    m
}

impl PreparedQuery {
    fn new(query: &str) -> Self {
        let ql = query.trim().to_lowercase();
        let is_ascii = query.is_ascii() && ql.is_ascii();
        if is_ascii {
            let ql_bytes = ql.as_bytes().to_vec();
            let q_nospace_bytes: Vec<u8> = ql_bytes.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect();
            let mut nq_bytes = Vec::with_capacity(ql_bytes.len());
            for &b in &ql_bytes {
                if b.is_ascii_alphanumeric() {
                    nq_bytes.push(b);
                } else if b.is_ascii_whitespace() && nq_bytes.last().is_some_and(|&l| l != b' ') {
                    nq_bytes.push(b' ');
                }
            }
            while nq_bytes.last() == Some(&b' ') {
                nq_bytes.pop();
            }
            let alnum: Vec<u8> = q_nospace_bytes.iter().copied().filter(u8::is_ascii_alphanumeric).collect();
            let ascii_req = if alnum.is_empty() { q_nospace_bytes.clone() } else { alnum };
            let ascii_req_mask = ascii_mask(&ascii_req);
            return Self {
                ql,
                ql_chars: Vec::new(),
                q_nospace: Vec::new(),
                nq: Vec::new(),
                ascii_req,
                ascii_req_mask,
                ql_bytes,
                q_nospace_bytes,
                nq_bytes,
                is_ascii: true,
            };
        }
        let ql_chars: Vec<char> = ql.chars().collect();
        let q_nospace: Vec<char> = ql_chars.iter().copied().filter(|c| !c.is_whitespace()).collect();
        let nq = loose(&ql_chars).0;
        Self {
            ql,
            ql_chars,
            q_nospace,
            nq,
            ascii_req: Vec::new(),
            ascii_req_mask: 0,
            ql_bytes: Vec::new(),
            q_nospace_bytes: Vec::new(),
            nq_bytes: Vec::new(),
            is_ascii: false,
        }
    }

    fn is_empty(&self) -> bool {
        if self.is_ascii { self.q_nospace_bytes.is_empty() } else { self.q_nospace.is_empty() }
    }

    fn dense(&self, s: i64) -> bool {
        let n = (if self.is_ascii { self.q_nospace_bytes.len() } else { self.q_nospace.len() }) as i64;
        n < 2 || s >= WORD || s >= 18 * n
    }

    fn ascii_subseq_ok(&self, tb: &[u8]) -> bool {
        let req = &self.ascii_req;
        if req.is_empty() {
            return true;
        }
        let mut ri = 0;
        let mut target = req[0];
        for &b in tb {
            if b.to_ascii_lowercase() == target {
                ri += 1;
                if ri == req.len() {
                    return true;
                }
                target = req[ri];
            }
        }
        false
    }
}

/// How well `query` matches `text`. Exact prefix of the text or of a word scores far above a
/// subsequence. `None` when the letters are not all there in order.
pub fn score(query: &str, text: &str) -> Option<(i64, Vec<usize>)> {
    let pq = PreparedQuery::new(query);
    score_prepared(&pq, text, true)
}

#[cfg(test)]
fn score_full(query: &str, text: &str) -> Option<(i64, Vec<usize>)> {
    let pq = PreparedQuery::new(query);
    if pq.is_empty() {
        return Some((0, vec![]));
    }
    score_unicode(&pq, text, true)
}

fn score_prepared(pq: &PreparedQuery, text: &str, need_hits: bool) -> Option<(i64, Vec<usize>)> {
    if pq.is_empty() {
        return Some((0, vec![]));
    }
    if pq.is_ascii {
        if text.is_ascii() {
            return score_ascii(pq, text.as_bytes(), need_hits);
        }
        // Only U+017F (ſ -> s) and U+212A (K -> k) lowercase from non-ASCII into ASCII.
        // Without them, an ASCII query cannot match if its byte subsequence is absent from UTF-8.
        // U+0130 (capital I with dot) lowercases to `i` plus a combining dot, so it goes too.
        if !pq.ascii_subseq_ok(text.as_bytes()) && !text.contains(['\u{0130}', '\u{017F}', '\u{212A}']) {
            return None;
        }
    }
    score_unicode(pq, text, need_hits)
}

fn score_ascii(pq: &PreparedQuery, tb: &[u8], need_hits: bool) -> Option<(i64, Vec<usize>)> {
    if !pq.ascii_subseq_ok(tb) {
        return None;
    }
    strong_ascii(pq, tb, need_hits).or_else(|| fuzzy_ascii(pq, tb, need_hits))
}

/// The query starts the text, or a word of it.
fn strong_ascii(pq: &PreparedQuery, tb: &[u8], need_hits: bool) -> Option<(i64, Vec<usize>)> {
    let qlb = &pq.ql_bytes;
    let qlen = qlb.len();
    // Prefix of the whole text.
    if tb.len() >= qlen && tb[..qlen].iter().zip(qlb).all(|(a, b)| a.to_ascii_lowercase() == *b) {
        let hits = if need_hits { (0..qlen).collect() } else { Vec::new() };
        return Some((PREFIX + 100 - tb.len().min(100) as i64, hits));
    }
    // The same, ignoring punctuation: "theme moss" is a prefix of "Theme: Moss".
    let nq = &pq.nq_bytes;
    if !nq.is_empty() {
        let mut nqi = 0usize;
        let mut has_any = false;
        let mut prev_space = false;
        let mut hits = if need_hits { Vec::with_capacity(nq.len()) } else { Vec::new() };
        for (i, &b) in tb.iter().enumerate() {
            if b.is_ascii_alphanumeric() {
                if prev_space {
                    if nq[nqi] != b' ' {
                        break;
                    }
                    nqi += 1;
                    prev_space = false;
                }
                if b.to_ascii_lowercase() != nq[nqi] {
                    break;
                }
                if need_hits {
                    hits.push(i);
                }
                nqi += 1;
                has_any = true;
                if nqi == nq.len() {
                    return Some((PREFIX + 100 - tb.len().min(100) as i64 - 1, hits));
                }
            } else if b.is_ascii_whitespace() && has_any {
                prev_space = true;
            }
        }
    }
    // Prefix of a word.
    if tb.len() >= qlen {
        let first = qlb[0];
        for (ci, b) in tb[..=tb.len() - qlen].iter().enumerate() {
            if b.to_ascii_lowercase() == first
                && (ci == 0 || !tb[ci - 1].is_ascii_alphanumeric())
                && b.is_ascii_alphanumeric()
                && tb[ci + 1..ci + qlen].iter().zip(&qlb[1..]).all(|(a, c)| a.to_ascii_lowercase() == *c)
            {
                let hits = if need_hits { (ci..ci + qlen).collect() } else { Vec::new() };
                return Some((WORD + 100 - ci.min(100) as i64, hits));
            }
        }
    }
    None
}

/// The query's letters in order, rewarding runs and word starts.
fn fuzzy_ascii(pq: &PreparedQuery, tb: &[u8], need_hits: bool) -> Option<(i64, Vec<usize>)> {
    let qb = &pq.q_nospace_bytes;
    let mut hits = if need_hits { Vec::with_capacity(qb.len()) } else { Vec::new() };
    let mut qi = 0usize;
    let mut s = 0i64;
    let mut run = 0i64;
    let mut first_hit = 0usize;
    let mut last_hit = usize::MAX;
    for (ci, &b) in tb.iter().enumerate() {
        if b.to_ascii_lowercase() == qb[qi] {
            let boundary = ci == 0 || !tb[ci - 1].is_ascii_alphanumeric();
            run = if last_hit != usize::MAX && last_hit + 1 == ci { run + 1 } else { 0 };
            s += 10 + run * 8 + if boundary { 12 } else { 0 };
            if qi == 0 {
                first_hit = ci;
            }
            last_hit = ci;
            if need_hits {
                hits.push(ci);
            }
            qi += 1;
            if qi == qb.len() {
                break;
            }
        }
    }
    if qi < qb.len() {
        return None;
    }
    let spread = (last_hit - first_hit) as i64;
    Some((s - spread, hits))
}

fn score_unicode(pq: &PreparedQuery, text: &str, need_hits: bool) -> Option<(i64, Vec<usize>)> {
    let ql_chars: Vec<char>;
    let q_nospace: Vec<char>;
    let nq_owned: Vec<char>;
    let (ql_c, q, nq): (&[char], &[char], &[char]) = if pq.is_ascii {
        ql_chars = pq.ql.chars().collect();
        q_nospace = ql_chars.iter().copied().filter(|c| !c.is_whitespace()).collect();
        nq_owned = loose(&ql_chars).0;
        (&ql_chars, &q_nospace, &nq_owned)
    } else {
        (&pq.ql_chars, &pq.q_nospace, &pq.nq)
    };
    let t: Vec<char> = text.to_lowercase().chars().collect();
    // Prefix of the whole text.
    if t.starts_with(ql_c) {
        let hits = if need_hits { (0..ql_c.len()).collect() } else { Vec::new() };
        return Some((PREFIX + 100 - t.len().min(100) as i64, hits));
    }
    // The same, ignoring punctuation: "theme moss" is a prefix of "Theme: Moss".
    let (nt, map) = loose(&t);
    if !nq.is_empty() && nt.len() >= nq.len() && nt[..nq.len()] == nq[..] {
        let hits = if need_hits {
            map[..nq.len()].iter().zip(nq).filter(|(_, c)| **c != ' ').map(|(i, _)| *i).collect()
        } else {
            Vec::new()
        };
        return Some((PREFIX + 100 - t.len().min(100) as i64 - 1, hits));
    }
    // Prefix of a word.
    for (ci, c) in t.iter().enumerate() {
        let boundary = ci == 0 || !t[ci - 1].is_alphanumeric();
        if boundary && c.is_alphanumeric() && t[ci..].starts_with(ql_c) {
            let hits = if need_hits { (ci..ci + ql_c.len()).collect() } else { Vec::new() };
            return Some((WORD + 100 - ci.min(100) as i64, hits));
        }
    }
    // Subsequence, rewarding runs and word starts.
    let mut hits = if need_hits { Vec::with_capacity(q.len()) } else { Vec::new() };
    let mut qi = 0;
    let mut s = 0i64;
    let mut run = 0i64;
    let mut first_hit = 0usize;
    let mut last_hit = usize::MAX;
    for (ci, c) in t.iter().enumerate() {
        if *c == q[qi] {
            let boundary = ci == 0 || !t[ci - 1].is_alphanumeric();
            run = if last_hit != usize::MAX && last_hit + 1 == ci { run + 1 } else { 0 };
            s += 10 + run * 8 + if boundary { 12 } else { 0 };
            if qi == 0 {
                first_hit = ci;
            }
            last_hit = ci;
            if need_hits {
                hits.push(ci);
            }
            qi += 1;
            if qi == q.len() {
                break;
            }
        }
    }
    if qi < q.len() {
        return None;
    }
    let spread = (last_hit - first_hit) as i64;
    Some((s - spread, hits))
}

// ---- Ranking every source -----------------------------------------------------------------------

struct ActionEntry {
    action: Action,
    /// Keep is one command with two faces: this one shows while its tab or folder is kept
    /// (`Some(true)`), or while it is not.
    when_kept: Option<bool>,
    title: &'static str,
    other_titles: &'static [&'static str],
    title_lower: String,
    words_lower: String,
    /// `ascii_mask` of `words_lower`, and whether it is all ASCII (the mask then says it all).
    words_ascii_mask: u128,
    words_is_ascii: bool,
}

/// The score of a query that is another title of the command, but for the end of its last word:
/// "open a" is not yet "open a new tab". One word alone ranks by title and keywords like any other.
fn other_title_score(ql: &str, old: &[&str]) -> Option<(i64, Vec<usize>)> {
    let words = |s: &str| s.split(' ').count();
    old.iter().any(|o| *o == ql || (ql.contains(' ') && o.starts_with(ql) && words(ql) == words(o))).then_some((WORD + 100, vec![]))
}

fn action_entries() -> &'static [ActionEntry] {
    static ENTRIES: OnceLock<Vec<ActionEntry>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let faces = Action::ALL.into_iter().flat_map(|a| match a {
            Action::KeepTab => vec![(a, a, Some(false)), (a, Action::ReleaseTab, Some(true))],
            Action::KeepFolder => vec![(a, a, Some(false)), (a, Action::ReleaseFolder, Some(true))],
            _ => vec![(a, a, None)],
        });
        faces
            .map(|(action, words, when_kept)| {
                let title = words.title();
                let title_lower = title.to_lowercase();
                let words_lower = format!("{title} {}", words.keywords()).to_lowercase();
                let words_ascii_mask = ascii_mask(words_lower.as_bytes());
                let words_is_ascii = words_lower.is_ascii();
                ActionEntry { action, when_kept, title, other_titles: words.other_titles(), title_lower, words_lower, words_ascii_mask, words_is_ascii }
            })
            .collect()
    })
}

/// What the commands need to know about the tab on screen and its folder, found once per ranking.
#[derive(Clone, Copy)]
struct Facts {
    in_folder: bool,
    /// The folder is kept, and so is the active tab.
    kept: bool,
    tab_kept: bool,
    open: usize,
    private: bool,
    /// There is a tab on screen; it shows a website, not a page of Lointain's own; it is one half
    /// of a split; it is a kept one that left its address.
    tab: bool,
    website: bool,
    split: bool,
    away: bool,
}

impl Facts {
    fn of(b: &Browser) -> Self {
        let folder = b.active_folder();
        let tab = b.active_tab();
        Facts {
            in_folder: folder.is_some(),
            kept: folder.is_some_and(|f| f.section == crate::model::Section::Kept),
            tab_kept: b.current().active.and_then(|a| b.current().tab_kind(a)) == Some(crate::model::TabKind::Kept),
            open: folder.map_or(0, |f| f.tabs.iter().filter(|&&t| b.tab(t).is_some_and(|x| x.open)).count()),
            private: b.in_private(),
            tab: tab.is_some(),
            website: tab.is_some_and(|t| !url::is_native(&t.url)),
            split: tab.is_some_and(|t| b.current().split_of(t.id).is_some()),
            away: tab.is_some_and(|t| t.is_away()),
        }
    }
    /// Whether `action` has something to act on now. The bar offers no other.
    fn applies(self, action: Action) -> bool {
        match action {
            Action::ReleaseFolder => self.kept,
            Action::SplitInFolder => self.open >= 2,
            Action::CloseFolderTabs => self.open > 0,
            Action::KeepFolder | Action::LetGoFolder | Action::DuplicateFolder | Action::SearchInFolder | Action::FolderColour => self.in_folder,
            // Always reachable outside private browsing: an empty shelf says so.
            Action::Shelf => !self.private,
            Action::CloseTab | Action::PinTab | Action::KeepTab | Action::MoveTabUp | Action::MoveTabDown | Action::SplitWith | Action::NewTabInSplit => self.tab,
            // What Chromium does to a page. Lointain draws its own pages itself.
            Action::FindInPage | Action::MuteTab | Action::CopyUrl | Action::Reload | Action::Back | Action::Forward => self.website,
            Action::Print | Action::DevTools | Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => self.website,
            Action::FlipSplit | Action::SwapSplit | Action::FocusOtherSplit | Action::Unsplit => self.split,
            Action::ReturnToOriginal | Action::UpdateSavedUrl => self.away,
            // Private tabs never sleep, and bookmarks go into a Space that stays.
            Action::SleepOthers | Action::ImportBookmarks => !self.private,
            _ => true,
        }
    }
}

/// Commands that act on more than the tab on screen rank just under a built-in command that
/// matches as well ("close" and "tabs" keep Close tab first), and "folder" alone leads with Search
/// in this folder, the one that changes nothing.
const MANY_TABS_SHADE: i64 = 40;
fn acts_on_many_tabs(a: Action) -> bool {
    is_bulk_folder_action(a) || matches!(a, Action::SleepOthers | Action::Unsplit)
}
pub fn is_bulk_folder_action(a: Action) -> bool {
    matches!(
        a,
        Action::KeepFolder | Action::ReleaseFolder | Action::CloseFolderTabs | Action::LetGoFolder | Action::SplitInFolder | Action::DuplicateFolder | Action::FolderColour
    )
}

/// Fuzzy-only matches never reach this, so any prefix match outranks any fuzzy one.
pub const WORD: i64 = 10_000;
pub const PREFIX: i64 = 20_000;

/// What an empty bar offers to do to the tab on screen, in short words chosen for the state it is
/// in: nothing without a tab. `copyable`: its address can be copied (a page, not Settings).
pub fn here_actions(b: &Browser, copyable: bool) -> Vec<Item> {
    use crate::model::{Section, TabKind};
    let sp = b.current();
    let Some(t) = sp.active.and_then(|a| b.tab(a)) else { return vec![] };
    let folder = sp.folder_of(t.id);
    let mut out: Vec<(Action, &str)> = Vec::with_capacity(5);
    match sp.tab_kind(t.id) {
        // Unpinning is the way back for a pinned tab, as in its menu.
        Some(TabKind::Pinned) => out.push((Action::PinTab, "Unpin")),
        Some(TabKind::Kept) => {
            if t.is_away() {
                out.push((Action::ReturnToOriginal, "Return to original"));
            }
            out.push((Action::KeepTab, "Stop keeping"));
        }
        _ => out.push((Action::KeepTab, "Keep")),
    }
    match folder {
        // An agent's folder that waits for an answer has rows of its own above.
        Some(f) if f.section == Section::Regular && !f.owner.as_ref().is_some_and(|o| o.done) => out.push((Action::KeepFolder, "Keep folder")),
        None if sp.tab_kind(t.id) != Some(TabKind::Pinned) && !t.is_away() => out.push((Action::PinTab, "Pin")),
        _ => {}
    }
    out.push(if sp.split_of(t.id).is_some() { (Action::Unsplit, "Separate split") } else { (Action::NewTabInSplit, "Split") });
    if copyable {
        out.push((Action::CopyUrl, "Copy link"));
    }
    out.into_iter().map(|(a, title)| Item { kind: Kind::Here, title: title.into(), subtitle: String::new(), target: Target::Action(a), score: 0, hits: vec![] }).collect()
}

/// A page's visits lose half their weight in this many seconds without one.
const HABIT_HALF_LIFE: f64 = 30.0 * 86_400.0;
/// More visits than this count for no more.
const HABIT_VISITS: u32 = 200;
/// What each doubling of a page's habit is worth, beside a text match's 0 to 100 for its place.
const HABIT_POINTS: f64 = 60.0;
/// More than [`habit_points`] ever gives.
const HABIT_MOST: i64 = 460;
/// How far a title or address that starts with the query is ahead of one with a later word that
/// does, between two pages of the history.
const START_LEAD: i64 = 150;

/// How much a page is used now: its visits, fading since the last one. One dated in the future
/// (the clock was wrong) is as doubtful as an old one.
fn habit(h: &HistoryEntry, now: u64) -> f64 {
    f64::from(h.visits.clamp(1, HABIT_VISITS)) * (-(now.abs_diff(h.last) as f64) / HABIT_HALF_LIFE).exp2()
}

fn habit_points(habit: f64) -> i64 {
    (HABIT_POINTS * (1.0 + habit).log2()) as i64
}

/// A text match's score as pages of the history are compared with each other: a page in daily use
/// may pass one whose title merely starts with the query. A fuzzy match stays below both.
fn page_match(text: i64) -> i64 {
    // An address scores up to 40 lower than a title, so its tiers start lower too.
    if text >= PREFIX - 100 { text - PREFIX + WORD + START_LEAD } else { text }
}

/// The place of a page that has the query's words, but apart: under every tab, command and Space
/// that matches the query as it was typed, a command's keyword (`WORD - 200`) included.
const WORDS_APART: i64 = WORD - 300;

/// The words of a query of several, for [`words_apart`]: those with something to match, the
/// longest first, as most pages lack it.
fn words_of(pq: &PreparedQuery) -> Vec<PreparedQuery> {
    let mut words: Vec<&str> = pq.ql.split_whitespace().filter(|w| w.contains(char::is_alphanumeric)).collect();
    words.sort_by_key(|w| std::cmp::Reverse(w.len()));
    words.into_iter().map(PreparedQuery::new).collect()
}

/// The match of a word the text has, whole or as the start of one of its words.
fn has_word(word: &PreparedQuery, text: &str, need_hits: bool) -> Option<(i64, Vec<usize>)> {
    if word.is_ascii && text.is_ascii() {
        return strong_ascii(word, text.as_bytes(), need_hits);
    }
    score_prepared(word, text, need_hits).filter(|(s, _)| *s >= WORD)
}

/// How well a page matches `words` in any order, in its title or its address: each must be a
/// whole word there, or start one. On the scale of [`page_match`], a little under the same words
/// side by side.
fn words_apart(words: &[PreparedQuery], title: &str, disp: &str) -> Option<i64> {
    let strong = |w: &PreparedQuery, text: &str| has_word(w, text, false).map(|(s, _)| s);
    let mut total = 0;
    for w in words {
        total += page_match(strong(w, title).max(strong(w, disp).map(|s| s - 40))?);
    }
    Some(total / words.len() as i64 - START_LEAD)
}

/// Where `words` are in `title`, those that are.
fn word_hits(words: &[PreparedQuery], title: &str) -> Vec<usize> {
    let mut hits: Vec<usize> = words.iter().filter_map(|w| has_word(w, title, true)).flat_map(|(_, hits)| hits).collect();
    hits.sort_unstable();
    hits.dedup();
    hits
}

/// Ranks every source for `query`. Pages of the history take the places their words alone earn
/// them among tabs, commands and Spaces; how much and how lately each was used, and what was
/// picked for this before, only decides which page gets which of those places. An empty query
/// lists the current space's open tabs, most recent first.
pub fn rank(query: &str, src: &Sources) -> Vec<Item> {
    let q = query.trim();
    let mut out: Vec<Item> = vec![];
    let b = src.browser;

    if q.is_empty() {
        // The tab you are on is not somewhere to go; only currently open tabs list as recent.
        let here = b.current().active;
        let mut tabs: Vec<_> = b.current().ordered().filter(|id| Some(*id) != here).filter_map(|id| b.tab(id)).filter(|t| t.open).collect();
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
    let pq = PreparedQuery::new(q);
    let query_words: Vec<PreparedQuery> = if pq.ql.contains(char::is_whitespace) {
        pq.ql.split_whitespace().map(PreparedQuery::new).collect()
    } else {
        Vec::new()
    };
    let newest_tab = b.tabs.values().map(|t| t.last_active).max().unwrap_or(0);

    for t in same_side(b) {
        let label = t.label_cow();
        let disp = url::display_str(if t.open { &t.url } else { t.original_url() });
        let sp = b.space(t.space);
        let space_name = sp.map(|s| s.name.as_str()).unwrap_or("");
        let folder = sp.and_then(|s| s.folder_of(t.id));
        let folder_name = folder.map(|f| f.name.as_str());
        let saved_title = (t.open && t.is_away())
            .then(|| t.saved_title.as_deref())
            .flatten()
            .filter(|st| !st.trim().is_empty() && *st != label.as_ref());
        let orig_disp = (t.open && t.is_away()).then(|| url::display_str(t.original_url()));
        let is_kept = !t.open
            || sp.is_some_and(|s| s.kept.contains(&t.id))
            || folder.is_some_and(|f| f.section == crate::model::Section::Kept);

        // Scattered letters across a long URL or label are not a match: same rule as commands.
        let mut best = [
            score_prepared(&pq, &label, true),
            saved_title.and_then(|st| score_prepared(&pq, st, false).map(|(s, _)| (s - 15, vec![]))),
            folder_name.and_then(|fname| score_prepared(&pq, fname, false).map(|(s, _)| (s - 25, vec![]))),
            (!space_name.is_empty())
                .then(|| score_prepared(&pq, space_name, false).map(|(s, _)| (s - 40, vec![])))
                .flatten(),
            score_prepared(&pq, disp, false).map(|(s, _)| (s - 50, vec![])),
            orig_disp
                .and_then(|od| score_prepared(&pq, od, false).map(|(s, _)| (s - 55, vec![]))),
        ]
        .into_iter()
        .flatten()
        .filter(|(s, _)| pq.dense(*s))
        .max_by_key(|(s, _)| *s);

        // Multi-word queries can match across title, Space, folder, URL, and kept state
        // (e.g. "work italy", "dolomites work", "personal kept"). Every word must be a strong
        // prefix/word match on at least one field so scattered letters never false-match.
        if best.is_none() && query_words.len() >= 2 {
            let mut matched_title = false;
            let mut total = 0i64;
            let all_match = query_words.iter().all(|wpq| {
                let title_hit = score_prepared(wpq, &label, false).filter(|(s, _)| *s >= WORD);
                if title_hit.is_some() {
                    matched_title = true;
                }
                let word_best = [
                    title_hit.map(|(s, _)| s),
                    saved_title.and_then(|st| score_prepared(wpq, st, false).filter(|(s, _)| *s >= WORD).map(|(s, _)| s - 15)),
                    folder_name.and_then(|fname| score_prepared(wpq, fname, false).filter(|(s, _)| *s >= WORD).map(|(s, _)| s - 25)),
                    (!space_name.is_empty())
                        .then(|| score_prepared(wpq, space_name, false).filter(|(s, _)| *s >= WORD).map(|(s, _)| s - 40))
                        .flatten(),
                    score_prepared(wpq, disp, false).filter(|(s, _)| *s >= WORD).map(|(s, _)| s - 50),
                    orig_disp
                        .and_then(|od| score_prepared(wpq, od, false).filter(|(s, _)| *s >= WORD).map(|(s, _)| s - 55)),
                    (is_kept && wpq.ql.len() >= 3 && "kept".starts_with(&wpq.ql)).then_some(WORD - 30),
                ]
                .into_iter()
                .flatten()
                .max();
                if let Some(ws) = word_best {
                    total += ws;
                    true
                } else {
                    false
                }
            });
            if all_match {
                let avg = total / (query_words.len() as i64);
                let title_bonus = if matched_title { 40 } else { 0 };
                best = Some((avg.min(PREFIX - 100) + title_bonus, vec![]));
            }
        }

        if let Some((s, hits)) = best {
            let space_bonus = if t.space == b.active_space { 30 } else { 0 };
            let open_bonus = if t.open { 10 } else { 0 };
            let subtitle = tab_context_label(b, t);
            let rec = 40 - (newest_tab.saturating_sub(t.last_active) as i64).min(40);
            out.push(Item {
                kind: Kind::Tab,
                title: label.into_owned(),
                subtitle,
                target: Target::Tab(t.id),
                score: s + 60 + space_bonus + open_bonus + rec,
                hits,
            });
        }
    }

    if !src.history.is_empty() {
        // Hosts ignore case, but paths, queries and fragments can identify different pages.
        // The key borrows from the URL: hashing and comparing fold the host's ASCII case.
        struct PageKey<'a>(&'a str, &'a str, &'a str);
        impl PartialEq for PageKey<'_> {
            fn eq(&self, o: &Self) -> bool {
                self.0 == o.0 && self.2 == o.2 && self.1.eq_ignore_ascii_case(o.1)
            }
        }
        impl Eq for PageKey<'_> {}
        impl std::hash::Hash for PageKey<'_> {
            fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
                self.0.hash(state);
                for b in self.1.bytes() {
                    state.write_u8(b.to_ascii_lowercase());
                }
                self.2.hash(state);
            }
        }
        fn page_key(raw: &str) -> PageKey<'_> {
            let (scheme, rest) = raw.split_once("://").unwrap_or(("", raw));
            let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            let host = url::strip_www_ci(&rest[..end]);
            let path = &rest[end..];
            PageKey(scheme, host, if path.contains(['?', '#']) { path } else { path.trim_end_matches('/') })
        }
        // Build `open_urls` lazily only on the first matching history row, and keep only the
        // 9 best pages and the 9 best places before allocating `Item` strings/hits.
        let mut open_urls: Option<std::collections::HashSet<PageKey<'_>>> = None;
        #[derive(Clone, Copy, PartialEq)]
        enum By {
            Title,
            Address,
            /// The query's words, apart.
            Words,
        }
        struct Found<'a> {
            /// Higher first, then the title.
            order: (i64, u32),
            title: &'a str,
            disp: &'a str,
            page: &'a HistoryEntry,
            by: By,
        }
        let mut found: Vec<Found> = Vec::with_capacity(10);
        let mut places: Vec<i64> = Vec::with_capacity(10);
        let learned = picks::learned(q, src.picks, src.now);
        let learned_most = learned.values().copied().max().unwrap_or(0);
        let words = if query_words.len() >= 2 { words_of(&pq) } else { Vec::new() };
        for h in src.history {
            let disp = url::display_str(&h.url);
            let title_str = if h.title.is_empty() { disp } else { h.title.as_str() };
            let title_match = score_prepared(&pq, title_str, false).filter(|(s, _)| pq.dense(*s)).map(|(s, _)| s);
            // With no title the title is the address, which then always outscores itself less 40.
            let disp_match = if h.title.is_empty() { None } else { score_prepared(&pq, disp, false).map(|(s, _)| s - 40).filter(|s| pq.dense(*s)) };
            let whole = match (title_match, disp_match) {
                // On a tie the address wins, as `max_by_key` (the last of equal maxima) did.
                (Some(ts), Some(ds)) if ds >= ts => Some((ds, By::Address)),
                (Some(ts), _) => Some((ts, By::Title)),
                (None, Some(ds)) => Some((ds, By::Address)),
                (None, None) => None,
            };
            let full = found.len() == 9;
            let points = std::cell::LazyCell::new(|| {
                let picked = if learned.is_empty() { 0 } else { learned.get(session::page_key(&h.url)).copied().unwrap_or(0) };
                habit_points(habit(h, src.now)) + picked
            });
            // The words apart give this much at most.
            let apart = words.len() >= 2 && !(full && WORDS_APART <= places[8] && WORD + 100 + *points < found[8].order.0);
            let (text, matched, by) = match whole {
                Some((s, by)) if s >= WORD - 40 => (s, page_match(s), by),
                _ => match apart.then(|| words_apart(&words, title_str, disp)).flatten() {
                    Some(m) => (WORDS_APART, m, By::Words),
                    None => match whole {
                        Some((s, by)) => (s, page_match(s), by),
                        None => continue,
                    },
                },
            };
            let placed = !full || text > places[8];
            if !placed && matched + HABIT_MOST + learned_most < found[8].order.0 {
                continue;
            }
            let order = (matched + *points, h.visits);
            let listed = !full || (order, std::cmp::Reverse(title_str)) > (found[8].order, std::cmp::Reverse(found[8].title));
            if !placed && !listed {
                continue;
            }
            let open = open_urls.get_or_insert_with(|| same_side(b).map(|t| page_key(&t.url)).collect());
            if open.contains(&page_key(&h.url)) {
                continue;
            }
            places.insert(places.partition_point(|p| *p >= text), text);
            places.truncate(9);
            let at = found.partition_point(|f| f.order > order || (f.order == order && f.title <= title_str));
            found.insert(at, Found { order, title: title_str, disp, page: h, by });
            found.truncate(9);
        }
        for (f, place) in found.into_iter().zip(places) {
            let hits = match f.by {
                By::Title => score_prepared(&pq, f.title, true).map(|(_, hits)| hits).unwrap_or_default(),
                By::Address => Vec::new(),
                By::Words => word_hits(&words, f.title),
            };
            out.push(Item {
                kind: Kind::History,
                title: f.title.to_string(),
                subtitle: f.disp.to_string(),
                target: Target::Open(f.page.url.clone()),
                score: place,
                hits,
            });
        }
    }

    // Preprocessed once per key and against pre-lowercased static actions.
    let ql = pq.ql.as_str();
    let has_delete = ql.split_whitespace().any(|w| w == "delete");
    // Resetting a space's logins is as final as deleting it: only for its own words, and a bare
    // "reset" (which in a browser means zoom or settings) is not enough on its own.
    let words: Vec<&str> = ql.split_whitespace().collect();
    let has_reset = words.iter().any(|w| matches!(*w, "signout" | "logout"))
        || (words.contains(&"sign") && words.contains(&"out"))
        || (words.contains(&"reset")
            && words.iter().any(|w| ["login", "logins", "cookie", "cookies", "site", "data", "space", "this", "sign"].contains(w) || b.current().name.to_lowercase() == *w));
    let asks_to_let_go = ql.starts_with("let go")
        || (ql.len() >= 3 && "let go".starts_with(ql))
        || ql.split_whitespace().any(|w| w.len() >= 4 && ("archive".starts_with(w) || "stow".starts_with(w)));
    // It empties every other tab: "memory" or "other" is no wish for that, and searches first.
    let asks_to_sleep = words.iter().any(|w| matches!(*w, "sleep" | "asleep" | "unload" | "suspend"));
    let q_chars = ql.chars().count();
    let in_private = b.in_private();
    let can_archive = !in_private && b.can_archive_normal();
    let facts = Facts::of(b);
    let active_folder = b.active_folder();
    for entry in action_entries() {
        // One with nothing to act on (a folder command outside a folder, a split's without one) is
        // never offered, so it takes no row from what the query matches.
        if !facts.applies(entry.action) {
            continue;
        }
        if let Some(kept) = entry.when_kept
            && kept != if entry.action == Action::KeepTab { facts.tab_kept } else { facts.kept }
        {
            continue;
        }
        // Destructive: only for the whole word, never a guess from a few letters.
        if entry.action == Action::DeleteSpace && !has_delete {
            continue;
        }
        // Never in private browsing (its jar ends with the session), and only for its words.
        if entry.action == Action::SignOutSpace && (in_private || !has_reset) {
            continue;
        }
        // As final: only for "forget" with its words, never in private browsing.
        let has_forget = words.contains(&"forget") && words.iter().any(|w| ["login", "logins", "unused", "cookies", "jars", "jar", "kept"].contains(w));
        if entry.action == Action::ForgetUnusedLogins && (in_private || !has_forget) {
            continue;
        }
        // Private browsing has no renameable normal Space.
        if entry.action == Action::RenameSpace && in_private {
            continue;
        }
        // What is on the shelf stays out of normal browsing: its command comes only when asked for
        // (>= 3 chars), and never inside private browsing.
        if entry.action == Action::Shelf && (in_private || q_chars < 3) {
            continue;
        }
        // Letting a Space go needs another normal one to stay, outside private browsing, and the
        // words for it ("let go", "arch...", "stow..."), never a Space's name alone.
        if entry.action == Action::ArchiveSpace {
            if !can_archive || !asks_to_let_go {
                continue;
            }
            let dynamic_title = format!("Let go of {} Space", b.current().name);
            let dyn_lower = dynamic_title.to_lowercase();
            let dyn_words = format!("{dyn_lower} {} archive {} space {}", entry.title_lower, b.current().name.to_lowercase(), entry.action.keywords());
            let best = other_title_score(ql, entry.other_titles)
                .or_else(|| command_score_prepared(&pq, &dynamic_title, &dyn_lower, &dyn_words, true))
                .or_else(|| command_score_prepared(&pq, entry.title, &entry.title_lower, &entry.words_lower, true).map(|(s, _)| (s, vec![])));
            if let Some((s, hits)) = best {
                out.push(Item {
                    kind: Kind::Command,
                    title: dynamic_title,
                    subtitle: "Command".into(),
                    target: Target::Action(Action::ArchiveSpace),
                    score: s,
                    hits,
                });
            }
            continue;
        }
        // A folder command is shown with its folder's name ("Keep “Transit”"): rank it by that
        // name too, so the words on screen find it; "this folder" still does.
        if let Some(f) = active_folder.filter(|_| entry.title.contains("this folder")) {
            // Private browsing has no shelf: there it closes for good, and says so.
            let title = if in_private && entry.action == Action::LetGoFolder { "Close this folder for good" } else { entry.title };
            let shown = title.replace("this folder", &format!("“{}”", f.name));
            let shown_lower = shown.to_lowercase();
            // "archive trip", the words of earlier builds, finds Let go of “Trip”.
            let name = f.name.to_lowercase();
            let once = if entry.action == Action::LetGoFolder { format!("archive {name}") } else { String::new() };
            let words = format!("{shown_lower} {name} {once} {}", entry.words_lower);
            let old = other_title_score(ql, entry.other_titles).or_else(|| if once.is_empty() { None } else { other_title_score(ql, &[once.as_str()]) });
            if let Some((s, hits)) = old.or_else(|| command_score_prepared(&pq, &shown, &shown_lower, &words, true)) {
                let s = if acts_on_many_tabs(entry.action) { s - MANY_TABS_SHADE } else { s };
                out.push(Item { kind: Kind::Command, title: shown, subtitle: "Command".into(), target: Target::Action(entry.action), score: s, hits });
            }
            continue;
        }
        // A query byte the command's words lack fails `command_score_prepared`'s own subsequence
        // check; the masks say so without scanning the words.
        let other = other_title_score(ql, entry.other_titles);
        if other.is_none() && pq.is_ascii && entry.words_is_ascii && pq.ascii_req_mask & !entry.words_ascii_mask != 0 {
            continue;
        }
        if let Some((s, hits)) = other.or_else(|| command_score_prepared(&pq, entry.title, &entry.title_lower, &entry.words_lower, true)) {
            // A native tab with the same title must not bury its own open command.
            // Keep an exact Space match ahead so web search still leads in that case.
            let s = if matches!(entry.action, Action::Settings | Action::History) && ql == entry.title_lower {
                PREFIX + 9_999
            } else if entry.action == Action::SleepOthers && s < PREFIX - 100 && !asks_to_sleep {
                s - 200
            } else if acts_on_many_tabs(entry.action) {
                s - MANY_TABS_SHADE
            } else {
                s
            };
            out.push(Item { kind: Kind::Command, title: entry.title.into(), subtitle: "Command".into(), target: Target::Action(entry.action), score: s, hits });
        }
    }
    for m in src.mods {
        if let Some((s, hits)) = mod_score_prepared(&pq, &m.title, &m.keywords, m.id.starts_with("move-tab:")) {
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
        if s.private {
            continue;
        }
        if let Some((sc, hits)) = score_prepared(&pq, &s.name, true) {
            let exact = s.name.trim().eq_ignore_ascii_case(q);
            let space_score = if exact { PREFIX + 10_000 } else { sc - 100 };
            out.push(Item { kind: Kind::Space, title: s.name.clone(), subtitle: "Space".into(), target: Target::Space(s.id), score: space_score, hits });
        }
    }

    // Pages of the history are in their order already.
    let by_title = |a: &Item, b: &Item| if a.kind == Kind::History { std::cmp::Ordering::Equal } else { a.title.cmp(&b.title) };
    let everyday = |i: &Item| if let Target::Action(a) = i.target { a.everyday() } else { Action::EVERYDAY.len() };
    out.sort_by(|a, b| b.score.cmp(&a.score).then(a.kind.cmp(&b.kind)).then_with(|| everyday(a).cmp(&everyday(b))).then_with(|| by_title(a, b)));
    // The best command: one typed by name stays in sight however many pages match, and an everyday
    // one leads over them. A Space of that very name is still a search first.
    if let Some(at) = out.iter().position(|i| i.kind == Kind::Command) {
        let space = b.spaces.iter().any(|s| !s.private && s.name.trim().eq_ignore_ascii_case(q));
        let to = match out[at].target {
            Target::Action(a) if !space && a.everyday() < Action::EVERYDAY.len() && a.is_named(ql) => 0,
            _ if out[at].score >= WORD - 200 => 7,
            _ => at,
        };
        if to < at {
            let command = out.remove(at);
            out.insert(to, command);
        }
    }
    out.truncate(9);

    match typed {
        Some(Typed::Url(u)) => {
            // Exact already-open URLs never force a switch: open another copy stays row 0, and
            // matching open tabs appear below under "Already open" with Space context.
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
            crate::duplicate::apply_to_ranked(b, u, title, open_sub, open_new_sub, &mut out);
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
/// - Search queries default to the configured search engine first (`0`) even when tabs, kept links,
///   history, or Spaces match, so pressing Enter never unexpectedly jumps away from a web search.
/// - Strong command matches (`Kind::Command`, `score >= WORD`) stay on top so commands like
///   `"reload"`, `"settings"`, `"zoom in"`, or `"colour green"` run directly, keeping any
///   contiguous group of appearance picker rows (`look:`) together before search.
pub fn search_position(query: &str, items: &[Item]) -> usize {
    let q = query.trim();
    let Some(top) = items.first() else { return 0 };
    if top.score < WORD || top.kind != Kind::Command {
        return 0;
    }
    if q.split_whitespace().count() > 1 {
        return 1;
    }
    let look_group = items[1..]
        .iter()
        .take_while(|i| i.score >= WORD && matches!(&i.target, Target::Mod(id) if id.starts_with("look:")))
        .count();
    (1 + look_group).min(8)
}

/// Concise context label for a tab or kept link in command-bar search results:
/// Space name, optional folder name, and `Kept` / `Pinned` state when relevant.
pub fn tab_context_label(b: &Browser, t: &crate::model::Tab) -> String {
    let Some(sp) = b.space(t.space) else {
        return url::display(if t.open { &t.url } else { t.original_url() });
    };
    let mut parts: Vec<&str> = Vec::with_capacity(3);
    if !sp.name.is_empty() {
        parts.push(sp.name.as_str());
    }
    let folder = sp.folder_of(t.id);
    if let Some(f) = folder {
        parts.push(f.name.as_str());
    }
    if sp.pinned.contains(&t.id) {
        parts.push("Pinned");
    } else if !t.open || (folder.is_none() && sp.kept.contains(&t.id)) {
        parts.push("Kept");
    }
    if parts.is_empty() {
        url::display(if t.open { &t.url } else { t.original_url() })
    } else {
        parts.join(" · ")
    }
}

// ---- Suggestions & inline completion ------------------------------------------------------------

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
    let mut seen: Vec<String> = vec![query_lower.clone()];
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
    let mut insert_at = pos + 1;
    // Keep any exact matching Space immediately below the default Search row so arriving
    // suggestions never displace ↓ Enter (switch Space) or ↓ Tab (Space options).
    while items
        .get(insert_at)
        .is_some_and(|it| it.kind == Kind::Space && it.title.trim().eq_ignore_ascii_case(&query_lower))
    {
        insert_at += 1;
    }
    items.splice(insert_at..insert_at, rows);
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

/// Completes `query` from the start of a visited `http`/`https` host, ranked by how much its
/// pages are used at `now` ([`habit`]). Never completes empty input, input with whitespace, exact matches (empty suffix), or
/// matches in the middle of a host.
pub fn inline_completion(query: &str, history: &[HistoryEntry], now: u64) -> Option<Completion> {
    if query.is_empty()
        || history.is_empty()
        || query.chars().any(char::is_whitespace)
        || query.bytes().any(|b| matches!(b, b'/' | b'?' | b'#' | b':'))
    {
        return None;
    }
    let ql = query.to_lowercase();
    let mut by_host: std::collections::HashMap<String, (f64, u32, u64, bool)> = std::collections::HashMap::new();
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
        let entry = by_host.entry(host).or_insert((0.0, 0, 0, false));
        entry.0 += habit(h, now);
        entry.1 = entry.1.saturating_add(h.visits.max(1));
        entry.2 = entry.2.max(h.last);
        entry.3 |= https;
    }
    let (host, (.., https)) = by_host.into_iter().max_by(|(ha, (ua, va, la, _)), (hb, (ub, vb, lb, _))| {
        ua.total_cmp(ub).then(va.cmp(vb)).then(la.cmp(lb)).then(hb.len().cmp(&ha.len())).then(hb.cmp(ha))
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

/// Words of the titles that say nothing by themselves: "for" is no name of Check for updates.
fn is_small(word: &str) -> bool {
    matches!(word, "the" | "and" | "for" | "with" | "this" | "out" | "other")
}

/// A command matches on its title, or on a keyword that starts with the query. Scattered
/// letters across keywords ("arc" in "toggle sidebar … recent") are noise, not a match.
/// `whole_words`: of a built-in command ("Move tab to Work" too), whose title is made of ordinary words, only the first word
/// may be cut short to lead; an extension's or a mod's name is found by any start.
fn command_score_prepared(pq: &PreparedQuery, title: &str, title_lower: &str, words_lower: &str, whole_words: bool) -> Option<(i64, Vec<usize>)> {
    let ql = pq.ql.as_str();
    if pq.is_ascii && words_lower.is_ascii() && !pq.ascii_subseq_ok(words_lower.as_bytes()) {
        return None;
    }
    // A whole keyword ("settings" for Open config folder) is as strong as a title prefix.
    // The whole title typed ("history") beats a command that only lists it as a keyword.
    if ql.len() >= 3 && !(whole_words && is_small(ql)) {
        // Of several words ("new tab"), it also beats a longer title that starts with it.
        if title_lower == ql {
            return Some((if ql.contains(' ') { PREFIX } else { WORD } + 100, vec![]));
        }
        // A whole word of the title ("paper" in "Theme: Paper") beats a command that only has it
        // as a keyword.
        if title_lower.split(|c: char| !c.is_alphanumeric()).any(|w| w == ql) {
            let hits = score_prepared(pq, title, true).map(|(_, h)| h).unwrap_or_default();
            return Some((WORD + 75, hits));
        }
        if words_lower.split_whitespace().any(|w| w == ql) {
            return Some((WORD + 50, vec![]));
        }
    }
    let found = score_prepared(pq, title, true);
    // The start of a later word of a command's title ("book" of Import bookmarks) is no more a
    // name of it than the start of a keyword: both are listed, after the web search.
    let later = whole_words && !ql.contains(' ') && found.as_ref().is_some_and(|(s, _)| (WORD..PREFIX - 100).contains(s));
    if later {
        return found.map(|(s, hits)| (s - 200, hits));
    }
    found
        .filter(|(s, _)| pq.dense(*s))
        .or_else(|| score_prepared(pq, words_lower, false).filter(|(s, _)| *s >= WORD).map(|(s, _)| (s - 200, vec![])))
}

fn mod_score_prepared(pq: &PreparedQuery, title: &str, keywords: &str, whole_words: bool) -> Option<(i64, Vec<usize>)> {
    if pq.is_ascii && title.is_ascii() && keywords.is_ascii() {
        // Fast reject: check if `ascii_req` is a subsequence across `title` + `keywords` without allocating.
        let req = &pq.ascii_req;
        if !req.is_empty() {
            let mut ri = 0usize;
            let mut target = req[0];
            for &b in title.as_bytes().iter().chain(keywords.as_bytes().iter()) {
                if b.to_ascii_lowercase() == target {
                    ri += 1;
                    if ri == req.len() {
                        break;
                    }
                    target = req[ri];
                }
            }
            if ri < req.len() {
                return None;
            }
        }
    }
    let title_lower = title.to_lowercase();
    let words_lower = format!("{title_lower} {}", keywords.to_lowercase());
    command_score_prepared(pq, title, &title_lower, &words_lower, whole_words)
}

#[cfg(test)]
mod ranking_cases;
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
