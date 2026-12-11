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
use rune::{Cursor, El, TextEdit, Transition, Tx, col, row, text};

use crate::look::{Edges, Look, color};
use crate::state::{BarMode, State};

/// The palette's names, in the order of Air's `spaces`.
pub const SWATCHES: [&str; 6] = ["Blue", "Pink", "Green", "Sand", "Lilac", "Stone"];

const COLOUR: &str = "look:colour:";
const OWN: &str = "look:own:";
const HINT: &str = "look:hint";
const GLASS: &str = "look:glass:";

/// The bar's rows: a colour for this space (not in private browsing, which has its own look),
/// one for a colour typed in the bar, and the transparency levels. Only offered when the query
/// asks for colour or transparency, so everyday searches ("green", "medium", "#c0ffee") stay
/// searches.
pub fn commands(s: &State) -> Vec<ModCommand> {
    let mut out = vec![];
    let q = &s.bar.query.text;
    if !s.b.in_private() && asks_colour(q) {
        if let Some(hex) = typed_colour(q) {
            out.push(ModCommand { id: format!("{OWN}{hex}"), title: format!("Colour: {hex}"), keywords: format!("colour color custom {hex} {}", hex.trim_start_matches('#')) });
        } else if has_hash_token(q) {
            // The user clicked `#` or started typing a hex code: guide them instead of offering
            // an unrelated palette swatch at row 0 that a reflexive Enter would apply.
            out.push(ModCommand { id: HINT.into(), title: "Colour: #rrggbb".into(), keywords: format!("colour color hex custom {q}") });
        } else {
            for (i, name) in SWATCHES.iter().enumerate() {
                out.push(ModCommand { id: format!("{COLOUR}{i}"), title: format!("Colour: {name}"), keywords: "colour color space palette appearance".into() });
            }
        }
    }
    if asks_transparency(q) {
        for (name, _) in TRANSPARENCY {
            out.push(ModCommand { id: format!("{GLASS}{name}"), title: format!("Transparency: {}", title(name)), keywords: "transparency transparent translucent opacity appearance".into() });
        }
    }
    out
}

/// True when the query names colour/palette (not "colour and transparency"), so everyday words
/// like "green" or "#c0ffee" remain web searches and "colour and" does not match "Colour: Sand".
fn asks_colour(query: &str) -> bool {
    if query.split_whitespace().any(|w| w.eq_ignore_ascii_case("and")) {
        return false;
    }
    query.split_whitespace().any(|w| {
        let w = w.to_ascii_lowercase();
        matches!(w.as_str(), "colour" | "colours" | "color" | "colors" | "palette")
            || (w.len() >= 4 && ("colour".starts_with(&w) || "color".starts_with(&w) || "palette".starts_with(&w)))
    })
}

/// True when the query names transparency/opacity, so words like "low", "medium" or "high"
/// remain web searches and typing "appearance" opens the panel cleanly without dropping levels.
fn asks_transparency(query: &str) -> bool {
    query.split_whitespace().any(|w| {
        let w = w.to_ascii_lowercase();
        matches!(w.as_str(), "transparency" | "transparent" | "translucent" | "opacity")
            || (w.len() >= 6 && ("transparency".starts_with(&w) || "transparent".starts_with(&w) || "translucent".starts_with(&w)))
            || (w.len() >= 4 && "opacity".starts_with(&w))
    })
}

/// True when the query has a standalone `#…` token (as after clicking `#`), not `c#` or `#top`
/// inside a URL.
fn has_hash_token(query: &str) -> bool {
    query.split_whitespace().any(|w| w.starts_with('#'))
}

/// Panel order for equal-scoring `Colour: …` and `Transparency: …` rows in the bar
/// (Blue, Pink, Green, Sand, Lilac, Stone; None, Low, Medium, High) instead of A–Z.
pub fn order_key(id: &str) -> Option<(u8, usize)> {
    if let Some(i) = id.strip_prefix(COLOUR).and_then(|i| i.parse::<usize>().ok()) {
        return Some((0, i));
    }
    if let Some(level) = id.strip_prefix(GLASS)
        && let Some(i) = TRANSPARENCY.iter().position(|(n, _)| *n == level)
    {
        return Some((1, i));
    }
    None
}

/// The colour for a bar `Colour: …` row, so the bar can show a live swatch in its icon tile.
pub fn swatch_color(s: &State, id: &str) -> Option<rune::Color> {
    if let Some(i) = id.strip_prefix(COLOUR).and_then(|i| i.parse::<usize>().ok()) {
        return Some(color(s.theme.space_color(i)));
    }
    id.strip_prefix(OWN).filter(|h| lointain_core::theme::parse_hex(h).is_some()).map(color)
}

