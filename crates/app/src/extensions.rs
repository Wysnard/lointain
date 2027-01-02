//! Extensions: a one-row dock of round buttons above the sidebar's Spaces footer (a shared
//! horizontal list: arrows and a swipe when they don't all fit), compact buttons in the collapsed top strip,
//! and first-class commands in the command bar. Clicking an extension toggles an Arc-style floating
//! popup window over the active page by default (`sidebar.extension_open = "popover"`), or opens
//! its full extension page in a reused tab when `sidebar.extension_open = "tab"`.
//!
//! Cut: delete this file and its `mod extensions;` line in lib.rs; in state.rs drop the
//! `extensions::commands` line in `results`, the `extensions::run` call in `choose`, and the
//! `extensions`, `extension_icons`, `ext_dock` and `popover` fields; in view.rs drop `extensions::dock`
//! and `extensions::strip_buttons`. Content scripts and background pages keep working.

use crate::look::Text;
use std::path::Path;

use lointain_core::TabId;
use lointain_core::commands::ModCommand;
use lointain_engine::PopoverOver;
use lointain_ui::horizontal_list::{self, ArrowLook, Fit, ListScroll, Move};
use sha2::{Digest, Sha256};

use crate::state::State;

// ---- Reading extensions from disk & profiles ----------------------------------------------------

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

/// Reads a single unpacked extension folder's manifest.json with the given Chromium extension id,
/// returning both its UI metadata and its declared host-permission metadata from a single JSON parse.
pub fn read_one_with_access(p: &Path, id: String) -> Option<(Extension, crate::ext_manager::ManifestAccess)> {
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
    let access = crate::ext_manager::inspect_manifest_json(&m);
    Some((Extension { id, name, page, popup: is_popup, icon: icon_file(p, &m) }, access))
}

/// Reads a single unpacked extension folder's manifest.json with the given Chromium extension id.
pub fn read_one(p: &Path, id: String) -> Option<Extension> {
    read_one_with_access(p, id).map(|(e, _)| e)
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

pub(crate) fn is_chromium_ext_id(s: &str) -> bool {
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

/// Selective deserialization of Chromium's `Preferences` / `Secure Preferences`: skips all
/// non-extension keys (`profile`, `site_engagement`, `media`, etc.) without allocating a
/// `serde_json::Value` tree for them.
#[derive(serde::Deserialize)]
struct PrefsFile {
    #[serde(default)]
    extensions: Option<PrefsExtensions>,
}

#[derive(serde::Deserialize)]
struct PrefsExtensions {
    /// See `ext_mirror::from_store`.
    #[serde(default)]
    block_external_extensions: bool,
    #[serde(default)]
    settings: serde_json::Value,
}

/// What the original profile's preferences say of extensions.
pub struct ProfileTables {
    pub settings: Vec<serde_json::Map<String, serde_json::Value>>,
    /// It leaves the files in `External Extensions` to the other profiles.
    pub ignores_files: bool,
}

/// Reads the `extensions.settings` object from `Profile/Default/Secure Preferences` and
/// `Profile/Default/Preferences` in a single pass, skipping all non-extension JSON keys.
pub fn read_profile_prefs_tables(profile_dir: &Path) -> ProfileTables {
    read_prefs_tables(&profile_dir.join("Default"))
}

/// The same of any one profile's folder.
pub(crate) fn read_prefs_tables(default_dir: &Path) -> ProfileTables {
    let mut tables = Vec::with_capacity(2);
    let mut ignores_files = false;
    for prefs_name in ["Secure Preferences", "Preferences"] {
        let Ok(bytes) = std::fs::read(default_dir.join(prefs_name)) else { continue };
        let Ok(parsed) = serde_json::from_slice::<PrefsFile>(&bytes) else { continue };
        let Some(e) = parsed.extensions else { continue };
        ignores_files |= e.block_external_extensions;
        if let serde_json::Value::Object(map) = e.settings {
            tables.push(map);
        }
    }
    ProfileTables { settings: tables, ignores_files }
}

fn read_profile_from_tables(
    tables: &[serde_json::Map<String, serde_json::Value>],
    profile_dir: &Path,
) -> Vec<(Extension, crate::ext_manager::ManifestAccess, std::path::PathBuf)> {
    let ext_root = profile_dir.join("Default").join("Extensions");
    let mut found_ids = std::collections::HashSet::new();
    // Lointain's own is no extension of the person's.
    let mut excluded = std::collections::HashSet::from([lointain_core::history_sweep::EXTENSION_ID.to_string()]);
    let mut found: Vec<(String, Extension, crate::ext_manager::ManifestAccess, std::path::PathBuf)> = vec![];

    for settings in tables {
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
            if let Some((ext, manifest_access)) = read_one_with_access(&dir, id.clone()) {
                found_ids.insert(id.clone());
                let order = entry.get("first_install_time").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let canon = std::fs::canonicalize(&dir).unwrap_or(dir);
                found.push((order, ext, manifest_access, canon));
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
                && let Some((ext, manifest_access)) = read_one_with_access(&ver_dir, id.clone())
            {
                found_ids.insert(id);
                let canon = std::fs::canonicalize(&ver_dir).unwrap_or(ver_dir);
                found.push(("~".to_string(), ext, manifest_access, canon));
            }
        }
    }

    // Stable order across reloads: oldest install first, then id.
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.id.cmp(&b.1.id)));
    found.into_iter().map(|(_, ext, access, path)| (ext, access, path)).collect()
}

fn read_profile_with_paths(profile_dir: &Path) -> Vec<(Extension, std::path::PathBuf)> {
    let tables = read_profile_prefs_tables(profile_dir).settings;
    read_profile_from_tables(&tables, profile_dir).into_iter().map(|(e, _, p)| (e, p)).collect()
}

/// Extension metadata and site-access records scanned from disk in a single pass (without PNG
/// icon decoding yet).
#[derive(Clone, Debug, Default)]
pub struct DiskScan {
    pub extensions: Vec<Extension>,
    pub access: std::collections::HashMap<String, crate::ext_manager::ExtensionAccess>,
    pub config_ids: std::collections::HashSet<String>,
    /// Those from the Web Store, on or off, for the other Spaces (`ext_mirror::from_store`).
    pub store: Option<Vec<lointain_core::ext_mirror::Mirrored>>,
}

/// Complete disk scan including decoded PNG icons, built off the main thread by the watcher (or
/// once at startup) and applied on the main thread with zero disk I/O.
pub struct DiskSnapshot {
    pub extensions: Vec<Extension>,
    pub access: std::collections::HashMap<String, crate::ext_manager::ExtensionAccess>,
    pub icons: std::collections::HashMap<String, rune::Pixels>,
    pub config_ids: std::collections::HashSet<String>,
    /// Those from the Web Store, on or off, for the other Spaces (`ext_mirror::from_store`).
    pub store: Option<Vec<lointain_core::ext_mirror::Mirrored>>,
}

/// Scans `Secure Preferences`, `Preferences`, `Extensions/`, and every extension's `manifest.json`
/// in a single pass — parsing each JSON file at most once — without decoding PNG icons.
pub fn scan_disk_without_icons(unpacked: &[std::path::PathBuf], profile_dir: &Path) -> DiskScan {
    let tables = read_profile_prefs_tables(profile_dir);
    let store = crate::ext_mirror::from_store(&tables, profile_dir);
    let tables = tables.settings;
    let profile_access_map = crate::ext_manager::read_profile_access_map_from_tables(&tables, profile_dir);
    let profile_exts = read_profile_from_tables(&tables, profile_dir);

    let mut by_canon: std::collections::HashMap<std::path::PathBuf, usize> = std::collections::HashMap::with_capacity(profile_exts.len());
    for (idx, (_, _, canon)) in profile_exts.iter().enumerate() {
        by_canon.insert(canon.clone(), idx);
    }

    let mut access_id_by_canon: Option<std::collections::HashMap<std::path::PathBuf, String>> = None;

    let mut extensions = Vec::with_capacity(unpacked.len() + profile_exts.len());
    let mut access = std::collections::HashMap::with_capacity(unpacked.len() + profile_exts.len());
    let mut config_ids = std::collections::HashSet::with_capacity(unpacked.len());
    let mut seen_ids = std::collections::HashSet::with_capacity(unpacked.len() + profile_exts.len());

    for p in unpacked {
        let canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        let matched_profile = by_canon.get(&canon).copied();
        let id = if let Some(idx) = matched_profile {
            profile_exts[idx].0.id.clone()
        } else {
            let map = access_id_by_canon.get_or_insert_with(|| {
                profile_access_map
                    .iter()
                    .filter_map(|(id, (_, pp))| {
                        pp.as_ref().map(|p| (std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()), id.clone()))
                    })
                    .collect()
            });
            map.get(&canon).cloned().unwrap_or_else(|| unpacked_id(p))
        };
        config_ids.insert(id.clone());
        if seen_ids.insert(id.clone()) {
            let loaded = if let Some(idx) = matched_profile {
                Some((profile_exts[idx].0.clone(), profile_exts[idx].1.clone()))
            } else {
                read_one_with_access(p, id.clone())
            };
            if let Some((ext, manifest)) = loaded {
                let profile = profile_access_map.get(&ext.id).map(|(pa, _)| pa.clone());
                access.insert(ext.id.clone(), crate::ext_manager::ExtensionAccess { manifest, profile });
                extensions.push(ext);
            }
        }
    }

    for (ext, manifest, _) in profile_exts {
        if seen_ids.insert(ext.id.clone()) {
            let profile = profile_access_map.get(&ext.id).map(|(pa, _)| pa.clone());
            access.insert(ext.id.clone(), crate::ext_manager::ExtensionAccess { manifest, profile });
            extensions.push(ext);
        }
    }

    DiskScan { extensions, access, config_ids, store }
}

/// Performs a full single-pass disk scan including PNG icon decoding.
pub fn scan_disk(unpacked: &[std::path::PathBuf], profile_dir: &Path) -> DiskSnapshot {
    let scan = scan_disk_without_icons(unpacked, profile_dir);
    let icons = load_icons(&scan.extensions);
    DiskSnapshot {
        extensions: scan.extensions,
        access: scan.access,
        icons,
        config_ids: scan.config_ids,
        store: scan.store,
    }
}

/// Reads both startup unpacked extensions (from `config.toml` / `LOINTAIN_EXTENSIONS`) and
/// profile-installed extensions (Chrome Web Store / `chrome://extensions`), deduplicated by id
/// and folder path.
/// The ids of the extensions loaded from config folders, as [`read_all`] finds them: these run
/// in every Space's cookie jar (Chromium loads them into each profile).
pub fn config_ids(unpacked: &[std::path::PathBuf], profile_dir: &Path) -> std::collections::HashSet<String> {
    let profile = read_profile_with_paths(profile_dir);
    unpacked
        .iter()
        .map(|p| {
            let canon = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
            profile.iter().find(|(_, pp)| *pp == canon).map(|(e, _)| e.id.clone()).unwrap_or_else(|| unpacked_id(p))
        })
        .collect()
}

/// Whether extension `e` runs in the current Space: always in the Space on the original profile
/// (where every extension is installed), else one loaded from a config folder, or one from the
/// Web Store that Chromium has there (`ext_mirror`).
pub fn runs_here(s: &State, e: &Extension) -> bool {
    let jar = s.b.current().jar;
    jar == lointain_core::JarId::ORIGINAL || s.everywhere_extensions.as_ref().is_none_or(|ids| ids.contains(&e.id)) || s.ext_mirror.runs_in(jar.0, &e.id)
}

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

// ---- Icons & locale strings ---------------------------------------------------------------------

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

/// Caches decoded PNG icons by `(path, modified_time, file_len)` so off-thread reloads only
/// decode newly installed or updated icons.
#[derive(Default)]
pub struct IconCache {
    by_path: std::collections::HashMap<std::path::PathBuf, (Option<(std::time::SystemTime, u64)>, rune::Pixels)>,
}

impl IconCache {
    /// Seeds the cache from startup's already-decoded icons so the first watcher reload reuses them.
    pub fn seeded(list: &[Extension], icons: &std::collections::HashMap<String, rune::Pixels>) -> Self {
        let mut by_path = std::collections::HashMap::with_capacity(icons.len());
        for e in list {
            if let (Some(path), Some(px)) = (&e.icon, icons.get(&e.id)) {
                by_path.insert(path.clone(), (icon_stamp(path), px.clone()));
            }
        }
        Self { by_path }
    }

    /// Returns decoded icons for `list`, decoding only paths not already cached at the same stamp.
    pub fn load(&mut self, list: &[Extension]) -> std::collections::HashMap<String, rune::Pixels> {
        let mut out = std::collections::HashMap::with_capacity(list.len());
        let mut live_paths = std::collections::HashSet::with_capacity(list.len());
        for e in list {
            let Some(path) = &e.icon else { continue };
            live_paths.insert(path.clone());
            let stamp = icon_stamp(path);
            if let Some((cached_stamp, px)) = self.by_path.get(path)
                && *cached_stamp == stamp
            {
                out.insert(e.id.clone(), px.clone());
                continue;
            }
            match decode_png(path) {
                Some(px) => {
                    self.by_path.insert(path.clone(), (stamp, px.clone()));
                    out.insert(e.id.clone(), px);
                }
                None => eprintln!("lointain: could not read the icon {}", path.display()),
            }
        }
        self.by_path.retain(|p, _| live_paths.contains(p));
        out
    }
}

