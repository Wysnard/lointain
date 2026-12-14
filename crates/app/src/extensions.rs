//! Extensions: Phi-style pinned tiles in the sidebar, compact buttons in the collapsed top strip,
//! and first-class commands in the command bar. Clicking an extension toggles an Arc-style floating
//! popup window over the active page by default (`sidebar.extension_open = "popover"`), or opens
//! its full extension page in a reused tab when `sidebar.extension_open = "tab"`.
//!
//! Cut: delete this file and its `mod extensions;` line in lib.rs; in state.rs drop the
//! `extensions::commands` line in `results`, the `extensions::run` call in `choose`, and the
//! `extensions`, `extension_icons` and `popover` fields; in view.rs drop `extensions::tiles` and
//! `extensions::strip_buttons`. Content scripts and background pages keep working.

use std::path::Path;

use lointain_core::commands::ModCommand;
use sha2::{Digest, Sha256};

use crate::state::State;

const PREFIX: &str = "ext:";

#[derive(Clone, Debug, PartialEq)]
pub struct Extension {
    pub id: String,
    pub name: String,
    /// The page to open, relative to the extension: its popup, else its options page.
    pub page: Option<String>,
    /// Whether `page` is the toolbar popup (opened over the page) rather than an options page.
    pub popup: bool,
    /// Its toolbar icon (the largest PNG up to 64 px), read once at start.
    pub icon: Option<std::path::PathBuf>,
}

/// Chromium's id for an unpacked extension: SHA-256 of its absolute path, the first 32 hex
/// digits written with the letters a to p.
pub fn unpacked_id(path: &Path) -> String {
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let hash = Sha256::digest(path.to_string_lossy().as_bytes());
    hash.iter().take(16).flat_map(|b| [b >> 4, b & 15]).map(|n| (b'a' + n) as char).collect()
}

/// Reads a single unpacked extension folder's manifest.json with the given Chromium extension id.
fn read_one(p: &Path, id: String) -> Option<Extension> {
    let m: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(p.join("manifest.json")).ok()?).ok()?;
    let s = |v: &serde_json::Value| v.as_str().map(str::to_string);
    let name = s(&m["name"])
        .and_then(|n| match n.strip_prefix("__MSG_").and_then(|k| k.strip_suffix("__")) {
            Some(key) => localized(p, s(&m["default_locale"]).as_deref().unwrap_or("en"), key),
            None => Some(n),
        })
        .unwrap_or_else(|| p.file_name().unwrap_or_default().to_string_lossy().into_owned());
    let popup = s(&m["action"]["default_popup"]).or_else(|| s(&m["browser_action"]["default_popup"])).filter(|p| !p.is_empty());
    let side_panel = s(&m["side_panel"]["default_path"]).filter(|p| !p.is_empty());
    let options = s(&m["options_ui"]["page"]).or_else(|| s(&m["options_page"])).filter(|p| !p.is_empty());
    let is_popup = popup.is_some();
    let page = popup.or(side_panel).or(options);
    Some(Extension { id, name, page, popup: is_popup, icon: icon_file(p, &m) })
}

/// Reads each folder's manifest.json. Folders without one are skipped (main reports them).
pub fn read(paths: &[std::path::PathBuf]) -> Vec<Extension> {
    paths.iter().filter_map(|p| read_one(p, unpacked_id(p))).collect()
}

/// Reads enabled extensions installed in Chromium's profile (`Profile/Default/Secure Preferences`
/// and `Preferences`), such as Chrome Web Store installs and `chrome://extensions` unpacked loads.
/// Built-in Chromium component extensions (PDF viewer, etc.) and disabled extensions are skipped.
pub fn read_profile(profile_dir: &Path) -> Vec<Extension> {
    read_profile_with_paths(profile_dir).into_iter().map(|(e, _)| e).collect()
}

fn is_chromium_ext_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

fn version_sort_key(name: &str) -> (Vec<u64>, String) {
    let nums = name
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    (nums, name.to_string())
}

