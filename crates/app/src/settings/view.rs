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

/// Quiet structural hairline used for chrome dividers and inner row separators.
pub(super) fn quiet_line(l: &Look) -> Color {
    if l.dark { l.line } else { l.ink.alpha(0.07) }
}

/// Crisp card outline matching `border-on-surface/10` on Air and theme line in dark mode.
pub(super) fn card_border(l: &Look) -> Color {
    if l.dark { l.line } else { l.ink.alpha(0.10) }
}

/// Accent ink for selected controls and active status labels: harmonizes with coloured spaces and
/// falls back to Air's calm slate-blue on neutral (Grey/Stone) spaces.
pub(super) fn active_accent(l: &Look) -> Color {
    if l.dark {
        return l.space;
    }
    let lab = l.space.to_oklab();
    let chroma = (lab[1] * lab[1] + lab[2] * lab[2]).sqrt();
    if chroma < 0.04 {
        mix_oklab(color(&l.t.colors.query), l.ink, 0.52)
    } else {
        mix_oklab(l.space, l.ink, 0.35)
    }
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

/// Lifted muted ink in Private night so unselected labels comfortably exceed 4.5:1 AA contrast.
pub(super) fn muted_fg(l: &Look) -> Color {
    if l.dark { mix_oklab(l.muted, l.ink, 0.22) } else { l.muted }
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
        let pills = compact_nav(s, l, narrow);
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

    let mut search_box = row()
        .key("settings-search-box")
        .h(30.0)
        .px(9.0)
        .gap(6.0)
        .center_y()
        .radius(s.theme.radius.control)
        .fill(if l.dark { l.wash(0.06) } else { l.wash(0.075) })
        .border(1.0, if l.dark { l.line } else { l.ink.alpha(0.09) })
        .child(icon(&icons::SEARCH, 14.0).color(muted_fg(l)))
        .child(
            text_input(&s.settings.search, l.font(12.0, 450.0))
                .key("settings-search")
                .autofocus()
                .single_line()
                .label("Search settings")
                .placeholder(if narrow { "Search…" } else { "Search settings…" }, muted_fg(l))
                .color(l.ink)
                .caret(l.accent, l.accent.alpha(0.3))
                .grow(1.0)
                .min_w(0.0)
                .h(26.0)
                .align_y(rune::Align::Center)
                .on_edit(|s: &mut State| &mut s.settings.search)
                .on_input_change(|s: &mut State, tx| {
                    ensure_settings_active(s);
                    s.settings.recording_key = None;
                    s.settings.pending_conflict = None;
                    tx.instant();
                })
                .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                    if ev.key == Key::Escape && !s.settings.search.text.is_empty() {
                        s.settings.search = TextEdit::new("");
                        tx.animated();
                        return true;
                    }
                    false
                }),
        );
    search_box = if narrow {
        search_box.grow(1.0).min_w(0.0)
    } else if compact {
        search_box.grow(1.0).min_w(0.0).max_w(220.0)
    } else {
        search_box.w(240.0)
    };
    if !s.settings.search.text.is_empty() {
        search_box = search_box.child(
            row()
                .key("settings-search-clear")
                .size(24.0, 24.0)
                .center()
                .radius(6.0)
                .role("button")
                .focusable(true)
                .label("Clear search")
                .cursor(Cursor::Pointer)
                .hover_fill(l.wash(0.10))
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.settings.search = TextEdit::new("");
                    tx.animated();
                })
                .child(icon(&icons::CLOSE, 11.0).color(muted_fg(l))),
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
        .child(text("Passwords & privacy").font(l.font(12.0, 450.0)).color(if l.dark { muted_fg(l) } else { l.ink.alpha(0.78) }).truncate());

    rail.child(spacer())
        .child(el().w_full().h(1.0).fill(quiet_line(l)).mx(8.0).mb(5.0))
        .child(chrome_btn)
        .child(config_btn)
}