fn icon_stamp(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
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

pub(crate) fn decode_png(path: &Path) -> Option<rune::Pixels> {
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
        png::ColorType::Indexed => return None,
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

// ---- Opening extensions & running their commands ------------------------------------------------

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
        .filter(|e| runs_here(s, e))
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
///   or, with no web page on screen, where the page goes (falling back to a tab for non-popup
///   extensions, or if Chromium refuses the popup).
/// - `"tab"`: opens or focuses its full `chrome-extension://<id>/<page>` tab in the current space.
pub fn open(s: &mut State, id: &str) {
    let Some(e) = s.extensions.iter().find(|e| e.id == id).cloned() else { return };
    if s.b.in_private() {
        notify_private_refused(s, e.popup);
        return;
    }
    if s.config().sidebar.extension_open.eq_ignore_ascii_case("popover") {
        toggle_popup(s, id);
        return;
    }
    let Some(url) = url_for(&e) else { return };
    open_or_focus_tab(s, &e.id, &e.name, &url);
}

/// Opens extension `id`'s popup over the page on screen, or closes it when it is the one open.
/// With no page on screen (Settings, History, a Space with no tab) it opens in the page's place,
/// with the Space's logins. An extension with only an options or side-panel page opens or
/// focuses its page's tab instead.
pub fn toggle_popup(s: &mut State, id: &str) {
    toggle_popup_at(s, id, None, false);
}

/// Click-triggered popup toggle from the collapsed top strip or Settings → Extensions → Open.
pub(crate) fn toggle_popup_from_click(s: &mut State, id: &str) {
    toggle_popup_at(s, id, None, true);
}

/// Click-triggered open from the collapsed top strip.
pub(crate) fn open_from_strip(s: &mut State, id: &str) {
    if !s.config().sidebar.extension_open.eq_ignore_ascii_case("popover") {
        open(s, id);
        return;
    }
    toggle_popup_from_click(s, id);
}

pub(crate) fn open_from_dock(s: &mut State, id: &str) {
    if s.config().sidebar.extension_open.eq_ignore_ascii_case("popover") {
        toggle_popup_at(s, id, s.extension_buttons.get(id).copied(), true);
    } else {
        open(s, id);
    }
}

/// What a popup opens over: the active tab's page, else its split partner's (Settings beside a
/// page), else the current Space's empty page place. `None` in private browsing with no page:
/// its profile holds no extension.
fn popup_place(s: &State) -> Option<PopoverOver> {
    if s.b.in_private() {
        return None;
    }
    let on_screen = |t: &TabId| s.pages.is_live(*t) && !s.is_native_tab(*t) && !s.is_recovery_tab(*t);
    let space = s.b.current();
    let page = space.active.filter(on_screen).or_else(|| {
        let active = space.active?;
        space.split_of(active)?.partner(active).filter(on_screen)
    });
    match page {
        Some(t) => Some(PopoverOver::Page(t.into())),
        None => s.b.space_jar(s.b.active_space).map(|j| PopoverOver::Space(j.0)),
    }
}

/// Closes a popup opened with no page on screen once the person is somewhere else: another
/// Space or tab. (Chromium's side closes the others: their page left the screen. Between two
/// places with no page it sees no change.) One comparison a frame from `poll`.
pub fn close_left_popup(s: &mut State) -> bool {
    let Some(from) = s.popover_from else { return false };
    if s.popover.is_some() && from == (s.b.active_space, s.b.current().active) {
        return false;
    }
    s.popover_from = None;
    if s.popover.take().is_none() {
        return false;
    }
    s.engine.send(lointain_engine::Command::ClosePopover);
    true
}

/// Tells the person why an extension popup (or extension page) did not open in private browsing.
pub(crate) fn notify_private_refused(s: &mut State, is_popup: bool) {
    s.notify(if is_popup {
        "Extension popups don’t open in private browsing"
    } else {
        "Extensions don’t open in private browsing"
    });
}

fn toggle_popup_at(s: &mut State, id: &str, button: Option<[f32; 4]>, from_click: bool) {
    let Some(e) = s.extensions.iter().find(|e| e.id == id).cloned() else { return };
    // Private browsing uses an in-memory profile with no extension logins; never fall back to a
    // normal-profile popup or tab, and say why instead of ignoring the click silently.
    if s.b.in_private() {
        notify_private_refused(s, e.popup);
        return;
    }
    let Some(url) = url_for(&e) else { return };
    if !e.popup {
        open_or_focus_tab(s, &e.id, &e.name, &url);
        return;
    }
    // Mouse-down on any toggle button for this extension (sidebar dock, collapsed top strip, or
    // Settings → Extensions → Open) already dismissed the open popup via `mouse_down_in`: treat
    // releasing that exact press as completing the close rather than reopening or opening a tab.
    if from_click && s.engine.take_popover_dismissed_by_release(&url) {
        return;
    }
    if s.popover.as_deref() == Some(id) {
        s.engine.send(lointain_engine::Command::ClosePopover);
        s.popover = None;
        return;
    }
    let over = popup_place(s);
    if over.is_some() && let Some(rect) = button {
        let anchor = lointain_engine::PopoverTile {
            rect: rect.map(f64::from),
            on_right: crate::view::sidebar_on_right(s),
            reduced_motion: s.peek.reduced_motion.get(),
        };
        s.engine.host(lointain_engine::seam::Host::PopoverTile(anchor));
    }
    match over {
        Some(over) if s.engine.open_popover(over, &url) => { // sweep: allow, its answer is used; an_extension_popup_opens_over_the_page and extension_buttons_options_and_a_refused_popup check both answers
            match over {
                PopoverOver::Page(tab) => eprintln!("lointain: popup of {} over tab {tab}", e.name),
                PopoverOver::Space(jar) => eprintln!("lointain: popup of {} over no page, jar {jar}", e.name),
            }
            s.popover_from = matches!(over, PopoverOver::Space(_)).then(|| (s.b.active_space, s.b.current().active));
            s.popover = Some(id.to_string());
        }
        _ => open_or_focus_tab(s, &e.id, &e.name, &url),
    }
}

// ---- Monogram glyphs ----------------------------------------------------------------------------

/// The hue (degrees) of an icon-less extension's monogram: stable for its id, so two extensions
/// with the same initial still differ, and one keeps its colour across Spaces and runs.
pub fn monogram_hue(ext_id: &str) -> f32 {
    // FNV-1a: tiny, stable across builds and platforms (unlike `DefaultHasher`).
    let mut h = ext_id.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193));
    // Murmur3's finaliser: ids that differ in one letter land far apart on the wheel.
    h ^= h >> 16;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    h = h.wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    (h % 360) as f32
}

/// The fill behind an icon-less extension's white monogram letter: one colour per extension,
/// shared by the dock, the collapsed strip, tab favicons and the Extensions page.
pub fn monogram_fill(l: &crate::look::Look, ext_id: &str) -> rune::Color {
    // Lightness 0.56 keeps a white bold letter readable (about 4.5:1) at every hue.
    rune::oklch_mapped(if l.dark { 0.60 } else { 0.56 }, 0.13, monogram_hue(ext_id))
}

/// Renders an extension's decoded PNG icon, or, with no PNG icon, a monogram: a white letter on
/// a rounded square whose hue comes from the extension's id (`monogram_hue`), as the dock mockup draws it.
pub fn glyph(s: &State, l: &crate::look::Look, ext_id: &str, name: &str, size: f32) -> rune::El {
    use rune::{el, row, text};
    if let Some(px) = s.extension_icons.get(ext_id) {
        return el().size(size, size).radius((size * 0.22).max(3.0)).pixels(px);
    }
    let letter = name.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().to_string()).unwrap_or_else(|| "E".into());
    let bg = monogram_fill(l, ext_id);
    let fg = l.on_dark;
    row()
        .size(size, size)
        .center()
        .radius((size * 0.28).max(4.0))
        .fill(bg)
        .child(text(letter).font(l.fixed((size * 0.56).max(9.5), 700.0)).color(fg))
}

// ---- Bottom dock ---------------------------------------------------------------------------------
//
// One row of round buttons directly above the Spaces footer (`scrolling-extension-dock.html`):
// a hairline, a heading (puzzle, EXTENSIONS, chevrons only on overflow) and a track that shows as
// many whole 28pt buttons as the sidebar's width holds: the shared horizontal list, with its
// arrows up in the heading. A chevron shows the next full set and a swipe slides the row; every eligible extension is reachable in its
// stable order, and there is no `+N`. The first button's centre sits on the first Space dot's.

/// Diameter of a dock button (the same 28pt target as a Space dot).
pub const DOCK_BUTTON: f32 = 28.0;
/// Gap between dock buttons (the same 4pt as Space dots that fit).
pub const DOCK_GAP: f32 = 4.0;
/// Extension glyph inside a dock button.
pub const DOCK_GLYPH: f32 = 16.0;
/// Heading row height.
const DOCK_HEAD_H: f32 = 24.0;
/// Hairline, 4pt, heading, 2pt, track: the dock's whole height (the sidebar's 10pt gap aside).
pub const DOCK_HEIGHT: f32 = 1.0 + 4.0 + DOCK_HEAD_H + 2.0 + DOCK_BUTTON;
/// The dock's state: where its row is scrolled, and the active tab and popup the dock last followed (`follow_active`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dock {
    pub scroll: ListScroll,
    followed: Option<(Option<lointain_core::TabId>, Option<String>)>,
    /// What the pointer has rested on for `READOUT_REST` seconds, and what keyboard focus (with
    /// its ring) is on, in the dock or the Spaces footer under it: the heading reads it out
    /// (`heading_readout`).
    pub hover: Option<Hint>,
    pub focus: Option<Hint>,
    /// What the pointer entered and when it will have rested long enough (`poll_readout`). Not
    /// drawn, so a pointer passing over the row changes nothing on screen.
    pending: Option<(Hint, f64)>,
    /// The dock button that last held focus: the track's one Tab stop while it is in view.
    pub focused: Option<String>,
}

/// One thing the dock's heading can name in place of EXTENSIONS: an extension or a Space. The
/// dock and the Spaces footer sit on top of each other, so neither shows a floating tooltip over
/// the other: the heading, above both, says what the pointer rests on or the keyboard is on. The
/// chevrons and the footer's other buttons have none (their icons say what they do, and a name
/// up in the heading would sit far from them); they keep their accessible labels.
#[derive(Clone, Debug, PartialEq)]
pub enum Hint {
    Ext(String),
    Space(lointain_core::SpaceId),
}

// ---- Dock hover readouts ------------------------------------------------------------------------

/// Seconds the pointer must rest on a button before the heading names it, so a pointer passing
/// over the dock or the Spaces row changes nothing (about the system tooltip's delay).
pub const READOUT_REST: f64 = 0.25;

fn set_hint(slot: &mut Option<Hint>, hint: &Hint, on: bool) {
    if on {
        *slot = Some(hint.clone());
    } else if slot.as_ref() == Some(hint) {
        *slot = None;
    }
}

/// The pointer entered or left a button with a readout. Entering only starts the rest timer (no
/// redraw); leaving clears the name at once if it was shown.
fn hover_hint(s: &mut State, hint: &Hint, inside: bool, tx: &mut rune::Tx) {
    if inside {
        if s.ext_dock.hover.as_ref() != Some(hint) {
            let due = tx.clock() + READOUT_REST;
            s.ext_dock.pending = Some((hint.clone(), due));
            tx.wake_at(due);
        }
        tx.live_only();
        return;
    }
    if s.ext_dock.pending.as_ref().is_some_and(|(h, _)| h == hint) {
        s.ext_dock.pending = None;
    }
    if s.ext_dock.hover.as_ref() == Some(hint) {
        s.ext_dock.hover = None;
    } else {
        tx.live_only();
    }
}

/// Shows the rested-on name once its time comes: one comparison a frame while a pointer is on a
/// button, none otherwise. True when the heading changed.
pub fn poll_readout(s: &mut State, clock: f64, tx: &mut rune::Tx) -> bool {
    let Some((_, due)) = &s.ext_dock.pending else { return false };
    if clock + 1e-6 < *due {
        tx.wake_at(*due);
        return false;
    }
    let (hint, _) = s.ext_dock.pending.take().expect("checked above");
    let changed = s.ext_dock.hover.as_ref() != Some(&hint);
    s.ext_dock.hover = Some(hint);
    changed
}