/// True when `id` is any appearance row in the command bar.
pub fn is_row(id: &str) -> bool {
    id.starts_with(COLOUR) || id.starts_with(OWN) || id.starts_with(GLASS) || id == HINT
}

/// The transparency amount (`0.0..=0.65`) when `id` is a `Transparency: …` bar row.
pub fn glass_level(id: &str) -> Option<f32> {
    let level = id.strip_prefix(GLASS)?;
    TRANSPARENCY.iter().find(|(n, _)| *n == level).map(|(_, g)| *g)
}

/// Plain scope subtitle for a bar appearance row ("This space" vs "All spaces").
pub fn subtitle_for(id: &str) -> Option<&'static str> {
    if id.starts_with(COLOUR) || id.starts_with(OWN) {
        Some("This space")
    } else if id.starts_with(GLASS) {
        Some("All spaces")
    } else {
        None
    }
}

/// Live preview of the space colour highlighted in the command bar (or typed as `colour #hex`),
/// reverting automatically when the bar closes without committing.
pub fn preview_colour(s: &State) -> Option<String> {
    if !s.bar.open || s.b.in_private() {
        return None;
    }
    if matches!(s.bar.scope, Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Appearance))) {
        let items = s.scope_items();
        let item = items.get(s.bar.sel.min(items.len().saturating_sub(1)))?;
        let lointain_core::scope::FollowupTarget::Mod(id) = &item.target else { return None };
        if let Some(i) = id.strip_prefix(COLOUR).and_then(|i| i.parse::<usize>().ok()) {
            return Some(s.theme.space_color(i).to_string());
        }
        return id.strip_prefix(OWN).filter(|h| lointain_core::theme::parse_hex(h).is_some()).map(str::to_string);
    }
    if !asks_colour(&s.bar.query.text) {
        return None;
    }
    let items = s.results();
    let item = items.get(s.bar.sel.min(items.len().saturating_sub(1)))?;
    let lointain_core::commands::Target::Mod(id) = &item.target else { return None };
    if let Some(i) = id.strip_prefix(COLOUR).and_then(|i| i.parse::<usize>().ok()) {
        return Some(s.theme.space_color(i).to_string());
    }
    id.strip_prefix(OWN).filter(|h| lointain_core::theme::parse_hex(h).is_some()).map(str::to_string)
}

/// Live preview of the transparency level highlighted in the command bar.
pub fn preview_glass(s: &State) -> Option<f32> {
    if !s.bar.open || (s.b.in_private() && crate::private::is_night(s)) {
        return None;
    }
    if matches!(s.bar.scope, Some(lointain_core::scope::BarScope::Command(lointain_core::scope::CommandScope::Appearance))) {
        let items = s.scope_items();
        let item = items.get(s.bar.sel.min(items.len().saturating_sub(1)))?;
        let lointain_core::scope::FollowupTarget::Mod(id) = &item.target else { return None };
        return glass_level(id);
    }
    if !asks_transparency(&s.bar.query.text) {
        return None;
    }
    let items = s.results();
    let item = items.get(s.bar.sel.min(items.len().saturating_sub(1)))?;
    let lointain_core::commands::Target::Mod(id) = &item.target else { return None };
    glass_level(id)
}

/// Follow-up rows shown inside the `Colour & transparency` Tab scope: palette swatches (or a
/// typed `#hex` colour) plus all four transparency levels, filtered by the follow-up input.
pub fn scope_items(s: &State) -> Vec<lointain_core::scope::FollowupItem> {
    use lointain_core::commands::Kind;
    use lointain_core::scope::{FollowupItem, FollowupTarget, filter_followups};

    let q = s.bar.query.text.trim();
    let mut rows = Vec::new();
    if !s.b.in_private() {
        if let Some(hex) = typed_colour(q) {
            rows.push(FollowupItem {
                kind: Kind::Command,
                title: format!("Colour: {hex}"),
                subtitle: "This space · custom hex colour".into(),
                action_label: "Apply",
                target: FollowupTarget::Mod(format!("{OWN}{hex}")),
                badge: Some("Hex"),
                group: Some("THIS SPACE"),
                danger: false,
            });
            return rows;
        } else if has_hash_token(q) {
            rows.push(FollowupItem {
                kind: Kind::Command,
                title: "Colour: #rrggbb".into(),
                subtitle: "Type 3 or 6 hex digits, e.g. #F2A65A".into(),
                action_label: "Keep typing",
                target: FollowupTarget::Mod(HINT.into()),
                badge: Some("Hex"),
                group: Some("THIS SPACE"),
                danger: false,
            });
            return rows;
        } else {
            for (i, name) in SWATCHES.iter().enumerate() {
                rows.push(FollowupItem {
                    kind: Kind::Command,
                    title: format!("Colour: {name}"),
                    subtitle: "This space".into(),
                    action_label: "Apply",
                    target: FollowupTarget::Mod(format!("{COLOUR}{i}")),
                    badge: Some("Colour"),
                    group: Some("SPACE COLOUR"),
                    danger: false,
                });
            }
        }
    }
    for (name, _) in TRANSPARENCY {
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: format!("Transparency: {}", title(name)),
            subtitle: "All spaces".into(),
            action_label: "Apply",
            target: FollowupTarget::Mod(format!("{GLASS}{name}")),
            badge: Some("Glass"),
            group: Some("TRANSPARENCY · ALL SPACES"),
            danger: false,
        });
    }
    filter_followups(rows, q)
}