fn compact_nav(s: &State, l: &Look, narrow: bool) -> El {
    let mut bar = row()
        .key(if narrow { "settings-nav-narrow" } else { "settings-nav-compact" })
        .role("tablist")
        .focus_group()
        .label("Settings sections")
        .w_full()
        .min_w(0.0)
        .h(36.0)
        .px(6.0)
        .gap(4.0)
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
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .h(26.0)
            .px(if narrow { 4.0 } else { 8.0 })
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
        pill = if narrow {
            let ic = if active {
                if l.dark { l.space } else { mix_oklab(l.space, l.ink, 0.45) }
            } else {
                muted_fg(l)
            };
            pill.child(icon(sec.icon(), 14.0).color(ic))
        } else {
            pill.child(
                text(sec.title().to_string())
                    .font(l.font(11.5, if active { 650.0 } else { 500.0 }))
                    .color(if active { l.ink } else { muted_fg(l) })
                    .truncate(),
            )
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
        let bg = if fb.is_err { err_bg(l) } else { l.space.alpha(if l.dark { 0.20 } else { 0.12 }) };
        let fg = if fb.is_err { err_fg(l) } else { l.ink };
        let bd = if fb.is_err { err_border(l) } else { l.line };
        let mut banner = row()
            .key("settings-global-feedback")
            .w_full()
            .min_w(0.0)
            .px(12.0)
            .py(8.0)
            .gap(8.0)
            .center_y()
            .radius(s.theme.radius.control)
            .fill(bg)
            .border(1.0, bd)
            .child(text(fb.msg.clone()).font(l.small()).color(fg).wrap().grow(1.0).min_w(0.0));
        if fb.is_err {
            banner = banner.child(
                row()
                    .key("settings-feedback-dismiss")
                    .role("button")
                    .focusable(true)
                    .label("Dismiss error")
                    .size(24.0, 24.0)
                    .center()
                    .radius(6.0)
                    .cursor(Cursor::Pointer)
                    .hover_fill(l.wash(0.10))
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        s.settings.feedback = None;
                        tx.animated();
                    })
                    .child(icon(&icons::CLOSE, 11.0).color(fg)),
            );
        }
        inner = inner.child(banner);
    }

    if searching {
        let mut any = false;
        for sec in Section::ALL {
            let cards = section_cards(s, l, sec, reduced_transparency, Some(query), compact, narrow, card_inner_w);
            if !cards.is_empty() {
                any = true;
                inner = inner.child(text(sec.title().to_uppercase()).font(l.label()).color(muted_fg(l)));
                for card in cards {
                    inner = inner.child(card);
                }
            }
        }
        if !any {
            inner = inner.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .py(36.0)
                    .items_center()
                    .gap(12.0)
                    .child(icon(&icons::SEARCH, 26.0).color(muted_fg(l).alpha(0.5)))
                    .child(text(format!("No settings match \"{}\"", s.settings.search.text.trim())).font(l.strong()).color(l.ink).wrap())
                    .child(text("Passwords, cookies, and site permissions live in Chromium settings.").font(l.small()).color(muted_fg(l)).wrap())
                    .child(
                        row()
                            .gap(8.0)
                            .flex_wrap()
                            .center()
                            .child(action_button(l, s.theme.radius.control, "Clear search", false, |s, tx| {
                                s.settings.search = TextEdit::new("");
                                tx.animated();
                            }))
                            .child(action_button(l, s.theme.radius.control, "Open Chromium settings", false, |s, tx| {
                                s.run(Action::ChromiumSettings, tx);
                            })),
                    ),
            );
        }
    } else if s.settings.section == Section::General && s.bookmark_import.active {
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

fn matches_query(query: Option<&str>, haystack: &str) -> bool {
    let Some(q) = query else { return true };
    let h = haystack.to_ascii_lowercase();
    q.split_whitespace().all(|w| h.contains(w))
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
    match sec {
        Section::Appearance => appearance_cards(s, l, reduced_transparency, query, compact, narrow),
        Section::General => general_cards(s, l, query, compact, narrow),
        Section::Shortcuts => shortcuts_cards(s, l, query, compact, narrow),
        Section::Extensions => extensions_cards(s, l, query, compact, narrow, card_inner_w),
    }
}

// ---- Appearance section -------------------------------------------------------------------------

fn appearance_cards(s: &State, l: &Look, reduced_transparency: bool, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;

    // Wide live miniature browser preview (shown on desktop widths so compact opens straight onto controls).
    if query.is_none() && !compact {
        out.push(live_window_preview(s, l, reduced_transparency));
    }

    // Space colour section (quiet divider, Space selector segmented switch, swatches, Custom hex/Apply).
    if matches_query(query, "space colour color tint swatch palette hex grey gray blue appearance") {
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
                    let hex_for_space = space.color.clone();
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
                            s.settings.colour_space = Some(sid);
                            s.settings.custom_hex = TextEdit::new(hex_for_space.as_deref().unwrap_or(""));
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
            let mut swatches = row()
                .key("settings-swatches")
                .role("radiogroup")
                .focus_group()
                .label(format!("Colour for {}", sp.name))
                .w_full()
                .min_w(0.0)
                .gap(if show_labels { 6.0 } else { 8.0 })
                .center_y()
                .flex_wrap();
            let ring_col = if l.dark { l.ink } else { color("#273444") };
            let dot_hairline = if l.dark { Color::WHITE.alpha(0.14) } else { l.ink.alpha(0.11) };
            for &i in &SWATCH_ORDER {
                let name = SWATCHES[i];
                let c = color(s.theme.space_color(i));
                let on = sp.color.is_none() && sp.hue % SWATCHES.len() == i;
                if show_labels {
                    swatches = swatches.child(
                        row()
                            .key(format!("settings-swatch-{i}"))
                            .role("radio")
                            .checked(on)
                            .focusable(true)
                            .focus_selected(on)
                            .label(format!("Colour {name}"))
                            .h(30.0)
                            .pl(6.0)
                            .pr(10.0)
                            .gap(6.0)
                            .center_y()
                            .radius(15.0)
                            .cursor(Cursor::Pointer)
                            .fill(if on { c.alpha(0.24) } else { l.wash(0.04) })
                            .border(if on { 1.5 } else { 1.0 }, if on { ring_col } else { card_border(l) })
                            .hover_fill(c.alpha(0.18))
                            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                                set_space_colour_for(s, space_id, SpaceColor::Palette(i), name);
                                s.settings.custom_hex = TextEdit::new("");
                                tx.animated();
                            })
                            .child(el().size(14.0, 14.0).radius(7.0).fill(c).border(1.0, dot_hairline))
                            .child(text(name.to_string()).font(l.font(12.0, if on { 650.0 } else { 500.0 })).color(l.ink)),
                    );
                } else {
                    swatches = swatches.child(
                        row()
                            .key(format!("settings-swatch-{i}"))
                            .role("radio")
                            .checked(on)
                            .focusable(true)
                            .focus_selected(on)
                            .label(format!("Colour {name}"))
                            .size(36.0, 36.0)
                            .center()
                            .radius(18.0)
                            .cursor(Cursor::Pointer)
                            .border(2.0, if on { ring_col } else { Color::TRANSPARENT })
                            .hover_fill(l.wash(0.06))
                            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                                set_space_colour_for(s, space_id, SpaceColor::Palette(i), name);
                                s.settings.custom_hex = TextEdit::new("");
                                tx.animated();
                            })
                            .child(el().size(28.0, 28.0).radius(14.0).fill(c).border(1.0, dot_hairline)),
                    );
                }
            }
            sec = sec.child(swatches);

            let hex_err = field_has_err(s, &FeedbackField::CustomHex);
            let saved_hex = sp.color.as_deref().unwrap_or("");
            let hex_dirty = !s.settings.custom_hex.text.trim().eq_ignore_ascii_case(saved_hex);
            let hex_placeholder = sp.color(&s.theme).to_ascii_uppercase();
            let mut hex_controls = row()
                .gap(8.0)
                .center_y()
                .child(
                    row()
                        .w(if narrow { 98.0 } else { 114.0 })
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .radius(r)
                        .fill(l.wash(0.045))
                        .border(1.0, if hex_err.is_some() { err_border(l) } else { card_border(l) })
                        .child(
                            text_input(&s.settings.custom_hex, l.body())
                                .key("settings-hex-input")
                                .single_line()
                                .label("Custom space hex colour")
                                .placeholder(&hex_placeholder, muted_fg(l))
                                .color(l.ink)
                                .caret(l.accent, l.accent.alpha(0.3))
                                .grow(1.0)
                                .min_w(0.0)
                                .h(28.0)
                                .align_y(rune::Align::Center)
                                .on_edit(|s: &mut State| &mut s.settings.custom_hex)
                                .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                                    if ev.key == Key::Enter {
                                        apply_custom_hex(s);
                                        tx.animated();
                                        return true;
                                    }
                                    false
                                }),
                        ),
                )
                .child(action_button(l, r, "Apply", hex_dirty, |s, tx| {
                    apply_custom_hex(s);
                    tx.animated();
                }));
            if hex_dirty {
                hex_controls = hex_controls.child(text("Unsaved").font(l.font(11.0, 550.0)).color(muted_fg(l)));
            }
            let hex_row = if narrow {
                col()
                    .key("settings-space-colour-hex")
                    .w_full()
                    .min_w(0.0)
                    .gap(6.0)
                    .child(text("Custom hex").font(l.body()).color(l.ink))
                    .child(hex_controls.flex_wrap())
            } else {
                row()
                    .key("settings-space-colour-hex")
                    .w_full()
                    .min_w(0.0)
                    .gap(12.0)
                    .flex_wrap()
                    .center_y()
                    .child(text("Custom hex").font(l.body()).color(l.ink))
                    .child(spacer())
                    .child(hex_controls)
            };
            sec = sec.child(hex_row);
            if let Some(msg) = hex_err {
                sec = sec.child(inline_err_text(l, msg));
            }
            out.push(sec);
        }
    }

    // All spaces section (quiet top divider, clean rows with hairlines matching Settings.png).
    let mut rows: Vec<El> = vec![];
    if matches_query(query, "transparency glass frost window frame desktop shows through blur opacity appearance") {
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
        let seg = segmented(
            l,
            r,
            "settings-glass",
            &opts,
            effective_level,
            disabled,
            compact || narrow,
            |s, val, tx| {
                set_transparency(s, val);
                tx.animated();
            },
        );
        rows.push(appearance_row(l, "Window transparency", note, seg, compact || narrow));
    }

    if matches_query(query, "page colour color scheme light dark mode system websites macos appearance") {
        let seg = segmented(
            l,
            r,
            "settings-scheme",
            &[("light", "Light".into()), ("system", "System".into()), ("dark", "Dark".into())],
            &s.config.pages.scheme,
            false,
            compact || narrow,
            |s, val, tx| {
                set_page_scheme(s, val);
                tx.animated();
            },
        );
        rows.push(appearance_row(l, "Page colour scheme", None, seg, compact || narrow));
    }

    if matches_query(query, "private browsing look night theme dark incognito appearance") {
        let seg = segmented(
            l,
            r,
            "settings-private",
            &[("night", "Night".into()), ("theme", "Air".into())],
            &s.config.private.look,
            false,
            compact || narrow,
            |s, val, tx| {
                set_private_look(s, val);
                tx.animated();
            },
        );
        rows.push(appearance_row(l, "Private browsing look", None, seg, compact || narrow));
    }

    if matches_query(query, "icon labels minimalist compact captions text pickers appearance") {
        rows.push(appearance_row(
            l,
            "Show labels on icon pickers",
            None,
            toggle_switch(l, "settings-toggle-icon-labels", "Show labels on icon pickers", s.config.icon_labels, |s, tx| {
                toggle_icon_labels(s);
                tx.animated();
            }),
            false,
        ));
    }

    if !rows.is_empty() {
        let mut all_spaces = col()
            .key("settings-card-all-spaces")
            .w_full()
            .min_w(0.0)
            .gap(0.0)
            .child(el().w_full().h(1.0).fill(quiet_line(l)))
            .child(
                text("All spaces")
                    .font(l.font(15.5, 650.0).tracking(-0.2))
                    .color(l.ink)
                    .pt(14.0)
                    .pb(6.0),
            );
        for (idx, row_el) in rows.into_iter().enumerate() {
            if idx > 0 {
                all_spaces = all_spaces.child(el().w_full().h(1.0).fill(quiet_line(l)));
            }
            all_spaces = all_spaces.child(row_el);
        }
        out.push(all_spaces);
    }
    out
}

fn appearance_row(l: &Look, title: &str, note: Option<&str>, control: El, stack: bool) -> El {
    let info = match note {
        Some(desc) => col()
            .min_w(0.0)
            .gap(2.0)
            .child(text(title.to_string()).font(l.body()).color(l.ink).wrap())
            .child(text(desc.to_string()).font(l.small()).color(muted_fg(l)).wrap()),
        None => col().min_w(0.0).child(text(title.to_string()).font(l.body()).color(l.ink).wrap()),
    };
    if stack {
        col().w_full().min_w(0.0).py(10.0).gap(8.0).child(info.w_full()).child(control)
    } else {
        row().w_full().min_w(0.0).py(12.0).gap(16.0).center_y().child(info.grow(1.0).min_w(0.0)).child(control)
    }
}

