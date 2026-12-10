//! The browser window: the tinted frame, the sidebar, and the page card the Chromium window
//! sits over.

use lointain_core::url;
use lointain_core::{SpaceId, TabId};
use rune::{Color, Cursor, Cx, El, Transition, Tx, col, el, icon, row, spacer, text};

use crate::icons;
use crate::look::{Edges, Look};
use crate::state::{BarMode, State};

pub const PAGE: &str = "page";

pub fn look(s: &State) -> Look {
    Look::new(&s.theme, s.b.current().hue)
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let l = look(s);
    cx.focus_ring(2.0, 2.0, l.accent);
    let g = s.theme.layout.gutter;
    let v = s.sidebar_shown.clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32| a + (b - a) * v;
    let mut root = row().w_full().h_full().fill(l.frame);
    if v > 0.001 {
        // The sidebar keeps its full width inside a clip that grows and shrinks, sliding
        // out to the left, so nothing in it reflows while it moves.
        let w = s.theme.layout.sidebar_width;
        root = root.child(
            el().w(w * v).h_full().clip_rounded(0.0).child(sidebar(s, &l).absolute(-w * (1.0 - v), 0.0).opacity(v.powf(2.0))),
        );
    }
    // Hidden, the page drops below the traffic lights and takes the gutter on its left.
    let mut page_area = col().grow(1.0).h_full().pt(lerp(38.0, g)).pb(g).pr(g).pl(lerp(g, 0.0));
    if v < 0.999 {
        // The traffic lights still need a home and something to drag.
        // And the active page's name, so a hidden sidebar still says where you are.
        let title = s.b.active_tab().map(|t| if t.title.is_empty() { url::display(&t.url) } else { t.title.clone() }).unwrap_or_default();
        // With the sidebar gone, its first controls move up here so the mouse can still bring it
        // back and go back and forward.
        let nav = s.b.current().active.and_then(|t| s.nav.get(&t)).copied().unwrap_or_default();
        let controls = row()
            .gap(2.0)
            .center_y()
            .child(icon_button(&l, &icons::SIDEBAR, "Show sidebar", true, |s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx)))
            .child(icon_button(&l, &icons::BACK, "Back", nav.back, |s, tx| s.run(lointain_core::commands::Action::Back, tx)))
            .child(icon_button(&l, &icons::FORWARD, "Forward", nav.forward, |s, tx| s.run(lointain_core::commands::Action::Forward, tx)));
        root = root.child(
            row()
                .absolute(0.0, 0.0)
                .w_full()
                .h(36.0)
                .center_y()
                .window_drag()
                .opacity((1.0 - v).powf(2.0))
                .child(el().w(78.0))
                .child(controls)
                .child(spacer())
                .child(strip_middle(s, &l, title))
                .child(spacer())
                // The extension buttons come up here too, so a popup opens by mouse with the
                // sidebar hidden.
                .child(row().gap(2.0).center_y().children(crate::extensions::buttons(s, &l)))
                .child(el().w(78.0 + 90.0)),
        );
    }
    page_area = page_area.child(page_card(s, &l));
    root.child(page_area)
}

