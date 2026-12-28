//! Lointain's only appearance choices: each space's colour and how much of the desktop shows
//! through the window frame. A colour is chosen in the Space's own menu (`tab_menu.rs`), in Settings
//! and in the command bar ("Colour: Green", "Colour: #A1B2C3" when a colour is typed); the
//! transparency, which is every Space's, in Settings and in the bar ("Transparency: High").
//!
//! A space's colour is kept with the session (`Space::color`, `Space::hue`); the transparency in
//! config.toml (`transparency = "…"`), rewritten in place so every other line stays.

use std::path::Path;

use lointain_core::commands::ModCommand;
use lointain_core::config::TRANSPARENCY;
use lointain_core::theme::Theme;
use lointain_core::{SpaceColor, SpaceId};
use lointain_ui::color_picker::{ColorPicker, Picked, Swatch, read_hex};
use rune::{El, Tx};

use crate::look::{Look, color};
use crate::state::State;

/// The palette's names, in the order of Air's `spaces` (indexed by `Space::hue`).
pub use lointain_core::theme::{SPACE_NAMES as SWATCHES, SPACE_ORDER as SWATCH_ORDER};

// ---- Row ids ------------------------------------------------------------------------------------

const COLOUR: &str = "look:colour:";
const OWN: &str = "look:own:";
const HINT: &str = "look:hint";
const GLASS: &str = "look:glass:";

// ---- Custom colour picker state -----------------------------------------------------------------

/// The custom-colour picker of a Space's menu, or of Settings ([`Place`]).
///
/// The draft never mutates the space until Apply is activated; closing the picker (Escape, `#`,
/// outside click, space switch, entering private, hiding sidebar, etc.) discards it cleanly so
/// the space keeps its exact prior colour (palette or custom hex).
#[derive(Clone, Debug, Default)]
pub struct PickerState {
    pub open: bool,
    /// The draft, shown on the space while the picker is open. Its hue stays from one opening to
    /// the next, for a space that is grey.
    pub picked: Picked,
    /// Space the active draft belongs to (defensive guard against cross-space leakage).
    pub space: Option<SpaceId>,
}

impl PickerState {
    /// Opens the inline custom picker on the current space's colour.
    pub fn open_for(&mut self, space: SpaceId, current_hex: &str) {
        self.open = true;
        self.preview(space, current_hex);
    }

    /// Closes the inline custom picker and discards its draft.
    /// Returns `true` if a pointer drag was active and `Host::PagesIgnoreMouse(false)` is needed.
    pub fn close(&mut self) -> bool {
        self.open = false;
        self.space = None;
        self.picked.error = false;
        self.picked.let_go()
    }

    /// Puts a colour in the picker as its draft, such as a swatch pressed while it is open.
    pub fn preview(&mut self, space: SpaceId, hex: &str) {
        self.space = Some(space);
        self.picked.set(hex);
    }

    /// The draft for `space`, while the picker is open on it.
    fn draft(&self, space: SpaceId) -> Option<String> {
        (self.open && self.space == Some(space)).then(|| self.picked.hex().to_string())
    }
}

/// The palette's name for `hex`, or `hex` itself.
pub fn colour_name(theme: &Theme, hex: &str) -> String {
    palette_index_for_hex(theme, hex).map_or_else(|| hex.to_ascii_uppercase(), |i| SWATCHES[i % SWATCHES.len()].to_string())
}

/// Where a space's colour is chosen: the two look and work the same, and only one has its picker
/// open at a time.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The Space's own menu (`tab_menu.rs`).
    Menu,
    Settings,
}

impl Place {
    fn picker(self, s: &State) -> &PickerState {
        match self {
            Place::Menu => &s.appearance,
            Place::Settings => &s.settings.picker,
        }
    }

    fn picker_mut(self, s: &mut State) -> &mut PickerState {
        match self {
            Place::Menu => &mut s.appearance,
            Place::Settings => &mut s.settings.picker,
        }
    }

    /// The space it gives a colour to.
    fn space(self, s: &State) -> SpaceId {
        match self {
            Place::Menu => crate::tab_menu::colour_space(s).unwrap_or(s.b.active_space),
            Place::Settings => crate::settings::target_space_id(s),
        }
    }

