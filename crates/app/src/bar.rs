//! The command bar (Cmd+T, Cmd+L): its own transparent window over the page, so the panel's
//! system material blurs the live page behind it.

use std::borrow::Cow;
use std::hash::{Hash, Hasher};

use lointain_core::commands::{Action, Item, Kind, Target};
use lointain_core::TabId;
use lointain_core::shelf::ShelfId;
use lointain_core::scope::{self, BarScope, CommandScope, FollowupItem, FollowupTarget, SearchTarget, VisualMode};
use rune::{Color, Cursor, Cx, El, Key, KeyEvent, Shadow, Span, Spring, Transition, Tx, col, el, icon, memo, rich, row, text, text_input};

use crate::bar_modifiers::{self as modifiers, Held};
use crate::icons;
use crate::look::{Edges, Look, ModeTone};
use crate::state::{BarMode, State};
use crate::view::look;

// ---- Sizes & palette helpers --------------------------------------------------------------------

/// Air Refined frosted alabaster glass tint (`rgba(252, 253, 255, 0.86)`).
const AIR_GLASS: Color = Color { r: 252.0 / 255.0, g: 253.0 / 255.0, b: 1.0, a: 0.86 };
/// Air Refined subtle contact shadow under the panel (`#1421350C`).
const AIR_CONTACT_SHADOW: Color = Color { r: 20.0 / 255.0, g: 33.0 / 255.0, b: 53.0 / 255.0, a: 12.0 / 255.0 };

pub const INPUT: &str = "bar-input";
/// A follow-up row (title above its subtitle).
const ROW: f32 = 46.0;
/// A section heading above a kind's rows ("TABS", "COMMANDS").
const SECTION: f32 = 24.0;
/// Footer bar height at the bottom of the panel.
const FOOTER_H: f32 = 36.0;

// The bar's tokens, key caps and result row are shared with the site (`lointain_ui::bar`).
use lointain_ui::button::{Button, IconButton};
use lointain_ui::bar::{self as ui_bar, RESULT_ROW, icon_ink as bar_icon_color, line as bar_line, marker, meta as bar_meta_color, selected_wash};
pub use lointain_ui::bar::{hint, key_cap, return_cap};

fn upper_first(s: &str) -> Cow<'static, str> {
    match s {
        "search" => Cow::Borrowed("Search"),
        "options" => Cow::Borrowed("Options"),
        "complete" => Cow::Borrowed("Complete"),
        _ => {
            let mut c = s.chars();
            Cow::Owned(c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default())
        }
    }
}

fn section_upper(label: &str) -> Cow<'static, str> {
    match label {
        "Already open" => Cow::Borrowed("ALREADY OPEN"),
        "Tabs" => Cow::Borrowed("TABS"),
        "Tabs and kept links" => Cow::Borrowed("TABS AND KEPT LINKS"),
        "Go to" => Cow::Borrowed("GO TO"),
        "Search" => Cow::Borrowed("SEARCH"),
        "History" => Cow::Borrowed("HISTORY"),
        "Commands" => Cow::Borrowed("COMMANDS"),
        "Spaces" => Cow::Borrowed("SPACES"),
        _ => Cow::Owned(label.to_uppercase()),
    }
}

// ---- Memo keys & look hashing -------------------------------------------------------------------

#[derive(Clone, Copy, Hash)]
struct ColorKey([u32; 4]);

fn color_key(c: Color) -> ColorKey {
    ColorKey([c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits()])
}

#[derive(Clone, Copy, Hash)]
struct ToneKey {
    ink: ColorKey,
    fill: ColorKey,
    border: ColorKey,
    row_fill: ColorKey,
}

fn tone_key(t: ModeTone) -> ToneKey {
    ToneKey { ink: color_key(t.ink), fill: color_key(t.fill), border: color_key(t.border), row_fill: color_key(t.row_fill) }
}

fn result_key(i: usize) -> Cow<'static, str> {
    const KEYS: [&str; 12] = [
        "result-0", "result-1", "result-2", "result-3", "result-4", "result-5",
        "result-6", "result-7", "result-8", "result-9", "result-10", "result-11",
    ];
    KEYS.get(i).copied().map(Cow::Borrowed).unwrap_or_else(|| Cow::Owned(format!("result-{i}")))
}

fn followup_key(i: usize) -> Cow<'static, str> {
    const KEYS: [&str; 16] = [
        "followup-0", "followup-1", "followup-2", "followup-3", "followup-4", "followup-5", "followup-6", "followup-7",
        "followup-8", "followup-9", "followup-10", "followup-11", "followup-12", "followup-13", "followup-14", "followup-15",
    ];
    KEYS.get(i).copied().map(Cow::Borrowed).unwrap_or_else(|| Cow::Owned(format!("followup-{i}")))
}

fn result_keys_key(i: usize) -> Cow<'static, str> {
    const KEYS: [&str; 12] = [
        "result-keys-0", "result-keys-1", "result-keys-2", "result-keys-3", "result-keys-4", "result-keys-5",
        "result-keys-6", "result-keys-7", "result-keys-8", "result-keys-9", "result-keys-10", "result-keys-11",
    ];
    KEYS.get(i).copied().map(Cow::Borrowed).unwrap_or_else(|| Cow::Owned(format!("result-keys-{i}")))
}

fn section_key(label: &str) -> Cow<'static, str> {
    match label {
        "Already open" => Cow::Borrowed("section-Already open"),
        "Tabs" => Cow::Borrowed("section-Tabs"),
        "Tabs and kept links" => Cow::Borrowed("section-Tabs and kept links"),
        "Go to" => Cow::Borrowed("section-Go to"),
        "Search" => Cow::Borrowed("section-Search"),
        "History" => Cow::Borrowed("section-History"),
        "Commands" => Cow::Borrowed("section-Commands"),
        "Spaces" => Cow::Borrowed("section-Spaces"),
        _ => Cow::Owned(format!("section-{label}")),
    }
}

fn section_div_key(label: &str) -> Cow<'static, str> {
    match label {
        "Already open" => Cow::Borrowed("section-div-Already open"),
        "Tabs" => Cow::Borrowed("section-div-Tabs"),
        "Tabs and kept links" => Cow::Borrowed("section-div-Tabs and kept links"),
        "Go to" => Cow::Borrowed("section-div-Go to"),
        "Search" => Cow::Borrowed("section-div-Search"),
        "History" => Cow::Borrowed("section-div-History"),
        "Commands" => Cow::Borrowed("section-div-Commands"),
        "Spaces" => Cow::Borrowed("section-div-Spaces"),
        _ => Cow::Owned(format!("section-div-{label}")),
    }
}

/// Complete hash digest of every theme/look token read by memoized command-bar subtrees, computed
/// once per `bar::view` pass so each memo site hashes a single `u64`.
fn bar_look_hash(s: &State, l: &Look) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // The look's own hash, worked out when the look was built, covers its colours, the bar's
    // tones (the danger rose among them), the font family and the text size.
    l.fingerprint().hash(&mut h);
    s.theme.radius.bar.to_bits().hash(&mut h);
    h.finish()
}

struct TargetHash<'a>(&'a Target);

impl Hash for TargetHash<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self.0).hash(state);
        match self.0 {
            Target::Tab(id) => id.0.hash(state),
            Target::Open(u) | Target::Search(u) | Target::Mod(u) => u.hash(state),
            Target::Action(a) => a.hash(state),
            Target::Space(id) => id.0.hash(state),
        }
    }
}

struct FollowupTargetHash<'a>(&'a FollowupTarget);

impl Hash for FollowupTargetHash<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self.0).hash(state);
        match self.0 {
            FollowupTarget::PickSearch(t) => search_target_hash(*t, state),
            FollowupTarget::Search(u) | FollowupTarget::SearchSplit(u) | FollowupTarget::SearchPrivate(u) | FollowupTarget::CreateSpace(u) | FollowupTarget::Mod(u) => u.hash(state),
            FollowupTarget::RenameSpace { space, name } => {
                space.0.hash(state);
                name.hash(state);
            }
            FollowupTarget::CreateFolder { name, kept } => {
                name.hash(state);
                kept.hash(state);
            }
            FollowupTarget::SplitWithTab(id) => id.0.hash(state),
            FollowupTarget::Action(a) => a.hash(state),
            FollowupTarget::FolderAction { folder, action } => {
                folder.0.hash(state);
                action.hash(state);
            }
            FollowupTarget::Space(id) | FollowupTarget::KeepCurrentInSpace(id) | FollowupTarget::MoveActiveTabToSpace(id) | FollowupTarget::ArchiveSpace(id) => id.0.hash(state),
            FollowupTarget::Restore(id) => id.hash(state),
            FollowupTarget::SetFolderColour { folder, color } => {
                folder.0.hash(state);
                format!("{color:?}").hash(state);
            }
            FollowupTarget::SelectTab(id) => id.0.hash(state),
            FollowupTarget::EnterScope(cs) => command_scope_hash(*cs, state),
            FollowupTarget::SetConfig { key, raw } => {
                key.hash(state);
                raw.hash(state);
            }
            FollowupTarget::SetSearchPreset { name, url } => {
                name.hash(state);
                url.hash(state);
            }
            FollowupTarget::SetShortcut { id, chords, replace } => {
                id.hash(state);
                chords.hash(state);
                replace.hash(state);
            }
            FollowupTarget::ConfirmEndPrivate | FollowupTarget::ConfirmResetSettings | FollowupTarget::ResetAllShortcuts | FollowupTarget::Cancel | FollowupTarget::Prompt => {}
        }
    }
}

fn search_target_hash<H: Hasher>(t: SearchTarget, state: &mut H) {
    std::mem::discriminant(&t).hash(state);
    if let SearchTarget::Site(name) = t {
        name.hash(state);
    }
}

fn command_scope_hash<H: Hasher>(cs: CommandScope, state: &mut H) {
    std::mem::discriminant(&cs).hash(state);
    match cs {
        CommandScope::SettingEdit(k) | CommandScope::ShortcutEdit(k) => k.hash(state),
        CommandScope::RenameSpace { space, from_space_scope } => {
            space.map(|s| s.0).hash(state);
            from_space_scope.hash(state);
        }
        _ => {}
    }
}

fn scope_hash<H: Hasher>(sc: &BarScope, state: &mut H) {
    std::mem::discriminant(sc).hash(state);
    match sc {
        BarScope::SearchPicker => {}
        BarScope::SearchQuery { target } => search_target_hash(*target, state),
        BarScope::Command(cs) => command_scope_hash(*cs, state),
        BarScope::Space(id) => id.0.hash(state),
        BarScope::Folder(id) => id.0.hash(state),
    }
}

struct ScopeHash<'a>(&'a BarScope);

impl Hash for ScopeHash<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        scope_hash(self.0, state);
    }
}

// ---- Row favicons & group headings --------------------------------------------------------------

