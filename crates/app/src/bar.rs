//! The command bar (Cmd+T, Cmd+L): its own transparent window over the page, so the panel's
//! system material blurs the live page behind it.

use lointain_core::commands::{Item, Kind, Target};
use rune::{Color, Cursor, Cx, El, Key, KeyEvent, Span, Spring, Transition, Tx, col, el, icon, rich, row, text, text_input};

use crate::icons;
use crate::look::Edges;
use crate::state::{BarMode, State};
use crate::view::look;

pub const INPUT: &str = "bar-input";
const ROW: f32 = 46.0;

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let l = look(s);
    cx.focus_ring(2.0, 2.0, l.accent);
    let root = col().w_full().h_full().key("bar-root");
    if !s.bar.open {
        return root;
    }
    if s.bar.mode == BarMode::Find {
        return root.child(crate::find::view(s, &l));
    }
    let items = s.results();
    let sel = s.bar.sel.min(items.len().saturating_sub(1));
    let completion = (sel == 0).then(|| s.inline_completion()).flatten();
    let input_font = l.font(19.0, 450.0).tracking(-0.2);

    let field = text_input(&s.bar.query, input_font.clone())
        .key(INPUT)
        .single_line()
        .label("Search or enter address")
        .placeholder(
            match (s.bar.mode, s.b.in_private()) {
                (BarMode::Edit, _) => "Enter an address",
                (BarMode::SplitWith, _) => "Which tab goes beside this one?",
                (BarMode::NewSplit, true) => "Open beside this tab, privately",
                (BarMode::NewSplit, false) => "Open beside this tab: search or type an address",
                (_, true) => "Search or open a page, privately",
                _ => "Search, open a tab, or run a command",
            },
            l.muted,
        )
        .color(l.ink)
        .caret(l.accent, l.accent.alpha(0.3))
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
            s.bar.sel = 0;
            crate::suggest::sync(s);
            tx.instant();
        })
        .on_input_key(field_key);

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
        el().grow(1.0).min_w(0.0).h(58.0).child(ghost.absolute(0.0, 0.0)).child(field)
    } else {
        field.grow(1.0)
    };

    let glyph = if s.b.in_private() { &icons::MASK } else { &icons::SEARCH };
    let mut head = row().w_full().px(18.0).gap(12.0).center_y().child(icon(glyph, 20.0).color(l.accent)).child(input_slot);
    // Only editing the address needs saying: each row already names what Enter does.
    let badge = match s.bar.mode {
        BarMode::Edit => Some("This tab"),
        // Splitting: what you pick opens beside the page on screen.
        BarMode::SplitWith | BarMode::NewSplit => Some("Beside this tab"),
        _ => None,
    };
    if let Some(b) = badge {
        head = head.child(row().h(22.0).px(8.0).gap(6.0).center_y().radius(6.0).fill(l.accent.alpha(0.18)).child(icon(&icons::SPLIT, 12.0).color(l.accent)).child(text(b).font(l.font(11.0, 650.0)).color(l.accent)));
    }

    // The bar sits a little below the card's top; in a short window the rows scroll instead of
    // running off the bottom.
    let top = s.slot.map(|r| r[1] + (r[3] * 0.16).clamp(40.0, 150.0)).unwrap_or(120.0);
    let bottom = s.slot.map(|r| r[1] + r[3]).unwrap_or(800.0);
    let room = (bottom - top - 58.0 - 1.0 - 32.0 - 16.0).max(ROW * 2.0 + 12.0);
    let mut list = col().w_full().padding(6.0).gap(1.0).role("listbox").label("Results");
    for (i, item) in items.iter().enumerate() {
        list = list.child(result_row(s, &l, item, i, i == sel));
    }
    if items.is_empty() {
        list = list.child(row().h(ROW).px(14.0).center_y().child(text("Type to search the web, your tabs and commands").font(l.body()).color(l.muted)));
    }

    let list = col().w_full().max_h(room).scroll(rune::ScrollSpec::default()).child(list);
    let splitting = matches!(s.bar.mode, BarMode::SplitWith | BarMode::NewSplit);
    let appearance_sel = items.get(sel).is_some_and(|it| matches!(&it.target, Target::Mod(m) if crate::appearance::is_row(m)));
    let mut foot = row()
        .w_full()
        .h(32.0)
        .px(16.0)
        .gap(14.0)
        .center_y()
        .fill(l.ink.alpha(0.035))
        .child(hint(&l, "↑↓", "move"))
        .child(hint(&l, "↵", if splitting { "open beside" } else if appearance_sel { "apply" } else { "open" }));
    if !splitting && !appearance_sel {
        foot = foot.child(hint(&l, "⌘↵", "new tab"));
        // Inside private browsing everything opens privately already.
        if !s.b.in_private() {
            foot = foot.child(hint(&l, "⇧⌘↵", "private"));
        }
    }
    if completion.is_some() {
        foot = foot.child(hint(&l, "→", "complete"));
    }
    let foot = foot.child(hint(&l, "esc", "close"));

    let blur = s.theme.effects.bar_blur && !cx.system_reduced_transparency();
    let glass = if blur { l.surface.alpha(if l.dark { 0.78 } else { 0.82 }) } else { l.surface };
    // The theme's tint on its own layer over the system blur, so the bar takes the theme's colour
    // instead of the material's neutral grey. It is clipped to the bar's corners; the shell
    // around it carries the shadow and the edge, which a clip would cut off and the filled
    // content would cover.
    let r = s.theme.radius.bar;
    let mut glass_layer = col()
        .w_full()
        .radius(r)
        .clip_rounded(r)
        .child(col().w_full().fill(glass).child(head).child(el().w_full().h(1.0).fill(l.line)).child(list).child(foot));
    if blur {
        glass_layer = glass_layer.system_material(rune::SystemMaterial::Popover);
    }
    let mut panel = col()
        .key("bar")
        .role("dialog")
        .label("Command bar")
        .w(s.theme.layout.bar_width)
        .radius(r)
        .shade(l.shadow_bar)
        .on_press(|_s: &mut State| {})
        // A modal, so its `autofocus` field takes the keys as the bar opens: type right away.
        // Clicking outside or Escape closes it.
        .modal_tx(true, |s: &mut State, tx| s.close_bar(tx)) // sweep: allow, one of a pair with the scrim's close below, both on a click outside: either alone still closes; a_click_outside_closes_the_bar checks the pair
        .child(glass_layer);
    if l.border_bar.0 > 0.0 {
        panel = panel.outline(l.border_bar.0, 0.0, l.border_bar.1);
    }
    let d = s.theme.motion.bar;
    if d > 0.0 {
        let enter = Transition::offset(0.0, -14.0).combined(Transition::scale(0.97)).combined(Transition::opacity());
        panel = panel.transition(Transition::asymmetric(enter, Transition::opacity())).transition_motion(Spring::new(d, 0.12), Spring::new(d * 0.5, 0.0));
    }

    // Lighten the scrim while previewing a space colour or transparency row so the live frame
    // wash behind the bar is easy to judge before pressing Enter.
    let scrim = if appearance_sel { l.scrim.alpha(l.scrim.a * 0.35) } else { l.scrim };
    root.fill(scrim)
        .on_press_tx(|s: &mut State, tx| s.close_bar(tx)) // sweep: allow, one of a pair with the modal's close above; a_click_outside_closes_the_bar checks the pair
        .items_center()
        .pt(top)
        .child(panel)
}

