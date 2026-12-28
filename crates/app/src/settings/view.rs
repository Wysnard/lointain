pub(super) use lointain_ui::inputs::{Segmented, Switch, accent_words, active_accent, muted_fg, quiet_line};
use lointain_ui::card::{self, Card, ControlRow, EmptyState};
use lointain_ui::field::Field;
use lointain_ui::labels::Message;
use lointain_ui::button::{Button, IconButton};

use super::*;

// ---- colour helpers -----------------------------------------------------------------------------

pub(super) fn err_fg(l: &Look) -> Color {
    if l.dark { color("#F28B82") } else { color("#C5221F") }
}

pub(super) fn err_bg(l: &Look) -> Color {
    err_fg(l).alpha(if l.dark { 0.16 } else { 0.09 })
}

pub(super) fn err_border(l: &Look) -> Color {
    err_fg(l).alpha(if l.dark { 0.55 } else { 0.45 })
}

/// Crisp card outline matching `border-on-surface/10` on Air and theme line in dark mode.
pub(super) fn card_border(l: &Look) -> Color {
    if l.dark { l.line } else { l.ink.alpha(0.10) }
}

/// Subtle fill wash paired with `active_accent(l)`.
fn active_tint_bg(l: &Look) -> Color {
    if l.dark {
        return l.space.alpha(0.20);
    }
    let lab = l.space.to_oklab();
    let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
    if chroma < 0.04 { color(&l.t.colors.query).alpha(0.18) } else { l.space.alpha(0.18) }
}

/// Formats a filesystem path cleanly for display, resolving `..` when possible and shortening
/// `$HOME` to `~`.
pub(super) fn display_path(path: &std::path::Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
        && let Ok(rest) = resolved.strip_prefix(&home)
    {
        return format!("~/{}", rest.display());
    }
    resolved.display().to_string()
}

// ---- view ---------------------------------------------------------------------------------------

/// Renders the Settings tab inside Lointain's page card (or inside one pane of a split).
pub fn view(s: &State, l: &Look, reduced_transparency: bool, width_override: Option<f32>) -> El {
    let card_w = width_override.unwrap_or_else(|| s.slot.map(|r| r[2]).unwrap_or(1040.0));
    let compact = card_w < 680.0;
    let narrow = card_w < 420.0;
    let content_w = if compact { card_w } else { (card_w - 204.0 - 1.0).max(0.0) };
    let query = s.settings.search.text.trim().to_ascii_lowercase();
    let searching = !query.is_empty();

    let divider = quiet_line(l);
    let header = header_bar(s, l, compact, narrow);
    let body = if compact {
        let pills = compact_nav(s, l, narrow, card_w < 520.0);
        let content = content_pane(s, l, reduced_transparency, &query, searching, true, narrow, content_w);
        col().w_full().min_w(0.0).grow(1.0).min_h(0.0).child(pills).child(el().w_full().h(1.0).fill(divider)).child(content)
    } else {
        let rail = nav_rail(s, l);
        let content = content_pane(s, l, reduced_transparency, &query, searching, false, false, content_w);
        row().w_full().min_w(0.0).grow(1.0).min_h(0.0).child(rail).child(el().w(1.0).h_full().fill(divider)).child(content)
    };

    col()
        .key("settings-root")
        .role("region")
        .label("Lointain Settings")
        .grow(1.0)
        .w_full()
        .min_w(0.0)
        .h_full()
        .radius(s.theme.radius.page)
        .clip_rounded(s.theme.radius.page)
        .fill(l.page)
        .shade(if s.b.in_private() { Some(crate::private::page_glow(l)) } else { l.shadow_page })
        .edge(if s.b.in_private() { crate::private::page_edge(l) } else { l.border_page })
        .child(header)
        .child(el().w_full().h(1.0).fill(divider))
        .child(body)
}

// ---- Header, nav rail & compact nav -------------------------------------------------------------

fn header_bar(s: &State, l: &Look, compact: bool, narrow: bool) -> El {
    let badge_bg = if l.dark { l.space.alpha(0.24) } else { l.wash(0.105) };
    let badge_fg = if l.dark { l.space } else { l.ink.alpha(0.68) };
    let badge = row()
        .key("settings-header-badge")
        .size(24.0, 24.0)
        .center()
        .radius(6.0)
        .fill(badge_bg)
        .child(icon(&icons::SETTINGS, 14.5).color(badge_fg));

    let mut search_box = Field::new(l, "settings-search", "Search settings", &s.settings.search)
        .placeholder(if narrow { "Search…" } else { "Search settings…" })
        .small()
        .icon(&icons::SEARCH)
        .autofocus(true)
        .on_change(|s: &mut State, tx| {
            ensure_settings_active(s);
            s.settings.recording_key = None;
            s.settings.pending_conflict = None;
            tx.instant();
        })
        .on_key(|s: &mut State, ev, tx| {
            let clears = ev.key == Key::Escape && !s.settings.search.text.is_empty();
            if clears {
                s.settings.search = TextEdit::new("");
                tx.animated();
            }
            clears
        })
        .edit(|s: &mut State| &mut s.settings.search)
        .key("settings-search-box");
    search_box = if narrow {
        search_box.grow(1.0).min_w(0.0)
    } else if compact {
        search_box.grow(1.0).min_w(0.0).max_w(220.0)
    } else {
        search_box.w(240.0)
    };
    if !s.settings.search.text.is_empty() {
        search_box = search_box.child(
            IconButton::new(l, &icons::CLOSE, "Clear search").small().press(|s: &mut State, tx: &mut rune::Tx| {
                s.settings.search = TextEdit::new("");
                tx.animated();
            }).key("settings-search-clear"),
        );
    }

    let mut bar = row()
        .key("settings-header")
        .w_full()
        .min_w(0.0)
        .h(if compact { 44.0 } else { 50.0 })
        .px(if narrow { 10.0 } else if compact { 12.0 } else { 20.0 })
        .gap(if narrow { 8.0 } else { 12.0 })
        .center_y()
        .fill(l.wash(0.025));

    if narrow {
        bar = bar.child(badge).child(search_box);
        return bar;
    }

    let title_group = row()
        .gap(8.0)
        .center_y()
        .child(badge)
        .child(text("Settings").font(l.font(if compact { 14.5 } else { 15.5 }, 650.0).tracking(-0.2)).color(l.ink));
    bar = bar.child(title_group);

    // Non-error confirmation pill in wide header (auto-fades after 3s in poll).
    if !compact
        && let Some(fb) = &s.settings.feedback
        && !fb.is_err
    {
        let pill_bg = if l.dark { l.space.alpha(0.22) } else { l.wash(0.105) };
        let pill_fg = l.ink;
        bar = bar.child(
            row()
                .key("settings-feedback")
                .h(24.0)
                .px(10.0)
                .gap(5.0)
                .center_y()
                .radius(12.0)
                .fill(pill_bg)
                .child(icon(&icons::CHECK, 11.5).color(if l.dark { l.space } else { muted_fg(l) }))
                .child(text(fb.msg.clone()).font(l.font(12.0, 500.0)).color(pill_fg).truncate()),
        );
    }

    bar.child(spacer()).child(search_box)
}

fn nav_rail(s: &State, l: &Look) -> El {
    let mut rail = col()
        .key("settings-nav")
        .role("tablist")
        .focus_group()
        .label("Settings sections")
        .w(204.0)
        .h_full()
        .px(10.0)
        .py(16.0)
        .gap(3.0)
        .fill(l.wash(0.025));

    let searching = !s.settings.search.text.trim().is_empty();
    for sec in Section::ALL {
        let active = !searching && s.settings.section == sec;
        let mut item = row()
            .key(format!("settings-nav-{}", sec.id()))
            .role("tab")
            .focusable(true)
            .focus_selected(active)
            .label(sec.title().to_string())
            .w_full()
            .h(34.0)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(s.theme.radius.control)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| switch_section(s, sec, tx))
            .on_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Down => {
                    if sec == Section::Extensions {
                        tx.focus("settings-chrome-privacy", true);
                    } else {
                        let next = sec.step(1);
                        switch_section(s, next, tx);
                        tx.focus(format!("settings-nav-{}", next.id()), true);
                    }
                    true
                }
                Key::Up => {
                    let prev = sec.step(-1);
                    switch_section(s, prev, tx);
                    tx.focus(format!("settings-nav-{}", prev.id()), true);
                    true
                }
                _ => false,
            });
        let fg = if active { l.ink } else { l.ink.alpha(0.82) };
        let ic = if active {
            if l.dark { l.space } else { l.ink.alpha(0.72) }
        } else {
            muted_fg(l)
        };
        item = if active {
            item.fill(if l.dark { l.ink.alpha(0.11) } else { l.page })
                .shadow(1.0, 4.0, if l.dark { Color::BLACK.alpha(0.35) } else { Color::BLACK.alpha(0.065) })
                .edge(l.border_tab)
        } else {
            item.hover_fill(l.wash(0.055))
        };
        rail = rail.child(item.child(icon(sec.icon(), 15.0).color(ic)).child(text(sec.title().to_string()).font(if active { l.strong() } else { l.body() }).color(fg).truncate()));
    }

    let config_btn = row()
        .key("settings-open-folder")
        .role("button")
        .focusable(true)
        .label("Open config folder")
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.055))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.run(Action::OpenConfig, tx))
        .on_key(|_s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Up => {
                tx.focus("settings-chrome-privacy", true);
                true
            }
            _ => false,
        })
        .child(icon(&icons::FOLDER, 14.5).color(muted_fg(l)))
        .child(text("Config folder").font(l.font(12.0, 450.0)).color(if l.dark { muted_fg(l) } else { l.ink.alpha(0.78) }));

    let chrome_btn = row()
        .key("settings-chrome-privacy")
        .role("button")
        .focusable(true)
        .label("Passwords, cookies and site permissions")
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.055))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.run(Action::ChromiumSettings, tx))
        .on_key(|_s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Up => {
                tx.focus("settings-nav-extensions", true);
                true
            }
            Key::Down => {
                tx.focus("settings-open-folder", true);
                true
            }
            _ => false,
        })
        .child(icon(&icons::LOCK, 14.5).color(muted_fg(l)))
        .child(text("Passwords and privacy").font(l.font(12.0, 450.0)).color(if l.dark { muted_fg(l) } else { l.ink.alpha(0.78) }).truncate());

    rail.child(spacer())
        .child(card::hairline(l).mx(8.0).mb(5.0))
        .child(chrome_btn)
        .child(config_btn)
}