/// True when `id` uses the palette icon in the command bar (`Transparency: …` or the `#rrggbb` hint).
pub fn uses_palette_icon(id: &str) -> bool {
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
        if std::mem::take(&mut s.return_to_appearance) {
            s.appearance_open = true;
        }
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
        let reason = match e.kind() {
            std::io::ErrorKind::PermissionDenied => "permission denied",
            std::io::ErrorKind::NotFound => "config folder not found",
            std::io::ErrorKind::ReadOnlyFilesystem => "read-only file",
            _ => "write failed",
        };
        s.warn(format!("Couldn't save transparency to config.toml ({reason}). It applies until you quit."));
    }
}

/// The panel over the spaces row while the palette button is on: the space's colour (the
/// palette, and "#" to type one in the bar) and the four transparency levels.
pub fn panel(s: &State, l: &Look, reduced_transparency: bool) -> Option<El> {
    if !s.appearance_open {
        return None;
    }
    let r = s.theme.radius.control;
    let heading = |t: String| text(t).font(l.label()).color(l.muted);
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
        let mut swatches = row().key("swatches").role("radiogroup").label(format!("Colour for {}", sp.name)).w_full().gap(7.0).center_y();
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
            let revealed = s.appearance_revealed_sidebar;
            s.appearance_open = false;
            s.open_bar(BarMode::NewTab, tx);
            s.appearance_revealed_sidebar = revealed;
            s.return_to_appearance = true;
            s.bar.query = TextEdit::new("colour #");
        }));
        let colour_head = row()
            .w_full()
            .gap(6.0)
            .center_y()
            .child(heading(format!("COLOUR · {}", sp.name.to_uppercase())).truncate().grow(1.0).min_w(0.0))
            .child(text(active_name).font(l.small()).color(l.muted));
        c = c.child(col().w_full().gap(5.0).child(colour_head).child(swatches));
    }
    let solid_private = s.b.in_private() && crate::private::is_night(s);
    let glass_disabled = solid_private || reduced_transparency;
    let mut levels = row().key("levels").role("radiogroup").label("Transparency for all spaces").w_full().padding(2.0).gap(2.0).radius(r).fill(l.wash(0.06));
    for (name, _) in TRANSPARENCY {
        let on = s.config.transparency.eq_ignore_ascii_case(name);
        let shown_on = on && !glass_disabled;
        let mut b = row()
            .key(format!("glass-{name}"))
            .role("radio")
            .checked(shown_on)
            .aria_disabled(glass_disabled)
            .focusable(!glass_disabled)
            .label(format!("Transparency {}", title(name)))
            .grow(1.0)
            .h(24.0)
            .center()
            .radius(r - 2.0)
            .child(text(title(name)).font(l.font(11.5, if shown_on { 650.0 } else { 500.0 })).color(if shown_on { l.ink } else { l.muted }));
        if !glass_disabled {
            b = b.cursor(Cursor::Pointer).on_press(move |s: &mut State| set_transparency(s, name));
        }
        if shown_on {
            b = b.fill(if l.dark { l.ink.alpha(0.15) } else { l.surface }).shade(l.shadow_tab);
        } else if !glass_disabled {
            b = b.hover_fill(l.wash(0.06));
        }
        levels = levels.child(b);
    }
    if glass_disabled {
        levels = levels.opacity(0.55);
    }
    let glass_head = row().w_full().center_y().child(heading("TRANSPARENCY · ALL SPACES".into()));
    let mut glass_group = col().w_full().gap(5.0).child(glass_head).child(levels);
    if solid_private {
        glass_group = glass_group.child(text("Private browsing stays dark and solid. Change transparency from a normal space.").font(l.font(10.5, 450.0)).color(l.muted).wrap());
    } else if reduced_transparency {
        glass_group = glass_group.child(text("Reduce Transparency is on in macOS Settings.").font(l.font(10.5, 450.0)).color(l.muted).wrap());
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
        .role("radio")
        .checked(on)
        .focusable(true)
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

/// Any inline `# …` comment at the end of a TOML line (with its leading spaces), ignoring `#`
/// inside double-quoted strings.
fn inline_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '#' if !in_quotes => {
                let start = line[..idx].trim_end_matches([' ', '\t']).len();
                return &line[start..];
            }
            _ => {}
        }
    }
    ""
}