/// The middle of the top strip while the sidebar is hidden: the page's name, or a message the
/// sidebar would show. A problem reads in the accent and opens the sidebar, where it is in full.
fn strip_middle(s: &State, l: &Look, title: String) -> El {
    match &s.notice {
        Some((msg, _, sticky)) => {
            let mut r = row()
                .gap(8.0)
                .center_y()
                .max_w(560.0)
                .child(el().size(6.0, 6.0).radius(3.0).fill(if *sticky { l.accent } else { l.muted }))
                .child(text(msg.clone()).font(l.small()).color(if *sticky { l.ink } else { l.muted }).truncate());
            if *sticky {
                r = r
                    .cursor(Cursor::Pointer)
                    .label("Show the message in the sidebar")
                    .on_press_tx(|s: &mut State, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
            }
            r
        }
        // The page's own title, and where it really is: a page writes its title, not its host.
        None => {
            let host = s.b.active_tab().map(|t| address_of(s, &t.url)).unwrap_or_default();
            let secure = s.b.active_tab().is_some_and(|t| s.secure.get(&t.id).copied().unwrap_or(false));
            let mut r = row().gap(6.0).center_y().max_w(620.0);
            if secure {
                r = r.child(icon(&icons::LOCK, 11.0).color(l.muted).label("Secure connection"));
            }
            r.child(text(host).font(l.font(l.size - 1.5, 650.0)).color(l.ink.alpha(0.8)))
                .child(text(title).font(l.small()).color(l.muted).truncate())
        }
    }
}

/// The card the page sits over, or a split's two (`split::cards` lays them out).
fn page_card(s: &State, l: &Look) -> El {
    crate::split::cards(s, l, single_card(s, l))
}

fn single_card(s: &State, l: &Look) -> El {
    let card = col().key("card").grow(1.0).w_full().radius(s.theme.radius.page).fill(l.page).shade(l.shadow_page).edge(l.border_page);
    if s.b.current().active.is_some() {
        return card;
    }
    // No page in this space: a quiet start screen that points at the command bar.
    let hint = row()
        .gap(10.0)
        .center_y()
        .px(16.0)
        .h(44.0)
        .radius(s.theme.radius.control + 4.0)
        .fill(l.wash(0.06))
        .hover_fill(l.wash(0.10))
        .cursor(Cursor::Pointer)
        .on_press_tx(|s: &mut State, tx| s.open_bar(BarMode::NewTab, tx))
        .child(icon(&icons::SEARCH, 17.0).color(l.muted))
        .child(text("Go anywhere").font(l.body()).color(l.muted))
        .child(el().w(40.0))
        .child(chord(l, &s.keymap.hint("bar.open")));
    let mut recent = row().gap(8.0).flex_wrap().justify_center().max_w(560.0);
    let mut hist = s.history.clone();
    hist.sort_by_key(|h| std::cmp::Reverse(h.last));
    // Only pages that loaded (they have a title): a failed address is no place to go back to.
    for h in hist.into_iter().filter(|h| !h.title.is_empty()).take(6) {
        let u = h.url.clone();
        let label = if h.title.is_empty() { url::display(&h.url) } else { h.title.clone() };
        recent = recent.child(
            row()
                .h(30.0)
                .px(12.0)
                .center_y()
                .radius(15.0)
                .border(1.0, l.line)
                .hover_fill(l.wash(0.06))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| s.open_tab(&u))
                .child(text(label).font(l.small()).color(l.muted).truncate().max_w(220.0)),
        );
    }
    card.items_center()
        .justify_center()
        .gap(22.0)
        .child(el().size(10.0, 10.0).radius(5.0).fill(l.space))
        .child(text(s.b.current().name.clone()).font(l.font(34.0, 300.0).tracking(-0.6)).color(l.ink))
        .child(hint)
        .child(recent)
}

/// A key cap ("⌘T"); nothing when the command has no key (keys.toml unbound it).
pub fn chord(l: &Look, keys: &str) -> El {
    if keys.is_empty() {
        return el();
    }
    row()
        .h(20.0)
        .px(6.0)
        .center_y()
        .radius(5.0)
        .border(1.0, l.line)
        .child(text(keys.to_string()).font(l.font(11.0, 600.0)).color(l.muted))
}

fn icon_button(l: &Look, glyph: &'static rune::Icon, label: &str, enabled: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let b = row()
        .size(30.0, 28.0)
        .center()
        .radius(7.0)
        .role("button")
        .label(label.to_string())
        .child(icon(glyph, 17.0).color(if enabled { l.ink.alpha(0.82) } else { l.muted.alpha(0.45) }));
    if enabled {
        b.hover_fill(l.wash(0.08)).cursor(Cursor::Pointer).on_press_tx(f)
    } else {
        b
    }
}

