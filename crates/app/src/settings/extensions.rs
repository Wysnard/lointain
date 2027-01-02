//! Settings → Extensions' list of installed extensions: Lointain's only extension manager.
//!
//! Every row and control shows Chromium's read (`ext_bridge::Bridge::snapshot`) and every
//! change goes to Chromium through `State::ext_request`: turning on and off, site access (on
//! click, specific sites, all sites, one site at a time), private browsing, file pages,
//! removal (Chromium asks in its own dialog, shown over Lointain), keyboard shortcuts
//! (`chrome://extensions/shortcuts` leads to [`shortcuts_card`]), and, behind Developer mode,
//! reload, inspect, errors and loading an unpacked folder (Chromium loads it at once). Before Chromium answers (or in a headless scene with no
//! snapshot), the rows come from the files on disk and the controls that need Chromium wait.

use crate::look::Text;
use lointain_core::ext_manage::{ExtCommand, ExtInfo, ExtOp, HostAccess, keybinding_glyphs, site_label, site_pattern};

use lointain_ui::field::Field;
use lointain_ui::labels::Badge;
use lointain_ui::button::{Button, IconButton};
use lointain_ui::card::Card;

use super::view::{card_pad, display_path, inline_err_text, Switch};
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

/// The installed extensions, with the ways to get one and to give one a shortcut on the title's line,
/// and Chromium's last refusal.
pub(super) fn installed_card(s: &State, l: &Look, compact: bool, narrow: bool, stack: bool) -> El {
    let snap = s.ext_bridge.snapshot.as_ref();
    let store_btn = Button::new(l, "Get extensions").small().icon(&icons::ARROW_UP_RIGHT).press(|s: &mut State, tx| {
        open_store(s, CHROME_WEB_STORE);
        tx.animated();
    }).key("settings-ext-store");
    let keys_btn = Button::new(l, "Keyboard shortcuts").small().press(|s: &mut State, tx| {
        s.ext_manager.shortcuts = true;
        s.ext_manager.recording_shortcut = None;
        tx.animated();
    }).key("settings-ext-shortcuts");
    let list = rows(s);
    let mut card = Card::new(l)
        .title("Installed")
        .action(row().key("settings-chrome-ext-head").gap(10.0).center_y().flex_wrap().child(keys_btn).child(store_btn))
        .stacked(narrow)
        .padding(card_pad(compact))
        .gap(8.0)
        .child(note(l, spaces_note(s, list.is_empty())));
    if let Some(e) = &s.ext_bridge.error {
        card = card.child(row().key("settings-ext-error").w_full().min_w(0.0).gap(6.0).child(icon(&icons::ALERT, 13.0).color(l.danger_ink)).child(inline_err_text(l, e)));
    } else if snap.is_none() {
        let why = if s.engine_live { "Reading your extensions…" } else { "Lointain is still starting. You can change your extensions in a moment." };
        card = card.child(note(l, why).key("settings-ext-status"));
    }
    card.rows(list.iter().map(|m| ext_row(s, l, m, compact, narrow, stack))).view().key("settings-card-chrome-extensions")
}

fn note(l: &Look, words: impl Into<String>) -> El {
    text(words.into()).font(l.small()).color(l.muted_foreground).wrap()
}

/// The Space whose Chromium profile extensions are added to, by name.
fn home_space(s: &State) -> Option<&str> {
    s.b.spaces.iter().find(|sp| !sp.private && sp.jar == lointain_core::JarId::ORIGINAL).map(|sp| sp.name.as_str())
}

/// Loaded from a folder here, by hand: it is in no list the other Spaces are given.
fn by_hand(s: &State, i: &ExtInfo) -> bool {
    i.unpacked() && crate::ext_manager::startup_folders_of(s, &i.id).is_empty()
}