/// A small key cap ("esc", "⌘T").
pub fn key_cap(l: &crate::look::Look, keys: &str) -> El {
    row().h(20.0).px(6.0).center_y().radius(5.0).border(1.0, l.line).child(text(keys.to_string()).font(l.font(11.0, 600.0)).color(l.muted))
}

fn hint(l: &crate::look::Look, keys: &str, what: &str) -> El {
    row()
        .gap(6.0)
        .center_y()
        .child(text(keys.to_string()).font(l.font(11.0, 700.0)).color(l.ink.alpha(0.7)))
        .child(text(what.to_string()).font(l.font(11.0, 500.0)).color(l.muted))
}

fn result_row(s: &State, l: &crate::look::Look, item: &Item, i: usize, selected: bool) -> El {
    let fav = match &item.target {
        Target::Tab(id) if s.icon(*id).is_some() => el().size(18.0, 18.0).radius(4.0).pixels(s.icon(*id).unwrap()),
        Target::Mod(m) if crate::extensions::icon_for_command(s, m).is_some() => el().size(18.0, 18.0).radius(4.0).pixels(crate::extensions::icon_for_command(s, m).unwrap()),
        Target::Mod(m) if crate::appearance::swatch_color(s, m).is_some() => el().size(16.0, 16.0).radius(8.0).fill(crate::appearance::swatch_color(s, m).unwrap()).border(1.0, l.line),
        Target::Mod(m) if crate::appearance::glass_level(m).is_some() => {
            let g = crate::appearance::glass_level(m).unwrap();
            let stroke = if selected { l.accent } else { l.muted };
            let fill_alpha = (1.0 - g * 1.32).clamp(0.12, 1.0);
            el().size(15.0, 15.0).radius(4.0).fill(stroke.alpha(fill_alpha * 0.78)).border(1.5, stroke)
        }
        Target::Mod(m) if crate::appearance::uses_palette_icon(m) => icon(&icons::PALETTE, 17.0).color(if selected { l.accent } else { l.muted }),
        Target::Action(lointain_core::commands::Action::Appearance) => icon(&icons::PALETTE, 17.0).color(if selected { l.accent } else { l.muted }),
        Target::Action(lointain_core::commands::Action::NewPrivate | lointain_core::commands::Action::EndPrivate) => icon(&icons::MASK, 17.0).color(if selected { l.accent } else { l.muted }),
        _ => icon(icons::for_kind(item.kind), 17.0).color(if selected { l.accent } else { l.muted }),
    };
    let tile = row().size(30.0, 30.0).center().radius(8.0).fill(if selected { l.accent.alpha(0.16) } else { l.ink.alpha(0.05) }).child(fav);
    let splitting = matches!(s.bar.mode, BarMode::SplitWith | BarMode::NewSplit);
    let hint_row = matches!(&item.target, Target::Mod(m) if crate::appearance::is_hint(m));
    let subtitle = if hint_row {
        "Type 3 or 6 hex digits, e.g. #F2A65A".to_string()
    } else if let Target::Mod(m) = &item.target
        && let Some(scope) = crate::appearance::subtitle_for(m)
    {
        scope.to_string()
    } else {
        item.subtitle.clone()
    };
    let action = match item.kind {
        Kind::Tab | Kind::Open | Kind::Search | Kind::History if splitting => "Open beside",
        Kind::Tab => "Switch to tab",
        Kind::Open => "Open",
        Kind::Search => "Search",
        Kind::History => "Open",
        Kind::Command if hint_row => "Keep typing",
        Kind::Command => "Run",
        Kind::Space => "Go to space",
    };
    let it = item.clone();
    let mut r = row()
        .key(format!("result-{i}"))
        .role("option")
        .label(item.title.clone())
        .w_full()
        .h(ROW)
        .px(10.0)
        .gap(12.0)
        .center_y()
        .radius((s.theme.radius.bar - 6.0).max(4.0))
        .cursor(Cursor::Pointer)
        .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
            if inside && s.bar.sel != i {
                s.bar.sel = i;
                tx.instant();
            }
        })
        .on_press_tx(move |s: &mut State, tx| s.choose(Some(it.clone()), false, tx))
        .child(tile)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(item.title.clone()).font(l.font(14.0, if selected { 600.0 } else { 500.0 })).color(l.ink).truncate())
                .child(text(subtitle).font(l.font(11.5, 450.0)).color(l.muted).truncate()),
        );
    let current = matches!(&item.target, Target::Mod(m) if crate::appearance::is_active(s, m));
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
    if selected {
        // Small text in a light theme's accent is too faint on cream; the row's fill carries it.
        let action_ink = if l.dark { l.accent } else { l.ink.alpha(0.72) };
        r = r
            .fill(l.accent.alpha(if l.dark { 0.16 } else { 0.13 }))
            .child(text(if current { "Current" } else { action }).font(l.font(11.5, 600.0)).color(action_ink))
            .child(icon(if current { &icons::CHECK } else { &icons::RETURN }, 14.0).color(action_ink));
    }
    r
}