fn sidebar(s: &State, l: &Look) -> El {
    let w = s.theme.layout.sidebar_width;
    let active = s.b.current().active;
    let nav = active.and_then(|t| s.nav.get(&t)).copied().unwrap_or_default();
    let loading = s.b.active_tab().is_some_and(|t| t.loading);

    let top = row()
        .w_full()
        .h(38.0)
        .center_y()
        .gap(2.0)
        .window_drag()
        .child(el().w(74.0))
        .child(spacer())
        .child(icon_button(l, &icons::SIDEBAR, "Hide sidebar", true, |s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx)))
        .child(icon_button(l, &icons::BACK, "Back", nav.back, |s, tx| s.run(lointain_core::commands::Action::Back, tx)))
        .child(icon_button(l, &icons::FORWARD, "Forward", nav.forward, |s, tx| s.run(lointain_core::commands::Action::Forward, tx)))
        .child(icon_button(l, if loading { &icons::STOP } else { &icons::RELOAD }, "Reload", active.is_some(), move |s, tx| {
            if let Some(t) = s.b.current().active {
                if s.b.tab(t).is_some_and(|t| t.loading) {
                    s.engine.send(lointain_engine::Command::Stop(t.0))
                } else {
                    s.run(lointain_core::commands::Action::Reload, tx)
                }
            }
        }));

    let (addr, secure, unsafe_page) = match s.b.active_tab() {
        Some(t) => {
            // While a typed address loads, the pill shows it; the page's own once it lands.
            let shown = s.pending.get(&t.id).filter(|_| t.loading).unwrap_or(&t.url);
            let secure = s.secure.get(&t.id).copied().unwrap_or(false) && shown == &t.url;
            // An http page, or https whose certificate Chromium did not accept, says so.
            let web = shown.starts_with("http://") || shown.starts_with("https://");
            let not_secure = web && !t.loading && !secure && s.secure.contains_key(&t.id);
            (address_of(s, shown), secure, not_secure)
        }
        None => ("Search or type a URL".to_string(), false, false),
    };
    let address = row()
        .key("address")
        .role("button")
        .label("Address")
        .w_full()
        .h(36.0)
        .px(11.0)
        .gap(8.0)
        .center_y()
        .radius(s.theme.radius.control)
        .fill(l.wash(0.065))
        .hover_fill(l.wash(0.10))
        .cursor(Cursor::Text)
        .on_press_tx(|s: &mut State, tx| s.open_bar(BarMode::Edit, tx))
        .child(if secure { icon(&icons::LOCK, 14.0).color(l.muted).label("Secure connection") } else { icon(&icons::SEARCH, 14.0).color(l.muted) })
        .child(text(addr).font(l.body()).color(if active.is_some() { l.ink } else { l.muted }).truncate().grow(1.0));
    let mut address = if unsafe_page { address.child(text("Not secure").font(l.font(11.0, 650.0)).color(l.accent)) } else { address };
    let ext = crate::extensions::buttons(s, l);
    if !ext.is_empty() {
        address = address.pr(5.0).gap(4.0);
        for b in ext {
            address = address.child(b);
        }
    }

    let sp = s.b.current();
    let mut pins = row().w_full().gap(6.0).flex_wrap();
    for &id in &sp.pinned {
        // A pinned tab in a split shares one wide tile with its partner (pinned or not), where
        // the first of them is pinned.
        match sp.split_of(id) {
            Some(x) => {
                let place = |t: TabId| sp.pinned.iter().position(|p| *p == t).unwrap_or(usize::MAX);
                if id == if place(x.a) <= place(x.b) { x.a } else { x.b } {
                    pins = pins.child(pin_pair(s, l, *x, active));
                }
            }
            None => pins = pins.child(pin_tile(s, l, id, active == Some(id), false)),
        }
    }

    let new_tab = row()
        .key("new-tab")
        .w_full()
        .h(s.theme.layout.row_height)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(s.theme.radius.control)
        .hover_fill(l.wash(0.07))
        .cursor(Cursor::Pointer)
        .on_press_tx(|s: &mut State, tx| s.open_bar(BarMode::NewTab, tx))
        .child(icon(&icons::PLUS, 16.0).color(l.muted))
        .child(text("New tab").font(l.body()).color(l.muted).grow(1.0))
        .child(chord(l, &s.keymap.hint("bar.open")));

    let mut list = col().w_full().gap(2.0);
    for &id in &sp.tabs {
        // A split's two tabs share one row, where the first of them is in the list.
        match sp.split_of(id) {
            // Its partner is pinned: the pair is a tile in the pinned row.
            Some(x) if sp.pinned.contains(&x.a) || sp.pinned.contains(&x.b) => {}
            Some(x) => {
                let first = if sp.tabs.iter().position(|t| *t == x.a) < sp.tabs.iter().position(|t| *t == x.b) { x.a } else { x.b };
                if id == first {
                    list = list.child(split_row(s, l, *x, active));
                }
            }
            None => list = list.child(tab_row(s, l, id, active == Some(id))),
        }
    }

    let mut c = col()
        .key("sidebar")
        .w(w)
        .h_full()
        .px(10.0)
        .pb(10.0)
        .gap(10.0)
        .child(top)
        .child(address)
        .child(space_title(s, l));
    if let Some(bar) = crate::split::controls(s, l) {
        c = c.child(bar);
    }
    if !sp.pinned.is_empty() {
        c = c.child(pins);
    }
    c = c
        .child(el().w_full().h(1.0).fill(l.line).mx(4.0))
        .child(new_tab)
        .child(col().w_full().grow(1.0).scroll(rune::ScrollSpec::default()).child(list));
    if let Some(d) = crate::downloads::view(s, l) {
        c = c.child(d);
    }
    if let Some((msg, _, sticky)) = &s.notice {
        // The text gets the row's width so a long message wraps instead of being cut off.
        let mut n = row()
            .key("notice")
            .w_full()
            .padding(10.0)
            .gap(8.0)
            .radius(s.theme.radius.control)
            .fill(l.surface)
            .edge(if *sticky { (l.border_notice.0.max(1.0), l.accent.alpha(0.6)) } else { l.border_notice })
            .shade(l.shadow_notice)
            .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()))
            .child(col().grow(1.0).min_w(0.0).child(text(msg.clone()).font(l.small()).color(l.ink).wrap_anywhere().w_full()));
        if *sticky {
            n = n
                .cursor(rune::Cursor::Pointer)
                .label("Dismiss")
                .on_press_tx(|s: &mut State, tx| {
                    s.notice = None;
                    tx.animated();
                })
                .child(icon(&icons::CLOSE, 12.0).color(l.muted));
        }
        c = c.child(n);
    }
    c.child(spaces_bar(s, l))
}

