//! Settings → Extensions' list of installed extensions: Lointain's only extension manager.
//!
//! Every row and control shows Chromium's read (`ext_bridge::Bridge::snapshot`) and every
//! change goes to Chromium through `State::ext_request`: turning on and off, site access (on
//! click, specific sites, all sites, one site at a time), private browsing, file pages,
//! removal (Chromium asks in its own dialog, shown over Lointain), keyboard shortcuts
//! (`chrome://extensions/shortcuts` leads to [`shortcuts_card`]), and, behind Developer mode,
//! reload, inspect, errors and loading an unpacked folder (Chromium loads it at once). Before Chromium answers (or in a headless scene with no
//! snapshot), the rows come from the files on disk and the controls that need Chromium wait.

use lointain_core::ext_manage::{ExtCommand, ExtInfo, ExtOp, HostAccess, keybinding_glyphs, site_label, site_pattern};

use super::view::{action_button, active_accent, card_border, display_path, err_fg, inline_err_text, muted_fg, quiet_line, toggle_switch};
use super::*;
use crate::extensions::Extension;

/// One row of the list: Chromium's read when there is one, the loaded extension (icon, page,
/// popup) when it is on.
struct RowModel<'a> {
    id: String,
    name: String,
    info: Option<&'a ExtInfo>,
    ext: Option<&'a Extension>,
}

fn rows(s: &State) -> Vec<RowModel<'_>> {
    match &s.ext_bridge.snapshot {
        Some(snap) => snap
            .items
            .iter()
            .map(|i| RowModel { id: i.id.clone(), name: i.name.clone(), info: Some(i), ext: s.extensions.iter().find(|e| e.id == i.id) })
            .collect(),
        None => s.extensions.iter().map(|e| RowModel { id: e.id.clone(), name: e.name.clone(), info: None, ext: Some(e) }).collect(),
    }
}

/// The card: heading with Developer mode and "Get extensions", the developer tools when on,
/// Chromium's last refusal, and the list.
pub(super) fn installed_card(s: &State, l: &Look, compact: bool, narrow: bool, stack: bool) -> El {
    let r = s.theme.radius.control;
    let pad = if compact { 12.0 } else { 16.0 };
    let soft_bg = if l.dark { l.surface } else { l.wash(0.025) };
    let snap = s.ext_bridge.snapshot.as_ref();
    let dev = snap.is_some_and(|x| x.developer_mode);
    let dev_locked = snap.is_some_and(|x| x.developer_mode_locked);

    let store_btn = chip(l, "settings-ext-store", "Get extensions", &icons::ARROW_UP_RIGHT, |s, tx| {
        // An extension installs into the profile of the page it is added from: open the store
        // in the Space this list manages, so what you add shows up here.
        let home = s.b.spaces.iter().find(|sp| !sp.private && sp.jar == lointain_core::JarId::ORIGINAL).map(|sp| (sp.id, sp.name.clone()));
        if let Some((id, name)) = home.filter(|(id, _)| *id != s.b.active_space) {
            s.switch_space(id);
            s.notify(format!("The Web Store opens in {name}: extensions added there show in Settings"));
        }
        s.open_tab(CHROME_WEB_STORE);
        tx.animated();
    });
    let dev_switch = row()
        .gap(8.0)
        .center_y()
        .shrink_by(0.0)
        .child(text("Developer mode").font(l.font(12.0, 520.0)).color(if snap.is_some() { l.ink } else { muted_fg(l) }))
        .child(
            toggle_switch(l, "settings-ext-devmode", "Developer mode", dev, move |s, tx| {
                if s.ext_bridge.snapshot.as_ref().is_some_and(|x| x.developer_mode_locked) {
                    s.notify("Developer mode is set by your organization");
                } else {
                    let on = !s.ext_bridge.snapshot.as_ref().is_some_and(|x| x.developer_mode);
                    s.ext_request(ExtOp::SetDeveloperMode(on), None);
                }
                tx.animated();
            })
            .opacity(if snap.is_none() || dev_locked { 0.5 } else { 1.0 }),
        );
    let keys_btn = chip(l, "settings-ext-shortcuts", "Keyboard shortcuts", &icons::KEYBOARD, |s, tx| {
        s.ext_manager.shortcuts = true;
        s.ext_manager.recording_shortcut = None;
        tx.animated();
    });
    let controls = row().gap(10.0).center_y().flex_wrap().child(dev_switch).child(keys_btn).child(store_btn);
    let head = if stack {
        col()
            .key("settings-chrome-ext-head")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .child(text("EXTENSIONS").font(l.label()).color(muted_fg(l)).shrink_by(0.0))
            .child(controls)
    } else {
        row()
            .key("settings-chrome-ext-head")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .center_y()
            .child(text("EXTENSIONS").font(l.label()).color(muted_fg(l)).shrink_by(0.0))
            .child(spacer())
            .child(controls)
    };

    let mut card = col()
        .key("settings-card-chrome-extensions")
        .w_full()
        .min_w(0.0)
        .padding(pad)
        .gap(12.0)
        .radius(r + 4.0)
        .fill(soft_bg)
        .border(1.0, card_border(l))
        .child(head);

    if dev {
        card = card.child(developer_tools(s, l));
    }
    if let Some(e) = &s.ext_bridge.error {
        card = card.child(row().key("settings-ext-error").w_full().min_w(0.0).gap(6.0).child(icon(&icons::ALERT, 13.0).color(err_fg(l))).child(inline_err_text(l, e)));
    } else if snap.is_none() {
        let why = if s.engine_live { "Reading your extensions from Chromium…" } else { "Changes wait for Chromium to start. Showing the extensions on disk." };
        card = card.child(text(why).key("settings-ext-status").font(l.small()).color(muted_fg(l)).wrap());
    }

    let list = rows(s);
    if list.is_empty() {
        card = card.child(
            text("No extensions yet. Get one from the Chrome Web Store; it lands here, and its consent comes from Chromium.")
                .font(l.small())
                .color(muted_fg(l))
                .wrap(),
        );
    } else {
        let mut items: Vec<El> = vec![];
        for m in &list {
            items.push(ext_row(s, l, m, narrow, stack, dev));
        }
        let mut body = col().key("settings-ext-list").w_full().min_w(0.0).gap(0.0).radius(r).clip_rounded(r).fill(l.page).border(1.0, card_border(l));
        for (i, item) in items.into_iter().enumerate() {
            if i > 0 {
                body = body.child(el().w_full().h(1.0).fill(quiet_line(l)));
            }
            body = body.child(item);
        }
        card = card.child(body);
    }
    card.child(
        text("Chromium makes and enforces every change here, and asks you when an extension wants more.")
            .font(l.small())
            .color(muted_fg(l))
            .wrap(),
    )
    .children(spaces_lines(s).into_iter().map(|line| text(line).font(l.small()).color(muted_fg(l)).wrap()))
}

