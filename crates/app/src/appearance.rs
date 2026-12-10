//! Lointain's only appearance choices: each space's colour and how much of the desktop shows
//! through the window frame. They are reached from the palette button's panel at the foot of the
//! sidebar (`view::appearance_panel`) and from the command bar ("Colour: Green",
//! "Colour: #A1B2C3" when a colour is typed, "Transparency: High").
//!
//! A space's colour is kept with the session (`Space::color`, `Space::hue`); the transparency in
//! config.toml (`transparency = "…"`), rewritten in place so every other line stays.

use std::path::Path;

use lointain_core::SpaceColor;
use lointain_core::commands::ModCommand;
use lointain_core::config::TRANSPARENCY;
use rune::{Cursor, El, TextEdit, Transition, Tx, col, row, spacer, text};

use crate::look::{Edges, Look, color};
use crate::state::{BarMode, State};

/// The palette's names, in the order of Air's `spaces`.
pub const SWATCHES: [&str; 6] = ["Blue", "Pink", "Green", "Sand", "Lilac", "Stone"];

const COLOUR: &str = "look:colour:";
const OWN: &str = "look:own:";
const HINT: &str = "look:hint";
const GLASS: &str = "look:glass:";

/// The bar's rows: a colour for this space (not in private browsing, which has its own look),
/// one for a colour typed in the bar, and the transparency levels.
pub fn commands(s: &State) -> Vec<ModCommand> {
    let mut out = vec![];
    if !s.b.in_private() {
        let q = &s.bar.query.text;
        if let Some(hex) = typed_colour(q) {
            out.push(ModCommand { id: format!("{OWN}{hex}"), title: format!("Colour: {hex}"), keywords: format!("colour color custom {hex} {}", hex.trim_start_matches('#')) });
        } else if q.contains('#') {
            // The user clicked `#` or started typing a hex code: guide them instead of offering
            // an unrelated palette swatch at row 0 that a reflexive Enter would apply.
            out.push(ModCommand { id: HINT.into(), title: "Colour: #rrggbb".into(), keywords: format!("colour color hex custom {q}") });
        } else {
            for (i, name) in SWATCHES.iter().enumerate() {
                out.push(ModCommand { id: format!("{COLOUR}{i}"), title: format!("Colour: {name}"), keywords: "colour color space palette appearance".into() });
            }
        }
    }
    for (name, _) in TRANSPARENCY {
        out.push(ModCommand { id: format!("{GLASS}{name}"), title: format!("Transparency: {}", title(name)), keywords: "transparency transparent glass blur see through appearance".into() });
    }
    out
}

/// The colour for a bar `Colour: …` row, so the bar can show a live swatch in its icon tile.
pub fn swatch_color(s: &State, id: &str) -> Option<rune::Color> {
    if let Some(i) = id.strip_prefix(COLOUR).and_then(|i| i.parse::<usize>().ok()) {
        return Some(color(s.theme.space_color(i)));
    }
    id.strip_prefix(OWN).filter(|h| lointain_core::theme::parse_hex(h).is_some()).map(color)
}

/// True when `id` is a `Transparency: …` bar row or the hex-colour typing hint.
pub fn is_transparency(id: &str) -> bool {
    id.starts_with(GLASS) || id == HINT
}

/// True when `id` is the non-destructive hex-colour prompt shown while typing `colour #…`.
pub fn is_hint(id: &str) -> bool {
    id == HINT
}

/// True when `id` names the current space's colour or the current transparency level.
pub fn is_active(s: &State, id: &str) -> bool {
    if let Some(i) = id.strip_prefix(COLOUR).and_then(|i| i.parse::<usize>().ok()) {
        let sp = s.b.current();
        return sp.color.is_none() && sp.hue % SWATCHES.len() == i;
    }
    if let Some(hex) = id.strip_prefix(OWN) {
        return s.b.current().color.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(hex));
    }
    if let Some(level) = id.strip_prefix(GLASS) {
        return s.config.transparency.eq_ignore_ascii_case(level);
    }
    false
}

/// Runs `id` when it is an appearance row. False for anything else.
pub fn run(s: &mut State, id: &str) -> bool {
    if let Some(i) = id.strip_prefix(COLOUR).and_then(|i| i.parse().ok()) {
        set_colour(s, SpaceColor::Palette(i));
    } else if let Some(hex) = id.strip_prefix(OWN) {
        set_colour(s, SpaceColor::Own(hex.into()));
    } else if id == HINT {
        // Non-destructive hint row: pressing Enter before finishing a hex code leaves the space's colour alone.
        s.notify("Type 3 or 6 hex digits after #, e.g. colour #F2A65A");
    } else if let Some(level) = id.strip_prefix(GLASS) {
        set_transparency(s, level);
    } else {
        return false;
    }
    true
}