/// The sections along the top of a small pane. `icons`: the names need about 510 points, so under
/// that each is its icon, with the name of the one on screen beside its own. A `narrow` pane has
/// that name over its cards.
fn compact_nav(s: &State, l: &Look, narrow: bool, icons: bool) -> El {
    let mut bar = row()
        .key(if narrow { "settings-nav-narrow" } else { "settings-nav-compact" })
        .role("tablist")
        .focus_group()
        .label("Settings sections")
        .w_full()
        .min_w(0.0)
        .h(36.0)
        .px(6.0)
        .gap(if icons { 4.0 } else { 0.0 })
        .justify_between()
        .center_y()
        .fill(l.wash(0.024));
    let searching = !s.settings.search.text.trim().is_empty();
    for sec in Section::ALL {
        let active = !searching && s.settings.section == sec;
        let mut pill = row()
            .key(format!("settings-nav-{}", sec.id()))
            .role("tab")
            .focusable(true)
            .focus_selected(active)
            .label(sec.title().to_string())
            .h(26.0)
            .px(if icons { 4.0 } else { 8.0 })
            .gap(5.0)
            .center()
            .radius(s.theme.radius.control)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| switch_section(s, sec, tx))
            .on_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Right => {
                    let next = sec.step(1);
                    switch_section(s, next, tx);
                    tx.focus(format!("settings-nav-{}", next.id()), true);
                    true
                }
                Key::Left => {
                    let prev = sec.step(-1);
                    switch_section(s, prev, tx);
                    tx.focus(format!("settings-nav-{}", prev.id()), true);
                    true
                }
                _ => false,
            });
        let named = !icons || active && !narrow;
        pill = if named { pill.px(8.0).shrink_by(0.0) } else { pill.grow(1.0).min_w(0.0) };
        let name = text(sec.short_title().to_string())
            .font(l.font(11.5, if active { 650.0 } else { 500.0 }))
            .color(if active { l.ink } else { muted_fg(l) });
        pill = if icons {
            let ic = if active {
                if l.dark { l.space } else { mix_oklab(l.space, l.ink, 0.45) }
            } else {
                muted_fg(l)
            };
            pill.help(sec.title()).child(icon(sec.icon(), 14.0).color(ic)).children(named.then_some(name))
        } else {
            pill.child(name)
        };
        pill = if active {
            pill.fill(if l.dark { l.ink.alpha(0.14) } else { l.page }).border(1.0, l.line)
        } else {
            pill.hover_fill(l.wash(0.06))
        };
        bar = bar.child(pill);
    }
    bar
}

// ---- Content pane & section filtering -----------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn content_pane(
    s: &State,
    l: &Look,
    reduced_transparency: bool,
    query: &str,
    searching: bool,
    compact: bool,
    narrow: bool,
    content_w: f32,
) -> El {
    let pad_x = if narrow { 10.0 } else if compact { 14.0 } else { 32.0 };
    let pad_y = if narrow { 10.0 } else if compact { 14.0 } else { 28.0 };
    let gap = if narrow { 10.0 } else if compact { 12.0 } else { 20.0 };
    let card_pad = if compact { 12.0 } else { 16.0 };
    let card_avail_w = (content_w - 2.0 * pad_x).min(680.0).max(0.0);
    let card_inner_w = (card_avail_w - 2.0 * card_pad).max(0.0);

    let mut inner = col()
        .key(if searching { "settings-search-results".to_string() } else { format!("settings-sec-{}", s.settings.section.id()) })
        .w_full()
        .min_w(0.0)
        .max_w(680.0)
        .gap(gap);

    // Global error banner (full width, wrapping, never truncated) or compact confirmation banner.
    if let Some(fb) = &s.settings.feedback
        && fb.field == FeedbackField::Global
        && (fb.is_err || compact)
    {
        let mut banner = Message::new(l, fb.msg.clone()).error(fb.is_err);
        if fb.is_err {
            banner = banner.action(
                IconButton::new(l, &icons::CLOSE, "Dismiss error").small().press(|s: &mut State, tx: &mut rune::Tx| {
                    s.settings.feedback = None;
                    tx.animated();
                }).key("settings-feedback-dismiss"),
            );
        }
        let banner = banner.view().key("settings-global-feedback");
        inner = inner.child(banner);
    }

    if searching {
        let mut any = false;
        for sec in Section::ALL {
            let cards = section_cards(s, l, sec, reduced_transparency, Some(query), compact, narrow, card_inner_w);
            if !cards.is_empty() {
                any = true;
                inner = inner.child(text(sec.title().to_uppercase()).key(format!("settings-results-{}", sec.id())).font(l.label()).color(muted_fg(l)));
                for card in cards {
                    inner = inner.child(card);
                }
            }
        }
        if !any {
            let clear = Button::new(l, "Clear search").press(|s: &mut State, tx| {
                s.settings.search = TextEdit::new("");
                tx.animated();
            });
            let empty = EmptyState::new(l, format!("No settings match \"{}\"", s.settings.search.text.trim())).icon(&icons::SEARCH);
            // What a page may do and keep is Chromium's: only a search for that is sent there.
            let chromiums = "camera microphone location notifications popups javascript autofill payment addresses cards permission certificates language";
            let empty = if query.split_whitespace().any(|w| w.len() > 2 && chromiums.contains(w)) {
                let chromium = Button::new(l, "Open Chromium settings").press(|s: &mut State, tx| s.run(Action::ChromiumSettings, tx));
                empty.words("What sites may do, and what is filled in for you, is in Chromium settings.").actions([clear, chromium])
            } else {
                empty.words("Try another word, or look through the pages.").actions([clear])
            };
            inner = inner.child(empty.view().py(36.0));
        }
    } else if s.settings.section.holds_import() && s.bookmark_import.active {
        inner = inner.child(crate::bookmark_import::view(s, l, compact, narrow));
    } else {
        let sec = s.settings.section;
        if !compact {
            inner = inner.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(3.0)
                    .child(text(sec.title().to_string()).font(l.font(22.0, 650.0).tracking(-0.5)).color(l.ink))
                    .child(text(sec.subtitle().to_string()).font(l.font(13.0, 450.0)).color(muted_fg(l)).wrap()),
            );
        } else if narrow {
            inner = inner.child(text(sec.title().to_string()).font(l.strong()).color(l.ink));
        }
        for card in section_cards(s, l, sec, reduced_transparency, None, compact, narrow, card_inner_w) {
            inner = inner.child(card);
        }
    }

    let pane = col()
        .key("settings-content")
        .grow(1.0)
        .min_w(0.0)
        .scroll(ScrollSpec::default())
        .child(col().w_full().min_w(0.0).items_center().px(pad_x).py(pad_y).child(inner));
    if compact {
        pane.w_full().h(0.0)
    } else {
        pane.w(0.0).h_full()
    }
}

pub(super) fn matches_query(query: Option<&str>, haystack: &str) -> bool {
    let Some(q) = query else { return true };
    let h = haystack.to_ascii_lowercase();
    q.split_whitespace().all(|w| h.contains(w))
}

/// Whether `query` finds the card or row of `settings`: by `words`, or by what the settings table
/// calls them, which is what the bar and the CLI say.
pub(super) fn finds(query: Option<&str>, settings: &[&str], words: &str) -> bool {
    let Some(q) = query else { return true };
    let named = settings.iter().filter_map(|key| lointain_core::settings::find(key)).map(|s| format!(" {} {} {}", s.title, s.key, s.keywords));
    matches_query(Some(q), &(words.to_string() + &named.collect::<String>()))
}

#[allow(clippy::too_many_arguments)]
fn section_cards(
    s: &State,
    l: &Look,
    sec: Section,
    reduced_transparency: bool,
    query: Option<&str>,
    compact: bool,
    narrow: bool,
    card_inner_w: f32,
) -> Vec<El> {
    // A section's own name finds all of it: "agent", "tabs sleep".
    let query = query.map(|q| sec.query_within(q));
    let query = query.as_deref().filter(|q| !q.is_empty());
    let mut out = vec![];
    let v = &mut out;
    match sec {
        Section::Look => {
            v.extend(appearance_cards(s, l, reduced_transparency, query, compact, narrow));
            sidebar_card(s, l, query, compact, narrow, v);
        }
        Section::Search => search_engine_card(s, l, query, compact, narrow, v),
        Section::Tabs => {
            startup_card(s, l, query, compact, v);
            tabs_card(s, l, query, compact, narrow, v);
            shelf_card(s, l, query, compact, narrow, v);
        }
        Section::Spaces => {
            logins_card(s, l, query, compact, narrow, v);
            privacy_card(s, l, query, compact, narrow, v);
            spaces_card(s, l, query, compact, v);
        }
        Section::Agent => super::agent::cards(s, l, query, compact, narrow, v),
        Section::Shortcuts => v.extend(shortcuts_cards(s, l, query, compact, narrow)),
        Section::Extensions => v.extend(extensions_cards(s, l, query, compact, narrow, card_inner_w)),
        Section::General => {
            downloads_card(s, l, query, compact, narrow, v);
            history_card(s, l, query, compact, narrow, v);
            v.extend(crate::bookmark_import::entry_card(l, query, compact, narrow));
            ai_card(s, l, query, compact, narrow, v);
            updates_card(l, query, compact, narrow, v);
            feedback_card(l, query, compact, narrow, v);
            reset_card(s, l, query, compact, narrow, v);
            if compact {
                config_folder_card(l, query, v);
            }
        }
    }
    out
}

// ---- Appearance section -------------------------------------------------------------------------

