//! The command bar (Cmd+T, Cmd+L): its own transparent window over the page, so the panel's
//! system material blurs the live page behind it.

use lointain_core::commands::{Action, Item, Kind, Target};
use lointain_core::scope::{self, BarScope, CommandScope, FollowupItem, FollowupTarget, SearchTarget, VisualMode};
use rune::{Color, Cursor, Cx, El, Key, KeyEvent, Span, Spring, Transition, Tx, col, el, icon, rich, row, text, text_input};

use crate::icons;
use crate::look::{Edges, Look, ModeTone};
use crate::state::{BarMode, State};
use crate::view::look;

pub const INPUT: &str = "bar-input";
/// A follow-up row (title above its subtitle).
const ROW: f32 = 46.0;
/// A result row: one line, the detail beside the title.
const RESULT_ROW: f32 = 36.0;
/// A section heading above a kind's rows ("TABS", "COMMANDS").
const SECTION: f32 = 24.0;

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let l = look(s);
    cx.focus_ring(2.0, 2.0, l.accent);
    let root = col().w_full().h_full().key("bar-root");
    if !s.bar.open {
        return root;
    }
    if s.bar.mode == BarMode::Find {
        if s.settings_active() {
            return root;
        }
        return root.child(crate::find::view(s, &l));
    }
    let scoped = s.bar.scope.as_ref();
    let (items, followups) = if scoped.is_some() {
        (vec![], s.scope_items())
    } else {
        (s.results(), vec![])
    };
    let count = if scoped.is_some() { followups.len() } else { items.len() };
    let sel = s.bar.sel.min(count.saturating_sub(1));
    let completion = (scoped.is_none() && sel == 0).then(|| s.inline_completion()).flatten();
    let vmode = scope::visual_mode(scoped, items.get(sel), &s.bar.query.text, sel);
    let tone = tone_for(&l, vmode);
    let input_font = if scoped.is_some() {
        l.font(17.0, 450.0).tracking(-0.15)
    } else {
        l.font(19.0, 450.0).tracking(-0.2)
    };

    let placeholder: String = match scoped {
        Some(sc) => scope::placeholder(sc, !s.bar.saved_query.trim().is_empty()).into(),
        None => match (s.bar.mode, s.b.in_private()) {
            (BarMode::Edit, _) => "Enter an address",
            (BarMode::SplitWith, _) => "Which tab goes beside this one?",
            (BarMode::NewSplit, true) => "Open beside this tab, privately",
            (BarMode::NewSplit, false) => "Open beside this tab: search or type an address",
            (_, true) => "Search or open a page, privately",
            _ => "Search, open a tab, or run a command",
        }
        .into(),
    };

    let active_row_key = (count > 0).then(|| if scoped.is_some() { format!("followup-{sel}") } else { format!("result-{sel}") });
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
            s.bar.sel = 0;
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
        .on_key_up(|s: &mut State, ev: &KeyEvent, _| {
            if ev.key == Key::Backspace {
                s.bar.pop_swallow_repeat = false;
            }
            false
        });
    if let Some(ak) = active_row_key {
        field = field.active_descendant(ak);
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

    let mut head = row().w_full().px(18.0).gap(12.0).center_y();
    if let Some(sc) = scoped {
        head = head.child(scope_chip(s, &l, sc, tone.unwrap_or_else(|| l.quiet_tone()))).child(input_slot);
    } else {
        head = head.child(leading_glyph(s, &l, vmode, items.get(sel), tone)).child(input_slot);
    }

    let can_scope_mode = matches!(s.bar.mode, BarMode::NewTab | BarMode::Edit | BarMode::NewSplit);
    // Right-hand header indicator: the Back cue while scoped, or how many rows match once something
    // is typed. No mode pill: the selected row's verb says what Enter does.
    if scoped.is_some() {
        head = head.child(
            row()
                .key("scope-back")
                .role("button")
                .label("Back")
                .shrink_by(0.0)
                .size(28.0, 24.0)
                .center()
                .radius(6.0)
                .fill(l.ink.alpha(0.06))
                .hover_fill(l.ink.alpha(0.11))
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.pop_bar_scope();
                    tx.instant();
                })
                .child(icon(&icons::BACKSPACE, 14.0).color(l.muted)),
        );
    } else if !s.bar.query.text.trim().is_empty() && count > 0 {
        let n = format!("{count} result{}", if count == 1 { "" } else { "s" });
        head = head.child(text(n).key("bar-count").font(l.font(11.5, 500.0)).color(l.muted).shrink_by(0.0));
    }
    // The selected command's Tab follow-up, offered on its row.
    let can_tab = scoped.is_none()
        && can_scope_mode
        && completion.is_none()
        && !(s.bar.query.text.trim().is_empty() && sel == 0)
        && items.get(sel).is_some_and(|it| scope::command_scope_for_item(it).is_some());

    // Only editing the address or split entry needs its extra mode tag.
    let badge = match s.bar.mode {
        BarMode::Edit => Some("This tab"),
        // Splitting: what you pick opens beside the page on screen.
        BarMode::SplitWith | BarMode::NewSplit => Some("Beside this tab"),
        _ => None,
    };
    if let Some(b) = badge {
        head = head.child(row().key("mode-badge").shrink_by(0.0).h(22.0).px(8.0).gap(6.0).center_y().radius(6.0).fill(l.accent.alpha(0.18)).child(icon(&icons::SPLIT, 12.0).color(l.accent)).child(text(b).font(l.font(11.0, 650.0)).color(l.accent)));
    }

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
    let room = (bottom - top - 58.0 - 1.0 - 32.0 - 10.0).max(ROW * 2.0 + 12.0);
    let row_h = if scoped.is_some() { ROW } else { RESULT_ROW };
    let mut list = col().w_full().padding(6.0).gap(1.0).role("listbox").label("Results");
    let mut extra_h: f32 = 12.0; // top + bottom 6pt list padding
    if scoped.is_some() {
        let unfiltered = s.bar.query.text.trim().is_empty();
        let mut last_group: Option<&'static str> = None;
        for (i, item) in followups.iter().enumerate() {
            if unfiltered && item.group != last_group && let Some(g) = item.group {
                if last_group.is_some() {
                    list = list.child(el().key(format!("group-div-{g}")).w_full().h(1.0).mt(4.0).mb(2.0).fill(l.line));
                    extra_h += 8.0;
                }
                list = list.child(
                    row()
                        .key(format!("group-{g}"))
                        .w_full()
                        .px(10.0)
                        .pt(if last_group.is_some() { 4.0 } else { 2.0 })
                        .pb(2.0)
                        .child(text(g).font(l.label()).color(l.muted)),
                );
                extra_h += 22.0;
                last_group = Some(g);
            }
            list = list.child(followup_row(s, &l, item, i, i == sel, tone));
        }
        if followups.is_empty() {
            let msg = scoped
                .and_then(|sc| scope::empty_prompt(sc, &s.config.search.name))
                .unwrap_or_else(|| "No matching options. Clear the filter to see all.".into());
            list = list.child(row().key("empty-followups").h(ROW).px(14.0).center_y().child(text(msg).font(l.body()).color(l.muted)));
        }
    } else {
        // The top hit, then one heading per kind; `results` already keeps each kind's rows together.
        let top_hit = s.bar_top_hit() && s.bar.mode != BarMode::SplitWith;
        let mut last_kind: Option<Kind> = None;
        for (i, item) in items.iter().enumerate() {
            if (top_hit && i <= 1) || last_kind != Some(item.kind) {
                let label = if top_hit && i == 0 { "Top hit" } else { item.kind.section() };
                if i > 0 {
                    list = list.child(el().key(format!("section-div-{label}")).w_full().h(1.0).mt(4.0).mb(4.0).fill(l.line));
                    extra_h += 9.0;
                }
                list = list.child(
                    row()
                        .key(format!("section-{label}"))
                        .w_full()
                        .h(SECTION)
                        .px(10.0)
                        .center_y()
                        .child(text(label.to_uppercase()).font(l.label()).color(l.muted)),
                );
                extra_h += SECTION;
                last_kind = Some(item.kind);
            }
            list = list.child(result_row(s, &l, item, i, i == sel, can_tab && i == sel));
        }
        if items.is_empty() {
            list = list.child(row().key("empty-results").h(ROW).px(14.0).center_y().child(text("Type to search the web, your tabs and commands").font(l.body()).color(l.muted)));
        }
    }

    let content_h = (count as f32) * (row_h + 1.0) + extra_h;
    let list_scrolls = content_h > room;
    let list = col().w_full().max_h(room).scroll(rune::ScrollSpec::default()).child(list);
    let splitting = matches!(s.bar.mode, BarMode::SplitWith | BarMode::NewSplit);
    let appearance_sel = if scoped.is_some() {
        followups.get(sel).is_some_and(|it| matches!(&it.target, FollowupTarget::Mod(m) if crate::appearance::is_row(m)))
    } else {
        items.get(sel).is_some_and(|it| matches!(&it.target, Target::Mod(m) if crate::appearance::is_row(m)))
    };
    let enter_verb = if let Some(it) = followups.get(sel) {
        it.action_label.to_ascii_lowercase()
    } else if splitting {
        "open beside".into()
    } else if appearance_sel {
        "apply".into()
    } else {
        match items.get(sel) {
            Some(i) if i.kind == Kind::Search => "search".into(),
            Some(i) if matches!(&i.target, Target::Mod(m) if m.starts_with("ext:")) => {
                let is_open = match &i.target {
                    Target::Mod(m) => crate::extensions::id_for_command(s, m)
                        .and_then(|id| crate::extensions::existing_tab_in_space(s, id))
                        .is_some(),
                    _ => false,
                };
                if is_open { "switch".into() } else { "open".into() }
            }
            Some(i) if i.kind == Kind::Command => "run".into(),
            Some(i)
                if i.kind == Kind::Open
                    && s.config.downloads.preview_pdfs
                    && matches!(&i.target, Target::Open(u) if lointain_core::url::is_pdf_url(u)) =>
            {
                "preview".into()
            }
            _ => "open".into(),
        }
    };
    let command_sel = scoped.is_none() && items.get(sel).is_some_and(|i| i.kind == Kind::Command);
    let mut foot = row()
        .w_full()
        .h(32.0)
        .px(16.0)
        .gap(14.0)
        .center_y()
        .fill(l.ink.alpha(0.035));
    if count > 1 {
        foot = foot.child(hint(&l, "↑↓", if list_scrolls { "scroll" } else { "move" }));
    }
    if count > 0 {
        foot = foot.child(hint(&l, "↵", &enter_verb));
    }
    if let Some(sc) = scoped {
        if matches!(sc, BarScope::SearchQuery { target: SearchTarget::Site(_) }) && count > 0 && !s.b.in_private() {
            foot = foot.child(hint(&l, "⇧⌘↵", "private"));
        }
        foot = foot.child(el().grow(1.0)).child(hint(&l, "⌫ / esc", "back"));
    } else {
        if !splitting && !appearance_sel && !command_sel {
            foot = foot.child(hint(&l, "⌘↵", "new tab"));
            // Inside private browsing everything opens privately already.
            if !s.b.in_private() {
                foot = foot.child(hint(&l, "⇧⌘↵", "private"));
            }
        }
        if let Some(verb) = if completion.is_some() && sel == 0 {
            Some("complete")
        } else if can_scope_mode {
            scope::tab_hint(items.get(sel), &s.bar.query.text, sel)
        } else {
            None
        } {
            foot = foot.child(hint(&l, "⇥", verb));
        }
        foot = foot.child(el().grow(1.0)).child(hint(&l, "esc", "close"));
    }

    let blur = s.theme.effects.bar_blur && !cx.system_reduced_transparency() && !appearance_sel;
    let glass = if blur { l.surface.alpha(if l.dark { 0.88 } else { 0.91 }) } else { l.surface };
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
        .child(el().key("bar-sep").w_full().h(1.0).fill(l.line))
        .child(list.key("bar-list"))
        .child(foot.key("bar-foot"));
    let mut glass_layer = col()
        .w_full()
        .radius(r)
        .clip_rounded(r)
        .child(content);
    if blur {
        glass_layer = glass_layer.system_material(rune::SystemMaterial::Popover);
    }
    let bar_w = s
        .slot
        .map(|slot| (slot[0] + slot[2] - 32.0).min(s.theme.layout.bar_width).max(360.0))
        .unwrap_or(s.theme.layout.bar_width);
    let mut panel = col()
        .key("bar")
        .role("dialog")
        .label("Command bar")
        .w(bar_w)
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
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.close_bar(tx)) // sweep: allow, one of a pair with the modal's close above; a_click_outside_closes_the_bar checks the pair
        .items_center()
        .pt(top)
        .child(panel)
}

