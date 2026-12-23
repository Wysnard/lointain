//! Find in page (⌘F): a small pill at the top right of the page, drawn in the command bar's
//! overlay window with no scrim, so the page and its highlights stay in view. Chromium does the
//! finding and reports "n of m" back.
//!
//! Cut (tested): delete this file; in lib.rs drop `pub mod find;`, the `find::poll` line and
//! the "find" scene; in bar.rs drop the `BarMode::Find` early return and its label arm; in
//! state.rs drop `BarMode::Find`, the `find` field and its init, make `E::Found { .. } => {}`
//! and `K::Find => {}`, and match `BarMode::NewTab` alone in `open_bar`; in poke.rs drop the
//! `find`/`find-next` steps and the find line of `dump`.

use lointain_engine::Command;
use rune::{Color, Cursor, El, Key, KeyEvent, Transition, Tx, el, icon, row, text, text_input};

use crate::icons;
use crate::look::{Edges, Look, color, contact_shadow};
use crate::state::{BarMode, State};

/// Compact Air Refined Find pill height (`5pt` vertical padding + `29pt` controls + `1pt` rim).
pub const PILL_HEIGHT: f32 = 40.0;
/// Target width on desktop (`min(350px, 90%)` in the approved Focused Mode spec).
pub const PILL_MAX_WIDTH: f32 = 350.0;
/// Minimum usable width when squeezed into a narrow window or split pane.
pub const PILL_MIN_WIDTH: f32 = 220.0;
/// Frosted alabaster glass tint (`#FCFDFFEF`, ~94% alpha) for Air light mode.
const AIR_FIND_GLASS: Color = Color { r: 252.0 / 255.0, g: 253.0 / 255.0, b: 1.0, a: 0.94 };
/// Primary soft elevation shadow (`0 9px 28px #1421351C`).
const AIR_FIND_SHADOW: (f32, f32, Color) = (9.0, 28.0, Color { r: 20.0 / 255.0, g: 33.0 / 255.0, b: 53.0 / 255.0, a: 28.0 / 255.0 });
/// Subtle contact shadow (`0 2px 6px #1421350C`).
const AIR_FIND_CONTACT: Color = Color { r: 20.0 / 255.0, g: 33.0 / 255.0, b: 53.0 / 255.0, a: 12.0 / 255.0 };

/// Subtle warm status tint `(ink, fill)` for "No matches", keeping the rest of the pill neutral.
/// Matches approved Proposal 04 (`#A23E1F` on `#FFF0E9` in Air light; `#FFC4A9` on `#49302B` in
/// Private Night), preserving >= 6.7:1 WCAG AA/AAA contrast in both themes.
pub(crate) fn no_matches_tone(dark: bool) -> (Color, Color) {
    if dark {
        (color("#FFC4A9"), color("#49302B"))
    } else {
        (color("#A23E1F"), color("#FFF0E9"))
    }
}

/// What Chromium last reported for the current search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub count: u32,
    pub active: u32,
}

/// The text Chromium is searching for, so poll knows when the field changed.
#[derive(Default)]
pub struct Find {
    pub searched: String,
    pub found: Option<Found>,
    /// The tab that currently has active Chromium find highlights, so switching tabs still clears
    /// the original tab rather than sending `StopFinding` to the newly selected tab.
    pub tab: Option<lointain_core::TabId>,
}

pub fn open(s: &mut State, tx: &mut Tx) {
    let keep = s.find.searched.clone();
    s.open_bar(BarMode::Find, tx);
    // Reopening keeps the last words, selected, like every browser.
    let mut q = rune::TextEdit::new(&keep);
    q.set_selection(0, keep.len());
    s.bar.query = q;
    s.find.searched.clear();
}

/// Toggles Find in page from the collapsed top strip's search button (focusing Settings search
/// when the native Settings tab is active).
pub fn toggle(s: &mut State, tx: &mut Tx) {
    if s.bar.open && s.bar.mode == BarMode::Find {
        close(s, tx);
    } else if s.settings_active() {
        tx.focus("settings-search", false);
    } else if s.history_active() {
        tx.focus(crate::history::SEARCH_KEY, false);
    } else if s.b.current().active.is_some() {
        open(s, tx);
    }
}

/// Steps to the next (`forward = true`) or previous (`forward = false`) match in the active page.
pub fn step(s: &mut State, forward: bool) {
    if let Some(t) = s.b.current().active
        && !s.find.searched.is_empty()
    {
        s.engine.send(Command::Find { tab: t.0, text: s.find.searched.clone(), forward, next: true });
    }
}