/// Wide live miniature browser reflecting space colour, transparency level, page colour scheme
/// (Light / System / Dark), and the faded Alpine start screen via `start::horizon_pixels()`.
fn live_window_preview(s: &State, l: &Look, reduced_transparency: bool) -> El {
    let space_id = target_space_id(s);
    let sp = s.b.space(space_id).unwrap_or_else(|| s.b.current());
    let active_colour = if s.b.in_private() {
        if crate::private::is_night(s) { "Night".to_string() } else { "Air theme".to_string() }
    } else {
        sp.color.clone().unwrap_or_else(|| SWATCHES[sp.hue % SWATCHES.len()].to_string())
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
        Look::new(&s.theme, sp.color(&s.theme))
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
                .font(l.font(11.5, 500.0))
                .color(muted_fg(l))
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(text("Live preview").font(l.font(11.5, 500.0)).color(muted_fg(l).alpha(0.75)));

    col()
        .key("settings-appearance-preview")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(frame)
        .child(caption)
}

// ---- General section ----------------------------------------------------------------------------

fn general_cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool) -> Vec<El> {
    let mut out = vec![];
    search_engine_card(s, l, query, compact, narrow, &mut out);

    // 1b. Import bookmarks (Settings → General inline folder importer)
    if let Some(card) = crate::bookmark_import::general_entry_card(s, l, query, compact, narrow) {
        out.push(card);
    }

    startup_card(s, l, query, compact, narrow, &mut out);
    tabs_card(s, l, query, compact, narrow, &mut out);
    shelf_card(s, l, query, compact, narrow, &mut out);
    history_card(s, l, query, compact, narrow, &mut out);
    downloads_card(s, l, query, compact, narrow, &mut out);
    privacy_card(s, l, query, compact, narrow, &mut out);
    logins_card(s, l, query, compact, narrow, &mut out);
    ai_card(s, l, query, compact, narrow, &mut out);
    updates_card(s, l, query, compact, narrow, &mut out);
    reset_card(s, l, query, compact, narrow, &mut out);
    out
}

/// 1. Search engine (3-column preset grid + custom template + suggestions)
fn search_engine_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    let r = s.theme.radius.control;
    if matches_query(query, "search engine duckduckgo kagi google brave perplexity startpage custom url query general") {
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
                .gap(8.0)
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
        let search_err = name_err.or(url_err);
        let search_dirty = s.settings.search_name.text.trim() != s.config.search.name
            || s.settings.search_url.text.trim() != s.config.search.url;
        let name_border = if name_err.is_some() { err_border(l) } else { card_border(l) };
        let url_border = if url_err.is_some() { err_border(l) } else { card_border(l) };

        let name_box = row()
            .w(if compact { 120.0 } else { 156.0 })
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, name_border)
            .child(
                text_input(&s.settings.search_name, l.body())
                    .key("settings-search-name")
                    .single_line()
                    .label("Search engine name")
                    .placeholder("Engine name", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.search_name)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_custom_search(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let url_box = row()
            .grow(1.0)
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, url_border)
            .child(
                text_input(&s.settings.search_url, l.body())
                    .key("settings-search-url")
                    .single_line()
                    .label("Search URL template")
                    .placeholder("https://example.com/?q={}", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.search_url)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_custom_search(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let save_btn = solid_button(l, r, "Save", |s, tx| {
            apply_custom_search(s);
            tx.animated();
        });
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
                        .child(row().w_full().min_w(0.0).gap(8.0).center_y().child(name_box.grow(1.0)).child(save_btn)),
                )
                .child(
                    col()
                        .w_full()
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text("Search URL template").font(l.font(11.5, 500.0)).color(muted_fg(l)))
                        .child(url_box.w_full()),
                )
        } else {
            row()
                .key("settings-custom-search-wide")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(col().w(156.0).gap(4.0).child(text("Engine name").font(l.font(11.5, 500.0)).color(muted_fg(l))).child(name_box))
                .child(col().grow(1.0).min_w(0.0).gap(4.0).child(text("Search URL template").font(l.font(11.5, 500.0)).color(muted_fg(l))).child(url_box))
                .child(col().gap(4.0).child(text(" ").font(l.font(11.5, 500.0)).color(Color::TRANSPARENT)).child(save_btn))
        };
        let mut custom = col().w_full().min_w(0.0).gap(6.0).child(custom_inputs);
        if search_dirty {
            custom = custom.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(8.0)
                    .center_y()
                    .child(text("Use {} where your search words go.").font(l.font(11.0, 450.0)).color(muted_fg(l)).wrap().grow(1.0).min_w(0.0))
                    .child(text("Unsaved").font(l.font(11.0, 550.0)).color(muted_fg(l))),
            );
        }
        if let Some(msg) = search_err {
            custom = custom.child(inline_err_text(l, msg));
        }

        // Search suggestions mode (Auto / Off / Custom URL)
        let sug_mode = match &s.config.search.suggest {
            lointain_core::config::Suggest::Auto => "auto",
            lointain_core::config::Suggest::Off => "off",
            lointain_core::config::Suggest::Url(_) => "custom",
        };
        let sug_seg = segmented(
            l,
            r,
            "settings-search-suggest-mode",
            &[("auto", "Auto".into()), ("off", "Off".into())],
            sug_mode,
            false,
            compact || narrow,
            |s, val, tx| {
                set_search_suggest_mode(s, val);
                tx.animated();
            },
        );
        let sug_err = field_has_err(s, &FeedbackField::SearchSuggest);
        let current_sug_url = match &s.config.search.suggest {
            lointain_core::config::Suggest::Url(u) => u.as_str(),
            _ => "",
        };
        let sug_dirty = s.settings.search_suggest.text.trim() != current_sug_url;
        let sug_input = row()
            .grow(1.0)
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, if sug_err.is_some() { err_border(l) } else { card_border(l) })
            .child(
                text_input(&s.settings.search_suggest, l.small())
                    .key("settings-search-suggest-url")
                    .single_line()
                    .label("Custom suggest URL template")
                    .placeholder("Custom suggest URL with {} (optional)", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.search_suggest)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_custom_search_suggest(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let sug_save = action_button(l, r, "Save", sug_dirty, |s, tx| {
            apply_custom_search_suggest(s);
            tx.animated();
        });
        let mut suggest_block = col()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .child(setting_row(
                s,
                l,
                "Search suggestions",
                "Autocomplete suggestions in the command bar (always off in private browsing).",
                sug_seg,
                compact || narrow,
            ))
            .child(row().w_full().min_w(0.0).gap(8.0).center_y().child(sug_input).child(sug_save));
        if let Some(msg) = sug_err {
            suggest_block = suggest_block.child(inline_err_text(l, msg));
        }

        out.push(general_card(
            s,
            l,
            "Search engine",
            compact,
            vec![
                grid,
                el().w_full().h(1.0).fill(quiet_line(l)),
                custom,
                el().w_full().h(1.0).fill(quiet_line(l)),
                suggest_block,
            ],
        ));
    }
}

