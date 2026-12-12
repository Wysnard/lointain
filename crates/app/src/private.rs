//! How private browsing looks: the night frame, the marks in the sidebar, the start screen.
//! The rules (what is kept, what is forgotten) live in `State::open_private`/`end_private` and
//! `Browser::open_private`/`end_private`; this file only draws.
//!
//! `[private] look` in config.toml picks "night" (the default: its own dark frame whatever the
//! theme) or "theme" (the theme's colours with the private marks only). Cut: drop this file,
//! its three calls in view.rs, and `Action::NewPrivate`/`EndPrivate`.

use std::sync::OnceLock;

use lointain_core::theme::Theme;
use rune::{Color, Cursor, El, Transition, col, el, icon, row, spacer, text};

use crate::icons;
use crate::look::{Look, color};
use crate::state::{BarMode, State};

/// The night look: a frame darker than any bundled theme, with a cold violet cast and one
/// lavender accent, so a glance says "private" before any word does.
const NIGHT: &str = r##"
extends = "air"
name = "Private"
appearance = "dark"
spaces = ["#B8A6FF"]

[colors]
frame = "#0B0A10"
tint = 0.06
surface = "#1A1724"
ink = "#ECE8F6"
muted = "#C4BED9"
line = "#B8A6FF1F"
accent = "#B8A6FF"
page = "#12101A"
scrim = "#05040866"
query = "#7BB8FF"
command = "#E5B869"
danger = "#F28BA8"

[borders]
page = { width = 1.0, color = "#B8A6FF40" }
bar = { width = 1.0, color = "#B8A6FF33" }
notice = { width = 1.0, color = "#B8A6FF2E" }
active_tab = { width = 0.0, color = "" }

[shadows]
page = { y = 0.0, blur = 28.0, color = "#7C5CFF29" }
bar = { y = 24.0, blur = 60.0, color = "#000000A6" }
active_tab = { y = 1.0, blur = 4.0, color = "#00000059" }
notice = { y = 0.0, blur = 0.0, color = "#00000000" }
"##;

pub(crate) fn night(base: &Theme) -> Theme {
    static T: OnceLock<Theme> = OnceLock::new();
    let mut t = T.get_or_init(|| lointain_core::theme::parse(NIGHT).expect("the night look parses")).clone();
    // The person's layout, type and motion stay: only the colours go dark.
    t.layout = base.layout.clone();
    t.font = base.font.clone();
    t.motion = base.motion.clone();
    t.radius = base.radius.clone();
    t
}

/// Whether the night look is on (else the theme's own colours).
pub fn is_night(s: &State) -> bool {
    !s.config.private.look.eq_ignore_ascii_case("theme")
}

/// The look of the private space.
pub fn look(s: &State) -> Look {
    if is_night(s) {
        let t = night(&s.theme);
        let space = t.space_color(0).to_string();
        Look::new(&t, &space)
    } else {
        Look::new(&s.theme, s.b.current().color(&s.theme))
    }
}

/// The private mark's colour: the night accent, or a fixed lavender over a theme's colours.
pub fn mark(l: &Look) -> Color {
    if l.t.name == "Private" { l.accent } else { color("#8E74F0") }
}

/// The mark's colour for text and icons: on a light theme's own colours the lavender is too
/// pale to read, so it goes to a deep violet (the fills and edges keep the lavender).
pub fn mark_ink(l: &Look) -> Color {
    if l.t.name != "Private" && !l.dark { color("#4B32B8") } else { mark(l) }
}

/// The frame behind the private space: a faint violet dawn at the top, falling to the night.
pub fn frame(l: &Look) -> El {
    let m = mark(l);
    el().w_full().h_full().gradient(crate::look::mix_oklab(l.frame, m, if l.dark { 0.30 } else { 0.34 }), crate::look::mix_oklab(l.frame, m, 0.04))
}

/// The page card's edge in private browsing: a violet hairline you see from across the room.
pub fn page_edge(l: &Look) -> (f32, Color) {
    (1.5, mark(l).alpha(0.6))
}

/// And its glow, the same violet, soft.
pub fn page_glow(l: &Look) -> (f32, f32, Color) {
    (0.0, 30.0, mark(l).alpha(if l.dark { 0.30 } else { 0.22 }))
}

/// The sidebar's title in the private space: the mask, PRIVATE, and the way out.
pub fn title(s: &State, l: &Look) -> El {
    let sp = s.b.current();
    let n = sp.pinned.len() + sp.tabs.iter().filter(|&&id| !crate::extensions::is_tile_owned_tab(s, id)).count();
    let m = mark(l);
    row()
        .key("private-title")
        .w_full()
        .h(34.0)
        .pl(10.0)
        .pr(5.0)
        .gap(7.0)
        .center_y()
        .radius(s.theme.radius.control + 2.0)
        .fill(m.alpha(0.13))
        .border(1.0, m.alpha(0.22))
        .child(icon(&icons::MASK, 15.0).color(mark_ink(l)))
        .child(text("PRIVATE").font(l.label()).color(mark_ink(l)))
        .child(text(match n { 0 => String::new(), 1 => "· 1 tab".into(), _ => format!("· {n} tabs") }).font(l.small()).color(l.ink.alpha(0.7)))
        .child(spacer())
        .child(end_button(s, l))
}