fn appearance_cards(s: &State, l: &Look, reduced_transparency: bool, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;

    // Wide live miniature browser preview (shown on desktop widths so compact opens straight onto controls).
    if query.is_none() && !compact {
        out.push(live_window_preview(s, l, reduced_transparency));
    }

    // Space colour section (quiet divider, Space selector segmented switch, swatches and their picker).
    if matches_query(query, SPACE_COLOUR_WORDS) {
        let mut sec = col().key("settings-card-space-colour").w_full().min_w(0.0).gap(14.0);
        if !compact {
            sec = sec.child(el().key("settings-space-colour-divider").w_full().h(1.0).fill(quiet_line(l))).pt(2.0);
        }
        if s.b.in_private() {
            sec = sec
                .child(text("Space colour").font(l.font(15.5, 650.0).tracking(-0.2)).color(l.ink))
                .child(
                    text("Private browsing keeps its own look. Switch to a normal space to pick a space colour.")
                        .font(l.small())
                        .color(muted_fg(l))
                        .wrap(),
                );
            out.push(sec);
        } else {
            let space_id = target_space_id(s);
            let sp = s.b.space(space_id).unwrap_or_else(|| s.b.current());

            let normal_spaces: Vec<&lointain_core::Space> = s.b.spaces.iter().filter(|sp| !sp.private).collect();
            let space_picker = if normal_spaces.len() > 1 {
                let mut picker = row()
                    .key("settings-space-picker")
                    .role("radiogroup")
                    .focus_group()
                    .label("Space to colour")
                    .padding(2.0)
                    .gap(2.0)
                    .radius(r)
                    .fill(l.wash(0.055))
                    .border(1.0, quiet_line(l))
                    .center_y();
                if narrow {
                    picker = picker.w_full().min_w(0.0);
                }
                for space in normal_spaces {
                    let sid = space.id;
                    let selected = sid == space_id;
                    let mut seg = row()
                        .key(format!("settings-pick-space-{}", sid.0))
                        .role("radio")
                        .checked(selected)
                        .focusable(true)
                        .focus_selected(selected)
                        .label(format!("Colour for {}", space.name))
                        .h(26.0)
                        .px(if narrow { 6.0 } else { 11.0 })
                        .center()
                        .radius((r - 2.0).max(4.0))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                            s.close_appearance_picker();
                            s.settings.colour_space = Some(sid);
                            tx.animated();
                        })
                        .child(
                            text(space.name.clone())
                                .font(l.font(if narrow { 11.0 } else { 12.0 }, if selected { 600.0 } else { 500.0 }))
                                .color(if selected { l.ink } else { muted_fg(l) })
                                .truncate(),
                        );
                    if narrow {
                        seg = seg.grow(1.0).w(0.0).min_w(0.0);
                    }
                    seg = if selected {
                        seg.fill(if l.dark { l.ink.alpha(0.16) } else { l.page })
                            .shadow(1.0, 3.0, if l.dark { Color::BLACK.alpha(0.35) } else { Color::BLACK.alpha(0.08) })
                    } else {
                        seg.hover_fill(l.wash(0.05))
                    };
                    picker = picker.child(seg);
                }
                Some(picker)
            } else {
                None
            };

            let heading = text("Space colour").font(l.font(15.5, 650.0).tracking(-0.2)).color(l.ink);
            let head_el = match space_picker {
                Some(picker) if narrow => col().key("settings-space-colour-head").w_full().min_w(0.0).gap(8.0).child(heading).child(picker),
                Some(picker) => row().key("settings-space-colour-head").w_full().min_w(0.0).gap(12.0).flex_wrap().center_y().child(heading).child(spacer()).child(picker),
                None => row().key("settings-space-colour-head").w_full().min_w(0.0).child(heading),
            };
            sec = sec.child(head_el);

            let show_labels = s.config.icon_labels;
            let swatches = row()
                .key("settings-swatches")
                .role("radiogroup")
                .focus_group()
                .label(format!("Colour for {}", sp.name))
                .w_full()
                .min_w(0.0)
                .gap(if show_labels { 6.0 } else { 8.0 })
                .center_y()
                .flex_wrap();
            let shown = Place::Settings.shown_hex(s, space_id);
            let all = appearance::colour_swatches(s, l, Place::Settings, &shown, |b| b.large(true).named(show_labels));
            sec = sec.child(all.into_iter().fold(swatches, |r, b| r.child(b)));
            if let Some(picker) = appearance::colour_picker(s, l, Place::Settings, if narrow { 230.0 } else { 320.0 }) {
                sec = sec.child(picker);
            }
            out.push(sec);
        }
    }

    // All spaces section (quiet top divider, clean rows with hairlines matching Settings.png).
    let mut rows: Vec<El> = vec![];
    if finds(query, &["transparency"], "transparency glass frost window frame desktop shows through blur opacity appearance") {
        let solid_private = s.b.in_private() && crate::private::is_night(s);
        let disabled = solid_private || reduced_transparency;
        let note = if solid_private {
            Some("Private night look stays solid; change transparency from a normal space.")
        } else if reduced_transparency {
            Some("Reduce Transparency is enabled in macOS System Settings.")
        } else {
            None
        };
        let effective_level = if solid_private || reduced_transparency { "none" } else { s.config.transparency.as_str() };
        let opts: Vec<(&'static str, String)> = TRANSPARENCY.iter().map(|&(v, _)| (v, cap_title(v))).collect();
        let seg = Segmented::new(l, "settings-glass").options(opts.clone()).current(effective_level).stretch(compact || narrow).disabled(disabled).pick(|s: &mut State, val, tx| {
                set_transparency(s, val);
                tx.animated();
            });
        rows.push(appearance_row(l, "Window transparency", note, seg, compact || narrow));
    }

    if finds(query, &["pages.scheme"], "page colour color scheme light dark mode system websites macos appearance") {
        let seg = Segmented::new(l, "settings-scheme").options([("light", "Light"), ("system", "System"), ("dark", "Dark")]).current(&s.config.pages.scheme).stretch(compact || narrow).pick(|s: &mut State, val, tx| {
                set_page_scheme(s, val);
                tx.animated();
            });
        rows.push(appearance_row(l, "Page colour scheme", None, seg, compact || narrow));
    }

    if finds(query, &["private.look"], "private browsing look night theme dark incognito appearance") {
        let seg = Segmented::new(l, "settings-private").options([("night", "Night"), ("theme", "Air")]).current(&s.config.private.look).stretch(compact || narrow).pick(|s: &mut State, val, tx| {
                set_private_look(s, val);
                tx.animated();
            });
        rows.push(appearance_row(l, "Private browsing look", None, seg, compact || narrow));
    }

    if finds(query, &["icon_labels"], "icon labels minimalist compact captions text pickers appearance") {
        rows.push(appearance_row(
            l,
            "Show labels on icon pickers",
            None,
            Switch::new(l, "Show labels on icon pickers").on(s.config.icon_labels).press(|s: &mut State, tx| {
                toggle_icon_labels(s);
                tx.animated();
            }).key("settings-toggle-icon-labels"),
            false,
        ));
    }

    if !rows.is_empty() {
        out.push(page_list(l, "settings-card-all-spaces", "All Spaces", rows));
    }
    out
}

/// A choice's name, short enough that a narrow pane shows six of them whole: "30 days" is "30d".
fn choice_name(label: &str, narrow: bool) -> String {
    if !narrow {
        return label.to_string();
    }
    match label {
        "No limit" | "Forever" => "∞".into(),
        "Never" => "Off".into(),
        "1 year" => "1y".into(),
        "6 months" => "6m".into(),
        _ => match label.split_once(' ') {
            Some((n, "tabs")) => n.into(),
            Some((n, unit)) => format!("{n}{}", &unit[..1]),
            None => label.to_string(),
        },
    }
}

/// `control` as wide as it is under its words, not stretched over an empty track, but in a small
/// pane, which it fills.
fn own_width(control: El, fill: bool) -> El {
    if fill { control } else { row().w_full().child(control) }
}

/// A list on the page itself, under a line and its name.
fn page_list(l: &Look, key: &str, title: &str, rows: Vec<El>) -> El {
    col()
        .key(key.to_string())
        .w_full()
        .min_w(0.0)
        .gap(0.0)
        .child(card::hairline(l))
        .child(text(title.to_string()).font(l.font(15.5, 650.0).tracking(-0.2)).color(l.ink).pt(14.0).pb(6.0))
        .children(card::divided(l, rows))
}

/// Keeps a row itself while a search takes others away around it.
fn row_key(title: &str) -> String {
    format!("settings-row-{}", title.to_ascii_lowercase().replace(' ', "-"))
}

/// A row of a list on the page itself, with room above and below for the lines between.
fn appearance_row(l: &Look, title: &str, note: Option<&str>, control: El, stack: bool) -> El {
    let mut r = ControlRow::new(l, title).stacked(stack);
    if let Some(note) = note {
        r = r.note(note);
    }
    r.control(control).py(if stack { 10.0 } else { 12.0 }).key(row_key(title))
}