/// Makes `b` name itself in the dock's heading once the pointer has rested on it for
/// `READOUT_REST`, or at once while keyboard focus (with its ring) is on it, instead of a tooltip.
/// A focus from a pointer press does not count, so a clicked Space does not hold the heading.
pub fn readout(b: rune::El, hint: Hint) -> rune::El {
    let on_focus = hint.clone();
    b.on_hover_change(move |s: &mut State, inside: bool, tx: &mut rune::Tx| hover_hint(s, &hint, inside, tx))
        .chain_on_focus_change(move |s: &mut State, focused: bool, tx: &mut rune::Tx| {
            set_hint(&mut s.ext_dock.focus, &on_focus, focused && tx.focus_visible())
        })
}

/// The heading's readout: the hovered thing, else the focused one, else None (EXTENSIONS).
/// Each part: a Space's colour (for a Space; an extension keeps the puzzle) and the words.
fn heading_readout(s: &State, l: &crate::look::Look) -> Option<(Option<rune::Color>, String)> {
    if s.drag.is_some() {
        return None;
    }
    let hint = s.ext_dock.hover.as_ref().or(s.ext_dock.focus.as_ref())?;
    match hint {
        Hint::Ext(id) => s.extensions.iter().find(|e| e.id == *id).map(|e| (None, e.name.clone())),
        Hint::Space(id) => s.b.space(*id).map(|sp| (Some(l.space_of(sp)), if sp.private { "Private browsing".into() } else { sp.name.clone() })),
    }
}

// ---- Dock window & scrolling --------------------------------------------------------------------

/// The extensions the dock holds, in stable order: the pinned list when one is set (unknown or
/// page-less ids skipped), else every extension with a page, in reading order. Empty when the
/// pins were cleared.
pub(crate) fn dock_extensions(s: &State) -> Vec<&Extension> {
    if s.ext_manager.pins_cleared {
        return vec![];
    }
    if !s.config().sidebar.pinned_extensions.is_empty() {
        return s
            .config()
            .sidebar
            .pinned_extensions
            .iter()
            .filter_map(|id| s.extensions.iter().find(|e| e.id == *id && e.page.is_some()))
            .filter(|e| runs_here(s, e))
            .collect();
    }
    s.extensions.iter().filter(|e| e.page.is_some() && runs_here(s, e)).collect()
}

/// Whether the dock shows at all: extensions on in the sidebar, not in Private browsing
/// (Chromium runs no extension off the record), and at least one to show.
pub(crate) fn dock_shown(s: &State) -> bool {
    s.config().sidebar.extensions && !s.b.in_private() && !dock_extensions(s).is_empty()
}

/// The dock's visible window for this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockWindow {
    pub total: usize,
    /// Whole buttons the track's width holds.
    pub fit: usize,
    pub visible: usize,
    /// First visible index, clamped to `0..=total - visible`.
    pub offset: usize,
    /// Where the row stands, between two buttons while a swipe moves it.
    pub scroll: ListScroll,
    /// Leading inset that puts the first button's centre on the first Space dot's.
    pub lead: f32,
}

impl DockWindow {
    pub fn list(&self) -> Fit {
        Fit::new(self.total, self.fit, DOCK_BUTTON, DOCK_GAP)
    }
    pub fn overflowing(&self) -> bool {
        self.list().overflows()
    }
    pub fn range(&self) -> std::ops::Range<usize> {
        self.offset..self.offset + self.visible
    }
}

/// Whole buttons that fit `width` points: `n` buttons take `n * 28 + (n - 1) * 4`. At least one.
pub fn dock_fit(width: f32) -> usize {
    Fit::within(usize::MAX, width, DOCK_BUTTON, DOCK_GAP).visible
}

/// The window, from the sidebar width, the Spaces footer (its first dot's place) and the count.
pub fn dock_window(s: &State) -> DockWindow {
    let total = dock_extensions(s).len();
    let width = s.theme.layout.sidebar_width;
    let footer = s.spaces_footer.window(&s.b, width);
    let lead = footer.dot_inset();
    let fit = dock_fit((width - 20.0 - lead).max(0.0));
    let visible = total.min(fit);
    let scroll = s.ext_dock.scroll;
    let offset = scroll.range(Fit::new(total, fit, DOCK_BUTTON, DOCK_GAP)).start;
    DockWindow { total, fit, visible, offset, scroll, lead }
}

/// After the dock was at `before`: true when it shows other buttons now. An open popup whose button
/// was in the window and left it closes with it, so it never points at a button that is gone; a
/// popup whose button was already out of view stays (nothing it pointed at moved).
fn dock_moved(s: &mut State, before: DockWindow) -> bool {
    let after = dock_window(s);
    if after.offset == before.offset {
        return false;
    }
    let left_view = s.popover.as_deref().is_some_and(|id| {
        dock_extensions(s).iter().position(|e| e.id == id).is_some_and(|i| before.range().contains(&i) && !after.range().contains(&i))
    });
    if left_view {
        s.engine.send(lointain_engine::Command::ClosePopover);
        s.popover = None;
    }
    true
}

/// Scrolls the dock the least that brings extension `id`'s button into view. True when it moved.
pub fn reveal(s: &mut State, id: &str) -> bool {
    let Some(i) = dock_extensions(s).iter().position(|e| e.id == id) else { return false };
    let w = dock_window(s);
    s.ext_dock.scroll.reveal(w.list(), i);
    dock_moved(s, w)
}

/// Keeps the active extension in view: when the active tab or the open popup changes (from the
/// dock, the bar, the collapsed strip, a shortcut, a closed neighbour), the dock scrolls to the
/// extension it belongs to. Only on a change: scrolling the dock away by hand afterwards stays put
/// (the page keeps its row in the tab list either way). One comparison a frame from `poll`; true
/// when the dock moved.
pub fn follow_active(s: &mut State) -> bool {
    let now = (s.b.current().active, s.popover.clone());
    if s.ext_dock.followed.as_ref() == Some(&now) {
        return false;
    }
    let before = s.ext_dock.followed.replace(now.clone());
    if !dock_shown(s) {
        return false;
    }
    let (tab, popup) = now;
    let popup_changed = before.as_ref().is_none_or(|(_, p)| *p != popup);
    let target = match popup {
        Some(id) if popup_changed => Some(id),
        _ => tab.and_then(|t| s.b.tab(t)).and_then(|t| extension_id_of_url(&t.url)).map(str::to_string),
    };
    target.is_some_and(|id| reveal(s, &id))
}

/// Arrow keys between the dock's buttons (Left/Right, Home/End), as the mockup's strip does:
/// focus moves to the neighbouring button, and the dock scrolls to keep it in view.
fn on_dock_key(s: &mut State, ev: &rune::KeyEvent, reduced_motion: bool, tx: &mut rune::Tx) -> bool {
    let Some(focused) = tx.focused().and_then(|k| k.strip_prefix("ext-")).map(str::to_string) else { return false };
    let list: Vec<String> = dock_extensions(s).iter().map(|e| e.id.clone()).collect();
    let Some(i) = list.iter().position(|id| *id == focused) else { return false };
    let Some(next) = horizontal_list::item_for_key(ev, i, list.len()) else { return false };
    if reveal(s, &list[next]) {
        if reduced_motion {
            tx.instant();
        } else {
            tx.animated();
        }
    }
    tx.focus_when_shown(format!("ext-{}", list[next]), true);
    true
}

/// A chevron pressed, or a wheel or swipe over the row. With nothing to scroll the wheel passes on.
pub(crate) fn on_dock_move(s: &mut State, what: Move, still: bool, tx: &mut rune::Tx) -> bool {
    let w = dock_window(s);
    let used = s.ext_dock.scroll.go(w.list(), what, still, tx);
    if dock_moved(s, w) {
        let button = |i: usize| format!("ext-{}", dock_extensions(s)[i].id);
        let focused = tx.focused().and_then(|k| (0..w.total).find(|i| k == button(*i)));
        horizontal_list::keep_focus(dock_window(s).range(), focused, button, tx);
    }
    used
}

/// Settles the row after a swipe. One check while nothing is scrolling.
pub fn rest(s: &mut State, clock: f64, tx: &mut rune::Tx) -> bool {
    s.ext_dock.scroll.rest(clock, tx)
}

// ---- Dock view ----------------------------------------------------------------------------------

fn dock_chevron(l: &crate::look::Look, dir: isize, ready: bool, width: f32, still: bool) -> rune::El {
    let (key, label) = if dir < 0 { ("ext-dock-prev", "Previous extensions") } else { ("ext-dock-next", "Next extensions") };
    let look = if ready { ArrowLook::Ready } else { ArrowLook::Spent };
    horizontal_list::arrow(l, dir, label, look).key(key).size(width, l.tall(DOCK_HEAD_H)).on_press(move |s: &mut State, tx: &mut rune::Tx| {
        on_dock_move(s, Move::Page(dir), still, tx);
    })
}

/// Width of the word EXTENSIONS in the heading's label style (73.7pt at the default 13pt type).
fn heading_word_w(l: &crate::look::Look) -> f32 {
    74.0 * l.points(Text::Note) / 10.5
}

/// The dock's height at the person's text size: its heading has words, its buttons have none.
pub fn dock_height(t: &lointain_core::theme::Theme) -> f32 {
    DOCK_HEIGHT - DOCK_HEAD_H + t.tall(DOCK_HEAD_H)
}

/// The heading's left inset and whether it keeps the puzzle: the puzzle sits over the first
/// button (so over the first Space dot) while the word EXTENSIONS fits whole; on a narrow
/// sidebar the inset goes first, then the puzzle, and only then does the word truncate.
fn heading_fit(w: &DockWindow, sidebar_w: f32, chevrons_w: f32, word_w: f32) -> (f32, bool) {
    let aligned = w.lead + (DOCK_BUTTON - 15.0) * 0.5 - HEAD_PAD;
    let inner = sidebar_w - 20.0 - chevrons_w;
    let needs = |pl: f32, puzzle: bool| pl + HEAD_PAD * 2.0 + if puzzle { 15.0 + 7.0 } else { 0.0 } + word_w;
    if needs(aligned, true) <= inner {
        (aligned, true)
    } else if needs(0.0, true) <= inner {
        (0.0, true)
    } else {
        (0.0, false)
    }
}

/// The heading button's own inset around the puzzle and word (its hover fill).
const HEAD_PAD: f32 = 4.0;