/// Each Space is its own Chromium profile (`jars.rs`), and extensions follow profiles: say how,
/// in short lines.
pub fn spaces_lines(s: &State) -> Vec<String> {
    let first = s.b.spaces.iter().find(|sp| !sp.private && sp.jar == lointain_core::JarId::ORIGINAL).map(|sp| sp.name.clone());
    match first {
        Some(n) => vec![
            format!("Extensions from the Web Store run in {n} only, and this list and its switches are {n}\u{2019}s. Get extensions opens the store there."),
            "Extensions from your config folder run in every Space. Each Space keeps its own extension data and sign-ins.".into(),
        ],
        None => vec![
            "Extensions from the Web Store run in no Space now: the Space that held them was deleted.".into(),
            "Extensions from your config folder run in every Space. Each Space keeps its own extension data and sign-ins.".into(),
        ],
    }
}

/// Where "Get extensions" goes: installing happens on the store's page, with Chromium's consent.
pub const CHROME_WEB_STORE: &str = "https://chromewebstore.google.com/category/extensions";

fn chip(l: &Look, key: &str, label: &str, glyph: &'static rune::Icon, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key.to_string())
        .role("button")
        .focusable(true)
        .label(label.to_string())
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .center_y()
        .radius(7.0)
        .fill(if l.dark { l.wash(0.06) } else { l.page })
        .hover_fill(l.wash(0.09))
        .border(1.0, card_border(l))
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .on_press(f)
        .child(icon(glyph, 13.0).color(muted_fg(l)))
        .child(text(label.to_string()).font(l.font(12.0, 550.0)).color(l.ink))
}

/// Developer mode's tools: load an unpacked folder, update now, and the folders that load at
/// the next launch.
fn developer_tools(s: &State, l: &Look) -> El {
    let mut tools = row()
        .key("settings-ext-devtools")
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .flex_wrap()
        .center_y()
        .child(chip(
            l,
            "settings-ext-load-unpacked",
            if s.ext_bridge.picking() || s.ext_bridge.busy().is_some_and(|op| matches!(op, ExtOp::LoadUnpacked { .. })) { "Loading…" } else { "Load unpacked" },
            &icons::FOLDER_PLUS,
            |s, tx| {
                crate::ext_manager::load_unpacked(s);
                tx.animated();
            },
        ))
        .child(chip(l, "settings-ext-update", "Update now", &icons::RELOAD, |s, tx| {
            s.ext_request(ExtOp::UpdateAll, None);
            tx.animated();
        }));
    let pending = crate::ext_manager::pending_unpacked(s);
    let mut out = col().w_full().min_w(0.0).gap(8.0);
    if !pending.is_empty() {
        // Folders `lointain extensions add` put in config.toml: Chromium loads them at launch.
        tools = tools.child(text("Loads at next launch:").font(l.small()).color(muted_fg(l)));
        for (raw, abs) in pending {
            let key = format!("settings-ext-pending-{}", raw.replace(['/', ' ', '~', '.'], "-"));
            let folder = raw.clone();
            tools = tools.child(
                row()
                    .key(key)
                    .h(24.0)
                    .pl(8.0)
                    .gap(4.0)
                    .center_y()
                    .radius(6.0)
                    .fill(l.wash(0.05))
                    .child(text(display_path(&abs)).font(l.font(11.5, 500.0)).color(l.ink).truncate().max_w(260.0))
                    .child(
                        row()
                            .role("button")
                            .focusable(true)
                            .label(format!("Don't load {raw}"))
                            .size(22.0, 22.0)
                            .center()
                            .radius(5.0)
                            .hover_fill(l.wash(0.10))
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                crate::ext_manager::forget_unpacked(s, &folder);
                                tx.animated();
                            })
                            .child(icon(&icons::CLOSE, 11.0).color(muted_fg(l))),
                    ),
            );
        }
    }
    out = out.child(tools);
    out
}