/// Wide live miniature browser reflecting space colour, transparency level, page colour scheme
/// (Light / System / Dark), and the faded Alpine start screen via `start::horizon_pixels()`.
fn live_window_preview(s: &State, l: &Look, reduced_transparency: bool) -> El {
    let space_id = target_space_id(s);
    let sp = s.b.space(space_id).unwrap_or_else(|| s.b.current());
    let shown = Place::Settings.shown_hex(s, space_id);
    let active_colour = if s.b.in_private() {
        if crate::private::is_night(s) { "Night".to_string() } else { "Air theme".to_string() }
    } else {
        appearance::colour_name(&s.theme, &shown)
    };
    let solid_private = s.b.in_private() && crate::private::is_night(s);
    let trans_label = if solid_private {
        "Solid (Private night)".to_string()
    } else if reduced_transparency {
        "Solid (Reduce Transparency)".to_string()
    } else {
        format!("Transparency: {}", cap_title(&s.config.transparency))
    };

    // Strength mirrors the transparency levels (None strongest -> High lightest over white).
    let tint_strength: f32 = if solid_private || reduced_transparency {
        1.0
    } else {
        match s.config.transparency.to_ascii_lowercase().as_str() {
            "none" => 0.96,
            "low" => 0.80,
            "high" => 0.44,
            _ => 0.64,
        }
    };
    let preview_look = if s.b.in_private() {
        l.clone()
    } else {
        Look::new(&s.theme, &shown)
    };
    let preview_space = preview_look.space;
    let (outer_fill, mini_sidebar_fill, outer_border, window_border) = if s.b.in_private() && crate::private::is_night(s) {
        let m = crate::private::mark(l);
        (
            mix_oklab(l.frame, m, 0.12),
            l.frame,
            m.alpha(0.32),
            m.alpha(0.45),
        )
    } else if l.dark {
        (
            mix_oklab(l.surface, preview_space, 0.14),
            preview_look.frame,
            l.line,
            l.ink.alpha(0.20),
        )
    } else {
        // Use Look::new's normalized frame so Grey (#F3F3F3), Stone, pastel swatches, and custom
        // hexes all match the real browser chrome while still responding to transparency level.
        let lab = preview_space.to_oklab();
        let neutral = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt() < 0.03;
        let mat_target = if neutral { mix_oklab(preview_look.frame, color("#EAEAE7"), 0.45) } else { preview_look.frame };
        let mat = mix_oklab(Color::WHITE, mat_target, tint_strength.clamp(0.45, 1.0));
        let sidebar = mix_oklab(Color::WHITE, preview_look.frame, tint_strength.clamp(0.42, 1.0));
        (mat, sidebar, l.ink.alpha(0.11), l.ink.alpha(0.10))
    };

    let dot_outline = if l.dark { Color::WHITE.alpha(0.24) } else { l.ink.alpha(0.22) };
    let mini_sidebar = col()
        .w(112.0)
        .h_full()
        .padding(8.0)
        .justify_between()
        .fill(mini_sidebar_fill)
        .border_sides([0.0, 1.0, 0.0, 0.0], quiet_line(l))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .gap(4.0)
                        .child(el().size(6.0, 6.0).radius(3.0).fill(l.ink.alpha(0.24)))
                        .child(el().size(6.0, 6.0).radius(3.0).fill(l.ink.alpha(0.24)))
                        .child(el().size(6.0, 6.0).radius(3.0).fill(l.ink.alpha(0.24))),
                )
                .child(el().w_full().h(14.0).mt(4.0).radius(4.0).fill(l.ink.alpha(0.09)))
                .child(el().w(56.0).h(8.0).mt(4.0).radius(3.0).fill(l.ink.alpha(0.09)))
                .child(el().w_full().h(12.0).mt(2.0).radius(4.0).fill(if l.dark { l.ink.alpha(0.15) } else { Color::WHITE.alpha(0.85) }))
                .child(el().w(76.0).h(10.0).radius(3.0).fill(l.ink.alpha(0.055))),
        )
        .child(
            row()
                .gap(4.0)
                .center_y()
                .child(el().size(8.0, 8.0).radius(4.0).fill(preview_space).border(1.0, dot_outline))
                .child(el().size(6.0, 6.0).radius(3.0).fill(l.ink.alpha(0.20))),
        );

    let bar_hint = s.keymap.hint("bar.open");
    let go_label = if s.b.in_private() {
        if bar_hint.is_empty() { "Go anywhere, privately".to_string() } else { format!("Go anywhere, privately {bar_hint}") }
    } else if bar_hint.is_empty() {
        "Go anywhere".to_string()
    } else {
        format!("Go anywhere {bar_hint}")
    };

    const MINI_H: f32 = 192.0;
    const MINI_HORIZON_H: f32 = 119.0; // ~62% of 192px, matching Settings.html

    let scheme = s.config.pages.scheme.to_ascii_lowercase();
    let mini_page = if s.b.in_private() {
        let page_bg = l.page;
        let page_ink = l.ink;
        let page_muted = muted_fg(l);
        let mark_c = crate::private::mark_ink(l);
        col()
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .fill(page_bg)
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(icon(&icons::MASK, 15.0).color(mark_c))
                    .child(text("Private").font(l.font(13.0, 600.0)).color(page_ink)),
            )
            .child(
                row()
                    .h(24.0)
                    .px(10.0)
                    .center_y()
                    .radius(6.0)
                    .fill(page_ink.alpha(0.06))
                    .border(1.0, crate::private::mark(l).alpha(0.28))
                    .child(text(go_label).font(l.font(11.0, 500.0)).color(page_muted)),
            )
    } else if scheme == "dark" {
        let dark_bg = color("#18181D");
        let dark_ink = Color::WHITE.alpha(0.92);
        let dark_muted = Color::WHITE.alpha(0.65);
        col()
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .fill(dark_bg)
            .items_center()
            .justify_center()
            .gap(8.0)
            .child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(el().size(8.0, 8.0).radius(4.0).fill(preview_space).border(1.0, Color::WHITE.alpha(0.24)))
                    .child(text(sp.name.clone()).font(l.font(13.0, 600.0)).color(dark_ink)),
            )
            .child(
                row()
                    .h(24.0)
                    .w(160.0)
                    .px(9.0)
                    .center_y()
                    .radius(6.0)
                    .fill(Color::WHITE.alpha(0.07))
                    .border(1.0, Color::WHITE.alpha(0.14))
                    .child(text(go_label).font(l.font(11.0, 500.0)).color(dark_muted)),
            )
    } else if scheme == "system" {
        let mut light_half = col().grow(1.0).min_w(0.0).h_full().fill(Color::WHITE);
        if !l.dark {
            light_half = light_half.child(
                el().key("settings-preview-horizon")
                    .pin(Some(0.0), None, Some(0.0), Some(0.0))
                    .h(MINI_HORIZON_H)
                    .inert()
                    .clip_fade_linear(0.0, MINI_HORIZON_H, 0.0, 0.0)
                    .child(
                        el().key("settings-preview-horizon-image")
                            .w_full()
                            .h_full()
                            .pixels_fit(crate::start::horizon_pixels(), SurfaceFit::Fill)
                            .opacity(crate::start::HORIZON_BOTTOM_OPACITY),
                    ),
            );
        }
        let dark_half = col().grow(1.0).min_w(0.0).h_full().fill(color("#18181D"));
        let chip_ink = color("#171717");
        let chip_muted = color("#525257");
        el().grow(1.0)
            .min_w(0.0)
            .h_full()
            .child(row().w_full().h_full().child(light_half).child(dark_half))
            .child(
                col()
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .items_center()
                    .justify_center()
                    .gap(8.0)
                    .child(
                        row()
                            .h(24.0)
                            .px(10.0)
                            .gap(6.0)
                            .center_y()
                            .radius(12.0)
                            .fill(Color::WHITE.alpha(0.92))
                            .border(1.0, Color::BLACK.alpha(0.08))
                            .child(el().size(8.0, 8.0).radius(4.0).fill(preview_space).border(1.0, chip_ink.alpha(0.22)))
                            .child(text(sp.name.clone()).font(l.font(12.5, 600.0)).color(chip_ink)),
                    )
                    .child(
                        row()
                            .h(24.0)
                            .w(160.0)
                            .px(9.0)
                            .center_y()
                            .radius(6.0)
                            .fill(Color::WHITE.alpha(0.92))
                            .border(1.0, Color::BLACK.alpha(0.10))
                            .child(text(go_label).font(l.font(11.0, 500.0)).color(chip_muted)),
                    ),
            )
    } else {
        // Light scheme: crisp white start screen with bottom-anchored faded Alpine horizon.
        let page_ink = color("#171717");
        let page_muted = color("#525257").alpha(0.75);
        let mut page = el().grow(1.0).min_w(0.0).h_full().fill(Color::WHITE);
        if !l.dark {
            page = page.child(
                el().key("settings-preview-horizon")
                    .pin(Some(0.0), None, Some(0.0), Some(0.0))
                    .h(MINI_HORIZON_H)
                    .inert()
                    .clip_fade_linear(0.0, MINI_HORIZON_H, 0.0, 0.0)
                    .child(
                        el().key("settings-preview-horizon-image")
                            .w_full()
                            .h_full()
                            .pixels_fit(crate::start::horizon_pixels(), SurfaceFit::Fill)
                            .opacity(crate::start::HORIZON_BOTTOM_OPACITY),
                    ),
            );
        }
        page.child(
            col()
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .items_center()
                .justify_center()
                .gap(8.0)
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(el().size(8.0, 8.0).radius(4.0).fill(preview_space).border(1.0, page_ink.alpha(0.22)))
                        .child(text(sp.name.clone()).font(l.font(13.0, 600.0)).color(page_ink)),
                )
                .child(
                    row()
                        .h(24.0)
                        .w(160.0)
                        .px(9.0)
                        .center_y()
                        .radius(6.0)
                        .fill(page_ink.alpha(0.05))
                        .border(1.0, page_ink.alpha(0.10))
                        .child(text(go_label).font(l.font(11.0, 500.0)).color(page_muted)),
                ),
        )
    };

    let mini_browser = row()
        .w_full()
        .min_w(0.0)
        .h(MINI_H)
        .radius(8.0)
        .clip_rounded(8.0)
        .border(1.0, window_border)
        .shadow(1.0, 4.0, if l.dark { Color::BLACK.alpha(0.35) } else { Color::BLACK.alpha(0.06) })
        .child(mini_sidebar)
        .child(mini_page);

    let frame = col()
        .w_full()
        .min_w(0.0)
        .padding(12.0)
        .radius(12.0)
        .fill(outer_fill)
        .border(1.0, outer_border)
        .child(mini_browser);

    let caption = row()
        .w_full()
        .min_w(0.0)
        .px(4.0)
        .gap(12.0)
        .center_y()
        .child(
            text(format!("{} · {} · {} · Pages: {}", sp.name, active_colour, trans_label, cap_title(&s.config.pages.scheme)))
                .key("settings-preview-words")
                .font(l.font(11.5, 500.0))
                .color(muted_fg(l))
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(text("Live preview").font(l.font(11.5, 500.0)).color(l.quiet_for(muted_fg(l).alpha(0.75))));

    col()
        .key("settings-appearance-preview")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(frame)
        .child(caption)
}

// ---- General section ----------------------------------------------------------------------------

/// 1. Search engine (3-column preset grid + custom template + suggestions)
fn search_engine_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    let r = s.theme.radius.control;
    if finds(query, &["search.name", "search.url", "search.suggest"], "search engine duckduckgo kagi google brave perplexity startpage custom url query") {
        let cols = if narrow { 1 } else if compact { 2 } else { 3 };
        let tracks: Vec<GridTrack> = (0..cols).map(|_| GridTrack::new(0.0, 1.0)).collect();
        let mut grid = col()
            .key("settings-search-presets")
            .role("radiogroup")
            .focus_group()
            .label("Search engine presets")
            .w_full()
            .min_w(0.0)
            .grid_columns(&tracks)
            .gap(10.0);
        let accent = active_accent(l);
        for p in SEARCH_PRESETS {
            let active = s.config.search.url.eq_ignore_ascii_case(p.url);
            let name = p.name;
            let url = p.url;
            let host = p.host;
            let mut tile = row()
                .key(format!("settings-preset-{}", name.to_ascii_lowercase()))
                .role("radio")
                .checked(active)
                .focusable(true)
                .focus_selected(active)
                .label(format!("Search with {name}"))
                .w_full()
                .min_w(0.0)
                .h(46.0)
                .px(12.0)
                .gap(10.0)
                .center_y()
                .radius(r)
                .cursor(Cursor::Pointer)
                .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
                    if inside {
                        s.settings.hovered_engine = Some(name);
                    } else if s.settings.hovered_engine == Some(name) {
                        s.settings.hovered_engine = None;
                    }
                    tx.instant();
                })
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    select_search_preset(s, name, url);
                    tx.animated();
                })
                .child(match icons::site_pixels(name) {
                    Some(px) => icons::brand_el(px, 20.0, 5.0).shrink_by(0.0),
                    None => icon(&icons::SEARCH, 18.0).color(muted_fg(l)).shrink_by(0.0),
                })
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(text(name.to_string()).font(l.font(12.5, if active { 650.0 } else { 500.0 })).color(l.ink).truncate())
                        .child(text(host.to_string()).font(l.font(11.0, 450.0)).color(muted_fg(l)).truncate()),
                );
            if active {
                tile = tile
                    .fill(active_tint_bg(l))
                    .border(1.5, accent)
                    .child(icon(&icons::CHECK, 14.0).color(accent));
            } else {
                tile = tile.fill(l.wash(0.032)).hover_fill(l.wash(0.068)).border(1.0, quiet_line(l));
            }
            grid = grid.child(tile);
        }

        let name_err = field_has_err(s, &FeedbackField::SearchName);
        let url_err = field_has_err(s, &FeedbackField::SearchUrl);
        let name_box = saves_on_leave(saves(Field::new(l, "settings-search-name", "Search engine name", &s.settings.search_name)
            .placeholder("Engine name")
            .error(name_err.is_some()), FeedbackField::SearchName)
            .edit(|s: &mut State| &mut s.settings.search_name)
            .w_full(), FeedbackField::SearchName);
        let url_box = saves_on_leave(saves(Field::new(l, "settings-search-url", "Search URL", &s.settings.search_url)
            .placeholder("https://example.com/?q={}")
            .error(url_err.is_some()), FeedbackField::SearchUrl)
            .edit(|s: &mut State| &mut s.settings.search_url)
            .w_full(), FeedbackField::SearchUrl);
        let custom_inputs = if compact {
            col()
                .key("settings-custom-search-compact")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text("Engine name").font(l.font(11.5, 500.0)).color(muted_fg(l)))
                        .child(name_box).children(name_err.map(|why| inline_err_text(l, why))),
                )
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text("Search URL").font(l.font(11.5, 500.0)).color(muted_fg(l)))
                        .child(url_box).children(url_err.map(|why| inline_err_text(l, why))),
                )
        } else {
            row()
                .key("settings-custom-search-wide")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(col().w(156.0).gap(4.0).child(text("Engine name").font(l.font(11.5, 500.0)).color(muted_fg(l))).child(name_box).children(name_err.map(|why| inline_err_text(l, why))))
                .child(col().grow(1.0).min_w(0.0).gap(4.0).child(text("Search URL").font(l.font(11.5, 500.0)).color(muted_fg(l))).child(url_box).children(url_err.map(|why| inline_err_text(l, why))))
        };
        let custom = col().w_full().min_w(0.0).gap(6.0)
            .child(custom_inputs)
            .children((name_err.is_none() && url_err.is_none()).then(|| {
                text("Any other engine: give its name and its URL, with {} where your search words go.").font(l.small()).color(muted_fg(l)).wrap()
            }));

        // Search suggestions mode (Auto / Off / Custom URL)
        let sug_mode = match &s.config.search.suggest {
            lointain_core::config::Suggest::Auto => "auto",
            lointain_core::config::Suggest::Off => "off",
            lointain_core::config::Suggest::Url(_) => "custom",
        };
        let sug_seg = Segmented::new(l, "settings-search-suggest-mode").options([("auto", "Auto"), ("off", "Off")].into_iter().chain((sug_mode == "custom").then_some(("custom", "Your own")))).current(sug_mode).stretch(compact || narrow).pick(|s: &mut State, val, tx| {
                set_search_suggest_mode(s, val);
                tx.animated();
            });
        let sug_err = field_has_err(s, &FeedbackField::SearchSuggest);
        let sug_input = saves(Field::new(l, "settings-search-suggest-url", "Suggestions URL", &s.settings.search_suggest)
            .placeholder("https://example.com/suggest?q={}")
            .error(sug_err.is_some()), FeedbackField::SearchSuggest)
            .edit(|s: &mut State| &mut s.settings.search_suggest)
            .w_full();
        let mut suggest_block = col()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .child(ControlRow::new(l, "Search suggestions").note("Autocomplete suggestions in the command bar (always off in private browsing).").stacked(compact || narrow).control(sug_seg))
            .child(text("Suggestions URL, if you want your own").font(l.font(11.5, 500.0)).color(muted_fg(l)))
            .child(saves_on_leave(sug_input, FeedbackField::SearchSuggest));
        if let Some(msg) = sug_err {
            suggest_block = suggest_block.child(inline_err_text(l, msg));
        }

        out.push(general_card(
            l,
            "Search engine",
            compact,
            vec![
                grid,
                card::hairline(l),
                custom,
                card::hairline(l),
                suggest_block,
            ],
        ));
    }
}