/// Each Space is its own Chromium profile (`jars.rs`), and extensions follow profiles: say how, or
/// where to begin with `none` installed.
fn spaces_note(s: &State, none: bool) -> String {
    let some_by_hand = s.ext_bridge.snapshot.as_ref().is_some_and(|x| x.items.iter().any(|i| by_hand(s, i)));
    let which = if some_by_hand { "All but what you loaded from a folder" } else { "These" };
    let runs = if none {
        "No extensions yet. Get one from the Chrome Web Store, and it shows here.".to_string()
    } else {
        format!("{which} run in every Space with the settings you choose here, each with its own data and sign-ins.")
    };
    match home_space(s) {
        Some(n) => format!("{runs} New ones are added in {n} and reach your other Spaces the next time Lointain starts."),
        None => format!("{runs} You can\u{2019}t add new ones from the Web Store: the Space it adds them to was deleted."),
    }
}

/// Developer mode, and its tools once it is on.
pub(super) fn developer_card(s: &State, l: &Look, compact: bool) -> El {
    let snap = s.ext_bridge.snapshot.as_ref();
    let dev = snap.is_some_and(|x| x.developer_mode);
    let locked = snap.is_some_and(|x| x.developer_mode_locked);
    let switch = Switch::new(l, "Developer mode").on(dev).press(move |s: &mut State, tx| {
        if s.ext_bridge.snapshot.as_ref().is_some_and(|x| x.developer_mode_locked) {
            s.notify("Developer mode is set by your organization");
        } else {
            let on = !s.ext_bridge.snapshot.as_ref().is_some_and(|x| x.developer_mode);
            s.ext_request(ExtOp::SetDeveloperMode(on), None);
        }
        tx.animated();
    }).key("settings-ext-devmode").opacity(if snap.is_none() || locked { 0.5 } else { 1.0 });
    let words = match home_space(s) {
        Some(n) => format!("Try an extension from a folder on your Mac. One you load here runs in {n} only; one in your config folder runs in every Space."),
        None => "Try an extension from a folder on your Mac. One in your config folder runs in every Space.".into(),
    };
    Card::new(l)
        .title("Developer mode")
        .action(switch)
        .padding(card_pad(compact))
        .gap(8.0)
        .child(note(l, words))
        .children(dev.then(|| developer_tools(s, l)))
        .view()
        .key("settings-card-ext-developer")
}

/// Opens a page of the Web Store. An extension installs into the profile of the page it is added
/// from: so in the Space Settings manages, from which it reaches the others (`ext_mirror`).
pub(crate) fn open_store(s: &mut State, url: &str) {
    let home = s.b.spaces.iter().find(|sp| !sp.private && sp.jar == lointain_core::JarId::ORIGINAL).map(|sp| (sp.id, sp.name.clone()));
    if let Some((id, name)) = home.filter(|(id, _)| *id != s.b.active_space) {
        s.switch_space(id);
        s.notify(format!("The Web Store opens in {name}: extensions added there show in Settings"));
    }
    s.open_tab(url);
}