/// A small key cap ("esc", "⌘T").
pub fn key_cap(l: &crate::look::Look, keys: &str) -> El {
    row().h(20.0).px(6.0).center_y().radius(5.0).border(1.0, l.line).child(text(keys.to_string()).font(l.font(11.0, 600.0)).color(l.muted))
}

fn hint(l: &crate::look::Look, keys: &str, what: &str) -> El {
    row().key(format!("foot-{keys}")).gap(6.0).center_y().child(key_cap(l, keys)).child(text(what.to_string()).font(l.font(11.0, 500.0)).color(l.muted))
}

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
    // when Enter would destroy something.
    icon(glyph, 20.0).color(tone.map_or(l.accent, |t| t.ink)).key("mode-glyph").shrink_by(0.0)
}

fn scope_chip(s: &State, l: &Look, scope: &BarScope, tone: ModeTone) -> El {
    let label = scope::chip_label(scope, &s.bar.saved_query, s.b.in_private());
    // Minimalist icon composition for SearchQuery: magnifying glass + official site favicon (or Split/Mask).
    if let BarScope::SearchQuery { target } = scope {
        let mut chip = row()
            .key("scope-chip")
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
            SearchTarget::Site(name) => {
                if let Some(px) = icons::site_pixels(name) {
                    chip.child(icons::brand_el(px, 16.0, 4.0))
                } else {
                    chip.child(text(label).font(l.font(13.0, 650.0)).color(tone.ink).truncate())
                }
            }
        };
        return chip;
    }

    let (glyph, radius) = match scope {
        BarScope::SearchPicker => (&icons::SEARCH, 999.0),
        BarScope::SearchQuery { .. } => unreachable!(),
        BarScope::Command(CommandScope::Appearance) => (&icons::PALETTE, 8.0),
        BarScope::Command(CommandScope::SplitWith | CommandScope::NewTabInSplit) => (&icons::SPLIT, 8.0),
        BarScope::Command(CommandScope::DeleteSpace | CommandScope::ResetSettings) => (&icons::TRASH, 8.0),
        BarScope::Command(CommandScope::Zoom) => (&icons::ZOOM_IN, 8.0),
        BarScope::Command(CommandScope::Spaces) => (&icons::SPACE, 8.0),
        BarScope::Command(CommandScope::Extensions) => (&icons::PUZZLE, 8.0),
        BarScope::Command(CommandScope::NewSpace) => (&icons::PLUS, 8.0),
        BarScope::Command(CommandScope::Settings | CommandScope::SettingEdit(_)) => (&icons::SETTINGS, 8.0),
        BarScope::Command(CommandScope::Shortcuts | CommandScope::ShortcutEdit(_)) => (&icons::KEYBOARD, 8.0),
        BarScope::Command(_) => (&icons::COMMAND, 8.0),
    };
    let chip = row()
        .key("scope-chip")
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
    if matches!(scope, BarScope::SearchPicker) && s.bar.saved_query.trim().is_empty() {
        chip
    } else if matches!(scope, BarScope::SearchPicker) {
        chip.child(el().w(1.0).h(12.0).fill(tone.border))
            .child(text(label).font(l.font(13.0, 650.0)).color(tone.ink).truncate())
    } else {
        chip.child(text(label).font(l.font(13.0, 650.0)).color(tone.ink).truncate())
    }
}