/// 2. Startup & Sidebar (matches 6.1.png top rows + preserves Sidebar side & Home page URL)
fn startup_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    let r = s.theme.radius.control;
    let mut startup_rows: Vec<El> = vec![];
    if matches_query(query, "restore previous session bring back startup tabs spaces reopen general") {
        startup_rows.push(compact_toggle_row(
            l,
            "Restore previous session",
            toggle_switch(l, "settings-toggle-restore", "Restore previous session", s.config.restore_session, |s, tx| {
                toggle_restore_session(s);
                tx.animated();
            }),
        ));
    }

    if matches_query(query, "ask your agent claude code command bar option return task general") {
        startup_rows.push(compact_toggle_row(
            l,
            "Ask your agent (⌥↵, runs Claude Code)",
            toggle_switch(l, "settings-toggle-ask-agent", "Ask your agent from the command bar", s.config.agents.ask, |s, tx| {
                toggle_ask_agent(s);
                tx.animated();
            }),
        ));
    }

    if matches_query(query, "sidebar visible show hide launch default general") {
        startup_rows.push(compact_toggle_row(
            l,
            "Show sidebar on launch",
            toggle_switch(l, "settings-toggle-sidebar-visible", "Show sidebar on launch", s.config.sidebar.visible, |s, tx| {
                toggle_sidebar_visible(s);
                tx.animated();
            }),
        ));
    }

    if matches_query(query, "default spaces first run workspaces startup general") {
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
                    row()
                        .key(format!("settings-space-rm-{i}"))
                        .size(22.0, 22.0)
                        .center()
                        .radius(11.0)
                        .role("button")
                        .focusable(true)
                        .label(format!("Remove {name}"))
                        .cursor(Cursor::Pointer)
                        .hover_fill(l.wash(0.10))
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                            remove_default_space(s, i);
                            tx.animated();
                        })
                        .child(icon(&icons::CLOSE, 10.0).color(muted_fg(l))),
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
                row()
                    .grow(1.0)
                    .min_w(0.0)
                    .h(34.0)
                    .px(10.0)
                    .center_y()
                    .radius(r)
                    .fill(l.wash(0.04))
                    .border(1.0, if sp_err.is_some() { err_border(l) } else { card_border(l) })
                    .child(
                        text_input(&s.settings.new_space_name, l.body())
                            .key("settings-new-space-input")
                            .single_line()
                            .label("Add space name")
                            .placeholder("Add space name…", muted_fg(l))
                            .color(l.ink)
                            .caret(l.accent, l.accent.alpha(0.3))
                            .grow(1.0)
                            .min_w(0.0)
                            .h(28.0)
                            .align_y(rune::Align::Center)
                            .on_edit(|s: &mut State| &mut s.settings.new_space_name)
                            .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                                if ev.key == Key::Enter {
                                    add_default_space(s);
                                    tx.animated();
                                    return true;
                                }
                                false
                            }),
                    ),
            )
            .child(action_button(l, r, "Add", false, |s, tx| {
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
        startup_rows.push(block);
    }

    if matches_query(query, "sidebar side position left right edge layout general") {
        let side_seg = segmented(
            l,
            r,
            "settings-sidebar-side",
            &[("left", "Left".into()), ("right", "Right".into())],
            &s.config.sidebar.side,
            false,
            compact || narrow,
            |s, val, tx| {
                set_sidebar_side(s, val);
                tx.animated();
            },
        );
        startup_rows.push(setting_row(
            s,
            l,
            "Sidebar side",
            "Place the sidebar along the left or right edge of the window.",
            side_seg,
            compact || narrow,
        ));
    }

    if matches_query(query, "swipe gesture trackpad two fingers horizontal scroll switch spaces arc sidebar general") {
        startup_rows.push(setting_row(
            s,
            l,
            "Swipe between spaces",
            "Swipe sideways with two fingers on the sidebar to move to the next or previous space.",
            toggle_switch(l, "settings-toggle-swipe-spaces", "Swipe between spaces", s.config.sidebar.swipe_spaces, |s, tx| {
                toggle_swipe_spaces(s);
                tx.animated();
            }),
            false,
        ));
    }

    if matches_query(query, "home page homepage start url new tab general") {
        let home_dirty = s.settings.home_url.text.trim() != s.config.home;
        let home_input = row()
            .grow(1.0)
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, card_border(l))
            .child(
                text_input(&s.settings.home_url, l.small())
                    .key("settings-home-url")
                    .single_line()
                    .label("Home page URL")
                    .placeholder("Leave empty for command bar only", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.home_url)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_home_url(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let home_save = action_button(l, r, "Save", home_dirty, |s, tx| {
            apply_home_url(s);
            tx.animated();
        });
        startup_rows.push(
            col()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .child(text("Home page URL").font(l.body()).color(l.ink))
                .child(text("Optional address opened in a new tab. Leave empty to open the command bar.").font(l.small()).color(muted_fg(l)).wrap())
                .child(row().w_full().min_w(0.0).gap(8.0).center_y().child(home_input).child(home_save)),
        );
    }

    if !startup_rows.is_empty() {
        out.push(general_card(s, l, "Startup & Sidebar", compact, interleave_dividers(l, startup_rows)));
    }
}

/// 2b. Tabs: sleeping tabs & awake working-set limit
fn tabs_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    let r = s.theme.radius.control;
    let mut rows: Vec<El> = vec![];
    if matches_query(query, "tabs sleep tabs after sleeping asleep wake unload suspend memory idle never minutes hours general") {
        let minutes = s.config.tabs.sleep_after;
        let options: Vec<(&'static str, String)> = SLEEP_AFTER_KEYS
            .iter()
            .zip(lointain_core::settings::SLEEP_AFTER_CHOICES)
            .map(|(key, (_, label))| (*key, (*label).to_string()))
            .collect();
        let sleep_seg = segmented(
            l,
            r,
            "settings-sleep-after",
            &options,
            &minutes.to_string(),
            false,
            compact || narrow,
            |s, val, tx| {
                if let Ok(minutes) = val.parse::<u32>() {
                    set_sleep_after(s, minutes);
                }
                tx.animated();
            },
        );
        let mut block = col().w_full().min_w(0.0).gap(8.0).child(setting_row(
            s,
            l,
            "Sleep tabs after",
            "A tab out of view this long lets its page go and keeps its place. Waking it loads the page again. A page that is playing, in a call, downloading, or has unsaved form edits stays awake; private tabs never sleep.",
            sleep_seg,
            true,
        ));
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
    if matches_query(query, "tabs kept awake limit memory ram sleep cap unlimited general") {
        let count = s.config.tabs.max_awake;
        let options: Vec<(&'static str, String)> = MAX_AWAKE_KEYS
            .iter()
            .zip(lointain_core::settings::MAX_AWAKE_CHOICES)
            .map(|(key, (_, label))| (*key, (*label).to_string()))
            .collect();
        let awake_seg = segmented(
            l,
            r,
            "settings-max-awake",
            &options,
            &count.to_string(),
            false,
            compact || narrow,
            |s, val, tx| {
                if let Ok(count) = val.parse::<u32>() {
                    set_max_awake(s, count);
                }
                tx.animated();
            },
        );
        let mut block = col().w_full().min_w(0.0).gap(8.0).child(setting_row(
            s,
            l,
            "Tabs kept awake",
            "Past this many, the tab you left longest ago goes to sleep 30 seconds after you leave it. Waking it loads the page again (you lose your scroll position). Kept and private tabs do not count.",
            awake_seg,
            true,
        ));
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
        out.push(general_card(s, l, "Tabs", compact, rows));
    }
}

/// 2c. The shelf: how long what was let go waits there. The one place that says it is deleted.
fn shelf_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if !matches_query(query, "shelf delete shelved items after days let go archive folders spaces expire keep never general") {
        return;
    }
    let days = s.config.shelf.keep_days;
    let options: Vec<(&'static str, String)> = KEEP_DAYS_KEYS
        .iter()
        .zip(lointain_core::settings::KEEP_DAYS_CHOICES)
        .map(|(key, (_, label))| (*key, (*label).to_string()))
        .collect();
    let seg = segmented(l, s.theme.radius.control, "settings-keep-days", &options, &days.to_string(), false, compact || narrow, |s, val, tx| {
        if let Ok(days) = val.parse::<u32>() {
            set_keep_days(s, days);
        }
        tx.animated();
    });
    let mut block = col().w_full().min_w(0.0).gap(8.0).child(setting_row(
        s,
        l,
        "Delete shelved items after",
        "Folders and Spaces you let go wait on the shelf (⌘T, then Shelf) this long, then they are deleted for good, a Space with its logins. Tabs you close stay there until you quit.",
        seg,
        true,
    ));
    if !lointain_core::settings::KEEP_DAYS_CHOICES.iter().any(|(d, _)| *d == days) {
        block = block.child(
            text(format!("Now {}, set in config.toml.", lointain_core::settings::days_label(days, "Never")))
                .key("settings-keep-days-custom")
                .font(l.small())
                .color(muted_fg(l))
                .wrap(),
        );
    }
    out.push(general_card(s, l, "Shelf", compact, vec![block]));
}

/// 2d. History: how long a visit is kept.
fn history_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if !matches_query(query, "keep history for visits pages delete old expire retention privacy days months year forever general") {
        return;
    }
    let days = s.config.history.keep_days;
    let options: Vec<(&'static str, String)> = KEEP_HISTORY_KEYS
        .iter()
        .zip(lointain_core::settings::KEEP_HISTORY_CHOICES)
        .map(|(key, (_, label))| (*key, (*label).to_string()))
        .collect();
    let seg = segmented(l, s.theme.radius.control, "settings-keep-history", &options, &days.to_string(), false, compact || narrow, |s, val, tx| {
        if let Ok(days) = val.parse::<u32>() {
            set_keep_history(s, days);
        }
        tx.animated();
    });
    let mut block = col().w_full().min_w(0.0).gap(8.0).child(setting_row(
        s,
        l,
        "Keep history for",
        "Pages you visited longer ago than this are deleted for good. A change takes effect the next time Lointain starts, or about a day later if you leave it open.",
        seg,
        true,
    ));
    if !lointain_core::settings::KEEP_HISTORY_CHOICES.iter().any(|(d, _)| *d == days) {
        block = block.child(
            text(format!("Now {}, set in config.toml.", lointain_core::settings::days_label(days, "Forever")))
                .key("settings-keep-history-custom")
                .font(l.small())
                .color(muted_fg(l))
                .wrap(),
        );
    }
    out.push(general_card(s, l, "History", compact, vec![block]));
}

/// 3. Downloads
fn downloads_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    let r = s.theme.radius.control;
    let mut dl_rows: Vec<El> = vec![];
    if matches_query(query, "downloads folder path save location home folder dialog finder general") {
        let dl_err = field_has_err(s, &FeedbackField::Downloads);
        let dl_dirty = s.settings.downloads_folder.text.trim() != s.config.downloads.folder;
        let input_box = row()
            .grow(1.0)
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, if dl_err.is_some() { err_border(l) } else { card_border(l) })
            .child(
                text_input(&s.settings.downloads_folder, l.body())
                    .key("settings-downloads-folder")
                    .single_line()
                    .label("Download folder")
                    .placeholder("~/Downloads", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.downloads_folder)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_downloads_folder(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let mut btns = row()
            .gap(8.0)
            .center_y()
            .child(solid_button(l, r, "Save", |s, tx| {
                apply_downloads_folder(s);
                tx.animated();
            }))
            .child(action_button(l, r, "Reveal", false, |s, _tx| {
                let raw = s.settings.downloads_folder.text.trim();
                let path_str = if raw.is_empty() { s.config.downloads.folder.as_str() } else { raw };
                let dir = files::resolve(&s.dir, path_str);
                let _ = std::process::Command::new("open").arg(dir).spawn();
            }));
        if dl_dirty {
            btns = btns.child(text("Unsaved").font(l.font(11.0, 550.0)).color(muted_fg(l)));
        }
        let folder_row = if narrow {
            col().w_full().min_w(0.0).gap(8.0).child(input_box.w_full()).child(btns.flex_wrap())
        } else {
            row().w_full().min_w(0.0).gap(8.0).center_y().child(input_box).child(btns)
        };
        let mut block = col()
            .w_full()
            .min_w(0.0)
            .gap(4.0)
            .child(text("Download folder").font(l.font(11.5, 500.0)).color(muted_fg(l)))
            .child(folder_row);
        if let Some(msg) = dl_err {
            block = block.child(inline_err_text(l, msg));
        }
        dl_rows.push(block);
    }

    if matches_query(query, "downloads sidebar cards progress show hide general") {
        dl_rows.push(compact_toggle_row(
            l,
            "Show downloads in sidebar",
            toggle_switch(l, "settings-toggle-downloads-sidebar", "Show downloads in sidebar", s.config.downloads.sidebar, |s, tx| {
                toggle_downloads_sidebar(s);
                tx.animated();
            }),
        ));
    }

    if matches_query(query, "downloads pdf preview viewer tab browser external general") {
        dl_rows.push(setting_row(
            s,
            l,
            "Open saved PDFs in Lointain",
            "PDFs you download or open from your Mac show in a tab. PDFs on websites always show in a tab.",
            toggle_switch(l, "settings-toggle-preview-pdfs", "Open saved PDFs in Lointain", s.config.downloads.preview_pdfs, |s, tx| {
                toggle_preview_pdfs(s);
                tx.animated();
            }),
            false,
        ));
    }

    if !dl_rows.is_empty() {
        out.push(general_card(s, l, "Downloads", compact, interleave_dividers(l, dl_rows)));
    }
}

/// 4. Privacy & site data (explicitly names passwords, cookies, and site permissions)
fn privacy_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    let r = s.theme.radius.control;
    if matches_query(query, "privacy passwords cookies site permissions security history cache chromium chrome://settings general") {
        let mut actions = row()
            .gap(8.0)
            .flex_wrap()
            .center_y()
            .child(action_button(l, r, "Open Chromium settings", false, |s, tx| {
                s.run(Action::ChromiumSettings, tx);
            }));
        if compact {
            actions = actions.child(action_button(l, r, "Config folder", false, |s, tx| {
                s.run(Action::OpenConfig, tx);
            }));
        }
        let body = if compact || narrow {
            col()
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(text("Privacy & site data").font(l.font(13.5, 650.0)).color(l.ink))
                .child(actions)
        } else {
            row()
                .w_full()
                .min_w(0.0)
                .gap(16.0)
                .center_y()
                .child(text("Privacy & site data").font(l.font(13.5, 650.0)).color(l.ink).grow(1.0).min_w(0.0))
                .child(actions)
        };
        out.push(
            col()
                .key("settings-card-privacy-&-site-data")
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .padding(if compact { 14.0 } else { 20.0 })
                .radius(r + 4.0)
                .fill(if l.dark { l.surface } else { l.page })
                .border(1.0, card_border(l))
                .child(body)
                // Chromium's settings open as a tab in this Space, so they are this Space's.
                .child(
                    text(format!(
                        "Chromium settings open in {}: each Space has its own saved passwords, autofill and site permissions.",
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
    if !matches_query(query, "logins per space cookies cookie jar site data reset sign out log out accounts privacy spaces forget unused general") {
        return;
    }
    let r = s.theme.radius.control;
    let rows: Vec<El> = s
        .b
        .spaces
        .iter()
        .filter(|sp| !sp.private)
        .map(|sp| {
            let space = sp.id;
            let key = format!("settings-sign-out-{}", sp.id.0);
            let back = key.clone();
            let button = action_button(l, r, "Reset\u{2026}", false, move |s, tx| {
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
            if compact || narrow {
                col().w_full().min_w(0.0).gap(8.0).child(info.w_full()).child(button)
            } else {
                row().w_full().min_w(0.0).gap(16.0).center_y().child(info.grow(1.0).min_w(0.0)).child(button)
            }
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
            let button = action_button(l, r, "Forget\u{2026}", false, move |s, tx| {
                s.open_forget_jars_popup(vec![entry.clone()], Some(back.clone()), tx);
            })
            .key(key)
            .label(if name.is_empty() { format!("Forget unused logins (jar {jar})") } else { format!("Forget the logins {name} used") });
            let label = if name.is_empty() { format!("Unused logins (jar {jar})") } else { format!("Last used by {name}") };
            let info = col()
                .min_w(0.0)
                .gap(2.0)
                .child(text(label).font(l.font(13.0, 550.0)).color(l.ink).truncate().min_w(0.0))
                .child(text("No Space uses these now").font(l.small()).color(muted_fg(l)).truncate().min_w(0.0));
            if compact || narrow {
                col().w_full().min_w(0.0).gap(8.0).child(info.w_full()).child(button)
            } else {
                row().w_full().min_w(0.0).gap(16.0).center_y().child(info.grow(1.0).min_w(0.0)).child(button)
            }
        })
        .collect();
    let line = "Each Space keeps its own cookies, logins and site data: signing in to a site in one never signs you in to another.";
    let mut children = vec![text(line).key("settings-logins-line").font(l.small()).color(muted_fg(l)).wrap()];
    children.extend(interleave_dividers(l, rows.into_iter().chain(kept).collect()));
    out.push(general_card(s, l, "Logins per Space", compact, children));
}

/// 5. AI Assistant (provider, model, local endpoint; secrets stay in keychain, never config.toml).
/// Not drawn, nor found by the search, while `HIDDEN_SECTIONS` in core's settings.rs names it.
fn ai_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    if !lointain_core::settings::SettingSection::Ai.offered() {
        return;
    }
    let r = s.theme.radius.control;
    if matches_query(query, "ai assistant provider model endpoint openrouter chatgpt ollama llm general") {
        let current_provider = if s.config.ai.provider.is_empty() { "none" } else { s.config.ai.provider.as_str() };
        let prov_seg = segmented(
            l,
            r,
            "settings-ai-provider",
            &[
                ("none", "None".into()),
                ("openrouter", "OpenRouter".into()),
                ("chatgpt", "ChatGPT".into()),
                ("ollama", "Ollama".into()),
            ],
            current_provider,
            false,
            compact || narrow,
            |s, val, tx| {
                set_ai_provider(s, val);
                tx.animated();
            },
        );
        let ep_err = field_has_err(s, &FeedbackField::AiEndpoint);
        let ai_dirty = s.settings.ai_model.text.trim() != s.config.ai.model
            || s.settings.ai_endpoint.text.trim() != s.config.ai.endpoint;
        let model_box = row()
            .w(if compact { 120.0 } else { 170.0 })
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, card_border(l))
            .child(
                text_input(&s.settings.ai_model, l.small())
                    .key("settings-ai-model")
                    .single_line()
                    .label("AI model")
                    .placeholder("e.g. gpt-4o or llama3.2", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.ai_model)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_ai_details(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let endpoint_box = row()
            .grow(1.0)
            .min_w(0.0)
            .h(34.0)
            .px(10.0)
            .center_y()
            .radius(r)
            .fill(l.wash(0.04))
            .border(1.0, if ep_err.is_some() { err_border(l) } else { card_border(l) })
            .child(
                text_input(&s.settings.ai_endpoint, l.small())
                    .key("settings-ai-endpoint")
                    .single_line()
                    .label("AI endpoint URL")
                    .placeholder("http://127.0.0.1:11434 (optional)", muted_fg(l))
                    .color(l.ink)
                    .caret(l.accent, l.accent.alpha(0.3))
                    .grow(1.0)
                    .min_w(0.0)
                    .h(28.0)
                    .align_y(rune::Align::Center)
                    .on_edit(|s: &mut State| &mut s.settings.ai_endpoint)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        if ev.key == Key::Enter {
                            apply_ai_details(s);
                            tx.animated();
                            return true;
                        }
                        false
                    }),
            );
        let ai_save = action_button(l, r, "Save", ai_dirty, |s, tx| {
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
            s,
            l,
            "AI Assistant",
            compact,
            interleave_dividers(
                l,
                vec![
                    setting_row(
                        s,
                        l,
                        "AI provider",
                        "Choose the active provider for Lointain AI features.",
                        prov_seg,
                        compact || narrow,
                    ),
                    ai_detail_block,
                ],
            ),
        ));
    }
}

/// 6. Reset defaults
fn reset_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    let r = s.theme.radius.control;
    if matches_query(query, "reset defaults config restore factory general") {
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
                        .child(text("Reset settings to defaults?").font(l.font(13.5, 650.0)).color(l.ink))
                        .child(
                            text("Restores Lointain's default preferences. Extensions, comments, keyboard shortcuts, and space colours are not changed.")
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
                            row()
                                .key("settings-reset-confirm")
                                .role("button")
                                .focusable(true)
                                .label("Confirm reset defaults")
                                .h(34.0)
                                .px(14.0)
                                .center_y()
                                .radius(r)
                                .fill(err_fg(l))
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                                    reset_all_defaults(s);
                                    tx.animated();
                                })
                                .child(text("Confirm reset").font(l.font(12.5, 650.0)).color(if l.dark { color("#121016") } else { Color::WHITE })),
                        )
                        .child(action_button(l, r, "Cancel", false, |s, tx| {
                            s.settings.reset_armed = false;
                            tx.animated();
                        })),
                )
        } else {
            let reset_btn = row()
                .key("settings-reset-btn")
                .role("button")
                .focusable(true)
                .label("Reset settings to defaults")
                .h(34.0)
                .px(14.0)
                .center_y()
                .radius(r)
                .fill(err_bg(l))
                .hover_fill(err_fg(l).alpha(if l.dark { 0.24 } else { 0.16 }))
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.settings.reset_armed = true;
                    tx.animated();
                })
                .child(text("Reset defaults").font(l.font(12.5, 550.0)).color(err_fg(l)));
            if compact || narrow {
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0)
                    .child(text("Reset").font(l.font(13.5, 650.0)).color(l.ink))
                    .child(reset_btn)
            } else {
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(16.0)
                    .center_y()
                    .child(text("Reset").font(l.font(13.5, 650.0)).color(l.ink).grow(1.0).min_w(0.0))
                    .child(reset_btn)
            }
        };
        out.push(
            col()
                .key("settings-card-reset")
                .w_full()
                .min_w(0.0)
                .padding(if compact { 14.0 } else { 20.0 })
                .radius(r + 4.0)
                .fill(if l.dark { l.surface } else { l.page })
                .border(1.0, card_border(l))
                .child(reset_content),
        );
    }
}