/// The bottom extension dock, or None when it does not show (see `dock_shown`).
pub fn dock(s: &State, l: &crate::look::Look, reduced_motion: bool) -> Option<rune::El> {
    use rune::{Cursor, Tx, el, icon, row, spacer, text};
    if !dock_shown(s) {
        return None;
    }
    let list = dock_extensions(s);
    let w = dock_window(s);
    let sidebar_w = s.theme.layout.sidebar_width;
    let heading_color = l.muted_foreground;

    // Heading: puzzle + EXTENSIONS (a button to the Extensions page), chevrons on overflow. The
    // word gives way to the name of what the pointer or keyboard is on (`readout`), so neither
    // the dock nor the Spaces footer needs a tooltip covering the other.
    let chev_w = if sidebar_w < 240.0 { 18.0 } else { 24.0 };
    let chevrons_w = if w.overflowing() { chev_w * 2.0 + 4.0 } else { 0.0 };
    let (pl, puzzle) = heading_fit(&w, sidebar_w, chevrons_w, heading_word_w(l));
    let said = heading_readout(s, l);
    let mut manage = row()
        .key("ext-dock-manage")
        .role("button")
        .label("Manage extensions")
        .h(l.tall(DOCK_HEAD_H))
        .px(HEAD_PAD)
        .gap(7.0)
        .center_y()
        .radius(6.0)
        .shrink()
        .min_w(0.0)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .hover_fill(l.accent)
        // The mark and the words swap together in one frame: no cross-fade leaves the old
        // name or mark showing under the new one.
        .instant_changes()
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.open_extensions_page();
            tx.animated();
        });
    match &said {
        Some((swatch, words)) => {
            if let Some(c) = swatch {
                // A Space: its colour where the puzzle sits, as on its dot.
                manage = manage.child(el().key("ext-dock-swatch").size(15.0, 15.0).center().child(el().size(10.0, 10.0).radius(5.0).fill(*c)));
            } else if puzzle {
                manage = manage.child(icon(&crate::icons::PUZZLE, 15.0).key("ext-dock-puzzle").color(heading_color));
            }
            manage = manage.child(
                text(words.clone())
                    .key("ext-dock-readout")
                    .font(l.font(Text::Note, 600.0))
                    .color(l.foreground)
                    .truncate()
                    .shrink(),
            );
        }
        None => {
            if puzzle {
                manage = manage.child(icon(&crate::icons::PUZZLE, 15.0).key("ext-dock-puzzle").color(heading_color));
            }
            manage = manage.child(text("EXTENSIONS").key("ext-dock-label").font(l.label()).color(heading_color).truncate().shrink());
        }
    }
    // The heading itself is announced as what it does; the readout is a live label for sighted
    // users only (the buttons carry their own names).
    let mut head = row().key("ext-dock-head").w_full().h(l.tall(DOCK_HEAD_H)).pl(pl).center_y().child(manage).child(spacer());
    if w.overflowing() {
        head = head.child(
            row()
                .gap(4.0)
                .shrink_by(0.0)
                .child(dock_chevron(l, -1, w.scroll.can(w.list(), -1), chev_w, reduced_motion))
                .child(dock_chevron(l, 1, w.scroll.can(w.list(), 1), chev_w, reduced_motion)),
        );
    }

    let in_view = |i: usize| w.range().contains(&i);
    let stop = s
        .ext_dock
        .focused
        .as_deref()
        .and_then(|id| list.iter().position(|e| e.id == id))
        .filter(|i| in_view(*i))
        .or_else(|| w.range().find(|i| is_active(s, &list[*i].id)))
        .unwrap_or(w.offset);
    let neutral = {
        let [_, a, b, _] = l.space.to_oklab();
        a.hypot(b) < 0.02
    };
    let mut buttons: Vec<rune::El> = Vec::with_capacity(w.total);
    for (i, e) in list.iter().enumerate() {
        let shown = in_view(i);
        let popup_open = s.popover.as_deref() == Some(e.id.as_str());
        let active = is_active(s, &e.id);
        let open_tab = existing_tab_in_space(s, &e.id);
        let open_bg = !active && open_tab.is_some();
        let id = e.id.clone();
        let button_id = e.id.clone();
        let focus_id = e.id.clone();
        let mut b = row()
            .key(format!("ext-{}", e.id))
            .role("button")
            .label(e.name.clone())
            .position_in_set(i + 1, w.total)
            .checked(active)
            .size(DOCK_BUTTON, DOCK_BUTTON)
            .shrink_by(0.0)
            .center()
            .radius(DOCK_BUTTON * 0.5)
            .child(glyph(s, l, &e.id, &e.name, DOCK_GLYPH));
        if e.popup {
            b = b.expanded(popup_open);
        }
        // Those sliding in or out of view too: what shows can be pressed.
        b = b
            .on_pressing_change(move |s: &mut State, down, tx: &mut Tx| {
                on_dock_move(s, Move::Press(down), reduced_motion, tx);
            })
            .on_press(move |s: &mut State, tx: &mut Tx| {
                open_from_dock(s, &id);
                tx.animated();
            });
        if shown {
            b = b
                .cursor(Cursor::Pointer)
                .focusable(true)
                .tab_index(if i == stop { 0 } else { -1 })
                .press_on_return()
                .on_drawn_layout(move |s: &mut State, rect| {
                    let rect = crate::sidebar_peek::to_main_rect(s, rect);
                    s.extension_buttons.insert(button_id.clone(), rect);
                })
                .on_focus_change(move |s: &mut State, focused: bool, _tx: &mut Tx| {
                    if focused {
                        s.ext_dock.focused = Some(focus_id.clone());
                    }
                });
            if let Some(tid) = open_tab {
                // A middle click closes the open extension page, as on a tab row (its row in the
                // tab list and ⌘W close it too).
                b = b.on_middle_press(move |s: &mut State| s.close(tid));
            }
            b = readout(b, Hint::Ext(e.id.clone()));
        }
        if open_bg {
            // The page is open in the background: a small pill under the glyph.
            b = b.child(
                el().key(format!("ext-dot-{}", e.id))
                    .pin(None, None, None, Some(1.5))
                    .size(8.0, 2.0)
                    .radius(1.0)
                    .fill(l.ring),
            );
        }
        // Active is the strongest button in the row: white with a dark ring in the Space's ink,
        // the same language as the active Space dot under it. An open popup takes a heavier ring.
        let ring = l.ring;
        b = if popup_open {
            b.fill(l.raised).border(2.0, ring)
        } else if active {
            b.fill(l.raised).border(1.5, ring)
        } else if l.dark {
            b.fill(l.muted).hover_fill(l.accent)
        } else if neutral {
            // On a grey Space white on grey barely shows: a hairline keeps the round button.
            b.fill(l.raised_quiet).border(1.0, l.border).hover_fill(l.raised_quiet)
        } else {
            b.fill(l.raised_quiet).hover_fill(l.raised_quiet)
        };
        buttons.push(b);
    }
    let window = horizontal_list::window(w.list(), &w.scroll, None, buttons).key("ext-dock-window");
    let track = row()
        .key("ext-dock-track")
        .role("group")
        .label(format!("Extensions, {} of {} shown", w.visible, w.total))
        .w_full()
        .h(DOCK_BUTTON)
        .pl(w.lead)
        .center_y()
        .on_key(move |s: &mut State, ev: &rune::KeyEvent, tx: &mut Tx| on_dock_key(s, ev, reduced_motion, tx))
        .child(window);

    let hairline = el().key("ext-dock-divider").w_full().px(4.0).child(el().w_full().h(1.0).fill(l.border));
    Some(
        rune::col()
            .key("extensions")
            .w_full()
            .h(dock_height(&s.theme))
            .shrink_by(0.0)
            // Its heading too: a swipe a hair above the row would change the Space.
            .on_wheel(move |s: &mut State, ev: rune::WheelEvent, tx: &mut Tx| on_dock_move(s, Move::Wheel(ev), reduced_motion, tx))
            .child(hairline)
            .child(el().h(4.0))
            .child(head)
            .child(el().h(2.0))
            .child(track),
    )
}