/// Gives the space on screen `c` and keeps it with the session.
pub fn set_colour(s: &mut State, c: SpaceColor) {
    let space = s.b.active_space;
    match s.b.set_color(space, c) {
        Ok(()) => s.dirty = true,
        Err(_) => s.warn("That is not a colour: write it as #rgb or #rrggbb"),
    }
}

/// Sets how see-through the frame is, now and in config.toml.
pub fn set_transparency(s: &mut State, level: &str) {
    s.config.transparency = level.to_string();
    if !s.appearance_open {
        s.notify(format!("Transparency: {}", title(level)));
    }
    if let Err(e) = remember(&s.dir.join("config.toml"), "transparency", level) {
        s.warn(format!("Transparency applied, not saved: {e}"));
    }
}

/// The panel over the spaces row while the palette button is on: the space's colour (the
/// palette, and "#" to type one in the bar) and the four transparency levels.
pub fn panel(s: &State, l: &Look) -> Option<El> {
    if !s.appearance_open {
        return None;
    }
    let r = s.theme.radius.control;
    let heading = |t: &str| text(t.to_string()).font(l.label()).color(l.muted);
    let mut c = col()
        .key("appearance")
        .role("dialog")
        .label("Appearance")
        .w_full()
        .px(11.0)
        .py(9.0)
        .gap(9.0)
        .radius(r + 4.0)
        .fill(l.surface)
        .edge(l.border_notice)
        .shade(l.shadow_page)
        .transition(Transition::offset(0.0, 6.0).combined(Transition::opacity()));
    if !s.b.in_private() {
        let sp = s.b.current();
        let active_name = sp.color.clone().unwrap_or_else(|| SWATCHES[sp.hue % SWATCHES.len()].to_string());
        let mut swatches = row().key("swatches").w_full().gap(7.0).center_y();
        for (i, name) in SWATCHES.iter().enumerate() {
            let c = color(s.theme.space_color(i));
            let on = sp.color.is_none() && sp.hue % SWATCHES.len() == i;
            let ring = crate::look::mix_oklab(c, l.ink, 0.48);
            swatches = swatches.child(swatch(l, format!("swatch-{i}"), name, c, (1.0, l.line), ring, on, None, move |s, _tx| set_colour(s, SpaceColor::Palette(i))));
        }
        let own = sp.color.as_deref().map(color);
        let mark_color = own.map(|c| if c.luminance() > 0.45 { color("#121016") } else { rune::Color::WHITE }).unwrap_or(l.muted);
        let own_fill = own.unwrap_or_else(|| l.wash(0.055));
        let own_edge = if own.is_some() { (1.0, l.line) } else { (1.0, l.ink.alpha(0.18)) };
        let own_ring = own.map(|c| crate::look::mix_oklab(c, l.ink, 0.48)).unwrap_or_else(|| l.ink.alpha(0.55));
        swatches = swatches.child(swatch(l, "swatch-own".into(), "Your own colour", own_fill, own_edge, own_ring, own.is_some(), Some(("#", mark_color)), |s, tx| {
            s.appearance_open = false;
            s.open_bar(BarMode::NewTab, tx);
            s.bar.query = TextEdit::new("colour #");
        }));
        let colour_head = row().w_full().center_y().child(heading("COLOUR")).child(spacer()).child(text(active_name).font(l.small()).color(l.muted));
        c = c.child(col().w_full().gap(5.0).child(colour_head).child(swatches));
    }
    let solid_private = s.b.in_private() && crate::private::is_night(s);
    let mut levels = row().key("levels").w_full().padding(2.0).gap(2.0).radius(r).fill(l.wash(0.06));
    for (name, _) in TRANSPARENCY {
        let on = s.config.transparency.eq_ignore_ascii_case(name);
        let mut b = row()
            .key(format!("glass-{name}"))
            .role("button")
            .label(format!("Transparency {}", title(name)))
            .grow(1.0)
            .h(24.0)
            .center()
            .radius(r - 2.0)
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State| set_transparency(s, name))
            .child(text(title(name)).font(l.font(11.5, if on { 650.0 } else { 500.0 })).color(if on { l.ink } else { l.muted }));
        if on {
            b = b.fill(if l.dark { l.ink.alpha(0.15) } else { l.surface }).shade(l.shadow_tab);
        } else {
            b = b.hover_fill(l.wash(0.06));
        }
        levels = levels.child(b);
    }
    if solid_private {
        levels = levels.opacity(0.80);
    }
    let glass_head = row().w_full().center_y().child(heading("TRANSPARENCY"));
    let mut glass_group = col().w_full().gap(5.0).child(glass_head).child(levels);
    if solid_private {
        glass_group = glass_group.child(text("Private browsing stays solid; applies to normal spaces.").font(l.font(10.5, 450.0)).color(l.muted).wrap());
    }
    Some(c.child(glass_group))
}

