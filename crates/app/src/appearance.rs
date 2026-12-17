//! Lointain's only appearance choices: each space's colour and how much of the desktop shows
//! through the window frame. They are reached from the palette button's panel at the foot of the
//! sidebar (`appearance::panel`) and from the command bar ("Colour: Green",
//! "Colour: #A1B2C3" when a colour is typed, "Transparency: High").
//!
//! A space's colour is kept with the session (`Space::color`, `Space::hue`); the transparency in
//! config.toml (`transparency = "…"`), rewritten in place so every other line stays.

use std::cell::RefCell;
use std::path::Path;
use std::sync::OnceLock;

use lointain_core::commands::ModCommand;
use lointain_core::config::TRANSPARENCY;
use lointain_core::theme::Theme;
use lointain_core::{SpaceColor, SpaceId};
use rune::{Color, Cursor, El, Family, Key, KeyEvent, Phase, Pixels, ScrollSpec, TextEdit, Transition, Tx, col, el, row, text, text_input};

use crate::look::{Edges, Look, color};
use crate::state::State;

/// The palette's names, in the order of Air's `spaces` (indexed by `Space::hue`).
pub use lointain_core::theme::{SPACE_NAMES as SWATCHES, SPACE_ORDER as SWATCH_ORDER};

// ---- Row ids & picker sizes ---------------------------------------------------------------------

const COLOUR: &str = "look:colour:";
const OWN: &str = "look:own:";
const HINT: &str = "look:hint";
const GLASS: &str = "look:glass:";

const FIELD_HEIGHT: f32 = 112.0;
const HUE_THUMB: f32 = 15.0;
const SV_TEX_SIZE: u32 = 64;
const DEFAULT_HUE: f32 = 217.0;

// ---- Custom colour picker state -----------------------------------------------------------------

/// Transient inline custom-colour picker state inside the sidebar Appearance popover.
///
/// The draft never mutates the space until Apply is activated; closing the picker (Escape, `#`,
/// outside click, space switch, entering private, hiding sidebar, etc.) discards it cleanly so
/// the space keeps its exact prior colour (palette or custom hex).
#[derive(Clone, Debug)]
pub struct PickerState {
    pub open: bool,
    /// Hue in `0.0..=360.0` (preserved across achromatic picks where saturation or value is 0).
    pub h: f32,
    /// Saturation in `0.0..=1.0`.
    pub s: f32,
    /// Brightness (value) in `0.0..=1.0`.
    pub v: f32,
    /// Active transient preview colour (`#RRGGBB` uppercase), or `None` when no draft is active.
    pub draft: Option<String>,
    /// Editable hex input synced with the SV square, hue slider, and preset clicks.
    pub hex_input: TextEdit,
    /// Validation alert shown when Apply is attempted with an invalid hex value.
    pub error: bool,
    /// Space the active draft belongs to (defensive guard against cross-space leakage).
    pub space: Option<SpaceId>,
    /// Pre-drag `(h, s, v)` snapshot so cancelling a pointer drag restores cleanly.
    drag_origin: Option<(f32, f32, f32)>,
}

impl Default for PickerState {
    fn default() -> Self {
        Self {
            open: false,
            h: DEFAULT_HUE,
            s: 0.0,
            v: 0.78,
            draft: None,
            hex_input: TextEdit::new(""),
            error: false,
            space: None,
            drag_origin: None,
        }
    }
}

impl PickerState {
    /// Opens the inline custom picker seeded from the current space's active hex colour,
    /// preserving `h` if that colour is achromatic (such as neutral Grey).
    pub fn open_for(&mut self, space: SpaceId, current_hex: &str) {
        let seed = normalize_hex_input(current_hex).unwrap_or_else(|| "#C8C8C8".into());
        self.open = true;
        self.space = Some(space);
        self.error = false;
        self.drag_origin = None;
        self.hex_input = TextEdit::new(&seed);
        self.sync_from_hex(&seed, false);
    }

    /// Closes the inline custom picker and discards any transient draft colour.
    /// Returns `true` if a pointer drag was active and `Host::PagesIgnoreMouse(false)` is needed.
    pub fn close(&mut self) -> bool {
        let had_drag = self.drag_origin.take().is_some();
        self.open = false;
        self.draft = None;
        self.error = false;
        self.space = None;
        had_drag
    }

    /// Updates HSV and transient draft from a valid `#rgb`/`#rrggbb` string without disturbing
    /// `h` on achromatic colours (`S == 0` or `V == 0`). When `write_input` is true, also updates
    /// `hex_input` to the canonical `#RRGGBB` string.
    pub fn sync_from_hex(&mut self, raw: &str, write_input: bool) -> bool {
        let Some(hex) = normalize_hex_input(raw) else {
            return false;
        };
        let Some([r, g, b]) = hex_to_rgb8(&hex) else {
            return false;
        };
        let (next_h, s, v) = rgb8_to_hsv(r, g, b, self.h);
        self.h = next_h;
        self.s = s;
        self.v = v;
        self.draft = Some(hex.clone());
        if write_input {
            self.hex_input = TextEdit::new(&hex);
        }
        self.error = false;
        true
    }

    /// Recomputes `draft` from the current `(h, s, v)` and optionally writes it back to `hex_input`.
    pub fn paint(&mut self, write_input: bool) {
        self.h = self.h.clamp(0.0, 360.0);
        self.s = self.s.clamp(0.0, 1.0);
        self.v = self.v.clamp(0.0, 1.0);
        let [r, g, b] = hsv_to_rgb8(self.h, self.s, self.v);
        let hex = format!("#{r:02X}{g:02X}{b:02X}");
        self.draft = Some(hex.clone());
        if write_input {
            self.hex_input = TextEdit::new(&hex);
        }
        self.error = false;
    }