/// Keys while the field has focus: arrows move, Return opens, Right/Tab accept inline completion,
/// Backspace dismisses inline completion first, Escape closes.
fn field_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let plain = !ev.mods.cmd && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.shift;
    match ev.key {
        Key::Down => {
            let n = s.results().len();
            s.bar.sel = if n == 0 { 0 } else { (s.bar.sel + 1) % n };
        }
        Key::Up => {
            let n = s.results().len();
            s.bar.sel = if n == 0 { 0 } else { (s.bar.sel + n - 1) % n };
        }
        Key::Right | Key::Tab if plain => {
            if s.bar.sel != 0 {
                return false;
            }
            let Some(comp) = s.inline_completion() else { return false };
            let mut q = rune::TextEdit::new(&comp.host);
            q.focused = true;
            s.bar.query = q;
            s.bar.last_len = comp.host.len();
            s.bar.completion_dismissed = false;
            s.bar.sel = 0;
            crate::suggest::sync(s);
        }
        Key::Backspace if plain => {
            if s.bar.sel != 0 || s.inline_completion().is_none() {
                return false;
            }
            s.bar.completion_dismissed = true;
            s.bar.sel = 0;
        }
        Key::Enter => {
            let items = s.results();
            let n = items.len();
            let pick = items.get(s.bar.sel.min(n.saturating_sub(1))).cloned();
            if ev.mods.cmd && ev.mods.shift {
                s.choose_private(pick, tx);
            } else {
                s.choose(pick, ev.mods.cmd, tx);
            }
            return true;
        }
        Key::Escape => {
            s.close_bar(tx);
            return true;
        }
        _ => {
            // The bar's own key (⌘T, or whatever keys.toml gives it) closes it again.
            if crate::chord_of(ev).is_some_and(|c| s.keymap.lookup(&c) == Some("bar.open")) {
                s.close_bar(tx);
                return true;
            }
            return false;
        }
    }
    tx.instant();
    true
}