/// Where "Get extensions" goes: installing happens on the store's page, with Chromium's consent.
pub const CHROME_WEB_STORE: &str = "https://chromewebstore.google.com/category/extensions";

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
        .child(Button::new(l, if s.ext_bridge.picking() || s.ext_bridge.busy().is_some_and(|op| matches!(op, ExtOp::LoadUnpacked { .. })) { "Loading…" } else { "Load unpacked" }).small().icon(&icons::FOLDER_PLUS).press(|s: &mut State, tx| {
            crate::ext_manager::load_unpacked(s);
            tx.animated();
        }).key("settings-ext-load-unpacked"))
        .child(Button::new(l, "Update now").small().icon(&icons::RELOAD).press(|s: &mut State, tx| {
            s.ext_request(ExtOp::UpdateAll, None);
            tx.animated();
        }).key("settings-ext-update"));
    let pending = crate::ext_manager::pending_unpacked(s);
    let mut out = col().w_full().min_w(0.0).gap(8.0);
    if !pending.is_empty() {
        // Folders `lointain extensions add` put in config.toml: Chromium loads them at launch.
        tools = tools.child(text("Loads at next launch:").font(l.small()).color(l.muted_foreground));
        for (raw, abs) in pending {
            let key = format!("settings-ext-pending-{}", raw.replace(['/', ' ', '~', '.'], "-"));
            let folder = raw.clone();
            tools = tools.child(
                row()
                    .key(key)
                    .h(l.tall(24.0))
                    .pl(8.0)
                    .gap(4.0)
                    .center_y()
                    .radius(6.0)
                    .fill(l.muted)
                    .child(text(display_path(&abs)).font(l.font(Text::Note, 500.0)).color(l.foreground).truncate().max_w(260.0))
                    .child(
                        IconButton::new(l, &icons::CLOSE, format!("Don't load {raw}")).small().press(move |s: &mut State, tx: &mut Tx| {
                            crate::ext_manager::forget_unpacked(s, &folder);
                            tx.animated();
                        }),
                    ),
            );
        }
    }
    out = out.child(tools);
    out
}

fn badge(l: &Look, label: &str, strong: bool) -> El {
    Badge::new(l, label).strong(strong).view().shrink_by(0.0)
}