fn badge(l: &Look, label: &str, strong: bool) -> El {
    row()
        .h(18.0)
        .px(6.0)
        .center_y()
        .radius(4.0)
        .fill(if strong { active_accent(l).alpha(0.14) } else { l.wash(0.06) })
        .shrink_by(0.0)
        .child(text(label.to_string()).font(l.font(10.5, 520.0)).color(if strong { active_accent(l) } else { muted_fg(l) }))
}

fn ext_row(s: &State, l: &Look, m: &RowModel, narrow: bool, stack: bool, dev: bool) -> El {
    let id = m.id.clone();
    let expanded = s.ext_manager.expanded.as_deref() == Some(m.id.as_str());
    let enabled = m.info.map_or(true, |i| i.enabled());
    let busy = s.ext_bridge.busy_with(&m.id);

    let glyph = match s.extension_icons.get(&m.id) {
        Some(px) => el().size(18.0, 18.0).radius(4.0).pixels(px),
        None => icon(&icons::PUZZLE, 15.0).color(muted_fg(l)),
    };
    let icon_box = row().size(28.0, 28.0).center().radius(7.0).fill(l.wash(0.06)).shrink_by(0.0).opacity(if enabled { 1.0 } else { 0.5 }).child(glyph);

    let mut title_line = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .center_y()
        .child(text(m.name.clone()).font(l.font(13.0, 550.0)).color(if enabled { l.ink } else { muted_fg(l) }).truncate().min_w(0.0).shrink());
    if let Some(i) = m.info
        && !i.version.is_empty()
    {
        title_line = title_line.child(text(i.version.clone()).font(l.font(11.0, 450.0)).color(muted_fg(l)).shrink_by(0.0));
    }
    let kind = match m.ext {
        Some(e) if e.popup => Some("Popup"),
        Some(e) if e.page.is_some() => Some("Options"),
        Some(_) => Some("Background"),
        None => None,
    };
    if let Some(k) = kind {
        title_line = title_line.child(badge(l, k, false));
    }
    if m.info.is_some_and(|i| i.unpacked()) {
        title_line = title_line.child(badge(l, "Unpacked", true));
    }
    let summary = match m.info {
        Some(i) => i.summary(),
        None => {
            let access = s.ext_manager.access.get(&m.id).cloned().unwrap_or_default();
            crate::ext_manager::resolve_site_access(&access, crate::ext_manager::active_web_url(s).as_deref()).detail()
        }
    };
    let info = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(title_line)
        .child(text(summary).key(format!("settings-ext-summary-{}", m.id)).font(l.font(11.5, 450.0)).color(muted_fg(l)).truncate());

    let mut ctrls: Vec<El> = vec![];
    if let Some(e) = m.ext
        && e.page.is_some()
        && enabled
    {
        let pinned = crate::ext_manager::is_pinned(s, &e.id);
        ctrls.push(crate::ext_manager::pin_button(e, l, pinned, format!("settings-ext-pin-{}", e.id)));
        let ext_id = e.id.clone();
        ctrls.push(
            row()
                .key(format!("settings-ext-{}", e.id))
                .role("button")
                .focusable(true)
                .label(format!("Open {}", e.name))
                .h(28.0)
                .px(12.0)
                .center()
                .radius(7.0)
                .fill(l.wash(0.04))
                .hover_fill(l.wash(0.09))
                .border(1.0, card_border(l))
                .cursor(Cursor::Pointer)
                .shrink_by(0.0)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    crate::ext_manager::open_extension(s, &ext_id);
                    tx.animated();
                })
                .child(text("Open").font(l.font(12.0, 500.0)).color(l.ink)),
        );
    }
    if let Some(i) = m.info {
        let can = i.can_toggle();
        let tid = id.clone();
        let label = if enabled { format!("Turn off {}", i.name) } else { format!("Turn on {}", i.name) };
        ctrls.push(
            toggle_switch(l, format!("settings-ext-toggle-{}", i.id), label, enabled, move |s, tx| {
                let Some(it) = s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(&tid)) else { return };
                if !it.can_toggle() {
                    s.notify(if it.blocklisted() { "Chromium keeps this extension off" } else { "Your organization manages this extension" });
                    return;
                }
                let on = !it.enabled();
                s.ext_request(ExtOp::SetEnabled { id: tid.clone(), on }, None);
                tx.animated();
            })
            .opacity(if can && !busy { 1.0 } else { 0.5 }),
        );
    }
    let more_id = id.clone();
    ctrls.push(
        row()
            .key(format!("settings-ext-more-{}", m.id))
            .role("button")
            .focusable(true)
            .expanded(expanded)
            .label(format!("Details for {}", m.name))
            .size(28.0, 28.0)
            .center()
            .radius(7.0)
            .fill(if expanded { l.wash(0.09) } else { l.wash(0.0) })
            .hover_fill(l.wash(0.09))
            .cursor(Cursor::Pointer)
            .shrink_by(0.0)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let open = s.ext_manager.expanded.as_deref() == Some(more_id.as_str());
                s.ext_manager.expanded = if open { None } else { Some(more_id.clone()) };
                s.ext_manager.site_input = TextEdit::new("");
                tx.animated();
            })
            .child(icon(if expanded { &icons::CHEVRON_UP } else { &icons::CHEVRON_DOWN }, 13.0).color(muted_fg(l))),
    );

    let head = if stack {
        let mut actions = row().w_full().min_w(0.0).pl(if narrow { 0.0 } else { 38.0 }).gap(6.0).flex_wrap().center_y();
        for c in ctrls {
            actions = actions.child(c);
        }
        col().w_full().min_w(0.0).gap(8.0).child(row().w_full().min_w(0.0).gap(10.0).center_y().child(icon_box).child(info)).child(actions)
    } else {
        let mut r_el = row().w_full().min_w(0.0).gap(10.0).center_y().child(icon_box).child(info);
        for c in ctrls {
            r_el = r_el.child(c);
        }
        r_el
    };
    let mut out = col()
        .key(format!("settings-ext-row-{}", m.id))
        .w_full()
        .min_w(0.0)
        .px(if narrow { 10.0 } else { 14.0 })
        .py(10.0)
        .gap(10.0)
        .hover_fill(l.wash(0.03))
        .child(head);
    if expanded {
        out = out.child(details(s, l, m, narrow, dev));
    }
    out
}