/// Resolved icon for a result or follow-up row, computed once so the memo key and builder agree.
enum RowFav<'a> {
    Pixels(&'a rune::Pixels, f32),
    Brand(&'static rune::Pixels, f32),
    Swatch(Color, f32),
    Icon(&'static rune::Icon, f32, Color),
}

#[derive(Clone, Copy, Hash)]
enum FavKey {
    Pixels(u64, u64, u32),
    Brand(u64, u64, u32),
    Swatch(ColorKey, u32),
    Icon(&'static str, u32, ColorKey),
}

impl RowFav<'_> {
    fn key(&self) -> FavKey {
        match *self {
            RowFav::Pixels(px, sz) => {
                let (id, generation) = px.signature();
                FavKey::Pixels(id, generation, sz.to_bits())
            }
            RowFav::Brand(px, sz) => {
                let (id, generation) = px.signature();
                FavKey::Brand(id, generation, sz.to_bits())
            }
            RowFav::Swatch(c, sz) => FavKey::Swatch(color_key(c), sz.to_bits()),
            RowFav::Icon(ic, sz, c) => FavKey::Icon(ic.name, sz.to_bits(), color_key(c)),
        }
    }

    fn build(&self, l: &Look) -> El {
        match *self {
            RowFav::Pixels(px, sz) => el().size(sz, sz).radius(4.0).pixels(px),
            RowFav::Brand(px, sz) => icons::brand_el(px, sz, 4.0),
            RowFav::Swatch(c, sz) => el().size(sz, sz).radius(sz * 0.5).fill(c).border(1.0, l.line),
            RowFav::Icon(ic, sz, c) => icon(ic, sz).color(c),
        }
    }
}

/// Builds unique sibling keys `(divider_key, heading_key)` for the `occ`-th occurrence of a
/// section heading in a scoped command bar list so repeated labels never collide in Rune.
pub fn group_heading_keys(g: &str, occ: usize) -> (String, String) {
    let (div_key, head_key) = if occ == 0 {
        (format!("group-div-{g}"), format!("group-{g}"))
    } else {
        (format!("group-div-{g}-{occ}"), format!("group-{g}-{occ}"))
    };
    (div_key, head_key)
}

// ---- The bar view -------------------------------------------------------------------------------

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let l = look(s);
    cx.focus_ring(2.0, 2.0, l.accent);
    let root = col().w_full().h_full().key("bar-root");
    if !s.bar.open {
        if s.confirm.is_some() {
            return crate::confirm::view(s, cx);
        }
        if s.switcher.is_visible() {
            return crate::switcher::view(s, cx);
        }
        if s.tab_menu.is_some() {
            return crate::tab_menu::view(s, cx);
        }
        if s.page_menu.is_some() {
            return crate::page_menu::view(s, cx);
        }
        return root;
    }
    if s.bar.mode == BarMode::Find {
        if s.native_active() {
            return root;
        }
        let (win_w, win_h) = cx.window_size();
        return root.child(crate::find::view(s, &l, win_w, win_h, cx.system_reduced_transparency(), cx.system_reduced_motion()));
    }
    if s.bar.mode == BarMode::Agent {
        return root.child(crate::agent_pill::card(s, &l, cx.window_size(), cx.system_reduced_motion()));
    }
    let scoped = s.bar.scope.as_ref();
    // The results and the inline completion come from one pass (`results` works the completion
    // out anyway).
    let (items, followups, raw_comp) = if scoped.is_some() {
        (vec![], s.scope_items(), None)
    } else {
        let (items, comp) = s.results_with_completion();
        (items, vec![], comp)
    };
    let count = if scoped.is_some() { followups.len() } else { items.len() };
    // With ⌥ held Return is the agent's: no row has the selection, the line under them does.
    let held = s.bar.held;
    let to_agent = modifiers::to_agent(s);
    let for_agent = to_agent || modifiers::wants_task(s);
    // `count` when nothing is selected.
    let sel = if for_agent { count } else if scoped.is_some() { s.bar.sel.min(count.saturating_sub(1)) } else { s.picked(&items).unwrap_or(count) };
    let completion = (scoped.is_none() && sel == 0).then_some(raw_comp).flatten();
    let vmode = scope::visual_mode(scoped, items.get(sel), &s.bar.query.text, sel);
    let tone = tone_for(&l, vmode);
    let input_font = if scoped.is_some() {
        l.font(17.0, 450.0).tracking(-0.15)
    } else {
        l.font(19.0, 450.0).tracking(-0.2)
    };

    let placeholder: &str = match scoped {
        Some(sc) => scope::placeholder(sc, !s.bar.saved_query.trim().is_empty()),
        None if for_agent => "Type a task for your agent",
        None => match (s.bar.mode, s.b.in_private()) {
            (BarMode::Edit, _) => "Enter an address",
            (BarMode::SplitWith, _) => "Which tab goes beside this one?",
            (BarMode::NewSplit, true) => "Open beside this tab, privately",
            (BarMode::NewSplit, false) => "Open beside this tab: search or type an address",
            (_, true) => "Search or open a page, privately",
            _ => "Search, open a tab, or run a command",
        },
    };

    let active_row_key = (sel < count).then(|| if scoped.is_some() { followup_key(sel) } else { result_key(sel) });
    let mut field = text_input(&s.bar.query, input_font.clone())
        .key(INPUT)
        .single_line()
        .label(scope::field_label(scoped, s.b.in_private()))
        .placeholder(placeholder, l.muted)
        .placeholder_font(if scoped.is_some() { l.font(15.5, 450.0) } else { input_font.clone() })
        .color(l.ink)
        .caret(tone.map_or(l.accent, |t| t.ink), tone.map_or(l.accent, |t| t.ink).alpha(0.3))
        .w_full()
        .h(58.0)
        .align_y(rune::Align::Center)
        .autofocus()
        .on_edit(|s: &mut State| &mut s.bar.query)
        .on_input_change(|s: &mut State, tx| {
            let len = s.bar.query.text.len();
            // Typing forward re-enables inline completion; deleting keeps it dismissed.
            s.bar.completion_dismissed = len < s.bar.last_len;
            s.bar.last_len = len;
            s.bar.sel = s.first_sel();
            // Typing a non-target query inside SearchPicker clears any carried query so the chip
            // and rows never disagree (while filtering target names like "goog" keeps it carried).
            if matches!(s.bar.scope, Some(BarScope::SearchPicker))
                && !s.bar.saved_query.is_empty()
                && !s.bar.query.text.trim().is_empty()
                && !s.scope_items().iter().any(|it| matches!(it.target, FollowupTarget::PickSearch(_)))
            {
                s.bar.saved_query.clear();
            }
            crate::suggest::sync(s);
            tx.instant();
        })
        .on_input_key(field_key)
        .on_physical_input(modifiers::on_input)
        .on_focus_lost(modifiers::on_focus_lost)
        .on_key_up(|s: &mut State, ev: &KeyEvent, _| {
            if ev.key == Key::Backspace {
                s.bar.pop_swallow_repeat = false;
            }
            false
        });
    if let Some(ak) = active_row_key {
        field = field.active_descendant(ak.into_owned());
    } else if to_agent {
        field = field.active_descendant("bar-ask");
    }

    let input_slot = if let Some(comp) = &completion {
        let typed = &s.bar.query.text;
        let full = format!("{typed}{}", comp.suffix);
        let ghost = rich(
            full,
            vec![
                Span::new(0, typed.len()).color(Color::TRANSPARENT),
                Span::new(typed.len(), typed.len() + comp.suffix.len()).color(l.muted),
            ],
        )
        .key("bar-completion")
        .font(input_font)
        .w_full()
        .h(58.0)
        .align_y(rune::Align::Center);
        el().key("input-slot").grow(1.0).shrink().h(58.0).child(ghost.absolute(0.0, 0.0)).child(field)
    } else {
        // Wrap in a flex-shrinking slot (min-width: 0) so long text scrolls horizontally inside the
        // remaining space instead of pushing the Back button or the result count off the right edge.
        el().key("input-slot").grow(1.0).shrink().h(58.0).child(field)
    };

    let look_key = bar_look_hash(s, &l);

    let mut head = row().w_full().px(19.0).gap(13.0).center_y();
    if let Some(sc) = scoped {
        head = head.child(scope_chip(s, &l, look_key, sc, tone.unwrap_or_else(|| l.quiet_tone()))).child(input_slot);
    } else {
        let glyph = if for_agent { icons::agent_el(&l, lointain_core::claude_code::NAME, 20.0) } else { leading_glyph(s, &l, vmode, items.get(sel), tone) };
        head = head.child(glyph).child(input_slot);
    }

    let can_scope_mode = matches!(s.bar.mode, BarMode::NewTab | BarMode::Edit | BarMode::NewSplit);
    // Right-hand header indicator: the Back cue while scoped, or how many rows match once something
    // is typed. No mode pill: the selected row's verb says what Enter does.
    if scoped.is_some() {
        let on_shelf = followups.iter().filter(|f| matches!(f.target, FollowupTarget::Restore(_))).count();
        if on_shelf > 0 {
            head = head.child(memo("shelf-count", (on_shelf, look_key), || {
                let n = format!("{on_shelf} item{}", if on_shelf == 1 { "" } else { "s" });
                text(n).font(l.font(12.0, 400.0)).color(bar_meta_color(&l, false)).shrink_by(0.0)
            }));
        }
        head = head.child(memo("scope-back", look_key, || {
            IconButton::new(&l, &icons::BACKSPACE, "Back").secondary().press(|s: &mut State, tx: &mut rune::Tx| {
                s.pop_bar_scope();
                tx.instant();
            })
        }));
    } else if !s.bar.query.text.trim().is_empty() && count > 0 && !for_agent {
        head = head.child(memo("bar-count", (count, look_key), || {
            let n = format!("{count} result{}", if count == 1 { "" } else { "s" });
            text(n).font(l.font(12.0, 400.0)).color(bar_meta_color(&l, false)).shrink_by(0.0)
        }));
    }
    // The selected command or space's Right follow-up, offered on its row.
    let can_tab = scoped.is_none()
        && can_scope_mode
        && completion.is_none()
        && !(s.bar.query.text.trim().is_empty() && sel == 0)
        && items.get(sel).is_some_and(|it| {
            scope::command_scope_for_item(it).is_some()
                || scope::space_scope_for_item(it, s.b.in_private()).is_some()
        });

    // Only editing the address or split entry needs its extra mode tag.
    let badge = match s.bar.mode {
        BarMode::Edit => Some("This tab"),
        // Splitting: what you pick opens beside the page on screen.
        BarMode::SplitWith | BarMode::NewSplit => Some("Beside this tab"),
        _ => None,
    };
    if let Some(b) = badge {
        head = head.child(memo("mode-badge", (b, look_key), || {
            row()
                .shrink_by(0.0)
                .h(22.0)
                .px(8.0)
                .gap(6.0)
                .center_y()
                .radius(6.0)
                .fill(l.accent.alpha(0.18))
                .child(icon(&icons::SPLIT, 12.0).color(l.accent))
                .child(text(b).font(l.font(11.0, 650.0)).color(l.accent))
        }));
    }

    let bar_w = s
        .slot
        .map(|slot| (slot[0] + slot[2] - 32.0).min(s.theme.layout.bar_width).max(360.0))
        .unwrap_or(s.theme.layout.bar_width);
    // The bar sits a little below the card's top; in a short window (e.g. 720x480) lift it so all
    // 6 search-picker rows + headers fit above the footer without clipping.
    let top = s
        .slot
        .map(|r| {
            if r[3] < 540.0 {
                r[1] + 6.0
            } else {
                r[1] + (r[3] * 0.08).clamp(8.0, 140.0)
            }
        })
        .unwrap_or(110.0);
    let bottom = s.slot.map(|r| r[1] + r[3]).unwrap_or(800.0);
    let asks = crate::agent_task::words_in_bar(s);
    let busy = busy_here(s);
    let ask_h = if asks.is_some() { if busy { 2.0 * ASK_H - 8.0 } else { ASK_H } } else { 0.0 };
    let room = (bottom - top - 58.0 - 1.0 - 1.0 - FOOTER_H - ask_h - 6.0).max(ROW * 2.0 + 12.0);
    let row_h = if scoped.is_some() { ROW } else { RESULT_ROW };
    let sep = bar_line(&l);
    let section_color = if l.dark { l.muted.alpha(0.86) } else { l.muted.alpha(0.92) };
    let list_py = if scoped.is_some() { 6.0 } else { 9.0 };
    let list_gap = if scoped.is_some() { 1.0 } else { 2.0 };
    let mut list = col().w_full().px(8.0).py(list_py).gap(list_gap).role("listbox").label("Results");
    let mut extra_h: f32 = list_py * 2.0;
    let mut selected_destination = None;
    // Only rows that are tabs can say "Already open": with none, there is nothing to look up.
    let dup_tabs = if s.bar.mode != BarMode::SplitWith && items.iter().skip(usize::from(s.bar_top_hit())).any(|it| matches!(it.target, Target::Tab(_))) {
        lointain_core::duplicate::already_open_ids(&s.b, &s.bar.query.text, s.bar.mode == BarMode::Edit)
    } else {
        Vec::new()
    };
    let here = items.iter().filter(|it| it.kind == Kind::Here).count();
    let here_h = if bar_w < 560.0 && here > 3 { ui_bar::HERE_H * 2.0 + 6.0 } else { ui_bar::HERE_H };
    // Where each row starts in the list, headings and all, to know which are in view.
    let tops = row_tops(s, &items, &followups, &dup_tabs, list_py, list_gap, row_h, here_h);
    let in_view = rows_in_view(&tops, row_h, s.bar.scrolled, room);
    let numbers = crate::bar_numbers::draw(s, &items, &followups, in_view);
    let numbered = numbers.iter().enumerate().any(|(i, n)| n.is_some() && i != sel);
    // What Return does with the selected row and the keys held, where ↵ alone does something else.
    let verb_with = |held: Held| match (items.get(sel), followups.get(sel)) {
        (Some(it), _) => modifiers::verb(s, held, &it.target),
        (_, Some(f)) => modifiers::followup_verb(s, held, &f.target),
        _ => None,
    };
    let held_verb = verb_with(held);
    if scoped.is_some() {
        let unfiltered = s.bar.query.text.trim().is_empty();
        let mut last_group: Option<&'static str> = None;
        let mut seen_groups: Vec<(&'static str, usize)> = Vec::new();
        for (i, item) in followups.iter().enumerate() {
            if unfiltered && item.group != last_group && let Some(g) = item.group {
                let occ = match seen_groups.iter_mut().find(|(k, _)| *k == g) {
                    Some((_, count)) => {
                        *count += 1;
                        *count
                    }
                    None => {
                        seen_groups.push((g, 0));
                        0
                    }
                };
                let (div_key, head_key) = group_heading_keys(g, occ);
                if last_group.is_some() {
                    list = list.child(el().key(div_key).w_full().h(1.0).mt(4.0).mb(2.0).fill(sep));
                    extra_h += 7.0;
                }
                list = list.child(memo(head_key, (g, look_key), || {
                    row()
                        .w_full()
                        .h(22.0)
                        .px(12.0)
                        .center_y()
                        .child(text(g).font(l.font(10.0, 600.0).tracking(0.9)).color(section_color))
                }));
                extra_h += 22.0;
                last_group = Some(g);
            }
            list = list.child(followup_row(s, &l, look_key, item, i, i == sel, tone, numbers[i], held, held_verb.filter(|_| i == sel)));
        }
        if followups.is_empty() {
            let msg = if matches!(scoped, Some(BarScope::Command(CommandScope::Shelf))) {
                "Nothing on the shelf matches".into()
            } else {
                scoped
                    .and_then(|sc| scope::empty_prompt(sc, &s.config.search.name))
                    .unwrap_or_else(|| "No matching options. Clear the filter to see all.".into())
            };
            list = list.child(row().key("empty-followups").h(ROW).px(12.0).center_y().child(text(msg).font(l.body()).color(l.muted)));
        }
    } else {
        // Row 0 stands cleanly at the top when something is typed (no redundant "TOP HIT" heading);
        // each subsequent kind gets a divider and uppercase heading.
        let top_hit = s.bar_top_hit() && s.bar.mode != BarMode::SplitWith;
        let has_query = !s.bar.query.text.trim().is_empty();
        let mut last_section: Option<Cow<'static, str>> = None;
        for (i, item) in items.iter().enumerate() {
            let is_dup = matches!(item.target, Target::Tab(id) if dup_tabs.contains(&id));
            let destination = match (s.bar.mode, &item.target) {
                (BarMode::NewTab | BarMode::Edit, Target::Tab(_)) if is_dup => Some("Switch to tab"),
                (BarMode::NewTab | BarMode::Edit, Target::Open(url))
                    if !dup_tabs.is_empty() && !lointain_core::url::is_pdf_url(url) && !lointain_core::url::is_file(url) =>
                {
                    Some(if s.bar.mode == BarMode::Edit { "Open here" } else { "Open new tab" })
                }
                (_, Target::Space(id)) if *id != s.b.active_space && item.title.eq_ignore_ascii_case(s.bar.query.text.trim()) => Some("Switch to Space"),
                _ => None,
            };
            if i == sel {
                selected_destination = destination;
            }
            if top_hit && i == 0 {
                list = list.child(result_row(s, &l, look_key, item, i, i == sel, can_tab && i == sel, bar_w, destination, numbers[i], held, held_verb.filter(|_| i == sel)));
                continue;
            }
            let label: Cow<'static, str> = if is_dup {
                Cow::Borrowed("Already open")
            } else if !has_query && s.bar.mode != BarMode::SplitWith && matches!(item.kind, Kind::Tab | Kind::Command) {
                // The only commands on an empty bar answer a folder an agent handed back.
                Cow::Borrowed(if item.kind == Kind::Tab { "Recent" } else { "Waiting for you" })
            } else if item.kind == Kind::Tab && has_query && s.bar.mode != BarMode::SplitWith {
                Cow::Borrowed("Tabs and kept links")
            } else if is_suggestion(s, item) {
                // Name the provider once, on the group, instead of on every suggestion.
                Cow::Owned(suggestions_heading(&s.config.search.name))
            } else {
                Cow::Borrowed(item.kind.section())
            };
            let label = label.as_ref();
            if (top_hit && i == 1) || last_section.as_deref() != Some(label) {
                if i > 0 {
                    list = list.child(el().key(section_div_key(label).as_ref()).w_full().h(1.0).mt(7.0).mb(5.0).fill(sep));
                    extra_h += 13.0;
                }
                let upper = section_upper(label);
                list = list.child(memo(section_key(label).as_ref(), (upper.as_ref(), look_key), || {
                    row()
                        .w_full()
                        .h(SECTION)
                        .px(12.0)
                        .center_y()
                        .child(text(upper.as_ref()).font(l.font(10.0, 600.0).tracking(0.9)).color(section_color))
                }));
                extra_h += SECTION;
                last_section = Some(Cow::Owned(label.to_string()));
            }
            if item.kind == Kind::Here {
                // Drawn together, with the first of them.
                if i == 0 || items[i - 1].kind != Kind::Here {
                    list = list.child(here_row(s, &l, look_key, &items, sel, here_h));
                    extra_h += here_h - (row_h + list_gap) * here as f32 + list_gap;
                }
                continue;
            }
            list = list.child(result_row(s, &l, look_key, item, i, i == sel, can_tab && i == sel, bar_w, destination, numbers[i], held, held_verb.filter(|_| i == sel)));
        }
        if items.is_empty() {
            list = list.child(row().key("empty-results").h(ROW).px(12.0).center_y().child(text("Type to search the web, your tabs and commands").font(l.body()).color(l.muted)));
        }
    }

    let list = if for_agent { list.opacity(0.45) } else { list };

    let content_h = (count as f32) * (row_h + list_gap) + extra_h;
    let list_scrolls = content_h > room;
    let list = col().w_full().max_h(room).scroll(rune::ScrollSpec::default()).on_scroll_offset_state(move |s: &mut State, at: rune::ScrollPos, tx: &mut Tx| {
        // The numbers follow the rows in view: redrawn only when those change.
        let view = |y: f32| rows_in_view(&tops, row_h, y, room);
        if view(at.offset[1]) == view(s.bar.scrolled) {
            tx.live_only();
        } else {
            s.bar.scrolled = at.offset[1];
            tx.instant();
        }
    }).child(list);
    let splitting = matches!(s.bar.mode, BarMode::SplitWith | BarMode::NewSplit);
    let appearance_sel = if scoped.is_some() {
        followups.get(sel).is_some_and(|it| matches!(&it.target, FollowupTarget::Mod(m) if crate::appearance::is_row(m)))
    } else {
        items.get(sel).is_some_and(|it| matches!(&it.target, Target::Mod(m) if crate::appearance::is_row(m)))
    };
    let enter_verb: &'static str = if let Some(it) = followups.get(sel) {
        it.action_label
    } else if splitting {
        "Open beside"
    } else if let Some(destination) = selected_destination {
        destination
    } else if appearance_sel {
        "Apply"
    } else {
        match items.get(sel) {
            Some(i) if i.kind == Kind::Tab => match i.target {
                Target::Tab(id) if s.b.tab(id).is_some_and(|t| t.open) => "Switch",
                _ => "Open",
            },
            Some(i) if i.kind == Kind::Search => "Search",
            Some(i) if matches!(&i.target, Target::Mod(m) if m.starts_with("ext:")) => {
                let is_open = match &i.target {
                    Target::Mod(m) => crate::extensions::id_for_command(s, m)
                        .and_then(|id| crate::extensions::existing_tab_in_space(s, id))
                        .is_some(),
                    _ => false,
                };
                if is_open { "Switch" } else { "Open" }
            }
            Some(i) if i.kind == Kind::Command => match i.target {
                Target::Action(Action::Shelf) => "Open",
                Target::Action(Action::ArchiveSpace) => "Review",
                Target::Action(Action::RenameSpace) => "Rename",
                _ => "Run",
            },
            Some(i) if i.kind == Kind::Here => "Run",
            Some(i) if i.kind == Kind::Space => match i.target {
                Target::Space(id) if id == s.b.active_space => "Show actions",
                _ => "Switch to Space",
            },
            Some(i)
                if i.kind == Kind::Open
                    && s.config.downloads.preview_pdfs
                    && matches!(&i.target, Target::Open(u) if lointain_core::url::is_pdf_url(u)) =>
            {
                "Preview"
            }
            _ => "Open",
        }
    };
    let command_sel = scoped.is_none() && items.get(sel).is_some_and(|i| matches!(i.kind, Kind::Command | Kind::Here));
    let here_sel = scoped.is_none() && items.get(sel).is_some_and(|i| i.kind == Kind::Here);
    let space_sel = scoped.is_none() && items.get(sel).is_some_and(|i| i.kind == Kind::Space);
    let tab_verb: Option<Cow<'static, str>> = if scoped.is_some() {
        None
    } else if completion.is_some() && sel == 0 {
        Some(Cow::Borrowed("Complete"))
    } else if can_scope_mode && !here_sel && !(s.b.in_private() && space_sel) {
        scope::tab_hint(items.get(sel), &s.bar.query.text, sel).map(upper_first)
    } else {
        None
    };
    let scoped_site_private = scoped.is_some_and(|sc| matches!(sc, BarScope::SearchQuery { target: SearchTarget::Site(_) }))
        && count > 0
        && !s.b.in_private();
    let can_delete = followups.get(sel).is_some_and(|f| matches!(f.target, FollowupTarget::Restore(_)));
    let show_unscoped_alt = scoped.is_none() && sel < count && !splitting && !appearance_sel && !command_sel && !space_sel;
    let show_unscoped_private = show_unscoped_alt && !s.b.in_private();
    let new_tab_differs = verb_with(Held::Command) == Some("New tab");
    let private_differs = verb_with(Held::ShiftCommand) == Some("Private");
    let foot_sep = if l.dark { l.line } else { l.ink.alpha(0.055) };
    let foot = memo(
        "bar-foot",
        (
            look_key,
            count > 1,
            list_scrolls,
            sel < count,
            enter_verb,
            (scoped.is_some(), s.bar.from_space_header),
            scoped_site_private,
            can_delete,
            show_unscoped_alt,
            show_unscoped_private,
            (tab_verb.as_deref(), held, for_agent),
            (held_verb, numbered, new_tab_differs, private_differs),
        ),
        || {
            let mut f = row()
                .w_full()
                .h(FOOTER_H)
                .px(16.0)
                .gap(16.0)
                .center_y()
                .fill(if l.dark { l.ink.alpha(0.035) } else { l.ink.alpha(0.025) });
            // Keys held: only what they do.
            let esc = || {
                if scoped.is_some() && !s.bar.from_space_header { hint(&l, "⌫ / esc", "Back") } else { hint(&l, "esc", "Close") }
            };
            let held_foot = if for_agent {
                Some(match busy_here(s) {
                    true => f.clone().child(hint(&l, "⌥↵", "Add")).child(hint(&l, "⌥⇧↵", "Do it next")),
                    false => f.clone().child(hint(&l, "⌥↵", "Ask your agent")),
                })
            } else {
                held.return_keys().map(|keys| {
                    let mut f = f.clone();
                    if sel < count {
                        f = f.child(hint(&l, keys, held_verb.unwrap_or(enter_verb)));
                    }
                    if held == Held::Command {
                        if numbered {
                            f = f.child(hint(&l, "⌘1–9", "Run a row"));
                        }
                        if private_differs {
                            f = f.child(hint(&l, "⇧⌘↵", "Private"));
                        }
                        if can_delete {
                            f = f.child(hint(&l, "⌘⌫", "Delete"));
                        }
                    }
                    f
                })
            };
            if let Some(f) = held_foot {
                return f.child(el().grow(1.0)).child(esc()).border_sides([1.0, 0.0, 0.0, 0.0], foot_sep);
            }
            if count > 1 {
                f = f.child(hint(&l, "↑↓", if list_scrolls { "Scroll" } else { "Move" }));
            }
            if sel < count {
                f = f.child(hint(&l, "↵", enter_verb));
            }
            if scoped.is_some() {
                if scoped_site_private {
                    f = f.child(hint(&l, "⇧⌘↵", "Private"));
                }
                if can_delete {
                    f = f.child(hint(&l, "⌘⌫", "Delete"));
                }
                f = f.child(el().grow(1.0)).child(esc());
            } else {
                if show_unscoped_alt {
                    if new_tab_differs && selected_destination != Some("Open new tab") {
                        f = f.child(hint(&l, "⌘↵", "New tab"));
                    }
                    if show_unscoped_private {
                        f = f.child(hint(&l, "⇧⌘↵", "Private"));
                    }
                }
                if let Some(verb) = tab_verb.as_deref() {
                    f = f.child(hint(&l, "→", verb));
                }
                f = f.child(el().grow(1.0)).child(esc());
            }
            f.border_sides([1.0, 0.0, 0.0, 0.0], foot_sep)
        },
    );

    let blur = s.theme.effects.bar_blur && !cx.system_reduced_transparency() && !appearance_sel;
    let glass = if blur {
        if l.dark {
            l.surface.alpha(0.88)
        } else if l.t.name == "Air" {
            AIR_GLASS
        } else {
            l.surface.alpha(0.86)
        }
    } else {
        l.surface
    };
    // The theme's tint on its own layer over the system blur, so the bar takes the theme's colour
    // instead of the material's neutral grey. It is clipped to the bar's corners; the shell
    // around it carries the shadow and the edge, which a clip would cut off and the filled
    // content would cover.
    let r = s.theme.radius.bar;
    // Quiet: no mode stripe; the selected row and its verb say what Enter does.
    let content = col()
        .w_full()
        .fill(glass)
        .child(head.key("bar-head"))
        .child(el().key("bar-sep").w_full().h(1.0).fill(sep));
    let content = content.child(list.key("bar-list"));
    let content = match asks {
        Some(words) => {
            // Busy, the line says what the words would join.
            let task = crate::agent_task::busy_in(s, s.b.active_space).and_then(|f| s.b.current().folder(f)).and_then(|f| f.task.as_ref()).map(|t| t.words.as_str());
            content.child(ask_strip(&l, look_key, to_agent, if busy { task } else { to_agent.then_some(words) }, busy))
        }
        None => content,
    };
    let content = content.child(foot);
    let rim = if l.dark { l.ink.alpha(0.06) } else { Color::WHITE.alpha(if blur { 0.60 } else { 0.45 }) };
    let mut glass_layer = col()
        .w_full()
        .radius(r)
        .clip_rounded(r)
        .border(1.0, rim)
        .child(content);
    if blur {
        if s.bar_inline {
            glass_layer = glass_layer.backdrop_blur(16.0);
        } else {
            glass_layer = glass_layer.system_material(rune::SystemMaterial::Popover);
        }
    }
    let mut panel = col()
        .key("bar")
        .role("dialog")
        .label("Command bar")
        .w(bar_w)
        .radius(r)
        .shade(l.shadow_bar)
        .on_press(|_s: &mut State| {})
        .on_layout(|s: &mut State, r: [f32; 4]| {
            s.bar.card_rect = Some(r);
        })
        // A modal, so its `autofocus` field takes the keys as the bar opens: type right away.
        // Clicking outside or Escape closes it.
        .modal_tx(true, |s: &mut State, tx| s.close_bar(tx)) // sweep: allow, one of a pair with the scrim's close below, both on a click outside: either alone still closes; a_click_outside_closes_the_bar checks the pair
        .child(glass_layer);
    if l.shadow_bar.is_some() {
        panel = panel.box_shadow(Shadow {
            x: 0.0,
            y: 3.0,
            blur: 10.0,
            spread: 0.0,
            color: if l.dark { Color::BLACK.alpha(0.28) } else { AIR_CONTACT_SHADOW },
            inset: false,
        });
    }
    if l.border_bar.0 > 0.0 {
        panel = panel.outline(l.border_bar.0, 0.0, l.border_bar.1);
    }
    let d = s.theme.motion.bar;
    if d > 0.0 && !cx.system_reduced_motion() {
        let enter = Transition::offset(0.0, -6.0).combined(Transition::scale(0.985)).combined(Transition::opacity());
        panel = panel
            .transition(Transition::asymmetric(enter, Transition::opacity()))
            .transition_motion(Spring::new(d, 0.0), Spring::new((d * 0.6).max(0.01), 0.0));
    } else {
        panel = panel.transition(Transition::none());
    }

    // Lighten the scrim while previewing a space colour or transparency row so the live frame
    // wash behind the bar is easy to judge before pressing Enter.
    let scrim = if appearance_sel { l.scrim.alpha(l.scrim.a * 0.35) } else { l.scrim };
    root.fill(scrim)
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.close_bar(tx)) // sweep: allow, one of a pair with the modal's close above; a_click_outside_closes_the_bar checks the pair
        .items_center()
        .pt(top)
        .child(panel)
}

