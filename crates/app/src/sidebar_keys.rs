//! The keys in the sidebar (⌥⌘S, `sidebar.focus`): one row is selected, arrows move it, Return
//! opens it, K keeps or stops keeping it, L takes it off the sidebar, Escape gives the keys back.
//!
//! The selected row really has Rune's keyboard focus, so VoiceOver reads it, and `State` says which
//! one it is, so it is drawn whether or not the focus has arrived yet. Letters count only while
//! [`listening`]: nothing is open over the sidebar and nothing in it is being typed in.
//!
//! What ends it: Return on a tab, Escape or the same key again, the bar or another panel, a move to
//! another tab or Space, a click in a page, and leaving the app. Chromium also focuses a page by
//! itself, as it loads or first shows: those keys are taken back ([`page_took_keys`]), or the next
//! letter would be typed into the page.

use std::time::Duration;

use lointain_core::{Folder, FolderId, Section, Space, SpaceId, TabId, TabKind};
use lointain_engine::Command;
use rune::{El, Key, KeyEvent, Tx, col, row};

use crate::look::Look;
use crate::state::State;

/// The key list's height at the foot of the sidebar, in the Spaces footer's place.
pub const LEGEND_HEIGHT: f32 = 58.0;

/// How long after our own step a page taking the keys is Chromium's doing (a page just shown).
const GRAB_SECS: f64 = 2.0;
/// How recent a mouse press is when it is what gave a page the keys.
const CLICK_SECS: f64 = 0.5;
/// How long Return and the letters do nothing after the row the keys were on went away by itself:
/// a press already on its way was meant for that row, not for the one the keys landed on.
const STRAY_SECS: f64 = lointain_core::agent_row::ANSWER_GUARD_MS as f64 / 1000.0;

/// A row the keys can be on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Tab(TabId),
    Folder(FolderId),
    /// An answer to the question with this id on an agent's folder (`true` the first). The id is
    /// part of the row: when that question goes, so does the row, whatever is drawn in its place.
    Answer(FolderId, u64, bool),
    /// Keep (`true`) or Let go under a handed-back folder.
    Button(FolderId, bool),
    /// A task's button: Stop, Read answer, Run again, sign in or install.
    Act(FolderId, crate::agent_rows::Act),
}

/// Where the keys were, to give them back.
#[derive(Clone, Debug, PartialEq)]
enum Back {
    /// The page on screen (or the window itself, when there is none).
    Page,
    /// Something of Lointain's own, by its element key (a settings field).
    Ui(String),
}

#[derive(Clone, Debug)]
struct On {
    row: Row,
    back: Back,
    /// The sidebar was hidden and shows only for this.
    revealed: bool,
    /// The Space and tab on screen: another one means the keys went elsewhere.
    at: (SpaceId, Option<TabId>),
    /// The row's focus was asked for and has not arrived.
    asked: bool,
    /// It was asked for again once the sidebar stood still.
    asked_again: bool,
    /// When we last did something, on the app clock.
    acted: f64,
    /// When the row under the keys went away by itself and they landed on this one; none once
    /// the person has moved them.
    landed: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct SidebarKeys(Option<On>);

impl SidebarKeys {
    pub fn is_on(&self) -> bool {
        self.0.is_some()
    }

    /// The selected row, while the sidebar has the keys.
    pub fn row(&self) -> Option<Row> {
        self.0.as_ref().map(|k| k.row)
    }

    pub fn on_tab(&self, id: TabId) -> bool {
        self.row() == Some(Row::Tab(id))
    }

    pub fn on_folder(&self, id: FolderId) -> bool {
        self.row() == Some(Row::Folder(id))
    }

    pub fn on_answer(&self, id: FolderId, question: u64, first: bool) -> bool {
        self.row() == Some(Row::Answer(id, question, first))
    }

    pub fn on_button(&self, id: FolderId, first: bool) -> bool {
        self.row() == Some(Row::Button(id, first))
    }