    /// `swatch-2`, or `settings-swatch-2`.
    fn swatch_key(self, of: impl std::fmt::Display) -> String {
        match self {
            Place::Menu => format!("swatch-{of}"),
            Place::Settings => format!("settings-swatch-{of}"),
        }
    }

    /// What the picker's parts are named after.
    fn picker_key(self) -> &'static str {
        match self {
            Place::Menu => "appearance",
            Place::Settings => "settings-colour",
        }
    }

    fn set(self, s: &mut State, space: SpaceId, c: SpaceColor) {
        match self {
            Place::Menu => set_colour_for(s, space, c),
            Place::Settings => {
                let name = match &c {
                    SpaceColor::Palette(i) => SWATCHES[i % SWATCHES.len()].to_string(),
                    SpaceColor::Own(hex) => hex.clone(),
                };
                crate::settings::set_space_colour_for(s, space, c, &name);
            }
        }
    }

    /// The draft for `space`, while a picker is in sight with one.
    fn draft(self, s: &State, space: SpaceId) -> Option<String> {
        let in_sight = match self {
            Place::Menu => crate::tab_menu::colour_space(s).is_some(),
            Place::Settings => crate::settings::space_colour_shows(s),
        };
        if in_sight { self.picker(s).draft(space) } else { None }
    }

    /// The colour to show for `space`: the draft, or its own.
    pub fn shown_hex(self, s: &State, space: SpaceId) -> String {
        let own = || s.b.space(space).unwrap_or_else(|| s.b.current()).color(&s.theme).to_ascii_uppercase();
        self.draft(s, space).unwrap_or_else(own)
    }

    /// Closes the picker, its draft forgotten, and gives the keys back.
    pub fn cancel(self, s: &mut State, tx: &mut Tx) {
        s.close_appearance_picker();
        self.focus_own(tx, true);
        tx.animated();
    }

    /// The keys to the swatch that opens the picker. A menu has them itself, for all its lines.
    fn focus_own(self, tx: &mut Tx, ring: bool) {
        match self {
            Place::Menu => tx.focus("tab-menu", false),
            Place::Settings => tx.focus(self.swatch_key("own"), ring),
        }
    }

    /// Picks swatch `at` of [`colour_swatches`], from the left. The palette's give the space their
    /// colour at once, or the open picker a place to start from; the last opens and closes the picker.
    pub fn pick(self, s: &mut State, at: usize, tx: &mut Tx) {
        let space = self.space(s);
        if let Some(&i) = SWATCH_ORDER.get(at) {
            if self.picker(s).open {
                let hex = s.theme.space_color(i).to_string();
                self.picker_mut(s).preview(space, &hex);
            } else {
                self.set(s, space, SpaceColor::Palette(i));
            }
        } else {
            let was_open = self.picker(s).open;
            s.close_appearance_picker();
            if was_open {
                self.focus_own(tx, tx.focus_visible());
            } else {
                let cur = s.b.space(space).unwrap_or_else(|| s.b.current()).color(&s.theme).to_string();
                self.picker_mut(s).open_for(space, &cur);
                tx.focus_when_shown(format!("{}-field", self.picker_key()), tx.focus_visible());
            }
        }
        tx.animated();
    }

    /// Which of [`colour_swatches`] `hex` is, from the left: the last when it is not the palette's.
    pub fn at(s: &State, hex: &str) -> usize {
        let i = palette_index_for_hex(&s.theme, hex);
        SWATCH_ORDER.iter().position(|&o| Some(o) == i).unwrap_or(SWATCH_ORDER.len())
    }

    /// The key of swatch `at`.
    pub fn key_at(self, at: usize) -> String {
        SWATCH_ORDER.get(at).map_or_else(|| self.swatch_key("own"), |i| self.swatch_key(i))
    }
}

/// Returns the palette index in `theme.spaces` matching `hex` (case-insensitive), if any.
pub fn palette_index_for_hex(theme: &Theme, hex: &str) -> Option<usize> {
    let norm = read_hex(hex)?;
    theme.spaces.iter().position(|c| read_hex(c).is_some_and(|p| p == norm))
}