fn space_title(s: &State, l: &Look) -> El {
    let sp = s.b.current();
    let n = sp.pinned.len() + sp.tabs.len();
    row()
        .w_full()
        .h(22.0)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .child(el().size(8.0, 8.0).radius(4.0).fill(l.space))
        .child(text(sp.name.to_uppercase()).font(l.label()).color(l.ink.alpha(0.78)))
        .child(spacer())
        .child(text(match n { 0 => String::new(), 1 => "1 tab".into(), _ => format!("{n} tabs") }).font(l.small()).color(l.muted))
}

/// A favicon, or the host's first letter on the space colour when the page gave none.
fn favicon(s: &State, l: &Look, id: TabId, size: f32) -> El {
    if let Some(px) = s.icon(id) {
        return el().size(size, size).radius(3.0).pixels(px);
    }
    let letter = s
        .b
        .tab(id)
        .and_then(|t| url::host(&t.url))
        .and_then(|h| site_name(&h).chars().next())
        .map(|c| c.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| "·".into());
    let hue = s.b.tab(id).and_then(|t| s.b.space(t.space)).map(|sp| sp.hue).unwrap_or(0);
    let c = l.space_color(hue);
    row()
        .size(size, size)
        .center()
        .radius(size * 0.28)
        .fill(c.alpha(0.22))
        .child(text(letter).font(l.font(size * 0.62, 700.0)).color(c))
}

/// What the address pill says: the site's host, Chromium's own pages in full
/// ("chrome://version"), and an extension's pages by the extension's name.
fn address_of(s: &State, u: &str) -> String {
    if let Some(rest) = u.strip_prefix("chrome-extension://") {
        let id = rest.split('/').next().unwrap_or("");
        return s.extensions.iter().find(|e| e.id == id).map(|e| e.name.clone()).unwrap_or_else(|| "Extension".into());
    }
    if u.starts_with("chrome://") || u.starts_with("about:") || u.starts_with("file://") {
        return u.trim_end_matches('/').to_string();
    }
    url::host(u).unwrap_or_else(|| url::display(u))
}

/// The name part of a host: "wikipedia" for en.wikipedia.org, "ycombinator" for
/// news.ycombinator.com (the label before the last one).
fn site_name(host: &str) -> String {
    let labels: Vec<&str> = host.split('.').filter(|l| !l.is_empty()).collect();
    match labels.len() {
        0 => String::new(),
        1 => labels[0].to_string(),
        n => labels[n - 2].to_string(),
    }
}