    /// Called when the user edits `hex_input` directly: syncs SV/hue/sample/sidebar live
    /// whenever the typed text is a valid 3- or 6-digit hex code, without fighting partial edits.
    pub fn on_hex_edited(&mut self) {
        let raw = self.hex_input.text.clone();
        self.sync_from_hex(&raw, false);
    }

    /// Loads a recommended swatch into the open custom picker as a transient draft (keeping the
    /// picker open for further fine-tuning, updating selection, HSV, hex, sample and live tint).
    pub fn preview_swatch(&mut self, space: SpaceId, swatch_hex: &str) {
        self.space = Some(space);
        self.sync_from_hex(swatch_hex, true);
    }

    /// Pure hue colour (`S = 1, V = 1`) for the hue thumb and visual accents.
    pub fn pure_hue_color(&self) -> Color {
        let [r, g, b] = hsv_to_rgb8(self.h, 1.0, 1.0);
        color(&format!("#{r:02X}{g:02X}{b:02X}"))
    }
}

// ---- Colour conversions & picker textures -------------------------------------------------------

/// Normalizes a user-typed `#rgb`, `#rrggbb`, `rgb`, or `rrggbb` string (trimmed) into
/// uppercase `#RRGGBB`, or `None` if invalid.
pub fn normalize_hex_input(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if !matches!(digits.len(), 3 | 6) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if digits.len() == 3 {
        let mut out = String::with_capacity(7);
        out.push('#');
        for ch in digits.chars() {
            let up = ch.to_ascii_uppercase();
            out.push(up);
            out.push(up);
        }
        Some(out)
    } else {
        Some(format!("#{}", digits.to_ascii_uppercase()))
    }
}

/// Parses `#RRGGBB` into `[r, g, b]` bytes.
fn hex_to_rgb8(hex: &str) -> Option<[u8; 3]> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Converts sRGB `[r, g, b]` bytes to HSV `(H in 0..=360, S in 0..=1, V in 0..=1)`, preserving
/// `prior_h` whenever the colour is achromatic (`max == min`).
pub fn rgb8_to_hsv(r: u8, g: u8, b: u8, prior_h: f32) -> (f32, f32, f32) {
    let rf = r as f64 / 255.0;
    let gf = g as f64 / 255.0;
    let bf = b as f64 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let s = if max > 0.0 { d / max } else { 0.0 };
    let h = if d > 0.0 {
        let seg = if max == rf {
            (gf - bf) / d
        } else if max == gf {
            2.0 + (bf - rf) / d
        } else {
            4.0 + (rf - gf) / d
        };
        ((360.0 + 60.0 * seg) % 360.0) as f32
    } else {
        prior_h.clamp(0.0, 360.0)
    };
    (h, s as f32, max as f32)
}

/// Converts HSV `(H in 0..=360, S in 0..=1, V in 0..=1)` to sRGB `[r, g, b]` bytes.
pub fn hsv_to_rgb8(h: f32, s: f32, v: f32) -> [u8; 3] {
    let hf = (h as f64).clamp(0.0, 360.0);
    let sf = (s as f64).clamp(0.0, 1.0);
    let vf = (v as f64).clamp(0.0, 1.0);
    let chan = |n: f64| -> u8 {
        let k = (n + hf / 60.0) % 6.0;
        let f = 1.0 - sf * k.min(4.0 - k).clamp(0.0, 1.0);
        (255.0 * vf * f).round().clamp(0.0, 255.0) as u8
    };
    [chan(5.0), chan(3.0), chan(1.0)]
}

/// Returns the palette index in `theme.spaces` matching `hex` (case-insensitive), if any.
pub fn palette_index_for_hex(theme: &Theme, hex: &str) -> Option<usize> {
    let norm = normalize_hex_input(hex)?;
    theme.spaces.iter().position(|c| normalize_hex_input(c).is_some_and(|p| p == norm))
}