// ---- Command bar rows ---------------------------------------------------------------------------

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
            for &i in &SWATCH_ORDER {
                let name = SWATCHES[i];
                let keywords = if i == lointain_core::theme::DEFAULT_SPACE_HUE {
                    "colour gray color gray colour grey color grey neutral space palette appearance"
                } else {
                    "colour color space palette appearance"
                };
                out.push(ModCommand { id: format!("{COLOUR}{i}"), title: format!("Colour: {name}"), keywords: keywords.into() });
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
/// (Grey, Blue, Pink, Green, Sand, Lilac, Stone; None, Low, Medium, High) instead of A–Z.
pub fn order_key(id: &str) -> Option<(u8, usize)> {
    if let Some(i) = id.strip_prefix(COLOUR).and_then(|i| i.parse::<usize>().ok()) {
        let rank = SWATCH_ORDER.iter().position(|&idx| idx == i).unwrap_or(i);
        return Some((0, rank));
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

/// Plain scope subtitle for a bar appearance row ("This Space" vs "All Spaces").
pub fn subtitle_for(id: &str) -> Option<&'static str> {
    if id.starts_with(COLOUR) || id.starts_with(OWN) {
        Some("This Space")
    } else if id.starts_with(GLASS) {
        Some("All Spaces")
    } else {
        None
    }
}

/// Live preview of the space colour: either the inline custom picker's transient draft (when open
/// in the current normal space) or the colour highlighted in the command bar (`colour …`),
/// reverting automatically when cancelled or closed without committing.
pub fn preview_colour(s: &State) -> Option<String> {
    if s.b.in_private() {
        return None;
    }
    let space = s.b.active_space;
    if let Some(hex) = Place::Menu.draft(s, space).or_else(|| Place::Settings.draft(s, space)) {
        return Some(hex);
    }
    if !s.bar.open {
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
/// Rows for the bar's Folder colour picker on folder `fid`: its space's colour (the default),
/// each palette colour, or a typed `#hex`. The current choice is badged.
pub fn folder_colour_items(s: &State, fid: Option<lointain_core::FolderId>) -> Vec<lointain_core::scope::FollowupItem> {
    use lointain_core::SpaceColor;
    use lointain_core::scope::{FollowupItem, FollowupTarget, filter_followups};

    let sp = s.b.current();
    let Some(f) = fid.and_then(|id| sp.folder(id)) else {
        return vec![FollowupItem::command("No folder here", "Select a tab inside a folder first", "Back", FollowupTarget::Cancel)];
    };
    let q = s.bar.query.text.trim();
    let set = |color: Option<SpaceColor>| FollowupTarget::SetFolderColour { folder: f.id, color };
    if let Some(hex) = typed_colour(q) {
        let row = FollowupItem::command(format!("Colour: {hex}"), format!("{} · custom hex colour", f.name), "Apply", set(Some(SpaceColor::Own(hex)))).badge("Hex");
        return vec![row.group("FOLDER COLOUR")];
    }
    if has_hash_token(q) {
        let row = FollowupItem::command("Colour: #rrggbb", "Type 3 or 6 hex digits, e.g. #F2A65A", "Keep typing", FollowupTarget::Prompt).badge("Hex");
        return vec![row.group("FOLDER COLOUR")];
    }
    let cur = f.color.clone();
    let mut rows = vec![
        FollowupItem::command(
            if sp.color.is_some() { "Space colour".to_string() } else { format!("Space colour ({})", SWATCHES[sp.hue.min(SWATCHES.len() - 1)]) },
            format!("{}’s colour, as every folder starts", sp.name),
            if cur.is_none() { "Current" } else { "Apply" },
            set(None),
        )
            .badge(cur.is_none().then_some("Current"))
            .group("FOLDER COLOUR"),
    ];
    for &i in &SWATCH_ORDER {
        let here = cur == Some(SpaceColor::Palette(i));
        rows.push(
            FollowupItem::command(SWATCHES[i].to_string(), String::new(), if here { "Current" } else { "Apply" }, set(Some(SpaceColor::Palette(i))))
                .badge(here.then_some("Current"))
                .group("FOLDER COLOUR"),
        );
    }
    let filter_q = if q.eq_ignore_ascii_case("gray") { "grey" } else { q };
    filter_followups(rows, filter_q)
}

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
                subtitle: "This Space · custom hex colour".into(),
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
                target: FollowupTarget::Prompt,
                badge: Some("Hex"),
                group: Some("THIS SPACE"),
                danger: false,
            });
            return rows;
        } else {
            for &i in &SWATCH_ORDER {
                let name = SWATCHES[i];
                rows.push(FollowupItem {
                    kind: Kind::Command,
                    title: name.to_string(),
                    subtitle: String::new(),
                    action_label: "Apply",
                    target: FollowupTarget::Mod(format!("{COLOUR}{i}")),
                    badge: None,
                    group: Some("SPACE COLOUR"),
                    danger: false,
                });
            }
        }
    }
    for (name, _) in TRANSPARENCY {
        rows.push(FollowupItem {
            kind: Kind::Command,
            title: title(name).to_string(),
            subtitle: String::new(),
            action_label: "Apply",
            target: FollowupTarget::Mod(format!("{GLASS}{name}")),
            badge: None,
            group: Some("TRANSPARENCY · ALL SPACES"),
            danger: false,
        });
    }
    let filter_q = if q.eq_ignore_ascii_case("gray") { "grey" } else { q };
    filter_followups(rows, filter_q)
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