    pub fn on_act(&self, id: FolderId, act: crate::agent_rows::Act) -> bool {
        self.row() == Some(Row::Act(id, act))
    }
}

// ---- The rows -----------------------------------------------------------------------------------

/// Every row the keys stop on, top to bottom as drawn: pinned tiles, kept links, kept folders and
/// what is open in them, regular folders, loose tabs, agents' folders. Each half of a split is a stop, and so is
/// each button under an agent's folder.
pub fn rows(s: &State) -> Vec<Row> {
    let sp = s.b.current();
    let mut out: Vec<Row> = pin_stops(sp).into_iter().map(Row::Tab).collect();
    out.extend(sp.kept.iter().copied().map(Row::Tab));
    for f in sp.folders_in(Section::Kept).chain(sp.own_folders()) {
        folder_stops(s, f, &mut out);
    }
    for (_, id) in crate::drag::rendered_tab_rows(sp) {
        match sp.split_of(id) {
            Some(x) => out.extend([Row::Tab(x.a), Row::Tab(x.b)]),
            None => out.push(Row::Tab(id)),
        }
    }
    for f in sp.agent_folders() {
        folder_stops(s, f, &mut out);
    }
    out
}

fn folder_stops(s: &State, f: &Folder, out: &mut Vec<Row>) {
    out.push(Row::Folder(f.id));
    let told = crate::agent_rows::told_under(f);
    if told
        && !handed_back(f)
        && let Some(q) = s.agent_rows.desk.on(f.id)
    {
        out.extend([Row::Answer(f.id, q.id, true), Row::Answer(f.id, q.id, false)]);
    }
    out.extend(crate::agent_rows::actions(s, f).into_iter().map(|a| Row::Act(f.id, a)));
    if told && handed_back(f) {
        out.extend([Row::Button(f.id, true), Row::Button(f.id, false)]);
    }
    if f.open {
        out.extend(f.tabs.iter().copied().map(Row::Tab));
    }
}

/// An agent's run over `f` is done, and its row has Keep and Let go: not a task from the bar.
fn handed_back(f: &Folder) -> bool {
    f.task.is_none() && f.owner.as_ref().is_some_and(|o| o.done)
}

/// The tabs drawn in the pins' grid: a pinned tab's split partner shares its tile.
fn pin_stops(sp: &Space) -> Vec<TabId> {
    let mut out: Vec<TabId> = Vec::with_capacity(sp.pinned.len());
    for &id in &sp.pinned {
        let tile = sp.split_of(id).map_or(vec![id], |x| vec![x.a, x.b]);
        out.extend(tile.into_iter().filter(|t| !out.contains(t)).collect::<Vec<_>>());
    }
    out
}

/// The key of the element that draws `row`.
fn element_key(s: &State, row: Row) -> String {
    let sp = s.b.current();
    match row {
        Row::Folder(f) => format!("folder-{}", f.0),
        Row::Answer(f, _, first) => format!("folder-{}-{}", if first { "yes" } else { "no" }, f.0),
        Row::Button(f, first) => format!("folder-{}-{}", if first { "keep" } else { "let-go" }, f.0),
        Row::Act(f, act) => format!("folder-act-{}-{}", act.name(), f.0),
        Row::Tab(t) if pin_stops(sp).contains(&t) => format!("pin-{}", t.0),
        Row::Tab(t) => format!("tab-{}", t.0),
    }
}

/// The row an element key draws: a row itself, never a button inside one.
fn row_of(s: &State, key: &str) -> Option<Row> {
    let of = |prefix: &str| Some(FolderId(key.strip_prefix(prefix)?.parse().ok()?));
    let answer = |prefix: &str, first: bool| of(prefix).and_then(|f| Some(Row::Answer(f, s.agent_rows.desk.on(f)?.id, first)));
    let button = answer("folder-yes-", true)
        .or_else(|| answer("folder-no-", false))
        .or_else(|| Some(Row::Button(of("folder-keep-")?, true)))
        .or_else(|| Some(Row::Button(of("folder-let-go-")?, false)));
    let act = || crate::agent_rows::Act::ALL.into_iter().find_map(|a| Some(Row::Act(of(&format!("folder-act-{}-", a.name()))?, a)));
    if let Some(r) = button.or_else(act) {
        return rows(s).contains(&r).then_some(r);
    }
    let (kind, n) = key.split_once('-')?;
    let n: u64 = n.parse().ok()?;
    let r = match kind {
        "tab" | "pin" => Row::Tab(TabId(n)),
        "folder" => Row::Folder(FolderId(n)),
        _ => return None,
    };
    rows(s).contains(&r).then_some(r)
}

/// Where the keys start: the tab on screen, the header of the closed folder holding it, or the
/// first row.
fn start_row(s: &State) -> Option<Row> {
    let sp = s.b.current();
    let all = rows(s);
    // An agent waiting for an answer comes before the tab on screen. The keys land on its
    // folder, just above the answers: never on one, so no press meant for something else sends it.
    let asking = all.iter().find(|r| match r {
        Row::Folder(f) => !crate::agent_rows::is_task(s, *f) && s.agent_rows.desk.on(*f).is_some(),
        _ => false,
    });
    if let Some(r) = asking {
        return Some(*r);
    }
    let here = sp.active.and_then(|a| {
        let folder = sp.folder_of(a).map(|f| Row::Folder(f.id));
        [Some(Row::Tab(a)), folder].into_iter().flatten().find(|r| all.contains(r))
    });
    here.or(all.first().copied())
}

// ---- Taking the keys and giving them back -------------------------------------------------------

/// Puts the keys in the sidebar, on the tab on screen's row, showing a hidden sidebar for it.
/// Pressed again, gives them back.
pub fn toggle(s: &mut State, tx: &mut Tx) {
    if s.sidebar_keys.is_on() {
        leave(s, tx);
        return;
    }
    if s.welcome.open || s.confirm.is_some() {
        return;
    }
    let Some(row) = start_row(s) else {
        s.notify("No tabs in the sidebar yet");
        return;
    };
    let page_has_keys = s.b.current().active.is_some_and(|t| s.engine.page_is_key(t.0));
    let back = match tx.focused() {
        Some(k) if !page_has_keys && !tx.focus_within("sidebar") && !tx.focus_within("sidebar-peek") && !tx.focus_within("bar-root") => Back::Ui(k.to_string()),
        _ => Back::Page,
    };
    s.close_link_preview_quiet();
    s.hover_preview.dismiss_hard();
    s.dismiss_tab_menu_quiet();
    s.dismiss_page_menu_quiet();
    crate::switcher::dismiss_quiet(s);
    s.close_appearance();
    s.close_site_info();
    s.close_zoom_popover();
    s.close_nav_history();
    s.copy_hint.dismiss();
    s.clear_tab_selection();
    s.downloads_drawer.open = false;
    s.peek.hide_now();
    let revealed = !s.sidebar;
    if revealed {
        s.landed = None;
        s.sidebar = true;
        s.sidebar_anim = None;
    }
    s.sidebar_keys.0 = Some(On { row, back, revealed, at: (s.b.active_space, s.b.current().active), asked: true, asked_again: false, acted: tx.clock(), landed: None });
    tx.announce("Sidebar. Arrows move, Return opens, K keeps, L lets go, Escape goes back.", rune::LiveRegion::Polite);
    s.engine.send(Command::FocusUi);
    focus_row(s, tx);
    tx.animated();
}

/// The keys on `row` at once, for the headless scenes.
pub(crate) fn show_on(s: &mut State, row: Row) {
    let at = (s.b.active_space, s.b.current().active);
    s.sidebar_keys.0 = Some(On { row, back: Back::Page, revealed: false, at, asked: true, asked_again: true, acted: 0.0, landed: None });
}

/// Ends it and gives the keys back to where they were.
pub fn leave(s: &mut State, tx: &mut Tx) {
    let Some(on) = s.sidebar_keys.0.clone() else { return };
    end(s);
    tx.blur();
    match (on.back, s.b.current().active) {
        (Back::Ui(key), _) => tx.focus(key, true),
        (Back::Page, Some(t)) if !s.is_native_tab(t) => s.engine.send(Command::FocusPage(t.0)),
        _ => s.engine.send(Command::FocusUi),
    }
    tx.animated();
}

/// Ends it, the keys being somewhere else already. The sidebar hides again if it only showed for
/// this, unless what ended it is something in the sidebar.
pub fn end(s: &mut State) {
    let Some(on) = s.sidebar_keys.0.take() else { return };
    s.focused_tab = None;
    s.focused_folder = None;
    if !on.revealed || !s.sidebar || editing(s) || s.downloads_drawer.open {
        return;
    }
    if s.appearance_open {
        // The panel hides it when it closes.
        s.appearance_revealed_sidebar = true;
        return;
    }
    s.landed = None;
    s.sidebar = false;
    s.sidebar_anim = None;
}

/// A name in the sidebar is being typed.
fn editing(s: &State) -> bool {
    s.renaming.is_some() || s.creating_space.is_some() || s.folder_editor.is_some()
}

/// Something of the sidebar's own is open over it: the keys are its until it closes.
fn paused(s: &State) -> bool {
    s.tab_menu.is_some() || s.page_menu.is_some() || s.switcher.is_active() || s.site_info.is_some() || s.zoom_popover.is_some() || s.nav_history.is_open() || s.drag.is_some()
}

/// Something that takes the keys for itself is open.
fn overtaken(s: &State) -> bool {
    s.bar.open || s.confirm.is_some() || s.welcome.open || s.link_preview.is_some() || s.popover.is_some() || s.appearance_open || s.downloads_drawer.open || editing(s)
}

/// Whether a letter means something to the sidebar now.
pub fn listening(s: &State) -> bool {
    s.sidebar_keys.is_on() && !paused(s) && !overtaken(s)
}

fn focus_row(s: &mut State, tx: &mut Tx) {
    let Some(on) = s.sidebar_keys.0.as_mut() else { return };
    on.asked = true;
    on.asked_again = false;
    let row = on.row;
    let key = element_key(s, row);
    // An answer counts once both can be seen: the whole question comes into view with either.
    let whole = match row {
        Row::Answer(f, ..) => Some(f),
        Row::Folder(f) if s.agent_rows.desk.on(f).is_some() && !crate::agent_rows::is_task(s, f) => Some(f),
        _ => None,
    };
    tx.scroll_into_view(whole.map_or_else(|| key.clone(), |f| format!("folder-run-{}", f.0)));
    // No ring of Rune's: the row draws its own from the state (`lointain_ui::sidebar::keys_on`).
    tx.focus_when_shown(key, false);
}

/// Every frame (nothing to do while off): ends it when the keys went elsewhere, and follows the
/// focus and the list when either changed under it.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Some(on) = &s.sidebar_keys.0 else { return false };
    if overtaken(s) || on.at != (s.b.active_space, s.b.current().active) {
        end(s);
        return true;
    }
    // Another app has the keys, or ⌘S hid the sidebar.
    if !s.sidebar || (!s.engine.app_active() && !lointain_engine::is_background()) {
        leave(s, tx);
        return true;
    }
    if paused(s) {
        // It gives the row its focus back as it closes, or we do.
        if let Some(on) = s.sidebar_keys.0.as_mut() {
            (on.asked, on.asked_again) = (true, false);
        }
        return false;
    }
    if follow_a_lost_row(s, tx) {
        return true;
    }
    let focused = tx.focused().map(str::to_string);
    let elsewhere = focused.is_some() && !tx.focus_within("sidebar");
    let at = focused.as_deref().and_then(|k| row_of(s, k));
    let Some(on) = s.sidebar_keys.0.as_mut() else { return false };
    if at == Some(on.row) {
        on.asked = false;
    } else if on.asked && !on.asked_again && s.sidebar_shown > 0.999 {
        // A row still sliding in, or under a menu, could not take it.
        focus_row(s, tx);
        if let Some(on) = s.sidebar_keys.0.as_mut() {
            on.asked_again = true;
        }
    } else if !on.asked && focused.is_none() {
        // Dropped: a click on the empty sidebar, or the window laid out anew as the sidebar settled.
        focus_row(s, tx);
    } else if !on.asked {
        // VoiceOver or a click moved the focus: the selection goes with it.
        if let Some(r) = at {
            on.row = r;
            return true;
        }
        if elsewhere {
            end(s);
            return true;
        }
    }
    false
}