/// The open extension's details: what it is, site access, permissions, private browsing and
/// file pages, the developer's tools, its options page, and removal.
fn details(s: &State, l: &Look, m: &RowModel, narrow: bool, dev: bool) -> El {
    let mut d = col().key(format!("settings-ext-details-{}", m.id)).w_full().min_w(0.0).pl(if narrow { 0.0 } else { 38.0 }).gap(12.0);
    let Some(i) = m.info else {
        return d.child(
            text("Chromium has not answered yet. Its settings for this extension appear here when it does.")
                .font(l.small())
                .color(muted_fg(l))
                .wrap(),
        );
    };
    if !i.description.is_empty() {
        d = d.child(text(i.description.clone()).font(l.small()).color(muted_fg(l)).wrap());
    }
    if let Some(c) = &i.controlled_by {
        d = d.child(row().gap(6.0).center_y().child(icon(&icons::LOCK, 12.0).color(muted_fg(l))).child(text(c.clone()).font(l.small()).color(muted_fg(l)).wrap()));
    }
    if let Some(access) = i.host_access {
        d = d.child(site_access(s, l, i, access));
    }
    if !i.permissions.is_empty() {
        let mut list = col().w_full().min_w(0.0).gap(3.0).child(text("Permissions").font(l.font(12.0, 600.0)).color(l.ink));
        for p in &i.permissions {
            list = list.child(text(format!("• {p}")).font(l.small()).color(muted_fg(l)).wrap());
        }
        d = d.child(list);
    }
    let id = i.id.clone();
    if i.incognito.available && s.ext_bridge.snapshot.as_ref().is_some_and(|x| x.incognito_available) {
        let tid = id.clone();
        d = d.child(switch_row(l, "Allow in private browsing", "Lointain can't stop it from recording what you do there.", format!("settings-ext-incognito-{id}"), i.incognito.on, move |s| {
            let on = !s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(&tid)).is_some_and(|i| i.incognito.on);
            s.ext_request(ExtOp::SetIncognito { id: tid.clone(), on }, None);
        }));
    }
    if i.file_access.available {
        let tid = id.clone();
        d = d.child(switch_row(l, "Allow access to file pages", "Pages opened from your disk (file://).", format!("settings-ext-files-{id}"), i.file_access.on, move |s| {
            let on = !s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(&tid)).is_some_and(|i| i.file_access.on);
            s.ext_request(ExtOp::SetFileAccess { id: tid.clone(), on }, None);
        }));
    }
    if dev {
        d = d.child(developer_details(l, i));
    }
    d.child(footer(s, l, i))
}

fn switch_row(l: &Look, title: &str, note: &str, key: String, on: bool, f: impl Fn(&mut State) + 'static) -> El {
    let label = title.to_string();
    row()
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(text(title.to_string()).font(l.font(12.5, 540.0)).color(l.ink).wrap())
                .child(text(note.to_string()).font(l.font(11.5, 430.0)).color(muted_fg(l)).wrap()),
        )
        .child(toggle_switch(l, key, label, on, move |s, tx| {
            f(s);
            tx.animated();
        }))
}