/// The 2pt marker at the selected row's leading edge (Quiet Ink).
fn marker(l: &Look, ink: Color, h: f32) -> El {
    el().key("row-marker").absolute(2.0, (h - 16.0) / 2.0).size(2.0, 16.0).radius(1.0).fill(if l.dark { ink } else { ink.alpha(0.9) })
}

fn result_row(s: &State, l: &crate::look::Look, item: &Item, i: usize, selected: bool, can_tab: bool) -> El {
    let danger = matches!(&item.target, Target::Action(Action::DeleteSpace | Action::EndPrivate));
    let tint = if danger {
        l.danger_tone().ink
    } else if selected {
        l.ink
    } else {
        l.muted
    };
    // Bare icons (Quiet Ink), drawn from the shared icon set: the action's own glyph, the
    // transparency level's glyph, a document for PDFs and files, the engine's favicon for a search.
    let fav = match &item.target {
        Target::Tab(id)
            if s.b.tab(*id).and_then(|t| crate::extensions::extension_id_of_url(&t.url)).is_some() =>
        {
            let ext_id = s.b.tab(*id).and_then(|t| crate::extensions::extension_id_of_url(&t.url)).unwrap();
            crate::extensions::glyph(s, l, ext_id, &item.title, 16.0)
        }
        Target::Tab(id) if s.icon(*id).is_some() => el().size(16.0, 16.0).radius(4.0).pixels(s.icon(*id).unwrap()),
        Target::Mod(m) if m.starts_with("ext:") => match crate::extensions::id_for_command(s, m) {
            Some(ext_id) => crate::extensions::glyph(s, l, ext_id, &item.title, 16.0),
            None => icon(&icons::PUZZLE, 16.0).color(tint),
        },
        Target::Mod(m) if crate::appearance::swatch_color(s, m).is_some() => el().size(14.0, 14.0).radius(7.0).fill(crate::appearance::swatch_color(s, m).unwrap()).border(1.0, l.line),
        Target::Mod(m) if crate::appearance::glass_level(m).is_some() => {
            let level = m.strip_prefix("look:glass:").unwrap_or("medium");
            icon(icons::for_glass(level), 16.0).color(tint)
        }
        Target::Mod(m) if crate::appearance::uses_palette_icon(m) => icon(&icons::PALETTE, 16.0).color(tint),
        Target::Mod(m) if m.starts_with("setting:") => icon(&icons::SETTINGS, 16.0).color(tint),
        Target::Action(action) => icon(icons::for_action(*action), 16.0).color(tint),
        Target::Open(u) if lointain_core::url::is_pdf_url(u) || lointain_core::url::is_file(u) => icon(&icons::DOCUMENT, 16.0).color(tint),
        _ if item.kind == Kind::Search && icons::site_pixels(&s.config.search.name).is_some() => {
            icons::brand_el(icons::site_pixels(&s.config.search.name).unwrap(), 16.0, 4.0)
        }
        _ => icon(icons::for_kind(item.kind), 16.0).color(tint),
    };
    let lead = row().size(20.0, 20.0).shrink_by(0.0).center().child(fav);
    let splitting = matches!(s.bar.mode, BarMode::SplitWith | BarMode::NewSplit);
    let hint_row = matches!(&item.target, Target::Mod(m) if crate::appearance::is_hint(m));
    let detail = if hint_row {
        "Type 3 or 6 hex digits, e.g. #F2A65A".to_string()
    } else if let Target::Mod(m) = &item.target
        && let Some(scope) = crate::appearance::subtitle_for(m)
    {
        scope.to_string()
    } else if let Target::Mod(m) = &item.target
        && let Some(ext_id) = crate::extensions::id_for_command(s, m)
    {
        if crate::extensions::existing_tab_in_space(s, ext_id).is_some() {
            "Extension · Tab open".to_string()
        } else {
            "Extension".to_string()
        }
    } else if item.kind == Kind::Command && item.subtitle == "Command" {
        // The section heading already says it.
        String::new()
    } else {
        item.subtitle.clone()
    };
    let action = match item.kind {
        Kind::Tab | Kind::Open | Kind::Search | Kind::History if splitting => "Open beside",
        Kind::Tab => "Switch to tab",
        Kind::Open if s.config.downloads.preview_pdfs && matches!(&item.target, Target::Open(u) if lointain_core::url::is_pdf_url(u)) => "Preview",
        Kind::Open => "Open",
        Kind::Search => "Search",
        Kind::History => "Open",
        Kind::Command if hint_row || matches!(&item.target, Target::Mod(m) if crate::settings::is_bar_error_row(m)) => "Keep typing",
        Kind::Command if matches!(&item.target, Target::Mod(m) if m.starts_with("ext:")) => "Open",
        Kind::Command => "Run",
        Kind::Space => "Go to space",
    };
    let it = item.clone();
    let mut words = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(text(item.title.clone()).font(l.font(13.5, if selected { 600.0 } else { 500.0 })).color(if danger && selected { tint } else { l.ink }).truncate().min_w(0.0).shrink_by(1.0));
    if !detail.is_empty() {
        words = words.child(text(detail).font(l.font(11.5, 450.0)).color(l.muted).truncate().min_w(0.0).shrink_by(4.0));
    }
    let mut r = row()
        .key(format!("result-{i}"))
        .role("option")
        .label(item.title.clone())
        .checked(selected)
        .w_full()
        .h(RESULT_ROW)
        .px(10.0)
        .gap(10.0)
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
        .on_press(move |s: &mut State, tx: &mut rune::Tx| s.choose(Some(it.clone()), false, tx))
        .child(lead)
        .child(words);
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
    let keys = s.item_keys(item);
    if !keys.is_empty() {
        r = r.child(key_cap(l, &keys).key(format!("result-keys-{i}")).shrink_by(0.0));
    }
    if selected {
        let action_ink = if danger { tint } else if l.dark { l.accent } else { l.ink.alpha(0.72) };
        r = r.fill(if danger { l.danger_tone().row_fill } else { l.wash(0.075) }).child(marker(l, if danger { tint } else { l.accent }, RESULT_ROW));
        if can_tab {
            // Tab opens this command's follow-up; clicking the cap does the same.
            let is_ext_row = matches!(&item.target, Target::Mod(m) if m.starts_with("ext:"));
            let tab_label = if is_ext_row { "all extensions" } else { "options" };
            r = r.child(
                row()
                    .key("mode-pill")
                    .role("button")
                    .label(if is_ext_row { "All extensions" } else { "Command options" })
                    .shrink_by(0.0)
                    .gap(5.0)
                    .center_y()
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        if s.enter_bar_scope() {
                            tx.instant();
                        }
                    })
                    .child(key_cap(l, "⇥"))
                    .child(text(tab_label).font(l.font(11.0, 500.0)).color(l.muted)),
            );
        }
        // The footer names what Enter does; the row says it in words only when it destroys something.
        if danger && !current {
            r = r.child(text(action).font(l.font(11.5, 600.0)).color(action_ink).shrink_by(0.0));
        }
        r = r.child(icon(if current { &icons::CHECK } else { &icons::RETURN }, 14.0).color(action_ink));
    }
    r
}