/// The row under the keys left the list by itself (an agent closed it): they go to the tab on
/// screen. An answer or a button that went (its question over, its run handed back) leaves them on
/// its folder.
fn follow_a_lost_row(s: &mut State, tx: &mut Tx) -> bool {
    let Some(row) = s.sidebar_keys.row() else { return false };
    let all = rows(s);
    if all.contains(&row) {
        return false;
    }
    let next = match row {
        Row::Answer(f, ..) | Row::Button(f, _) if all.contains(&Row::Folder(f)) => Some(Row::Folder(f)),
        _ => start_row(s),
    };
    match next {
        Some(r) => {
            select(s, r, tx);
            if let Some(on) = s.sidebar_keys.0.as_mut() {
                on.landed = Some(tx.clock());
            }
        }
        None => leave(s, tx),
    }
    true
}

/// A page has just taken the keys. True when they were taken back: Chromium focused it by itself
/// (it was loading, or we had just shown it). A click, or anything we cannot explain, keeps them.
pub fn page_took_keys(s: &mut State, tx: &mut Tx) -> bool {
    let Some(on) = &s.sidebar_keys.0 else { return false };
    let clicked = s.engine.pressed_ago().is_some_and(|ago| ago < CLICK_SECS);
    let loading = s.b.active_tab().is_some_and(|t| t.loading);
    if clicked || overtaken(s) || !(loading || tx.clock() - on.acted < GRAB_SECS) {
        end(s);
        tx.blur();
        return false;
    }
    s.engine.send(Command::FocusUi);
    focus_row(s, tx);
    true
}