/// The height of the line that offers the person's agent.
const ASK_H: f32 = 42.0;

/// The line under the results that hands what is typed to the person's agent: a button, with its
/// key. Not a row of the list, so it has no number, and it is selected only while ⌥ is held.
/// `about`: the words it would hand over, or, with the agent at work (`busy`, two lines), the task
/// they would join.
fn ask_strip(l: &Look, look_key: u64, held: bool, about: Option<&str>, busy: bool) -> El {
    memo("bar-ask-strip", (look_key, held, about, busy), || {
        let line = |key: &'static str, name: &'static str, detail: Option<&str>, keys: &'static str, next: bool| {
            let title = text(name).font(l.font(13.5, 580.0)).color(l.ink).min_w(0.0).truncate();
            let lit = held && !next;
            let lead = if next { icon(&icons::HISTORY, 15.0).color(ui_bar::icon_ink(l)) } else { icons::agent_el(l, lointain_core::claude_code::NAME, 16.0) };
            let button = row()
                .key(key)
                .role("button")
                .label(format!("{name}, {}", lointain_core::claude_code::NAME))
                .shortcut_hint(keys)
                .w_full()
                .h(ASK_H - 9.0)
                // The columns of a result row. No fill until the pointer is on it: a filled row
                // reads as the selected one.
                .px(13.0)
                .gap(12.0)
                .center_y()
                .radius(9.0)
                .hover_fill(l.ink.alpha(if l.dark { 0.12 } else { 0.085 }))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut Tx| crate::agent_task::ask_from_bar(s, next, tx))
                .child(ui_bar::result_lead(lead))
                .child(match detail {
                    Some(words) => ui_bar::result_words(l, title.shrink_by(0.0), words, lit),
                    None => title.grow(1.0),
                })
                .child(ui_bar::key_cap(l, keys));
            if lit { button.fill(selected_wash(l)).child(marker(l, l.accent, ASK_H - 9.0)) } else { button }
        };
        let strip = col().w_full().px(8.0).justify_center().border_sides([1.0, 0.0, 0.0, 0.0], bar_line(l));
        if busy {
            strip.h(2.0 * ASK_H - 8.0)
                .child(line("bar-ask", "Add to what it is doing", about, "⌥↵", false))
                .child(line("bar-ask-next", "Do it next", Some("Starts when this task is done"), "⌥⇧↵", true))
        } else {
            strip.h(ASK_H).child(line("bar-ask", "Ask your agent", about, "⌥↵", false))
        }
    })
}

/// This Space's agent is on a task: words handed over join it, or come next.
fn busy_here(s: &State) -> bool {
    !s.b.in_private() && crate::agent_task::busy_in(s, s.b.active_space).is_some()
}

/// The top of each row in the list, as [`view`] lays it out: a heading over each new group, and a
/// hairline over each but the first.
#[allow(clippy::too_many_arguments)]
fn row_tops(s: &State, items: &[Item], followups: &[FollowupItem], dup_tabs: &[TabId], pad: f32, gap: f32, row_h: f32, here_h: f32) -> Vec<f32> {
    let mut y = pad;
    let mut tops = Vec::with_capacity(items.len().max(followups.len()));
    if s.bar.scope.is_some() {
        let unfiltered = s.bar.query.text.trim().is_empty();
        let mut last = None;
        for it in followups {
            if unfiltered && it.group.is_some() && it.group != last {
                y += if last.is_some() { 7.0 + gap } else { 0.0 } + 22.0 + gap;
                last = it.group;
            }
            tops.push(y);
            y += row_h + gap;
        }
        return tops;
    }
    let top_hit = s.bar_top_hit() && s.bar.mode != BarMode::SplitWith;
    let mut last: Option<(Kind, bool, bool)> = None;
    let mut here_top = None;
    for (i, it) in items.iter().enumerate() {
        // The buttons for this tab share a line, or two in a narrow bar.
        if it.kind == Kind::Here && let Some(top) = here_top {
            tops.push(top);
            continue;
        }
        // Suggestions and tabs already open at the typed address have headings of their own.
        let group = (it.kind, is_suggestion(s, it), matches!(it.target, Target::Tab(id) if dup_tabs.contains(&id)));
        if !(top_hit && i == 0) && last != Some(group) {
            y += if i > 0 { 13.0 + gap } else { 0.0 } + SECTION + gap;
            last = Some(group);
        }
        tops.push(y);
        if it.kind == Kind::Here {
            here_top = Some(y);
            y += here_h + gap;
        } else {
            y += row_h + gap;
        }
    }
    tops
}

/// The rows wholly in view with the list scrolled by `y` in a viewport `room` tall.
fn rows_in_view(tops: &[f32], row_h: f32, y: f32, room: f32) -> std::ops::Range<usize> {
    let first = tops.iter().position(|t| *t >= y - 1.0).unwrap_or(tops.len());
    let end = tops.iter().rposition(|t| t + row_h <= y + room + 1.0).map_or(first, |i| i + 1);
    first..end.max(first)
}

// ---- Key caps, hints & the scope chip -----------------------------------------------------------

/// Colour only for what destroys something; every other mode stays plain ink.
fn tone_for(l: &Look, mode: VisualMode) -> Option<ModeTone> {
    match mode {
        VisualMode::Danger => Some(l.danger_tone()),
        VisualMode::Neutral | VisualMode::Query | VisualMode::Command => None,
    }
}

fn leading_glyph(s: &State, l: &Look, mode: VisualMode, selected: Option<&Item>, tone: Option<ModeTone>) -> El {
    let glyph = match (mode, selected.map(|i| &i.target)) {
        (VisualMode::Query, _) => &icons::SEARCH,
        (VisualMode::Danger, Some(Target::Action(a))) => icons::for_action(*a),
        (VisualMode::Danger, _) => &icons::TRASH,
        (VisualMode::Command, Some(Target::Action(a))) => icons::for_action(*a),
        (VisualMode::Command, Some(Target::Mod(m))) if crate::appearance::is_row(m) => &icons::PALETTE,
        (VisualMode::Command, Some(Target::Mod(m))) if m.starts_with("ext:") => &icons::PUZZLE,
        (VisualMode::Command, Some(Target::Mod(m))) if m.starts_with("setting:") => &icons::SETTINGS,
        (VisualMode::Command, _) => &icons::COMMAND,
        (VisualMode::Neutral, _) => {
            if s.b.in_private() {
                &icons::MASK
            } else {
                &icons::SEARCH
            }
        }
    };
    // A bare glyph: its shape says the mode (search, command, palette, split); colour only
    // when Enter would destroy something (or lavender in Private Night).
    let glyph_color = tone.map_or_else(|| if l.dark { l.accent } else { bar_icon_color(l) }, |t| t.ink);
    memo("mode-glyph", (glyph.name, color_key(glyph_color)), || {
        icon(glyph, 20.0).color(glyph_color).shrink_by(0.0)
    })
}