/// Chromium's three choices for where it runs, then the sites: the ones it asked for (each
/// granted or not), the ones granted beyond those, and a field to grant one more.
fn site_access(s: &State, l: &Look, i: &ExtInfo, current: HostAccess) -> El {
    let r = s.theme.radius.control;
    let mut seg = row().role("radiogroup").label("Site access").focus_group().padding(2.0).gap(2.0).radius(r).fill(l.wash(0.055)).border(1.0, quiet_line(l));
    for a in HostAccess::ALL {
        let on = a == current;
        let id = i.id.clone();
        let mut b = row()
            .key(format!("settings-ext-access-{}-{}", i.id, a.id()))
            .role("radio")
            .checked(on)
            .focusable(true)
            .focus_selected(on)
            .label(a.label())
            .h(26.0)
            .px(10.0)
            .center()
            .radius((r - 2.0).max(4.0))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                if s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(&id)).and_then(|i| i.host_access) != Some(a) {
                    s.ext_request(ExtOp::SetHostAccess { id: id.clone(), access: a }, None);
                }
                tx.animated();
            })
            .child(text(a.label()).font(l.font(11.5, if on { 600.0 } else { 500.0 })).color(if on { l.ink } else { muted_fg(l) }));
        if on {
            b = b.fill(if l.dark { l.ink.alpha(0.16) } else { l.page }).shadow(1.0, 3.0, if l.dark { Color::BLACK.alpha(0.35) } else { Color::BLACK.alpha(0.08) });
        } else {
            b = b.hover_fill(l.wash(0.05));
        }
        seg = seg.child(b);
    }
    let mut out = col()
        .key(format!("settings-ext-access-{}", i.id))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(text("Site access").font(l.font(12.0, 600.0)).color(l.ink))
        .child(row().w_full().min_w(0.0).flex_wrap().child(seg));

    if current == HostAccess::OnSpecificSites {
        // The sites it asked for, each on or off; then any granted beyond them (an all-sites
        // extension's one-by-one grants).
        let mut sites: Vec<(String, bool)> = if i.has_all_hosts { vec![] } else { i.hosts.iter().map(|h| (h.site.clone(), h.granted)).collect() };
        if i.has_all_hosts {
            sites.extend(i.hosts.iter().filter(|h| h.granted).map(|h| (h.site.clone(), true)));
        }
        for (n, (site, granted)) in sites.into_iter().enumerate() {
            let id = i.id.clone();
            let pattern = site.clone();
            out = out.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .gap(10.0)
                    .center_y()
                    .child(icon(&icons::GLOBE, 13.0).color(muted_fg(l)))
                    .child(text(site_label(&site)).font(l.font(12.0, 500.0)).color(l.ink).truncate().grow(1.0).min_w(0.0))
                    .child(toggle_switch(l, format!("settings-ext-site-{}-{n}", i.id), format!("Allow on {}", site_label(&site)), granted, move |s, tx| {
                        let now = s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(&id)).is_some_and(|i| i.hosts.iter().any(|h| h.site == pattern && h.granted));
                        let op = if now { ExtOp::RevokeSite { id: id.clone(), site: pattern.clone() } } else { ExtOp::AllowSite { id: id.clone(), site: pattern.clone() } };
                        s.ext_request(op, None);
                        tx.animated();
                    })),
            );
        }
        if i.has_all_hosts {
            out = out.child(add_site(s, l, i));
        }
    }
    out
}

/// "Add a site": the page on screen in one click, or any site typed.
fn add_site(s: &State, l: &Look, i: &ExtInfo) -> El {
    let r = s.theme.radius.control;
    let mut line = row().w_full().min_w(0.0).gap(6.0).flex_wrap().center_y();
    if let Some(host) = crate::ext_manager::active_web_url(s).as_deref().and_then(crate::ext_manager::web_host)
        && let Some(site) = site_pattern(&host)
        && !i.hosts.iter().any(|h| h.granted && h.site == site)
    {
        let id = i.id.clone();
        line = line.child(chip(l, "settings-ext-site-current", &format!("Allow on {host}"), &icons::PLUS, move |s, tx| {
            s.ext_request(ExtOp::AllowSite { id: id.clone(), site: site.clone() }, None);
            tx.animated();
        }));
    }
    let id = i.id.clone();
    let field = row()
        .grow(1.0)
        .min_w(160.0)
        .h(30.0)
        .px(10.0)
        .center_y()
        .radius(r)
        .fill(l.wash(0.04))
        .border(1.0, card_border(l))
        .child(
            text_input(&s.ext_manager.site_input, l.small())
                .key("settings-ext-site-input")
                .single_line()
                .label("Add a site")
                .placeholder("Add a site, like example.com", muted_fg(l))
                .color(l.ink)
                .caret(l.accent, l.accent.alpha(0.3))
                .grow(1.0)
                .min_w(0.0)
                .h(26.0)
                .align_y(rune::Align::Center)
                .on_edit(|s: &mut State| &mut s.ext_manager.site_input)
                .on_input_key(move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                    if ev.key == Key::Enter {
                        add_typed_site(s, &id);
                        tx.animated();
                        return true;
                    }
                    false
                }),
        );
    let id = i.id.clone();
    line.child(field).child(action_button(l, r, "Add", false, move |s, tx| {
        add_typed_site(s, &id);
        tx.animated();
    }))
}

/// Grants the typed site, or says why it is not one.
pub fn add_typed_site(s: &mut State, id: &str) {
    let typed = s.ext_manager.site_input.text.trim().to_string();
    match site_pattern(&typed) {
        Some(site) => {
            s.ext_manager.site_input = TextEdit::new("");
            s.ext_request(ExtOp::AllowSite { id: id.to_string(), site }, None);
        }
        None => s.notify("Type a web site, like example.com"),
    }
}