fn followup_row(s: &State, l: &Look, item: &FollowupItem, i: usize, selected: bool, scope_tone: Option<ModeTone>) -> El {
    let tone = if item.danger {
        Some(l.danger_tone())
    } else if item.target == FollowupTarget::Cancel {
        None
    } else {
        scope_tone
    };
    let active_tint = tone.map_or(l.accent, |t| t.ink);
    let muted_or_active = if selected { active_tint } else { l.muted };
    let fav = match &item.target {
        FollowupTarget::SplitWithTab(id) if s.icon(*id).is_some() => el().size(18.0, 18.0).radius(4.0).pixels(s.icon(*id).unwrap()),
        FollowupTarget::Mod(m) if m.starts_with("ext:") => match crate::extensions::id_for_command(s, m) {
            Some(ext_id) => crate::extensions::glyph(s, l, ext_id, &item.title, 18.0),
            None => icon(&icons::PUZZLE, 17.0).color(muted_or_active),
        },
        FollowupTarget::Mod(m) if crate::appearance::swatch_color(s, m).is_some() => el().size(16.0, 16.0).radius(8.0).fill(crate::appearance::swatch_color(s, m).unwrap()).border(1.0, l.line),
        FollowupTarget::Mod(m) if crate::appearance::glass_level(m).is_some() => {
            let level = m.strip_prefix("look:glass:").unwrap_or("medium");
            icon(icons::for_glass(level), 16.0).color(muted_or_active)
        }
        FollowupTarget::PickSearch(SearchTarget::Site(name)) => {
            if let Some(px) = scope::site_host(name).and_then(|h| s.host_icons.get(h)) {
                el().size(18.0, 18.0).radius(4.0).pixels(px)
            } else if let Some(px) = icons::site_pixels(name) {
                icons::brand_el(px, 18.0, 4.0)
            } else {
                icon(&icons::SEARCH, 17.0).color(muted_or_active)
            }
        }
        FollowupTarget::Search(_) => {
            let site_name = match s.bar.scope.as_ref() {
                Some(BarScope::SearchQuery { target: SearchTarget::Site(name) }) => *name,
                _ => s.config.search.name.as_str(),
            };
            match icons::site_pixels(site_name) {
                Some(px) => icons::brand_el(px, 18.0, 4.0),
                None => icon(icons::for_kind(item.kind), 17.0).color(muted_or_active),
            }
        }
        FollowupTarget::PickSearch(SearchTarget::Split) | FollowupTarget::SearchSplit(_) | FollowupTarget::SplitWithTab(_) => icon(&icons::SPLIT, 17.0).color(muted_or_active),
        FollowupTarget::PickSearch(SearchTarget::Private) | FollowupTarget::SearchPrivate(_) => icon(&icons::MASK, 17.0).color(muted_or_active),
        FollowupTarget::Action(action) => icon(icons::for_action(*action), 17.0).color(muted_or_active),
        FollowupTarget::ConfirmDeleteSpace | FollowupTarget::ConfirmResetSettings | FollowupTarget::ResetAllShortcuts => {
            icon(&icons::TRASH, 17.0).color(if selected { active_tint } else { l.danger_tone().ink })
        }
        FollowupTarget::EnterScope(CommandScope::Shortcuts | CommandScope::ShortcutEdit(_))
        | FollowupTarget::SetShortcut { .. } => icon(&icons::KEYBOARD, 17.0).color(muted_or_active),
        FollowupTarget::EnterScope(CommandScope::ResetSettings) => {
            icon(&icons::TRASH, 17.0).color(if selected { active_tint } else { l.danger_tone().ink })
        }
        FollowupTarget::EnterScope(CommandScope::Settings | CommandScope::SettingEdit(_))
        | FollowupTarget::SetConfig { .. }
        | FollowupTarget::SetSearchPreset { .. } => icon(&icons::SETTINGS, 17.0).color(muted_or_active),
        FollowupTarget::Cancel => icon(&icons::BACK, 16.0).color(if selected { l.ink } else { l.muted }),
        FollowupTarget::Prompt if matches!(s.bar.scope, Some(BarScope::Command(CommandScope::Appearance))) => icon(&icons::PALETTE, 17.0).color(muted_or_active),
        FollowupTarget::Prompt if matches!(s.bar.scope, Some(BarScope::Command(CommandScope::NewTabInSplit))) => icon(&icons::SPLIT, 17.0).color(muted_or_active),
        FollowupTarget::CreateSpace(_) => icon(&icons::PLUS, 17.0).color(muted_or_active),
        _ => icon(icons::for_kind(item.kind), 17.0).color(muted_or_active),
    };
    let tile = row().size(22.0, 22.0).shrink_by(0.0).center().child(fav);
    let it = item.clone();
    let mut text_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(text(item.title.clone()).font(l.font(14.0, if selected { 600.0 } else { 500.0 })).color(if item.danger && selected { l.danger_tone().ink } else { l.ink }).truncate());
    if !item.subtitle.is_empty() {
        text_col = text_col.child(text(item.subtitle.clone()).font(l.font(11.5, 450.0)).color(l.muted).truncate());
    }
    let mut r = row()
        .key(format!("followup-{i}"))
        .role("option")
        .label(item.title.clone())
        .checked(selected)
        .w_full()
        .h(ROW)
        .px(10.0)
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
    let current = matches!(&item.target, FollowupTarget::Mod(m) if crate::appearance::is_active(s, m))
        || item.action_label == "Current";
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
        let action_ink = tone.map_or_else(|| if l.dark { l.accent } else { l.ink.alpha(0.72) }, |t| t.ink);
        r = r.fill(tone.map_or(l.wash(0.075), |t| t.row_fill)).child(marker(l, tone.map_or(l.accent, |t| t.ink), ROW));
        if !current {
            if item.danger {
                r = r.child(text(item.action_label).font(l.font(11.5, 600.0)).color(action_ink));
            }
            r = r.child(icon(&icons::RETURN, 14.0).color(action_ink));
        }
    }
    r
}