/// Keys that reach the bar window outside the field.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    field_key(s, ev, tx)
}

/// The bar window gained or lost focus. Losing it is settled in [`settle_focus`], a moment later.
pub fn on_focus(s: &mut State, focused: bool, tx: &mut Tx) {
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
        if let Some(w) = &s.bar_window {
            crate::overlay::show(s.engine.as_mut(), w, true); // sweep: allow, needs the bar's own window (bar_window), which a headless run has none of; check-live-focus.sh run 2 opens the bar over the page
        }
    } else {
        s.close_bar(tx);
    }
    true
}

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
    fn inline_completion_accepts_on_right_and_tab_and_dismisses_before_deleting_on_backspace() {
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

        // Tab also accepts inline completion.
        let mut rt2 = bar_with_github_history();
        press(&mut rt2, Key::Text("g".into()));
        press(&mut rt2, Key::Text("i".into()));
        assert_eq!(rt2.state.inline_completion().map(|c| c.host), Some("github.com".into()));
        press(&mut rt2, Key::Tab);
        assert_eq!(rt2.state.bar.query.text, "github.com");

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

        // Moving selection down keeps rows stable (no list jump) and hides the ghost suffix,
        // so Down selects row 1 (anomalyco/rune tab) and Down again selects row 2 (Search "gi").
        press(&mut rt, Key::Down);
        assert_eq!(rt.state.bar.sel, 1);
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("bar-completion")));
        press(&mut rt, Key::Down);
        assert_eq!(rt.state.bar.sel, 2);
        press(&mut rt, Key::Enter);
        assert!(rt.state.b.active_tab().unwrap().url.starts_with("https://duckduckgo.com/?q=gi"));

        // Typing a space turns off inline completion.
        let mut rt2 = bar_with_github_history();
        press(&mut rt2, Key::Text("g".into()));
        press(&mut rt2, Key::Text("i".into()));
        press(&mut rt2, Key::Text(" ".into()));
        assert_eq!(rt2.state.inline_completion(), None);
    }
}