/// A split's two tabs as one row, like the pair on screen: left (or top) page first, each half
/// its own tab (click to give it the keys, drag it out, close it). The half with the keys is lit.
fn split_row(s: &State, l: &Look, sp: lointain_core::Split, active: Option<TabId>) -> El {
    let group = row()
        .key(format!("split-{}-{}", sp.a.0, sp.b.0))
        .role("group")
        .label("Split view")
        .w_full()
        .h(s.theme.layout.row_height)
        .padding(2.0)
        .gap(2.0)
        .radius(s.theme.radius.control)
        .fill(l.wash(0.05))
        .edge(if active.is_some_and(|a| sp.has(a)) { (1.0, l.space.alpha(0.45)) } else { (1.0, l.line) });
    group.child(tab_half(s, l, sp.a, active == Some(sp.a))).child(el().w(1.0).h(18.0).fill(l.line)).child(tab_half(s, l, sp.b, active == Some(sp.b)))
}

/// One tab's half of a split row.
fn tab_half(s: &State, l: &Look, id: TabId, active: bool) -> El {
    let Some(t) = s.b.tab(id) else { return el() };
    let hovered = s.hovered == Some(id);
    let mut r = row()
        .key(format!("tab-{}", id.0))
        .role("tab")
        .label(t.label())
        .w(0.0)
        .grow(1.0)
        .h_full()
        .pl(8.0)
        .pr(2.0)
        .gap(8.0)
        .center_y()
        .radius((s.theme.radius.control - 2.0).max(2.0))
        .cursor(Cursor::Pointer)
        .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
            if inside {
                s.hovered = Some(id)
            } else if s.hovered == Some(id) {
                s.hovered = None
            }
        })
        .on_press(move |s: &mut State| s.select(id));
    r = crate::split::draggable(r, s, id);
    r = if active {
        r.fill(if l.dark { l.ink.alpha(0.11) } else { Color::WHITE.alpha(0.85) }).shade(l.shadow_tab).edge(l.border_tab)
    } else {
        r.hover_fill(l.wash(0.06))
    };
    let failed = s.failed.contains(&id);
    let mut fav = favicon(s, l, id, 16.0);
    if t.loading || failed {
        fav = fav.opacity(0.45);
    }
    // Both pages are on screen: both titles read in full ink, the one with the keys in bold.
    r = r.child(fav).child(text(t.label()).font(if active { l.strong() } else { l.body() }).color(if failed { l.muted } else { l.ink.alpha(0.92) }).truncate().grow(1.0));
    if hovered {
        r = r.child(
            row()
                .size(20.0, 20.0)
                .center()
                .radius(5.0)
                .role("button")
                .label("Close tab")
                .hover_fill(l.wash(0.10))
                .on_press(move |s: &mut State| s.close(id))
                .child(icon(&icons::CLOSE, 12.0).color(l.muted)),
        );
    }
    r
}

fn tab_row(s: &State, l: &Look, id: TabId, active: bool) -> El {
    let Some(t) = s.b.tab(id) else { return el() };
    let hovered = s.hovered == Some(id);
    let mut r = row()
        .key(format!("tab-{}", id.0))
        .role("tab")
        .label(t.label())
        .w_full()
        .h(s.theme.layout.row_height)
        .pl(10.0)
        .pr(4.0)
        .gap(10.0)
        .center_y()
        .radius(s.theme.radius.control)
        .cursor(Cursor::Pointer)
        .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
            if inside {
                s.hovered = Some(id)
            } else if s.hovered == Some(id) {
                s.hovered = None
            }
        })
        .on_press(move |s: &mut State| s.select(id));
    r = crate::split::draggable(r, s, id);
    // The other page of the split on screen: on screen too, so it reads as half-selected.
    let beside = !active && crate::split::on_screen(s, id);
    if active {
        r = r.fill(if l.dark { l.ink.alpha(0.11) } else { Color::WHITE.alpha(0.85) }).shade(l.shadow_tab).edge(l.border_tab);
    } else if beside {
        // On screen but without the keys: a quieter wash than the active row, no lift, no edge.
        r = r.fill(l.wash(0.04)).hover_fill(l.wash(0.08));
    } else {
        r = r.hover_fill(l.wash(0.06));
    }
    let failed = s.failed.contains(&id);
    let mut fav = if failed {
        // The page didn't load: say so where the icon would be.
        row().size(16.0, 16.0).center().radius(4.0).fill(l.accent.alpha(0.2)).child(text("!").font(l.font(11.0, 800.0)).color(l.accent))
    } else {
        favicon(s, l, id, 16.0)
    };
    if t.loading {
        fav = fav.opacity(0.45);
    }
    let ink = if failed { l.muted } else if active { l.ink } else if beside { l.ink.alpha(0.9) } else { l.ink.alpha(0.78) };
    r = r.child(fav).child(text(t.label()).font(if active { l.strong() } else { l.body() }).color(ink).truncate().grow(1.0));
    if let Some(b) = crate::split::badge(s, l, id) {
        r = r.child(b);
    }
    if failed {
        r = r.label(format!("{} (did not load)", t.label()));
    }
    if hovered || active {
        r = r.child(
            row()
                .size(24.0, 24.0)
                .center()
                .radius(6.0)
                .role("button")
                .label("Close tab")
                .hover_fill(l.wash(0.10))
                .on_press(move |s: &mut State| s.close(id))
                .child(icon(&icons::CLOSE, 14.0).color(l.muted)),
        );
    }
    r
}