/// How long End waits for its second click, with several tabs open.
const ARMED: std::time::Duration = std::time::Duration::from_secs(3);

/// "End" / "End private browsing": closes every private page and forgets them. With more than
/// one tab, the first click asks ("Close 3?") and a second within three seconds ends it.
fn end_button(s: &State, l: &Look) -> El {
    let hint = s.keymap.hint("private.end");
    let sp = s.b.current();
    let n = sp.pinned.len() + sp.tabs.iter().filter(|&&id| !crate::extensions::is_tile_owned_tab(s, id)).count();
    let armed = s.end_armed.is_some_and(|t| t.elapsed() < ARMED);
    // Short either way, so it fits the PRIVATE pill at any tab count.
    let label = if armed { format!("Close {}?", if n > 9 { "all".to_string() } else { n.to_string() }) } else { "End".to_string() };
    let ink = mark_ink(l);
    row()
        .key("private-end")
        .role("button")
        .label("End private browsing")
        .h(24.0)
        .px(9.0)
        .gap(5.0)
        .center_y()
        .radius(12.0)
        .border(1.0, mark(l).alpha(if armed { 0.9 } else { 0.45 }))
        .fill(mark(l).alpha(if armed { 0.22 } else { 0.0 }))
        .hover_fill(mark(l).alpha(0.16))
        .cursor(Cursor::Pointer)
        .on_press_tx(move |s: &mut State, tx| {
            let n = s.b.current().pinned.len() + s.b.current().tabs.len();
            if n > 1 && !s.end_armed.is_some_and(|t| t.elapsed() < ARMED) {
                s.end_armed = Some(std::time::Instant::now());
                tx.wake_after(ARMED);
                tx.animated();
            } else {
                s.run(lointain_core::commands::Action::EndPrivate, tx)
            }
        })
        .child(icon(&icons::CLOSE, 11.0).color(ink))
        .child(text(label).font(l.font(11.5, 650.0)).color(ink))
        .child(if hint.is_empty() { el() } else { text(hint).font(l.font(11.0, 600.0)).color(l.muted) })
}

/// The private space's dot in the spaces bar: the mask itself.
pub fn dot(l: &Look, current: bool) -> El {
    let m = mark(l);
    let r = row().size(18.0, 18.0).center().radius(9.0);
    // Away from it, the session is still open: a filled disc and a ring say so.
    if current { r.fill(m.alpha(0.22)).child(icon(&icons::MASK, 13.0).color(m)) } else { r.fill(m.alpha(if l.dark { 0.16 } else { 0.30 })).border(1.4, mark_ink(l).alpha(0.8)).child(icon(&icons::MASK, 12.0).color(mark_ink(l))) }
}

/// The private space with no page: what it is, what it keeps (nothing), where to go.
pub fn start(s: &State, l: &Look, card: El) -> El {
    let m = mark(l);
    let badge = row()
        .key("private-badge")
        .transition(Transition::scale(0.82).combined(Transition::opacity()))
        .size(76.0, 76.0)
        .center()
        .radius(38.0)
        .fill(m.alpha(0.12))
        .border(1.0, m.alpha(0.35))
        .shadow(0.0, 40.0, m.alpha(0.28))
        .child(icon(&icons::MASK, 38.0).color(mark_ink(l)));
    let hint = row()
        .key("private-go")
        .gap(10.0)
        .center_y()
        .px(16.0)
        .h(44.0)
        .radius(s.theme.radius.control + 4.0)
        .fill(l.wash(0.06))
        .border(1.0, m.alpha(0.25))
        .hover_fill(l.wash(0.10))
        .cursor(Cursor::Pointer)
        .on_press_tx(|s: &mut State, tx| s.open_bar(BarMode::NewTab, tx))
        .child(icon(&icons::SEARCH, 17.0).color(l.muted))
        .child(text("Go anywhere, privately").font(l.body()).color(l.muted))
        .child(el().w(40.0))
        .child(crate::view::chord(l, &s.keymap.hint("bar.open")));
    let fact = |label: &'static str| {
        row()
            .h(28.0)
            .px(11.0)
            .gap(6.0)
            .center_y()
            .radius(14.0)
            .fill(l.wash(0.05))
            .child(icon(&icons::CHECK, 13.0).color(mark_ink(l)))
            .child(text(label).font(l.small()).color(l.ink.alpha(0.82)))
    };
    // Wraps to two rows in a small window rather than running off the card.
    let facts = row().gap(8.0).flex_wrap().justify_center().max_w(330.0).child(fact("No history")).child(fact("No saved tabs")).child(fact("Separate sign-ins")).child(fact("Gone when you end it"));
    card.items_center()
        .justify_center()
        .gap(20.0)
        .child(badge)
        .child(
            col()
                .items_center()
                .gap(8.0)
                .child(text("Private").font(l.font(34.0, 300.0).tracking(-0.6)).color(l.ink))
                .child(
                    text("Nothing you do here is kept. Sign-ins last until you end private browsing.")
                        .font(l.body())
                        .color(l.muted)
                        .wrap()
                        .align(rune::Align::Center)
                        .max_w(360.0),
                ),
        )
        .child(facts)
        .child(hint)
        .child(
            col().items_center().child(
                text("Sites, your network and your employer can still see you. Downloads you save stay on disk.").font(l.small()).color(l.muted).wrap().align(rune::Align::Center).max_w(360.0),
            ),
        )
}