/// The browser window lost the keys: the next frame sees whether the app did too.
pub fn on_window_blur(s: &State, tx: &mut Tx) {
    if s.sidebar_keys.is_on() {
        tx.wake_after(Duration::from_millis(80));
    }
}

// ---- Keys ---------------------------------------------------------------------------------------

/// A key pressed while the sidebar has the keys, before Rune's own use of it.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !listening(s) || ev.mods.cmd || ev.mods.ctrl || ev.mods.alt {
        return false;
    }
    // The list may have changed since the last frame: the key was meant for what was drawn then.
    if follow_a_lost_row(s, tx) && !s.sidebar_keys.is_on() {
        return true;
    }
    // The focus is the truth once it has arrived: on another row that one is selected, on a button
    // of a row (VoiceOver put it there) the key is the button's.
    if let Some(on) = s.sidebar_keys.0.as_ref().filter(|on| !on.asked)
        && let Some(k) = tx.focused()
    {
        match row_of(s, k) {
            Some(r) if r != on.row => {
                if let Some(on) = s.sidebar_keys.0.as_mut() {
                    on.row = r;
                }
            }
            Some(_) => {}
            None if matches!(ev.key, Key::Enter | Key::Text(_)) => return false,
            None => {}
        }
    }
    let Some(row) = s.sidebar_keys.row() else { return false };
    let all = rows(s);
    let i = all.iter().position(|r| *r == row).unwrap_or(0);
    let last = all.len().saturating_sub(1);
    let go = match &ev.key {
        Key::Down => (i + 1).min(last),
        Key::Up => i.saturating_sub(1),
        // As in the command bar, Tab moves like the arrows.
        Key::Tab if ev.mods.shift => i.saturating_sub(1),
        Key::Tab => (i + 1).min(last),
        Key::Home => 0,
        Key::End => last,
        Key::Left | Key::Right => {
            sideways(s, row, ev.key == Key::Right, tx);
            return true;
        }
        Key::Escape => {
            leave(s, tx);
            return true;
        }
        // Held down, none of these runs twice: the next row is another tab.
        _ if tx.key_repeat() => return true,
        // Nor does one meant for a row that has just gone.
        Key::Enter | Key::Text(_) if s.sidebar_keys.0.as_ref().and_then(|on| on.landed).is_some_and(|at| tx.clock() - at < STRAY_SECS) => return true,
        Key::Enter => {
            open(s, row, tx);
            return true;
        }
        Key::Text(t) if t == " " => {
            open(s, row, tx);
            return true;
        }
        Key::Text(t) => {
            match letter(t, tx) {
                Some(c @ ('k' | 'l')) => {
                    // On a handed-back folder's buttons the letters are the folder's; on an
                    // answer they are nothing: keeping would end the run unanswered.
                    let row = match row {
                        Row::Answer(..) => None,
                        Row::Button(f, _) | Row::Act(f, _) => Some(Row::Folder(f)),
                        other => Some(other),
                    };
                    match row {
                        Some(r) if c == 'k' => keep(s, r, tx),
                        Some(r) => let_go(s, r, tx),
                        None => {}
                    }
                }
                // Any other letter does nothing, here or anywhere else.
                _ => {}
            }
            return true;
        }
        _ => return false,
    };
    if let Some(&r) = all.get(go) {
        select(s, r, tx);
    }
    true
}