fn read_profile_with_paths(profile_dir: &Path) -> Vec<(Extension, std::path::PathBuf)> {
    let default_dir = profile_dir.join("Default");
    let ext_root = default_dir.join("Extensions");
    let mut found_ids = std::collections::HashSet::new();
    let mut excluded = std::collections::HashSet::new();
    let mut found: Vec<(String, Extension, std::path::PathBuf)> = vec![];

    for prefs_name in ["Secure Preferences", "Preferences"] {
        let Ok(text) = std::fs::read_to_string(default_dir.join(prefs_name)) else { continue };
        let Ok(root) = serde_json::from_str::<serde_json::Value>(&text) else { continue };
        let Some(settings) = root.get("extensions").and_then(|e| e.get("settings")).and_then(|s| s.as_object()) else {
            continue;
        };
        for (id, entry) in settings {
            if found_ids.contains(id) || excluded.contains(id) {
                continue;
            }
            // Chromium ManifestLocation: 5 = component (PDF viewer, etc.), 10 = external component.
            // Only exclude when explicitly marked as a component; a partial prefs entry with no
            // `location` or `path` must still fall through to the Extensions/ directory scan.
            if entry.get("location").and_then(|v| v.as_i64()).is_some_and(|loc| matches!(loc, 5 | 10)) {
                excluded.insert(id.clone());
                continue;
            }
            // Skip explicitly disabled, uninstalled, or blocklisted extensions.
            if entry.get("state").and_then(|v| v.as_i64()).is_some_and(|st| st != 1)
                || entry.get("disable_reasons").and_then(|v| v.as_array()).is_some_and(|r| !r.is_empty())
            {
                excluded.insert(id.clone());
                continue;
            }
            let Some(path_str) = entry.get("path").and_then(|v| v.as_str()).filter(|p| !p.is_empty()) else {
                continue;
            };
            let raw_path = Path::new(path_str);
            let dir = if raw_path.is_absolute() { raw_path.to_path_buf() } else { ext_root.join(raw_path) };
            if let Some(ext) = read_one(&dir, id.clone()) {
                found_ids.insert(id.clone());
                let order = entry.get("first_install_time").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let canon = std::fs::canonicalize(&dir).unwrap_or(dir);
                found.push((order, ext, canon));
            }
        }
    }

    // Chromium unpacks newly installed Chrome Web Store extensions under
    // `Profile/Default/Extensions/<id>/<version>/manifest.json` immediately, and may also write
    // partial entries in `Secure Preferences` without `path`/`location`. Pick up any unpacked
    // extension not already loaded and not explicitly excluded as disabled or component-owned.
    if let Ok(ids) = std::fs::read_dir(&ext_root) {
        for id_entry in ids.flatten() {
            let id = id_entry.file_name().to_string_lossy().into_owned();
            if !is_chromium_ext_id(&id) || found_ids.contains(&id) || excluded.contains(&id) {
                continue;
            }
            let id_path = id_entry.path();
            if !id_path.is_dir() {
                continue;
            }
            let mut versions: Vec<((Vec<u64>, String), std::path::PathBuf)> = std::fs::read_dir(&id_path)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
                .filter(|(_, p)| p.is_dir() && p.join("manifest.json").is_file())
                .map(|(name, p)| (version_sort_key(&name), p))
                .collect();
            versions.sort_by(|a, b| b.0.cmp(&a.0));
            if let Some((_, ver_dir)) = versions.into_iter().next()
                && let Some(ext) = read_one(&ver_dir, id.clone())
            {
                found_ids.insert(id);
                let canon = std::fs::canonicalize(&ver_dir).unwrap_or(ver_dir);
                found.push(("~".to_string(), ext, canon));
            }
        }
    }

    // Stable order across reloads: oldest install first, then id.
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    found.into_iter().map(|(_, ext, path)| (ext, path)).collect()
}

/// Reads both startup unpacked extensions (from `config.toml` / `LOINTAIN_EXTENSIONS`) and
/// profile-installed extensions (Chrome Web Store / `chrome://extensions`), deduplicated by id
/// and folder path.
pub fn read_all(unpacked: &[std::path::PathBuf], profile_dir: &Path) -> Vec<Extension> {
    let profile = read_profile_with_paths(profile_dir);
    let mut out = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();

    for p in unpacked {
        let canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        // If Chromium already recorded this unpacked folder in its profile (e.g. an extension with
        // a manifest `key` whose real Chromium id differs from the path hash), use Chromium's id.
        let id = profile.iter().find(|(_, pp)| *pp == canon).map(|(e, _)| e.id.clone()).unwrap_or_else(|| unpacked_id(p));
        if seen_ids.insert(id.clone())
            && let Some(ext) = read_one(p, id)
        {
            out.push(ext);
        }
    }
    for (ext, _) in profile {
        if seen_ids.insert(ext.id.clone()) {
            out.push(ext);
        }
    }
    out
}

/// The icon file to show: the action's icon, else the extension's, the largest up to 64 px.
fn icon_file(dir: &Path, m: &serde_json::Value) -> Option<std::path::PathBuf> {
    let pick = |v: &serde_json::Value| -> Option<String> {
        if let Some(one) = v.as_str() {
            return Some(one.to_string());
        }
        let sizes = v.as_object()?;
        let mut best: Option<(u32, String)> = None;
        for (k, f) in sizes {
            let (Ok(n), Some(f)) = (k.parse::<u32>(), f.as_str()) else { continue };
            let better = match &best {
                None => true,
                Some((b, _)) => (n <= 64 && (n > *b || *b > 64)) || (*b > 64 && n < *b),
            };
            if better {
                best = Some((n, f.to_string()));
            }
        }
        best.map(|(_, f)| f)
    };
    let f = pick(&m["action"]["default_icon"]).or_else(|| pick(&m["browser_action"]["default_icon"])).or_else(|| pick(&m["icons"]))?;
    let path = dir.join(f.trim_start_matches('/'));
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")).then_some(path).filter(|p| p.is_file())
}

/// Decodes the extensions' PNG icons (once, at start).
pub fn load_icons(list: &[Extension]) -> std::collections::HashMap<String, rune::Pixels> {
    let mut out = std::collections::HashMap::new();
    for e in list {
        let Some(path) = &e.icon else { continue };
        match decode_png(path) {
            Some(px) => {
                out.insert(e.id.clone(), px);
            }
            None => eprintln!("lointain: could not read the icon {}", path.display()),
        }
    }
    out
}

fn decode_png(path: &Path) -> Option<rune::Pixels> {
    let file = std::fs::File::open(path).ok()?;
    let mut d = png::Decoder::new(std::io::BufReader::new(file));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
    let mut r = d.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let info = r.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    if w == 0 || h == 0 || w > 512 || h > 512 {
        return None;
    }
    let px = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::GrayscaleAlpha => px.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        _ => return None,
    };
    // Rune takes premultiplied pixels (as CEF's favicons are).
    let pre: Vec<u8> = rgba.chunks(4).flat_map(|c| {
        let a = c[3] as u32;
        [(c[0] as u32 * a / 255) as u8, (c[1] as u32 * a / 255) as u8, (c[2] as u32 * a / 255) as u8, c[3]]
    }).collect();
    Some(rune::Pixels::from_rgba(w, h, pre))
}