/// Resolves symlinks so rewriting config.toml edits the real target (preserving dotfiles symlinks)
/// and refuses cleanly when the target lives in a read-only store.
fn resolve_target(path: &Path) -> std::path::PathBuf {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        if let Ok(real) = std::fs::canonicalize(path) {
            return real;
        }
        if let Ok(link) = std::fs::read_link(path) {
            return if link.is_absolute() {
                link
            } else {
                path.parent().map(|p| p.join(&link)).unwrap_or(link)
            };
        }
    }
    path.to_path_buf()
}

/// Rewrites the top-level `key = …` line of config.toml, keeping every other line, inline comment,
/// line ending, and symlink as it is; adds the line after any leading comment header when missing.
pub fn remember(path: &Path, key: &str, value: &str) -> std::io::Result<()> {
    let target = resolve_target(path);
    let src = std::fs::read_to_string(&target).unwrap_or_default();
    let eol = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let base = format!("{key} = \"{value}\"");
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
            out.push(format!("{base}{}", inline_comment(l)));
            done = true;
        } else {
            out.push(l.to_string());
        }
    }
    if !done {
        let insert_at = out.iter().take_while(|l| {
            let t = l.trim();
            t.is_empty() || t.starts_with('#')
        }).count();
        out.insert(insert_at, base);
    }
    let mut text = out.join(eol);
    text.push_str(eol);
    if text == src {
        return Ok(());
    }
    let tmp = target.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, &target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(src: &str, value: &str) -> String {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let id = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("lointain-look-{}-{id}-{value}", std::process::id()));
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
        assert_eq!(out, "# my settings\ntransparency = \"high\" # a little\nhome = \"\"\n\n[search]\ntransparency = \"not this one\"\n");
        assert_eq!(lointain_core::config::Config::parse(&out).unwrap().glass(), 0.65);

        // Even when no top-level line exists yet, a same-named key inside a [table] is untouched.
        let nested = "home = \"\"\n\n[search]\ntransparency = \"not this one\"\n";
        let out2 = roundtrip(nested, "high");
        assert_eq!(out2, "transparency = \"high\"\nhome = \"\"\n\n[search]\ntransparency = \"not this one\"\n");
    }

    #[test]
    fn adds_the_line_after_leading_comments_and_keeps_crlf_and_symlinks() {
        assert!(roundtrip("home = \"\"\n", "none").starts_with("transparency = \"none\"\n"));
        assert_eq!(
            roundtrip("# Header comment\n\nhome = \"\"\n", "low"),
            "# Header comment\n\ntransparency = \"low\"\nhome = \"\"\n"
        );
        assert_eq!(
            roundtrip("# Header\r\ntransparency = \"low\" # note\r\nhome = \"\"\r\n", "high"),
            "# Header\r\ntransparency = \"high\" # note\r\nhome = \"\"\r\n"
        );

        #[cfg(unix)]
        {
            let dir = std::env::temp_dir().join(format!("lointain-symlink-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("dotfiles")).unwrap();
            std::fs::create_dir_all(dir.join("cfg")).unwrap();
            let real = dir.join("dotfiles/config.toml");
            let link = dir.join("cfg/config.toml");
            std::fs::write(&real, "# Dotfiles\ntransparency = \"medium\"\n").unwrap();
            std::os::unix::fs::symlink(&real, &link).unwrap();

            remember(&link, "transparency", "high").unwrap();
            assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "symlink preserved");
            assert_eq!(std::fs::read_to_string(&real).unwrap(), "# Dotfiles\ntransparency = \"high\"\n");
            let _ = std::fs::remove_dir_all(&dir);
        }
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
        s.bar.query = TextEdit::new("colour");
        let cmds = commands(&s);
        assert!(cmds.is_empty(), "no space colour commands in private: {cmds:?}");
        s.bar.query = TextEdit::new("transparency");
        let cmds = commands(&s);
        assert!(cmds.iter().all(|c| c.id.starts_with(GLASS)), "transparency commands only: {cmds:?}");
        assert_eq!(cmds.len(), TRANSPARENCY.len());
    }

    #[test]
    fn everyday_searches_are_not_hijacked_by_appearance_rows() {
        use lointain_core::commands::Kind;
        let mut s = State::demo();
        for q in ["green", "blue", "sand", "stone", "pink", "low", "medium", "high", "#abc", "#bad", "#c0ffee", "#facade", "c# tutorial"] {
            s.bar.query = TextEdit::new(q);
            let res = s.results();
            assert_eq!(res[0].kind, Kind::Search, "query {q:?} should search, got {:?}", res[0].title);
            assert!(res.iter().all(|it| it.subtitle != "Appearance"), "query {q:?} should not emit appearance rows: {res:?}");
        }
        s.bar.query = TextEdit::new("example.com/#top");
        let res = s.results();
        assert_eq!(res[0].kind, Kind::Open, "URL with fragment should open, got {:?}", res[0].title);
        assert!(res.iter().all(|it| it.subtitle != "Appearance"), "URL with fragment should not emit hint row: {res:?}");

        // "colour and" finds "Colour and transparency" without a stray "Colour: Sand" match.
        s.bar.query = TextEdit::new("colour and");
        let res = s.results();
        assert_eq!(res[0].title, "Colour and transparency");
        assert!(res.iter().all(|it| it.title != "Colour: Sand"), "stray Sand match: {res:?}");

        // "appearance" opens the panel cleanly without a half-truncated list.
        s.bar.query = TextEdit::new("appearance");
        let res = s.results();
        assert_eq!(res[0].title, "Colour and transparency");
        assert!(res.iter().all(|it| it.subtitle != "Appearance"), "no partial truncation: {res:?}");

        // Explicit colour/transparency queries still surface all rows in panel order.
        s.bar.query = TextEdit::new("colour");
        let titles: Vec<_> = s.results().into_iter().filter(|it| it.subtitle == "Appearance").map(|it| it.title).collect();
        assert_eq!(titles, ["Colour: Blue", "Colour: Pink", "Colour: Green", "Colour: Sand", "Colour: Lilac", "Colour: Stone"]);

        s.bar.query = TextEdit::new("transparency");
        let titles: Vec<_> = s.results().into_iter().filter(|it| it.subtitle == "Appearance").map(|it| it.title).collect();
        assert_eq!(titles, ["Transparency: None", "Transparency: Low", "Transparency: Medium", "Transparency: High"]);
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

    #[test]
    fn reduced_transparency_renders_opaque_frame() {
        use rune::{Env, Runtime};
        let mut s = State::demo();
        s.config.transparency = "medium".into();
        s.appearance_open = true;
        let mut rt = Runtime::new(s, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.set_system_reduced_transparency(true);
        rt.frame(0.0);
        rt.frame(1.0);
        assert!(rt.system_reduced_transparency());
        let elems = rt.elements();
        assert!(elems.iter().any(|e| e.text.as_deref().is_some_and(|t| t.contains("Reduce Transparency"))));
        // Clicking High while Reduce Transparency is on does nothing (control is disabled).
        rt.click("glass-high");
        rt.frame(1.2);
        assert_eq!(rt.state.config.transparency, "medium");
    }

    #[test]
    fn bar_preview_follows_highlighted_colour_and_transparency() {
        let mut s = State::demo();
        s.bar.open = true;
        s.bar.query = TextEdit::new("colour");
        // Row 0 is "Colour and transparency", row 1 is "Colour: Blue", row 2 is "Colour: Pink".
        s.bar.sel = 2;
        assert_eq!(preview_colour(&s).as_deref(), Some(s.theme.space_color(1)));
        s.bar.query = TextEdit::new("colour #1b2a4a");
        s.bar.sel = 0;
        assert_eq!(preview_colour(&s).as_deref(), Some("#1B2A4A"));
        s.bar.query = TextEdit::new("transparency");
        s.bar.sel = 4; // None (1), Low (2), Medium (3), High (4)
        assert_eq!(preview_glass(&s), Some(0.65));
        s.bar.open = false;
        assert_eq!(preview_colour(&s), None);
        assert_eq!(preview_glass(&s), None);
    }
}