/// The letter typed, or the one its key has on a Latin keyboard when the layout has none.
fn letter(t: &str, tx: &Tx) -> Option<char> {
    let c = t.chars().next()?.to_ascii_lowercase();
    if c.is_ascii() {
        return Some(c);
    }
    match tx.physical_key()? {
        rune::PhysicalKeyCode::KeyK => Some('k'),
        rune::PhysicalKeyCode::KeyL => Some('l'),
        _ => None,
    }
}

fn select(s: &mut State, r: Row, tx: &mut Tx) {
    if let Some(on) = s.sidebar_keys.0.as_mut() {
        on.row = r;
        on.landed = None;
    }
    focus_row(s, tx);
    tx.instant();
}

/// ← and →: on a folder they close and open it, then step out to its header or in to its first
/// tab, as in any Mac outline; in the pins' grid and in a split they go to the tile beside.
fn sideways(s: &mut State, row: Row, right: bool, tx: &mut Tx) {
    let sp = s.b.current();
    match row {
        Row::Answer(f, q, first) => {
            if right && first {
                select(s, Row::Answer(f, q, false), tx);
            } else if !right {
                select(s, if first { Row::Folder(f) } else { Row::Answer(f, q, true) }, tx);
            }
        }
        Row::Button(f, first) => {
            if right && first {
                select(s, Row::Button(f, false), tx);
            } else if !right {
                select(s, if first { Row::Folder(f) } else { Row::Button(f, true) }, tx);
            }
        }
        Row::Act(f, _) => {
            if !right {
                select(s, Row::Folder(f), tx);
            }
        }
        Row::Folder(f) => {
            let Some(folder) = sp.folder(f) else { return };
            if folder.open != right {
                s.toggle_folder(f);
                acted(s, tx);
                tx.animated();
            } else if right && let Some(&t) = folder.tabs.first() {
                select(s, Row::Tab(t), tx);
            }
        }
        Row::Tab(t) => {
            let beside = |line: &[TabId]| {
                let i = line.iter().position(|x| *x == t)?;
                line.get(if right { i + 1 } else { i.checked_sub(1)? }).copied()
            };
            let pins = pin_stops(sp);
            let to = if pins.contains(&t) {
                beside(&pins).map(Row::Tab)
            } else if let Some(x) = sp.split_of(t).filter(|_| sp.tabs.contains(&t)) {
                beside(&[x.a, x.b]).map(Row::Tab)
            } else if right {
                None
            } else {
                sp.folder_of(t).map(|f| Row::Folder(f.id))
            };
            if let Some(r) = to {
                select(s, r, tx);
            }
        }
    }
}