/// A `__MSG_key__` name from `_locales/<locale>/messages.json`, as Chromium resolves it
/// (keys match without regard to case).
fn localized(dir: &Path, locale: &str, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("_locales").join(locale).join("messages.json")).ok()?;
    let m: serde_json::Value = serde_json::from_str(&text).ok()?;
    let found = m.as_object()?.iter().find(|(k, _)| k.eq_ignore_ascii_case(key))?.1;
    found["message"].as_str().map(str::to_string).filter(|n| !n.is_empty())
}

/// The full `chrome-extension://<id>/<page>` URL for `e`, if it has a page to open.
pub fn url_for(e: &Extension) -> Option<String> {
    let page = e.page.as_ref()?;
    Some(format!("chrome-extension://{}/{}", e.id, page.trim_start_matches('/')))
}

/// Extracts the extension id from a `chrome-extension://<id>/...` URL.
pub fn extension_id_of_url(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("chrome-extension://")?;
    let id = rest.split('/').next().unwrap_or("");
    (!id.is_empty()).then_some(id)
}

/// Returns an already-open tab in the current space belonging to extension `id`, if any.
/// Never crosses between normal spaces and private browsing.
pub fn existing_tab_in_space(s: &State, id: &str) -> Option<lointain_core::TabId> {
    s.b.current().ordered().find(|&tid| {
        s.b.tab(tid)
            .and_then(|t| extension_id_of_url(&t.url))
            .is_some_and(|ext_id| ext_id == id)
    })
}

/// True when extension `id` is currently active (either its popup panel is open, or its
/// extension page is the active tab in the current space).
pub fn is_active(s: &State, id: &str) -> bool {
    s.popover.as_deref() == Some(id)
        || s.b
            .active_tab()
            .and_then(|t| extension_id_of_url(&t.url))
            .is_some_and(|ext_id| ext_id == id)
}

/// Opens the command bar directly into the Extensions follow-up scope.
pub fn open_bar_scope(s: &mut State, tx: &mut rune::Tx) {
    s.open_bar(crate::state::BarMode::NewTab, tx);
    s.enter_command_scope(lointain_core::scope::CommandScope::Extensions);
}

pub fn commands(s: &State) -> Vec<ModCommand> {
    if s.b.in_private() {
        return vec![];
    }
    s.extensions
        .iter()
        .filter_map(|e| {
            let url = url_for(e)?;
            Some(ModCommand {
                id: format!("{PREFIX}{url}"),
                title: e.name.clone(),
                keywords: "open extension addon plugin popup unlock".into(),
            })
        })
        .collect()
}

/// The extension id behind a command-bar `ext:...` ModCommand id, if any.
pub fn id_for_command<'a>(s: &'a State, id: &str) -> Option<&'a str> {
    let url = id.strip_prefix(PREFIX)?;
    let ext_id = extension_id_of_url(url)?;
    s.extensions.iter().find(|e| e.id == ext_id).map(|e| e.id.as_str())
}

/// The icon of the extension a bar command opens, if it has one.
pub fn icon_for_command<'a>(s: &'a State, id: &str) -> Option<&'a rune::Pixels> {
    let ext_id = id_for_command(s, id)?;
    s.extension_icons.get(ext_id)
}

/// Runs `id` when it is an extension command. False for anything else.
pub fn run(s: &mut State, id: &str) -> bool {
    let Some(url) = id.strip_prefix(PREFIX) else { return false };
    if lointain_core::url::is_extensions(url) {
        s.open_extensions_page();
        return true;
    }
    match extension_id_of_url(url)
        .and_then(|ext_id| s.extensions.iter().find(|e| e.id == ext_id))
        .map(|e| e.id.clone())
    {
        Some(ext) => open(s, &ext),
        None => s.open_tab(url),
    }
    true
}

/// Opens extension `id` as a full page tab in the current space, focusing an existing tab for
/// that extension if one is already open. Sets the tab's initial title to `name` so it never
/// flashes a raw 32-character extension id before Chromium reports a title.
fn open_or_focus_tab(s: &mut State, id: &str, name: &str, url: &str) {
    if s.popover.is_some() {
        s.engine.send(lointain_engine::Command::ClosePopover);
        s.popover = None;
    }
    if let Some(tab) = existing_tab_in_space(s, id) {
        s.select(tab);
    } else if let Some(tab) = s.open_new_tab(url)
        && let Some(t) = s.b.tab_mut(tab)
    {
        t.title = name.to_string();
    }
}

/// Opens extension `id` according to `config.sidebar.extension_open`:
/// - `"popover"` (default): toggles an Arc-style floating popup window over the active page
///   (falling back to a tab when no web page is active, for non-popup extensions, or if Chromium
///   refuses the popup).
/// - `"tab"`: opens or focuses its full `chrome-extension://<id>/<page>` tab in the current space.
pub fn open(s: &mut State, id: &str) {
    if s.config.sidebar.extension_open.eq_ignore_ascii_case("popover") {
        toggle_popup(s, id);
        return;
    }
    let Some(e) = s.extensions.iter().find(|e| e.id == id).cloned() else { return };
    let Some(url) = url_for(&e) else { return };
    open_or_focus_tab(s, &e.id, &e.name, &url);
}

/// Opens extension `id`'s popup over the page on screen, or closes it when it is the one open.
/// With no page on screen (or when the extension has only an options/side-panel page), opens or
/// focuses its extension page tab instead.
pub fn toggle_popup(s: &mut State, id: &str) {
    toggle_popup_at(s, id, None);
}