/// With the sidebar hidden, the top strip still says where you are and how to leave: the
/// mask, PRIVATE, the tab count and End.
pub fn strip_badge(s: &State, l: &Look) -> El {
    let m = mark(l);
    let sp = s.b.current();
    let n = sp.pinned.len() + sp.tabs.iter().filter(|&&id| !crate::extensions::is_tile_owned_tab(s, id)).count();
    row()
        .key("private-strip")
        .ml(8.0)
        .mr(10.0)
        .h(28.0)
        .pl(9.0)
        .pr(3.0)
        .gap(7.0)
        .center_y()
        .radius(14.0)
        .fill(m.alpha(0.14))
        .border(1.0, m.alpha(0.25))
        .child(icon(&icons::MASK, 14.0).color(mark_ink(l)))
        .child(text("PRIVATE").font(l.label()).color(mark_ink(l)))
        .child(text(match n { 0 => String::new(), 1 => "· 1 tab".into(), _ => format!("· {n} tabs") }).font(l.small()).color(l.ink.alpha(0.7)))
        .child(end_button(s, l))
}

/// Outside the private space while a session is still open (sidebar hidden): a small pill in
/// the top strip says so and goes back to it.
pub fn away_badge(s: &State, l: &Look) -> El {
    let Some(p) = s.b.private_space().and_then(|p| s.b.space(p)) else { return el() };
    let n = p.pinned.len() + p.tabs.len();
    let m = color("#8E74F0");
    row()
        .key("private-away")
        .role("button")
        .label("Back to private browsing")
        .ml(8.0)
        .mr(10.0)
        .h(26.0)
        .px(9.0)
        .gap(6.0)
        .center_y()
        .radius(13.0)
        .fill(m.alpha(0.14))
        .border(1.0, m.alpha(0.4))
        .hover_fill(m.alpha(0.24))
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State| s.open_private())
        .child(icon(&icons::MASK, 13.0).color(if l.dark { m } else { color("#4B32B8") }))
        .child(text(match n { 0 => "Private".to_string(), 1 => "Private · 1 tab".into(), _ => format!("Private · {n} tabs") }).font(l.font(11.5, 650.0)).color(l.ink.alpha(0.8)))
}

/// The ending's own notice, in place of the plain one: the mask, "Private browsing ended",
/// and what went ("3 pages closed, nothing kept"). `None` for any other message.
pub fn ended_notice(s: &State, l: &Look, msg: &str) -> Option<El> {
    let rest = msg.strip_prefix("Private browsing ended")?;
    let detail = rest.trim_start_matches([':', '.', ' ']);
    let detail = if detail.is_empty() { "Nothing kept".to_string() } else { upper_first(detail) };
    let m = mark(l);
    Some(
        row()
            .key("notice")
            .role("status")
            .label(msg.to_string())
            .w_full()
            .padding(10.0)
            .gap(10.0)
            .center_y()
            .radius(s.theme.radius.control + 2.0)
            .fill(l.surface)
            .border(1.0, m.alpha(0.45))
            .shadow(0.0, 24.0, m.alpha(0.22))
            .transition(Transition::offset(0.0, 8.0).combined(Transition::opacity()))
            .child(row().size(30.0, 30.0).center().radius(15.0).fill(m.alpha(0.16)).child(icon(&icons::MASK, 16.0).color(m)))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(text("Private browsing ended").font(l.font(l.size - 0.5, 650.0)).color(l.ink))
                    .child(text(detail).font(l.small()).color(l.muted).wrap_anywhere().w_full()),
            ),
    )
}

fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The ending's notice in the top strip, when the sidebar is hidden: the mask in its disc and
/// the same words, on one line.
pub fn ended_strip(l: &Look, msg: &str) -> Option<El> {
    let rest = msg.strip_prefix("Private browsing ended")?;
    let detail = rest.trim_start_matches([':', '.', ' ']);
    let m = mark(l);
    Some(
        row()
            .key("notice-strip")
            .h(28.0)
            .pl(4.0)
            .pr(12.0)
            .gap(8.0)
            .center_y()
            .radius(14.0)
            .fill(l.surface)
            .border(1.0, m.alpha(0.45))
            .transition(Transition::offset(0.0, -6.0).combined(Transition::opacity()))
            .child(row().size(20.0, 20.0).center().radius(10.0).fill(m.alpha(0.18)).child(icon(&icons::MASK, 12.0).color(m)))
            .child(text("Private browsing ended").font(l.font(l.size - 1.0, 650.0)).color(l.ink))
            .child(if detail.is_empty() { el() } else { text(format!("· {detail}")).font(l.small()).color(l.muted) }),
    )
}