/// Developer mode's details: the id, the folder, errors, reload and inspect.
fn developer_details(l: &Look, i: &ExtInfo) -> El {
    let mut c = col().key(format!("settings-ext-dev-{}", i.id)).w_full().min_w(0.0).gap(6.0).padding(10.0).radius(8.0).fill(l.wash(0.035));
    c = c.child(row().gap(6.0).center_y().child(text("ID").font(l.font(11.5, 600.0)).color(muted_fg(l))).child(text(i.id.clone()).font(l.font(11.5, 500.0)).color(l.ink)));
    if let Some(p) = &i.path {
        c = c.child(row().gap(6.0).center_y().min_w(0.0).child(text("Folder").font(l.font(11.5, 600.0)).color(muted_fg(l))).child(text(p.clone()).font(l.font(11.5, 500.0)).color(l.ink).truncate().min_w(0.0)));
    }
    let id = i.id.clone();
    let mut tools = row().w_full().min_w(0.0).gap(6.0).flex_wrap().center_y();
    if i.unpacked() {
        let rid = id.clone();
        tools = tools.child(chip(l, &format!("settings-ext-reload-{id}"), "Reload", &icons::RELOAD, move |s, tx| {
            s.ext_request(ExtOp::Reload { id: rid.clone() }, None);
            tx.animated();
        }));
    }
    if i.views > 0 && i.enabled() {
        let iid = id.clone();
        tools = tools.child(chip(l, &format!("settings-ext-inspect-{id}"), "Inspect", &icons::TERMINAL, move |s, tx| {
            s.ext_request(ExtOp::Inspect { id: iid.clone() }, None);
            tx.animated();
        }));
    }
    if i.errors > 0 {
        let cid = id.clone();
        let n = i.errors;
        tools = tools.child(chip(l, &format!("settings-ext-clear-errors-{id}"), &format!("Clear {n} error{}", if n == 1 { "" } else { "s" }), &icons::ALERT, move |s, tx| {
            s.ext_request(ExtOp::ClearErrors { id: cid.clone() }, None);
            tx.animated();
        }));
    }
    c = c.child(tools);
    if i.error_collection.available {
        let eid = id.clone();
        c = c.child(switch_row(l, "Collect errors", "Keep the extension's errors to read here and in DevTools.", format!("settings-ext-errors-{id}"), i.error_collection.on, move |s| {
            let on = !s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(&eid)).is_some_and(|i| i.error_collection.on);
            s.ext_request(ExtOp::SetErrorCollection { id: eid.clone(), on }, None);
        }));
    }
    c
}

/// Its options page, and removal: Chromium asks the person in its own dialog, over Lointain,
/// and removes it only on their yes (see `ext_manager::remove`). While it asks, the footer says
/// so and offers to keep the extension, which closes Chromium's question.
fn footer(s: &State, l: &Look, i: &ExtInfo) -> El {
    let r = s.theme.radius.control;
    let mut f = row().w_full().min_w(0.0).gap(6.0).flex_wrap().center_y();
    if let Some(opts) = i.options_page.clone().filter(|_| i.enabled()) {
        f = f.child(chip(l, &format!("settings-ext-options-{}", i.id), "Options", &icons::SETTINGS, move |s, tx| {
            s.open_tab(&opts);
            tx.animated();
        }));
    }
    f = f.child(spacer());
    let id = i.id.clone();
    if !i.can_remove() {
        return f.child(text("Your organization keeps this extension installed").font(l.small()).color(muted_fg(l)));
    }
    if s.ext_manager.removing.as_deref() == Some(i.id.as_str()) {
        let ask = format!("Chromium is asking you to confirm removing {} in the dialog over this window.", i.name);
        return f
            .child(
                row()
                    .key(format!("settings-ext-remove-asking-{id}"))
                    .min_w(0.0)
                    .shrink()
                    .gap(6.0)
                    .center_y()
                    .child(icon(&icons::ALERT, 13.0).color(err_fg(l)))
                    .child(text(ask).font(l.font(12.0, 550.0)).color(l.ink).wrap()),
            )
            .child(
                action_button(l, r, "Keep it", false, |s, tx| {
                    crate::ext_manager::stop_removal(s);
                    tx.animated();
                })
                .key(format!("settings-ext-remove-keep-{id}")),
            );
    }
    let folder = !crate::ext_manager::startup_folders_of(s, &id).is_empty();
    let name = i.name.clone();
    f.child(
        row()
            .key(format!("settings-ext-remove-{id}"))
            .role("button")
            .focusable(true)
            .label(if folder { format!("Remove {name} and stop loading its folder") } else { format!("Remove {name}") })
            .h(28.0)
            .px(10.0)
            .gap(6.0)
            .center_y()
            .radius(7.0)
            .hover_fill(err_fg(l).alpha(0.10))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                crate::ext_manager::remove(s, &id, None);
                tx.animated();
            })
            .child(icon(&icons::TRASH, 13.0).color(err_fg(l)))
            .child(text("Remove").font(l.font(12.0, 550.0)).color(err_fg(l))),
    )
}

// ---- Keyboard shortcuts (`chrome://extensions/shortcuts`) ---------------------------------------