fn scope_chip(s: &State, l: &Look, look_key: u64, scope: &BarScope, tone: ModeTone) -> El {
    let (label, space_dot) = match scope {
        BarScope::Space(id) => match s.b.space(*id) {
            Some(sp) => (sp.name.clone(), Some(crate::look::color(sp.color(&s.theme)))),
            None => ("Space".into(), Some(l.muted)),
        },
        BarScope::Folder(id) => {
            let sp = s.b.current();
            match sp.folder(*id) {
                Some(f) => (f.name.clone(), Some(crate::look::color(f.color(sp, &s.theme)))),
                None => ("Folder".into(), Some(l.muted)),
            }
        }
        BarScope::Command(CommandScope::RenameSpace { space, .. }) => {
            let sid = space.unwrap_or(s.b.active_space);
            let name = s
                .b
                .space(sid)
                .filter(|sp| !sp.private)
                .map(|sp| format!("Rename {}", sp.name))
                .unwrap_or_else(|| "Rename Space".into());
            (name, None)
        }
        _ => (scope::chip_label(scope, &s.bar.saved_query, s.b.in_private()), None),
    };
    let site_px = match scope {
        BarScope::SearchQuery { target: SearchTarget::Site(name) } => icons::site_pixels(name),
        _ => None,
    };
    let saved_empty = s.bar.saved_query.trim().is_empty();
    let chip_key = (
        ScopeHash(scope),
        saved_empty,
        label.as_str(),
        space_dot.map(color_key),
        tone_key(tone),
        look_key,
        site_px.map(rune::Pixels::signature),
    );
    memo("scope-chip", chip_key, || {
        if let Some(dot) = space_dot {
            return row()
                .role("button")
                .label(format!("Scope: {label}"))
                .shrink_by(0.0)
                .h(30.0)
                .max_w(260.0)
                .px(10.0)
                .gap(7.0)
                .center_y()
                .radius(12.0)
                .fill(tone.fill)
                .hover_fill(l.ink.alpha(0.11))
                .border(1.0, tone.border)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.pop_bar_scope();
                    tx.instant();
                })
                .child(el().size(10.0, 10.0).radius(5.0).shrink_by(0.0).fill(dot).border(1.0, l.line))
                .child(text(label.as_str()).font(l.font(13.0, 650.0)).color(tone.ink).truncate())
                .child(icon(&icons::CLOSE, 12.0).color(l.muted).shrink_by(0.0));
        }
        // Minimalist icon composition for SearchQuery: magnifying glass + official site favicon (or Split/Mask).
        if let BarScope::SearchQuery { target } = scope {
            let mut chip = row()
                .label(format!("Scope: Search {label}"))
                .shrink_by(0.0)
                .h(30.0)
                .max_w(260.0)
                .px(10.0)
                .gap(6.0)
                .center_y()
                .radius(999.0)
                .fill(tone.fill)
                .border(1.0, tone.border)
                .child(icon(&icons::SEARCH, 14.0).color(tone.ink.alpha(0.84)))
                .child(el().w(1.0).h(12.0).fill(tone.border));
            chip = match target {
                SearchTarget::Split => chip.child(icon(&icons::SPLIT, 15.0).color(tone.ink)),
                SearchTarget::Private => chip.child(icon(&icons::MASK, 15.0).color(tone.ink)),
                SearchTarget::Site(_) => {
                    if let Some(px) = site_px {
                        chip.child(icons::brand_el(px, 16.0, 4.0))
                    } else {
                        chip.child(text(label.as_str()).font(l.font(13.0, 650.0)).color(tone.ink).truncate())
                    }
                }
            };
            return chip;
        }

        if matches!(scope, BarScope::Command(CommandScope::Shelf)) {
            return row()
                .role("button")
                .label("Scope: Shelf")
                .shrink_by(0.0)
                .h(30.0)
                .max_w(260.0)
                .px(10.0)
                .gap(7.0)
                .center_y()
                .radius(12.0)
                .fill(tone.fill)
                .hover_fill(l.ink.alpha(0.11))
                .border(1.0, tone.border)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.pop_bar_scope();
                    tx.instant();
                })
                .child(icon(&icons::ARCHIVE, 14.0).color(tone.ink).shrink_by(0.0))
                .child(text(label.as_str()).font(l.font(13.0, 650.0)).color(tone.ink).truncate())
                .child(icon(&icons::CLOSE, 12.0).color(l.muted).shrink_by(0.0));
        }

        let (glyph, radius) = match scope {
            BarScope::SearchPicker => (&icons::SEARCH, 999.0),
            BarScope::SearchQuery { .. } | BarScope::Space(_) | BarScope::Folder(_) => unreachable!(),
            BarScope::Command(CommandScope::FolderColour) => (&icons::PALETTE, 8.0),
            BarScope::Command(CommandScope::Appearance) => (&icons::PALETTE, 8.0),
            BarScope::Command(CommandScope::SplitWith | CommandScope::NewTabInSplit) => (&icons::SPLIT, 8.0),
            BarScope::Command(CommandScope::EndPrivate | CommandScope::ResetSettings) => {
                (&icons::TRASH, 8.0)
            }
            BarScope::Command(CommandScope::Shelf) => (&icons::ARCHIVE, 8.0),
            BarScope::Command(CommandScope::Zoom) => (&icons::ZOOM_IN, 8.0),
            BarScope::Command(CommandScope::Spaces) => (&icons::SPACE, 8.0),
            BarScope::Command(CommandScope::Extensions) => (&icons::PUZZLE, 8.0),
            BarScope::Command(CommandScope::NewSpace) => (&icons::PLUS, 8.0),
            BarScope::Command(CommandScope::RenameSpace { .. }) => (&icons::PENCIL, 8.0),
            BarScope::Command(CommandScope::NewKeptFolder | CommandScope::NewRegularFolder) => (&icons::FOLDER_PLUS, 8.0),
            BarScope::Command(CommandScope::Settings | CommandScope::SettingEdit(_)) => (&icons::SETTINGS, 8.0),
            BarScope::Command(CommandScope::Shortcuts | CommandScope::ShortcutEdit(_)) => (&icons::KEYBOARD, 8.0),
            BarScope::Command(_) => (&icons::COMMAND, 8.0),
        };
        let chip = row()
            .label(format!("Scope: {label}"))
            .shrink_by(0.0)
            .h(30.0)
            .max_w(260.0)
            .px(10.0)
            .gap(6.0)
            .center_y()
            .radius(radius)
            .fill(tone.fill)
            .border(1.0, tone.border)
            .child(icon(glyph, 14.0).color(tone.ink));
        if matches!(scope, BarScope::SearchPicker) && saved_empty {
            chip
        } else if matches!(scope, BarScope::SearchPicker) {
            chip.child(el().w(1.0).h(12.0).fill(tone.border))
                .child(text(label.as_str()).font(l.font(13.0, 650.0)).color(tone.ink).truncate())
        } else {
            chip.child(text(label.as_str()).font(l.font(13.0, 650.0)).color(tone.ink).truncate())
        }
    })
}

// ---- Result rows & follow-up rows ---------------------------------------------------------------

/// A search suggestion row: a `Search` row the provider suggested, not the typed query itself.
fn is_suggestion(s: &State, item: &Item) -> bool {
    if item.kind != Kind::Search || s.bar.suggestions.is_empty() || s.b.in_private() {
        return false;
    }
    let title = item.title.trim();
    !title.eq_ignore_ascii_case(s.bar.query.text.trim()) && s.bar.suggestions.iter().any(|q| q.trim().eq_ignore_ascii_case(title))
}

/// The group heading over search suggestions, naming their provider: "DuckDuckGo suggestions".
pub fn suggestions_heading(provider: &str) -> String {
    let provider = provider.trim();
    if provider.is_empty() { "Suggestions".to_string() } else { format!("{provider} suggestions") }
}

/// The buttons for the tab on screen, side by side: options of the list like its rows.
fn here_row(s: &State, l: &Look, look_key: u64, items: &[Item], sel: usize, h: f32) -> El {
    let mut line = row().key("bar-here").w_full().h(h).px(5.0).gap(6.0).flex_wrap();
    for (i, item) in items.iter().enumerate().filter(|(_, it)| it.kind == Kind::Here) {
        let Target::Action(a) = item.target else { continue };
        let keys = s.item_keys(item);
        line = line.child(memo(result_key(i).as_ref(), (look_key, i, i == sel, a, item.title.as_str(), keys.as_str()), || {
            let it = item.clone();
            let mut p = Button::new(l, item.title.clone()).icon(icons::for_action(a)).keys(keys.clone()).selected(i == sel).face()
                .role("option")
                .label(item.title.clone())
                .checked(i == sel)
                .cursor(Cursor::Pointer)
                .hover_fill(l.ink.alpha(0.09))
                .on_press(move |s: &mut State, tx: &mut Tx| s.choose(Some(it.clone()), false, tx));
            if !keys.is_empty() {
                p = p.shortcut_hint(keys.clone());
            }
            p
        }));
    }
    line
}

#[allow(clippy::too_many_arguments)]
fn result_row(s: &State, l: &crate::look::Look, look_key: u64, item: &Item, i: usize, selected: bool, can_tab: bool, bar_w: f32, destination: Option<&'static str>, number: Option<usize>, held: Held, held_verb: Option<&'static str>) -> El {
    let danger = matches!(&item.target, Target::Action(Action::DeleteSpace | Action::EndPrivate | Action::SignOutSpace | Action::ForgetUnusedLogins));
    let danger_tone = danger.then(|| l.danger_tone());
    let tint = if let Some(dt) = danger_tone {
        dt.ink
    } else if selected {
        if l.dark { l.ink } else { l.ink.alpha(0.88) }
    } else {
        bar_icon_color(l)
    };
    // Bare icons (Quiet Ink), drawn from the shared icon set: the action's own glyph, the
    // transparency level's glyph, a document for PDFs and files, the engine's favicon for a search.
    let tab_open = matches!(&item.target, Target::Tab(id) if s.b.tab(*id).is_some_and(|t| t.open));
    let suggestion = is_suggestion(s, item);
    let fav = match &item.target {
        Target::Tab(id) => match s.icon(*id) {
            Some(px) => RowFav::Pixels(px, 16.0),
            None if !tab_open => RowFav::Icon(&icons::BOOKMARK, 16.0, tint),
            None => RowFav::Icon(icons::for_kind(item.kind), 16.0, tint),
        },
        Target::Mod(m) => {
            if let Some(px) = crate::extensions::icon_for_command(s, m) {
                RowFav::Pixels(px, 16.0)
            } else if m.starts_with("ext:") {
                RowFav::Icon(&icons::PUZZLE, 16.0, tint)
            } else if let Some(c) = crate::appearance::swatch_color(s, m) {
                RowFav::Swatch(c, 14.0)
            } else if crate::appearance::glass_level(m).is_some() {
                let level = m.strip_prefix("look:glass:").unwrap_or("medium");
                RowFav::Icon(icons::for_glass(level), 16.0, tint)
            } else if crate::appearance::uses_palette_icon(m) {
                RowFav::Icon(&icons::PALETTE, 16.0, tint)
            } else if m.starts_with("setting:") {
                RowFav::Icon(&icons::SETTINGS, 16.0, tint)
            } else if m.starts_with("folder:keep:") {
                RowFav::Icon(&icons::BOOKMARK, 16.0, tint)
            } else if m.starts_with("folder:let-go:") {
                RowFav::Icon(&icons::ARCHIVE, 16.0, tint)
            } else {
                RowFav::Icon(icons::for_kind(item.kind), 16.0, tint)
            }
        }
        Target::Action(action) => RowFav::Icon(icons::for_action(*action), 16.0, tint),
        Target::Space(id) => match s.b.space(*id) {
            Some(sp) => RowFav::Swatch(crate::look::color(sp.color(&s.theme)), 11.0),
            None => RowFav::Icon(icons::for_kind(item.kind), 16.0, tint),
        },
        Target::Open(u) if lointain_core::url::is_pdf_url(u) || lointain_core::url::is_file(u) => RowFav::Icon(&icons::DOCUMENT, 16.0, tint),
        // A suggestion's provider is named once, on its group heading: the row keeps the plain
        // search glyph so only the suggested words differ from row to row.
        _ if suggestion => RowFav::Icon(icons::for_kind(item.kind), 16.0, tint),
        _ if item.kind == Kind::Search => match icons::site_pixels(&s.config.search.name) {
            Some(px) => RowFav::Brand(px, 16.0),
            None => RowFav::Icon(icons::for_kind(item.kind), 16.0, tint),
        },
        _ => RowFav::Icon(icons::for_kind(item.kind), 16.0, tint),
    };
    let splitting = matches!(s.bar.mode, BarMode::SplitWith | BarMode::NewSplit);
    let hint_row = matches!(&item.target, Target::Mod(m) if crate::appearance::is_hint(m));
    let appearance_row = matches!(&item.target, Target::Mod(m) if crate::appearance::is_row(m));
    let current = matches!(&item.target, Target::Mod(m) if crate::appearance::is_active(s, m));
    let current_space = matches!(&item.target, Target::Space(id) if *id == s.b.active_space);
    let keys = s.item_keys(item);
    let show_verb = !(can_tab && bar_w < 500.0);
    // Only what this row draws of the keys held, so the others are not rebuilt.
    let chord = held.return_keys().filter(|_| selected);
    let lit = held == Held::Command && number.is_some();
    let row_version = (
        look_key,
        i,
        (selected, can_tab, show_verb, splitting, current, current_space, tab_open, s.config.downloads.preview_pdfs, destination, number),
        (chord, held_verb, lit),
        keys.as_str(),
        item.kind as u8,
        item.title.as_str(),
        item.subtitle.as_str(),
        TargetHash(&item.target),
        fav.key(),
        suggestion,
    );
    memo(result_key(i).as_ref(), row_version, || {
        let lead = ui_bar::result_lead(fav.build(l));
        let detail: &str = if hint_row {
            "Type 3 or 6 hex digits, e.g. #F2A65A"
        } else if let Target::Mod(m) = &item.target
            && let Some(scope) = crate::appearance::subtitle_for(m)
        {
            scope
        } else if item.kind == Kind::Command && item.subtitle == "Command" {
            // The section heading already says it.
            ""
        } else if item.kind == Kind::Space && item.subtitle == "Space" {
            if current_space { "Current" } else { "" }
        } else if suggestion {
            // The group heading ("DuckDuckGo suggestions") already names the provider.
            ""
        } else if item.kind == Kind::Open && (destination.is_some() || (selected && item.subtitle == "Open")) {
            // The selected row's right-hand contextual action verb already says "Open".
            ""
        } else {
            item.subtitle.as_str()
        };
        let tab_verb = if tab_open { "Switch" } else { "Open" };
        let action = held_verb.or(destination).unwrap_or(match item.kind {
            Kind::Tab | Kind::Open | Kind::Search | Kind::History if splitting => "Open beside",
            Kind::Tab => tab_verb,
            Kind::Open if s.config.downloads.preview_pdfs && matches!(&item.target, Target::Open(u) if lointain_core::url::is_pdf_url(u)) => "Preview",
            Kind::Open => "Open",
            Kind::Search => "Search",
            Kind::History => "Open",
            Kind::Command if hint_row || matches!(&item.target, Target::Mod(m) if crate::settings::is_bar_error_row(m)) => "Keep typing",
            Kind::Command if appearance_row => "Apply",
            Kind::Command if matches!(item.target, Target::Action(Action::Shelf)) => "Open",
            Kind::Command if matches!(item.target, Target::Action(Action::ArchiveSpace)) => "Review",
            Kind::Command if matches!(item.target, Target::Action(Action::RenameSpace)) => "Rename",
            Kind::Command | Kind::Here => "Run command",
            Kind::Space => if current_space { "Show actions" } else { "Switch to Space" },
        });
        let it = item.clone();
        let title_el = ui_bar::result_title(l, item.title.clone(), selected, if danger && selected { tint } else { l.ink });
        let words = ui_bar::result_words(l, title_el, detail, selected);
        let mut r = ui_bar::result_row(s.theme.radius.bar)
            .role("option")
            .label(item.title.clone())
            .checked(selected)
            .cursor(Cursor::Pointer)
            .on_pointer_move_local(move |s: &mut State, ev: rune::PointerEvent, tx: &mut Tx| {
                let pos = [ev.window_x, ev.window_y];
                if s.bar.last_pointer != Some(pos) {
                    s.bar.last_pointer = Some(pos);
                    if s.bar.sel != i {
                        s.bar.sel = i;
                        tx.instant();
                    }
                }
            })
            .on_press(move |s: &mut State, tx: &mut rune::Tx| s.choose(Some(it.clone()), false, tx))
            .child(lead)
            .child(words);
        if !selected && let Some(verb) = destination {
            r = r.child(text(verb).font(l.font(11.5, 480.0)).color(l.muted).shrink_by(0.0));
        }
        if current && !selected {
            r = r.child(
                row()
                    .h(20.0)
                    .px(7.0)
                    .gap(4.0)
                    .center_y()
                    .radius(10.0)
                    .fill(l.wash(0.06))
                    .child(icon(&icons::CHECK, 11.0).color(l.muted))
                    .child(text("Current").font(l.font(11.0, 600.0)).color(l.muted)),
            );
        }
        if !keys.is_empty() {
            r = r.child(key_cap(l, &keys).key(result_keys_key(i).as_ref()).shrink_by(0.0));
        }
        if let Some(n) = number {
            r = r.shortcut_hint(format!("⌘{n}"));
            // The selected row says ↵ there instead.
            if !selected {
                r = r.child(ui_bar::row_number(l, n, lit));
            }
        }
        if selected {
            r = ui_bar::select_row(r, l, danger_tone);
            if can_tab {
                // Right opens this command or space's follow-up; clicking the cap does the same.
                let pill_label = if item.kind == Kind::Space { "Space options" } else { "Command options" };
                r = r.child(memo("mode-pill", (pill_label, look_key), || {
                    row()
                        .role("button")
                        .label(pill_label)
                        .shrink_by(0.0)
                        .gap(5.0)
                        .center_y()
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut State, tx: &mut rune::Tx| {
                            if s.enter_bar_scope() {
                                tx.instant();
                            }
                        })
                        .child(key_cap(l, "→"))
                        .child(text("Options").font(l.font(11.5, 450.0)).color(l.muted))
                }));
            }
            if current {
                r = r.child(icon(&icons::CHECK, 14.0).color(if l.dark { l.accent } else { l.ink.alpha(0.72) }));
            } else {
                if can_tab {
                    r = r.child(el().w(1.0).h(12.0).fill(bar_line(l)).shrink_by(0.0));
                }
                r = r.child(memo("row-action", (action, danger, show_verb, look_key, chord), || ui_bar::action_cue(l, action, danger_tone, show_verb, chord)));
            }
        }
        r
    })
}