/// Exact sRGB saturation/brightness square texture for `hue`, cached per quarter-degree so
/// dragging `(S, V)` and idle frames do zero allocations.
fn sv_pixels(hue: f32) -> Pixels {
    let h = hue.clamp(0.0, 360.0);
    let key = (h * 4.0).round() as u16;
    thread_local! {
        static CACHE: RefCell<Option<(u16, Pixels)>> = const { RefCell::new(None) };
    }
    CACHE.with(|cell| {
        if let Some((k, px)) = cell.borrow().as_ref()
            && *k == key
        {
            return px.clone();
        }
        let n = SV_TEX_SIZE as usize;
        let mut rgba = Vec::with_capacity(n * n * 4);
        let denom = (n - 1) as f32;
        for y in 0..n {
            let v = 1.0 - (y as f32 / denom);
            for x in 0..n {
                let s = x as f32 / denom;
                let [r, g, b] = hsv_to_rgb8(h, s, v);
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        let px = Pixels::from_rgba(SV_TEX_SIZE, SV_TEX_SIZE, rgba);
        *cell.borrow_mut() = Some((key, px.clone()));
        px
    })
}

/// Exact sRGB `0..=360` rainbow hue strip texture, allocated once per process.
fn hue_pixels() -> &'static Pixels {
    static HUE: OnceLock<Pixels> = OnceLock::new();
    HUE.get_or_init(|| {
        const W: u32 = 360;
        let mut rgba = Vec::with_capacity(W as usize * 4);
        for x in 0..W {
            let h = (x as f32 / (W - 1) as f32) * 360.0;
            let [r, g, b] = hsv_to_rgb8(h, 1.0, 1.0);
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
        Pixels::from_rgba(W, 1, rgba)
    })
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

/// Live preview of the space colour: either the inline custom picker's transient draft (when open
/// in the current normal space) or the colour highlighted in the command bar (`colour …`),
/// reverting automatically when cancelled or closed without committing.
pub fn preview_colour(s: &State) -> Option<String> {
    if s.b.in_private() {
        return None;
    }
    if s.appearance_open
        && s.appearance.open
        && s.appearance.space == Some(s.b.active_space)
        && let Some(hex) = &s.appearance.draft
        && lointain_core::theme::parse_hex(hex).is_some()
    {
        return Some(hex.clone());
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

// ---- Applying colours & transparency ------------------------------------------------------------

/// The normal Space the open Appearance popover is editing (a targeted background Space when
/// opened from its Space dot context menu, otherwise the active Space).
pub fn target_space(s: &State) -> SpaceId {
    s.appearance_space
        .filter(|&id| s.b.space(id).is_some_and(|sp| !sp.private))
        .unwrap_or(s.b.active_space)
}

fn panel_preview_colour(s: &State, space_id: SpaceId) -> Option<String> {
    if s.appearance_open
        && s.appearance.open
        && s.appearance.space == Some(space_id)
        && let Some(hex) = &s.appearance.draft
        && lointain_core::theme::parse_hex(hex).is_some()
    {
        return Some(hex.clone());
    }
    if space_id == s.b.active_space {
        return preview_colour(s);
    }
    None
}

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
    if !s.appearance_open {
        s.notify(format!("Transparency: {}", title(level)));
    }
    if let Err(e) = remember(&s.dir.join("config.toml"), "transparency", level) {
        s.warn(format!("Couldn't save transparency to config.toml ({e}). It applies until you quit."));
    }
}

/// Commits the inline custom picker's hex input through Space colour persistence (preserving
/// palette identity when the hex matches a bundled swatch), or shows the inline validation alert.
pub fn apply_custom_picker(s: &mut State, tx: &mut Tx) {
    let raw = s.appearance.hex_input.text.clone();
    let Some(hex) = normalize_hex_input(&raw) else {
        s.appearance.error = true;
        tx.animated();
        return;
    };
    let next = match palette_index_for_hex(&s.theme, &hex) {
        Some(i) => SpaceColor::Palette(i),
        None => SpaceColor::Own(hex),
    };
    let space = target_space(s);
    set_colour_for(s, space, next);
    s.close_appearance_picker();
    tx.focus("swatch-own", tx.focus_visible());
    tx.animated();
}

// ---- Appearance panel view ----------------------------------------------------------------------

/// The floating Appearance popover anchored above the spaces bar: the space's colour (seven
/// recommended swatches with Grey first + `#` inline custom picker) and the four labelled
/// transparency levels shared across all spaces.
pub fn panel(s: &State, l: &Look, reduced_transparency: bool, win_h: f32, reduced_motion: bool) -> Option<El> {
    if !s.appearance_open {
        return None;
    }
    let r = s.theme.radius.control;
    let panel_r = r + 5.0;
    let max_panel_h = (win_h - 58.0).max(120.0);
    let field_w = (s.theme.layout.sidebar_width - 42.0).max(120.0);

    let mut inner = col().w_full().pt(14.0).pb(12.0).px(11.0).gap(11.0);
    let in_private = s.b.in_private();

    if !in_private {
        let space_id = target_space(s);
        let sp = s.b.space(space_id).unwrap_or_else(|| s.b.current());
        let shown_hex = panel_preview_colour(s, space_id).unwrap_or_else(|| sp.color(&s.theme).to_ascii_uppercase());
        let active_palette = palette_index_for_hex(&s.theme, &shown_hex);
        let active_name = active_palette
            .map(|i| SWATCHES[i % SWATCHES.len()].to_string())
            .unwrap_or_else(|| shown_hex.to_ascii_uppercase());

        let colour_head = row()
            .key("appearance-colour-head")
            .w_full()
            .px(2.0)
            .gap(6.0)
            .center_y()
            .child(
                text(format!("{} colour", sp.name))
                    .key("appearance-space-name")
                    .font(l.font(12.5, 580.0).tracking(-0.015 * 12.5))
                    .color(l.ink)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(
                text(active_name)
                    .key("appearance-selected")
                    .font(l.font(11.5, 500.0))
                    .color(l.muted)
                    .shrink_by(0.0),
            );

        let mut swatches = row()
            .key("swatches")
            .role("radiogroup")
            .label(format!("Colour for {}", sp.name))
            .w_full()
            .justify_between()
            .center_y();

        let dot_border = if l.dark { Color::WHITE.alpha(0.16) } else { Color::BLACK.alpha(0.08) };
        let ring_neutral = if l.dark { l.ink.alpha(0.85) } else { color("#404047") };

        for &i in &SWATCH_ORDER {
            let name = SWATCHES[i];
            let swatch_hex = s.theme.space_color(i).to_string();
            let c = color(&swatch_hex);
            let on = active_palette == Some(i);
            let ring = if i == lointain_core::theme::DEFAULT_SPACE_HUE {
                ring_neutral
            } else {
                crate::look::mix_oklab(c, l.ink, 0.48)
            };
            swatches = swatches.child(swatch(
                l,
                format!("swatch-{i}"),
                name,
                c,
                (1.0, dot_border),
                ring,
                on,
                false,
                None,
                move |s, tx| {
                    let space = target_space(s);
                    if s.appearance.open {
                        s.appearance.preview_swatch(space, &swatch_hex);
                    } else {
                        set_colour_for(s, space, SpaceColor::Palette(i));
                    }
                    tx.animated();
                },
            ));
        }

        let own_selected = active_palette.is_none();
        let own_color = own_selected.then(|| color(&shown_hex));
        let mark_color = own_color
            .map(|c| if c.luminance() > 0.45 { color("#121016") } else { Color::WHITE })
            .unwrap_or(l.muted);
        let own_fill = own_color.unwrap_or_else(|| if l.dark { l.wash(0.10) } else { color("#F4F4F3") });
        let own_edge = if own_color.is_some() { (1.0, dot_border) } else { (1.0, l.ink.alpha(0.12)) };
        let own_ring = own_color
            .map(|c| crate::look::mix_oklab(c, l.ink, 0.48))
            .unwrap_or(ring_neutral);

        let picker_open = s.appearance.open && s.appearance.space == Some(space_id);
        swatches = swatches.child(swatch(
            l,
            "swatch-own".into(),
            "Custom colour",
            own_fill,
            own_edge,
            own_ring,
            own_selected,
            picker_open,
            Some(("#", mark_color)),
            move |s, tx| {
                if s.appearance.open {
                    s.close_appearance_picker();
                } else {
                    let space = target_space(s);
                    let cur = s.b.space(space).unwrap_or_else(|| s.b.current()).color(&s.theme).to_string();
                    s.appearance.open_for(space, &cur);
                    tx.focus_when_shown("appearance-field", tx.focus_visible());
                }
                tx.animated();
            },
        ));

        let mut colour_group = col().w_full().gap(10.0).child(colour_head).child(swatches);

        if picker_open {
            colour_group = colour_group.child(custom_picker(s, l, field_w, &shown_hex, reduced_motion));
        }
        inner = inner.child(colour_group);
        // Each Space is its own cookie jar: say so, quietly, with the way to start it afresh.
        inner = inner.child(el().w_full().h(1.0).fill(l.line)).child(crate::jars::logins_group(l, sp));
    }

    let solid_private = in_private && crate::private::is_night(s);
    let glass_disabled = solid_private || reduced_transparency;
    let track_fill = if l.dark { l.ink.alpha(0.08) } else { color("#F1F1F0") };
    let mut levels = row()
        .key("levels")
        .role("radiogroup")
        .label("Transparency for all spaces")
        .w_full()
        .padding(2.0)
        .gap(2.0)
        .radius(r)
        .fill(track_fill);

    for (name, _) in TRANSPARENCY {
        let on = s.config.transparency.eq_ignore_ascii_case(name);
        let shown_on = on && !glass_disabled;
        let weight = if name == "medium" { 1.4 } else { 1.0 };
        let label_text = title(name);
        let fg = if shown_on { l.ink } else { l.muted };
        let font = l.font(11.0, if shown_on { 580.0 } else { 480.0 });
        let mut b = row()
            .key(format!("glass-{name}"))
            .role("radio")
            .checked(shown_on)
            .aria_disabled(glass_disabled)
            .focusable(!glass_disabled)
            .press_on_return()
            .label(format!("Transparency {label_text}"))
            .w(0.0)
            .min_w(0.0)
            .grow(weight)
            .h(25.0)
            .center()
            .radius((r - 2.0).max(2.0))
            .child(text(label_text).font(font).color(fg));
        if !glass_disabled {
            b = b.cursor(Cursor::Pointer).on_press(move |s: &mut State, tx: &mut rune::Tx| {
                set_transparency(s, name);
                tx.animated();
            });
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

    let glass_head = row()
        .w_full()
        .px(2.0)
        .gap(6.0)
        .center_y()
        .child(
            text("Transparency")
                .font(l.font(12.5, 580.0).tracking(-0.015 * 12.5))
                .color(l.ink)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(text("All Spaces").font(l.font(11.5, 500.0)).color(l.muted).shrink_by(0.0));

    let mut glass_group = col().w_full().gap(9.0).child(glass_head).child(levels);
    if solid_private {
        glass_group = glass_group.child(
            text("Private browsing stays dark and solid. Change transparency from a normal space.")
                .font(l.font(10.5, 450.0))
                .color(l.muted)
                .wrap()
                .w_full(),
        );
    } else if reduced_transparency {
        glass_group = glass_group.child(
            text("Reduce Transparency is on in macOS Settings.")
                .font(l.font(10.5, 450.0))
                .color(l.muted)
                .wrap()
                .w_full(),
        );
    }
    if !in_private {
        inner = inner.child(el().w_full().h(1.0).fill(l.line));
    }
    inner = inner.child(glass_group);

    let scroll = col()
        .key("appearance-scroll")
        .w_full()
        .max_h(max_panel_h)
        .clip_rounded(panel_r)
        .scroll(ScrollSpec::default())
        .child(inner);

    let mut card = col()
        .key("appearance")
        .role("dialog")
        .label("Appearance")
        .pin(Some(10.0), None, Some(10.0), Some(48.0))
        .radius(panel_r)
        .fill(l.surface)
        .on_background_press(|_: &mut State| {})
        .transition(if reduced_motion {
            Transition::none()
        } else {
            Transition::offset(0.0, 6.0).combined(Transition::opacity())
        })
        .child(scroll);

    card = if l.dark {
        card.edge(l.border_notice).shade(l.shadow_page)
    } else {
        card.border(1.0, Color::BLACK.alpha(0.055))
            .shadow(6.0, 22.0, color("#162331").alpha(0.075))
            .shadow(1.0, 4.0, Color::BLACK.alpha(0.06))
    };
    Some(card)
}

/// Inline custom colour picker: 2D saturation/brightness square, hue slider, sample swatch,
/// synced `#rgb`/`#rrggbb` input, Apply button, and validation alert.
fn custom_picker(s: &State, l: &Look, field_w: f32, shown_hex: &str, reduced_motion: bool) -> El {
    let p = &s.appearance;
    let draft_color = color(shown_hex);
    let field_border = if l.dark { Color::WHITE.alpha(0.14) } else { Color::BLACK.alpha(0.08) };
    let sv_px = sv_pixels(p.h);

    let thumb_x = (p.s.clamp(0.0, 1.0) * field_w) - 6.5;
    let thumb_y = ((1.0 - p.v.clamp(0.0, 1.0)) * FIELD_HEIGHT) - 6.5;

    let sv_surface = el()
        .w_full()
        .h_full()
        .radius(7.0)
        .pixels(&sv_px)
        .border(1.0, field_border);

    let sv_thumb = el()
        .key("appearance-field-thumb")
        .inert()
        .instant_changes()
        .size(13.0, 13.0)
        .radius(6.5)
        .fill(draft_color)
        .border(2.0, Color::WHITE)
        .shadow(0.0, 3.0, Color::BLACK.alpha(0.50))
        .absolute(thumb_x, thumb_y);

    let field = el()
        .key("appearance-field")
        .role("slider")
        .label("Saturation and brightness. Use arrow keys.")
        .focusable(true)
        .w_full()
        .h(FIELD_HEIGHT)
        .radius(7.0)
        .cursor(Cursor::Crosshair)
        .on_drag(|s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
            let w = d.w.max(1.0);
            let h = d.h.max(1.0);
            match d.phase {
                Phase::Down => {
                    s.appearance.drag_origin = Some((s.appearance.h, s.appearance.s, s.appearance.v));
                    s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(true));
                    tx.focus("appearance-field", false);
                    s.appearance.s = (d.x / w).clamp(0.0, 1.0);
                    s.appearance.v = (1.0 - d.y / h).clamp(0.0, 1.0);
                    s.appearance.paint(true);
                    tx.instant();
                }
                Phase::Move => {
                    s.appearance.s = (d.x / w).clamp(0.0, 1.0);
                    s.appearance.v = (1.0 - d.y / h).clamp(0.0, 1.0);
                    s.appearance.paint(true);
                    tx.instant();
                }
                Phase::Up => {
                    if let Some((oh, os, ov)) = s.appearance.drag_origin.take() {
                        s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(false));
                        if d.cancelled() {
                            s.appearance.h = oh;
                            s.appearance.s = os;
                            s.appearance.v = ov;
                            s.appearance.paint(true);
                        }
                    }
                    tx.instant();
                }
            }
        })
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            let step = if ev.mods.shift { 0.05 } else { 0.01 };
            match ev.key {
                Key::Left => s.appearance.s = (s.appearance.s - step).clamp(0.0, 1.0),
                Key::Right => s.appearance.s = (s.appearance.s + step).clamp(0.0, 1.0),
                Key::Up => s.appearance.v = (s.appearance.v + step).clamp(0.0, 1.0),
                Key::Down => s.appearance.v = (s.appearance.v - step).clamp(0.0, 1.0),
                Key::Escape => {
                    s.close_appearance_picker();
                    tx.focus("swatch-own", true);
                    tx.animated();
                    return true;
                }
                _ => return false,
            }
            s.appearance.paint(true);
            tx.instant();
            true
        })
        .child(sv_surface)
        .child(sv_thumb);

    let hue_t = (p.h / 360.0).clamp(0.0, 1.0);
    let hue_thumb_x = hue_t * (field_w - HUE_THUMB).max(0.0);
    let hue_track = el()
        .w_full()
        .h(10.0)
        .radius(5.0)
        .pixels(hue_pixels())
        .border(1.0, field_border)
        .absolute(0.0, 4.0);

    let hue_thumb = el()
        .key("appearance-hue-thumb")
        .inert()
        .instant_changes()
        .size(HUE_THUMB, HUE_THUMB)
        .radius(HUE_THUMB * 0.5)
        .fill(p.pure_hue_color())
        .border(2.0, Color::WHITE)
        .shadow(1.0, 4.0, Color::BLACK.alpha(0.38))
        .absolute(hue_thumb_x, (18.0 - HUE_THUMB) * 0.5);

    let hue_slider = el()
        .key("appearance-hue")
        .role("slider")
        .label("Hue")
        .focusable(true)
        .w_full()
        .h(18.0)
        .cursor(Cursor::Pointer)
        .on_drag(|s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
            let span = (d.w - HUE_THUMB).max(1.0);
            let sample = |x: f32| (((x - HUE_THUMB * 0.5) / span).clamp(0.0, 1.0)) * 360.0;
            match d.phase {
                Phase::Down => {
                    s.appearance.drag_origin = Some((s.appearance.h, s.appearance.s, s.appearance.v));
                    s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(true));
                    tx.focus("appearance-hue", false);
                    s.appearance.h = sample(d.x);
                    s.appearance.paint(true);
                    tx.instant();
                }
                Phase::Move => {
                    s.appearance.h = sample(d.x);
                    s.appearance.paint(true);
                    tx.instant();
                }
                Phase::Up => {
                    if let Some((oh, os, ov)) = s.appearance.drag_origin.take() {
                        s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(false));
                        if d.cancelled() {
                            s.appearance.h = oh;
                            s.appearance.s = os;
                            s.appearance.v = ov;
                            s.appearance.paint(true);
                        }
                    }
                    tx.instant();
                }
            }
        })
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            let step = if ev.mods.shift { 15.0 } else { 1.0 };
            match ev.key {
                Key::Left | Key::Down => s.appearance.h = (s.appearance.h - step).clamp(0.0, 360.0),
                Key::Right | Key::Up => s.appearance.h = (s.appearance.h + step).clamp(0.0, 360.0),
                Key::Home => s.appearance.h = 0.0,
                Key::End => s.appearance.h = 360.0,
                Key::Escape => {
                    s.close_appearance_picker();
                    tx.focus("swatch-own", true);
                    tx.animated();
                    return true;
                }
                _ => return false,
            }
            s.appearance.paint(true);
            tx.instant();
            true
        })
        .child(hue_track)
        .child(hue_thumb);

    let err_color = if l.dark { l.danger_tone().ink } else { color("#9B342C") };
    let input_bg = if l.dark { l.wash(0.08) } else { color("#FAFAFA") };
    let input_border = if p.error {
        err_color
    } else if l.dark {
        l.line
    } else {
        color("#DDDDDD")
    };
    let apply_bg = if l.dark { l.ink } else { color("#222222") };
    let apply_hover = if l.dark { l.ink.alpha(0.86) } else { color("#444444") };
    let apply_fg = if l.dark { l.surface } else { Color::WHITE };

    let sample = el()
        .key("appearance-sample")
        .size(28.0, 28.0)
        .radius(7.0)
        .fill(draft_color)
        .border(1.0, field_border)
        .shrink_by(0.0);

    let hex_field = row()
        .grow(1.0)
        .min_w(0.0)
        .h(28.0)
        .px(7.0)
        .center_y()
        .radius(7.0)
        .fill(input_bg)
        .border(1.0, input_border)
        .child(
            text_input(&p.hex_input, l.font(12.0, 450.0).family(Family::SystemMono))
                .key("appearance-hex-input")
                .single_line()
                .label("Custom hex colour")
                .placeholder("#A1B2C3", l.muted.alpha(0.65))
                .color(l.ink)
                .caret(l.accent, l.accent.alpha(0.30))
                .grow(1.0)
                .min_w(0.0)
                .h(24.0)
                .align_y(rune::Align::Center)
                .on_edit(|s: &mut State| &mut s.appearance.hex_input)
                .on_input_change(|s: &mut State, _tx| s.appearance.on_hex_edited())
                .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                    Key::Enter => {
                        apply_custom_picker(s, tx);
                        true
                    }
                    Key::Escape => {
                        s.close_appearance_picker();
                        tx.focus("swatch-own", true);
                        tx.animated();
                        true
                    }
                    _ => false,
                }),
        );

    let apply_btn = row()
        .key("appearance-apply")
        .role("button")
        .label("Apply")
        .focusable(true)
        .press_on_return()
        .h(28.0)
        .px(11.0)
        .center()
        .radius(7.0)
        .fill(apply_bg)
        .hover_fill(apply_hover)
        .cursor(Cursor::Pointer)
        .shrink_by(0.0)
        .on_press(|s: &mut State, tx: &mut rune::Tx| apply_custom_picker(s, tx))
        .child(text("Apply").font(l.font(12.0, 550.0)).color(apply_fg));

    let form_row = row().key("appearance-form").w_full().gap(6.0).center_y().child(sample).child(hex_field).child(apply_btn);

    let mut box_el = col()
        .key("appearance-picker")
        .w_full()
        .gap(9.0)
        .transition(if reduced_motion { Transition::none() } else { Transition::opacity() })
        .child(field)
        .child(hue_slider)
        .child(form_row);

    if p.error {
        box_el = box_el.child(
            text("Enter 3 or 6 hex digits.")
                .key("appearance-error")
                .role("alert")
                .font(l.font(11.0, 500.0))
                .color(err_color)
                .px(2.0),
        );
    }
    box_el
}