/// Keyboard shortcuts: every turned-on extension's commands as Chromium has them, each set by
/// pressing it (Chromium's own rules: ⌘, ⌃ or ⌥ and a letter, digit, arrow or a few named
/// keys), cleared, and made to work only in Lointain or everywhere on the Mac.
pub(super) fn shortcuts_card(s: &State, l: &Look, compact: bool, narrow: bool, stack: bool) -> El {
    let r = s.theme.radius.control;
    let pad = if compact { 12.0 } else { 16.0 };
    let soft_bg = if l.dark { l.surface } else { l.wash(0.025) };
    let back = chip(l, "settings-ext-shortcuts-back", "All extensions", &icons::PUZZLE, |s, tx| {
        s.ext_manager.shortcuts = false;
        s.ext_manager.recording_shortcut = None;
        tx.animated();
    });
    let head = if stack {
        col().key("settings-ext-shortcuts-head").w_full().min_w(0.0).gap(8.0).child(text("KEYBOARD SHORTCUTS").font(l.label()).color(muted_fg(l))).child(back)
    } else {
        row()
            .key("settings-ext-shortcuts-head")
            .w_full()
            .min_w(0.0)
            .gap(8.0)
            .center_y()
            .child(text("KEYBOARD SHORTCUTS").font(l.label()).color(muted_fg(l)).shrink_by(0.0))
            .child(spacer())
            .child(back)
    };
    let mut card = col()
        .key("settings-card-ext-shortcuts")
        .w_full()
        .min_w(0.0)
        .padding(pad)
        .gap(12.0)
        .radius(r + 4.0)
        .fill(soft_bg)
        .border(1.0, card_border(l))
        .child(head);
    if let Some(e) = &s.ext_bridge.error {
        card = card.child(row().key("settings-ext-error").w_full().min_w(0.0).gap(6.0).child(icon(&icons::ALERT, 13.0).color(err_fg(l))).child(inline_err_text(l, e)));
    }
    let Some(snap) = &s.ext_bridge.snapshot else {
        let why = if s.engine_live { "Reading your extensions' shortcuts from Chromium…" } else { "Shortcuts are Chromium's: they show once it starts." };
        return card.child(text(why).key("settings-ext-status").font(l.small()).color(muted_fg(l)).wrap());
    };
    let with: Vec<&ExtInfo> = snap.items.iter().filter(|i| i.enabled() && !i.commands.is_empty()).collect();
    if with.is_empty() {
        return card.child(
            text("None of your turned-on extensions offers a keyboard shortcut.")
                .key("settings-ext-shortcuts-empty")
                .font(l.small())
                .color(muted_fg(l))
                .wrap(),
        );
    }
    for i in with {
        let mut body = col()
            .key(format!("settings-ext-shortcuts-{}", i.id))
            .w_full()
            .min_w(0.0)
            .gap(0.0)
            .radius(r)
            .clip_rounded(r)
            .fill(l.page)
            .border(1.0, card_border(l))
            .child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .px(if narrow { 10.0 } else { 14.0 })
                    .pt(10.0)
                    .pb(4.0)
                    .gap(8.0)
                    .center_y()
                    .child(text(i.name.clone()).font(l.font(13.0, 600.0)).color(l.ink).truncate().min_w(0.0)),
            );
        for c in &i.commands {
            body = body.child(command_row(s, l, i, c, narrow));
        }
        card = card.child(body);
    }
    card.child(
        text("Chromium keeps these and runs them; a shortcut set to work everywhere reaches the extension even when Lointain is in the background.")
            .font(l.small())
            .color(muted_fg(l))
            .wrap(),
    )
}