pub(crate) fn open_tile(s: &mut State, id: &str) {
    if s.config.sidebar.extension_open.eq_ignore_ascii_case("popover") {
        toggle_popup_at(s, id, s.extension_tiles.get(id).copied());
    } else {
        open(s, id);
    }
}

fn toggle_popup_at(s: &mut State, id: &str, tile: Option<[f32; 4]>) {
    let Some(e) = s.extensions.iter().find(|e| e.id == id).cloned() else { return };
    let Some(url) = url_for(&e) else { return };
    if !e.popup {
        open_or_focus_tab(s, &e.id, &e.name, &url);
        return;
    }
    if s.popover.as_deref() == Some(id) {
        s.engine.send(lointain_engine::Command::ClosePopover);
        s.popover = None;
        return;
    }
    let tab = s.b.current().active.filter(|t| s.created.contains(t));
    if tab.is_some() && let Some(rect) = tile {
        let tile = lointain_engine::PopoverTile {
            rect: rect.map(f64::from),
            on_right: crate::view::sidebar_on_right(s),
            reduced_motion: s.peek.reduced_motion.get(),
        };
        s.engine.host(lointain_engine::seam::Host::PopoverTile(tile));
    }
    match tab {
        Some(tab) if s.engine.open_popover(tab.0, &url) => { // sweep: allow, its answer is used; an_extension_popup_opens_over_the_page and extension_buttons_options_and_a_refused_popup check both answers
            eprintln!("lointain: popup of {} over tab {}", e.name, tab.0);
            s.popover = Some(id.to_string());
        }
        _ => open_or_focus_tab(s, &e.id, &e.name, &url),
    }
}

/// Renders an extension's decoded PNG icon, or a crisp borderless monogram badge matching
/// `view::favicon`'s fallback style when no PNG icon exists.
pub fn glyph(s: &State, l: &crate::look::Look, ext_id: &str, name: &str, size: f32) -> rune::El {
    use rune::{el, row, text};
    if let Some(px) = s.extension_icons.get(ext_id) {
        return el().size(size, size).radius((size * 0.22).max(3.0)).pixels(px);
    }
    let letter = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "E".into());
    let c = if s.b.in_private() { crate::private::mark(l) } else { l.space };
    let (bg, fg) = if l.dark {
        (c.alpha(0.24), c)
    } else {
        (crate::look::mix_oklab(l.surface, c, 0.30).alpha(0.92), crate::look::mix_oklab(c, l.ink, 0.58))
    };
    row()
        .size(size, size)
        .center()
        .radius((size * 0.28).max(4.0))
        .fill(bg)
        .child(text(letter).font(l.font((size * 0.56).max(9.5), 700.0)).color(fg))
}

/// The fixed subset of installed extensions shown directly as tiles in the sidebar grid
/// (up to 8; when more than 8 exist, the fixed first 7 plus a `+N` overflow tile). Overflow
/// extensions live as named tab rows when opened so they never duplicate or jump between grid and list.
pub(crate) fn shown_tiles(s: &State) -> (Vec<&Extension>, usize) {
    if s.ext_manager.pins_cleared {
        return (vec![], 0);
    }
    let all: Vec<&Extension> = if !s.config.sidebar.pinned_extensions.is_empty() {
        s.config
            .sidebar
            .pinned_extensions
            .iter()
            .filter_map(|id| s.extensions.iter().find(|e| e.id == *id && e.page.is_some()))
            .collect()
    } else {
        s.extensions.iter().filter(|e| e.page.is_some()).collect()
    };
    if all.is_empty() {
        return (vec![], 0);
    }
    let max_direct = 8usize;
    let limit = if all.len() > max_direct { max_direct - 1 } else { all.len() };
    let shown: Vec<&Extension> = all.iter().take(limit).copied().collect();
    let more = all.len().saturating_sub(shown.len());
    (shown, more)
}

/// True when `tab_id` is an extension page tab represented by a fixed slot in the sidebar's
/// Phi-style tile grid (first 8 when ≤ 8 extensions exist, else first 7; never swaps on active,
/// and never hides in Private browsing or when the tab is in a split). Zero heap allocation.
pub fn is_tile_owned_tab(s: &State, tab_id: lointain_core::TabId) -> bool {
    if !s.config.sidebar.extensions || s.extensions.is_empty() || s.b.in_private() || s.ext_manager.pins_cleared {
        return false;
    }
    if s.b.current().split_of(tab_id).is_some() {
        return false;
    }
    let Some(ext_id) = s.b.tab(tab_id).and_then(|t| extension_id_of_url(&t.url)) else {
        return false;
    };
    if !s.config.sidebar.pinned_extensions.is_empty() {
        let total = s.config.sidebar.pinned_extensions.iter().filter(|id| s.extensions.iter().any(|e| e.id == **id && e.page.is_some())).count();
        let fixed_limit = if total > 8 { 7 } else { 8 };
        return s.config.sidebar.pinned_extensions.iter().filter(|id| s.extensions.iter().any(|e| e.id == **id && e.page.is_some())).take(fixed_limit).any(|id| id == ext_id);
    }
    let total = s.extensions.iter().filter(|e| e.page.is_some()).count();
    let fixed_limit = if total > 8 { 7 } else { 8 };
    s.extensions.iter().filter(|e| e.page.is_some()).take(fixed_limit).any(|e| e.id == ext_id)
}