/// Return on Keep or Let go: the same as a click on it.
fn press(s: &mut State, f: FolderId, first: bool, tx: &mut Tx) {
    if !crate::agent_rows::buttons_ready(s, f, tx.clock()) {
        return;
    }
    if first {
        s.convert_folder(f, Section::Kept);
        if let Some(on) = s.sidebar_keys.0.as_mut() {
            on.row = Row::Folder(f);
        }
        acted(s, tx);
    } else {
        let_go(s, Row::Folder(f), tx);
    }
}

fn open(s: &mut State, row: Row, tx: &mut Tx) {
    match row {
        Row::Answer(f, id, first) => {
            let clock = tx.clock();
            if crate::agent_rows::answer(s, f, id, first, clock) {
                select(s, Row::Folder(f), tx);
            }
        }
        Row::Button(f, first) => press(s, f, first, tx),
        Row::Act(f, act) => {
            crate::agent_rows::press(s, f, act, tx);
            // Reading leaves the sidebar: the panel has the keys.
            if act != crate::agent_rows::Act::Read {
                acted(s, tx);
            }
        }
        Row::Folder(f) => {
            s.toggle_folder(f);
            acted(s, tx);
        }
        Row::Tab(t) => {
            end(s);
            tx.blur();
            s.select(t);
        }
    }
    tx.animated();
}