/// One round swatch: filled with its colour, ringed in a deeper shade of it when selected.
#[allow(clippy::too_many_arguments)]
fn swatch(l: &Look, key: String, label: &str, c: rune::Color, dot_edge: (f32, rune::Color), ring: rune::Color, on: bool, mark: Option<(&str, rune::Color)>, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let mut dot = row().size(18.0, 18.0).radius(9.0).center().fill(c).edge(dot_edge);
    if let Some((m, mc)) = mark {
        dot = dot.child(text(m.to_string()).font(l.font(11.0, 650.0)).color(mc));
    }
    row()
        .key(key)
        .role("button")
        .label(label.to_string())
        .size(24.0, 24.0)
        .center()
        .radius(12.0)
        .cursor(Cursor::Pointer)
        .edge(if on { (1.5, ring) } else { (1.5, ring.alpha(0.0)) })
        .hover_fill(l.wash(0.06))
        .on_press_tx(f)
        .child(dot)
}

/// "#a1b2c3" or "#abc" anywhere in what was typed, as "#A1B2C3".
fn typed_colour(query: &str) -> Option<String> {
    query
        .split_whitespace()
        .find(|w| w.starts_with('#') && matches!(w.len(), 4 | 7) && lointain_core::theme::parse_hex(w).is_some())
        .map(|w| w.to_ascii_uppercase())
}