/// Phi-style pinned-tile grid for installed extensions in the sidebar.
/// Matches `view::pin_tile` proportions, radius, wash, and active highlight ring.
/// Hidden in Private browsing (Chromium disables extensions in off-the-record profiles).
/// Shows up to 8 tiles (2 rows of 4); when more than 8 are installed, shows 7 plus a `+N` tile
/// that opens `CommandScope::Extensions` in the command bar.
pub fn tiles(s: &State, l: &crate::look::Look) -> Option<rune::El> {
    use rune::{Cursor, Tx, el, icon, row, text};
    if !s.config.sidebar.extensions || s.b.in_private() {
        return None;
    }
    let (shown, more) = shown_tiles(s);
    if shown.is_empty() {
        return None;
    }
    let mut cells: Vec<rune::El> = Vec::with_capacity(shown.len() + usize::from(more > 0));
    let active_color = l.space;
    let open_pill_color = if l.dark {
        active_color
    } else {
        crate::look::mix_oklab(active_color, l.ink, 0.36)
    };
    for e in shown {
        let active = is_active(s, &e.id);
        let open_tab = existing_tab_in_space(s, &e.id);
        let open_bg = !active && open_tab.is_some();
        let hovered = s.hovered_ext.as_deref() == Some(e.id.as_str()) && s.dragging().is_none();
        let id = e.id.clone();
        let hover_id = e.id.clone();
        let tile_id = e.id.clone();
        let mut tile = row()
            .key(format!("ext-{}", e.id))
            .role("button")
            .label(e.name.clone())
            .h(42.0)
            .w_full()
            .center()
            .radius(s.theme.radius.control + 1.0)
            .cursor(Cursor::Pointer)
            .on_drawn_layout(move |s: &mut State, rect| {
                let rect = crate::sidebar_peek::to_main_rect(s, rect);
                s.extension_tiles.insert(tile_id.clone(), rect);
            })
            .on_hover_change(move |s: &mut State, inside: bool, _tx: &mut Tx| {
                if inside {
                    s.hovered_ext = Some(hover_id.clone());
                } else if s.hovered_ext.as_deref() == Some(hover_id.as_str()) {
                    s.hovered_ext = None;
                }
            })
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                open_tile(s, &id);
                tx.animated();
            })
            .child(glyph(s, l, &e.id, &e.name, 20.0));
        if open_bg {
            // Crisp macOS/Phi-style bottom pill indicator when this extension's tab is open in the background.
            tile = tile.child(
                el().key(format!("ext-dot-{}", e.id))
                    .pin(None, None, None, Some(3.0))
                    .size(12.0, 2.5)
                    .radius(1.25)
                    .fill(open_pill_color),
            );
        }
        if let Some(tid) = open_tab
            && hovered
        {
            // Hover close button so open extension tabs can be closed directly by mouse.
            let close_name = e.name.clone();
            tile = tile.child(
                row()
                    .key(format!("ext-close-{}", e.id))
                    .role("button")
                    .label(format!("Close {close_name}"))
                    .pin(None, Some(2.0), Some(2.0), None)
                    .size(16.0, 16.0)
                    .center()
                    .radius(4.0)
                    .fill(l.surface.alpha(0.92))
                    .hover_fill(l.wash(0.16))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut State| s.close(tid))
                    .child(icon(&crate::icons::CLOSE, 10.0).color(l.muted)),
            );
        }
        tile = if s.popover.as_deref() == Some(e.id.as_str()) {
            let ring = crate::look::mix_oklab(active_color, l.ink, 0.36);
            tile.fill(active_color.alpha(0.36)).border(2.0, ring)
        } else if active {
            tile.fill(active_color.alpha(if s.b.in_private() { 0.20 } else { 0.22 }))
                .border(1.5, active_color.alpha(0.70))
        } else {
            tile.fill(l.wash(0.06)).hover_fill(l.wash(0.10))
        };
        cells.push(
            el().key(format!("ext-cell-{}", e.id))
                .grow(1.0)
                .min_w(crate::drag::PIN_CELL)
                .padding(3.0)
                .child(tile),
        );
    }
    if more > 0 {
        let overflow = row()
            .key("ext-more")
            .role("button")
            .label(format!("{more} more extensions"))
            .h(42.0)
            .w_full()
            .center()
            .radius(s.theme.radius.control + 1.0)
            .fill(l.wash(0.05))
            .hover_fill(l.wash(0.10))
            .cursor(Cursor::Pointer)
            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                open_bar_scope(s, tx);
            })
            .child(text(format!("+{more}")).font(l.font(12.0, 650.0)).color(l.muted));
        cells.push(
            el().key("ext-cell-more")
                .grow(1.0)
                .min_w(crate::drag::PIN_CELL)
                .padding(3.0)
                .child(overflow),
        );
    }
    Some(row().key("extensions").w_full().flex_wrap().mx(-3.0).my(-3.0).children(cells))
}