/// Stops Chromium's active find highlights on whichever tab started them.
pub fn stop_active(s: &mut State) {
    let target = s.find.tab.take().or_else(|| s.find.found.and_then(|_| s.b.current().active));
    if let Some(t) = target {
        s.engine.send(Command::StopFinding(t.0));
    }
    s.find.found = None;
}

/// Starts a new search when the field changed.
pub fn poll(s: &mut State) -> bool {
    let finding = s.bar.open && s.bar.mode == BarMode::Find;
    if !finding && (s.find.found.is_some() || s.find.tab.is_some()) {
        // Closed some other way (a click outside, the window losing focus): clear the
        // highlights on the tab that had them, keep the words for next time.
        stop_active(s);
        return true;
    }
    if !finding {
        return false;
    }
    let active = s.b.current().active;
    if s.find.tab.is_some() && s.find.tab != active {
        stop_active(s);
        if active.is_some() {
            s.find.searched.clear();
        }
    }
    if s.bar.query.text == s.find.searched {
        return false;
    }
    s.find.searched = s.bar.query.text.clone();
    s.find.found = None;
    if let Some(t) = active {
        s.find.tab = Some(t);
        s.engine.send(Command::Find { tab: t.0, text: s.find.searched.clone(), forward: true, next: false });
    }
    true
}

pub fn on_found(s: &mut State, tab: u64, count: u32, active: u32, last: bool) {
    if s.b.current().active.map(|t| t.0) == Some(tab) {
        // PDFs report an intermediate (0, 0, last=false) before the real count on each keystroke;
        // ignore it so the find pill does not flash red "No matches".
        if count == 0 && !last {
            return;
        }
        s.find.found = Some(Found { count, active });
    }
}

/// Enter / ⌘G: next match; ⇧Enter / ⇧⌘G: previous match; Esc / ⌘F: close and clear highlights;
/// ⌘T / ⌘L: close Find and open the command bar.
pub fn field_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Enter => {
            step(s, !ev.mods.shift);
            true
        }
        _ if ev.is_command('g') => {
            step(s, !ev.mods.shift);
            true
        }
        Key::Escape => {
            close(s, tx);
            true
        }
        _ if ev.is_command('f') => {
            if !tx.key_repeat() {
                close(s, tx);
            }
            true
        }
        _ => {
            if let Some(id) = crate::chord_of(ev).and_then(|c| s.keymap.lookup(&c).map(str::to_string)) {
                match id.as_str() {
                    "find.open" => {
                        if !tx.key_repeat() {
                            close(s, tx);
                        }
                        return true;
                    }
                    "sidebar.focus" => {
                        if !tx.key_repeat() {
                            close(s, tx);
                            crate::sidebar_keys::toggle(s, tx);
                        }
                        return true;
                    }
                    "bar.open" => {
                        if !tx.key_repeat() {
                            stop_active(s);
                            s.open_bar(BarMode::NewTab, tx);
                        }
                        return true;
                    }
                    "bar.edit" => {
                        if !tx.key_repeat() {
                            stop_active(s);
                            s.open_bar(BarMode::Edit, tx);
                        }
                        return true;
                    }
                    _ => {}
                }
            }
            false
        }
    }
}

pub fn close(s: &mut State, tx: &mut Tx) {
    if let Some(t) = s.find.tab.take().or(s.b.current().active) {
        s.engine.send(Command::StopFinding(t.0));
    }
    s.find.found = None;
    s.close_bar(tx);
}

/// Computes `[x, y, w, h]` for the Find pill pinned to the page card's top-right corner, shrinking
/// cleanly on small windows and narrow split cards so it never clips outside the window or card.
pub fn pill_rect(s: &State, win_w: f32, win_h: f32) -> [f32; 4] {
    let slot = s.slot.unwrap_or_else(|| {
        let g = s.theme.layout.gutter;
        let v = s.sidebar_shown.clamp(0.0, 1.0);
        let lerp = |a: f32, b: f32| a + (b - a) * v;
        let on_right = crate::view::sidebar_on_right(s);
        let x = if on_right { g } else { s.theme.layout.sidebar_width * v + lerp(g, 0.0) };
        let y = if on_right { 38.0 } else { lerp(38.0, g) };
        let right = if on_right { s.theme.layout.sidebar_width * v + lerp(g, 0.0) } else { g };
        [x, y, (win_w - x - right).max(1.0), (win_h - y - g).max(1.0)]
    });
    let [x, y, w, _] = slot;
    let margin_x = 12.0_f32;
    let margin_y = 12.0_f32;
    let available = (w - margin_x * 2.0).min(win_w - 16.0);
    let pill_w = PILL_MAX_WIDTH.min(available).max(PILL_MIN_WIDTH.min(win_w - 16.0).max(160.0));
    let left = (x + w - pill_w - margin_x).clamp(8.0, (win_w - pill_w - 8.0).max(8.0));
    let top = (y + margin_y).max(8.0);
    [left, top, pill_w, PILL_HEIGHT]
}