/// What comes back at the start.
fn startup_card(s: &State, l: &Look, query: Option<&str>, compact: bool, out: &mut Vec<El>) {
    let mut startup_rows: Vec<El> = vec![];
    if finds(query, &["restore_session"], "restore previous session bring back startup tabs spaces reopen") {
        startup_rows.push(ControlRow::new(l, "Restore previous session").control(Switch::new(l, "Restore previous session").on(s.config.restore_session).press(|s: &mut State, tx| {
                toggle_restore_session(s);
                tx.animated();
            }).key("settings-toggle-restore")).key(row_key("Restore previous session")));
    }


    if !startup_rows.is_empty() {
        out.push(general_card(l, "Startup", compact, card::divided(l, startup_rows)));
    }
}

/// The sidebar: which side, and whether a window opens with it.
fn sidebar_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    let mut rows: Vec<El> = vec![];
    if finds(query, &["sidebar.side"], "sidebar side position left right edge layout") {
        let side_seg = Segmented::new(l, "settings-sidebar-side").options([("left", "Left"), ("right", "Right")]).current(&s.config.sidebar.side).stretch(compact || narrow).pick(|s: &mut State, val, tx| {
                set_sidebar_side(s, val);
                tx.animated();
            });
        rows.push(appearance_row(l, "Sidebar side", None, side_seg, compact || narrow));
    }
    if finds(query, &["sidebar.visible"], "sidebar visible show hide launch startup default") {
        rows.push(appearance_row(l, "Show sidebar on launch", None, Switch::new(l, "Show sidebar on launch").on(s.config.sidebar.visible).press(|s: &mut State, tx| {
                toggle_sidebar_visible(s);
                tx.animated();
            }).key("settings-toggle-sidebar-visible"), false));
    }
    if !rows.is_empty() {
        out.push(page_list(l, "settings-card-sidebar", "Sidebar", rows));
    }
}

/// Moving between Spaces, and the ones a new profile starts with.
fn spaces_card(s: &State, l: &Look, query: Option<&str>, compact: bool, out: &mut Vec<El>) {
    let mut rows: Vec<El> = vec![];
    if finds(query, &["sidebar.swipe_spaces"], "swipe gesture trackpad two fingers horizontal scroll switch spaces arc sidebar") {
        rows.push(ControlRow::new(l, "Swipe between Spaces").note("Swipe sideways with two fingers on the sidebar to move to the next or previous Space.").control(Switch::new(l, "Swipe between Spaces").on(s.config.sidebar.swipe_spaces).press(|s: &mut State, tx| {
                toggle_swipe_spaces(s);
                tx.animated();
            }).key("settings-toggle-swipe-spaces")).key(row_key("Swipe between Spaces")));
    }
    if finds(query, &["spaces"], "default spaces first run workspaces startup new profile") {
        let mut chips = row().w_full().min_w(0.0).gap(8.0).flex_wrap().center_y();
        for (i, name) in s.config.spaces.iter().enumerate() {
            let mut chip = row()
                .h(28.0)
                .pl(12.0)
                .pr(if s.config.spaces.len() > 1 { 4.0 } else { 12.0 })
                .gap(4.0)
                .center_y()
                .radius(14.0)
                .fill(l.wash(0.045))
                .border(1.0, card_border(l))
                .child(text(name.clone()).font(l.font(12.5, 500.0)).color(l.ink));
            if s.config.spaces.len() > 1 {
                chip = chip.child(
                    IconButton::new(l, &icons::CLOSE, format!("Remove {name}")).small().press(move |s: &mut State, tx: &mut rune::Tx| {
                        remove_default_space(s, i);
                        tx.animated();
                    }).key(format!("settings-space-rm-{i}")),
                );
            }
            chips = chips.child(chip);
        }
        let sp_err = field_has_err(s, &FeedbackField::NewSpace);
        let add_row = row()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .center_y()
            .child(
                Field::new(l, "settings-new-space-input", "Add space name", &s.settings.new_space_name)
                    .placeholder("Add Space name…")
                    .error(sp_err.is_some())
                    .on_enter(|s: &mut State, tx| {
                        add_default_space(s);
                        tx.animated();
                    })
                    .edit(|s: &mut State| &mut s.settings.new_space_name)
                    .grow(1.0),
            )
            .child(Button::new(l, "Add").press(|s: &mut State, tx| {
                add_default_space(s);
                tx.animated();
            }));
        let mut block = col()
            .w_full()
            .min_w(0.0)
            .gap(10.0)
            .child(text("Spaces for a new profile").font(l.body()).color(l.ink))
            .child(chips)
            .child(add_row);
        if let Some(msg) = sp_err {
            block = block.child(inline_err_text(l, msg));
        }
        rows.push(block);
    }
    if !rows.is_empty() {
        out.push(general_card(l, "Spaces", compact, card::divided(l, rows)));
    }
}