/// 6. Updates (Sparkle in-app check + current version)
fn updates_card(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, out: &mut Vec<El>) {
    let r = s.theme.radius.control;
    if matches_query(query, "updates update upgrade release version sparkle check general") {
        let check_btn = action_button(l, r, "Check for updates", false, |s, tx| {
            s.run(Action::CheckForUpdates, tx);
        });
        let subtitle = format!("Lointain {} · Checks automatically for new releases.", env!("CARGO_PKG_VERSION"));
        let body = if compact || narrow {
            col()
                .w_full()
                .min_w(0.0)
                .gap(10.0)
                .child(text("Updates").font(l.font(13.5, 650.0)).color(l.ink))
                .child(check_btn)
        } else {
            row()
                .w_full()
                .min_w(0.0)
                .gap(16.0)
                .center_y()
                .child(text("Updates").font(l.font(13.5, 650.0)).color(l.ink).grow(1.0).min_w(0.0))
                .child(check_btn)
        };
        out.push(
            col()
                .key("settings-card-updates")
                .w_full()
                .min_w(0.0)
                .gap(8.0)
                .padding(if compact { 14.0 } else { 20.0 })
                .radius(r + 4.0)
                .fill(if l.dark { l.surface } else { l.page })
                .border(1.0, card_border(l))
                .child(body)
                .child(text(subtitle).font(l.small()).color(muted_fg(l)).wrap()),
        );
    }
}