fn nav_button(
    l: &Look,
    key: &'static str,
    glyph: &'static rune::Icon,
    label: &'static str,
    enabled: bool,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let fg = if enabled {
        if l.dark { l.ink.alpha(0.84) } else { l.ink.alpha(0.76) }
    } else if l.dark {
        l.muted.alpha(0.32)
    } else {
        l.ink.alpha(0.32)
    };
    let mut glyph_el = icon(glyph, 15.0).color(fg);
    if enabled && !l.dark {
        glyph_el = glyph_el.group_color(l.ink);
    }
    let btn = row()
        .key(key)
        .size(29.0, 29.0)
        .center()
        .radius(7.0)
        .role("button")
        .label(label)
        .disabled(!enabled)
        .shrink_by(0.0)
        .child(glyph_el);
    if enabled {
        btn.hover_group()
            .hover_fill(if l.dark { l.wash(0.10) } else { l.ink.alpha(0.067) })
            .cursor(Cursor::Pointer)
            .on_press(on_press)
    } else {
        btn.cursor(Cursor::Default)
    }
}

/// The pill, placed at the page card's top right.
pub fn view(s: &State, l: &Look, win_w: f32, win_h: f32, reduced_transparency: bool, reduced_motion: bool) -> El {
    let field = text_input(&s.bar.query, l.font(14.0, 450.0))
        .key(crate::bar::INPUT)
        .label("Find in page")
        .placeholder("Find in page", l.muted.alpha(0.75))
        .color(l.ink)
        .caret(l.accent, l.accent.alpha(0.3))
        .grow(1.0)
        .min_w(0.0)
        .h(28.0)
        .pl(6.0)
        .pr(4.0)
        .align_y(rune::Align::Center)
        .autofocus()
        .on_edit(|s: &mut State| &mut s.bar.query)
        .on_input_key(field_key);
    let can_step = s.find.found.is_some_and(|f| f.count >= 2) && !s.find.searched.is_empty();

    let count_el = if s.find.searched.is_empty() {
        None
    } else {
        let count_row = row()
            .key("find-count")
            .role("status")
            .h(22.0)
            .px(7.0)
            .center_y()
            .radius(6.0)
            .shrink_by(0.0);
        match s.find.found {
            None => Some(
                count_row
                    .label("Searching")
                    .child(text("…").font(l.font(12.0, 450.0)).color(l.muted).shrink_by(0.0)),
            ),
            Some(Found { count: 0, .. }) => {
                let (warn_ink, warn_fill) = no_matches_tone(l.dark);
                Some(
                    count_row
                        .label("No matches")
                        .fill(warn_fill)
                        .child(text("No matches").font(l.font(12.0, 550.0)).color(warn_ink).shrink_by(0.0)),
                )
            }
            Some(f) => {
                let active = f.active.max(1);
                let active_color = if l.dark { l.accent } else { l.ink };
                Some(
                    count_row
                        .label(format!("{active} of {}", f.count))
                        .child(
                            text(active.to_string())
                                .key("find-count-active")
                                .font(l.font(12.0, 600.0).features("'tnum' 1"))
                                .color(active_color)
                                .shrink_by(0.0),
                        )
                        .child(
                            text(format!(" / {}", f.count))
                                .key("find-count-total")
                                .font(l.font(12.0, 450.0).features("'tnum' 1"))
                                .color(l.muted)
                                .shrink_by(0.0),
                        ),
                )
            }
        }
    };

    let prev_btn = nav_button(l, "find-prev", &icons::CHEVRON_UP, "Previous match", can_step, |s, tx| {
        step(s, false);
        tx.focus(crate::bar::INPUT, false);
    });
    let next_btn = nav_button(l, "find-next", &icons::CHEVRON_DOWN, "Next match", can_step, |s, tx| {
        step(s, true);
        tx.focus(crate::bar::INPUT, false);
    });
    let close_btn = nav_button(l, "find-close", &icons::CLOSE, "Close Find", true, |s, tx| close(s, tx));

    let mut content = row()
        .w_full()
        .h_full()
        .pl(13.0)
        .pr(6.0)
        .gap(2.0)
        .center_y()
        .child(icon(&icons::SEARCH, 15.0).color(if l.dark { l.muted } else { l.ink.alpha(0.62) }))
        .child(field);
    if let Some(badge) = count_el {
        content = content.child(badge);
    }
    content = content
        .child(el().w(1.0).h(15.0).mx(3.0).fill(l.line).shrink_by(0.0))
        .child(prev_btn)
        .child(next_btn)
        .child(close_btn);

    let blur = s.theme.effects.bar_blur && !reduced_transparency;
    let fill = if blur {
        if l.dark {
            l.surface.alpha(0.92)
        } else if l.t.name == "Air" {
            AIR_FIND_GLASS
        } else {
            l.surface.alpha(0.92)
        }
    } else {
        l.surface
    };
    let r = (s.theme.radius.bar - 1.0).max(10.0);
    let rim = if l.dark { l.ink.alpha(0.06) } else { Color::WHITE.alpha(if blur { 0.65 } else { 0.45 }) };
    let mut glass_layer = row()
        .w_full()
        .h_full()
        .radius(r)
        .clip_rounded(r)
        .border(1.0, rim)
        .child(content.fill(fill));
    if blur {
        if s.bar_inline {
            glass_layer = glass_layer.backdrop_blur(16.0);
        } else {
            glass_layer = glass_layer.system_material(rune::SystemMaterial::Popover);
        }
    }

    let [left, top, pill_w, pill_h] = pill_rect(s, win_w, win_h);
    // Proposal 04: keep the field border neutral even when there are no matches; only the status
    // badge carries the warm no-matches tint.
    let border = l.border_bar;
    let primary_shadow = if !l.dark && l.t.name == "Air" {
        Some(AIR_FIND_SHADOW)
    } else {
        l.shadow_bar.map(|(y, b, c)| (y * 0.42, b * 0.5, c.alpha(c.a * 0.85)))
    };
    let mut pill = row()
        .key("find")
        .role("search")
        .label("Find in page")
        .w(pill_w)
        .h(pill_h)
        .radius(r)
        .shade(primary_shadow)
        .box_shadow(contact_shadow(6.0, if l.dark { Color::BLACK.alpha(0.32) } else { AIR_FIND_CONTACT }))
        .on_press(|_s: &mut State| {})
        .on_layout(|s: &mut State, r: [f32; 4]| {
            s.bar.card_rect = Some(r);
        })
        // A modal, so its `autofocus` field takes the keys as soon as it opens.
        .modal_tx(true, |s: &mut State, tx| close(s, tx)) // sweep: allow, one of a pair with the backdrop's close below; a_click_outside_closes_find checks the pair
        .child(glass_layer);
    if border.0 > 0.0 {
        pill = pill.outline(border.0, 0.0, border.1);
    }
    if s.theme.motion.bar > 0.0 && !reduced_motion {
        pill = pill.transition(Transition::offset(0.0, -6.0).combined(Transition::opacity()));
    }
    el().w_full().h_full().on_press(|s: &mut State, tx: &mut rune::Tx| close(s, tx)).child(pill.absolute(left, top)) // sweep: allow, one of a pair with the modal's close above; a_click_outside_closes_find checks the pair
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn pill_rect_pins_top_right_and_clamps_on_small_windows() {
        let mut s = State::demo();
        s.sidebar = false;
        s.sidebar_shown = 0.0;

        // Desktop collapsed (1320×860): 350×40 pill, 12pt inside card's top-right (= 20pt from right edge, y=50).
        s.slot = Some([8.0, 38.0, 1304.0, 814.0]);
        let r = pill_rect(&s, 1320.0, 860.0);
        assert_eq!(r, [950.0, 50.0, 350.0, 40.0]);

        // Small desktop window (720×480, collapsed): fits cleanly inside the page card.
        s.slot = Some([8.0, 38.0, 704.0, 434.0]);
        let r_sm = pill_rect(&s, 720.0, 480.0);
        assert_eq!(r_sm, [350.0, 50.0, 350.0, 40.0]);
        assert!(r_sm[0] >= 8.0 && r_sm[0] + r_sm[2] <= 712.0);

        // Very narrow window (360×600, collapsed): shrinks cleanly to fit with 12pt card margins.
        s.slot = Some([8.0, 38.0, 344.0, 554.0]);
        let r_narrow = pill_rect(&s, 360.0, 600.0);
        assert_eq!(r_narrow[2], 320.0);
        assert!(r_narrow[0] >= 8.0 && r_narrow[0] + r_narrow[2] <= 352.0);

        // Small window with sidebar open (720×480): stays inside the page card [252..712].
        s.sidebar = true;
        s.sidebar_shown = 1.0;
        s.slot = Some([252.0, 8.0, 460.0, 464.0]);
        let r_sb = pill_rect(&s, 720.0, 480.0);
        assert_eq!(r_sb, [350.0, 20.0, 350.0, 40.0]);
        assert!(r_sb[0] >= 252.0 && r_sb[0] + r_sb[2] <= 712.0);

        // Fallback before layout sets s.slot: derives card rect from window dimensions.
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.slot = None;
        let r_fallback = pill_rect(&s, 1320.0, 860.0);
        assert_eq!(r_fallback, [950.0, 50.0, 350.0, 40.0]);
    }

    #[test]
    fn find_states_accessibility_stable_arrows_and_wcag_contrast() {
        let mut s = State::demo();
        s.sidebar = false;
        s.sidebar_shown = 0.0;
        s.bar.open = true;
        s.bar.mode = BarMode::Find;
        s.bar.query = rune::TextEdit::new("");
        s.find.searched.clear();
        s.find.found = None;

        let mut rt = Runtime::new(s, crate::bar::view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);

        let btn_rects = |rt: &Runtime<State>| -> [[f32; 4]; 3] {
            let els = rt.elements();
            let rect_of = |key: &str| els.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}")).rect;
            [rect_of("find-prev"), rect_of("find-next"), rect_of("find-close")]
        };
        let btn_disabled = |rt: &Runtime<State>, key: &str| -> bool {
            rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}")).disabled
        };

        // Empty state: no count element, compact 29x29 buttons exist with accessible roles & labels;
        // prev/next are disabled, close is enabled.
        assert!(rt.presented("find-count").is_none(), "empty query omits counter");
        let els = rt.elements();
        for (key, label) in [("find-prev", "Previous match"), ("find-next", "Next match"), ("find-close", "Close Find")] {
            let e = els.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}"));
            assert_eq!(e.role, "button");
            assert_eq!(e.label.as_deref(), Some(label));
            assert_eq!(e.rect[2], 29.0);
            assert_eq!(e.rect[3], 29.0);
        }
        assert!(btn_disabled(&rt, "find-prev"), "prev disabled when empty");
        assert!(btn_disabled(&rt, "find-next"), "next disabled when empty");
        assert!(!btn_disabled(&rt, "find-close"), "close always enabled");
        let baseline_rects = btn_rects(&rt);

        // Single match state: compact "1 / 1" with accessible "1 of 1"; prev/next stay disabled (n < 2).
        rt.update(|s, _| {
            s.bar.query = rune::TextEdit::new("sole");
            s.find.searched = "sole".into();
            s.find.found = Some(Found { count: 1, active: 1 });
        });
        rt.frame(1.0);
        let els = rt.elements();
        let badge = els.iter().find(|e| e.key.as_deref() == Some("find-count")).expect("single match shows counter");
        assert_eq!(badge.role, "status");
        assert_eq!(badge.label.as_deref(), Some("1 of 1"));
        assert!(els.iter().any(|e| e.key.as_deref() == Some("find-count-active") && e.text.as_deref() == Some("1")));
        assert!(els.iter().any(|e| e.key.as_deref() == Some("find-count-total") && e.text.as_deref() == Some(" / 1")));
        assert!(btn_disabled(&rt, "find-prev"), "prev disabled on single match");
        assert!(btn_disabled(&rt, "find-next"), "next disabled on single match");
        assert_eq!(btn_rects(&rt), baseline_rects, "arrows stay fixed on single match");

        // Multiple matches state: compact "1 / 3" emphasizing current match; prev/next enabled.
        rt.update(|s, _| {
            s.bar.query = rune::TextEdit::new("light");
            s.find.searched = "light".into();
            s.find.found = Some(Found { count: 3, active: 1 });
        });
        rt.frame(1.0);
        let els = rt.elements();
        let badge = els.iter().find(|e| e.key.as_deref() == Some("find-count")).expect("matches state shows counter");
        assert_eq!(badge.role, "status");
        assert_eq!(badge.label.as_deref(), Some("1 of 3"));
        assert!(els.iter().any(|e| e.key.as_deref() == Some("find-count-active") && e.text.as_deref() == Some("1")));
        assert!(els.iter().any(|e| e.key.as_deref() == Some("find-count-total") && e.text.as_deref() == Some(" / 3")));
        assert!(!btn_disabled(&rt, "find-prev"), "prev enabled when count >= 2");
        assert!(!btn_disabled(&rt, "find-next"), "next enabled when count >= 2");
        assert_eq!(btn_rects(&rt), baseline_rects, "arrows stay fixed on 1 / 3");

        // Larger count state: arrows remain pixel-identical.
        rt.update(|s, _| {
            s.find.found = Some(Found { count: 120, active: 12 });
        });
        rt.frame(1.0);
        assert_eq!(btn_rects(&rt), baseline_rects, "arrows stay fixed on 12 / 120");

        // No matches state: status badge shows "No matches", arrows disabled and stable.
        rt.update(|s, _| {
            s.bar.query = rune::TextEdit::new("quartz");
            s.find.searched = "quartz".into();
            s.find.found = Some(Found { count: 0, active: 0 });
        });
        rt.frame(1.0);
        let els = rt.elements();
        let badge = els.iter().find(|e| e.key.as_deref() == Some("find-count")).expect("no-matches shows status badge");
        assert_eq!(badge.role, "status");
        assert_eq!(badge.label.as_deref(), Some("No matches"));
        assert!(els.iter().any(|e| e.text.as_deref() == Some("No matches")));
        assert!(btn_disabled(&rt, "find-prev"), "prev disabled on no matches");
        assert!(btn_disabled(&rt, "find-next"), "next disabled on no matches");
        assert!(!btn_disabled(&rt, "find-close"), "close enabled on no matches");
        assert_eq!(btn_rects(&rt), baseline_rects, "arrows stay fixed on No matches");

        // Contrast check for counter text (active, muted, and no-matches badge) on both Air light and Private Night.
        use crate::look::wcag::wcag_contrast as contrast;
        let air = lointain_core::theme::Theme::default_theme();
        let night = crate::private::night(&air);
        for (name, theme) in [("air", &air), ("private-night", &night)] {
            let l = Look::new(theme, theme.space_color(0));
            let bg = l.surface;
            let active_color = if l.dark { l.accent } else { l.ink };
            let (warn_ink, warn_fill) = no_matches_tone(l.dark);
            assert!(contrast(active_color, bg) >= 4.5, "{name}: active match contrast < 4.5");
            assert!(contrast(l.muted, bg) >= 4.5, "{name}: count muted contrast < 4.5");
            assert!(contrast(warn_ink, warn_fill) >= 4.5, "{name}: no-matches badge contrast < 4.5");
            assert!(contrast(warn_ink, bg) >= 4.5, "{name}: no-matches vs surface contrast < 4.5");
        }
    }

    #[test]
    fn find_pill_fits_split_and_compact_panes_without_clipping() {
        for (label, win, slot) in [
            ("split-pane", (1320.0, 860.0), [8.0, 38.0, 648.0, 814.0]),
            ("narrow-split", (900.0, 620.0), [8.0, 38.0, 310.0, 574.0]),
            ("compact-window", (720.0, 480.0), [8.0, 38.0, 704.0, 434.0]),
        ] {
            let mut s = State::demo();
            s.sidebar = false;
            s.sidebar_shown = 0.0;
            s.slot = Some(slot);
            s.bar.open = true;
            s.bar.mode = BarMode::Find;
            s.bar.query = rune::TextEdit::new("quartz");
            s.find.searched = "quartz".into();
            s.find.found = Some(Found { count: 0, active: 0 });

            let mut rt = Runtime::new(s, crate::bar::view, win, Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0);
            let els = rt.elements();
            let pill = els.iter().find(|e| e.key.as_deref() == Some("find")).expect("find pill rendered");
            assert!(pill.rect[0] >= slot[0], "{label}: pill clips left of card");
            assert!(pill.rect[0] + pill.rect[2] <= slot[0] + slot[2] + 0.5, "{label}: pill clips right of card");
            for key in ["find-count", "find-prev", "find-next", "find-close"] {
                let e = els.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{label}: missing {key}"));
                assert!(e.rect[0] >= pill.rect[0] && e.rect[0] + e.rect[2] <= pill.rect[0] + pill.rect[2] + 0.5, "{label}: {key} overflows pill");
            }
        }
    }
}