/// A field that saves on Return, and keeps the keys when the value can't be used. It forgets its
/// error as it is typed in, and Escape puts back what is saved. [`saves_on_leave`] saves it when it
/// is left.
fn saves(field: Field<'_, State>, which: FeedbackField) -> Field<'_, State> {
    let (enter, change, escape) = (which.clone(), which.clone(), which);
    field
        .on_enter(move |s: &mut State, tx| {
            save_field(s, &enter);
            if let Some(key) = enter.key().filter(|_| field_has_err(s, &enter).is_some()) {
                tx.focus(key, false);
            }
            tx.animated();
        })
        .on_change(move |s: &mut State, tx| {
            s.settings.clear_error(&change);
            tx.instant();
        })
        .on_key(move |s: &mut State, ev, tx| {
            // Before the field lets go of the keys, which would save.
            let back = ev.key == Key::Escape && revert_field(s, &escape);
            if back {
                tx.animated();
            }
            back
        })
}

/// Saves `field` when the keys leave `el`. Another app coming to the front is not leaving.
fn saves_on_leave(el: El, field: FeedbackField) -> El {
    el.on_focus_within_change(move |s: &mut State, within, tx| {
        if !within {
            save_field(s, &field);
            tx.animated();
        }
    })
}

/// 2b. Tabs: sleeping tabs & awake working-set limit
fn tabs_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    let mut rows: Vec<El> = vec![];
    if finds(query, &["tabs.sleep_after"], "tabs sleep tabs after sleeping asleep wake unload suspend memory idle never minutes hours") {
        let minutes = s.config.tabs.sleep_after;
        let options: Vec<(&'static str, String)> = SLEEP_AFTER_KEYS
            .iter()
            .zip(lointain_core::settings::SLEEP_AFTER_CHOICES)
            .map(|(key, (_, label))| (*key, choice_name(label, narrow)))
            .collect();
        let sleep_seg = Segmented::new(l, "settings-sleep-after").options(options.clone()).current(&minutes.to_string()).stretch(compact || narrow).pick(|s: &mut State, val, tx| {
                if let Ok(minutes) = val.parse::<u32>() {
                    set_sleep_after(s, minutes);
                }
                tx.animated();
            });
        let mut block = col().w_full().min_w(0.0).gap(8.0).child(ControlRow::new(l, "Sleep tabs after").note("A tab out of view this long lets its page go and keeps its place. Waking it loads the page again. A page that is playing, in a call, downloading, or has unsaved form edits stays awake; private tabs never sleep.").stacked(true).control(own_width(sleep_seg, compact || narrow)));
        // A value from config.toml that is none of the choices is shown as it is.
        if !lointain_core::settings::SLEEP_AFTER_CHOICES.iter().any(|(m, _)| *m == minutes) {
            block = block.child(
                text(format!("Now {}, set in config.toml.", lointain_core::settings::minutes_label(minutes)))
                    .key("settings-sleep-after-custom")
                    .font(l.small())
                    .color(muted_fg(l))
                    .wrap(),
            );
        }
        rows.push(block);
    }
    if finds(query, &["tabs.max_awake"], "tabs kept awake limit memory ram sleep cap unlimited") {
        let count = s.config.tabs.max_awake;
        let options: Vec<(&'static str, String)> = MAX_AWAKE_KEYS
            .iter()
            .zip(lointain_core::settings::MAX_AWAKE_CHOICES)
            .map(|(key, (_, label))| (*key, choice_name(label, narrow)))
            .collect();
        let awake_seg = Segmented::new(l, "settings-max-awake").options(options.clone()).current(&count.to_string()).stretch(compact || narrow).pick(|s: &mut State, val, tx| {
                if let Ok(count) = val.parse::<u32>() {
                    set_max_awake(s, count);
                }
                tx.animated();
            });
        let mut block = col().w_full().min_w(0.0).gap(8.0).child(ControlRow::new(l, "Tabs kept awake").note("Past this many, the tab you left longest ago goes to sleep 30 seconds after you leave it. Waking it loads the page again (you lose your scroll position). Kept and private tabs do not count.").stacked(true).control(own_width(awake_seg, compact || narrow)));
        if !lointain_core::settings::MAX_AWAKE_CHOICES.iter().any(|(c, _)| *c == count) {
            block = block.child(
                text(format!("Now {}, set in config.toml.", lointain_core::settings::max_awake_label(count)))
                    .key("settings-max-awake-custom")
                    .font(l.small())
                    .color(muted_fg(l))
                    .wrap(),
            );
        }
        let asleep = crate::sleep::asleep_count(s);
        if asleep > 0 {
            let noun = if asleep == 1 { "tab" } else { "tabs" };
            block = block.child(
                text(format!("{asleep} {noun} asleep right now."))
                    .key("settings-asleep-count")
                    .font(l.small())
                    .color(muted_fg(l))
                    .wrap(),
            );
        }
        rows.push(block);
    }
    if !rows.is_empty() {
        out.push(general_card(l, "Sleeping tabs", compact, rows));
    }
}

/// 2c. The shelf: how long what was let go waits there. The one place that says it is deleted.
fn shelf_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if !finds(query, &["shelf.keep_days"], "shelf delete shelved items after days let go archive folders spaces expire keep never") {
        return;
    }
    let days = s.config.shelf.keep_days;
    let options: Vec<(&'static str, String)> = KEEP_DAYS_KEYS
        .iter()
        .zip(lointain_core::settings::KEEP_DAYS_CHOICES)
        .map(|(key, (_, label))| (*key, choice_name(label, narrow)))
        .collect();
    let seg = Segmented::new(l, "settings-keep-days").options(options.clone()).current(&days.to_string()).stretch(compact || narrow).pick(|s: &mut State, val, tx| {
        if let Ok(days) = val.parse::<u32>() {
            set_keep_days(s, days);
        }
        tx.animated();
    });
    let mut block = col().w_full().min_w(0.0).gap(8.0).child(ControlRow::new(l, "Delete shelved items after").note("Folders and Spaces you let go wait on the shelf (⌘T, then Shelf) this long, then they are deleted for good, a Space with its logins. Tabs you close stay there until you quit.").stacked(true).control(own_width(seg, compact || narrow)));
    if !lointain_core::settings::KEEP_DAYS_CHOICES.iter().any(|(d, _)| *d == days) {
        block = block.child(
            text(format!("Now {}, set in config.toml.", lointain_core::settings::days_label(days, "Never")))
                .key("settings-keep-days-custom")
                .font(l.small())
                .color(muted_fg(l))
                .wrap(),
        );
    }
    out.push(general_card(l, "Shelf", compact, vec![block]));
}

/// 2d. History: how long a visit is kept.
fn history_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if !finds(query, &["history.keep_days"], "keep history for visits pages delete clear erase old expire retention privacy days months year forever") {
        return;
    }
    let days = s.config.history.keep_days;
    let options: Vec<(&'static str, String)> = KEEP_HISTORY_KEYS
        .iter()
        .zip(lointain_core::settings::KEEP_HISTORY_CHOICES)
        .map(|(key, (_, label))| (*key, choice_name(label, narrow)))
        .collect();
    let seg = Segmented::new(l, "settings-keep-history").options(options.clone()).current(&days.to_string()).stretch(compact || narrow).pick(|s: &mut State, val, tx| {
        if let Ok(days) = val.parse::<u32>() {
            set_keep_history(s, days);
        }
        tx.animated();
    });
    let mut block = col().w_full().min_w(0.0).gap(8.0).child(ControlRow::new(l, "Keep history for").note("Pages you visited longer ago than this are deleted for good. A change takes effect the next time Lointain starts, or about a day later if you leave it open.").stacked(true).control(own_width(seg, compact || narrow)));
    if !lointain_core::settings::KEEP_HISTORY_CHOICES.iter().any(|(d, _)| *d == days) {
        block = block.child(
            text(format!("Now {}, set in config.toml.", lointain_core::settings::days_label(days, "Forever")))
                .key("settings-keep-history-custom")
                .font(l.small())
                .color(muted_fg(l))
                .wrap(),
        );
    }
    out.push(general_card(l, "History", compact, vec![block]));
}

/// 3. Downloads
fn downloads_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    let mut dl_rows: Vec<El> = vec![];
    if finds(query, &["downloads.folder"], "downloads folder path save location home folder dialog finder") {
        let dl_err = field_has_err(s, &FeedbackField::Downloads);
        let input_box = saves_on_leave(
            saves(Field::new(l, "settings-downloads-folder", "Download folder", &s.settings.downloads_folder)
                .placeholder("~/Downloads")
                .error(dl_err.is_some()), FeedbackField::Downloads)
                .edit(|s: &mut State| &mut s.settings.downloads_folder),
            FeedbackField::Downloads,
        );
        let reveal = Button::new(l, "Reveal").press(|s: &mut State, _tx| {
            let dir = files::resolve(&s.dir, &s.config.downloads.folder);
            let _ = std::process::Command::new("open").arg(dir).spawn();
        });
        let folder_row = if narrow {
            col().w_full().min_w(0.0).gap(8.0).child(input_box.w_full()).child(reveal)
        } else {
            row().w_full().min_w(0.0).gap(8.0).center_y().child(input_box.grow(1.0)).child(reveal)
        };
        let mut block = col()
            .w_full()
            .min_w(0.0)
            .gap(4.0)
            .child(text("Download folder").font(l.body()).color(l.ink))
            .child(folder_row);
        if let Some(msg) = dl_err {
            block = block.child(inline_err_text(l, msg));
        }
        dl_rows.push(block);
    }

    if finds(query, &["downloads.sidebar"], "downloads sidebar cards progress show hide") {
        dl_rows.push(ControlRow::new(l, "Show downloads in sidebar").control(Switch::new(l, "Show downloads in sidebar").on(s.config.downloads.sidebar).press(|s: &mut State, tx| {
                toggle_downloads_sidebar(s);
                tx.animated();
            }).key("settings-toggle-downloads-sidebar")).key(row_key("Show downloads in sidebar")));
    }

    if finds(query, &["downloads.preview_pdfs"], "downloads pdf preview viewer tab browser external") {
        dl_rows.push(ControlRow::new(l, "Open saved PDFs in Lointain").note("PDFs you download or open from your Mac show in a tab. PDFs on websites always show in a tab.").control(Switch::new(l, "Open saved PDFs in Lointain").on(s.config.downloads.preview_pdfs).press(|s: &mut State, tx| {
                toggle_preview_pdfs(s);
                tx.animated();
            }).key("settings-toggle-preview-pdfs")).key(row_key("Open saved PDFs in Lointain")));
    }

    if !dl_rows.is_empty() {
        out.push(general_card(l, "Downloads", compact, card::divided(l, dl_rows)));
    }
}

/// 4. Privacy & site data (explicitly names passwords, cookies, and site permissions)
fn privacy_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if matches_query(query, "privacy passwords cookies site permissions security history cache chromium chrome://settings") {
        let actions = row()
            .gap(8.0)
            .flex_wrap()
            .center_y()
            .child(Button::new(l, "Open Chromium settings").press(|s: &mut State, tx| {
                s.run(Action::ChromiumSettings, tx);
            }));
        let body = if compact || narrow {
            col()
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(card::heading(l, "Passwords and privacy"))
                .child(actions)
        } else {
            row()
                .w_full()
                .min_w(0.0)
                .gap(16.0)
                .center_y()
                .child(card::heading(l, "Passwords and privacy").grow(1.0).min_w(0.0))
                .child(actions)
        };
        out.push(
            Card::new(l).padding(if compact { 14.0 } else { 20.0 }).gap(10.0).view()
                .key("settings-card-passwords-and-privacy")
                .child(body)
                // Chromium's settings open as a tab in this Space, so they are this Space's.
                .child(
                    text(format!(
                        "Saved passwords, autofill and site permissions are in Chromium\u{2019}s settings, which open in {}.",
                        s.b.current().name
                    ))
                    .key("settings-privacy-space")
                    .font(l.small())
                    .color(muted_fg(l))
                    .wrap(),
                ),
        );
    }
}

/// 4b. Logins per Space: each normal Space is its own cookie jar (`jars.rs`), with a way to sign
/// one out of every site without touching the others.
fn logins_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if !matches_query(query, "logins per space cookies cookie jar site data reset sign out log out accounts privacy spaces forget unused") {
        return;
    }
    let rows: Vec<El> = s
        .b
        .spaces
        .iter()
        .filter(|sp| !sp.private)
        .map(|sp| {
            let space = sp.id;
            let key = format!("settings-sign-out-{}", sp.id.0);
            let back = key.clone();
            let button = Button::new(l, "Reset\u{2026}").press(move |s: &mut State, tx| {
                // Cancel gives the keys back to this row's own button, never another Space's.
                s.open_sign_out_space_popup(space, Some(back.clone()), tx);
            })
            .key(key)
            .label(format!("Reset {}\u{2019}s logins and site data", sp.name));
            let title = row()
                .gap(8.0)
                .center_y()
                .min_w(0.0)
                .child(el().size(8.0, 8.0).radius(4.0).fill(color(sp.color(&s.theme))).shrink_by(0.0))
                .child(text(sp.name.clone()).font(l.font(13.0, 550.0)).color(l.ink).truncate().min_w(0.0));
            let info = col().min_w(0.0).child(title);
            row().w_full().min_w(0.0).gap(if narrow { 8.0 } else { 16.0 }).center_y().child(info.grow(1.0).min_w(0.0)).child(button.shrink_by(0.0))
        })
        .collect();
    // Kept logins: jars no Space uses now (a renamed or re-made Space, a start that did not
    // restore), each with Forget… (`jars.rs`). A Space never takes them back by itself.
    let kept: Vec<El> = s
        .jar_map
        .kept
        .iter()
        .map(|(name, jar)| {
            let key = format!("settings-forget-jar-{jar}");
            let back = key.clone();
            let entry = (name.clone(), *jar);
            let button = Button::new(l, "Forget\u{2026}").press(move |s: &mut State, tx| {
                s.open_forget_jars_popup(vec![entry.clone()], Some(back.clone()), tx);
            })
            .key(key)
            .label(if name.is_empty() { format!("Forget unused logins (jar {jar})") } else { format!("Forget the logins {name} used") });
            let label = if name.is_empty() { format!("Unused logins (jar {jar})") } else { format!("Last used by “{name}”") };
            let info = col()
                .min_w(0.0)
                .gap(2.0)
                .child(text(label).font(l.font(13.0, 550.0)).color(l.ink).truncate().min_w(0.0))
                .child(text("No Space uses these logins now").font(l.small()).color(muted_fg(l)).truncate().min_w(0.0));
            row().w_full().min_w(0.0).gap(if narrow { 8.0 } else { 16.0 }).center_y().child(info.grow(1.0).min_w(0.0)).child(button.shrink_by(0.0))
        })
        .collect();
    let line = "Each Space keeps its own cookies, logins and site data: signing in to a site in one never signs you in to another.";
    let mut children = vec![text(line).key("settings-logins-line").font(l.small()).color(muted_fg(l)).wrap()];
    children.extend(card::divided(l, rows.into_iter().chain(kept)));
    out.push(general_card(l, "Logins per Space", compact, children));
}

/// 5. AI Assistant (provider, model, local endpoint; secrets stay in keychain, never config.toml).
/// Not drawn, nor found by the search, while `HIDDEN_SECTIONS` in core's settings.rs names it.
fn ai_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if !lointain_core::settings::SettingSection::Ai.offered() {
        return;
    }
    if matches_query(query, "ai assistant provider model endpoint openrouter chatgpt ollama llm") {
        let current_provider = if s.config.ai.provider.is_empty() { "none" } else { s.config.ai.provider.as_str() };
        let prov_seg = Segmented::new(l, "settings-ai-provider").options([
                ("none", "None"),
                ("openrouter", "OpenRouter"),
                ("chatgpt", "ChatGPT"),
                ("ollama", "Ollama"),
            ]).current(current_provider).stretch(compact || narrow).pick(|s: &mut State, val, tx| {
                set_ai_provider(s, val);
                tx.animated();
            });
        let ep_err = field_has_err(s, &FeedbackField::AiEndpoint);
        let ai_dirty = s.settings.ai_model.text.trim() != s.config.ai.model
            || s.settings.ai_endpoint.text.trim() != s.config.ai.endpoint;
        let model_box = Field::new(l, "settings-ai-model", "AI model", &s.settings.ai_model)
            .placeholder("e.g. gpt-4o or llama3.2")
            .on_enter(|s: &mut State, tx| {
                apply_ai_details(s);
                tx.animated();
            })
            .edit(|s: &mut State| &mut s.settings.ai_model)
            .w(if compact { 120.0 } else { 170.0 });
        let endpoint_box = Field::new(l, "settings-ai-endpoint", "AI endpoint URL", &s.settings.ai_endpoint)
            .placeholder("http://127.0.0.1:11434 (optional)")
            .error(ep_err.is_some())
            .on_enter(|s: &mut State, tx| {
                apply_ai_details(s);
                tx.animated();
            })
            .edit(|s: &mut State| &mut s.settings.ai_endpoint)
            .grow(1.0);
        let ai_save = Button::new(l, "Save").primary_if(ai_dirty).press(|s: &mut State, tx| {
            apply_ai_details(s);
            tx.animated();
        });
        let ai_inputs = if compact {
            col()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .child(row().w_full().min_w(0.0).gap(8.0).center_y().child(model_box.grow(1.0)).child(ai_save))
                .child(endpoint_box.w_full())
        } else {
            row()
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .center_y()
                .child(model_box)
                .child(endpoint_box)
                .child(ai_save)
        };
        let mut ai_detail_block = col()
            .w_full()
            .min_w(0.0)
            .gap(6.0)
            .child(text("Model & local endpoint").font(l.body()).color(l.ink))
            .child(text("API keys and OAuth tokens stay in your keychain, never in config.toml.").font(l.small()).color(muted_fg(l)).wrap())
            .child(ai_inputs);
        if let Some(msg) = ep_err {
            ai_detail_block = ai_detail_block.child(inline_err_text(l, msg));
        }
        out.push(general_card(
            l,
            "AI Assistant",
            compact,
            card::divided(l, vec![
                    ControlRow::new(l, "AI provider").note("Choose the active provider for Lointain AI features.").stacked(compact || narrow).control(prov_seg),
                    ai_detail_block,
                ]),
        ));
    }
}