#[allow(clippy::too_many_arguments)]
fn followup_row(s: &State, l: &Look, look_key: u64, item: &FollowupItem, i: usize, selected: bool, scope_tone: Option<ModeTone>, number: Option<usize>, held: Held, held_verb: Option<&'static str>) -> El {
    let danger_tone = item.danger.then(|| l.danger_tone());
    let tone = if item.danger {
        danger_tone
    } else if item.target == FollowupTarget::Cancel {
        None
    } else {
        scope_tone
    };
    let active_tint = tone.map_or(l.accent, |t| t.ink);
    let muted_or_active = if selected { active_tint } else { bar_icon_color(l) };
    let fav = match &item.target {
        FollowupTarget::SplitWithTab(id) => match s.icon(*id) {
            Some(px) => RowFav::Pixels(px, 18.0),
            None => RowFav::Icon(&icons::SPLIT, 17.0, muted_or_active),
        },
        FollowupTarget::SetFolderColour { color, .. } => {
            let sp = s.b.current();
            let hex = match color {
                Some(lointain_core::SpaceColor::Own(h)) => h.as_str(),
                Some(lointain_core::SpaceColor::Palette(i)) => s.theme.space_color(*i),
                None => sp.color(&s.theme),
            };
            RowFav::Swatch(crate::look::color(hex), 16.0)
        }
        FollowupTarget::Mod(m) => {
            if let Some(px) = crate::extensions::icon_for_command(s, m) {
                RowFav::Pixels(px, 18.0)
            } else if m.starts_with("ext:") {
                RowFav::Icon(&icons::PUZZLE, 17.0, muted_or_active)
            } else if let Some(c) = crate::appearance::swatch_color(s, m) {
                RowFav::Swatch(c, 16.0)
            } else if crate::appearance::glass_level(m).is_some() {
                let level = m.strip_prefix("look:glass:").unwrap_or("medium");
                RowFav::Icon(icons::for_glass(level), 16.0, muted_or_active)
            } else {
                RowFav::Icon(icons::for_kind(item.kind), 17.0, muted_or_active)
            }
        }
        FollowupTarget::PickSearch(SearchTarget::Site(name)) => {
            if let Some(px) = scope::site_host(name).and_then(|h| s.host_icons.get(h)) {
                RowFav::Pixels(px, 18.0)
            } else if let Some(px) = icons::site_pixels(name) {
                RowFav::Brand(px, 18.0)
            } else {
                RowFav::Icon(&icons::SEARCH, 17.0, muted_or_active)
            }
        }
        FollowupTarget::Search(_) => {
            let site_name = match s.bar.scope.as_ref() {
                Some(BarScope::SearchQuery { target: SearchTarget::Site(name) }) => *name,
                _ => s.config.search.name.as_str(),
            };
            match icons::site_pixels(site_name) {
                Some(px) => RowFav::Brand(px, 18.0),
                None => RowFav::Icon(icons::for_kind(item.kind), 17.0, muted_or_active),
            }
        }
        FollowupTarget::PickSearch(SearchTarget::Split) | FollowupTarget::SearchSplit(_) => RowFav::Icon(&icons::SPLIT, 17.0, muted_or_active),
        FollowupTarget::PickSearch(SearchTarget::Private) | FollowupTarget::SearchPrivate(_) => RowFav::Icon(&icons::MASK, 17.0, muted_or_active),
        FollowupTarget::Action(action) | FollowupTarget::FolderAction { action, .. } => RowFav::Icon(icons::for_action(*action), 17.0, muted_or_active),
        FollowupTarget::CreateFolder { kept: true, .. } => RowFav::Icon(&icons::BOOKMARK, 17.0, muted_or_active),
        FollowupTarget::CreateFolder { kept: false, .. } => RowFav::Icon(&icons::FOLDER_PLUS, 17.0, muted_or_active),
        FollowupTarget::ConfirmEndPrivate
        | FollowupTarget::ConfirmResetSettings
        | FollowupTarget::ResetAllShortcuts => {
            RowFav::Icon(&icons::TRASH, 17.0, if selected { active_tint } else { l.danger_tone().ink })
        }
        FollowupTarget::ArchiveSpace(_) | FollowupTarget::EnterScope(CommandScope::Shelf) => {
            RowFav::Icon(&icons::ARCHIVE, 16.0, muted_or_active)
        }
        FollowupTarget::Restore(ShelfId::Space(id)) => match s.b.archived_space(*id) {
            Some(arch) => RowFav::Swatch(crate::look::color(arch.color(&s.theme)), 11.0),
            None => RowFav::Icon(&icons::ARCHIVE, 16.0, muted_or_active),
        },
        FollowupTarget::Restore(ShelfId::Folder(_)) => RowFav::Icon(&icons::FOLDER, 17.0, muted_or_active),
        FollowupTarget::Restore(ShelfId::Tab(id)) => {
            let host = s.closed.iter().find(|c| c.id == *id).and_then(|c| lointain_core::url::host(&c.tab.url));
            match host.and_then(|h| s.host_icons.get(&h)) {
                Some(px) => RowFav::Pixels(px, 16.0),
                None => RowFav::Icon(&icons::GLOBE, 16.0, muted_or_active),
            }
        }
        FollowupTarget::EnterScope(CommandScope::Shortcuts | CommandScope::ShortcutEdit(_))
        | FollowupTarget::SetShortcut { .. } => RowFav::Icon(&icons::KEYBOARD, 17.0, muted_or_active),
        FollowupTarget::EnterScope(CommandScope::ResetSettings) => {
            RowFav::Icon(&icons::TRASH, 17.0, if selected { active_tint } else { l.danger_tone().ink })
        }
        FollowupTarget::EnterScope(CommandScope::Settings | CommandScope::SettingEdit(_))
        | FollowupTarget::SetConfig { .. } => RowFav::Icon(&icons::SETTINGS, 17.0, muted_or_active),
        FollowupTarget::SetSearchPreset { name, .. } => match icons::site_pixels(name) {
            Some(px) => RowFav::Brand(px, 18.0),
            None => RowFav::Icon(&icons::SEARCH, 17.0, muted_or_active),
        },
        FollowupTarget::Cancel => RowFav::Icon(&icons::BACK, 16.0, if selected { l.ink } else { l.muted }),
        FollowupTarget::Prompt if matches!(s.bar.scope, Some(BarScope::Command(CommandScope::Appearance))) => RowFav::Icon(&icons::PALETTE, 17.0, muted_or_active),
        FollowupTarget::Prompt if matches!(s.bar.scope, Some(BarScope::Command(CommandScope::NewTabInSplit))) => RowFav::Icon(&icons::SPLIT, 17.0, muted_or_active),
        FollowupTarget::CreateSpace(_) => RowFav::Icon(&icons::PLUS, 17.0, muted_or_active),
        FollowupTarget::RenameSpace { .. }
        | FollowupTarget::EnterScope(CommandScope::RenameSpace { .. }) => RowFav::Icon(&icons::PENCIL, 16.0, muted_or_active),
        FollowupTarget::Space(id) => {
            if matches!(s.bar.scope, Some(BarScope::Space(_))) {
                RowFav::Icon(&icons::CHEVRON_RIGHT, 16.0, muted_or_active)
            } else if let Some(sp) = s.b.space(*id) {
                RowFav::Swatch(crate::look::color(sp.color(&s.theme)), 12.0)
            } else {
                RowFav::Icon(icons::for_kind(item.kind), 17.0, muted_or_active)
            }
        }
        FollowupTarget::KeepCurrentInSpace(_) => RowFav::Icon(&icons::BOOKMARK, 16.0, muted_or_active),
        FollowupTarget::MoveActiveTabToSpace(_) => RowFav::Icon(&icons::ARROW_UP_RIGHT, 16.0, muted_or_active),
        FollowupTarget::SelectTab(id) => match s.icon(*id) {
            Some(px) => RowFav::Pixels(px, 16.0),
            None => match s.b.tab(*id) {
                Some(t) if !t.open => RowFav::Icon(&icons::BOOKMARK, 16.0, l.muted),
                Some(t) if lointain_core::url::is_history(&t.url) => RowFav::Icon(&icons::HISTORY, 16.0, muted_or_active),
                Some(t) if lointain_core::url::is_extensions(&t.url) => RowFav::Icon(&icons::PUZZLE, 16.0, muted_or_active),
                Some(t) if lointain_core::url::is_settings(&t.url) => RowFav::Icon(&icons::SETTINGS, 16.0, muted_or_active),
                _ => RowFav::Icon(&icons::GLOBE, 16.0, muted_or_active),
            },
        },
        _ => RowFav::Icon(icons::for_kind(item.kind), 17.0, muted_or_active),
    };
    let current = matches!(&item.target, FollowupTarget::Mod(m) if crate::appearance::is_active(s, m))
        || item.action_label == "Current";
    // Only what this row draws of the keys held, so the others are not rebuilt.
    let chord = held.return_keys().filter(|_| selected);
    let lit = held == Held::Command && number.is_some();
    let row_version = (
        look_key,
        i,
        (selected, item.danger, current, item.kind as u8, number),
        (chord, held_verb, lit),
        tone.map(tone_key),
        item.title.as_str(),
        item.subtitle.as_str(),
        item.action_label,
        item.badge,
        FollowupTargetHash(&item.target),
        fav.key(),
    );
    memo(followup_key(i).as_ref(), row_version, || {
        let tile = row().size(22.0, 22.0).shrink_by(0.0).center().child(fav.build(l));
        let it = item.clone();
        let mut text_col = col()
            .grow(1.0)
            .min_w(0.0)
            .gap(1.0)
            .child(text(item.title.clone()).font(l.font(14.0, if selected { 600.0 } else { 450.0 })).color(if item.danger && selected { danger_tone.unwrap().ink } else { l.ink }).truncate());
        if !item.subtitle.is_empty() {
            text_col = text_col.child(text(item.subtitle.clone()).font(l.font(12.0, 400.0)).color(bar_meta_color(l, selected)).truncate());
        }
        let mut r = row()
            .role("option")
            .label(item.title.clone())
            .checked(selected)
            .w_full()
            .h(ROW)
            .px(12.0)
            .gap(12.0)
            .center_y()
            .radius((s.theme.radius.bar - 6.0).max(4.0))
            .cursor(Cursor::Pointer)
            .on_pointer_move_local(move |s: &mut State, ev: rune::PointerEvent, tx: &mut Tx| {
                let pos = [ev.window_x, ev.window_y];
                if s.bar.last_pointer != Some(pos) {
                    s.bar.last_pointer = Some(pos);
                    if s.bar.sel != i {
                        s.bar.sel = i;
                        tx.instant();
                    }
                }
            })
            .on_press(move |s: &mut State, tx: &mut rune::Tx| s.choose_followup(Some(it.clone()), false, false, tx))
            .child(tile)
            .child(text_col);
        if current {
            r = r.child(
                row()
                    .h(20.0)
                    .px(7.0)
                    .gap(4.0)
                    .center_y()
                    .radius(10.0)
                    .fill(l.wash(0.06))
                    .child(icon(&icons::CHECK, 11.0).color(l.muted))
                    .child(text("Current").font(l.font(11.0, 600.0)).color(l.muted)),
            );
        } else if !selected && let Some(badge) = item.badge {
            r = r.child(text(badge).font(l.font(11.0, 500.0)).color(l.muted));
        }
        if selected {
            let action = held_verb.unwrap_or(item.action_label);
            let action_ink = if let Some(dt) = danger_tone { dt.ink } else { l.muted };
            r = r
                .fill(tone.map_or_else(|| selected_wash(l), |t| t.row_fill))
                .child(marker(l, tone.map_or(l.accent, |t| t.ink), ROW));
            if !current {
                r = r.child(memo("row-action", (action, item.danger, look_key, chord), || {
                    row()
                        .shrink_by(0.0)
                        .gap(8.0)
                        .center_y()
                        .child(text(action).font(l.font(12.0, if item.danger { 600.0 } else { 450.0 })).color(action_ink))
                        .child(return_cap(l, item.danger, chord))
                }));
            }
        }
        if let Some(n) = number {
            r = r.shortcut_hint(format!("⌘{n}"));
            if !selected {
                r = r.child(ui_bar::row_number(l, n, lit));
            }
        }
        if let FollowupTarget::Restore(id) = item.target {
            let which = match id {
                ShelfId::Space(a) => format!("space-{}", a.0),
                ShelfId::Folder(a) => format!("folder-{}", a.0),
                ShelfId::Tab(n) => format!("tab-{n}"),
            };
            r = r.child(
                IconButton::new(l, &icons::TRASH, format!("Delete {} permanently", item.title)).danger().press(move |s: &mut State, tx: &mut rune::Tx| {
                    ask_delete(s, id, tx);
                }).key(format!("shelf-delete-{which}")).help("Delete permanently…"),
            );
        }
        r
    })
}

/// Asks before deleting `id` from the shelf; Cancel returns to what was typed there.
fn ask_delete(s: &mut State, id: ShelfId, tx: &mut Tx) -> bool {
    let filter = s.bar.query.text.clone();
    s.open_delete_shelved_popup(id, Some(filter), None, tx)
}

/// ⌘⌫ or Delete on a row of the shelf: asks before deleting it for good.
fn delete_selected(s: &mut State, tx: &mut Tx) -> bool {
    if !matches!(s.bar.scope, Some(BarScope::Command(CommandScope::Shelf))) {
        return false;
    }
    let items = s.scope_items();
    match items.get(s.bar.sel.min(items.len().saturating_sub(1))).map(|it| it.target.clone()) {
        Some(FollowupTarget::Restore(id)) => ask_delete(s, id, tx),
        _ => false,
    }
}