/// One command: what it does, its keys (or "Press shortcut…" while recording), Edit / Clear /
/// Cancel, and where it works.
fn command_row(s: &State, l: &Look, i: &ExtInfo, c: &ExtCommand, narrow: bool) -> El {
    let key = format!("{}-{}", i.id, c.name.replace(|ch: char| !ch.is_ascii_alphanumeric(), "-"));
    let recording = s.ext_manager.recording_shortcut.as_ref().is_some_and(|(e, n)| *e == i.id && *n == c.name);
    let busy = s.ext_bridge.busy().is_some_and(|op| matches!(op, ExtOp::SetShortcut { id, command, .. } | ExtOp::SetShortcutScope { id, command, .. } if *id == i.id && *command == c.name));
    let accent = super::view::active_accent(l);
    let mut keys = row().key(format!("settings-ext-keys-{key}")).gap(5.0).center_y();
    if recording {
        keys = keys.child(
            row()
                .h(26.0)
                .px(11.0)
                .center_y()
                .radius(13.0)
                .fill(if l.dark { l.surface } else { l.page })
                .border(1.0, accent)
                .child(text(if narrow { "Press…" } else { "Press shortcut…" }).font(l.font(11.5, 550.0)).color(accent)),
        );
    } else if c.keybinding.is_empty() {
        keys = keys.child(text("Not set").font(l.small()).color(muted_fg(l).alpha(0.8)));
    } else {
        keys = keys.child(super::view::shortcut_cap(l, &keybinding_glyphs(&c.keybinding), false).opacity(if busy { 0.5 } else { 1.0 }));
    }
    let (ext, cmd) = (i.id.clone(), c.name.clone());
    let mut actions = row().gap(6.0).center_y();
    if recording {
        if !c.keybinding.is_empty() {
            let (e, n) = (ext.clone(), cmd.clone());
            actions = actions.child(small_btn(l, format!("settings-ext-key-clear-{key}"), "Clear", true, move |s, tx| {
                s.ext_manager.recording_shortcut = None;
                s.ext_request(ExtOp::SetShortcut { id: e.clone(), command: n.clone(), keybinding: String::new() }, None);
                tx.animated();
            }));
        }
        actions = actions.child(small_btn(l, format!("settings-ext-key-edit-{key}"), "Cancel", true, |s, tx| {
            s.ext_manager.recording_shortcut = None;
            tx.animated();
        }));
    } else {
        let (e, n) = (ext.clone(), cmd.clone());
        actions = actions.child(small_btn(l, format!("settings-ext-key-edit-{key}"), "Edit", false, move |s, tx| {
            s.ext_manager.recording_shortcut = Some((e.clone(), n.clone()));
            tx.animated();
        }));
    }
    let title = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(text(c.title()).font(l.font(12.5, 520.0)).color(l.ink).truncate())
        .child(text(if c.action { "Opens its popup".to_string() } else { c.name.clone() }).font(l.font(11.0, 450.0)).color(muted_fg(l)).truncate());
    let mut out = col()
        .key(format!("settings-ext-command-{key}"))
        .w_full()
        .min_w(0.0)
        .px(if narrow { 10.0 } else { 14.0 })
        .py(9.0)
        .gap(6.0)
        .fill(if recording { l.wash(0.04) } else { Color::TRANSPARENT });
    out = if narrow {
        out.child(title).child(row().w_full().min_w(0.0).gap(6.0).flex_wrap().center_y().child(keys).child(spacer()).child(actions))
    } else {
        out.child(row().w_full().min_w(0.0).gap(10.0).center_y().child(title).child(keys).child(actions))
    };
    // A shortcut with keys can work everywhere on the Mac; the popup's own cannot (Chromium).
    if !c.keybinding.is_empty() && !c.action {
        let r = s.theme.radius.control;
        let mut seg = row().role("radiogroup").label("Where it works").padding(2.0).gap(2.0).radius(r).fill(l.wash(0.055)).border(1.0, quiet_line(l));
        for (global, label) in [(false, "In Lointain"), (true, "Everywhere")] {
            let on = c.global == global;
            let (e, n) = (ext.clone(), cmd.clone());
            let mut b = row()
                .key(format!("settings-ext-scope-{key}-{}", if global { "global" } else { "lointain" }))
                .role("radio")
                .checked(on)
                .focusable(true)
                .label(label)
                .h(24.0)
                .px(9.0)
                .center()
                .radius((r - 2.0).max(4.0))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    let now = s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(&e)).and_then(|i| i.commands.iter().find(|c| c.name == n)).map(|c| c.global);
                    if now != Some(global) {
                        s.ext_request(ExtOp::SetShortcutScope { id: e.clone(), command: n.clone(), global }, None);
                    }
                    tx.animated();
                })
                .child(text(label).font(l.font(11.0, if on { 600.0 } else { 500.0 })).color(if on { l.ink } else { muted_fg(l) }));
            if on {
                b = b.fill(if l.dark { l.ink.alpha(0.16) } else { l.page }).shadow(1.0, 3.0, if l.dark { Color::BLACK.alpha(0.35) } else { Color::BLACK.alpha(0.08) });
            } else {
                b = b.hover_fill(l.wash(0.05));
            }
            seg = seg.child(b);
        }
        out = out.child(row().w_full().min_w(0.0).gap(8.0).center_y().child(text("Works").font(l.font(11.5, 500.0)).color(muted_fg(l))).child(seg));
    }
    out
}

fn small_btn(l: &Look, key: String, label: &str, elevated: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key)
        .role("button")
        .focusable(true)
        .label(label.to_string())
        .h(26.0)
        .px(10.0)
        .center()
        .radius(7.0)
        .fill(if elevated { if l.dark { l.surface } else { l.page } } else { l.wash(0.04) })
        .hover_fill(l.wash(0.09))
        .border(1.0, card_border(l))
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .on_press(f)
        .child(text(label.to_string()).font(l.font(11.5, 500.0)).color(if elevated { l.ink } else { muted_fg(l) }))
}

/// Settings' keys while a shortcut is being recorded: Escape cancels, Delete clears, a chord
/// Chromium takes sets it, anything else says what Chromium takes. True when it used the key.
pub fn record_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some((id, command)) = s.ext_manager.recording_shortcut.clone() else { return false };
    let plain = !(ev.mods.cmd || ev.mods.ctrl || ev.mods.alt);
    if ev.key == Key::Escape {
        s.ext_manager.recording_shortcut = None;
    } else if plain && matches!(ev.key, Key::Backspace | Key::Delete) {
        s.ext_manager.recording_shortcut = None;
        s.ext_request(ExtOp::SetShortcut { id, command, keybinding: String::new() }, None);
    } else if let Some(kb) = crate::chord_of(ev).as_ref().and_then(lointain_core::ext_manage::keybinding_of) {
        s.ext_manager.recording_shortcut = None;
        s.ext_request(ExtOp::SetShortcut { id, command, keybinding: kb }, None);
    } else if matches!(ev.key, Key::Text(_) | Key::Command(_) | Key::Enter | Key::Function(_) | Key::Tab | Key::Up | Key::Down | Key::Left | Key::Right) {
        s.notify("Chromium takes ⌘ or ⌃ (or ⌥ alone) with a letter, a digit, an arrow, comma, period or space");
    } else {
        return false;
    }
    tx.animated();
    true
}