/// One round swatch: filled with its colour, ringed in a deeper shade of it when selected.
#[allow(clippy::too_many_arguments)]
fn swatch(
    l: &Look,
    key: String,
    label: &str,
    c: Color,
    dot_edge: (f32, Color),
    ring: Color,
    on: bool,
    expanded: bool,
    mark: Option<(&str, Color)>,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let mut dot = row().size(18.0, 18.0).radius(9.0).center().fill(c).edge(dot_edge);
    if let Some((m, mc)) = mark {
        dot = dot.child(text(m.to_string()).font(l.font(11.5, 580.0)).color(mc));
    }
    let mut btn = row()
        .key(key)
        .role("radio")
        .checked(on)
        .focusable(true)
        .press_on_return()
        .label(label.to_string())
        .size(25.0, 25.0)
        .center()
        .radius(12.5)
        .cursor(Cursor::Pointer)
        .edge(if on { (1.5, ring) } else { (1.5, ring.alpha(0.0)) })
        .hover_fill(l.wash(0.06))
        .on_press(f)
        .child(dot);
    if expanded {
        btn = btn.expanded(true);
        if !on {
            btn = btn.fill(l.wash(0.08));
        }
    }
    btn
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

    #[test]
    fn hsv_rgb_hex_roundtrip_and_achromatic_hue_preservation() {
        let air = Theme::default_theme();
        for hex in &air.spaces {
            let mut p = PickerState::default();
            p.h = 142.0;
            assert!(p.sync_from_hex(hex, true), "palette hex {hex} should parse");
            p.paint(true);
            assert_eq!(p.draft.as_deref(), Some(hex.as_str()), "exact roundtrip for {hex}");
            assert_eq!(p.hex_input.text, *hex);
        }
        // Achromatic picks (Grey, White, Black, 3-digit #fff/#000) preserve the existing hue.
        for achromatic in ["#C8C8C8", "#FFFFFF", "#000000", "#fff", "#000", "808080"] {
            let mut p = PickerState::default();
            p.h = 142.0;
            assert!(p.sync_from_hex(achromatic, false), "{achromatic} should parse");
            assert!((p.h - 142.0).abs() < 1e-4, "hue drifted on {achromatic}: {}", p.h);
            assert_eq!(p.s, 0.0);
        }
        assert_eq!(normalize_hex_input(" #a1b "), Some("#AA11BB".into()));
        assert_eq!(normalize_hex_input("f2a65a"), Some("#F2A65A".into()));
        for bad in ["", "#", "#12", "#1234", "#12345", "#1234567", "#GGGGGG", "blue"] {
            assert_eq!(normalize_hex_input(bad), None, "{bad:?} must be rejected");
        }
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
        let mut rt = app_rt((1320.0, 860.0), |s| s.appearance_open = true);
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
        assert!(rt.state.appearance_open);
        assert!(rt.state.appearance.open);
        assert!(!rt.state.bar.open);
        assert_eq!(rt.state.appearance.hex_input.text, "#8CCB9B");

        // Essential behaviour: while picker is open, clicking ANY recommended swatch keeps the
        // picker open, stays transient, and updates selection, HSV, hex, sample & live tint.
        for &idx in &SWATCH_ORDER {
            let expected_hex = rt.state.theme.space_color(idx).to_string();
            let prev_hue = rt.state.appearance.h;
            click_el(&mut rt, &format!("swatch-{idx}"));
            assert!(rt.state.appearance.open, "picker must stay open after clicking swatch {idx}");
            assert_eq!(rt.state.b.current().hue, 2, "persisted hue must stay untouched during preview");
            assert_eq!(rt.state.b.current().color, None, "persisted colour must stay untouched");
            assert!(!rt.state.dirty, "preview click must not mark session dirty");
            assert_eq!(rt.state.appearance.draft.as_deref(), Some(expected_hex.as_str()));
            assert_eq!(rt.state.appearance.hex_input.text, expected_hex);
            assert_eq!(preview_colour(&rt.state).as_deref(), Some(expected_hex.as_str()));
            if idx == lointain_core::theme::DEFAULT_SPACE_HUE {
                assert!((rt.state.appearance.h - prev_hue).abs() < 1e-3, "Grey must preserve prior hue");
            }
            let selected_text = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some("appearance-selected") && !e.exiting)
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
        assert!((rt.state.appearance.s - 0.75).abs() < 0.03, "s = {}", rt.state.appearance.s);
        assert!((rt.state.appearance.v - 0.80).abs() < 0.03, "v = {}", rt.state.appearance.v);
        assert_eq!(rt.state.appearance.draft.as_deref(), Some(rt.state.appearance.hex_input.text.as_str()));

        // Arrow keys on focused SV field nudge S/V smoothly.
        let s_before = rt.state.appearance.s;
        let v_before = rt.state.appearance.v;
        press_key(&mut rt, Key::Right);
        press_key(&mut rt, Key::Up);
        assert!((rt.state.appearance.s - (s_before + 0.01)).abs() < 1e-4);
        assert!((rt.state.appearance.v - (v_before + 0.01)).abs() < 1e-4);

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
        assert!((rt.state.appearance.h - 180.0).abs() < 3.0, "h = {}", rt.state.appearance.h);

        // First Escape cancels draft and restores exact prior colour (Green), keeping popover open.
        press_key(&mut rt, Key::Escape);
        assert!(rt.state.appearance_open, "first Esc keeps popover open");
        assert!(!rt.state.appearance.open, "first Esc closes inline custom picker");
        assert_eq!(preview_colour(&rt.state), None);
        assert_eq!(rt.state.b.current().hue, 2);
        assert_eq!(rt.state.b.current().color, None);

        // Second Escape closes the popover itself.
        press_key(&mut rt, Key::Escape);
        assert!(!rt.state.appearance_open, "second Esc closes popover");

        // Reopen -> `#` -> click Blue swatch -> Apply preserves Palette(0) identity!
        click_el(&mut rt, "appearance-button");
        click_el(&mut rt, "swatch-own");
        click_el(&mut rt, "swatch-0");
        click_el(&mut rt, "appearance-apply");
        assert!(rt.state.appearance_open, "Apply keeps popover open");
        assert!(!rt.state.appearance.open, "Apply closes inline custom picker");
        assert_eq!(rt.state.b.current().hue, 0, "palette index preserved");
        assert_eq!(rt.state.b.current().color, None, "palette identity preserved without Own override");

        // Invalid hex shows inline validation alert and refuses to commit; valid #rgb commits.
        click_el(&mut rt, "swatch-own");
        rt.state.appearance.hex_input = TextEdit::new("#12");
        rt.frame(1.0);
        click_el(&mut rt, "appearance-apply");
        assert!(rt.state.appearance.error, "invalid hex triggers validation alert");
        assert!(rt.state.appearance.open, "picker stays open on validation error");
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("appearance-error") && !e.exiting));
        assert_eq!(rt.state.b.current().hue, 0);

        rt.state.appearance.hex_input = TextEdit::new("#f2a");
        rt.state.appearance.on_hex_edited();
        rt.frame(1.0);
        assert!(!rt.state.appearance.error, "valid hex clears error");
        assert_eq!(preview_colour(&rt.state).as_deref(), Some("#FF22AA"));
        click_el(&mut rt, "appearance-apply");
        assert!(!rt.state.appearance.open);
        assert_eq!(rt.state.b.current().color.as_deref(), Some("#FF22AA"));
    }

    #[test]
    fn transient_draft_never_leaks_across_outside_click_space_switch_private_or_sidebar_hide() {
        let mut rt = app_rt((1320.0, 860.0), |s| s.appearance_open = true);
        let personal = rt.state.b.spaces[0].id;
        let work = rt.state.b.spaces[1].id;

        // Outside click closes popover and discards draft.
        click_el(&mut rt, "swatch-own");
        rt.state.appearance.sync_from_hex("#FF5500", true);
        rt.frame(1.0);
        assert_eq!(preview_colour(&rt.state).as_deref(), Some("#FF5500"));
        rt.pointer_move(800.0, 400.0);
        rt.pointer_down(800.0, 400.0);
        rt.pointer_up(800.0, 400.0);
        rt.frame(1.0);
        assert!(!rt.state.appearance_open);
        assert!(!rt.state.appearance.open);
        assert_eq!(preview_colour(&rt.state), None);
        assert_eq!(rt.state.b.space(personal).unwrap().color, None);

        // Space switch discards draft without leaking to either space.
        click_el(&mut rt, "appearance-button");
        click_el(&mut rt, "swatch-own");
        rt.state.appearance.sync_from_hex("#FF5500", true);
        rt.frame(1.0);
        click_el(&mut rt, &format!("space-{}", work.0));
        assert_eq!(rt.state.b.active_space, work);
        assert!(!rt.state.appearance.open);
        assert_eq!(preview_colour(&rt.state), None);
        assert_eq!(rt.state.b.space(personal).unwrap().color, None);
        assert_eq!(rt.state.b.space(work).unwrap().color, None);

        // Entering Private discards draft and hides swatches.
        click_el(&mut rt, &format!("space-{}", personal.0));
        click_el(&mut rt, "swatch-own");
        rt.state.appearance.sync_from_hex("#FF5500", true);
        rt.frame(1.0);
        rt.update(|s, _| s.open_private());
        rt.frame(1.0);
        assert!(rt.state.b.in_private());
        assert!(!rt.state.appearance.open);
        assert_eq!(preview_colour(&rt.state), None);
        assert!(rt.elements().iter().all(|e| e.key.as_deref() != Some("swatches")));

        // Hiding sidebar closes popover & discards draft.
        rt.update(|s, _| s.end_private());
        rt.frame(1.0);
        click_el(&mut rt, "swatch-own");
        rt.state.appearance.sync_from_hex("#FF5500", true);
        rt.frame(1.0);
        rt.update(|s, tx| s.run(lointain_core::commands::Action::ToggleSidebar, tx));
        rt.frame(1.0);
        assert!(!rt.state.sidebar);
        assert!(!rt.state.appearance_open);
        assert!(!rt.state.appearance.open);
        assert_eq!(preview_colour(&rt.state), None);
    }

    #[test]
    fn popover_fits_compact_720x480_right_sidebar_and_labelled_transparency_segments() {
        for side in ["left", "right"] {
            for size in [(1320.0, 860.0), (720.0, 480.0)] {
                for mode in ["closed", "custom", "error", "private"] {
                    let mut rt = app_rt(size, |s| {
                        s.config.sidebar.side = side.into();
                        s.appearance_open = true;
                        match mode {
                            "custom" => {
                                s.appearance.open_for(s.b.active_space, "#C8C8C8");
                                s.appearance.sync_from_hex("#6E9AE8", true);
                            }
                            "error" => {
                                s.appearance.open_for(s.b.active_space, "#C8C8C8");
                                s.appearance.hex_input = TextEdit::new("#12");
                                s.appearance.error = true;
                            }
                            "private" => {
                                s.b.open_private("Private");
                            }
                            _ => {}
                        }
                    });
                    rt.set_system_reduced_motion(true);
                    rt.frame(1.0);
                    let elems = rt.elements();
                    let sidebar = elems.iter().find(|e| e.key.as_deref() == Some("sidebar") && !e.exiting).expect("sidebar").rect;
                    let panel = elems.iter().find(|e| e.key.as_deref() == Some("appearance") && !e.exiting).expect("panel").rect;
                    let spaces = elems.iter().find(|e| e.key.as_deref() == Some("spaces") && !e.exiting).expect("spaces").rect;
                    assert!(panel[0] >= sidebar[0] - 0.5 && panel[0] + panel[2] <= sidebar[0] + sidebar[2] + 0.5, "{side} {size:?} {mode}: panel X overflow");
                    assert!(panel[1] >= -0.5, "{side} {size:?} {mode}: panel top clipped: {panel:?}");
                    assert!(panel[1] + panel[3] <= spaces[1] + 0.5, "{side} {size:?} {mode}: panel {panel:?} overlaps spaces bar {spaces:?}");

                    // Labelled None/Low/Medium/High transparency segments exist and stay inside panel.
                    for (name, label) in [("none", "None"), ("low", "Low"), ("medium", "Medium"), ("high", "High")] {
                        let seg = elems
                            .iter()
                            .find(|e| e.key.as_deref() == Some(&format!("glass-{name}")) && !e.exiting)
                            .unwrap_or_else(|| panic!("{side} {size:?} {mode}: missing glass-{name}"));
                        assert!(seg.rect[2] >= 36.0, "{side} {size:?} {mode}: glass-{name} too narrow: {:?}", seg.rect);
                        assert!(
                            elems.iter().any(|e| e.path.starts_with(&seg.path) && e.text.as_deref() == Some(label)),
                            "{side} {size:?} {mode}: glass-{name} missing visible label {label}"
                        );
                    }
                }
            }
        }
    }
}