// ---- Applying colours & transparency ------------------------------------------------------------

/// Gives `space` colour `c` and keeps it with the session without switching spaces.
pub fn set_colour_for(s: &mut State, space: SpaceId, c: SpaceColor) {
    match s.b.set_color(space, c) {
        Ok(()) => s.dirty = true,
        Err(_) => s.warn("That is not a colour: write it as #rgb or #rrggbb"),
    }
}

/// Gives the space on screen `c` and keeps it with the session.
pub fn set_colour(s: &mut State, c: SpaceColor) {
    set_colour_for(s, s.b.active_space, c);
}

/// Sets how see-through the frame is, now and in config.toml.
pub fn set_transparency(s: &mut State, level: &str) {
    s.config.transparency = level.to_string();
    s.notify(format!("Transparency: {}", title(level)));
    if let Err(e) = remember(&s.dir.join("config.toml"), "transparency", level) {
        s.warn(format!("Couldn't save transparency to config.toml ({e}). It applies until you quit."));
    }
}

// ---- Choosing a space's colour ------------------------------------------------------------------

/// The swatches: the palette with Grey first, then `#` for any other colour. A swatch gives the
/// space its colour at once, or the open picker a place to start from. The caller sets the row.
pub fn colour_swatches(s: &State, l: &Look, place: Place, shown_hex: &str, draw: impl for<'a> Fn(Swatch<'a>) -> Swatch<'a>) -> Vec<El> {
    let on = Place::at(s, shown_hex);
    let press = |swatch: Swatch, at: usize| draw(swatch).on(on == at).press(move |s: &mut State, tx| place.pick(s, at, tx)).key(place.key_at(at));
    let palette = SWATCH_ORDER.iter().enumerate().map(|(at, &i)| press(Swatch::new(l, SWATCHES[i], color(s.theme.space_color(i))), at));
    let own = Swatch::new(l, "Custom colour", color(shown_hex)).any(true).open(picker_open(s, place));
    palette.chain([press(own, SWATCH_ORDER.len())]).collect()
}

/// Whether the picker of `place` is open on the space it shows.
fn picker_open(s: &State, place: Place) -> bool {
    let p = place.picker(s);
    p.open && p.space == Some(place.space(s))
}

/// The colour picker that goes under the swatches while it is open. What is picked shows on the
/// space until Apply keeps it. A colour of the palette stays one, by its place in it.
pub fn colour_picker(s: &State, l: &Look, place: Place, width: f32) -> Option<El> {
    if !picker_open(s, place) {
        return None;
    }
    let picker = ColorPicker::new(l, place.picker_key(), "Custom hex colour", &place.picker(s).picked)
        .width(width)
        .apply("Apply", move |s: &mut State, hex, tx| {
            let next = match palette_index_for_hex(&s.theme, hex) {
                Some(i) => SpaceColor::Palette(i),
                None => SpaceColor::Own(hex.into()),
            };
            let space = place.space(s);
            place.set(s, space, next);
            s.close_appearance_picker();
            place.focus_own(tx, tx.focus_visible());
        })
        .on_escape(move |s: &mut State, tx| place.cancel(s, tx))
        // A page beside it must not take the pointer in the middle of a drag.
        .on_hold(|s: &mut State, held| s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(held)))
        .edit(move |s: &mut State| &mut place.picker_mut(s).picked);
    Some(picker)
}