/// The way to the config folder where the pane has no rail to hold it.
fn config_folder_card(l: &Look, query: Option<&str>, out: &mut Vec<El>) {
    if matches_query(query, "config folder files config.toml keys.toml open finder") {
        let open = Button::new(l, "Open").press(|s: &mut State, tx| s.run(Action::OpenConfig, tx)).key("settings-config-folder").label("Open config folder");
        out.push(Card::new(l).padding(14.0).view().key("settings-card-config-folder").child(row().w_full().min_w(0.0).gap(16.0).center_y().child(card::heading(l, "Config folder").grow(1.0).min_w(0.0)).child(open)));
    }
}

const RESETS: &str = "Every setting goes back to its default, except your extensions, keyboard shortcuts, Space colours and logins.";

fn reset_words(l: &Look) -> El {
    col().min_w(0.0).gap(8.0).child(card::heading(l, "Reset")).child(text(RESETS).font(l.small()).color(muted_fg(l)).wrap())
}

/// 6. Reset defaults
fn reset_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if matches_query(query, "reset defaults config restore factory") {
        let reset_content = if s.settings.reset_armed {
            col()
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(card::heading(l, "Reset settings to defaults?"))
                        .child(
                            text(RESETS)
                                .font(l.small())
                                .color(muted_fg(l))
                                .wrap(),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(8.0)
                        .flex_wrap()
                        .center_y()
                        .child(
                            Button::new(l, "Confirm reset").primary().danger().press(|s: &mut State, tx: &mut rune::Tx| {
                                reset_all_defaults(s);
                                tx.animated();
                            }).key("settings-reset-confirm").label("Confirm reset defaults"),
                        )
                        .child(Button::new(l, "Cancel").press(|s: &mut State, tx| {
                            s.settings.reset_armed = false;
                            tx.animated();
                        })),
                )
        } else {
            let reset_btn = Button::new(l, "Reset defaults\u{2026}").danger().press(|s: &mut State, tx: &mut rune::Tx| {
                s.settings.reset_armed = true;
                tx.animated();
            }).key("settings-reset-btn").label("Reset settings to defaults");
            if compact || narrow {
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0)
                    .child(reset_words(l))
                    .child(reset_btn)
            } else {
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(16.0)
                    .center_y()
                    .child(reset_words(l).grow(1.0))
                    .child(reset_btn)
            }
        };
        out.push(
            Card::new(l).padding(if compact { 14.0 } else { 20.0 }).view()
                .key("settings-card-reset")
                .child(reset_content),
        );
    }
}


/// 6. Updates (Sparkle in-app check + current version)
fn updates_card(l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if matches_query(query, "updates update upgrade release version sparkle check") {
        let check_btn = Button::new(l, "Check for updates").press(|s: &mut State, tx| {
            s.run(Action::CheckForUpdates, tx);
        });
        let subtitle = format!("Lointain {} · Checks automatically for new releases.", env!("CARGO_PKG_VERSION"));
        let body = if compact || narrow {
            col()
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(card::heading(l, "Updates"))
                .child(check_btn)
        } else {
            row()
                .w_full()
                .min_w(0.0)
                .gap(16.0)
                .center_y()
                .child(card::heading(l, "Updates").grow(1.0).min_w(0.0))
                .child(check_btn)
        };
        out.push(
            Card::new(l).padding(if compact { 14.0 } else { 20.0 }).gap(8.0).view()
                .key("settings-card-updates")
                .child(body)
                .child(text(subtitle).font(l.small()).color(muted_fg(l)).wrap()),
        );
    }
}

/// Send feedback, or say what is broken (`report.rs`). Not there in a build with no inbox.
fn feedback_card(l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if !crate::report::available() || !matches_query(query, "feedback report bug problem crash idea suggestion contact support help") {
        return;
    }
    let button = Button::new(l, "Send feedback").press(|s: &mut State, tx| s.run(Action::Feedback, tx)).key("settings-feedback");
    let heading = card::heading(l, "Feedback");
    let body = if compact || narrow {
        col().w_full().min_w(0.0).gap(10.0).child(heading).child(button)
    } else {
        row().w_full().min_w(0.0).gap(16.0).center_y().child(heading.grow(1.0).min_w(0.0)).child(button)
    };
    out.push(
        Card::new(l).padding(if compact { 14.0 } else { 20.0 }).gap(8.0).view()
            .key("settings-card-feedback")
            .child(body)
            .child(text("Tell us what is broken, or what you would like. You see what is sent before it goes.").font(l.small()).color(muted_fg(l)).wrap()),
    );
}

// ---- General cards ---------------------------------------------------------------------------------

fn general_card(l: &Look, heading: &str, compact: bool, children: impl IntoIterator<Item = El>) -> El {
    let key = format!("settings-card-{}", heading.to_ascii_lowercase().replace(' ', "-"));
    Card::new(l).title(heading).padding(if compact { 14.0 } else { 20.0 }).children(children).view().key(key)
}

// ---- Shortcuts section --------------------------------------------------------------------------

fn shortcut_group(id: &str) -> &'static str {
    if id.starts_with("tab.") || id.starts_with("folder.") || id.starts_with("bar.") {
        "Tabs & Command bar"
    } else if id.starts_with("page.") || id.starts_with("find.") || id.starts_with("zoom.") {
        "Page & Find"
    } else if id.starts_with("space.") || id.starts_with("split.") {
        "Spaces & Split"
    } else {
        "Window & Tools"
    }
}

pub(super) fn shortcut_cap(l: &Look, keys: &str, conflict: bool) -> El {
    row()
        .h(22.0)
        .px(7.0)
        .center_y()
        .radius(5.0)
        .fill(if conflict { err_bg(l) } else { l.wash(0.045) })
        .border(1.0, if conflict { err_border(l) } else { card_border(l) })
        .child(text(keys.to_string()).font(l.font(11.5, 600.0)).color(if conflict { err_fg(l) } else { l.ink }))
}