/// Keys while the field has focus: arrows move (and scroll the active row into view), Return opens,
/// Right/Tab accept inline completion, Tab enters `SearchPicker` on an empty bar at row 0 or a
/// follow-up scope for any selected follow-up Command, Backspace dismisses inline completion or pops
/// an empty scope, and Escape pops one scope level or closes the bar.
fn field_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let plain = !ev.mods.cmd && !ev.mods.alt && !ev.mods.ctrl && !ev.mods.shift;
    let scoped = s.bar.scope.is_some();
    if ev.key != Key::Backspace {
        s.bar.pop_swallow_repeat = false;
    }
    match ev.key {
        Key::Down => {
            let n = if scoped { s.scope_items().len() } else { s.results().len() };
            s.bar.sel = if n == 0 { 0 } else { (s.bar.sel + 1) % n };
            if n > 0 {
                tx.scroll_into_view(if scoped { format!("followup-{}", s.bar.sel) } else { format!("result-{}", s.bar.sel) });
            }
        }
        Key::Up => {
            let n = if scoped { s.scope_items().len() } else { s.results().len() };
            s.bar.sel = if n == 0 { 0 } else { (s.bar.sel + n - 1) % n };
            if n > 0 {
                tx.scroll_into_view(if scoped { format!("followup-{}", s.bar.sel) } else { format!("result-{}", s.bar.sel) });
            }
        }
        Key::Right if plain => {
            if scoped || s.bar.sel != 0 {
                return false;
            }
            let Some(comp) = s.inline_completion() else { return false };
            accept_completion(s, &comp.host);
        }
        Key::Tab if plain => {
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
            if scoped {
                let items = s.scope_items();
                let n = items.len();
                let pick = items.get(s.bar.sel.min(n.saturating_sub(1))).cloned();
                s.choose_followup(pick, ev.mods.cmd, ev.mods.cmd && ev.mods.shift, tx);
                return true;
            }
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
            if scoped && s.pop_bar_scope() {
                if s.bar.scope.is_some() {
                    tx.scroll_into_view(format!("followup-{}", s.bar.sel));
                }
                tx.instant();
                return true;
            }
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

    fn type_text(rt: &mut Runtime<State>, s: &str) {
        for c in s.chars() {
            press(rt, Key::Text(c.to_string()));
        }
    }

    #[test]
    fn tab_on_empty_bar_opens_search_picker_and_typed_search_has_no_pill_or_tab_scope() {
        let mut rt = bar_with_github_history();

        // 1. Typing a plain search query stays quiet: a bare glyph, no stripe, no pill; the rows sit
        //    under their section heading with a count on the right; Tab opens no search follow-up.
        type_text(&mut rt, "rust async");
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("mode-stripe")), "no mode stripe");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("mode-glyph")));
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("section-Top hit")), "the search row leads as the top hit");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("bar-count")), "result count in the header");
        assert!(!rt.elements().iter().any(|e| e.key.as_deref() == Some("mode-pill")), "no pill when typing a plain search");
        press(&mut rt, Key::Tab);
        assert_eq!(rt.state.bar.scope, None, "Tab on typed search does not enter a search scope");

        // 2. Empty bar + Tab opens SearchPicker; Backspace or Escape pops back to empty bar.
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Tab);
        assert_eq!(rt.state.bar.scope, Some(BarScope::SearchPicker));
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("scope-chip")));
        press(&mut rt, Key::Backspace);
        assert_eq!(rt.state.bar.scope, None);
        assert!(rt.state.bar.open);

        // 3. Empty bar -> Tab -> "wiki" -> Enter locks Wikipedia chip; Backspace pops to SearchPicker;
        //    Escape pops to unscoped; second Escape closes.
        press(&mut rt, Key::Tab);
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

        // 4. Full flow: Empty bar -> Tab -> "wiki" -> Enter -> type "hello" -> Esc preserves "hello"
        //    AND keeps Wikipedia highlighted (never silently switches to Google) -> type "goog" ->
        //    Enter runs Google search immediately in ONE keystroke (matching the "Search" label)!
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0 / 60.0);
        press(&mut rt, Key::Tab);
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
        press(&mut rt, Key::Tab);
        type_text(&mut rt, "rust");
        press(&mut rt, Key::Enter);
        assert!(!rt.state.bar.open);
        assert_eq!(rt.state.b.active_tab().unwrap().url, "https://duckduckgo.com/?q=rust");
    }

    #[test]
    fn round1_regressions_delete_no_hold_backspace_hex_prompt_narrow_scroll_and_split() {
        // 1. Delete space: typing "no" + Enter cancels safely instead of deleting; "del" keeps Cancel.
        let mut rt = bar_with_github_history();
        let before_spaces = rt.state.b.spaces.len();
        type_text(&mut rt, "delete this space");
        press(&mut rt, Key::Tab);
        type_text(&mut rt, "del");
        assert!(rt.state.scope_items().iter().any(|r| r.target == FollowupTarget::Cancel), "del never removes Cancel");
        press(&mut rt, Key::Escape);
        press(&mut rt, Key::Tab);
        type_text(&mut rt, "no");
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.b.spaces.len(), before_spaces, "typing 'no' + Enter must NOT delete the space");

        // 2. Holding Backspace through a scoped input pops back to exact prior query without eating it.
        let mut rt2 = bar_with_github_history();
        type_text(&mut rt2, "new space");
        press(&mut rt2, Key::Tab);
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
        press(&mut rt3, Key::Tab);
        type_text(&mut rt3, "#12");
        press(&mut rt3, Key::Enter);
        assert!(rt3.state.bar.open && rt3.state.bar.scope == Some(BarScope::Command(CommandScope::Appearance)));
        assert_eq!(rt3.state.bar.query.text, "#12");

        // 4. New tab in split is a real reversible scope chip (Esc restores prior query).
        let mut rt4 = bar_with_github_history();
        type_text(&mut rt4, "new tab in split");
        press(&mut rt4, Key::Tab);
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
        press(&mut rt5, Key::Tab);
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
        press(&mut rt, Key::Tab);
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
        press(&mut rt3, Key::Tab);
        type_text(&mut rt3, long);
        let elems3 = rt3.elements();
        let bar_r3 = elems3.iter().find(|e| e.key.as_deref() == Some("bar")).unwrap().rect;
        let back_r3 = elems3.iter().find(|e| e.key.as_deref() == Some("scope-back")).unwrap().rect;
        assert!(bar_r3[0] >= 0.0 && bar_r3[0] + bar_r3[2] <= 720.0, "bar fits inside 720px window: {bar_r3:?}");
        assert!(back_r3[0] + back_r3[2] <= bar_r3[0] + bar_r3[2] - 16.0, "Back stays inside narrow bar: {back_r3:?} vs {bar_r3:?}");
    }

    #[test]
    fn tab_on_commands_runs_tailored_followups_and_clickable_mode_pill() {
        // 1. New space: Tab -> type "Design" -> Enter creates a space named "Design".
        let mut rt = bar_with_github_history();
        type_text(&mut rt, "new space");
        press(&mut rt, Key::Tab);
        assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::NewSpace)));
        type_text(&mut rt, "Design");
        press(&mut rt, Key::Enter);
        assert!(!rt.state.bar.open);
        assert_eq!(rt.state.b.current().name, "Design");

        // 2. Colour & transparency: Tab -> all 10 items (6 swatches + 4 glass) + live preview.
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "colour");
        // Clicking the mode-pill also enters the scope.
        rt.click("mode-pill");
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::Appearance)));
        let rows = rt.state.scope_items();
        assert_eq!(rows.len(), 10, "6 swatches + 4 transparency levels all reachable");
        assert!(rows.iter().any(|r| r.title == "High"));
        press(&mut rt, Key::Down);
        press(&mut rt, Key::Down);
        assert_eq!(crate::appearance::preview_colour(&rt.state).as_deref(), Some(rt.state.theme.space_color(2)));
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.b.current().hue, 2);

        // 3. Delete space: Tab -> Down to Cancel -> Enter pops without deleting.
        let before_spaces = rt.state.b.spaces.len();
        rt.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
        rt.frame(1.0 / 60.0);
        type_text(&mut rt, "delete this space");
        press(&mut rt, Key::Tab);
        assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::DeleteSpace)));
        press(&mut rt, Key::Down);
        press(&mut rt, Key::Enter);
        assert_eq!(rt.state.b.spaces.len(), before_spaces, "Cancel leaves space intact");
        assert!(rt.state.bar.open && rt.state.bar.scope.is_none());
    }

    #[test]
    fn round2_regressions_tab_on_selected_row_zoom_chip_and_single_step_commands() {
        // 1. F1: Arrowing down to a follow-up command below row 0 and pressing Tab enters that scope.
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
        press(&mut rt, Key::Tab);
        assert_eq!(
            rt.state.bar.scope,
            Some(BarScope::Command(CommandScope::NewSpace)),
            "Tab enters scope for the highlighted row, not only row 0"
        );

        // 2. F4: One-step command ("reload") has no Tab follow-up.
        let mut rt2 = bar_with_github_history();
        type_text(&mut rt2, "reload");
        press(&mut rt2, Key::Tab);
        assert_eq!(rt2.state.bar.scope, None, "one-step command does not enter a dead scope");

        // 3. Round 3 F1: Split search step hides ⇧⌘↵ private hint; Google engine step shows it.
        let mut rt3 = bar_with_github_history();
        press(&mut rt3, Key::Tab);
        type_text(&mut rt3, "split");
        press(&mut rt3, Key::Enter);
        type_text(&mut rt3, "cats");
        let split_texts: Vec<String> = rt3.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(!split_texts.iter().any(|t| t == "⇧⌘↵"), "Split search step hides ⇧⌘↵ private hint: {split_texts:?}");

        let mut rt3b = bar_with_github_history();
        press(&mut rt3b, Key::Tab);
        press(&mut rt3b, Key::Enter); // Google
        type_text(&mut rt3b, "cats");
        let google_texts: Vec<String> = rt3b.elements().into_iter().filter_map(|e| e.text).collect();
        assert!(google_texts.iter().any(|t| t == "⇧⌘↵"), "Google search step shows ⇧⌘↵ private hint: {google_texts:?}");

        // 4. Round 3 F2: Held Backspace repeats never wipe restored query; release + fresh tap deletes immediately.
        let mut rt4 = bar_with_github_history();
        type_text(&mut rt4, "new space");
        press(&mut rt4, Key::Tab);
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
        press(&mut rt6, Key::Tab);
        let elems6 = rt6.elements();
        let list6 = elems6.iter().find(|e| e.key.as_deref() == Some("bar-list")).unwrap().rect;
        let last6 = elems6.iter().find(|e| e.key.as_deref() == Some("followup-5")).unwrap().rect;
        assert!(last6[1] + last6[3] <= list6[1] + list6[3] + 1.0,
            "all 6 SearchPicker rows fit inside bar-list at 720x480: last={last6:?} list={list6:?}");

        // 7. Round 3 F8: Resting motionless pointer on row 2 does not steal selection when Tab opens SearchPicker.
        let mut rt7 = bar_with_github_history();
        let r2 = rt7.elements().into_iter().find(|e| e.key.as_deref() == Some("result-2")).unwrap().rect;
        rt7.pointer_move(r2[0] + 20.0, r2[1] + 10.0);
        rt7.frame(1.0 / 60.0);
        // Return selection to row 0 via keyboard while leaving pointer resting on row 2, then press Tab.
        rt7.state.bar.sel = 0;
        rt7.frame(1.0 / 60.0);
        press(&mut rt7, Key::Tab);
        assert_eq!(rt7.state.bar.scope, Some(BarScope::SearchPicker));
        assert_eq!(rt7.state.bar.sel, 0, "resting pointer must not steal SearchPicker row 0 selection");
    }
}