/// "medium" → "Medium".
pub fn title(level: &str) -> String {
    let mut c = level.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// Rewrites the top-level `key = …` line of config.toml, keeping every other line and comment as
/// it is; adds the line at the top when there is none.
pub fn remember(path: &Path, key: &str, value: &str) -> std::io::Result<()> {
    let src = std::fs::read_to_string(path).unwrap_or_default();
    let line = format!("{key} = \"{value}\"");
    let mut done = false;
    let mut in_table = false;
    let mut out: Vec<String> = Vec::new();
    for l in src.lines() {
        let t = l.trim_start();
        if t.starts_with('[') {
            in_table = true;
        }
        let is_key = !in_table && t.starts_with(key) && t[key.len()..].trim_start().starts_with('=');
        if is_key && !done {
            out.push(line.clone());
            done = true;
        } else {
            out.push(l.to_string());
        }
    }
    if !done {
        out.insert(0, line);
    }
    let mut text = out.join("\n");
    text.push('\n');
    if text == src {
        return Ok(());
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(src: &str, value: &str) -> String {
        let dir = std::env::temp_dir().join(format!("lointain-look-{}-{value}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.toml");
        std::fs::write(&p, src).unwrap();
        remember(&p, "transparency", value).unwrap();
        let out = std::fs::read_to_string(&p).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        out
    }

    #[test]
    fn replaces_only_the_top_level_line() {
        let src = "# my settings\ntransparency = \"low\" # a little\nhome = \"\"\n\n[search]\ntransparency = \"not this one\"\n";
        let out = roundtrip(src, "high");
        assert_eq!(out, "# my settings\ntransparency = \"high\"\nhome = \"\"\n\n[search]\ntransparency = \"not this one\"\n");
        assert_eq!(lointain_core::config::Config::parse(&out).unwrap().glass(), 0.65);

        // Even when no top-level line exists yet, a same-named key inside a [table] is untouched.
        let nested = "home = \"\"\n\n[search]\ntransparency = \"not this one\"\n";
        let out2 = roundtrip(nested, "high");
        assert_eq!(out2, "transparency = \"high\"\nhome = \"\"\n\n[search]\ntransparency = \"not this one\"\n");
    }

    #[test]
    fn adds_the_line_when_missing() {
        assert!(roundtrip("home = \"\"\n", "none").starts_with("transparency = \"none\"\n"));
    }

    #[test]
    fn the_shipped_config_keeps_its_comments() {
        let out = roundtrip(lointain_core::config::DEFAULT_FILE, "low");
        assert_eq!(lointain_core::config::Config::parse(&out).unwrap().transparency, "low");
        assert_eq!(out.lines().count(), lointain_core::config::DEFAULT_FILE.lines().count());
    }

    #[test]
    fn every_swatch_has_a_name_and_a_colour_is_read_from_what_was_typed() {
        assert_eq!(SWATCHES.len(), lointain_core::theme::Theme::default_theme().spaces.len());
        assert_eq!(typed_colour("colour #a1b2c3"), Some("#A1B2C3".into()));
        assert_eq!(typed_colour("#abc"), Some("#ABC".into()));
        assert_eq!(typed_colour("colour #a1b2"), None);
        assert_eq!(typed_colour("colour green"), None);
    }

    #[test]
    fn private_omits_colours_and_stays_solid_while_normal_follows_config() {
        let mut s = State::demo();
        for (name, g) in TRANSPARENCY {
            s.config.transparency = name.into();
            assert_eq!(s.glass(), g);
        }
        s.config.transparency = "high".into();
        s.b.open_private("Private");
        assert_eq!(s.glass(), 0.0, "private night look stays solid");
        let cmds = commands(&s);
        assert!(cmds.iter().all(|c| c.id.starts_with(GLASS)), "no space colour commands in private: {cmds:?}");
        assert_eq!(cmds.len(), TRANSPARENCY.len());
    }

    #[test]
    fn hex_prompt_is_non_destructive_and_valid_hex_activates() {
        let mut s = State::demo();
        set_colour(&mut s, SpaceColor::Palette(3));
        assert!(is_active(&s, "look:colour:3"));
        assert!(!is_active(&s, "look:colour:0"));

        s.bar.query = TextEdit::new("colour #");
        let cmds = commands(&s);
        assert!(cmds.iter().any(|c| c.id == HINT), "incomplete hex shows hint: {cmds:?}");
        assert!(cmds.iter().all(|c| !c.id.starts_with(COLOUR)), "incomplete hex hides swatches: {cmds:?}");
        assert!(run(&mut s, HINT));
        assert_eq!(s.b.current().hue, 3, "running hint leaves hue untouched");
        assert_eq!(s.b.current().color, None);

        s.bar.query = TextEdit::new("colour #f2a65a");
        let cmds = commands(&s);
        assert!(cmds.iter().any(|c| c.id == "look:own:#F2A65A"));
        assert!(run(&mut s, "look:own:#F2A65A"));
        assert_eq!(s.b.current().color.as_deref(), Some("#F2A65A"));
        assert!(is_active(&s, "look:own:#F2A65A"));
        assert!(!is_active(&s, "look:colour:3"));
    }

    #[test]
    fn panel_never_overflows_sidebar_across_modes_and_min_size() {
        use rune::{Env, Runtime};
        for size in [(1320.0, 860.0), (720.0, 480.0)] {
            for mode in ["palette", "own", "private"] {
                let mut s = State::demo();
                s.appearance_open = true;
                match mode {
                    "own" => s.b.set_color(s.b.active_space, SpaceColor::Own("#1B2A4A".into())).unwrap(),
                    "private" => {
                        s.b.open_private("Private");
                    }
                    _ => {}
                }
                let mut rt = Runtime::new(s, crate::view::view, size, Env::new(true, 1.0));
                rt.frame(0.0);
                rt.frame(1.0);
                let elems = rt.elements();
                let sidebar = elems.iter().find(|e| e.path.ends_with("/sidebar") && !e.exiting).expect("sidebar").rect;
                let panel = elems.iter().find(|e| e.path.ends_with("/appearance") && !e.exiting).expect("panel").rect;
                assert!(panel[0] >= sidebar[0] - 0.5 && panel[0] + panel[2] <= sidebar[0] + sidebar[2] + 0.5, "{mode} {size:?}: panel {panel:?} overflows sidebar {sidebar:?}");
                for el in elems.iter().filter(|e| e.path.contains("/appearance/") && !e.exiting) {
                    assert!(
                        el.rect[0] >= panel[0] - 0.5 && el.rect[0] + el.rect[2] <= panel[0] + panel[2] + 0.5,
                        "{mode} {size:?}: {} {:?} overflows panel {:?}",
                        el.path,
                        el.rect,
                        panel
                    );
                }
            }
        }
    }
}