// ---- General cards, toggle rows & dividers ------------------------------------------------------

fn general_card(s: &State, l: &Look, heading: &str, compact: bool, children: Vec<El>) -> El {
    let pad = if compact { 14.0 } else { 20.0 };
    let key = format!("settings-card-{}", heading.to_ascii_lowercase().replace(' ', "-"));
    let mut c = col()
        .key(key)
        .w_full()
        .min_w(0.0)
        .padding(pad)
        .gap(14.0)
        .radius(s.theme.radius.control + 4.0)
        .fill(if l.dark { l.surface } else { l.page })
        .border(1.0, card_border(l))
        .child(text(heading.to_string()).font(l.font(13.5, 650.0)).color(l.ink));
    for ch in children {
        c = c.child(ch);
    }
    c
}

fn compact_toggle_row(l: &Look, title: &str, control: El) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .gap(16.0)
        .center_y()
        .child(text(title.to_string()).font(l.body()).color(l.ink).wrap().grow(1.0).min_w(0.0))
        .child(control)
}

fn interleave_dividers(l: &Look, items: Vec<El>) -> Vec<El> {
    let mut out = Vec::with_capacity(items.len() * 2);
    for (idx, item) in items.into_iter().enumerate() {
        if idx > 0 {
            out.push(el().w_full().h(1.0).fill(quiet_line(l)));
        }
        out.push(item);
    }
    out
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
    let r = s.theme.radius.control;
    let defaults = Keymap::default();
    let accent = active_accent(l);

    let mut entries: Vec<(&'static str, &'static str)> = BINDINGS.iter().map(|&(id, title, _)| (id, title)).collect();
    for a in Action::ALL {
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
                        .child(text(if narrow { "Press…" } else { "Press shortcut…" }).font(l.font(11.5, 550.0)).color(accent)),
                );
            } else if current.is_empty() {
                keys_view = keys_view.child(text("Unbound").font(l.small()).color(muted_fg(l).alpha(0.80)));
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
                    actions_row = actions_row.child(shortcut_btn(
                        l,
                        format!("settings-key-unbind-{id}"),
                        "Clear",
                        format!("Clear shortcut for {title}"),
                        true,
                        move |s, tx| {
                            ensure_settings_active(s);
                            unbind_key(s, &unb_id);
                            tx.animated();
                        },
                    ));
                }
                let rec_id = id_owned.clone();
                actions_row = actions_row.child(shortcut_btn(
                    l,
                    format!("settings-key-record-{id}"),
                    "Cancel",
                    format!("Cancel editing {title}"),
                    true,
                    move |s, tx| {
                        ensure_settings_active(s);
                        if s.settings.recording_key.as_deref() == Some(rec_id.as_str()) {
                            s.settings.recording_key = None;
                            s.settings.pending_conflict = None;
                        }
                        tx.animated();
                    },
                ));
            } else {
                let rec_id = id_owned.clone();
                actions_row = actions_row.child(shortcut_btn(
                    l,
                    format!("settings-key-record-{id}"),
                    "Edit",
                    format!("Edit {title}"),
                    false,
                    move |s, tx| {
                        ensure_settings_active(s);
                        s.settings.recording_key = Some(rec_id.clone());
                        s.settings.pending_conflict = None;
                        s.settings.feedback = None;
                        tx.animated();
                    },
                ));
                if modified {
                    let rst_id = id_owned.clone();
                    actions_row = actions_row.child(shortcut_btn(
                        l,
                        format!("settings-key-reset-{id}"),
                        "Reset",
                        format!("Reset {title} to default"),
                        false,
                        move |s, tx| {
                            reset_key(s, &rst_id);
                            tx.animated();
                        },
                    ));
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
                let replace_btn = row()
                    .key(format!("settings-key-replace-{id}"))
                    .role("button")
                    .focusable(true)
                    .label(format!("Replace shortcut for {}", conflict.other_title))
                    .h(26.0)
                    .px(10.0)
                    .center()
                    .radius(7.0)
                    .fill(err_fg(l))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        replace_conflict_chord(s);
                        tx.animated();
                    })
                    .child(text("Replace").font(l.font(11.5, 650.0)).color(if l.dark { color("#121016") } else { Color::WHITE }));
                let cancel_btn = shortcut_btn(
                    l,
                    format!("settings-key-conflict-cancel-{id}"),
                    "Cancel",
                    "Cancel shortcut replacement".into(),
                    true,
                    |s, tx| {
                        s.settings.pending_conflict = None;
                        s.settings.feedback = None;
                        tx.animated();
                    },
                );
                item_col = item_col.child(
                    row()
                        .key(format!("settings-key-conflict-{id}"))
                        .w_full()
                        .min_w(0.0)
                        .px(12.0)
                        .py(8.0)
                        .gap(8.0)
                        .flex_wrap()
                        .center_y()
                        .radius(r)
                        .fill(err_bg(l))
                        .border(1.0, err_border(l))
                        .child(icon(&icons::ALERT, 14.5).color(err_fg(l)))
                        .child(
                            text(format!("{} is already used by {}.", conflict.chord.glyphs(), conflict.other_title))
                                .font(l.font(12.0, 500.0))
                                .color(err_fg(l))
                                .wrap()
                                .grow(1.0)
                                .min_w(0.0),
                        )
                        .child(row().gap(6.0).center_y().child(replace_btn).child(cancel_btn)),
                );
            } else if let Some(msg) = field_has_err(s, &FeedbackField::Shortcut(id_owned)) {
                item_col = item_col.child(inline_err_text(l, msg));
            }

            if !rows.is_empty() {
                rows.push(el().w_full().h(1.0).fill(quiet_line(l)));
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
                        col()
                            .w_full()
                            .min_w(0.0)
                            .gap(0.0)
                            .radius(r + 4.0)
                            .clip_rounded(r + 4.0)
                            .fill(if l.dark { l.surface } else { l.page })
                            .border(1.0, card_border(l))
                            .children(rows),
                    ),
            );
        }
    }

    if cards.is_empty() {
        return vec![];
    }

    let open_keys_btn = row()
        .role("button")
        .focusable(true)
        .label("Open keys.toml")
        .h(30.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .radius(r)
        .fill(l.wash(0.04))
        .hover_fill(l.wash(0.09))
        .border(1.0, card_border(l))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.open_keys();
            tx.animated();
        })
        .child(icon(&icons::ARROW_UP_RIGHT, 13.5).color(muted_fg(l)))
        .child(text("Open keys.toml").font(l.font(12.0, 550.0)).color(l.ink));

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