/// Compact extension buttons for the collapsed top titlebar strip (when the sidebar is hidden).
/// Hidden in Private browsing. Shows up to 4 icons directly; past 4 shows 3 plus `+N`.
pub fn strip_buttons(s: &State, l: &crate::look::Look) -> Vec<rune::El> {
    use rune::{Cursor, row, text};
    if !s.config().sidebar.extensions || s.b.in_private() {
        return vec![];
    }
    let mut out = vec![];
    let (shown, more) = crate::ext_manager::toolbar_extensions(s);
    let active_color = if s.b.in_private() { l.private } else { l.space };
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
                open_from_strip(s, &id);
                tx.animated();
            })
            .child(glyph(s, l, &e.id, &e.name, 16.0));
        #[cfg(debug_assertions)]
        {
            let strip_key = format!("strip:{}", e.id);
            b = b.on_layout(move |s: &mut State, rect| {
                s.extension_buttons.insert(strip_key.clone(), rect);
            });
        }
        b = if active {
            b.fill(l.tint_lit(active_color)).border(1.0, l.tint_edge(active_color))
        } else {
            b.fill(l.secondary).hover_fill(l.accent)
        };
        out.push(b);
    }
    if more > 0 {
        out.push(
            row()
                .key("ext-strip-more")
                .role("button")
                .label(format!("{more} more extensions"))
                .h(l.tall(26.0))
                .px(6.0)
                .center()
                .radius((s.theme.radius.control - 3.0).max(4.0))
                .cursor(Cursor::Pointer)
                .hover_fill(l.accent)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    open_bar_scope(s, tx);
                })
                .child(text(format!("+{more}")).font(l.font(Text::Note, 700.0)).color(l.muted_foreground)),
        );
    }
    out
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::wcag::wcag_contrast as contrast;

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
    fn an_extension_button_opens_its_popup_not_the_address_bar() {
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
        // The press reached the button, not the address pill around it. No page is made in a test,
        // and the popup opens all the same.
        assert!(!rt.state.bar.open, "the press opened the address bar");
        assert_eq!(rt.state.popover.as_ref(), Some(&rt.state.extensions[0].id));
        assert_eq!(rt.state.b.tabs.len(), tabs, "not as a tab");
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

        // "tab" mode opens the full extension page and reuses it on repeat calls.
        let _ = st.set_setting("sidebar.extension_open", lointain_core::config_edit::TomlValue::Str("tab".into()));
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
        assert!(st.visible_ordered().contains(&bw_tab), "an open extension page keeps its row and ⌘ number");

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

        // ⌘1–9 and ⌃Tab count the extension page like any row, so numbers match the sidebar.
        assert_eq!(st.visible_ordered().iter().filter(|t| **t == bw_tab).count(), 1, "listed once");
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

        // Private browsing hides the extension dock and extension commands (off-the-record profile).
        st.open_private();
        assert!(commands(&st).is_empty(), "private browsing omits extension commands");
        assert!(dock(&st, &crate::view::look(&st), false).is_none(), "private browsing hides the extension dock");
        assert!(strip_buttons(&st, &crate::view::look(&st)).is_empty(), "private browsing hides strip buttons");
    }

    fn fake(count: usize) -> Vec<Extension> {
        (0..count)
            .map(|i| Extension { id: format!("{i:0>32}"), name: format!("Extension {i}"), page: Some("popup.html".into()), popup: true, icon: None })
            .collect()
    }

    fn rect_of(rt: &rune::Runtime<State>, suffix: &str) -> Option<[f32; 4]> {
        rt.elements().iter().find(|e| e.path.ends_with(suffix) && !e.exiting).map(|e| e.rect)
    }

    /// The button's rect when it is in the dock's window (not one of the hidden ones on each side
    /// that a step slides in).
    fn shown_rect(rt: &rune::Runtime<State>, id: &str) -> Option<[f32; 4]> {
        let win = rect_of(rt, "/ext-dock-window")?;
        rect_of(rt, &format!("/ext-{id}")).filter(|r| r[0] >= win[0] - 0.5 && r[0] + r[2] <= win[0] + win[2] + 0.5)
    }

    /// Fit by width, fixed 28pt round buttons 4pt apart, first centre on the first Space dot's,
    /// right above the Spaces footer, inside the sidebar, chevrons only on overflow, no `+N`.
    #[test]
    fn the_dock_fits_by_width_and_lines_up_with_the_space_dots() {
        use rune::{Env, Runtime};
        for sidebar_w in [252.0_f32, 208.0, 180.0, 160.0] {
            for size in [(1320.0, 860.0), (720.0, 480.0)] {
                for count in [1usize, 4, 7, 8, 12, 30] {
                    for spaces in [2usize, 9] {
                        let mut st = State::demo();
                        st.theme.layout.sidebar_width = sidebar_w;
                        while st.b.spaces.len() < spaces {
                            let n = st.b.spaces.len();
                            st.b.new_space(&format!("S{n}"));
                        }
                        st.extensions = fake(count);
                        let w = dock_window(&st);
                        let ids: Vec<String> = st.extensions.iter().map(|e| e.id.clone()).collect();
                        let mut rt = Runtime::new(st, crate::view::view, size, Env::new(true, 1.0));
                        rt.frame(0.0);
                        rt.frame(1.0);
                        let ctx = format!("sidebar={sidebar_w} size={size:?} count={count} spaces={spaces}");
                        let sb = rect_of(&rt, "/sidebar").expect("sidebar");
                        let dock = rect_of(&rt, "/extensions").expect("dock");
                        let footer = rect_of(&rt, "/spaces").expect("spaces footer");
                        assert!(dock[0] >= sb[0] - 0.5 && dock[0] + dock[2] <= sb[0] + sb[2] + 0.5, "{ctx}: dock {dock:?} leaves sidebar {sb:?}");
                        assert!((footer[1] - (dock[1] + dock[3]) - 10.0).abs() < 0.5, "{ctx}: dock {dock:?} not right above footer {footer:?}");
                        assert!(w.fit == dock_fit(sidebar_w - 20.0 - w.lead), "{ctx}");
                        assert_eq!(w.visible, count.min(w.fit), "{ctx}");
                        let shown: Vec<[f32; 4]> = ids.iter().filter_map(|id| shown_rect(&rt, id)).collect();
                        assert_eq!(shown.len(), w.visible, "{ctx}: drawn buttons");
                        for (i, r) in shown.iter().enumerate() {
                            assert!((r[2] - DOCK_BUTTON).abs() < 0.01 && (r[3] - DOCK_BUTTON).abs() < 0.01, "{ctx}: button {i} is {r:?}");
                            assert!(r[0] + r[2] <= dock[0] + dock[2] + 0.5, "{ctx}: button {i} clipped {r:?}");
                            if i > 0 {
                                assert!((r[0] - shown[i - 1][0] - DOCK_BUTTON - DOCK_GAP).abs() < 0.01, "{ctx}: gap before {i}");
                            }
                        }
                        let first_space = rt.state.b.spaces[rt.state.spaces_footer.window(&rt.state.b, sidebar_w).range().start].id;
                        let dot = rect_of(&rt, &format!("/space-{}", first_space.0)).expect("first space dot");
                        assert!(((shown[0][0] + 14.0) - (dot[0] + dot[2] * 0.5)).abs() < 0.01, "{ctx}: first centre {:?} vs dot {dot:?}", shown[0]);
                        let overflow = count > w.fit;
                        assert_eq!(rect_of(&rt, "/ext-dock-prev").is_some(), overflow, "{ctx}: prev chevron");
                        assert_eq!(rect_of(&rt, "/ext-dock-next").is_some(), overflow, "{ctx}: next chevron");
                        for key in ["/ext-dock-prev", "/ext-dock-next"] {
                            if let Some(r) = rect_of(&rt, key) {
                                assert!(r[2] >= 17.9 && r[0] + r[2] <= dock[0] + dock[2] + 0.5, "{ctx}: {key} {r:?} clipped in dock {dock:?}");
                            }
                        }
                        assert!(rect_of(&rt, "/ext-more").is_none(), "{ctx}: no +N");
                    }
                }
            }
        }
    }

    /// Chevrons, the wheel and the trackpad reach every extension in its stable order, and stop at
    /// both ends.
    #[test]
    fn every_extension_is_reachable() {
        use rune::{Env, GesturePhase, Runtime, WheelEvent};
        let mut st = State::demo();
        st.extensions = fake(12);
        let order: Vec<String> = st.extensions.iter().map(|e| e.id.clone()).collect();
        let mut rt = Runtime::new(st, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let visible = dock_window(&rt.state).visible;
        assert_eq!(visible, 7);
        let drawn = |rt: &Runtime<State>| -> Vec<String> { order.iter().filter(|id| shown_rect(rt, id).is_some()).cloned().collect() };
        let press = |rt: &mut Runtime<State>, key: &str| {
            let ([x, y, w, h], _) = rt.presented(key).expect(key);
            rt.pointer_down(x + w / 2.0, y + h / 2.0);
            rt.pointer_up(x + w / 2.0, y + h / 2.0);
            rt.frame(1.0);
        };
        assert_eq!(drawn(&rt), order[0..7]);
        // Previous is off at the start: pressing it moves nothing.
        press(&mut rt, "ext-dock-prev");
        assert_eq!(rt.state.ext_dock.scroll.first, 0);
        let mut seen = drawn(&rt);
        press(&mut rt, "ext-dock-next");
        assert_eq!(rt.state.ext_dock.scroll.first, 5, "the next full set, as far as there are icons");
        assert_eq!(drawn(&rt), order[5..12]);
        seen.extend(drawn(&rt));
        // Clamped at the end.
        press(&mut rt, "ext-dock-next");
        assert_eq!(rt.state.ext_dock.scroll.first, 5);
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 12, "every extension reachable");

        // Wheel over the track: a notch is one icon, down/left reveals earlier ones.
        let ([x, y, w, h], _) = rt.presented("ext-dock-track").unwrap();
        let (cx, cy) = (x + w / 2.0, y + h / 2.0);
        let notch = |dy: f32| WheelEvent::new(0.0, dy).notch(true).phase(GesturePhase::Moved).at(cx, cy);
        rt.wheel_event(notch(10.0));
        rt.frame(1.0);
        assert_eq!(rt.state.ext_dock.scroll.first, 4);
        for _ in 0..10 {
            rt.wheel_event(notch(10.0));
        }
        rt.frame(1.0);
        assert_eq!(rt.state.ext_dock.scroll.first, 0, "clamped at the start");
        // A swipe slides the row with the fingers, momentum too, and it rests on whole icons.
        let pad = |dx: f32, phase, momentum| WheelEvent::new(dx, 0.0).precise(true).momentum(momentum).phase(phase).at(cx, cy);
        rt.wheel_event(pad(-10.0, GesturePhase::Began, false));
        rt.wheel_event(pad(-20.0, GesturePhase::Moved, false));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.ext_dock.scroll.first, 1, "30pt is one icon");
        assert_eq!(rt.state.ext_dock.scroll.pull(), 30.0 - (DOCK_BUTTON + DOCK_GAP));
        rt.wheel_event(pad(-500.0, GesturePhase::Moved, true));
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.ext_dock.scroll.first, 5, "clamped at the end");
        // What the app's `poll` does, which this view alone has none of.
        rt.update(|s, tx| assert!(rest(s, 100.0, tx)));
        rt.frame(1.0);
        assert_eq!(rt.state.ext_dock.scroll.pull(), 0.0, "and back from its give");
        rt.update(|s, tx| assert!(rest(s, 200.0, tx)));
        rt.frame(1.0);
        assert_eq!(drawn(&rt), order[5..12]);

        // Fewer extensions later (one removed): the offset clamps, nothing blank.
        rt.update(|s, _| s.extensions.truncate(9));
        rt.frame(1.0);
        assert_eq!(dock_window(&rt.state).offset, 2);
        assert_eq!(drawn(&rt).len(), 7);
    }

    /// The pinned list sets the dock's order; an open extension page keeps its tab row wherever the
    /// dock is scrolled, so scrolling never adds or removes a row (round 2 UI F4).
    #[test]
    fn the_pinned_order_holds_and_an_open_extension_page_keeps_its_row() {
        let mut st = State::demo();
        st.extensions = fake(12);
        let ids: Vec<String> = st.extensions.iter().map(|e| e.id.clone()).collect();
        let _ = st.set_setting("sidebar.pinned_extensions", lointain_core::config_edit::TomlValue::StrArray(vec![ids[11].clone(), ids[3].clone(), "unknown".into(), ids[0].clone()]));
        let order: Vec<&str> = dock_extensions(&st).iter().map(|e| e.id.as_str()).collect();
        assert_eq!(order, [ids[11].as_str(), ids[3].as_str(), ids[0].as_str()]);
        let _ = st.set_setting("sidebar.pinned_extensions", lointain_core::config_edit::TomlValue::StrArray(vec![]));
        let sp = st.b.active_space;
        let tab = st.b.new_tab(sp, &format!("chrome-extension://{}/popup.html", ids[11])).unwrap();
        assert!(st.visible_ordered().contains(&tab), "out of view: a row");
        assert!(reveal(&mut st, &ids[11]));
        assert_eq!(st.ext_dock.scroll.first, 5, "the least scroll that shows it");
        assert!(st.visible_ordered().contains(&tab), "in view: still a row");
        st.ext_manager.pins_cleared = true;
        assert!(dock(&st, &crate::view::look(&st), false).is_none(), "cleared pins: no dock");
    }

    /// The whole app (poll, keys and all) over the demo state with `count` extensions.
    fn whole_app(count: usize) -> (rune::Runtime<State>, Vec<String>) {
        let mut st = State::demo();
        st.extensions = fake(count);
        let ids = st.extensions.iter().map(|e| e.id.clone()).collect();
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(st));
        let mut rt = rune::App::new(crate::spec()).headless_runtime((1320.0, 860.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        (rt, ids)
    }

    fn tap(rt: &mut rune::Runtime<State>, key: &str) {
        let ([x, y, w, h], _) = rt.presented(key).unwrap_or_else(|| panic!("{key} is not drawn"));
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0);
    }

    fn press(rt: &mut rune::Runtime<State>, key: rune::Key) {
        rt.key(rune::KeyEvent { key, mods: Default::default() });
        rt.frame(1.0);
    }

    fn rows(rt: &rune::Runtime<State>, tab: lointain_core::TabId) -> usize {
        rt.elements().iter().filter(|e| e.key.as_deref() == Some(&format!("tab-{}", tab.0)) && !e.exiting).count()
    }

    /// F1: opening an extension from the bar (or the strip, or anywhere) scrolls the dock to its
    /// button, drawn and active; scrolled away by hand, its tab gets its row and keyboard place
    /// back, once; becoming active again brings the dock back to it.
    #[test]
    fn the_dock_follows_the_open_extension_and_a_scrolled_away_tab_keeps_its_row() {
        let (mut rt, ids) = whole_app(12);
        assert_eq!(rt.state.ext_dock.scroll.first, 0);
        // What the command bar's `ext:` row runs, with extensions set to open as a tab.
        rt.update(|s, _| { let _ = s.set_setting("sidebar.extension_open", lointain_core::config_edit::TomlValue::Str("tab".into())); });
        let cmd = format!("ext:chrome-extension://{}/popup.html", ids[11]);
        rt.update(|s, _| assert!(run(s, &cmd)));
        rt.frame(1.0);
        let tab = rt.state.b.current().active.unwrap();
        assert_eq!(rt.state.b.tab(tab).and_then(|t| extension_id_of_url(&t.url)), Some(ids[11].as_str()));
        assert_eq!(rt.state.ext_dock.scroll.first, 5, "the dock scrolled to the 12th");
        assert!(shown_rect(&rt, &ids[11]).is_some(), "its button is drawn");
        assert!(is_active(&rt.state, &ids[11]), "and active");
        assert_eq!(rows(&rt, tab), 1, "its page has one row too");
        let slot = rt.state.visible_ordered().iter().position(|t| *t == tab);

        // Scrolled away by hand: the dock stays there; the row and its ⌘ number do not move.
        for _ in 0..5 {
            tap(&mut rt, "ext-dock-prev");
        }
        assert_eq!(rt.state.ext_dock.scroll.first, 0, "a manual scroll is not undone");
        assert!(shown_rect(&rt, &ids[11]).is_none());
        assert_eq!(rows(&rt, tab), 1, "the open extension page keeps one row");
        assert_eq!(rt.state.visible_ordered().iter().position(|t| *t == tab), slot, "same ⌘ number");

        // Another tab, then back with its ⌘ number: the dock follows it again.
        let n = rt.state.visible_ordered().iter().position(|t| *t == tab).unwrap();
        assert!(n < 8, "reachable by ⌘{}", n + 1);
        let other = *rt.state.visible_ordered().iter().find(|t| **t != tab).unwrap();
        rt.update(|s, _| s.select(other));
        rt.frame(1.0);
        assert_eq!(rt.state.ext_dock.scroll.first, 0);
        rt.update(|s, _| s.nth_tab(n as u8 + 1));
        rt.frame(1.0);
        assert_eq!(rt.state.b.current().active, Some(tab));
        assert_eq!(rt.state.ext_dock.scroll.first, 5, "activating its tab reveals its button");
        assert_eq!(rows(&rt, tab), 1, "and its row stays, once");
        // ⌃Tab steps to its neighbours in the sidebar's order.
        let visible = rt.state.visible_ordered();
        let here = visible.iter().position(|t| *t == tab).unwrap();
        rt.update(|s, _| s.cycle_tab(1));
        assert_eq!(rt.state.b.current().active, Some(visible[(here + 1) % visible.len()]));
        rt.update(|s, _| s.select(tab));
        rt.update(|s, _| s.cycle_tab(-1));
        assert_eq!(rt.state.b.current().active, Some(visible[(here + visible.len() - 1) % visible.len()]));

        // An open popup follows the same rule.
        rt.update(|s, _| {
            s.ext_dock.scroll.first = 5;
            s.popover = Some(s.extensions[0].id.clone());
        });
        rt.frame(1.0);
        assert_eq!(rt.state.ext_dock.scroll.first, 0, "a popup opened away from the dock brings its button in");
    }

    /// A sideways swipe on the dock's heading, its row or the gap under it slides the row, and changes
    /// no Space.
    #[test]
    fn a_swipe_anywhere_on_the_dock_slides_it() {
        for at in ["heading", "row", "gap"] {
            let (mut rt, _) = whole_app(12);
            let space = rt.state.b.active_space;
            let dock = rect_of(&rt, "/extensions").unwrap();
            let y = dock[1] + match at { "heading" => 12.0, "row" => 40.0, _ => dock[3] + 5.0 };
            for (dx, phase) in [(-60.0, rune::GesturePhase::Began), (-200.0, rune::GesturePhase::Moved), (0.0, rune::GesturePhase::Ended)] {
                rt.wheel_event(rune::WheelEvent::new(dx, 0.0).precise(true).phase(phase).at(dock[0] + 90.0, y));
                rt.frame(1.0 / 60.0);
            }
            rt.frame(1.0);
            assert_eq!((rt.state.ext_dock.scroll.first, rt.state.b.active_space), (5, space), "{at}");
        }
    }

    /// F2: Return on a focused chevron walks to its end and stays there, focus included.
    #[test]
    fn return_on_a_chevron_stops_at_the_end() {
        let (mut rt, _) = whole_app(12);
        rt.update(|_, tx| tx.focus("ext-dock-next", true));
        rt.frame(1.0);
        for _ in 0..8 {
            press(&mut rt, rune::Key::Enter);
        }
        assert_eq!(rt.state.ext_dock.scroll.first, 5, "clamped at the end, never walked back");
        assert_eq!(rt.presented_focus_key(), Some("ext-dock-next"), "focus stays on the spent chevron");
        rt.update(|_, tx| tx.focus("ext-dock-prev", true));
        rt.frame(1.0);
        for _ in 0..8 {
            press(&mut rt, rune::Key::Enter);
        }
        assert_eq!(rt.state.ext_dock.scroll.first, 0);
        assert_eq!(rt.presented_focus_key(), Some("ext-dock-prev"));
    }

    /// F5: the buttons take focus; arrows move between them and scroll the dock to keep the
    /// focused one in view; Return opens the focused one.
    #[test]
    fn arrow_keys_walk_the_dock_buttons() {
        let (mut rt, ids) = whole_app(12);
        let key = |i: usize| format!("ext-{}", ids[i]);
        rt.update(|_, tx| tx.focus(key(0), true));
        rt.frame(1.0);
        assert_eq!(rt.presented_focus_key(), Some(key(0).as_str()));
        press(&mut rt, rune::Key::Left);
        assert_eq!(rt.presented_focus_key(), Some(key(0).as_str()), "clamped at the first");
        for i in 1..=7 {
            press(&mut rt, rune::Key::Right);
            assert_eq!(rt.presented_focus_key(), Some(key(i).as_str()));
        }
        assert_eq!(rt.state.ext_dock.scroll.first, 1, "the 8th came into view, one icon");
        press(&mut rt, rune::Key::End);
        assert_eq!(rt.presented_focus_key(), Some(key(11).as_str()));
        assert_eq!(rt.state.ext_dock.scroll.first, 5);
        press(&mut rt, rune::Key::Home);
        assert_eq!(rt.presented_focus_key(), Some(key(0).as_str()));
        assert_eq!(rt.state.ext_dock.scroll.first, 0);
        let tabs = rt.state.b.tabs.len();
        press(&mut rt, rune::Key::Enter);
        assert_eq!(rt.state.popover.as_deref(), Some(ids[0].as_str()), "Return opened the focused extension");
        assert_eq!(rt.state.b.tabs.len(), tabs, "not as a tab");
    }

    /// F6: a popup closes when its button leaves the window, and only then: one opened while its
    /// button was out of view survives steps that keep it out of view.
    #[test]
    fn a_step_closes_only_a_popup_whose_button_leaves_the_view() {
        let mut st = State::demo();
        st.extensions = fake(12);
        let ids: Vec<String> = st.extensions.iter().map(|e| e.id.clone()).collect();
        let notch = Move::Wheel(rune::WheelEvent::new(0.0, -10.0).notch(true));
        st.popover = Some(ids[11].clone());
        assert!(on_dock_move(&mut st, notch, false, &mut rune::Tx::default()));
        assert_eq!(st.ext_dock.scroll.first, 1);
        assert_eq!(st.popover.as_deref(), Some(ids[11].as_str()), "out of view before and after: kept");
        st.ext_dock.scroll.first = 0;
        st.popover = Some(ids[0].clone());
        assert!(on_dock_move(&mut st, notch, false, &mut rune::Tx::default()));
        assert_eq!(st.popover, None, "left the view: closed");
    }

    fn info(rt: &rune::Runtime<State>, key: &str) -> rune::ElementInfo {
        rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("{key} is not drawn"))
    }

    fn a11y_node(v: &rune::rune_json::Value, key: &str) -> Option<rune::rune_json::Value> {
        if v.get("key").and_then(|k| k.as_str()) == Some(key) {
            return Some(v.clone());
        }
        v.get("children").and_then(|c| c.as_array()).and_then(|c| c.iter().find_map(|c| a11y_node(c, key)))
    }

    /// Round 2 UI F1, F11: in every Space (grey Personal, pink Work, green), the active button is
    /// the strongest in the row: opaque white with a dark ring (3:1 or more against white, so
    /// against the pale sidebar too), and an open popup's ring is heavier still. Idle buttons on
    /// the grey Space keep a hairline.
    #[test]
    fn the_active_button_is_the_strongest_in_every_space() {
        use rune::{Env, Runtime};
        for space in 0..3 {
            let mut st = State::demo();
            st.extensions = fake(12);
            let ids: Vec<String> = st.extensions.iter().map(|e| e.id.clone()).collect();
            let sp = st.b.spaces[space].id;
            st.switch_space(sp);
            let _ = st.set_setting("sidebar.extension_open", lointain_core::config_edit::TomlValue::Str("tab".into()));
            open(&mut st, &ids[1]);
            let mut rt = Runtime::new(st, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0);
            let active = info(&rt, &format!("ext-{}", ids[1]));
            let idle = info(&rt, &format!("ext-{}", ids[2]));
            let ctx = format!("space {space}");
            assert!(active.fill.a > 0.9 && active.fill.luminance() > 0.99, "{ctx}: active is white, got {}", active.fill.hex());
            assert!(active.fill.a > idle.fill.a, "{ctx}: active {} not stronger than idle {}", active.fill.hex(), idle.fill.hex());
            let ring = active.border_color.expect("a ring");
            assert!(contrast(ring, rune::Color::WHITE) >= 3.0, "{ctx}: ring {} is {:.2}:1", ring.hex(), contrast(ring, rune::Color::WHITE));
            let l = crate::view::look(&rt.state);
            let [_, a, b, _] = l.space.to_oklab();
            if a.hypot(b) < 0.02 {
                assert!(idle.border_color.is_some(), "{ctx}: a grey Space keeps the idle hairline");
            }
            // Announced as pressed, with its place in the whole list.
            let tree = rt.accessibility_json();
            let node = a11y_node(&tree, &format!("ext-{}", ids[1])).expect("a11y node");
            let text = node.to_string();
            assert!(text.contains("\"position\":2"), "{ctx}: {text}");
            let track = a11y_node(&tree, "ext-dock-track").expect("track").to_string();
            assert!(track.contains("7 of 12"), "{ctx}: the count is announced: {track}");
            assert!(text.contains("checked") || text.contains("pressed") || text.contains("toggled"), "{ctx}: no pressed state in {text}");
        }
        // An open popup: heavier ring, announced expanded.
        let mut st = State::demo();
        st.extensions = fake(12);
        let id = st.extensions[0].id.clone();
        st.popover = Some(id.clone());
        let mut rt = Runtime::new(st, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        let b = info(&rt, &format!("ext-{id}"));
        assert_eq!(b.expanded, Some(true));
        assert!(b.fill.luminance() > 0.99 && b.border_color.is_some());
    }

    /// Round 2 UI F2: no tooltip in the dock or over it. Resting on a dock button, or reaching it
    /// with the keyboard, puts its name in the heading (puzzle kept); resting on a Space dot or a
    /// footer button while the dock shows puts that name there too. Without a dock the footer's
    /// tooltips come back.
    #[test]
    fn names_show_in_the_heading_not_in_tooltips_over_either_row() {
        let (mut rt, ids) = whole_app(12);
        let heading = |rt: &rune::Runtime<State>| -> Option<String> {
            rt.elements().into_iter().find(|e| e.key.as_deref() == Some("ext-dock-readout") && !e.exiting).and_then(|e| e.text)
        };
        assert_eq!(heading(&rt), None, "EXTENSIONS at rest");
        assert!(rect_of(&rt, "/ext-dock-label").is_some());
        let hover = |rt: &mut rune::Runtime<State>, key: &str| {
            let ([x, y, w, h], _) = rt.presented(key).unwrap_or_else(|| panic!("{key}"));
            rt.pointer_move(x + w / 2.0, y + h / 2.0);
            rt.frame(1.0);
            rt.frame(2.0);
        };
        for i in [0usize, 6] {
            hover(&mut rt, &format!("ext-{}", ids[i]));
            assert_eq!(heading(&rt).as_deref(), Some(format!("Extension {i}").as_str()));
            assert!(rt.help_tooltip().is_none(), "no tooltip over the Spaces row: {:?}", rt.help_tooltip());
            assert!(rect_of(&rt, "/ext-dock-next").is_some(), "chevrons stay");
        }
        let work = rt.state.b.spaces[1].clone();
        hover(&mut rt, &format!("space-{}", work.id.0));
        assert_eq!(heading(&rt).as_deref(), Some(work.name.as_str()));
        assert!(rt.help_tooltip().is_none(), "no Space tooltip over the dock");
        // Round 3 F2: the footer's icon buttons name nothing up there, and show no tooltip.
        hover(&mut rt, "new-space-button");
        assert_eq!(heading(&rt), None, "New space is not named in the heading");
        assert!(rt.help_tooltip().is_none());
        rt.pointer_leave();
        rt.frame(3.0);
        assert_eq!(heading(&rt), None, "back to EXTENSIONS on leave");

        // The keyboard: focus with its ring names the button; arrows move the name with it.
        rt.update(|_, tx| tx.focus(format!("ext-{}", ids[0]), true));
        rt.frame(4.0);
        press(&mut rt, rune::Key::Right);
        assert_eq!(heading(&rt).as_deref(), Some("Extension 1"));

        // No dock: the footer's tooltips are back.
        let (mut rt, _) = whole_app(0);
        let work = rt.state.b.spaces[1].clone();
        hover(&mut rt, &format!("space-{}", work.id.0));
        assert_eq!(rt.help_tooltip().map(|t| t.0.to_string()), Some(work.name.clone()));
    }

    /// Round 3 F2: a pointer passing over the dock and the Spaces row names nothing (entering
    /// only arms a timer: no view commit); resting `READOUT_REST` names it in one swap, the old
    /// word and mark gone in the same frame; then nothing redraws while it rests. Keyboard focus
    /// names at once.
    #[test]
    fn the_heading_names_only_what_the_pointer_rests_on() {
        let (mut rt, ids) = whole_app(12);
        let marks = ["ext-dock-label", "ext-dock-readout", "ext-dock-puzzle", "ext-dock-swatch"];
        let drawn = |rt: &rune::Runtime<State>| -> Vec<(String, bool)> {
            rt.elements().into_iter().filter_map(|e| e.key.clone().filter(|k| marks.contains(&k.as_str())).map(|k| (k, e.exiting))).collect()
        };
        let heading = |rt: &rune::Runtime<State>| -> Option<String> {
            rt.elements().into_iter().find(|e| e.key.as_deref() == Some("ext-dock-readout") && !e.exiting).and_then(|e| e.text)
        };
        let centre = |rt: &rune::Runtime<State>, key: &str| -> (f32, f32) {
            let ([x, y, w, h], _) = rt.presented(key).unwrap_or_else(|| panic!("{key}"));
            (x + w / 2.0, y + h / 2.0)
        };
        let work = rt.state.b.spaces[1].clone();
        let mut pass: Vec<String> = (0..7).map(|i| format!("ext-{}", ids[i])).collect();
        pass.push(format!("space-{}", rt.state.b.spaces[0].id.0));
        pass.push(format!("space-{}", work.id.0));
        pass.push("new-space-button".into());

        // A pass, 50 ms on each: the heading never changes. Entering only arms a timer
        // (`live_only`: Rune's debug check re-runs the view now and then and would warn if it
        // changed), and the poll reports no change.
        let polls = crate::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
        for k in &pass {
            let (x, y) = centre(&rt, k);
            rt.pointer_move(x, y);
            rt.frame(0.05);
            assert_eq!(heading(&rt), None, "passing over {k} names it");
            assert!(drawn(&rt).iter().all(|(k, exiting)| !exiting && (k == "ext-dock-label" || k == "ext-dock-puzzle")), "{k}: {:?}", drawn(&rt));
        }
        assert!(rt.live_only_warnings().is_empty(), "{:?}", rt.live_only_warnings());
        assert_eq!(crate::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws)), polls, "a passing pointer made the poll redraw");

        // A rest: nothing before READOUT_REST, the name right after, in one swap.
        let (x, y) = centre(&rt, &format!("ext-{}", ids[2]));
        rt.pointer_move(x, y);
        rt.frame(0.0);
        rt.frame(READOUT_REST - 0.05);
        assert_eq!(heading(&rt), None, "named before the rest");
        rt.frame(0.06);
        assert_eq!(heading(&rt).as_deref(), Some("Extension 2"));
        assert_eq!(drawn(&rt), vec![("ext-dock-puzzle".to_string(), false), ("ext-dock-readout".to_string(), false)], "no ghost of EXTENSIONS");

        // Resting on: no redraw at all.
        let commits = rt.present_view_commits();
        for _ in 0..120 {
            rt.frame(1.0 / 60.0);
        }
        assert_eq!(rt.present_view_commits(), commits, "the heading redrew while the pointer rested");

        // From an extension to a Space: the puzzle goes and the swatch comes in the same frame.
        let (x, y) = centre(&rt, &format!("space-{}", work.id.0));
        rt.pointer_move(x, y);
        rt.frame(0.0);
        assert_eq!(heading(&rt), None, "leaving clears the name at once");
        rt.frame(READOUT_REST + 0.01);
        assert_eq!(heading(&rt).as_deref(), Some(work.name.as_str()));
        assert_eq!(drawn(&rt), vec![("ext-dock-swatch".to_string(), false), ("ext-dock-readout".to_string(), false)], "no ghost of the puzzle");
        assert!(rt.help_tooltip().is_none());

        // The keyboard names at once, with no rest.
        rt.pointer_leave();
        rt.frame(0.0);
        rt.update(|_, tx| tx.focus(format!("ext-{}", ids[0]), true));
        rt.frame(0.0);
        rt.key(rune::KeyEvent { key: rune::Key::Right, mods: Default::default() });
        rt.frame(0.0);
        assert_eq!(heading(&rt).as_deref(), Some("Extension 1"), "focus names without waiting");
    }

    /// Round 3 F4: Tab from the heading skips a spent chevron; Shift+Tab never lands on it either.
    #[test]
    fn tab_skips_a_spent_chevron() {
        let (mut rt, _) = whole_app(12);
        rt.update(|_, tx| tx.focus("ext-dock-manage", true));
        rt.frame(1.0);
        press(&mut rt, rune::Key::Tab);
        assert_eq!(rt.presented_focus_key(), Some("ext-dock-next"), "Previous is spent at the start");
        rt.update(|s, _| s.ext_dock.scroll.first = 5);
        rt.frame(1.0);
        rt.update(|_, tx| tx.focus("ext-dock-manage", true));
        rt.frame(1.0);
        press(&mut rt, rune::Key::Tab);
        assert_eq!(rt.presented_focus_key(), Some("ext-dock-prev"));
        press(&mut rt, rune::Key::Tab);
        assert_ne!(rt.presented_focus_key(), Some("ext-dock-next"), "Next is spent at the end");
    }

    /// Round 2 UI F5: a step slides the whole row. Mid-step, the leaving button is still drawn
    /// moving left under the window's edge, and no two buttons overlap.
    #[test]
    fn a_step_slides_the_row_as_one_piece() {
        let (mut rt, ids) = whole_app(12);
        let win = rect_of(&rt, "/ext-dock-window").unwrap();
        let first = rect_of(&rt, &format!("/ext-{}", ids[0])).unwrap();
        let ([x, y, w, h], _) = rt.presented("ext-dock-next").unwrap();
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.pointer_up(x + w / 2.0, y + h / 2.0);
        rt.frame(1.0 + 0.06);
        let mut xs: Vec<(f32, String)> = (0..9).filter_map(|i| rect_of(&rt, &format!("/ext-{}", ids[i])).map(|r| (r[0], ids[i].clone()))).collect();
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        for p in xs.windows(2) {
            assert!(p[1].0 - p[0].0 >= DOCK_BUTTON + DOCK_GAP - 0.5, "buttons overlap mid-step: {xs:?}");
        }
        let leaving = rect_of(&rt, &format!("/ext-{}", ids[0])).expect("the leaving button is still drawn");
        assert!(leaving[0] < first[0] - 0.5, "it slides left: {leaving:?} from {first:?}");
        rt.frame(3.0);
        let gone = rect_of(&rt, &format!("/ext-{}", ids[0])).unwrap();
        assert!(gone[0] + gone[2] <= win[0] + 0.5, "at rest it sits past the window's edge: {gone:?} vs {win:?}");
        assert!(shown_rect(&rt, &ids[0]).is_none() && shown_rect(&rt, &ids[7]).is_some());
    }

    /// Round 2 UI F10: one Tab stop for the whole track (the button last focused, else the active
    /// one, else the first); arrows move inside it.
    #[test]
    fn the_track_is_one_tab_stop() {
        let (mut rt, ids) = whole_app(12);
        rt.update(|_, tx| tx.focus("ext-dock-next", true));
        rt.frame(1.0);
        press(&mut rt, rune::Key::Tab);
        assert_eq!(rt.presented_focus_key(), Some(format!("ext-{}", ids[0]).as_str()), "Tab enters the track");
        press(&mut rt, rune::Key::Tab);
        let after = rt.presented_focus_key().map(str::to_string);
        assert!(after.as_deref().is_some_and(|k| !k.starts_with("ext-")), "the next Tab leaves the dock: {after:?}");
        // Back into the track on the button last focused.
        rt.update(|_, tx| tx.focus(format!("ext-{}", ids[0]), true));
        rt.frame(1.0);
        press(&mut rt, rune::Key::Right);
        press(&mut rt, rune::Key::Right);
        rt.update(|_, tx| tx.focus("ext-dock-next", true));
        rt.frame(1.0);
        press(&mut rt, rune::Key::Tab);
        assert_eq!(rt.presented_focus_key(), Some(format!("ext-{}", ids[2]).as_str()));
    }

    /// Round 2 UI F6, F8: the heading opens the Extensions page; a middle click on a button closes
    /// its open page; no close badge sits on a 28pt button.
    #[test]
    fn the_heading_manages_and_a_middle_click_closes() {
        let (mut rt, ids) = whole_app(4);
        rt.update(|s, _| { let _ = s.set_setting("sidebar.extension_open", lointain_core::config_edit::TomlValue::Str("tab".into())); });
        tap(&mut rt, &format!("ext-{}", ids[2]));
        let tab = rt.state.b.current().active.unwrap();
        assert!(rt.elements().iter().all(|e| !e.key.as_deref().is_some_and(|k| k.starts_with("ext-close-"))), "no close badge");
        let ([x, y, w, h], _) = rt.presented(&format!("ext-{}", ids[2])).unwrap();
        rt.button_down(x + w / 2.0, y + h / 2.0, rune::PointerButton::Middle);
        rt.button_up(x + w / 2.0, y + h / 2.0, rune::PointerButton::Middle);
        rt.frame(2.0);
        assert!(rt.state.b.tab(tab).is_none(), "a middle click closed the page");
        tap(&mut rt, "ext-dock-manage");
        assert!(rt.state.settings_active() && rt.state.settings.section == crate::settings::Section::Extensions, "the heading opened Settings → Extensions");
    }

    /// Round 2 UI F7: on a 180pt sidebar with nine Spaces (both rows overflowing), the word
    /// EXTENSIONS fits whole: the inset goes first, then the puzzle; both chevrons stay whole.
    #[test]
    fn the_heading_word_fits_on_a_narrow_sidebar() {
        use rune::{Env, Runtime};
        for sidebar_w in [160.0_f32, 180.0, 208.0, 252.0] {
            let mut st = State::demo();
            st.theme.layout.sidebar_width = sidebar_w;
            while st.b.spaces.len() < 9 {
                let n = st.b.spaces.len();
                st.b.new_space(&format!("S{n}"));
            }
            st.extensions = fake(12);
            let mut rt = Runtime::new(st, crate::view::view, (1320.0, 860.0), Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0);
            let word = info(&rt, "ext-dock-label");
            assert!(!word.text_cut, "sidebar {sidebar_w}: EXTENSIONS is cut");
            let next = rect_of(&rt, "/ext-dock-next").unwrap();
            let dock = rect_of(&rt, "/extensions").unwrap();
            assert!(next[0] + next[2] <= dock[0] + dock[2] + 0.5 && next[2] >= 17.9, "sidebar {sidebar_w}: chevron {next:?}");
            if sidebar_w >= 252.0 {
                // Wide enough: the puzzle stays over the first button.
                let first = shown_rect(&rt, &rt.state.extensions[0].id).unwrap();
                let puzzle = rt.elements().into_iter().find(|e| e.path.contains("ext-dock-manage") && e.rect[2] == 15.0).map(|e| e.rect).unwrap();
                assert!(((puzzle[0] + 7.5) - (first[0] + 14.0)).abs() < 0.6, "puzzle {puzzle:?} over first {first:?}");
            }
        }
    }

    /// Round 2 UI F3: icon-less extensions get a coloured monogram by id, so two with the same
    /// initial differ and one keeps its colour.
    #[test]
    fn monograms_differ_by_id_and_stay_put() {
        let a = monogram_hue("nngceckbapebfimnlniiiahkandclblb");
        assert_eq!(a, monogram_hue("nngceckbapebfimnlniiiahkandclblb"));
        let hues: std::collections::HashSet<u32> = fake(12).iter().map(|e| monogram_hue(&e.id) as u32 / 20).collect();
        assert!(hues.len() >= 6, "twelve ids spread over the wheel: {hues:?}");
    }

    /// Regression: when Chromium's PrefHashFilter resets `extensions.settings.<id>` (stripping
    /// `path`/`location`/`manifest`) and GarbageCollectExtensions empties `Profile/Default/Extensions/`
    /// while the extension is still loaded and enabled in Chromium, `reload_extensions` must keep
    /// the extension and its decoded icon in the dock until Chromium itself confirms it is gone or
    /// disabled.
    #[test]
    fn live_extension_survives_disk_wipe_while_chromium_still_runs_it() {
        use lointain_core::ext_manage::{ExtInfo, Snapshot};

        let root = std::env::temp_dir().join(format!("lointain-ext-disk-wipe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let default_dir = root.join("Profile/Default");
        let bw_id = "nngceckbapebfimnlniiiahkandclblb";
        let bw_dir = default_dir.join(format!("Extensions/{bw_id}/2026.11.1_0"));
        std::fs::create_dir_all(&bw_dir).unwrap();
        std::fs::write(
            bw_dir.join("manifest.json"),
            r#"{"name":"Bitwarden","action":{"default_popup":"popup/index.html"}}"#,
        )
        .unwrap();
        std::fs::write(
            default_dir.join("Secure Preferences"),
            serde_json::json!({
                "extensions": {
                    "settings": {
                        bw_id: {
                            "location": 1,
                            "path": format!("{bw_id}/2026.11.1_0"),
                            "disable_reasons": []
                        }
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let mut st = State::demo();
        st.dir = root.clone();
        st.engine_live = true;
        assert!(st.reload_extensions(), "initial load finds Bitwarden on disk");
        assert_eq!(st.extensions.len(), 1);
        let fake_icon = rune::Pixels::from_rgba(1, 1, vec![0x17, 0x5d, 0xdc, 0xff]);
        st.extension_icons.insert(bw_id.into(), fake_icon.clone());

        // Chromium resets Secure Preferences (leaving only runtime keys, no path/location) and
        // GarbageCollectExtensions deletes Profile/Default/Extensions/<id>/.
        std::fs::remove_dir_all(default_dir.join("Extensions")).unwrap();
        std::fs::create_dir_all(default_dir.join("Extensions")).unwrap();
        std::fs::write(
            default_dir.join("Secure Preferences"),
            serde_json::json!({
                "extensions": {
                    "settings": {
                        bw_id: { "active_bit": false, "has_started_service_worker": true }
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        // 1. Before Chromium's extension manager snapshot arrives: hold the extension and ask for
        //    a refresh rather than dropping its icon from the dock.
        let (_, needs_refresh) = st.reload_extensions_checked();
        assert!(needs_refresh, "disk disappearance while live asks Chromium to confirm");
        assert_eq!(st.extensions.len(), 1, "Bitwarden stays in dock pending Chromium confirmation");
        assert_eq!(st.extensions[0].id, bw_id);
        assert!(st.extension_icons.contains_key(bw_id), "decoded icon preserved");

        // 2. Chromium answers that Bitwarden is still installed and ENABLED: it stays in the dock
        //    with its popup metadata and decoded PNG icon intact.
        st.ext_bridge.snapshot = Some(Snapshot {
            items: vec![ExtInfo {
                id: bw_id.into(),
                name: "Bitwarden".into(),
                state: "ENABLED".into(),
                location: "FROM_STORE".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        st.reload_extensions();
        assert_eq!(st.extensions.len(), 1, "Bitwarden stays in dock while Chromium reports ENABLED");
        assert_eq!(st.extensions[0].page.as_deref(), Some("popup/index.html"));
        assert!(st.extension_icons.contains_key(bw_id), "decoded icon stays intact");

        // 3. When Chromium confirms it was actually uninstalled (no longer in snapshot), it is
        //    cleanly removed from the dock.
        st.ext_bridge.snapshot = Some(Snapshot::default());
        assert!(st.reload_extensions(), "uninstalled extension is removed once Chromium confirms");
        assert!(st.extensions.is_empty(), "dock clears once Chromium confirms removal");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn off_thread_snapshot_reconciles_without_disk_io_and_reuses_icon_cache() {
        use lointain_core::ext_manage::{ExtInfo, Snapshot};

        let root = std::env::temp_dir().join(format!("lointain-ext-offthread-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let default_dir = root.join("Profile/Default");
        let id_a = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        let id_b = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        let dir_a = default_dir.join(format!("Extensions/{id_a}/1.0_0"));
        let dir_b = default_dir.join(format!("Extensions/{id_b}/1.0_0"));
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 4, 4);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&vec![0xffu8; 4 * 4 * 4]).unwrap();
        }
        std::fs::write(dir_a.join("icon.png"), &png_bytes).unwrap();
        std::fs::write(
            dir_a.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Alpha","host_permissions":["<all_urls>"],"action":{"default_popup":"p.html","default_icon":"icon.png"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir_b.join("manifest.json"),
            r#"{"manifest_version":3,"name":"Beta","permissions":["activeTab"],"action":{"default_popup":"b.html"}}"#,
        )
        .unwrap();
        std::fs::write(
            default_dir.join("Secure Preferences"),
            serde_json::json!({
                "extensions": {
                    "settings": {
                        id_a: { "location": 1, "path": format!("{id_a}/1.0_0"), "state": 1, "disable_reasons": [], "first_install_time": "100" },
                        id_b: { "location": 1, "path": format!("{id_b}/1.0_0"), "state": 1, "disable_reasons": [], "first_install_time": "200" }
                    }
                }
            })
            .to_string(),
        )
        .unwrap();

        let initial = scan_disk(&[], &root.join("Profile"));
        assert_eq!(initial.extensions.len(), 2);
        assert_eq!(initial.icons.len(), 1);
        let mut cache = IconCache::seeded(&initial.extensions, &initial.icons);

        // Apply pre-scanned snapshot to State whose dir points nowhere, proving zero disk reads.
        let mut st = State::demo();
        st.dir = std::path::PathBuf::from("/nonexistent");
        st.engine_live = true;
        let (reloaded, needs_refresh) = st.apply_extension_snapshot(initial);
        assert!(reloaded);
        assert!(!needs_refresh);
        assert_eq!(st.extensions.len(), 2);
        assert!(st.extension_icons.contains_key(id_a));
        assert!(st.ext_manager.access.contains_key(id_a));

        // Second identical snapshot is a no-op, and IconCache reuses the cached icon.
        let scan2 = scan_disk_without_icons(&[], &root.join("Profile"));
        let icons2 = cache.load(&scan2.extensions);
        assert_eq!(icons2.len(), 1);
        let (reloaded2, _) = st.apply_extension_snapshot(DiskSnapshot {
            store: None,
            extensions: scan2.extensions,
            access: scan2.access,
            icons: icons2,
            config_ids: scan2.config_ids,
        });
        assert!(!reloaded2, "identical off-thread snapshot is a no-op");

        // ext_bridge.snapshot disabling id_b filters it out while keeping id_a intact.
        st.ext_bridge.snapshot = Some(Snapshot {
            items: vec![
                ExtInfo { id: id_a.into(), name: "Alpha".into(), state: "ENABLED".into(), ..Default::default() },
                ExtInfo { id: id_b.into(), name: "Beta".into(), state: "DISABLED".into(), ..Default::default() },
            ],
            ..Default::default()
        });
        let snap3 = scan_disk(&[], &root.join("Profile"));
        let (reloaded3, _) = st.apply_extension_snapshot(snap3);
        assert!(reloaded3);
        assert_eq!(st.extensions.len(), 1);
        assert_eq!(st.extensions[0].id, id_a);
        assert!(!st.ext_manager.access.contains_key(id_b));

        // Empty disk snapshot while Chromium still reports id_a ENABLED preserves cached metadata + icon.
        let (reloaded4, needs_refresh4) = st.apply_extension_snapshot(DiskSnapshot {
            store: None,
            extensions: vec![],
            access: Default::default(),
            icons: Default::default(),
            config_ids: Default::default(),
        });
        assert!(!reloaded4, "known_extensions keeps id_a unchanged");
        assert!(needs_refresh4, "disk disappearance while live flags refresh");
        assert_eq!(st.extensions.len(), 1);
        assert!(st.extension_icons.contains_key(id_a));
        assert!(st.ext_manager.access.contains_key(id_a));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore]
    fn bench_extension_reload() {
        let root = std::env::temp_dir().join(format!("lointain-ext-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let default_dir = root.join("Profile/Default");
        std::fs::create_dir_all(&default_dir).unwrap();

        // Build a valid 64x64 RGBA PNG once.
        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 64, 64);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            let mut pixels = vec![0u8; 64 * 64 * 4];
            for (i, p) in pixels.chunks_exact_mut(4).enumerate() {
                p[0] = (i % 251) as u8;
                p[1] = ((i * 7) % 251) as u8;
                p[2] = ((i * 13) % 251) as u8;
                p[3] = 255;
            }
            w.write_image_data(&pixels).unwrap();
        }

        // 8 realistic Chrome Web Store extensions with manifests, host_permissions, and 64x64 PNGs.
        let mut ext_settings = serde_json::Map::new();
        for i in 0..8u8 {
            let id: String = (0..32).map(|j| (b'a' + ((i as usize + j * 3) % 16) as u8) as char).collect();
            let ver_dir = default_dir.join(format!("Extensions/{id}/1.{i}.0_0"));
            std::fs::create_dir_all(&ver_dir).unwrap();
            std::fs::write(ver_dir.join("icon64.png"), &png_bytes).unwrap();
            std::fs::write(
                ver_dir.join("manifest.json"),
                serde_json::json!({
                    "manifest_version": 3,
                    "name": format!("Extension {i}"),
                    "version": format!("1.{i}.0"),
                    "permissions": ["storage", "activeTab", "tabs"],
                    "host_permissions": ["<all_urls>"],
                    "action": {
                        "default_popup": "popup.html",
                        "default_icon": { "16": "icon64.png", "32": "icon64.png", "64": "icon64.png" }
                    }
                })
                .to_string(),
            )
            .unwrap();
            ext_settings.insert(
                id.clone(),
                serde_json::json!({
                    "location": 1,
                    "path": format!("{id}/1.{i}.0_0"),
                    "state": 1,
                    "disable_reasons": [],
                    "first_install_time": format!("1330000000000000{i}"),
                    "withholding_permissions": i % 2 == 0,
                    "active_permissions": {
                        "api": ["storage", "activeTab", "tabs"],
                        "explicit_hosts": ["<all_urls>"],
                        "scriptable_hosts": ["*://*/*"]
                    },
                    "runtime_granted_permissions": {
                        "explicit_hosts": ["https://github.com/*", "https://docs.rs/*"],
                        "scriptable_hosts": []
                    }
                }),
            );
        }

        // Realistic ~285 KB Preferences (mostly non-extension Chromium prefs) + Secure Preferences.
        let mut filler = serde_json::Map::new();
        for i in 0..1500 {
            filler.insert(
                format!("https://site-{i:04}.example.com:443,*"),
                serde_json::json!({
                    "last_modified": "13380000000000000",
                    "setting": {
                        "lastEngagementTime": 13380000000000000i64 + i,
                        "lastShortcutLaunchTime": 0,
                        "pointsAddedToday": 4.5,
                        "rawScore": 42.125
                    }
                }),
            );
        }
        let prefs_json = serde_json::json!({
            "profile": {
                "content_settings": { "exceptions": { "site_engagement": filler } },
                "name": "Default"
            },
            "extensions": { "settings": {} }
        })
        .to_string();
        let secure_json = serde_json::json!({
            "extensions": { "settings": ext_settings },
            "protection": { "macs": { "extensions": { "settings": {} } } }
        })
        .to_string();
        std::fs::write(default_dir.join("Preferences"), &prefs_json).unwrap();
        std::fs::write(default_dir.join("Secure Preferences"), &secure_json).unwrap();

        let mut st = State::demo();
        st.dir = root.clone();
        assert!(st.reload_extensions(), "initial load");

        let iters = 50;
        // 1. Synchronous unchanged reload (ext_bridge / fallback path).
        let t0 = std::time::Instant::now();
        for _ in 0..iters {
            assert!(!st.reload_extensions());
        }
        let sync_unchanged_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;

        // 2. Synchronous changed reload (cold icons).
        let t1 = std::time::Instant::now();
        for _ in 0..iters {
            st.extensions.clear();
            assert!(st.reload_extensions());
        }
        let sync_changed_ms = t1.elapsed().as_secs_f64() * 1000.0 / iters as f64;

        // 3. Off-thread watcher path: main-thread cost of apply_extension_snapshot on a real change.
        let prebuilt = scan_disk(&[], &root.join("Profile"));
        let mut apply_total = std::time::Duration::ZERO;
        for _ in 0..iters {
            let snap = DiskSnapshot {
                store: None,
                extensions: prebuilt.extensions.clone(),
                access: prebuilt.access.clone(),
                icons: prebuilt.icons.clone(),
                config_ids: prebuilt.config_ids.clone(),
            };
            st.extensions.clear();
            let t = std::time::Instant::now();
            assert!(st.apply_extension_snapshot(snap).0);
            apply_total += t.elapsed();
        }
        let offthread_apply_ms = apply_total.as_secs_f64() * 1000.0 / iters as f64;

        eprintln!(
            "BENCH prefs={}KB secure={}KB | sync_unchanged={:.3}ms | sync_changed={:.3}ms | offthread_apply_changed={:.4}ms | offthread_unchanged_main_thread=0.000ms",
            prefs_json.len() / 1024,
            secure_json.len() / 1024,
            sync_unchanged_ms,
            sync_changed_ms,
            offthread_apply_ms
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn clicking_same_button_after_outside_mousedown_closes_without_reopening_or_opening_tab() {
        let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
        let mut s = State::demo();
        s.engine = engine;
        s.engine_live = true;
        s.extensions = vec![Extension {
            id: "ext-a".into(),
            name: "Ext A".into(),
            page: Some("popup.html".into()),
            popup: true,
            icon: None,
        }];
        let tabs_before = s.b.tabs.len();
        let tab = s.b.current().active.unwrap();
        s.pages.attach_live(tab, s.b.tab_jar(tab));
        let btn = [10.0, 200.0, 32.0, 32.0];
        let popup_url = url_for(&s.extensions[0]).unwrap();

        // 1. Open popup via sidebar button.
        toggle_popup_at(&mut s, "ext-a", Some(btn), true);
        assert_eq!(s.popover.as_deref(), Some("ext-a"));
        assert_eq!(replay.borrow().sent.len(), 1);

        // 2. Simulate mouse-down closing the popup before mouse-up arrives (even after a long hold).
        let mut rt = rune::Runtime::new(s, crate::view::view, (700.0, 480.0), rune::Env::new(true, 1.0));
        rt.update(|st, tx| {
            let _ = st.on_engine(lointain_engine::Event::PopoverClosed, tx);
        });
        assert_eq!(rt.state.popover, None);

        // 3. Releasing that same press on ANY toggle button (sidebar dock, top strip, or Settings
        //    → Extensions → Open) must NOT reopen the popup and must NOT open a tab.
        let triggers: [Box<dyn Fn(&mut State)>; 3] = [
            Box::new(move |st| toggle_popup_at(st, "ext-a", Some(btn), true)),
            Box::new(|st| open_from_strip(st, "ext-a")),
            Box::new(|st| crate::ext_manager::open_extension(st, "ext-a")),
        ];
        for trigger in triggers {
            replay.borrow_mut().world.popover_dismissed_url = Some(popup_url.clone());
            trigger(&mut rt.state);
            assert_eq!(rt.state.popover, None, "same-press release must keep popup closed across all buttons");
            assert_eq!(rt.state.b.tabs.len(), tabs_before, "same-press release must not fall back to a tab");
            assert_eq!(replay.borrow().sent.len(), 1, "no second OpenPopover command sent");
        }

        // 4. Once that release ends (fresh click or keyboard shortcut), it opens again immediately.
        toggle_popup_at(&mut rt.state, "ext-a", Some(btn), true);
        assert_eq!(rt.state.popover.as_deref(), Some("ext-a"));
        assert_eq!(replay.borrow().sent.len(), 2);
    }

    #[test]
    fn private_browsing_refuses_extension_popup_without_opening_popup_or_tab() {
        let (engine, replay) = lointain_engine::seam::Replay::shared(vec![]);
        let mut s = State::demo();
        s.engine = engine;
        s.extensions = vec![Extension {
            id: "ext-a".into(),
            name: "Ext A".into(),
            page: Some("popup.html".into()),
            popup: true,
            icon: None,
        }];
        let (psp, _) = s.b.open_private("Private");
        let ptab = s.b.new_tab(psp, "https://example.org/").unwrap();
        s.pages.attach_live(ptab, s.b.tab_jar(ptab));
        let tabs_before = s.b.tabs.len();

        assert_eq!(popup_place(&s), None, "private page must never return a PopoverOver target");
        toggle_popup_at(&mut s, "ext-a", None, false);
        assert_eq!(s.popover, None);
        assert_eq!(s.b.tabs.len(), tabs_before, "refusing in private must not open an extension tab");
        assert!(replay.borrow().sent.is_empty(), "must not send OpenPopover in private browsing");
        assert_eq!(
            s.visible_toast().map(|t| t.message.as_str()),
            Some("Extension popups don’t open in private browsing"),
            "refusal must tell the person why"
        );

        // Headless demo Settings → Extensions → Open must also refuse in private browsing.
        s.toast.clear_all();
        crate::ext_manager::open_extension(&mut s, "ext-a");
        assert_eq!(s.popover, None);
        assert_eq!(
            s.visible_toast().map(|t| t.message.as_str()),
            Some("Extension popups don’t open in private browsing")
        );

        // "Full tab" mode (`sidebar.extension_open = "tab"`) must also refuse in private browsing
        // with the notice pill rather than opening a blocked chrome-extension:// tab.
        s.extensions.push(Extension {
            id: "ext-opts".into(),
            name: "Ext Opts".into(),
            page: Some("options.html".into()),
            popup: false,
            icon: None,
        });
        let _ = s.set_setting("sidebar.extension_open", lointain_core::config_edit::TomlValue::Str("tab".into()));
        s.toast.clear_all();
        open(&mut s, "ext-a");
        assert_eq!(s.b.tabs.len(), tabs_before, "full-tab mode must not open a private popup tab");
        assert_eq!(s.visible_toast().map(|t| t.message.as_str()), Some("Extension popups don’t open in private browsing"));
        s.toast.clear_all();
        open_from_dock(&mut s, "ext-opts");
        assert_eq!(s.b.tabs.len(), tabs_before, "full-tab mode must not open a private options tab");
        assert_eq!(s.visible_toast().map(|t| t.message.as_str()), Some("Extensions don’t open in private browsing"));
    }
}