fn keep(s: &mut State, row: Row, tx: &mut Tx) {
    match row {
        Row::Answer(..) | Row::Button(..) | Row::Act(..) => return,
        Row::Folder(f) => s.toggle_keep_folder(f),
        Row::Tab(t) => s.toggle_keep(t),
    }
    acted(s, tx);
    tx.animated();
}

/// L takes the row off the sidebar, with Undo. A folder and a kept link are let go; a regular tab
/// simply closes. The keys go to the row that takes its place.
fn let_go(s: &mut State, row: Row, tx: &mut Tx) {
    let i = rows(s).iter().position(|r| *r == row).unwrap_or(0);
    match row {
        Row::Answer(..) | Row::Button(..) | Row::Act(..) => return,
        Row::Folder(f) => s.let_go_folder(f),
        Row::Tab(t) if s.b.current().tab_kind(t) == Some(TabKind::Regular) => s.close(t),
        Row::Tab(t) => s.let_go_tab(t),
    }
    // The last private tab ends the session: the keys are the other Space's now.
    if s.sidebar_keys.0.as_ref().is_some_and(|on| on.at.0 != s.b.active_space) {
        end(s);
        tx.animated();
        return;
    }
    let all = rows(s);
    match all.get(i.min(all.len().saturating_sub(1))) {
        Some(&r) => {
            if let Some(on) = s.sidebar_keys.0.as_mut() {
                on.row = r;
            }
            acted(s, tx);
        }
        None => leave(s, tx),
    }
    tx.animated();
}

/// After a step of ours: what is on screen now is where we are, and the keys stay in the sidebar
/// whatever the step did with them (closing a page can hand them to the next one).
fn acted(s: &mut State, tx: &mut Tx) {
    let at = (s.b.active_space, s.b.current().active);
    let Some(on) = s.sidebar_keys.0.as_mut() else { return };
    on.at = at;
    on.acted = tx.clock();
    // The list stays at the selected row, not at the tab on screen (`lib.rs` reveals a new one).
    s.revealed = at.1;
    s.engine.send(Command::FocusUi);
    focus_row(s, tx);
}

// ---- The key list -------------------------------------------------------------------------------

/// What K and L do to `row`, in the words the menus use.
fn words(s: &State, row: Row) -> (&'static str, &'static str) {
    let sp = s.b.current();
    let kept = match row {
        Row::Folder(f) | Row::Answer(f, ..) | Row::Button(f, _) | Row::Act(f, _) => sp.folder(f).is_some_and(|f| f.section == Section::Kept),
        Row::Tab(t) => sp.tab_kind(t) == Some(TabKind::Kept),
    };
    let closes = sp.private || matches!(row, Row::Tab(t) if sp.tab_kind(t) == Some(TabKind::Regular));
    (if kept { "Stop keeping" } else { "Keep" }, if closes { "Close" } else { "Let go" })
}

/// The keys, at the foot of the sidebar while it has them.
pub fn legend(s: &State, l: &Look) -> El {
    let Some(on) = &s.sidebar_keys.0 else { return rune::el() };
    let (keep, let_go) = words(s, on.row);
    let open = match on.row {
        Row::Folder(f) if s.b.current().folder(f).is_some_and(|f| f.open) => "Collapse",
        Row::Folder(_) => "Expand",
        Row::Answer(..) | Row::Button(..) | Row::Act(..) => "Press",
        Row::Tab(_) => "Open",
    };
    let back = if on.back == Back::Page && s.b.current().active.is_some_and(|t| !s.is_native_tab(t)) { "Page" } else { "Back" };
    let hint = |k: &str, w: &str| lointain_ui::sidebar::key_hint(l, k, w);
    let line = || row().w_full().gap(10.0).center_y();
    col()
        .key("sidebar-keys")
        .role("group")
        .label("Sidebar keys")
        .w_full()
        .h(LEGEND_HEIGHT)
        .pt(7.0)
        .gap(6.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], l.line)
        .child(line().child(hint("↑↓", "Move")).child(hint("↵", open)).child(hint("esc", back)))
        .child(match on.row {
            Row::Answer(..) => line(),
            _ => line().child(hint("K", keep)).child(hint("L", let_go)),
        })
}