fn shortcut_btn(l: &Look, key: String, label: &str, aria_label: String, elevated: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let fill = if elevated {
        if l.dark { l.surface } else { l.page }
    } else {
        l.wash(0.04)
    };
    row()
        .key(key)
        .role("button")
        .focusable(true)
        .label(aria_label)
        .h(26.0)
        .px(10.0)
        .center()
        .radius(7.0)
        .fill(fill)
        .hover_fill(l.wash(0.09))
        .border(1.0, card_border(l))
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(text(label.to_string()).font(l.font(11.5, 500.0)).color(if elevated { l.ink } else { muted_fg(l) }))
}

// ---- Extensions & Mods section ------------------------------------------------------------------

/// Minimum inner card width (points) for "EXTENSIONS", the Developer mode switch, "Keyboard
/// shortcuts" and "Get extensions" to sit on one row, and for a row's controls to sit beside
/// its name.
const CHROME_EXT_HEAD_INLINE_MIN_W: f32 = 600.0;

fn extensions_cards(s: &State, l: &Look, query: Option<&str>, compact: bool, narrow: bool, card_inner_w: f32) -> Vec<El> {
    let mut out = vec![];
    let r = s.theme.radius.control;
    let pad = if compact { 12.0 } else { 16.0 };
    let soft_bg = if l.dark { l.surface } else { l.wash(0.025) };

    // 1. Extension dock & opening behaviour
    let mut toolbar_rows: Vec<El> = vec![];
    if matches_query(query, "sidebar extensions dock tiles buttons icons spaces toolbar pinned") {
        toolbar_rows.push(setting_row(
            s,
            l,
            "Show the extension dock in the sidebar",
            "Keep installed extensions in a scrolling dock above the Spaces bar.",
            toggle_switch(l, "settings-toggle-sidebar-ext", "Show the extension dock in the sidebar", s.config.sidebar.extensions, |s, tx| {
                toggle_sidebar_extensions(s);
                tx.animated();
            }),
            false,
        ));
    }
    if matches_query(query, "sidebar extension open tab page popover popup bitwarden") {
        let seg = segmented(
            l,
            r,
            "settings-extension-open",
            &[("popover", "Popup over page".into()), ("tab", "Full tab".into())],
            &s.config.sidebar.extension_open,
            false,
            compact || narrow,
            |s, val, tx| {
                set_sidebar_extension_open(s, val);
                tx.animated();
            },
        );
        toolbar_rows.push(setting_row(
            s,
            l,
            "Open extensions in",
            "Popup opens a small floating window pointed at the active page (like Arc); full tab keeps logins and vaults open in a dedicated tab.",
            seg,
            compact || narrow,
        ));
    }
    if matches_query(query, "sidebar extension popup corner left right placement position") {
        let seg = segmented(
            l,
            r,
            "settings-popup-side",
            &[("right", "Top right".into()), ("left", "Top left".into())],
            &s.config.sidebar.popup,
            false,
            compact || narrow,
            |s, val, tx| {
                set_sidebar_popup(s, val);
                tx.animated();
            },
        );
        toolbar_rows.push(setting_row(
            s,
            l,
            "Extension popup placement",
            "Which corner of the page an extension popup opens from when using popup mode.",
            seg,
            compact || narrow,
        ));
    }
    if !toolbar_rows.is_empty() {
        let mut card = col()
            .key("settings-card-toolbar-&-popups")
            .w_full()
            .min_w(0.0)
            .padding(pad)
            .gap(14.0)
            .radius(r + 4.0)
            .fill(soft_bg)
            .border(1.0, card_border(l))
            .child(text("TOOLBAR & POPUPS").font(l.label()).color(muted_fg(l)));
        for ch in interleave_dividers(l, toolbar_rows) {
            card = card.child(ch);
        }
        out.push(card);
    }

    // 2. Installed extensions: Lointain's only extension manager (settings/extensions.rs).
    if matches_query(query, "extensions chrome unpacked addon plugin chromium developer mode site access permissions remove install web store private keyboard shortcuts commands") {
        let stack_head = narrow || card_inner_w < CHROME_EXT_HEAD_INLINE_MIN_W;
        out.push(if s.ext_manager.shortcuts {
            super::extensions::shortcuts_card(s, l, compact, narrow, stack_head)
        } else {
            super::extensions::installed_card(s, l, compact, narrow, stack_head)
        });
    }

    // 3. Luau mods
    if matches_query(query, "mods luau scripts commands enable disable extensions") {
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
            .child(toggle_switch(l, "settings-toggle-mods", "Enable Luau mods", s.config.mods.enabled, |s, tx| {
                toggle_mods_enabled(s);
                tx.animated();
            }));

        let mut card = col()
            .key("settings-card-luau-mods")
            .w_full()
            .min_w(0.0)
            .padding(pad)
            .gap(12.0)
            .radius(r + 4.0)
            .fill(soft_bg)
            .border(1.0, card_border(l))
            .child(header);

        if s.mod_commands.is_empty() {
            card = card.child(
                text("No mod commands loaded. Add .luau files in mods/ to register custom commands.")
                    .font(l.small())
                    .color(muted_fg(l))
                    .wrap(),
            );
        } else {
            let accent = active_accent(l);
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
                        .child(text("Active").font(l.font(11.5, 550.0)).color(accent)),
                );
            }
            card = card.child(
                col()
                    .w_full()
                    .min_w(0.0)
                    .gap(0.0)
                    .radius(r)
                    .clip_rounded(r)
                    .fill(l.page)
                    .border(1.0, card_border(l))
                    .children(interleave_dividers(l, mod_list_rows)),
            );
        }

        let mod_actions = row()
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .flex_wrap()
            .center_y()
            .child(
                row()
                    .key("settings-reload-mods")
                    .role("button")
                    .focusable(true)
                    .label("Reload mods")
                    .h(28.0)
                    .px(11.0)
                    .gap(6.0)
                    .center_y()
                    .radius(7.0)
                    .fill(if l.dark { l.wash(0.06) } else { l.page })
                    .hover_fill(l.wash(0.09))
                    .border(1.0, card_border(l))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        if s.config.mods.enabled {
                            s.mods = Mods::load(&s.dir.join("mods"));
                        } else {
                            s.mods = Mods::default();
                        }
                        s.mod_commands = s.mods.commands();
                        set_feedback(s, FeedbackField::Global, "Reloaded Luau mods", false);
                        tx.animated();
                    })
                    .child(icon(&icons::RELOAD, 13.5).color(muted_fg(l)))
                    .child(text("Reload mods").font(l.font(12.0, 550.0)).color(l.ink)),
            )
            .child(
                row()
                    .key("settings-open-mods-folder")
                    .role("button")
                    .focusable(true)
                    .label("Open mods folder")
                    .h(28.0)
                    .px(11.0)
                    .gap(6.0)
                    .center_y()
                    .radius(7.0)
                    .fill(if l.dark { l.wash(0.06) } else { l.page })
                    .hover_fill(l.wash(0.09))
                    .border(1.0, card_border(l))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State, _tx: &mut rune::Tx| {
                        if s.dir.as_os_str() != "/nonexistent" {
                            let dir = s.dir.join("mods");
                            let _ = std::fs::create_dir_all(&dir);
                            let _ = std::process::Command::new("open").arg(dir).spawn();
                        }
                    })
                    .child(icon(&icons::FOLDER, 13.5).color(muted_fg(l)))
                    .child(text("Open mods folder").font(l.font(12.0, 550.0)).color(l.ink)),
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