// ---- Typed colours, titles & remembered choices -------------------------------------------------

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

/// Rewrites the top-level `key = …` line of config.toml safely via `config_edit`, keeping every
/// other line, inline comment, line ending, permission bit, and symlink as it is, and refusing to
/// overwrite unreadable, non-UTF-8, read-only, or malformed files.
pub fn remember(path: &Path, key: &str, value: &str) -> std::io::Result<()> {
    lointain_core::config_edit::save_config_key(path, None, key, &lointain_core::config_edit::TomlValue::Str(value.into()))
        .map(|_| ())
        .map_err(std::io::Error::other)
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Key, KeyEvent, TextEdit};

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
        for q in ["grey", "gray", "green", "blue", "sand", "stone", "pink", "low", "medium", "high", "#abc", "#bad", "#c0ffee", "#facade", "c# tutorial"] {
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
        assert_eq!(titles, ["Colour: Grey", "Colour: Blue", "Colour: Pink", "Colour: Green", "Colour: Sand", "Colour: Lilac", "Colour: Stone"]);

        // "colour grey" leads row 0; American spelling "colour gray" / "color grey" also surface Colour: Grey.
        s.bar.query = TextEdit::new("colour grey");
        assert_eq!(s.results()[0].title, "Colour: Grey");
        for q in ["colour gray", "color grey", "color gray"] {
            s.bar.query = TextEdit::new(q);
            let res = s.results();
            assert!(res.iter().any(|it| it.title == "Colour: Grey"), "query {q:?} should surface Colour: Grey: {res:?}");
        }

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
    fn bar_preview_follows_highlighted_colour_and_transparency() {
        let mut s = State::demo();
        s.bar.open = true;
        s.bar.query = TextEdit::new("colour");
        // Row 0 is "Colour and transparency", row 1 is "Colour: Grey", row 2 is "Colour: Blue", row 3 is "Colour: Pink".
        s.bar.sel = 1;
        assert_eq!(preview_colour(&s).as_deref(), Some(s.theme.space_color(6)));
        s.bar.sel = 2;
        assert_eq!(preview_colour(&s).as_deref(), Some(s.theme.space_color(0)));
        s.bar.sel = 3;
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

    fn app_rt(size: (f32, f32), tweak: impl FnOnce(&mut State)) -> rune::Runtime<State> {
        let mut s = State::demo();
        tweak(&mut s);
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(s));
        let mut rt = rune::App::new(crate::spec()).headless_runtime(size, rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        rt
    }

    fn click_el(rt: &mut rune::Runtime<State>, key: &str) {
        let r = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("expected element {key:?}"))
            .rect;
        let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        rt.frame(1.0);
    }

    fn press_key(rt: &mut rune::Runtime<State>, key: Key) {
        rt.key(KeyEvent { key, mods: rune::Mods::default() });
        rt.frame(1.0 / 60.0);
        rt.frame(1.0);
    }

    #[test]
    fn inline_picker_preset_clicks_sync_all_stay_open_and_commit_or_cancel_cleanly() {
        let mut rt = app_rt((1320.0, 860.0), |_| {});
        click_el(&mut rt, "space-name");
        // Default Personal space starts neutral Grey with picker closed (no demo blue draft).
        assert_eq!(rt.state.b.current().hue, lointain_core::theme::DEFAULT_SPACE_HUE);
        assert_eq!(rt.state.b.current().color, None);
        assert!(!rt.state.appearance.open);
        assert_eq!(preview_colour(&rt.state), None);

        // Closed picker: clicking Green preset applies directly.
        click_el(&mut rt, "swatch-2");
        assert_eq!(rt.state.b.current().hue, 2);
        assert_eq!(rt.state.b.current().color, None);
        assert!(!rt.state.appearance.open);
        rt.state.dirty = false;

        // Clicking `#` opens the inline custom picker without opening the command bar.
        click_el(&mut rt, "swatch-own");
        assert!(rt.state.tab_menu.is_some());
        assert!(rt.state.appearance.open);
        assert!(!rt.state.bar.open);
        assert_eq!(rt.state.appearance.picked.typed.text, "#8CCB9B");

        // Essential behaviour: while picker is open, clicking ANY recommended swatch keeps the
        // picker open, stays transient, and updates selection, HSV, hex, sample & live tint.
        for &idx in &SWATCH_ORDER {
            let expected_hex = rt.state.theme.space_color(idx).to_string();
            let prev_hue = rt.state.appearance.picked.h;
            click_el(&mut rt, &format!("swatch-{idx}"));
            assert!(rt.state.appearance.open, "picker must stay open after clicking swatch {idx}");
            assert_eq!(rt.state.b.current().hue, 2, "persisted hue must stay untouched during preview");
            assert_eq!(rt.state.b.current().color, None, "persisted colour must stay untouched");
            assert!(!rt.state.dirty, "preview click must not mark session dirty");
            assert_eq!(rt.state.appearance.picked.hex(), expected_hex);
            assert_eq!(rt.state.appearance.picked.typed.text, expected_hex);
            assert_eq!(preview_colour(&rt.state).as_deref(), Some(expected_hex.as_str()));
            if idx == lointain_core::theme::DEFAULT_SPACE_HUE {
                assert!((rt.state.appearance.picked.h - prev_hue).abs() < 1e-3, "Grey must preserve prior hue");
            }
            let selected_text = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("space-colour-name") && !e.exiting)
                .and_then(|e| e.text);
            assert_eq!(selected_text.as_deref(), Some(SWATCHES[idx]));
        }

        // Fine-tune from the clicked preset via SV pointer drag + Hue pointer drag.
        let field_r = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("appearance-field") && !e.exiting)
            .unwrap()
            .rect;
        let fx0 = field_r[0] + field_r[2] * 0.25;
        let fy0 = field_r[1] + field_r[3] * 0.25;
        let fx1 = field_r[0] + field_r[2] * 0.75;
        let fy1 = field_r[1] + field_r[3] * 0.20;
        rt.pointer_move(fx0, fy0);
        rt.pointer_down(fx0, fy0);
        rt.frame(1.0 / 60.0);
        rt.pointer_move(fx1, fy1);
        rt.frame(1.0 / 60.0);
        rt.pointer_up(fx1, fy1);
        rt.frame(1.0);
        assert!((rt.state.appearance.picked.s - 0.75).abs() < 0.03, "s = {}", rt.state.appearance.picked.s);
        assert!((rt.state.appearance.picked.v - 0.80).abs() < 0.03, "v = {}", rt.state.appearance.picked.v);
        assert_eq!(rt.state.appearance.picked.hex(), rt.state.appearance.picked.typed.text);

        // Arrow keys on focused SV field nudge S/V smoothly.
        let s_before = rt.state.appearance.picked.s;
        let v_before = rt.state.appearance.picked.v;
        press_key(&mut rt, Key::Right);
        press_key(&mut rt, Key::Up);
        assert!((rt.state.appearance.picked.s - (s_before + 0.01)).abs() < 1e-4);
        assert!((rt.state.appearance.picked.v - (v_before + 0.01)).abs() < 1e-4);

        // Hue slider pointer drag updates H accurately.
        let hue_r = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("appearance-hue") && !e.exiting)
            .unwrap()
            .rect;
        let hx = hue_r[0] + hue_r[2] * 0.5;
        let hy = hue_r[1] + hue_r[3] * 0.5;
        rt.pointer_move(hx, hy);
        rt.pointer_down(hx, hy);
        rt.frame(1.0 / 60.0);
        rt.pointer_up(hx, hy);
        rt.frame(1.0);
        assert!((rt.state.appearance.picked.h - 180.0).abs() < 3.0, "h = {}", rt.state.appearance.picked.h);

        // First Escape cancels draft and restores exact prior colour (Green), keeping popover open.
        press_key(&mut rt, Key::Escape);
        assert!(rt.state.tab_menu.is_some(), "first Esc keeps the menu open");
        assert!(!rt.state.appearance.open, "first Esc closes inline custom picker");
        assert_eq!(preview_colour(&rt.state), None);
        assert_eq!(rt.state.b.current().hue, 2);
        assert_eq!(rt.state.b.current().color, None);

        // Second Escape closes the menu itself.
        press_key(&mut rt, Key::Escape);
        assert!(!rt.state.tab_menu.is_some(), "second Esc closes the menu");

        // Reopen -> `#` -> click Blue swatch -> Apply preserves Palette(0) identity!
        click_el(&mut rt, "space-name");
        click_el(&mut rt, "swatch-own");
        click_el(&mut rt, "swatch-0");
        click_el(&mut rt, "appearance-apply");
        assert!(rt.state.tab_menu.is_some(), "Apply keeps the menu open");
        assert!(!rt.state.appearance.open, "Apply closes inline custom picker");
        assert_eq!(rt.state.b.current().hue, 0, "palette index preserved");
        assert_eq!(rt.state.b.current().color, None, "palette identity preserved without Own override");

        // Invalid hex shows inline validation alert and refuses to commit; valid #rgb commits.
        click_el(&mut rt, "swatch-own");
        rt.state.appearance.picked.typed = TextEdit::new("#12");
        rt.frame(1.0);
        click_el(&mut rt, "appearance-apply");
        assert!(rt.state.appearance.picked.error, "invalid hex triggers validation alert");
        assert!(rt.state.appearance.open, "picker stays open on validation error");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("appearance-error") && !e.exiting));
        assert_eq!(rt.state.b.current().hue, 0);

        rt.state.appearance.picked.typed = TextEdit::new("#f2a");
        rt.state.appearance.picked.follow_typed();
        rt.frame(1.0);
        assert!(!rt.state.appearance.picked.error, "valid hex clears error");
        assert_eq!(preview_colour(&rt.state).as_deref(), Some("#FF22AA"));
        click_el(&mut rt, "appearance-apply");
        assert!(!rt.state.appearance.open);
        assert_eq!(rt.state.b.current().color.as_deref(), Some("#FF22AA"));
    }

    #[test]
    fn transient_draft_never_leaks_across_outside_click_space_switch_private_or_sidebar_hide() {
        let mut rt = app_rt((1320.0, 860.0), |_| {});
        click_el(&mut rt, "space-name");
        let personal = rt.state.b.spaces[0].id;
        let work = rt.state.b.spaces[1].id;

        // Outside click closes the menu and discards draft.
        click_el(&mut rt, "swatch-own");
        rt.state.appearance.picked.set("#FF5500");
        rt.frame(1.0);
        assert_eq!(preview_colour(&rt.state).as_deref(), Some("#FF5500"));
        rt.pointer_move(800.0, 400.0);
        rt.pointer_down(800.0, 400.0);
        rt.pointer_up(800.0, 400.0);
        rt.frame(1.0);
        assert!(!rt.state.tab_menu.is_some());
        assert!(!rt.state.appearance.open);
        assert_eq!(preview_colour(&rt.state), None);
        assert_eq!(rt.state.b.space(personal).unwrap().color, None);

        // Space switch discards draft without leaking to either space.
        click_el(&mut rt, "space-name");
        click_el(&mut rt, "swatch-own");
        rt.state.appearance.picked.set("#FF5500");
        rt.frame(1.0);
        rt.update(|s, _| s.switch_space(work));
        rt.frame(1.0);
        assert_eq!(rt.state.b.active_space, work);
        assert!(rt.state.tab_menu.is_none());
        assert!(!rt.state.appearance.open);
        assert_eq!(preview_colour(&rt.state), None);
        assert_eq!(rt.state.b.space(personal).unwrap().color, None);
        assert_eq!(rt.state.b.space(work).unwrap().color, None);

        // Entering Private discards draft and hides swatches.
        click_el(&mut rt, &format!("space-{}", personal.0));
        click_el(&mut rt, "space-name");
        click_el(&mut rt, "swatch-own");
        rt.state.appearance.picked.set("#FF5500");
        rt.frame(1.0);
        rt.update(|s, _| s.open_private());
        rt.frame(1.0);
        assert!(rt.state.b.in_private());
        assert!(!rt.state.appearance.open);
        assert_eq!(preview_colour(&rt.state), None);
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("swatches")));

        // Hiding sidebar closes the menu & discards draft.
        rt.update(|s, _| s.end_private());
        rt.frame(1.0);
        click_el(&mut rt, "space-name");
        click_el(&mut rt, "swatch-own");
        rt.state.appearance.picked.set("#FF5500");
        rt.frame(1.0);
        rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
        rt.frame(1.0);
        assert!(!rt.state.sidebar);
        assert!(!rt.state.tab_menu.is_some());
        assert!(!rt.state.appearance.open);
        assert_eq!(preview_colour(&rt.state), None);
    }
}