fn ext_row(s: &State, l: &Look, m: &RowModel, compact: bool, narrow: bool, stack: bool) -> El {
    let id = m.id.clone();
    let expanded = s.ext_manager.expanded.as_deref() == Some(m.id.as_str());
    let enabled = m.info.map_or(true, |i| i.enabled());
    let busy = s.ext_bridge.busy_with(&m.id);

    let glyph = match s.extension_icons.get(&m.id) {
        Some(px) => el().size(18.0, 18.0).radius(4.0).pixels(px),
        None => icon(&icons::PUZZLE, 15.0).color(l.muted_foreground),
    };
    let icon_box = row().size(28.0, 28.0).center().radius(7.0).fill(l.muted).shrink_by(0.0).opacity(if enabled { 1.0 } else { 0.5 }).child(glyph);

    let mut title_line = row()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .center_y()
        .child(text(m.name.clone()).font(l.font(Text::Body, 550.0)).color(if enabled { l.foreground } else { l.muted_foreground }).truncate().min_w(0.0).shrink());
    if let Some(i) = m.info
        && !i.version.is_empty()
    {
        title_line = title_line.child(text(i.version.clone()).font(l.font(Text::Note, 450.0)).color(l.muted_foreground).shrink_by(0.0));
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
        .child(text(summary).key(format!("settings-ext-summary-{}", m.id)).font(l.font(Text::Note, 450.0)).color(l.muted_foreground).truncate());

    let mut ctrls: Vec<El> = vec![];
    if let Some(e) = m.ext
        && e.page.is_some()
        && enabled
    {
        let pinned = crate::ext_manager::is_pinned(s, &e.id);
        ctrls.push(crate::ext_manager::pin_button(e, l, pinned, format!("settings-ext-pin-{}", e.id)));
        let ext_id = e.id.clone();
        let mut open_btn = Button::new(l, "Open").small().disabled(s.b.in_private()).press(move |s: &mut State, tx: &mut Tx| {
            crate::ext_manager::open_extension(s, &ext_id);
            tx.animated();
        }).key(format!("settings-ext-{}", e.id)).label(format!("Open {}", e.name));
        #[cfg(debug_assertions)]
        {
            let settings_key = format!("settings:{}", e.id);
            open_btn = open_btn.on_layout(move |s: &mut State, rect| {
                s.extension_buttons.insert(settings_key.clone(), rect);
            });
        }
        ctrls.push(open_btn);
    }
    if let Some(i) = m.info {
        let can = i.can_toggle();
        let tid = id.clone();
        let label = if enabled { format!("Turn off {}", i.name) } else { format!("Turn on {}", i.name) };
        ctrls.push(
            Switch::new(l, label).on(enabled).press(move |s: &mut State, tx| {
                let Some(it) = s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(&tid)) else { return };
                if !it.can_toggle() {
                    s.notify(if it.blocklisted() { "Chromium keeps this extension off" } else { "Your organization manages this extension" });
                    return;
                }
                let on = !it.enabled();
                s.ext_request(ExtOp::SetEnabled { id: tid.clone(), on }, None);
                tx.animated();
            }).key(format!("settings-ext-toggle-{}", i.id))
            .opacity(if can && !busy { 1.0 } else { 0.5 }),
        );
    }
    let more_id = id.clone();
    ctrls.push(
        IconButton::new(l, if expanded { &icons::CHEVRON_UP } else { &icons::CHEVRON_DOWN }, format!("Details for {}", m.name)).open(expanded).press(move |s: &mut State, tx: &mut Tx| {
            let open = s.ext_manager.expanded.as_deref() == Some(more_id.as_str());
            s.ext_manager.expanded = if open { None } else { Some(more_id.clone()) };
            s.ext_manager.site_input = TextEdit::new("");
            tx.animated();
        }).key(format!("settings-ext-more-{}", m.id)).expanded(expanded),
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
        .px(card_pad(compact))
        .py(10.0)
        .gap(10.0)
        .hover_fill(l.accent)
        .child(head);
    if expanded {
        out = out.child(details(s, l, m, narrow));
    }
    out
}

/// The open extension's details: what it is, site access, permissions, private browsing and
/// file pages, the developer's tools, its options page, and removal.
fn details(s: &State, l: &Look, m: &RowModel, narrow: bool) -> El {
    let mut d = col().key(format!("settings-ext-details-{}", m.id)).w_full().min_w(0.0).pl(if narrow { 0.0 } else { 38.0 }).gap(12.0);
    let Some(i) = m.info else {
        return d.child(
            text("Lointain is still starting. What this extension may do shows here in a moment.")
                .font(l.small())
                .color(l.muted_foreground)
                .wrap(),
        );
    };
    if !i.description.is_empty() {
        d = d.child(text(i.description.clone()).font(l.small()).color(l.muted_foreground).wrap());
    }
    if by_hand(s, i)
        && let Some(home) = home_space(s)
    {
        d = d.child(note(l, format!("You loaded it from a folder, so it runs in {home} only.")).key(format!("settings-ext-only-{}", i.id)));
    }
    if let Some(c) = &i.controlled_by {
        d = d.child(row().gap(6.0).center_y().child(icon(&icons::LOCK, 12.0).color(l.muted_foreground)).child(text(c.clone()).font(l.small()).color(l.muted_foreground).wrap()));
    }
    if let Some(access) = i.host_access {
        d = d.child(site_access(s, l, i, access));
    }
    if !i.permissions.is_empty() {
        let mut list = col().w_full().min_w(0.0).gap(3.0).child(text("Permissions").font(l.font(Text::Detail, 600.0)).color(l.foreground));
        for p in &i.permissions {
            list = list.child(text(format!("• {p}")).font(l.small()).color(l.muted_foreground).wrap());
        }
        d = d.child(list);
    }
    if i.host_access.is_some() || !i.permissions.is_empty() {
        d = d.child(note(l, "You are asked first if it ever wants more than this."));
    }
    let id = i.id.clone();
    if i.incognito.available && s.ext_bridge.snapshot.as_ref().is_some_and(|x| x.incognito_available) {
        let tid = id.clone();
        d = d.child(switch_row(l, "Allow in private browsing", "Lointain can't stop it from recording what you do there. Popups stay closed in private browsing.", format!("settings-ext-incognito-{id}"), i.incognito.on, move |s| {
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
    if s.ext_bridge.snapshot.as_ref().is_some_and(|x| x.developer_mode) {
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
                .child(text(title.to_string()).font(l.font(Text::Detail, 540.0)).color(l.foreground).wrap())
                .child(text(note.to_string()).font(l.font(Text::Note, 430.0)).color(l.muted_foreground).wrap()),
        )
        .child(Switch::new(l, label).on(on).press(move |s: &mut State, tx| {
            f(s);
            tx.animated();
        }).key(key))
}

/// Chromium's three choices for where it runs, then the sites: the ones it asked for (each
/// granted or not), the ones granted beyond those, and a field to grant one more.
fn site_access(s: &State, l: &Look, i: &ExtInfo, current: HostAccess) -> El {
    let r = s.theme.radius.control;
    let mut seg = row().role("radiogroup").label("Site access").focus_group().padding(2.0).gap(2.0).radius(r).fill(l.muted).border(1.0, l.border);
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
            .h(l.tall(26.0))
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
            .child(text(a.label()).font(l.font(Text::Note, if on { 600.0 } else { 500.0 })).color(if on { l.foreground } else { l.muted_foreground }));
        if on {
            b = b.fill(l.raised).shade(l.shadow_control);
        } else {
            b = b.hover_fill(l.accent);
        }
        seg = seg.child(b);
    }
    let mut out = col()
        .key(format!("settings-ext-access-{}", i.id))
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .child(text("Site access").font(l.font(Text::Detail, 600.0)).color(l.foreground))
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
                    .child(icon(&icons::GLOBE, 13.0).color(l.muted_foreground))
                    .child(text(site_label(&site)).font(l.font(Text::Detail, 500.0)).color(l.foreground).truncate().grow(1.0).min_w(0.0))
                    .child(Switch::new(l, format!("Allow on {}", site_label(&site))).on(granted).press(move |s: &mut State, tx| {
                        let now = s.ext_bridge.snapshot.as_ref().and_then(|x| x.item(&id)).is_some_and(|i| i.hosts.iter().any(|h| h.site == pattern && h.granted));
                        let op = if now { ExtOp::RevokeSite { id: id.clone(), site: pattern.clone() } } else { ExtOp::AllowSite { id: id.clone(), site: pattern.clone() } };
                        s.ext_request(op, None);
                        tx.animated();
                    }).key(format!("settings-ext-site-{}-{n}", i.id))),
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
    let mut line = row().w_full().min_w(0.0).gap(6.0).flex_wrap().center_y();
    if let Some(host) = crate::ext_manager::active_web_url(s).as_deref().and_then(crate::ext_manager::web_host)
        && let Some(site) = site_pattern(&host)
        && !i.hosts.iter().any(|h| h.granted && h.site == site)
    {
        let id = i.id.clone();
        line = line.child(Button::new(l, format!("Allow on {host}")).small().icon(&icons::PLUS).press(move |s: &mut State, tx| {
            s.ext_request(ExtOp::AllowSite { id: id.clone(), site: site.clone() }, None);
            tx.animated();
        }).key("settings-ext-site-current"));
    }
    let id = i.id.clone();
    let field = Field::new(l, "settings-ext-site-input", "Add a site", &s.ext_manager.site_input)
        .placeholder("Add a site, like example.com")
        .on_enter(move |s: &mut State, tx| {
            add_typed_site(s, &id);
            tx.animated();
        })
        .edit(|s: &mut State| &mut s.ext_manager.site_input)
        .grow(1.0)
        .min_w(160.0);
    let id = i.id.clone();
    line.child(field).child(Button::new(l, "Add").press(move |s: &mut State, tx| {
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
    let mut c = col().key(format!("settings-ext-dev-{}", i.id)).w_full().min_w(0.0).gap(6.0).padding(10.0).radius(8.0).fill(l.muted);
    c = c.child(row().gap(6.0).center_y().child(text("ID").font(l.font(Text::Note, 600.0)).color(l.muted_foreground)).child(text(i.id.clone()).font(l.font(Text::Note, 500.0)).color(l.foreground)));
    if let Some(p) = &i.path {
        c = c.child(row().gap(6.0).center_y().min_w(0.0).child(text("Folder").font(l.font(Text::Note, 600.0)).color(l.muted_foreground)).child(text(p.clone()).font(l.font(Text::Note, 500.0)).color(l.foreground).truncate().min_w(0.0)));
    }
    let id = i.id.clone();
    let mut tools = row().w_full().min_w(0.0).gap(6.0).flex_wrap().center_y();
    if i.unpacked() {
        let rid = id.clone();
        tools = tools.child(Button::new(l, "Reload").small().icon(&icons::RELOAD).press(move |s: &mut State, tx| {
            s.ext_request(ExtOp::Reload { id: rid.clone() }, None);
            tx.animated();
        }).key(format!("settings-ext-reload-{id}")));
    }
    if i.views > 0 && i.enabled() {
        let iid = id.clone();
        tools = tools.child(Button::new(l, "Inspect").small().icon(&icons::TERMINAL).press(move |s: &mut State, tx| {
            s.ext_request(ExtOp::Inspect { id: iid.clone() }, None);
            tx.animated();
        }).key(format!("settings-ext-inspect-{id}")));
    }
    if i.errors > 0 {
        let cid = id.clone();
        let n = i.errors;
        tools = tools.child(Button::new(l, format!("Clear {n} error{}", if n == 1 { "" } else { "s" })).small().icon(&icons::ALERT).press(move |s: &mut State, tx| {
            s.ext_request(ExtOp::ClearErrors { id: cid.clone() }, None);
            tx.animated();
        }).key(format!("settings-ext-clear-errors-{id}")));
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
    let mut f = row().w_full().min_w(0.0).gap(6.0).flex_wrap().center_y();
    if let Some(opts) = i.options_page.clone().filter(|_| i.enabled()) {
        f = f.child(Button::new(l, "Options").small().icon(&icons::SETTINGS).press(move |s: &mut State, tx| {
            s.open_tab(&opts);
            tx.animated();
        }).key(format!("settings-ext-options-{}", i.id)));
    }
    f = f.child(spacer());
    let id = i.id.clone();
    if !i.can_remove() {
        return f.child(text("Your organization keeps this extension installed").font(l.small()).color(l.muted_foreground));
    }
    if s.ext_manager.removing.as_deref() == Some(i.id.as_str()) {
        let ask = format!("Chromium is asking you to confirm removing {} in the dialog over this window.", i.name);
        return f
            .child(
                row()
                    .key(format!("settings-ext-remove-asking-{id}"))
                    .min_w(0.0)
                    .max_w_full()
                    .shrink()
                    .gap(6.0)
                    .center_y()
                    .child(icon(&icons::ALERT, 13.0).color(l.danger_ink))
                    .child(text(ask).font(l.font(Text::Detail, 550.0)).color(l.foreground).wrap().min_w(0.0).shrink()),
            )
            .child(
                Button::new(l, "Keep it").press(|s: &mut State, tx| {
                    crate::ext_manager::stop_removal(s);
                    tx.animated();
                })
                .key(format!("settings-ext-remove-keep-{id}")),
            );
    }
    let folder = !crate::ext_manager::startup_folders_of(s, &id).is_empty();
    let name = i.name.clone();
    f.child(
        Button::new(l, "Remove").small().quiet().danger().icon(&icons::TRASH).press({
            let id = id.clone();
            move |s: &mut State, tx: &mut Tx| {
                crate::ext_manager::remove(s, &id, None);
                tx.animated();
            }
        }).key(format!("settings-ext-remove-{id}")).label(if folder { format!("Remove {name} and stop loading its folder") } else { format!("Remove {name}") }),
    )
}

// ---- Keyboard shortcuts (`chrome://extensions/shortcuts`) ---------------------------------------

/// Keyboard shortcuts: every turned-on extension's commands as Chromium has them, each set by
/// pressing it (Chromium's own rules: ⌘, ⌃ or ⌥ and a letter, digit, arrow or a few named
/// keys), cleared, and made to work only in Lointain or everywhere on the Mac.
pub(super) fn shortcuts_card(s: &State, l: &Look, compact: bool, narrow: bool) -> El {
    let back = Button::new(l, "All extensions").small().icon(&icons::PUZZLE).press(|s: &mut State, tx| {
        s.ext_manager.shortcuts = false;
        s.ext_manager.recording_shortcut = None;
        tx.animated();
    }).key("settings-ext-shortcuts-back");
    let r = s.theme.radius.control;
    // The way back comes before the list, also where it has a line of its own.
    let card = Card::new(l).title("Keyboard shortcuts").padding(card_pad(compact)).gap(12.0);
    let mut card = if narrow { card.child(back) } else { card.action(back) };
    if let Some(e) = &s.ext_bridge.error {
        card = card.child(row().key("settings-ext-error").w_full().min_w(0.0).gap(6.0).child(icon(&icons::ALERT, 13.0).color(l.danger_ink)).child(inline_err_text(l, e)));
    }
    let Some(snap) = &s.ext_bridge.snapshot else {
        let why = if s.engine_live { "Reading your extensions' shortcuts…" } else { "Lointain is still starting. The shortcuts show in a moment." };
        return card.child(text(why).key("settings-ext-status").font(l.small()).color(l.muted_foreground).wrap()).view().key("settings-card-ext-shortcuts");
    };
    let with: Vec<&ExtInfo> = snap.items.iter().filter(|i| i.enabled() && !i.commands.is_empty()).collect();
    if with.is_empty() {
        return card.child(
            text("None of your turned-on extensions offers a keyboard shortcut.")
                .key("settings-ext-shortcuts-empty")
                .font(l.small())
                .color(l.muted_foreground)
                .wrap(),
        ).view().key("settings-card-ext-shortcuts");
    }
    card = card.child(note(l, "A shortcut set to Everywhere works even while Lointain is in the background."));
    for i in with {
        let mut body = Card::new(l).inset(true).padding(0.0).gap(0.0).view()
            .key(format!("settings-ext-shortcuts-{}", i.id))
            .clip_rounded(r)
            .child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .px(if narrow { 10.0 } else { 14.0 })
                    .pt(10.0)
                    .pb(4.0)
                    .gap(8.0)
                    .center_y()
                    .child(text(i.name.clone()).font(l.font(Text::Body, 600.0)).color(l.foreground).truncate().min_w(0.0)),
            );
        for c in &i.commands {
            body = body.child(command_row(s, l, i, c, narrow));
        }
        card = card.child(body);
    }
    card.view().key("settings-card-ext-shortcuts")
}

/// One command: what it does, its keys (or "Press shortcut…" while recording), Edit / Clear /
/// Cancel, and where it works.
fn command_row(s: &State, l: &Look, i: &ExtInfo, c: &ExtCommand, narrow: bool) -> El {
    let key = format!("{}-{}", i.id, c.name.replace(|ch: char| !ch.is_ascii_alphanumeric(), "-"));
    let recording = s.ext_manager.recording_shortcut.as_ref().is_some_and(|(e, n)| *e == i.id && *n == c.name);
    let busy = s.ext_bridge.busy().is_some_and(|op| matches!(op, ExtOp::SetShortcut { id, command, .. } | ExtOp::SetShortcutScope { id, command, .. } if *id == i.id && *command == c.name));
    let accent = l.ring;
    let mut keys = row().key(format!("settings-ext-keys-{key}")).gap(5.0).center_y();
    if recording {
        keys = keys.child(
            row()
                .h(l.tall(26.0))
                .px(11.0)
                .center_y()
                .radius(13.0)
                .fill(l.card)
                .border(1.0, accent)
                .child(text(if narrow { "Press…" } else { "Press shortcut…" }).font(l.font(Text::Note, 550.0)).color(super::view::accent_words(l))),
        );
    } else if c.keybinding.is_empty() {
        keys = keys.child(text("Not set").font(l.small()).color(l.quiet));
    } else {
        keys = keys.child(super::view::shortcut_cap(l, &keybinding_glyphs(&c.keybinding), false).opacity(if busy { 0.5 } else { 1.0 }));
    }
    let (ext, cmd) = (i.id.clone(), c.name.clone());
    let mut actions = row().gap(6.0).center_y();
    if recording {
        if !c.keybinding.is_empty() {
            let (e, n) = (ext.clone(), cmd.clone());
            actions = actions.child(Button::new(l, "Clear").small().press(move |s: &mut State, tx| {
                s.ext_manager.recording_shortcut = None;
                s.ext_request(ExtOp::SetShortcut { id: e.clone(), command: n.clone(), keybinding: String::new() }, None);
                tx.animated();
            }).key(format!("settings-ext-key-clear-{key}")));
        }
        actions = actions.child(Button::new(l, "Cancel").small().press(|s: &mut State, tx| {
            s.ext_manager.recording_shortcut = None;
            tx.animated();
        }).key(format!("settings-ext-key-edit-{key}")));
    } else {
        let (e, n) = (ext.clone(), cmd.clone());
        actions = actions.child(Button::new(l, "Edit").small().press(move |s: &mut State, tx| {
            s.ext_manager.recording_shortcut = Some((e.clone(), n.clone()));
            tx.animated();
        }).key(format!("settings-ext-key-edit-{key}")));
    }
    let title = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(text(c.title()).font(l.font(Text::Detail, 520.0)).color(l.foreground).truncate())
        .child(text(if c.action { "Opens its popup".to_string() } else { c.name.clone() }).font(l.font(Text::Note, 450.0)).color(l.muted_foreground).truncate());
    let mut out = col()
        .key(format!("settings-ext-command-{key}"))
        .w_full()
        .min_w(0.0)
        .px(if narrow { 10.0 } else { 14.0 })
        .py(9.0)
        .gap(6.0)
        .fill(if recording { l.muted } else { Color::TRANSPARENT });
    out = if narrow {
        out.child(title).child(row().w_full().min_w(0.0).gap(6.0).flex_wrap().center_y().child(keys).child(spacer()).child(actions))
    } else {
        out.child(row().w_full().min_w(0.0).gap(10.0).center_y().child(title).child(keys).child(actions))
    };
    // A shortcut with keys can work everywhere on the Mac; the popup's own cannot (Chromium).
    if !c.keybinding.is_empty() && !c.action {
        let r = s.theme.radius.control;
        let mut seg = row().role("radiogroup").label("Where it works").padding(2.0).gap(2.0).radius(r).fill(l.muted).border(1.0, l.border);
        for (global, label) in [(false, "In Lointain"), (true, "Everywhere")] {
            let on = c.global == global;
            let (e, n) = (ext.clone(), cmd.clone());
            let mut b = row()
                .key(format!("settings-ext-scope-{key}-{}", if global { "global" } else { "lointain" }))
                .role("radio")
                .checked(on)
                .focusable(true)
                .label(label)
                .h(l.tall(24.0))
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
                .child(text(label).font(l.font(Text::Note, if on { 600.0 } else { 500.0 })).color(if on { l.foreground } else { l.muted_foreground }));
            if on {
                b = b.fill(l.raised).shade(l.shadow_control);
            } else {
                b = b.hover_fill(l.accent);
            }
            seg = seg.child(b);
        }
        out = out.child(row().w_full().min_w(0.0).gap(8.0).center_y().child(text("Works").font(l.font(Text::Note, 500.0)).color(l.muted_foreground)).child(seg));
    }
    out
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