// ---- Keys & focus -------------------------------------------------------------------------------

/// Tab and Shift-Tab cycle like Down and Up. At the end of the input, Right accepts
/// a completion or opens the selected follow-up. Escape goes back or closes the bar.
fn field_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if crate::bar_numbers::on_key(s, ev, tx) {
        tx.instant();
        return true;
    }
    let plain = !ev.mods.cmd && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.shift;
    let ctrl_only = ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt && !ev.mods.shift;
    let scoped = s.bar.scope.is_some();
    if ev.key != Key::Backspace {
        s.bar.pop_swallow_repeat = false;
    }
    let direction = match &ev.key {
        Key::Down => Some(true),
        Key::Up => Some(false),
        Key::Tab if !ev.mods.cmd && !ev.mods.alt && !ev.mods.ctrl => Some(!ev.mods.shift),
        Key::Text(c) if ctrl_only && c == "n" => Some(true),
        Key::Text(c) if ctrl_only && c == "p" => Some(false),
        _ => None,
    };
    if let Some(forward) = direction {
        let n = if scoped { s.scope_items().len() } else { s.results().len() };
        if n == 0 {
            s.bar.sel = 0;
        } else {
            s.bar.sel = step_sel(s, forward, ev.key == Key::Tab, n);
            let prefix = if scoped { "followup" } else { "result" };
            tx.scroll_into_view(format!("{prefix}-{}", s.bar.sel));
        }
        tx.instant();
        return true;
    }
    if plain && matches!(ev.key, Key::Left | Key::Right) && s.bar.query.text.is_empty() && !scoped
        && let Some(to) = beside_here(s, ev.key == Key::Right)
    {
        s.bar.sel = to;
        tx.instant();
        return true;
    }
    match ev.key {
        Key::Right if plain => {
            let q = &s.bar.query;
            if q.anchor != q.focus || q.focus != q.text.len() || q.preedit().is_some() {
                return false;
            }
            if scoped {
                let items = s.scope_items();
                let pick = items.get(s.bar.sel.min(items.len().saturating_sub(1))).cloned();
                match (s.bar.scope.as_ref(), pick.map(|p| p.target)) {
                    (Some(BarScope::SearchPicker), Some(FollowupTarget::PickSearch(target))) => {
                        s.enter_search_query_edit(target);
                        tx.instant();
                    }
                    (_, Some(FollowupTarget::EnterScope(next_cmd))) => {
                        s.enter_command_scope(next_cmd);
                        tx.instant();
                    }
                    _ => {}
                }
                return true;
            }
            if s.bar.sel == 0
                && let Some(comp) = s.inline_completion()
            {
                accept_completion(s, &comp.host);
            } else if !s.enter_bar_scope() {
                return false;
            }
        }
        Key::Delete if plain => {
            if delete_selected(s, tx) {
                tx.instant();
                return true;
            }
            return false;
        }
        Key::Backspace if ev.mods.cmd && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.shift => {
            if delete_selected(s, tx) {
                tx.instant();
                return true;
            }
            return false;
        }
        Key::Backspace if plain => {
            if scoped {
                if s.bar.query.text.is_empty() && s.pop_bar_scope() {
                    if s.bar.scope.is_some() {
                        tx.scroll_into_view(format!("followup-{}", s.bar.sel));
                    }
                    tx.instant();
                    return true;
                }
                return false;
            }
            // Swallow held-Backspace auto-repeats right after popping a scope until key release or
            // a fresh non-repeat tap, so holding Backspace never eats the restored unscoped query.
            if s.bar.pop_swallow_repeat {
                if tx.key_repeat() {
                    return true;
                }
                s.bar.pop_swallow_repeat = false;
            }
            if s.bar.sel != 0 || s.inline_completion().is_none() {
                return false;
            }
            s.bar.completion_dismissed = true;
            s.bar.sel = 0;
        }
        Key::Enter => {
            if s.bar.query.preedit().is_some() {
                return false;
            }
            // ⌥↵ hands the words to the person's agent, and is never ↵ by another name: where
            // there is nothing to hand over it does nothing. With the feature off it is ↵.
            if ev.mods.alt && s.config.agents.ask {
                // ⇧ is for a task to do next: with the agent free there is no next.
                let next = ev.mods.shift && busy_here(s);
                if !ev.mods.cmd && !ev.mods.ctrl && ev.mods.shift == next && !tx.key_repeat() {
                    crate::agent_task::ask_from_bar(s, next, tx);
                }
                return true;
            }
            if scoped {
                let items = s.scope_items();
                let n = items.len();
                let pick = items.get(s.bar.sel.min(n.saturating_sub(1))).cloned();
                s.choose_followup(pick, ev.mods.cmd, ev.mods.cmd && ev.mods.shift, tx);
                return true;
            }
            let items = s.results();
            let pick = s.picked(&items).map(|i| items[i].clone());
            if pick.is_none() && !items.is_empty() {
                return true;
            }
            if ev.mods.cmd && ev.mods.shift {
                s.choose_private(pick, tx);
            } else {
                s.choose(pick, ev.mods.cmd, tx);
            }
            return true;
        }
        Key::Escape => {
            if s.bar.query.preedit().is_some() {
                return false;
            }
            if s.bar.from_space_header && matches!(s.bar.scope, Some(BarScope::Command(CommandScope::Spaces))) {
                s.close_space_picker(tx);
                return true;
            }
            if scoped && s.pop_bar_scope() {
                let prefix = if s.bar.scope.is_some() { "followup" } else { "result" };
                tx.scroll_into_view(format!("{prefix}-{}", s.bar.sel));
                tx.instant();
                return true;
            }
            s.close_bar(tx);
            return true;
        }
        _ => {
            if let Some(id) = crate::chord_of(ev).and_then(|c| s.keymap.lookup(&c).map(str::to_string)) {
                match id.as_str() {
                    // The bar's own key (⌘T, or whatever keys.toml gives it) closes it again;
                    // ignore key-repeat so holding ⌘T does not flicker open/closed.
                    "bar.open" => {
                        if !tx.key_repeat() {
                            s.close_bar(tx);
                        }
                        return true;
                    }
                    "bar.edit" => {
                        if !tx.key_repeat() {
                            if s.bar.mode == BarMode::Edit {
                                let len = s.bar.query.text.len();
                                s.bar.query.set_selection(0, len);
                                tx.instant();
                            } else {
                                s.open_bar(BarMode::Edit, tx);
                            }
                        }
                        return true;
                    }
                    "sidebar.focus" => {
                        if !tx.key_repeat() {
                            s.close_bar(tx);
                            crate::sidebar_keys::toggle(s, tx);
                        }
                        return true;
                    }
                    "find.open" => {
                        if !tx.key_repeat() {
                            if s.settings_active() || s.history_active() {
                                s.close_bar(tx);
                                s.shortcut("find.open", tx);
                            } else {
                                crate::find::open(s, tx);
                            }
                        }
                        return true;
                    }
                    _ => {}
                }
            }
            return false;
        }
    }
    tx.instant();
    true
}

/// Where the buttons for this tab are among the results, on an empty bar.
fn here_range(s: &State) -> std::ops::Range<usize> {
    if s.bar.scope.is_some() || !s.bar.query.text.trim().is_empty() {
        return 0..0;
    }
    let items = s.results();
    let first = items.iter().position(|it| it.kind == Kind::Here).unwrap_or(0);
    first..first + items.iter().filter(|it| it.kind == Kind::Here).count()
}

/// The selection one step down or up of `n` results. The buttons for this tab are one line: the
/// arrows step over it, and Tab walks along it.
fn step_sel(s: &State, forward: bool, tab: bool, n: usize) -> usize {
    let here = here_range(s);
    if s.bar.sel >= n && here.len() == n {
        return 0;
    }
    let sel = s.bar.sel.min(n - 1);
    if !tab && here.contains(&sel) {
        return if forward { here.end % n } else { (here.start + n - 1) % n };
    }
    let to = if forward { (sel + 1) % n } else { (sel + n - 1) % n };
    if !tab && here.contains(&to) { here.start } else { to }
}

/// The button beside the selected one, if one is selected: the ends hold.
fn beside_here(s: &State, right: bool) -> Option<usize> {
    let here = here_range(s);
    here.contains(&s.bar.sel).then(|| if right { (s.bar.sel + 1).min(here.end - 1) } else { s.bar.sel.saturating_sub(1).max(here.start) })
}

fn accept_completion(s: &mut State, host: &str) {
    let mut q = rune::TextEdit::new(host);
    q.focused = true;
    s.bar.query = q;
    s.bar.last_len = host.len();
    s.bar.completion_dismissed = false;
    s.bar.sel = 0;
    crate::suggest::sync(s);
}

/// Keys that reach the bar window outside the field.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !s.bar.open && s.confirm.is_some() {
        return crate::confirm::on_key(s, ev, tx);
    }
    if !s.bar.open && s.switcher.is_active() {
        return crate::switcher::on_key(s, ev, tx);
    }
    if !s.bar.open && s.tab_menu.is_some() {
        return crate::tab_menu::on_key(s, ev, tx);
    }
    if !s.bar.open && s.page_menu.is_some() {
        return crate::page_menu::on_key(s, ev, tx);
    }
    if !s.bar.open {
        return crate::on_key(s, ev, tx);
    }
    if s.bar.mode == BarMode::Find {
        return crate::find::field_key(s, ev, tx);
    }
    if s.bar.mode == BarMode::Agent {
        return crate::agent_pill::on_key(s, ev, tx);
    }
    field_key(s, ev, tx)
}

/// The bar window gained or lost focus. Losing it is settled in [`settle_focus`], a moment later.
pub fn on_focus(s: &mut State, focused: bool, tx: &mut Tx) {
    if !s.bar.open && s.switcher.is_visible() {
        crate::switcher::on_focus(s, focused, tx);
        return;
    }
    if !s.bar.open && s.tab_menu.is_some() {
        crate::tab_menu::on_focus(s, focused, tx);
        return;
    }
    if !s.bar.open && s.page_menu.is_some() {
        crate::page_menu::on_focus(s, focused, tx);
        return;
    }
    if std::env::var_os("LOINTAIN_DEBUG").is_some() {
        eprintln!("[bar] focus={focused} open={} app_active={}", s.bar.open, s.engine.app_active());
    }
    if focused {
        s.bar.blurred = None;
    } else if s.bar.open && !crate::poke::keeps_bar() {
        s.bar.blurred = Some(f64::NAN);
        tx.wake_after(BLUR_GRACE);
    }
}

const BLUR_GRACE: std::time::Duration = std::time::Duration::from_millis(60);

/// A moment after the bar lost focus: take it back if Lointain is still the active app (Chromium
/// took it for a loading page), close the bar if the person went to another app.
pub fn settle_focus(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let Some(at) = s.bar.blurred else { return false };
    if at.is_nan() {
        s.bar.blurred = Some(clock);
        tx.wake_after(BLUR_GRACE);
        return false;
    }
    let waited = clock - at;
    if waited < BLUR_GRACE.as_secs_f64() {
        tx.wake_after(BLUR_GRACE - std::time::Duration::from_secs_f64(waited.max(0.0)));
        return false;
    }
    s.bar.blurred = None;
    if !s.bar.open {
        return false;
    }
    let active = s.engine.app_active();
    if std::env::var_os("LOINTAIN_DEBUG").is_some() {
        eprintln!("[bar] settle app_active={active} -> {}", if active { "refocus" } else { "close" });
    }
    if active {
        crate::sync_bar_overlay(s, Some(clock), true, tx);
    } else {
        s.close_bar(tx);
    }
    true
}