fn setting_row(s: &State, l: &Look, title: &str, desc: &str, control: El, stack: bool) -> El {
    let _ = s;
    let info = col()
        .min_w(0.0)
        .gap(2.0)
        .child(text(title.to_string()).font(l.font(13.0, 550.0)).color(l.ink).wrap())
        .child(text(desc.to_string()).font(l.small()).color(muted_fg(l)).wrap());
    if stack {
        col().w_full().min_w(0.0).gap(8.0).child(info.w_full()).child(control)
    } else {
        row().w_full().min_w(0.0).gap(16.0).center_y().child(info.grow(1.0).min_w(0.0)).child(control)
    }
}

pub(super) fn toggle_switch(l: &Look, key: impl Into<String>, label: impl Into<String>, on: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let track = if on { active_accent(l) } else { l.wash(0.18) };
    let thumb_x = if on { 18.0 } else { 2.0 };
    el()
        .key(key.into())
        .role("switch")
        .checked(on)
        .focusable(true)
        .label(label.into())
        .size(38.0, 22.0)
        .radius(11.0)
        .fill(track)
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(
            el()
                .size(18.0, 18.0)
                .radius(9.0)
                .fill(Color::WHITE)
                .shadow(0.0, 2.0, Color::BLACK.alpha(0.20))
                .pin(Some(thumb_x), Some(2.0), None, None)
                .transition(Transition::none()),
        )
}

#[allow(clippy::too_many_arguments)]
/// How much of a stretched segmented control a segment takes: 1 for labels of up to four
/// characters, more for longer ones, at most 1.5 ("Medium" gets 1.5, "Low" 1).
fn segment_weight(label: &str) -> f32 {
    (label.chars().count() as f32 / 4.0).clamp(1.0, 1.5)
}

fn segmented(
    l: &Look,
    r: f32,
    key_prefix: &'static str,
    options: &[(&'static str, String)],
    current: &str,
    disabled: bool,
    stretch: bool,
    on_pick: fn(&mut State, &'static str, &mut Tx),
) -> El {
    let mut bar = row()
        .role("radiogroup")
        .focus_group()
        .padding(2.0)
        .gap(2.0)
        .radius(r)
        .fill(l.wash(0.055))
        .border(1.0, quiet_line(l));
    if stretch {
        bar = bar.w_full().min_w(0.0);
    }
    let vals: Vec<&'static str> = options.iter().map(|&(v, _)| v).collect();
    for (idx, &(val, ref label)) in options.iter().enumerate() {
        let on = current.eq_ignore_ascii_case(val) && !disabled;
        let mut b = row()
            .key(format!("{key_prefix}-{val}"))
            .role("radio")
            .checked(on)
            .aria_disabled(disabled)
            .focusable(!disabled)
            .focus_selected(on)
            .label(label.clone())
            .h(26.0)
            .px(if stretch { 5.0 } else { 11.0 })
            .center()
            .radius((r - 2.0).max(4.0))
            .child(
                text(label.clone())
                    .font(l.font(if stretch { 11.0 } else { 12.0 }, if on { 600.0 } else { 500.0 }))
                    .color(if on { l.ink } else { muted_fg(l) })
                    .truncate(),
            );
        if stretch {
            // Like the Appearance popover's transparency levels: a longer label ("Medium") takes
            // width from its shorter neighbours ("Low", "High") so it never truncates.
            b = b.grow(segment_weight(label)).w(0.0).min_w(0.0);
        }
        if !disabled {
            let next_val = vals[(idx + 1) % vals.len()];
            let prev_val = vals[(idx + vals.len() - 1) % vals.len()];
            b = b
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| on_pick(s, val, tx))
                .on_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                    Key::Right => {
                        on_pick(s, next_val, tx);
                        tx.focus(format!("{key_prefix}-{next_val}"), true);
                        true
                    }
                    Key::Left => {
                        on_pick(s, prev_val, tx);
                        tx.focus(format!("{key_prefix}-{prev_val}"), true);
                        true
                    }
                    _ => false,
                });
        }
        if on {
            b = b
                .fill(if l.dark { l.ink.alpha(0.16) } else { l.page })
                .shadow(1.0, 3.0, if l.dark { Color::BLACK.alpha(0.35) } else { Color::BLACK.alpha(0.08) });
        } else if !disabled {
            b = b.hover_fill(l.wash(0.05));
        }
        bar = bar.child(b);
    }
    if disabled { bar.opacity(0.55) } else { bar }
}

fn solid_button(l: &Look, r: f32, label: &str, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let fg = if l.dark { color("#121016") } else { Color::WHITE };
    row()
        .role("button")
        .focusable(true)
        .label(label.to_string())
        .h(34.0)
        .px(15.0)
        .center()
        .radius(r)
        .fill(l.ink)
        .hover_fill(l.ink.alpha(0.88))
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(text(label.to_string()).font(l.font(12.5, 550.0)).color(fg))
}

pub(super) fn action_button(l: &Look, r: f32, label: &str, primary: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let bg = if primary {
        if l.dark { l.space.alpha(0.30) } else { active_tint_bg(l) }
    } else {
        l.wash(0.06)
    };
    let hover = if primary {
        if l.dark { l.space.alpha(0.42) } else { active_accent(l).alpha(0.20) }
    } else {
        l.wash(0.11)
    };
    let fg = if primary && !l.dark { active_accent(l) } else { l.ink };
    row()
        .role("button")
        .focusable(true)
        .label(label.to_string())
        .h(32.0)
        .px(13.0)
        .center()
        .radius(r)
        .fill(bg)
        .hover_fill(hover)
        .border(1.0, if primary { active_accent(l).alpha(0.45) } else { card_border(l) })
        .cursor(Cursor::Pointer)
        .on_press(f)
        .child(text(label.to_string()).font(l.font(12.5, if primary { 600.0 } else { 550.0 })).color(fg))
}