/// Compact extension buttons for the collapsed top titlebar strip (when the sidebar is hidden).
/// Hidden in Private browsing. Shows up to 4 icons directly; past 4 shows 3 plus `+N`.
pub fn strip_buttons(s: &State, l: &crate::look::Look) -> Vec<rune::El> {
    use rune::{Cursor, row, text};
    if !s.config.sidebar.extensions || s.b.in_private() {
        return vec![];
    }
    let mut out = vec![];
    let (shown, more) = crate::ext_manager::toolbar_extensions(s);
    let active_color = if s.b.in_private() { crate::private::mark(l) } else { l.space };
    for e in shown.iter().copied() {
        let active = is_active(s, &e.id);
        let id = e.id.clone();
        let mut b = row()
            .key(format!("ext-strip-{}", e.id))
            .role("button")
            .label(e.name.clone())
            .size(26.0, 26.0)
            .center()
            .radius((s.theme.radius.control - 3.0).max(4.0))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                open(s, &id);
                tx.animated();
            })
            .child(glyph(s, l, &e.id, &e.name, 16.0));
        b = if active {
            b.fill(active_color.alpha(0.20)).border(1.0, active_color.alpha(0.65))
        } else {
            b.fill(l.wash(0.08)).hover_fill(l.wash(0.14))
        };
        out.push(b);
    }
    if more > 0 {
        out.push(
            row()
                .key("ext-strip-more")
                .role("button")
                .label(format!("{more} more extensions"))
                .h(26.0)
                .px(6.0)
                .center()
                .radius((s.theme.radius.control - 3.0).max(4.0))
                .cursor(Cursor::Pointer)
                .hover_fill(l.wash(0.12))
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    open_bar_scope(s, tx);
                })
                .child(text(format!("+{more}")).font(l.font(11.0, 700.0)).color(l.muted)),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_follows_chromiums_rule_for_unpacked_extensions() {
        // From `printf %s <path> | shasum -a 256 | cut -c1-32 | tr 0-9a-f a-p`. That the rule matches
        // Chromium's own is checked live: check-live.sh run 1 opens the popup at this id.
        let p = Path::new("/Users/someone/Library/Application Support/Lointain/extensions/lointain-hello");
        assert_eq!(unpacked_id(p), "gmdjjkkegdichdefldcloolnhbnmhini");
    }

    #[test]
    fn the_popup_is_the_page_to_open() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../defaults/extensions/lointain-hello");
        let e = read(&[here]);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].name, "Lointain Hello");
        assert_eq!(e[0].page.as_deref(), Some("popup.html"));
        assert!(e[0].popup);
        assert!(e[0].icon.as_ref().is_some_and(|p| p.ends_with("icon48.png")), "{:?}", e[0].icon);
        assert_eq!(load_icons(&e).len(), 1);
    }

    #[test]
    fn an_extension_button_opens_its_page_not_the_address_bar() {
        use rune::{Env, Runtime};
        let mut st = State::demo();
        st.extensions = read(&[Path::new(env!("CARGO_MANIFEST_DIR")).join("../../defaults/extensions/lointain-hello")]);
        let tabs = st.b.tabs.len();
        let key = format!("ext-{}", st.extensions[0].id);
        let mut rt = Runtime::new(st, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let ([x, y, w, h], _) = rt.presented(&key).expect("the button is drawn");
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0);
        // No engine in a test, so the popup falls back to a tab; what matters is that the press
        // reached the button, not the address pill around it.
        assert!(!rt.state.bar.open, "the press opened the address bar");
        assert_eq!(rt.state.b.tabs.len(), tabs + 1);
    }

    #[test]
    fn a_localized_name_is_read_from_its_messages() {
        let dir = std::env::temp_dir().join(format!("lointain-ext-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("_locales/en")).unwrap();
        std::fs::write(dir.join("manifest.json"), r#"{"name":"__MSG_extName__","default_locale":"en","action":{"default_popup":"p.html"}}"#).unwrap();
        std::fs::write(dir.join("_locales/en/messages.json"), r#"{"extName":{"message":"uBlock Origin Lite"}}"#).unwrap();
        assert_eq!(read(&[dir.clone()])[0].name, "uBlock Origin Lite");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn profile_extensions_include_webstore_and_unpacked_and_skip_components_and_disabled() {
        let root = std::env::temp_dir().join(format!("lointain-profile-ext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let default_dir = root.join("Profile/Default");
        let bw_dir = default_dir.join("Extensions/nngceckbapebfimnlniiiahkandclblb/2026.11.1_0");
        let disabled_dir = default_dir.join("Extensions/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/1.0_0");
        let component_dir = root.join("pdf");
        let unpacked_dir = root.join("my-unpacked");

        for d in [&bw_dir, &disabled_dir, &component_dir, &unpacked_dir] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::create_dir_all(bw_dir.join("_locales/en")).unwrap();
        std::fs::write(
            bw_dir.join("manifest.json"),
            r#"{"name":"__MSG_extName__","default_locale":"en","action":{"default_popup":"popup/index.html"}}"#,
        )
        .unwrap();
        std::fs::write(bw_dir.join("_locales/en/messages.json"), r#"{"extName":{"message":"Bitwarden Password Manager"}}"#).unwrap();
        std::fs::write(disabled_dir.join("manifest.json"), r#"{"name":"Disabled Ext","action":{"default_popup":"p.html"}}"#).unwrap();
        std::fs::write(component_dir.join("manifest.json"), r#"{"name":"Chrome PDF Viewer","action":{"default_popup":"p.html"}}"#).unwrap();
        std::fs::write(unpacked_dir.join("manifest.json"), r#"{"name":"Loaded Unpacked","action":{"default_popup":"pop.html"}}"#).unwrap();

        let secure_prefs = serde_json::json!({
            "extensions": {
                "settings": {
                    "nngceckbapebfimnlniiiahkandclblb": {
                        "location": 1,
                        "path": "nngceckbapebfimnlniiiahkandclblb/2026.11.1_0",
                        "disable_reasons": [],
                        "first_install_time": "100"
                    },
                    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa": {
                        "location": 1,
                        "path": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/1.0_0",
                        "disable_reasons": [1],
                        "first_install_time": "200"
                    },
                    "mhjfbmdgcfjbbpaeojofohoefgiehjai": {
                        "location": 5,
                        "path": component_dir.to_string_lossy(),
                        "disable_reasons": []
                    }
                }
            }
        });
        std::fs::write(default_dir.join("Secure Preferences"), secure_prefs.to_string()).unwrap();

        let prefs = serde_json::json!({
            "extensions": {
                "settings": {
                    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb": {
                        "location": 4,
                        "path": unpacked_dir.to_string_lossy(),
                        "state": 1,
                        "first_install_time": "300"
                    },
                    "cccccccccccccccccccccccccccccccc": {
                        "location": 4,
                        "path": unpacked_dir.to_string_lossy(),
                        "state": 0,
                        "first_install_time": "400"
                    }
                }
            }
        });
        std::fs::write(default_dir.join("Preferences"), prefs.to_string()).unwrap();

        let exts = read_profile(&root.join("Profile"));
        assert_eq!(exts.len(), 2, "got: {exts:?}");
        assert_eq!(exts[0].id, "nngceckbapebfimnlniiiahkandclblb");
        assert_eq!(exts[0].name, "Bitwarden Password Manager");
        assert_eq!(exts[0].page.as_deref(), Some("popup/index.html"));
        assert!(exts[0].popup);
        assert_eq!(exts[1].id, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        assert_eq!(exts[1].name, "Loaded Unpacked");

        // Deduplicates when the same unpacked folder is also passed via config.toml, keeping Chromium's id.
        let combined = read_all(std::slice::from_ref(&unpacked_dir), &root.join("Profile"));
        assert_eq!(combined.len(), 2, "deduplicated: {combined:?}");
        assert_eq!(combined[0].id, "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb");
        assert_eq!(combined[1].id, "nngceckbapebfimnlniiiahkandclblb");

        // State::reload_extensions picks up profile extensions and is a no-op when unchanged.
        let mut st = State::demo();
        st.dir = root.clone();
        assert!(st.reload_extensions(), "first reload finds profile extensions");
        assert_eq!(st.extensions.len(), 2);
        assert!(!st.reload_extensions(), "second reload is a no-op when nothing changed");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unpacked_store_extension_is_detected_before_prefs_flush() {
        let root = std::env::temp_dir().join(format!("lointain-ext-unpacked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let default_dir = root.join("Profile/Default");
        let nord_v1 = default_dir.join("Extensions/fjoaledfpmneenckfbpdfhkmimnjocfa/6.4.0_0");
        let nord_v2 = default_dir.join("Extensions/fjoaledfpmneenckfbpdfhkmimnjocfa/6.10.0_0");
        let disabled_dir = default_dir.join("Extensions/dddddddddddddddddddddddddddddddd/1.0.0_0");
        let temp_dir = default_dir.join("Extensions/Temp/1.0.0_0");
        for d in [&nord_v1, &nord_v2, &disabled_dir, &temp_dir] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(nord_v1.join("manifest.json"), r#"{"name":"NordVPN Old","action":{"default_popup":"old.html"}}"#).unwrap();
        std::fs::write(nord_v2.join("manifest.json"), r#"{"name":"NordVPN","action":{"default_popup":"index.html"}}"#).unwrap();
        std::fs::write(disabled_dir.join("manifest.json"), r#"{"name":"Disabled Ext","action":{"default_popup":"p.html"}}"#).unwrap();
        std::fs::write(temp_dir.join("manifest.json"), r#"{"name":"Temp Partial","action":{"default_popup":"p.html"}}"#).unwrap();

        // Secure Preferences marks `dddd...` as disabled, has a partial entry (no location/path)
        // for NordVPN (as Chromium writes mid-flush), and does not hide NordVPN.
        let secure_prefs = serde_json::json!({
            "extensions": {
                "settings": {
                    "dddddddddddddddddddddddddddddddd": {
                        "location": 1,
                        "path": "dddddddddddddddddddddddddddddddd/1.0.0_0",
                        "state": 0
                    },
                    "fjoaledfpmneenckfbpdfhkmimnjocfa": {
                        "active_bit": true
                    }
                }
            }
        });
        std::fs::write(default_dir.join("Secure Preferences"), secure_prefs.to_string()).unwrap();

        let exts = read_profile(&root.join("Profile"));
        assert_eq!(exts.len(), 1, "only newly unpacked NordVPN should be returned: {exts:?}");
        assert_eq!(exts[0].id, "fjoaledfpmneenckfbpdfhkmimnjocfa");
        assert_eq!(exts[0].name, "NordVPN", "newest version folder (6.10.0_0 > 6.4.0_0) must win");
        assert_eq!(exts[0].page.as_deref(), Some("index.html"));
        assert!(exts[0].popup);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn side_panel_manifest_is_discoverable_and_openable() {
        let dir = std::env::temp_dir().join(format!("lointain-sidepanel-ext-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"name":"Sidekick AI","side_panel":{"default_path":"panel.html"}}"#,
        )
        .unwrap();
        let exts = read(&[dir.clone()]);
        assert_eq!(exts.len(), 1);
        assert_eq!(exts[0].name, "Sidekick AI");
        assert_eq!(exts[0].page.as_deref(), Some("panel.html"));
        assert!(!exts[0].popup);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extension_command_prefix_ranks_top_and_tab_reuse_respects_private_line() {
        use lointain_core::commands::PREFIX;
        let mut st = State::demo();
        let bw_id = "nngceckbapebfimnlniiiahkandclblb";
        st.extensions = vec![Extension {
            id: bw_id.into(),
            name: "Bitwarden Password Manager".into(),
            page: Some("popup/index.html".into()),
            popup: true,
            icon: None,
        }];
        // Typing "bit" matches Bitwarden as a PREFIX hit (score >= PREFIX) at row 0.
        st.bar.query = rune::TextEdit::new("bit");
        let items = st.results();
        assert_eq!(items[0].title, "Bitwarden Password Manager");
        assert!(items[0].score >= PREFIX, "expected PREFIX score, got {}", items[0].score);

        // Default mode opens full extension page tab and reuses it on repeat calls.
        let before = st.b.tabs.len();
        open(&mut st, bw_id);
        assert_eq!(st.b.tabs.len(), before + 1);
        let bw_tab = st.b.current().active.unwrap();
        assert!(is_active(&st, bw_id));
        assert_eq!(existing_tab_in_space(&st, bw_id), Some(bw_tab));

        // Switching to another tab and opening Bitwarden again focuses the same tab (no duplicate).
        let other = st.b.current().tabs[0];
        st.select(other);
        assert!(!is_active(&st, bw_id));
        assert!(is_tile_owned_tab(&st, bw_tab), "open extension tab is owned by its sidebar tile");

        // Typing "bit" while Bitwarden is open in the background must return Bitwarden ONCE
        // as Top Hit (index 0, the clean ext: command row, never a duplicate raw tab row).
        st.bar.query = rune::TextEdit::new("bit");
        let open_items = st.results();
        assert_eq!(open_items[0].title, "Bitwarden Password Manager", "Bitwarden must stay Top Hit when already open: {open_items:?}");
        let bw_rows: Vec<_> = open_items.iter().filter(|it| it.title.contains("Bitwarden")).collect();
        assert_eq!(bw_rows.len(), 1, "Bitwarden must not appear twice when open: {bw_rows:?}");
        assert!(matches!(&bw_rows[0].target, lointain_core::commands::Target::Mod(m) if m.starts_with("ext:")));
        assert!(st.history.iter().all(|h| !h.url.starts_with("chrome-extension://")), "extension URLs stay out of history");

        open(&mut st, bw_id);
        assert_eq!(st.b.current().active, Some(bw_tab));
        assert_eq!(st.b.tabs.len(), before + 1, "must not duplicate open extension tab");

        // ⌘1–9 and ⌃Tab skip tile-owned extension tabs so keyboard indices match the visible sidebar.
        assert!(!st.visible_ordered().contains(&bw_tab), "visible_ordered skips tile-owned extension tab");
        let vis_last = *st.visible_ordered().last().unwrap();
        st.nth_tab(9);
        assert_eq!(st.b.current().active, Some(vis_last));

        // Typing "ext" surfaces installed extensions first (active/open first, then sidebar order) above Search.
        st.bar.query = rune::TextEdit::new("ext");
        let ext_items = st.results();
        assert_eq!(ext_items[0].title, "Bitwarden Password Manager", "typing ext must rank open Bitwarden #1: {ext_items:?}");

        // From another space (Work), typing "bit" ranks the current-space ext: command #1 (above
        // the Personal tab) and replaces any raw extension hash with "<Space> · Extension".
        let work = st.b.spaces[1].id;
        st.switch_space(work);
        st.bar.query = rune::TextEdit::new("bit");
        let cross_items = st.results();
        assert_eq!(cross_items[0].title, "Bitwarden Password Manager");
        assert!(matches!(&cross_items[0].target, lointain_core::commands::Target::Mod(m) if m.starts_with("ext:")), "current-space ext: command must outrank other-space tab: {cross_items:?}");
        for it in &cross_items {
            assert!(!it.subtitle.contains(bw_id), "raw 32-char extension id must never appear in subtitle: {it:?}");
        }

        // Private browsing hides extension tiles and extension commands (off-the-record profile).
        st.open_private();
        assert!(commands(&st).is_empty(), "private browsing omits extension commands");
        assert!(tiles(&st, &crate::view::look(&st)).is_none(), "private browsing hides extension tiles");
        assert!(strip_buttons(&st, &crate::view::look(&st)).is_empty(), "private browsing hides strip buttons");
    }

    #[test]
    fn sidebar_extension_tiles_render_without_overflow_at_desktop_and_min_sizes() {
        use rune::{Env, Runtime};
        for size in [(1320.0, 860.0), (720.0, 480.0)] {
            for count in [1usize, 4, 8, 12] {
                let mut st = State::demo();
                st.extensions = (0..count)
                    .map(|i| Extension {
                        id: format!("{i:0>32}"),
                        name: format!("Extension {i}"),
                        page: Some("popup.html".into()),
                        popup: true,
                        icon: None,
                    })
                    .collect();
                let mut rt = Runtime::new(st, crate::view::view, size, Env::new(true, 1.0));
                rt.frame(0.0);
                rt.frame(1.0);
                let elems = rt.elements();
                let sb = elems.iter().find(|e| e.path.ends_with("/sidebar") && !e.exiting).expect("sidebar").rect;
                let grid = elems.iter().find(|e| e.path.ends_with("/extensions") && !e.exiting).expect("extensions grid").rect;
                assert!(grid[0] >= sb[0] - 1.0 && grid[0] + grid[2] <= sb[0] + sb[2] + 1.0, "size={size:?} count={count}: grid {grid:?} overflows sidebar {sb:?}");
                if count > 8 {
                    assert!(elems.iter().any(|e| e.path.ends_with("/ext-more") && !e.exiting), "overflow tile present for {count} extensions");
                } else {
                    assert!(!elems.iter().any(|e| e.path.ends_with("/ext-more") && !e.exiting), "no overflow tile for {count} extensions");
                }
            }
        }
    }
}