/// Keeps `Host::BarCardRect` in sync with the open command bar card or Find pill (zero host calls
/// on idle frames), so scroll events outside the card pass through to Chromium.
pub fn sync_card_rect(s: &mut State) {
    if s.bar_window.is_none() {
        return;
    }
    let want = s.bar.open.then(|| s.bar.card_rect.map(|r| r.map(f64::from))).flatten();
    if want != s.bar.sent_card_rect {
        s.bar.sent_card_rect = want;
        s.engine.host(lointain_engine::seam::Host::BarCardRect(want)); // sweep: allow, needs the bar's own window (bar_window), which a headless run has none of
    }
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    /// What has the keys once the bar is open: the field, so typing needs no click first.
    fn focused_after_open(mode: BarMode) -> Option<String> {
        let mut rt = Runtime::new(State::demo(), view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.update(move |s, tx| s.open_bar(mode, tx));
        rt.frame(1.0);
        rt.elements().into_iter().find(|e| e.focused).map(|e| e.path)
    }

    #[test]
    fn the_bar_takes_the_keys_as_it_opens() {
        for mode in [BarMode::NewTab, BarMode::Edit, BarMode::Find] {
            let f = focused_after_open(mode);
            assert!(f.as_deref().is_some_and(|p| p.contains(INPUT)), "{mode:?}: focus on {f:?}");
        }
    }

    fn press(rt: &mut Runtime<State>, key: Key) {
        rt.key(KeyEvent { key, mods: rune::Mods::default() });
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn tab_cycles_both_ways_in_root_and_scoped_results() {
        let mut rt = bar_with_github_history();
        for scope in [None, Some(BarScope::SearchPicker)] {
            if scope.is_some() {
                press(&mut rt, Key::Right);
            }
            let n = if scope.is_some() { rt.state.scope_items().len() } else { rt.state.results().len() };
            assert!(n > 1);
            let first = rt.state.bar.sel;
            assert_eq!(first, if scope.is_some() { 0 } else { rt.state.first_sel() });
            rt.key(KeyEvent { key: Key::Tab, mods: rune::Mods { shift: true, ..Default::default() } });
            rt.frame(0.016);
            assert_eq!(rt.state.bar.sel, (first + n - 1) % n);
            press(&mut rt, Key::Tab);
            assert_eq!(rt.state.bar.sel, first);
            assert_eq!(rt.state.bar.scope, scope);
            assert!(rt.state.bar.query.text.is_empty());
        }
    }

    #[test]
    fn keyboard_navigation_returns_to_the_selected_search_engine() {
        let mut rt = bar_with_github_history();
        let ctrl = rune::Mods { ctrl: true, ..Default::default() };
        press(&mut rt, Key::Right);
        rt.key(KeyEvent { key: Key::Text("n".into()), mods: ctrl });
        rt.frame(0.016);
        assert_eq!(rt.state.bar.sel, 1);
        press(&mut rt, Key::Right);
        assert!(matches!(rt.state.bar.scope, Some(BarScope::SearchQuery { .. })));
        type_text(&mut rt, "rust");
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.bar.scope, Some(BarScope::SearchPicker));
        assert_eq!(rt.state.bar.sel, 1);
        rt.key(KeyEvent { key: Key::Text("p".into()), mods: ctrl });
        rt.frame(0.016);
        assert_eq!(rt.state.bar.sel, 0);
        press(&mut rt, Key::Escape);
        assert!(rt.state.bar.open);
        assert_eq!(rt.state.bar.scope, None);
        assert_eq!(rt.state.bar.query.text, "rust");
    }

    fn bar_with_github_history() -> Runtime<State> {
        let mut s = State::demo();
        for i in 0..6 {
            lointain_core::session::visit(&mut s.history, "https://github.com/anomalyco/rune", "rune", 20 + i, 1000);
        }
        let mut rt = Runtime::new(s, view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0);
        rt
    }

    #[test]
    fn inline_completion_accepts_on_right_cycles_on_tab_and_dismisses_on_backspace() {
        let mut rt = bar_with_github_history();
        press(&mut rt, Key::Text("g".into()));
        press(&mut rt, Key::Text("i".into()));
        assert_eq!(rt.state.bar.query.text, "gi");
        assert_eq!(rt.state.inline_completion().map(|c| c.suffix), Some("thub.com".into()));
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("bar-completion")));

        // First Backspace removes the completion without removing 'i'.
        press(&mut rt, Key::Backspace);
        assert_eq!(rt.state.bar.query.text, "gi");
        assert_eq!(rt.state.inline_completion(), None);
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("bar-completion")));

        // Second Backspace removes the typed letter 'i' and keeps completion dismissed.
        press(&mut rt, Key::Backspace);
        assert_eq!(rt.state.bar.query.text, "g");
        assert_eq!(rt.state.inline_completion(), None);

        // Typing forward again restores inline completion.
        press(&mut rt, Key::Text("i".into()));
        assert_eq!(rt.state.bar.query.text, "gi");
        assert_eq!(rt.state.inline_completion().map(|c| c.host), Some("github.com".into()));

        // Right arrow accepts the completion.
        press(&mut rt, Key::Right);
        assert_eq!(rt.state.bar.query.text, "github.com");
        assert_eq!(rt.state.inline_completion(), None);

        // Tab cycles without accepting the completion or editing the input.
        let mut rt2 = bar_with_github_history();
        press(&mut rt2, Key::Text("g".into()));
        press(&mut rt2, Key::Text("i".into()));
        assert_eq!(rt2.state.inline_completion().map(|c| c.host), Some("github.com".into()));
        press(&mut rt2, Key::Tab);
        assert_eq!(rt2.state.bar.query.text, "gi");
        assert_eq!(rt2.state.bar.sel, 1);

        // Pressing Enter directly while inline completion is shown opens the completed URL.
        let mut rt3 = bar_with_github_history();
        press(&mut rt3, Key::Text("g".into()));
        press(&mut rt3, Key::Text("i".into()));
        press(&mut rt3, Key::Enter);
        assert!(!rt3.state.bar.open);
        assert_eq!(rt3.state.b.active_tab().map(|t| t.url.as_str()), Some("https://github.com"));
    }

    #[test]
    fn inline_completion_never_triggers_with_space_or_while_row_down() {
        let mut rt = bar_with_github_history();
        press(&mut rt, Key::Text("g".into()));
        press(&mut rt, Key::Text("i".into()));
        assert!(rt.state.inline_completion().is_some());

        // The completed host is followed by web search, then the matching open tab.
        let before = rt.state.results();
        assert_eq!(before[1].kind, lointain_core::commands::Kind::Search);
        press(&mut rt, Key::Down);
        assert_eq!(rt.state.bar.sel, 1);
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("bar-completion")));
        assert_eq!(rt.state.results()[1].target, before[1].target);
        press(&mut rt, Key::Enter);
        assert!(rt.state.b.active_tab().unwrap().url.starts_with("https://duckduckgo.com/?q=gi"));

        // Typing a space turns off inline completion.
        let mut rt2 = bar_with_github_history();
        press(&mut rt2, Key::Text("g".into()));
        press(&mut rt2, Key::Text("i".into()));
        press(&mut rt2, Key::Text(" ".into()));
        assert_eq!(rt2.state.inline_completion(), None);
    }

    fn type_text(rt: &mut Runtime<State>, s: &str) {
        for c in s.chars() {
            press(rt, Key::Text(c.to_string()));
        }
    }

    #[test]
    fn right_on_empty_bar_opens_search_picker_and_typed_search_has_no_pill_or_scope() {
        let mut rt = bar_with_github_history();

        // 1. Typing a plain search query stays quiet: a bare glyph, no stripe, no pill; the rows sit
        //    under their section heading with a count on the right; Right opens no search follow-up.
        type_text(&mut rt, "rust async");
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("mode-stripe")), "no mode stripe");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("mode-glyph")));
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("section-Top hit")), "no redundant Top hit heading above row 0");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("bar-count")), "result count in the header");
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("mode-pill")), "no pill when typing a plain search");
        press(&mut rt, Key::Right);
        assert_eq!(rt.state.bar.scope, None, "Right on typed search does not enter a search scope");

        // 2. Empty bar + Right opens SearchPicker; Backspace or Escape pops back to empty bar.
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Right);
        assert_eq!(rt.state.bar.scope, Some(BarScope::SearchPicker));
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("scope-chip")));
        press(&mut rt, Key::Backspace);
        assert_eq!(rt.state.bar.scope, None);
        assert!(rt.state.bar.open);

        // 3. Empty bar -> Right -> "wiki" -> Enter locks Wikipedia chip; Backspace pops to SearchPicker;
        //    Escape pops to unscoped; second Escape closes.
        press(&mut rt, Key::Right);
        type_text(&mut rt, "wiki");
        assert_eq!(rt.state.scope_items()[0].title, "Wikipedia");
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.bar.scope, Some(BarScope::SearchQuery { target: SearchTarget::Site("Wikipedia") }));
        assert_eq!(rt.state.bar.query.text, "");
        assert!(rt.state.bar.open);
        // Enter on empty SearchQuery stays open instead of launching an empty search.
        press(&mut rt, Key::Enter);
        assert!(rt.state.bar.open);
        // Backspace on empty SearchQuery pops back to SearchPicker.
        press(&mut rt, Key::Backspace);
        assert_eq!(rt.state.bar.scope, Some(BarScope::SearchPicker));
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.bar.scope, None);
        assert!(rt.state.bar.open);
        press(&mut rt, Key::Escape);
        assert!(!rt.state.bar.open);

        // 4. Full flow: Empty bar -> Right -> "wiki" -> Enter -> type "hello" -> Esc preserves "hello"
        //    AND keeps Wikipedia highlighted (never silently switches to Google) -> type "goog" ->
        //    Enter runs Google search immediately in ONE keystroke (matching the "Search" label)!
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Right);
        type_text(&mut rt, "wiki");
        press(&mut rt, Key::Enter);
        type_text(&mut rt, "hello");
        press(&mut rt, Key::Escape);
        assert_eq!(rt.state.bar.scope, Some(BarScope::SearchPicker));
        assert_eq!(rt.state.scope_items()[rt.state.bar.sel].title, "Wikipedia", "Esc keeps prior engine highlighted");
        type_text(&mut rt, "goog");
        assert_eq!(rt.state.scope_items()[0].action_label, "Search", "carried query marks picker rows ready to Search");
        press(&mut rt, Key::Enter);
        assert!(!rt.state.bar.open);
        assert_eq!(rt.state.b.active_tab().unwrap().url, "https://www.google.com/search?q=hello");

        // 5. Typing "rust" in SearchPicker searches directly (never hijacked by "Search privately").
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Right);
        type_text(&mut rt, "rust");
        press(&mut rt, Key::Enter);
        assert!(!rt.state.bar.open);
        assert_eq!(rt.state.b.active_tab().unwrap().url, "https://duckduckgo.com/?q=rust");
    }

    #[test]
    fn round1_regressions_delete_no_hold_backspace_hex_prompt_narrow_scroll_and_split() {
        // 1. Typing into the dialog cannot select permanent deletion.
        let mut rt = bar_with_github_history();
        let before_spaces = rt.state.b.spaces.len();
        type_text(&mut rt, "delete this space");
        press(&mut rt, Key::Enter);
        assert!(rt.state.confirm.is_some());
        type_text(&mut rt, "no");
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.b.spaces.len(), before_spaces, "typing 'no' + Enter must NOT delete the space");

        // 2. Holding Backspace through a scoped input pops back to exact prior query without eating it.
        let mut rt2 = bar_with_github_history();
        type_text(&mut rt2, "new space");
        press(&mut rt2, Key::Right);
        type_text(&mut rt2, "ab");
        press(&mut rt2, Key::Backspace);
        for _ in 0..5 {
            rt2.repeat_key(KeyEvent { key: Key::Backspace, mods: rune::Mods::default() });
            rt2.frame(1.0 / 60.0);
        }
        assert_eq!(rt2.state.bar.scope, None);
        assert_eq!(rt2.state.bar.query.text, "new space", "held Backspace must not eat restored query");

        // 3. Incomplete "#12" hex hint in Colour & transparency stays open on Enter.
        let mut rt3 = bar_with_github_history();
        type_text(&mut rt3, "colour");
        press(&mut rt3, Key::Right);
        type_text(&mut rt3, "#12");
        press(&mut rt3, Key::Enter);
        assert!(rt3.state.bar.open && rt3.state.bar.scope == Some(BarScope::Command(CommandScope::Appearance)));
        assert_eq!(rt3.state.bar.query.text, "#12");

        // 4. New tab in split is a real reversible scope chip (Esc restores prior query).
        let mut rt4 = bar_with_github_history();
        type_text(&mut rt4, "new tab in split");
        press(&mut rt4, Key::Right);
        assert_eq!(rt4.state.bar.scope, Some(BarScope::Command(CommandScope::NewTabInSplit)));
        press(&mut rt4, Key::Escape);
        assert!(rt4.state.bar.open && rt4.state.bar.scope.is_none());
        assert_eq!(rt4.state.bar.query.text, "new tab in split");

        // 5. At 720x480, arrowing down to row 9 (Transparency: High) scrolls it into bar-list's rect.
        let mut s = State::demo();
        s.slot = Some([252.0, 12.0, 456.0, 456.0]);
        let mut rt5 = Runtime::new(s, view, (720.0, 480.0), Env::new(true, 1.0));
        rt5.frame(0.0);
        rt5.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt5.frame(1.0);
        type_text(&mut rt5, "colour");
        press(&mut rt5, Key::Right);
        for _ in 0..9 {
            press(&mut rt5, Key::Down);
        }
        rt5.frame(1.0 / 60.0);
        let elems = rt5.elements();
        let list_r = elems.iter().find(|e| e.key.as_deref() == Some("bar-list")).unwrap().rect;
        let row9_r = elems.iter().find(|e| e.key.as_deref() == Some("followup-9")).unwrap().rect;
        assert!(row9_r[1] >= list_r[1] - 1.0 && row9_r[1] + row9_r[3] <= list_r[1] + list_r[3] + 1.0,
            "selected row 9 must be scrolled inside bar-list at 720x480: row9={row9_r:?} list={list_r:?}");
    }

    #[test]
    fn long_input_stays_inside_bar_and_never_pushes_back_button_off_card() {
        let long = "a very long search query or space name that must scroll cleanly inside the command bar without overflowing";

        // 1. Scoped SearchQuery with long text: input stays between chip and Back; Back stays inside bar.
        let mut rt = bar_with_github_history();
        press(&mut rt, Key::Right);
        press(&mut rt, Key::Enter);
        type_text(&mut rt, long);
        let elems = rt.elements();
        let bar_r = elems.iter().find(|e| e.key.as_deref() == Some("bar")).unwrap().rect;
        let chip_r = elems.iter().find(|e| e.key.as_deref() == Some("scope-chip")).unwrap().rect;
        let input_r = elems.iter().find(|e| e.key.as_deref() == Some(INPUT)).unwrap().rect;
        let back_r = elems.iter().find(|e| e.key.as_deref() == Some("scope-back")).unwrap().rect;
        assert!(back_r[0] + back_r[2] <= bar_r[0] + bar_r[2] - 16.0, "Back stays inside bar right padding: back={back_r:?} bar={bar_r:?}");
        assert!(input_r[0] >= chip_r[0] + chip_r[2], "input starts after chip: input={input_r:?} chip={chip_r:?}");
        assert!(input_r[0] + input_r[2] <= back_r[0], "input ends before Back: input={input_r:?} back={back_r:?}");

        // 2. Unscoped plain bar with long text: input stays inside bar's 18pt horizontal padding.
        let mut rt2 = bar_with_github_history();
        type_text(&mut rt2, long);
        let elems2 = rt2.elements();
        let bar_r2 = elems2.iter().find(|e| e.key.as_deref() == Some("bar")).unwrap().rect;
        let glyph_r2 = elems2.iter().find(|e| e.key.as_deref() == Some("mode-glyph")).unwrap().rect;
        let input_r2 = elems2.iter().find(|e| e.key.as_deref() == Some(INPUT)).unwrap().rect;
        assert!(input_r2[0] >= glyph_r2[0] + glyph_r2[2], "unscoped input starts after glyph");
        assert!(input_r2[0] + input_r2[2] <= bar_r2[0] + bar_r2[2] - 16.0, "unscoped input respects right padding: input={input_r2:?} bar={bar_r2:?}");

        // 3. Narrow 720x480 window with a long scoped command chip ("Colour & transparency"):
        //    everything stays inside the window with zero clipping.
        let mut s = State::demo();
        s.slot = Some([252.0, 12.0, 456.0, 456.0]);
        let mut rt3 = Runtime::new(s, view, (720.0, 480.0), Env::new(true, 1.0));
        rt3.frame(0.0);
        rt3.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt3.frame(1.0);
        type_text(&mut rt3, "colour");
        press(&mut rt3, Key::Right);
        type_text(&mut rt3, long);
        let elems3 = rt3.elements();
        let bar_r3 = elems3.iter().find(|e| e.key.as_deref() == Some("bar")).unwrap().rect;
        let back_r3 = elems3.iter().find(|e| e.key.as_deref() == Some("scope-back")).unwrap().rect;
        assert!(bar_r3[0] >= 0.0 && bar_r3[0] + bar_r3[2] <= 720.0, "bar fits inside 720px window: {bar_r3:?}");
        assert!(back_r3[0] + back_r3[2] <= bar_r3[0] + bar_r3[2] - 16.0, "Back stays inside narrow bar: {back_r3:?} vs {bar_r3:?}");
    }

    #[test]
    fn right_on_commands_runs_tailored_followups_and_clickable_mode_pill() {
        // 1. New space: Right -> type "Design" -> Enter creates a space named "Design".
        let mut rt = bar_with_github_history();
        type_text(&mut rt, "new space");
        press(&mut rt, Key::Right);
        assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::NewSpace)));
        type_text(&mut rt, "Design");
        press(&mut rt, Key::Enter);
        assert!(!rt.state.bar.open);
        assert_eq!(rt.state.b.current().name, "Design");

        // 2. Colour & transparency: Right -> all 11 items (7 swatches + 4 glass) + live preview.
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "colour");
        // Clicking the mode-pill also enters the scope.
        rt.click("mode-pill");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::Appearance)));
        let rows = rt.state.scope_items();
        assert_eq!(rows.len(), 11, "7 swatches + 4 transparency levels all reachable");
        assert_eq!(rows[0].title, "Grey");
        assert_eq!(rows[1].title, "Blue");
        assert!(rows.iter().any(|r| r.title == "High"));
        press(&mut rt, Key::Down); // Blue
        press(&mut rt, Key::Down); // Pink
        press(&mut rt, Key::Down); // Green
        assert_eq!(crate::appearance::preview_colour(&rt.state).as_deref(), Some(rt.state.theme.space_color(2)));
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.b.current().hue, 2);

        // 3. Delete opens a dialog with Cancel focused.
        let before_spaces = rt.state.b.spaces.len();
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "delete this space");
        press(&mut rt, Key::Enter);
        assert!(!rt.state.bar.open);
        assert!(matches!(rt.state.confirm, Some(crate::confirm::SpaceConfirm::DeleteSpace { .. })));
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.b.spaces.len(), before_spaces, "Cancel leaves space intact");
        assert!(rt.state.confirm.is_none());
    }

    #[test]
    fn round2_regressions_right_on_selected_row_zoom_chip_and_single_step_commands() {
        // 1. F1: Arrowing down to a follow-up command below row 0 and pressing Right enters that scope.
        let mut rt = bar_with_github_history();
        type_text(&mut rt, "new");
        let items = rt.state.results();
        let idx = items
            .iter()
            .position(|it| matches!(it.target, Target::Action(Action::NewSpace)))
            .expect("New space appears in results for 'new'");
        assert!(idx > 0, "New space should sit below row 0 for 'new': {items:?}");
        for _ in 0..idx {
            press(&mut rt, Key::Down);
        }
        assert_eq!(rt.state.bar.sel, idx);
        press(&mut rt, Key::Right);
        assert_eq!(
            rt.state.bar.scope,
            Some(BarScope::Command(CommandScope::NewSpace)),
            "Tab enters scope for the highlighted row, not only row 0"
        );

        // 2. F4: One-step command ("reload") has no Right follow-up.
        let mut rt2 = bar_with_github_history();
        type_text(&mut rt2, "reload");
        press(&mut rt2, Key::Right);
        assert_eq!(rt2.state.bar.scope, None, "one-step command does not enter a dead scope");

        // 3. Round 3 F1: Split search step hides ⇧⌘↵ private hint; Google engine step shows it.
        let mut rt3 = bar_with_github_history();
        press(&mut rt3, Key::Right);
        type_text(&mut rt3, "split");
        press(&mut rt3, Key::Enter);
        type_text(&mut rt3, "cats");
        let split_texts: Vec<String> = rt3.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(!split_texts.iter().any(|t| t == "⇧⌘↵"), "Split search step hides ⇧⌘↵ private hint: {split_texts:?}");

        let mut rt3b = bar_with_github_history();
        press(&mut rt3b, Key::Right);
        press(&mut rt3b, Key::Enter); // Google
        type_text(&mut rt3b, "cats");
        let google_texts: Vec<String> = rt3b.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(google_texts.iter().any(|t| t == "⇧⌘↵"), "Google search step shows ⇧⌘↵ private hint: {google_texts:?}");

        // 4. Round 3 F2: Held Backspace repeats never wipe restored query; release + fresh tap deletes immediately.
        let mut rt4 = bar_with_github_history();
        type_text(&mut rt4, "new space");
        press(&mut rt4, Key::Right);
        type_text(&mut rt4, "ab");
        // First press deletes 'b', repeats delete 'a', pop scope, then 20 more repeats must all be swallowed.
        press(&mut rt4, Key::Backspace);
        for _ in 0..22 {
            rt4.repeat_key(KeyEvent { key: Key::Backspace, mods: rune::Mods::default() });
            rt4.frame(1.0 / 60.0);
        }
        assert_eq!(rt4.state.bar.scope, None);
        assert_eq!(rt4.state.bar.query.text, "new space", "held Backspace repeats must leave restored query intact");
        rt4.key_up(KeyEvent { key: Key::Backspace, mods: rune::Mods::default() });
        press(&mut rt4, Key::Backspace);
        assert_eq!(rt4.state.bar.query.text, "new spac", "deliberate tap after release deletes immediately");

        // 5. Round 3 F6: Empty bar in an empty space (0 tabs) stays Neutral (no Command pill/stripe).
        let mut s_empty = State::demo();
        let ids: Vec<_> = s_empty.b.current().ordered().collect();
        for id in ids {
            let _ = s_empty.b.close_tab(id);
        }
        let mut rt5 = Runtime::new(s_empty, view, (1320.0, 860.0), Env::new(true, 1.0));
        rt5.frame(0.0);
        rt5.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt5.frame(1.0);
        let empty_keys: Vec<String> = rt5.elements().into_iter().filter_map(|e| e.key).collect();
        assert!(!empty_keys.iter().any(|k| k == "mode-pill" || k == "mode-stripe"),
            "empty bar in empty space stays neutral: {empty_keys:?}");

        // 6. Round 3 F7: At 720x480 all 6 SearchPicker rows fit without clipping.
        let mut s_short = State::demo();
        s_short.slot = Some([252.0, 12.0, 456.0, 456.0]);
        let mut rt6 = Runtime::new(s_short, view, (720.0, 480.0), Env::new(true, 1.0));
        rt6.frame(0.0);
        rt6.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt6.frame(1.0);
        press(&mut rt6, Key::Right);
        let elems6 = rt6.elements();
        let list6 = elems6.iter().find(|e| e.key.as_deref() == Some("bar-list")).unwrap().rect;
        let last6 = elems6.iter().find(|e| e.key.as_deref() == Some("followup-5")).unwrap().rect;
        assert!(last6[1] + last6[3] <= list6[1] + list6[3] + 1.0,
            "all 6 SearchPicker rows fit inside bar-list at 720x480: last={last6:?} list={list6:?}");

        // 7. Round 3 F8: Resting motionless pointer on row 2 does not steal selection when Right opens SearchPicker.
        let mut rt7 = bar_with_github_history();
        let r2 = rt7.elements().into_iter().find(|e| e.key.as_deref() == Some("result-2")).unwrap().rect;
        rt7.pointer_move(r2[0] + 20.0, r2[1] + 10.0);
        rt7.frame(1.0 / 60.0);
        // Return selection to the first row via keyboard while leaving pointer resting on row 2, then press Right.
        rt7.state.bar.sel = rt7.state.first_sel();
        rt7.frame(1.0 / 60.0);
        press(&mut rt7, Key::Right);
        assert_eq!(rt7.state.bar.scope, Some(BarScope::SearchPicker));
        assert_eq!(rt7.state.bar.sel, 0, "resting pointer must not steal SearchPicker row 0 selection");
    }

    #[test]
    fn air_refined_geometry_contextual_verbs_reduced_transparency_and_reduced_motion() {
        // 1. Desktop 1320x860: 680px panel, 36px result rows, 36px footer, flush left marker,
        //    contextual action verb on selected command and search rows.
        let mut s = State::demo();
        s.bar_inline = true;
        let mut rt = Runtime::new(s, view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0);
        type_text(&mut rt, "new space");

        let elems = rt.elements();
        let bar_el = elems.iter().find(|e| e.key.as_deref() == Some("bar")).expect("bar panel");
        assert!((bar_el.rect[2] - 680.0).abs() < 0.5, "desktop bar width is 680px: {:?}", bar_el.rect);
        let row0 = elems.iter().find(|e| e.key.as_deref() == Some("result-0")).expect("row 0");
        assert!((row0.rect[3] - RESULT_ROW).abs() < 0.5, "result row height is {RESULT_ROW}px: {:?}", row0.rect);
        let marker_el = elems.iter().find(|e| e.key.as_deref() == Some("row-marker")).expect("row marker");
        assert!((marker_el.rect[0] - row0.rect[0]).abs() < 0.5, "marker sits flush at selected row leading edge: marker={:?} row={:?}", marker_el.rect, row0.rect);
        assert!((marker_el.rect[2] - 2.0).abs() < 0.5 && (marker_el.rect[3] - 16.0).abs() < 0.5, "fine 2x16 marker: {:?}", marker_el.rect);
        let foot_el = elems.iter().find(|e| e.key.as_deref() == Some("bar-foot")).expect("footer");
        assert!((foot_el.rect[3] - 36.0).abs() < 0.5, "footer height is 36px: {:?}", foot_el.rect);
        assert!(foot_el.border_color.is_some(), "footer has top hairline border");
        assert!(elems.iter().any(|e| e.text.as_deref() == Some("Run command")), "selected command shows 'Run command' verb");
        assert!(elems.iter().any(|e| e.text.as_deref() == Some("Move")), "footer shows Move hint");
        assert!(elems.iter().any(|e| e.text.as_deref() == Some("Close")), "footer shows Close hint");
        // Frosted inline blur is active when reduced transparency is off.
        assert!(elems.iter().any(|e| e.backdrop_blur > 0.0), "inline frosted bar applies backdrop blur when reduced transparency is off");

        // 2. Reduced transparency disables backdrop blur cleanly.
        rt.set_system_reduced_transparency(true);
        rt.frame(1.0 / 60.0);
        let rt_elems = rt.elements();
        assert!(rt_elems.iter().all(|e| e.backdrop_blur == 0.0), "reduced transparency disables backdrop blur");
        rt.set_system_reduced_transparency(false);

        // 3. Restrained entrance transition under normal motion vs instant under reduced motion.
        let mut s_anim = State::demo();
        s_anim.bar_inline = true;
        let mut rt_anim = Runtime::new(s_anim, view, (1320.0, 860.0), Env::new(true, 1.0));
        rt_anim.frame(0.0);
        rt_anim.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt_anim.frame(1.0 / 60.0);
        let anim_bar = rt_anim.elements().into_iter().find(|e| e.key.as_deref() == Some("bar")).expect("animating bar");
        assert!(anim_bar.opacity < 0.99 && anim_bar.scale < 0.999 && anim_bar.scale >= 0.984,
            "normal motion uses restrained fade+scale entrance: opacity={} scale={}", anim_bar.opacity, anim_bar.scale);
        assert!((anim_bar.rect[1] - anim_bar.target[1]).abs() <= 6.5,
            "restrained vertical travel stays within 6pt: rect={:?} target={:?}", anim_bar.rect, anim_bar.target);

        let mut s_rm = State::demo();
        s_rm.bar_inline = true;
        let mut rt_rm = Runtime::new(s_rm, view, (1320.0, 860.0), Env::new(true, 1.0));
        rt_rm.set_system_reduced_motion(true);
        rt_rm.frame(0.0);
        rt_rm.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt_rm.frame(1.0 / 60.0);
        let rm_elems = rt_rm.elements();
        let rm_bar = rm_elems.iter().find(|e| e.key.as_deref() == Some("bar")).expect("reduced-motion bar");
        assert!((rm_bar.opacity - 1.0).abs() < 1e-3, "reduced motion opens at full opacity: {}", rm_bar.opacity);
        assert!((rm_bar.scale - 1.0).abs() < 1e-3, "reduced motion opens at scale 1.0: {}", rm_bar.scale);
        assert_eq!(rm_bar.rect, rm_bar.target, "reduced motion opens with no y-offset travel");
        assert!(rm_elems.iter().any(|e| e.focused && e.path.contains(INPUT)), "input still takes focus under reduced motion");

        // 4. Private Night and Danger confirmation preserve contextual verbs and markers.
        let mut s_priv = State::demo();
        s_priv.bar_inline = true;
        let (p, _) = s_priv.b.open_private("Private");
        let _ = s_priv.b.new_tab(p, "https://example.com");
        let mut rt_priv = Runtime::new(s_priv, view, (1320.0, 860.0), Env::new(true, 1.0));
        rt_priv.frame(0.0);
        rt_priv.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt_priv.frame(1.0);
        type_text(&mut rt_priv, "reload");
        let p_elems = rt_priv.elements();
        assert!(p_elems.iter().any(|e| e.key.as_deref() == Some("row-marker")), "Private Night keeps selected row marker");
        assert!(p_elems.iter().any(|e| e.text.as_deref() == Some("Run command")), "Private Night shows contextual verb");

        // Permanent deletion has a dedicated dialog.
        let mut rt_del = bar_with_github_history();
        type_text(&mut rt_del, "delete this space");
        press(&mut rt_del, Key::Enter);
        let d_elems = rt_del.elements();
        assert!(d_elems.iter().any(|e| e.key.as_deref() == Some("confirm-dialog")));
        assert!(d_elems.iter().any(|e| e.text.as_deref() == Some("Delete permanently")));
        assert!(d_elems.iter().any(|e| e.text.as_deref() == Some("Cancel")));
    }

    #[test]
    fn proposal_01_no_top_hit_heading_trailing_action_only_on_selected_row_and_compact_fit() {
        let mut s = State::demo();
        s.config.search.name = "Google".into();
        s.config.search.url = "https://www.google.com/search?q={}".into();
        s.bar_inline = true;
        let personal = s.b.spaces[0].id;
        let work = s.b.spaces[1].id;
        let t_open = s.b.new_tab(personal, "https://fieldnotes.co/dolomites").unwrap();
        s.b.tab_mut(t_open).unwrap().title = "The Dolomites".into();
        s.b.tab_mut(t_open).unwrap().loading = false;
        let t_kept = s.b.new_tab(personal, "https://booking.com/dolomites-hotels").unwrap();
        s.b.tab_mut(t_kept).unwrap().title = "Dolomites hotels".into();
        s.b.tab_mut(t_kept).unwrap().loading = false;
        s.b.keep_tab(t_kept).unwrap();
        s.b.close_page(t_kept).unwrap();
        let t_work = s.b.new_tab(work, "https://notion.so/dolomites-itinerary").unwrap();
        s.b.tab_mut(t_work).unwrap().title = "Dolomites itinerary".into();
        s.b.tab_mut(t_work).unwrap().loading = false;
        s.slot = Some([252.0, 12.0, 456.0, 456.0]);

        let mut rt = Runtime::new(s, view, (720.0, 480.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0);
        type_text(&mut rt, "dolomites");

        let elems = rt.elements();
        // 1. Search stays first, no redundant "TOP HIT" heading, section heading appears for tabs below.
        assert_eq!(rt.state.results()[0].kind, Kind::Search);
        assert!(!elems.iter().any(|e| e.key.as_deref() == Some("section-Top hit")));
        assert!(!elems.iter().any(|e| e.text.as_deref() == Some("TOP HIT")));
        assert!(elems.iter().any(|e| e.text.as_deref() == Some("TABS AND KEPT LINKS")));

        // 2. Trailing action verb appears ONLY on the highlighted row (row 0 = Search), never on unselected rows.
        let action_count = elems.iter().filter(|e| e.key.as_deref() == Some("row-action")).count();
        assert_eq!(action_count, 1, "only the highlighted row renders a trailing action");
        let all_texts: Vec<&str> = elems.iter().filter_map(|e| e.text.as_deref()).collect();
        assert!(!all_texts.contains(&"Switch"), "unselected open tab rows must not show Switch: {all_texts:?}");
        assert!(!all_texts.contains(&"Open"), "unselected kept link rows must not show Open: {all_texts:?}");

        // 3. All 4 rows fit cleanly inside bar-list at compact 720x480 with 43px row height.
        let list_r = elems.iter().find(|e| e.key.as_deref() == Some("bar-list")).unwrap().rect;
        let row0_r = elems.iter().find(|e| e.key.as_deref() == Some("result-0")).unwrap().rect;
        let row3_r = elems.iter().find(|e| e.key.as_deref() == Some("result-3")).unwrap().rect;
        assert!((row0_r[3] - RESULT_ROW).abs() < 0.5);
        assert!(row3_r[1] + row3_r[3] <= list_r[1] + list_r[3] + 1.0, "compact 720x480 fits all 4 rows: row3={row3_r:?} list={list_r:?}");

        // 4. Moving selection to an open tab shows Switch ONLY on that highlighted row.
        let open_idx = rt.state.results().iter().position(|it| it.target == Target::Tab(t_open)).unwrap();
        for _ in 0..open_idx {
            press(&mut rt, Key::Down);
        }
        let elems2 = rt.elements();
        assert_eq!(elems2.iter().filter(|e| e.key.as_deref() == Some("row-action")).count(), 1);
        let texts2: Vec<&str> = elems2.iter().filter_map(|e| e.text.as_deref()).collect();
        assert!(texts2.contains(&"Switch"), "highlighted open tab shows Switch");
        assert!(!texts2.contains(&"Open"), "unselected kept link still hides Open");

        // 5. Lighter metadata keeps >= 4.5:1 WCAG AA contrast on unselected & selected rows in Air & Private Night.
        let air = lointain_core::theme::Theme::default_theme();
        let night = crate::private::night(&air);
        use crate::look::wcag::{blend, wcag_contrast as wcag};
        for (name, theme) in [("Air", &air), ("Private Night", &night)] {
            let l = Look::new(theme, theme.space_color(0));
            let meta_idle = bar_meta_color(&l, false);
            let meta_sel = bar_meta_color(&l, true);
            let sel_bg = blend(selected_wash(&l), l.surface);
            assert!(wcag(blend(meta_idle, l.surface), l.surface) >= 4.5, "{name}: metadata on surface < 4.5");
            assert!(wcag(blend(meta_sel, sel_bg), sel_bg) >= 4.5, "{name}: metadata on selected row < 4.5");
        }
    }

    #[test]
    fn command_bar_and_find_track_laid_out_card_rect_and_clear_on_close() {
        let mut rt = Runtime::new(State::demo(), view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert_eq!(rt.state.bar.card_rect, None);

        // Command bar records its laid-out panel rect for scroll pass-through outside the card.
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0 / 60.0);
        rt.frame(1.0);
        let bar_r = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("bar")).unwrap().rect;
        assert_eq!(rt.state.bar.card_rect, Some(bar_r));
        assert!(bar_r[2] > 300.0 && bar_r[3] > 100.0);

        rt.update(|s, tx| s.close_bar(tx));
        rt.frame(1.5);
        assert_eq!(rt.state.bar.card_rect, None);

        // Find in page records its laid-out pill rect and clears it on close.
        rt.update(|s, tx| s.open_bar(BarMode::Find, tx));
        rt.frame(1.6);
        rt.frame(2.5);
        let find_r = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("find")).unwrap().rect;
        assert_eq!(rt.state.bar.card_rect, Some(find_r));
        assert!(find_r[2] >= crate::find::PILL_MIN_WIDTH && find_r[3] >= crate::find::PILL_HEIGHT - 1.0);

        rt.update(|s, tx| s.close_bar(tx));
        rt.frame(3.0);
        assert_eq!(rt.state.bar.card_rect, None);
    }
}