/// A pinned tab's tile, or (`half`) its half of a split's wide tile.
fn pin_tile(s: &State, l: &Look, id: TabId, active: bool, half: bool) -> El {
    let label = s.b.tab(id).map(|t| t.label()).unwrap_or_default();
    let mut tile = row()
        .key(format!("pin-{}", id.0))
        .role("tab")
        .label(label)
        .center()
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State| s.select(id))
        .child(favicon(s, l, id, 20.0));
    tile = if half {
        tile.w(0.0).grow(1.0).h_full().radius(s.theme.radius.control - 1.0)
    } else {
        tile.h(42.0).grow(1.0).min_w(48.0).radius(s.theme.radius.control + 1.0).fill(l.wash(0.06))
    };
    tile = crate::split::draggable(tile, s, id);
    if active {
        tile = tile.fill(l.space.alpha(0.22)).border(1.5, l.space.alpha(0.7));
    } else {
        tile = tile.hover_fill(l.wash(0.10));
    }
    tile
}

/// A split with a pinned tab: one wide tile, its two tabs side by side as on screen.
fn pin_pair(s: &State, l: &Look, sp: lointain_core::Split, active: Option<TabId>) -> El {
    let on = active.is_some_and(|a| sp.has(a));
    row()
        .key(format!("split-{}-{}", sp.a.0, sp.b.0))
        .role("group")
        .label("Split view")
        .h(42.0)
        .grow(2.0)
        .min_w(100.0)
        .padding(2.0)
        .gap(2.0)
        .center_y()
        .radius(s.theme.radius.control + 1.0)
        .fill(l.wash(0.06))
        .edge(if on { (1.0, l.space.alpha(0.45)) } else { (1.0, l.line) })
        .child(pin_tile(s, l, sp.a, active == Some(sp.a), true))
        .child(el().w(1.0).h(20.0).fill(l.line))
        .child(pin_tile(s, l, sp.b, active == Some(sp.b), true))
}

fn spaces_bar(s: &State, l: &Look) -> El {
    let mut r = row().w_full().h(32.0).gap(6.0).px(4.0).center_y();
    for sp in &s.b.spaces {
        let id: SpaceId = sp.id;
        let c = l.space_color(sp.hue);
        let current = id == s.b.active_space;
        let dot = row()
            .key(format!("space-{}", id.0))
            .role("button")
            .label(format!("Space {}", sp.name))
            .size(26.0, 26.0)
            .center()
            .radius(13.0)
            .cursor(Cursor::Pointer)
            .hover_fill(l.wash(0.08))
            .on_press(move |s: &mut State| s.switch_space(id))
            .child(if current {
                el().size(12.0, 12.0).radius(6.0).fill(c).shadow(0.0, 8.0, c.alpha(0.7))
            } else {
                el().size(10.0, 10.0).radius(5.0).border(1.6, c.alpha(0.8))
            });
        r = r.child(dot);
    }
    r.child(icon_button(l, &icons::PLUS, "New space", true, |s, tx| s.run(lointain_core::commands::Action::NewSpace, tx)))
        .child(spacer())
        .child(icon_button(l, &icons::PALETTE, "Switch theme", true, |s, tx| s.run(lointain_core::commands::Action::NextTheme, tx)))
}