fn shortcuts_cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    let defaults = Keymap::default();
    let accent = active_accent(l);

    let mut entries: Vec<(&'static str, &'static str)> = BINDINGS.iter().map(|&(id, title, _)| (id, title)).collect();
    for a in Action::ALL.into_iter().filter(|a| *a != Action::Feedback || crate::report::available()) {
        let aid = a.id();
        if !entries.iter().any(|&(id, _)| id == aid) {
            entries.push((aid, a.title()));
        }
    }

    let groups = ["Tabs & Command bar", "Page & Find", "Spaces & Split", "Window & Tools"];
    let mut cards: Vec<El> = vec![];
    let row_px = if compact { 12.0 } else { 16.0 };

    for group_name in groups {
        let mut rows: Vec<El> = vec![];
        for &(id, title) in &entries {
            if shortcut_group(id) != group_name {
                continue;
            }
            let is_builtin_quit = id == "app.quit";
            let current = s.keymap.chords(id);
            let glyphs: String = if is_builtin_quit {
                "⌘Q".to_string()
            } else {
                current.iter().map(Chord::glyphs).collect::<Vec<_>>().join(" ")
            };
            let chord_texts: String = if is_builtin_quit {
                "cmd+q".to_string()
            } else {
                current.iter().map(Chord::text).collect::<Vec<_>>().join(" ")
            };
            if !matches_query(query, &format!("shortcuts keys keybindings {group_name} {id} {title} {glyphs} {chord_texts}")) {
                continue;
            }
            let default_chords = defaults.chords(id);
            let modified = !is_builtin_quit && current != default_chords;
            let recording = s.settings.recording_key.as_deref() == Some(id);
            let id_owned = id.to_string();
            let pending = s.settings.pending_conflict.as_ref().filter(|c| c.target_id == id);
            let has_conflict = pending.is_some();

            let mut keys_view = row().gap(5.0).center_y();
            if is_builtin_quit {
                keys_view = keys_view.child(shortcut_cap(l, "⌘Q", false));
            } else if let Some(conflict) = pending {
                keys_view = keys_view.child(shortcut_cap(l, &conflict.chord.glyphs(), true));
            } else if recording {
                // Keep existing chord visible (dimmed) while recording.
                for ch in &current {
                    keys_view = keys_view.child(shortcut_cap(l, &ch.glyphs(), false).opacity(0.45));
                }
                keys_view = keys_view.child(
                    row()
                        .h(26.0)
                        .px(11.0)
                        .center_y()
                        .radius(13.0)
                        .fill(if l.dark { l.surface } else { l.page })
                        .border(1.0, accent)
                        .shadow(1.0, 3.0, if l.dark { Color::BLACK.alpha(0.30) } else { Color::BLACK.alpha(0.06) })
                        .child(text(if narrow { "Press…" } else { "Press shortcut…" }).font(l.font(11.5, 550.0)).color(accent_words(l))),
                );
            } else if current.is_empty() {
                keys_view = keys_view.child(text("Unbound").font(l.small()).color(l.quiet_for(muted_fg(l).alpha(0.80))));
            } else {
                for ch in &current {
                    keys_view = keys_view.child(shortcut_cap(l, &ch.glyphs(), false));
                }
            }

            let mut actions_row = row().gap(6.0).center_y();
            if is_builtin_quit {
                actions_row = actions_row.child(text("Built-in").font(l.font(11.5, 500.0)).color(muted_fg(l)));
            } else if recording && !has_conflict {
                if !current.is_empty() {
                    let unb_id = id_owned.clone();
                    actions_row = actions_row.child(Button::new(l, "Clear").small().press(move |s: &mut State, tx| {
                        ensure_settings_active(s);
                        unbind_key(s, &unb_id);
                        tx.animated();
                    }).key(format!("settings-key-unbind-{id}")).label(format!("Clear shortcut for {title}")));
                }
                let rec_id = id_owned.clone();
                actions_row = actions_row.child(Button::new(l, "Cancel").small().press(move |s: &mut State, tx| {
                    ensure_settings_active(s);
                    if s.settings.recording_key.as_deref() == Some(rec_id.as_str()) {
                        s.settings.recording_key = None;
                        s.settings.pending_conflict = None;
                    }
                    tx.animated();
                }).key(format!("settings-key-record-{id}")).label(format!("Cancel editing {title}")));
            } else {
                let rec_id = id_owned.clone();
                actions_row = actions_row.child(Button::new(l, "Edit").small().press(move |s: &mut State, tx| {
                    ensure_settings_active(s);
                    s.settings.recording_key = Some(rec_id.clone());
                    s.settings.pending_conflict = None;
                    s.settings.feedback = None;
                    tx.animated();
                }).key(format!("settings-key-record-{id}")).label(format!("Edit {title}")));
                if modified {
                    let rst_id = id_owned.clone();
                    actions_row = actions_row.child(Button::new(l, "Reset").small().press(move |s: &mut State, tx| {
                        reset_key(s, &rst_id);
                        tx.animated();
                    }).key(format!("settings-key-reset-{id}")).label(format!("Reset {title} to default")));
                }
            }

            // Show raw command id only while actively searching.
            let label_col = if query.is_some() && !narrow {
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text(title.to_string()).font(l.font(13.0, 500.0)).color(l.ink).truncate())
                    .child(text(id.to_string()).font(l.font(10.5, 450.0)).color(muted_fg(l)).truncate())
            } else {
                col().grow(1.0).min_w(0.0).child(text(title.to_string()).font(if compact { l.small() } else { l.font(13.0, 500.0) }).color(l.ink).truncate())
            };

            let row_main = if narrow {
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(6.0)
                    .child(label_col)
                    .child(row().w_full().min_w(0.0).gap(6.0).flex_wrap().center_y().child(keys_view).child(spacer()).child(actions_row))
            } else {
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(if compact { 8.0 } else { 10.0 })
                    .center_y()
                    .child(label_col)
                    .child(keys_view)
                    .child(actions_row)
            };

            let row_bg = if recording && !has_conflict { active_tint_bg(l) } else { Color::TRANSPARENT };
            let row_hover = if recording && !has_conflict { active_tint_bg(l) } else { l.wash(0.03) };
            let mut item_col = col()
                .key(format!("settings-key-row-{id}-{}", if narrow { "n" } else if compact { "c" } else { "w" }))
                .w_full()
                .min_w(0.0)
                .px(row_px)
                .py(if compact { 8.0 } else { 11.0 })
                .gap(8.0)
                .fill(row_bg)
                .hover_fill(row_hover)
                .child(row_main);

            // Inline conflict prompt (with one-click Replace) or inline shortcut validation error.
            if let Some(conflict) = pending {
                let replace_btn = Button::new(l, "Replace").small().primary().danger().press(|s: &mut State, tx: &mut rune::Tx| {
                    replace_conflict_chord(s);
                    tx.animated();
                }).key(format!("settings-key-replace-{id}")).label(format!("Replace shortcut for {}", conflict.other_title));
                let cancel_btn = Button::new(l, "Cancel").small().press(|s: &mut State, tx| {
                    s.settings.pending_conflict = None;
                    s.settings.feedback = None;
                    tx.animated();
                }).key(format!("settings-key-conflict-cancel-{id}")).label("Cancel shortcut replacement");
                item_col = item_col.child(
                    Message::new(l, format!("{} is already used by {}.", conflict.chord.glyphs(), conflict.other_title))
                        .error(true)
                        .action(row().gap(6.0).center_y().child(replace_btn).child(cancel_btn))
                        .view()
                        .key(format!("settings-key-conflict-{id}")),
                );
            } else if let Some(msg) = field_has_err(s, &FeedbackField::Shortcut(id_owned)) {
                item_col = item_col.child(inline_err_text(l, msg));
            }

            rows.push(item_col);
        }
        if !rows.is_empty() {
            let group_key = format!("settings-card-{}", group_name.to_ascii_lowercase().replace(' ', "-"));
            cards.push(
                col()
                    .key(group_key)
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .child(text(group_name.to_uppercase()).font(l.label()).color(muted_fg(l)).px(4.0))
                    .child(
                        Card::new(l).rows(rows).view(),
                    ),
            );
        }
    }

    if cards.is_empty() {
        return vec![];
    }

    let open_keys_btn = Button::new(l, "Open keys.toml").small().icon(&icons::ARROW_UP_RIGHT).press(|s: &mut State, tx: &mut rune::Tx| {
        s.open_keys();
        tx.animated();
    });

    let footer = row()
        .w_full()
        .min_w(0.0)
        .pt(4.0)
        .gap(10.0)
        .flex_wrap()
        .center_y()
        .child(text("Changes save automatically and apply right away.").font(l.font(12.0, 450.0)).color(muted_fg(l)).wrap().grow(1.0).min_w(0.0))
        .child(open_keys_btn);
    cards.push(footer);
    cards
}

// ---- Extensions & Mods section ------------------------------------------------------------------

/// Minimum inner card width (points) for "EXTENSIONS", the Developer mode switch, "Keyboard
/// shortcuts" and "Get extensions" to sit on one row, and for a row's controls to sit beside
/// its name.
const CHROME_EXT_HEAD_INLINE_MIN_W: f32 = 600.0;

fn extensions_cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, card_inner_w: f32) -> Vec<El> {
    let mut out = vec![];
    let pad = if compact { 12.0 } else { 16.0 };

    // 1. Extension dock & opening behaviour
    let mut toolbar_rows: Vec<El> = vec![];
    if finds(query, &["sidebar.extensions"], "sidebar extensions dock tiles buttons icons spaces toolbar pinned") {
        toolbar_rows.push(ControlRow::new(l, "Show the extension dock in the sidebar").note("Keep installed extensions in a scrolling dock above the Spaces bar.").control(Switch::new(l, "Show the extension dock in the sidebar").on(s.config.sidebar.extensions).press(|s: &mut State, tx| {
                toggle_sidebar_extensions(s);
                tx.animated();
            }).key("settings-toggle-sidebar-ext")).key(row_key("Show the extension dock in the sidebar")));
    }
    if finds(query, &["sidebar.extension_open"], "sidebar extension open tab page popover popup bitwarden") {
        let seg = Segmented::new(l, "settings-extension-open").options([("popover", "Popup over page"), ("tab", "Full tab")]).current(&s.config.sidebar.extension_open).stretch(compact || narrow).pick(|s: &mut State, val, tx| {
                set_sidebar_extension_open(s, val);
                tx.animated();
            });
        toolbar_rows.push(ControlRow::new(l, "Open extensions in").note("Popup opens a small floating window pointed at the active page (like Arc); full tab keeps logins and vaults open in a dedicated tab.").stacked(compact || narrow).control(seg).key(row_key("Open extensions in")));
    }
    if finds(query, &["sidebar.popup"], "sidebar extension popup corner left right placement position") {
        let seg = Segmented::new(l, "settings-popup-side").options([("right", "Top right"), ("left", "Top left")]).current(&s.config.sidebar.popup).stretch(compact || narrow).pick(|s: &mut State, val, tx| {
                set_sidebar_popup(s, val);
                tx.animated();
            });
        toolbar_rows.push(ControlRow::new(l, "Extension popup placement").note("Which corner of the page an extension popup opens from when using popup mode.").stacked(compact || narrow).control(seg).key(row_key("Extension popup placement")));
    }
    if !toolbar_rows.is_empty() {
        let mut card = Card::new(l).padding(pad).gap(14.0).soft(true).view()
            .key("settings-card-toolbar-&-popups")
            .child(text("TOOLBAR & POPUPS").font(l.label()).color(muted_fg(l)));
        for ch in card::divided(l, toolbar_rows) {
            card = card.child(ch);
        }
        out.push(card);
    }

    // 2. Installed extensions: Lointain's only extension manager (settings/extensions.rs).
    if finds(query, &["extensions", "sidebar.pinned_extensions"], "extensions chrome unpacked addon plugin chromium developer mode site access permissions remove install web store private keyboard shortcuts commands") {
        let stack_head = narrow || card_inner_w < CHROME_EXT_HEAD_INLINE_MIN_W;
        out.push(if s.ext_manager.shortcuts {
            super::extensions::shortcuts_card(s, l, compact, narrow, stack_head)
        } else {
            super::extensions::installed_card(s, l, compact, narrow, stack_head)
        });
    }

    // 3. Luau mods
    if finds(query, &["mods.enabled"], "mods luau scripts commands enable disable extensions") {
        let header = row()
            .w_full()
            .min_w(0.0)
            .gap(12.0)
            .center_y()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text("LUAU MODS").font(l.label()).color(muted_fg(l)))
                    .child(
                        text("Load custom command-bar scripts from the mods/ folder in your config directory.")
                            .font(l.small())
                            .color(muted_fg(l))
                            .wrap(),
                    ),
            )
            .child(Switch::new(l, "Enable Luau mods").on(s.config.mods.enabled).press(|s: &mut State, tx| {
                toggle_mods_enabled(s);
                tx.animated();
            }).key("settings-toggle-mods"));

        let mut card = Card::new(l).padding(pad).gap(12.0).soft(true).view()
            .key("settings-card-luau-mods")
            .child(header);

        if s.mod_commands.is_empty() {
            card = card.child(
                text("No mod commands loaded. Add .luau files in mods/ to register custom commands.")
                    .font(l.small())
                    .color(muted_fg(l))
                    .wrap(),
            );
        } else {
            let mut mod_list_rows: Vec<El> = vec![];
            for m in &s.mod_commands {
                let label = match m.id.split_once(':') {
                    Some((stem, _)) if !stem.is_empty() => format!("{} · {stem}.luau", m.title),
                    _ => m.title.clone(),
                };
                mod_list_rows.push(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .px(if narrow { 10.0 } else { 14.0 })
                        .py(10.0)
                        .gap(10.0)
                        .center_y()
                        .child(icon(&icons::TERMINAL, 15.0).color(muted_fg(l)))
                        .child(text(label).font(l.font(13.0, 500.0)).color(l.ink).truncate().grow(1.0).min_w(0.0))
                        .child(text("Active").font(l.font(11.5, 550.0)).color(accent_words(l))),
                );
            }
            card = card.child(
                Card::new(l).inset(true).rows(mod_list_rows).view(),
            );
        }

        let mod_actions = row()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .flex_wrap()
            .center_y()
            .child(
                Button::new(l, "Reload mods").small().icon(&icons::RELOAD).press(|s: &mut State, tx: &mut rune::Tx| {
                    if s.config.mods.enabled {
                        s.mods = Mods::load(&s.dir.join("mods"));
                    } else {
                        s.mods = Mods::default();
                    }
                    s.mod_commands = s.mods.commands();
                    set_feedback(s, FeedbackField::Global, "Reloaded Luau mods", false);
                    tx.animated();
                }).key("settings-reload-mods"),
            )
            .child(
                Button::new(l, "Open mods folder").small().icon(&icons::FOLDER).press(|s: &mut State, _tx: &mut rune::Tx| {
                    if s.dir.as_os_str() != "/nonexistent" {
                        let dir = s.dir.join("mods");
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::process::Command::new("open").arg(dir).spawn();
                    }
                }).key("settings-open-mods-folder"),
            );
        card = card.child(mod_actions);
        out.push(card);
    }

    out
}

// ---- reusable primitives ------------------------------------------------------------------------

pub(super) fn inline_err_text(l: &Look, msg: &str) -> El {
    text(msg.to_string()).font(l.font(11.5, 550.0)).color(err_fg(l)).wrap()
}
