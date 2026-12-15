//! Native Air & Private Night web page and link context menus above CEF (`07` in
//! `target/air-twelve/review.html` `start(7)`).
//!
//! Live runs draw the menu inside the shared full-window overlay (`bar_window`), so the menu
//! floats cleanly above live CEF child windows (including split panes) and outside left/right
//! clicks anywhere dismiss it. Headless snapshots and tests (`s.bar_inline`) draw the identical
//! layer inline in the main window.
//!
//! Every action targets the exact right-clicked pane (`menu.tab`), preserving Chromium's native
//! edit, spellcheck, selection, media, extension, and frame commands via
//! `Command::PageMenuCommand` while executing Lointain's native navigation, link, preview, zoom,
//! copy, download, and element-inspection actions directly.

use std::time::Duration;

use lointain_core::TabId;
use lointain_core::link_preview::is_web_url;
use lointain_core::url;
use lointain_engine::{Command, ContextMenuItem, PageContextMenu};
use rune::{Color, Cursor, Cx, El, Key, KeyEvent, PointerEvent, Shadow, Spring, Transition, Tx, col, el, icon, row, spacer, text};

use crate::icons;
use crate::look::{Edges, Look, color, contact_shadow};
use crate::state::State;
use crate::view::look;

// ---- Sizes & Chromium command ids ---------------------------------------------------------------

/// Desktop card width matching `target/air-twelve/review.html` `.pageMenu { width: 240px }`.
pub const MENU_W: f32 = 240.0;
/// Single menu row height matching `.menu .row { height: 31px }`.
const ITEM_H: f32 = 31.0;
/// Outer padding inside the menu card matching `.menu { padding: 6px }`.
const CARD_PAD: f32 = 6.0;
/// Vertical height of a hairline separator (`5pt` top + `1pt` line + `5pt` bottom).
const SEP_H: f32 = 11.0;
/// Minimum margin kept between the menu card and any window edge.
const EDGE_PAD: f32 = 8.0;
/// Blur grace before closing when the overlay window loses focus (matches `bar::BLUR_GRACE`).
const BLUR_GRACE: Duration = Duration::from_millis(60);

// Standard CEF Alloy `cef_menu_id_t` constants (kept here so `crates/app` stays decoupled from `cef-sys`).
const MENU_ID_BACK: i32 = 100;
const MENU_ID_FORWARD: i32 = 101;
const MENU_ID_RELOAD: i32 = 102;
const MENU_ID_RELOAD_NOCACHE: i32 = 103;
const MENU_ID_STOPLOAD: i32 = 104;
const MENU_ID_UNDO: i32 = 110;
const MENU_ID_REDO: i32 = 111;
const MENU_ID_CUT: i32 = 112;
const MENU_ID_COPY: i32 = 113;
const MENU_ID_PASTE: i32 = 114;
const MENU_ID_PASTE_MATCH_STYLE: i32 = 115;
const MENU_ID_DELETE: i32 = 116;
const MENU_ID_SELECT_ALL: i32 = 117;
const MENU_ID_FIND: i32 = 130;
const MENU_ID_PRINT: i32 = 131;
const MENU_ID_VIEW_SOURCE: i32 = 132;
const MENU_ID_SPELLCHECK_FIRST: i32 = 200;
const MENU_ID_SPELLCHECK_LAST: i32 = 204;
const MENU_ID_NO_SPELLING: i32 = 205;
const MENU_ID_ADD_TO_DICTIONARY: i32 = 206;

// Chromium `RuntimeStyle::CHROME` (`chrome/app/chrome_command_ids.h`) context-menu command IDs.
// Matching by command ID (in addition to localized-safe fallbacks) ensures real Chromium menus
// never duplicate or miss edit, spellcheck, media, link, or navigation items in any locale.
const IDC_BACK: i32 = 33000;
const IDC_FORWARD: i32 = 33001;
const IDC_RELOAD: i32 = 33002;
const IDC_STOP: i32 = 33006;
const IDC_RELOAD_BYPASSING_CACHE: i32 = 33007;
const IDC_RELOAD_CLEARING_CACHE: i32 = 33009;
const IDC_VIEW_SOURCE: i32 = 35002;
const IDC_PRINT: i32 = 35003;
const IDC_SAVE_PAGE: i32 = 35004;
const IDC_ROUTE_MEDIA: i32 = 35011;
const IDC_QRCODE_GENERATOR: i32 = 35021;
const IDC_SEND_TAB_TO_SELF: i32 = 35022;
const IDC_CUT: i32 = 36000;
const IDC_COPY: i32 = 36001;
const IDC_PASTE: i32 = 36003;
const IDC_FIND: i32 = 37000;
const IDC_CONTENT_CONTEXT_OPENLINKNEWTAB: i32 = 50100;
const IDC_CONTENT_CONTEXT_OPENLINKNEWWINDOW: i32 = 50101;
const IDC_CONTENT_CONTEXT_OPENLINKOFFTHERECORD: i32 = 50102;
const IDC_CONTENT_CONTEXT_SAVELINKAS: i32 = 50103;
const IDC_CONTENT_CONTEXT_COPYLINKLOCATION: i32 = 50104;
const IDC_CONTENT_CONTEXT_OPENLINKINPROFILE: i32 = 50107;
const IDC_CONTENT_CONTEXT_OPENLINKBOOKMARKAPP: i32 = 50108;
const IDC_CONTENT_CONTEXT_MEDIA_FIRST: i32 = 50110;
const IDC_CONTENT_CONTEXT_MEDIA_LAST: i32 = 50149;
const IDC_CONTENT_CONTEXT_COPY: i32 = 50150;
const IDC_CONTENT_CONTEXT_CUT: i32 = 50151;
const IDC_CONTENT_CONTEXT_PASTE: i32 = 50152;
const IDC_CONTENT_CONTEXT_DELETE: i32 = 50153;
const IDC_CONTENT_CONTEXT_UNDO: i32 = 50154;
const IDC_CONTENT_CONTEXT_REDO: i32 = 50155;
const IDC_CONTENT_CONTEXT_SELECTALL: i32 = 50156;
const IDC_CONTENT_CONTEXT_PASTE_AND_MATCH_STYLE: i32 = 50157;
const IDC_CONTENT_CONTEXT_SEARCHWEBFOR_LEGACY: i32 = 50160;
const IDC_CONTENT_CONTEXT_INSPECTELEMENT: i32 = 50162;
const IDC_CONTENT_CONTEXT_TRANSLATE: i32 = 50170;
const IDC_CONTENT_CONTEXT_INSPECTELEMENT_ALT: i32 = 50171;
const IDC_CONTENT_CONTEXT_VIEWPAGESOURCE: i32 = 50172;
const IDC_CONTENT_CONTEXT_SEARCHWEBFOR: i32 = 50191;
const IDC_SPELLCHECK_SUGGESTION_FIRST: i32 = 50200;
const IDC_SPELLCHECK_SUGGESTION_LAST: i32 = 50204;
const IDC_SPELLCHECK_NO_SUGGESTIONS: i32 = 50205;
const IDC_SPELLCHECK_ADD_TO_DICTIONARY: i32 = 50206;
const IDC_CONTENT_CONTEXT_SHARING_GENERATE_QR_CODE: i32 = 51034;

// ---- Menu model ---------------------------------------------------------------------------------

/// One active level of an in-place extension submenu stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubmenuFrame {
    pub title: String,
    pub items: Vec<ContextMenuItem>,
}

/// Active section of the page context menu: root actions, Lointain's built-in Zoom submenu, or
/// a safe Chromium extension submenu stack (`IDC_EXTENSIONS_CONTEXT_CUSTOM_FIRST..=LAST`).
/// Non-extension Chromium native submenus (such as macOS Writing Direction and Speech) are
/// intentionally omitted because CEF's root `RunContextMenuCallback::cont` cannot dispatch
/// separate submenu delegates safely.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Section {
    Root,
    Zoom,
    ExtensionSubmenu(Vec<SubmenuFrame>),
}

/// Live state for an open web page / link context menu.
#[derive(Clone, Debug, PartialEq)]
pub struct PageMenu {
    pub ctx: PageContextMenu,
    pub tab: TabId,
    pub section: Section,
    /// Highlighted row index within the active section's entry list.
    pub sel: usize,
    /// Whether `sel` is actively highlighted (pointer hover or keyboard navigation).
    pub highlight: bool,
    /// Window blur timestamp on the app clock (seconds), settled in [`settle_focus`].
    pub blurred: Option<f64>,
    /// Last pointer position seen over menu rows so a motionless cursor never steals keyboard nav.
    pub last_pointer: Option<[f32; 2]>,
}

impl PageMenu {
    pub fn targets_tab(&self, id: TabId) -> bool {
        self.tab == id
    }
}

/// Action triggered by one row of the page context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Back,
    Forward,
    Reload,
    Stop,
    CopyPageLink,
    FindInPage,
    OpenZoomSubmenu,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    ZoomControls,
    OpenLinkNewTab,
    PreviewLink,
    CopyLink,
    DownloadLink,
    OpenSourceNewTab,
    CopySourceUrl,
    DownloadSource,
    CopySelection,
    SearchSelection,
    Inspect,
    OpenExtensionSubmenu { title: String, items: Vec<ContextMenuItem> },
    NativeCommand(i32),
    ReturnRoot,
}

/// One visual row in the rendered page context menu.
#[derive(Clone, Debug)]
pub struct Entry {
    pub label: String,
    pub shortcut: String,
    pub icon: &'static rune::Icon,
    pub action: Action,
    pub enabled: bool,
    pub checked: bool,
    pub submenu: bool,
    pub sep_before: bool,
}

// ---- Native command filtering -------------------------------------------------------------------

/// Returns `true` iff `command_id` is an actually offered, enabled, non-separator leaf command
/// safe to execute via CEF's root `RunContextMenuCallback::cont`: either a root-level leaf or a
/// nested leaf inside an enabled Chromium extension submenu (`49000..=50000`).
///
/// Shares the exact validation logic with `lointain_engine::collect_allowed_menu_commands` so
/// UI and engine guards never diverge.
pub fn is_valid_native_command(items: &[ContextMenuItem], command_id: i32) -> bool {
    lointain_engine::is_valid_menu_command(items, command_id)
}

/// Returns `true` iff `items` contains at least one safe extension leaf or non-empty nested
/// extension submenu (all within Chromium's `49000..=50000` extension range).
fn has_displayable_extension_items(items: &[ContextMenuItem]) -> bool {
    items.iter().any(|item| {
        if item.separator || !lointain_engine::is_extension_menu_command(item.command_id) {
            return false;
        }
        if item.submenu.is_empty() {
            true
        } else {
            has_displayable_extension_items(&item.submenu)
        }
    })
}

fn is_safe_extension_submenu(item: &ContextMenuItem) -> bool {
    !item.separator
        && !item.submenu.is_empty()
        && lointain_engine::is_extension_menu_command(item.command_id)
        && has_displayable_extension_items(&item.submenu)
}

fn is_copy_command(id: i32) -> bool {
    matches!(id, MENU_ID_COPY | IDC_CONTENT_CONTEXT_COPY | IDC_COPY)
}

fn is_edit_command(id: i32) -> bool {
    matches!(
        id,
        MENU_ID_UNDO
            | MENU_ID_REDO
            | MENU_ID_CUT
            | MENU_ID_COPY
            | MENU_ID_PASTE
            | MENU_ID_PASTE_MATCH_STYLE
            | MENU_ID_DELETE
            | MENU_ID_SELECT_ALL
            | IDC_CUT
            | IDC_COPY
            | IDC_PASTE
            | IDC_CONTENT_CONTEXT_UNDO
            | IDC_CONTENT_CONTEXT_REDO
            | IDC_CONTENT_CONTEXT_CUT
            | IDC_CONTENT_CONTEXT_COPY
            | IDC_CONTENT_CONTEXT_PASTE
            | IDC_CONTENT_CONTEXT_DELETE
            | IDC_CONTENT_CONTEXT_SELECTALL
            | IDC_CONTENT_CONTEXT_PASTE_AND_MATCH_STYLE
    )
}

fn is_spellcheck_command(id: i32) -> bool {
    (MENU_ID_SPELLCHECK_FIRST..=MENU_ID_SPELLCHECK_LAST).contains(&id)
        || id == MENU_ID_NO_SPELLING
        || id == MENU_ID_ADD_TO_DICTIONARY
        || (IDC_SPELLCHECK_SUGGESTION_FIRST..=IDC_SPELLCHECK_SUGGESTION_LAST).contains(&id)
        || id == IDC_SPELLCHECK_NO_SUGGESTIONS
        || id == IDC_SPELLCHECK_ADD_TO_DICTIONARY
}

fn is_superseded_nav_command(id: i32, label_lower: &str, has_link: bool) -> bool {
    if matches!(
        id,
        MENU_ID_BACK
            | MENU_ID_FORWARD
            | MENU_ID_RELOAD
            | MENU_ID_RELOAD_NOCACHE
            | MENU_ID_STOPLOAD
            | MENU_ID_FIND
            | IDC_BACK
            | IDC_FORWARD
            | IDC_RELOAD
            | IDC_STOP
            | IDC_RELOAD_BYPASSING_CACHE
            | IDC_RELOAD_CLEARING_CACHE
            | IDC_FIND
            | IDC_CONTENT_CONTEXT_INSPECTELEMENT
            | IDC_CONTENT_CONTEXT_INSPECTELEMENT_ALT
    ) {
        return true;
    }
    if has_link
        && matches!(
            id,
            IDC_CONTENT_CONTEXT_OPENLINKNEWTAB
                | IDC_CONTENT_CONTEXT_OPENLINKNEWWINDOW
                | IDC_CONTENT_CONTEXT_OPENLINKOFFTHERECORD
                | IDC_CONTENT_CONTEXT_SAVELINKAS
                | IDC_CONTENT_CONTEXT_COPYLINKLOCATION
                | IDC_CONTENT_CONTEXT_OPENLINKINPROFILE
                | IDC_CONTENT_CONTEXT_OPENLINKBOOKMARKAPP
        )
    {
        return true;
    }
    matches!(
        label_lower,
        "back"
            | "forward"
            | "reload"
            | "stop"
            | "inspect"
            | "inspect element"
            | "open link in new tab"
            | "open link in new window"
            | "open link in incognito window"
            | "copy link address"
            | "copy link"
            | "save link as..."
            | "save link as…"
            | "download linked file"
            | "preview link"
    )
}

fn is_plain_page_superseded(id: i32, label_lower: &str) -> bool {
    matches!(
        id,
        MENU_ID_PRINT
            | MENU_ID_VIEW_SOURCE
            | IDC_VIEW_SOURCE
            | IDC_PRINT
            | IDC_SAVE_PAGE
            | IDC_ROUTE_MEDIA
            | IDC_QRCODE_GENERATOR
            | IDC_SEND_TAB_TO_SELF
            | IDC_CONTENT_CONTEXT_TRANSLATE
            | IDC_CONTENT_CONTEXT_VIEWPAGESOURCE
            | IDC_CONTENT_CONTEXT_SHARING_GENERATE_QR_CODE
    ) || label_lower.starts_with("save as")
        || label_lower.starts_with("print")
        || label_lower.starts_with("view page source")
        || label_lower.starts_with("cast")
        || label_lower.starts_with("translate")
        || label_lower.starts_with("create qr")
        || label_lower.starts_with("send to your devices")
}

fn is_search_selection_command(id: i32, label_lower: &str) -> bool {
    matches!(id, IDC_CONTENT_CONTEXT_SEARCHWEBFOR | IDC_CONTENT_CONTEXT_SEARCHWEBFOR_LEGACY)
        || label_lower.starts_with("search ")
}

fn is_media_command(id: i32, label_lower: &str) -> bool {
    (IDC_CONTENT_CONTEXT_MEDIA_FIRST..=IDC_CONTENT_CONTEXT_MEDIA_LAST).contains(&id)
        || is_media_label(label_lower)
}

fn is_media_label(label_lower: &str) -> bool {
    label_lower.contains("image")
        || label_lower.contains("video")
        || label_lower.contains("audio")
        || label_lower.contains("picture in picture")
        || label_lower.contains("picture-in-picture")
        || label_lower == "loop"
        || label_lower == "mute"
        || label_lower == "unmute"
        || label_lower.contains("show all controls")
        || label_lower.contains("show controls")
}

fn shortcut_for_native(id: i32) -> &'static str {
    match id {
        MENU_ID_UNDO | IDC_CONTENT_CONTEXT_UNDO => "⌘Z",
        MENU_ID_REDO | IDC_CONTENT_CONTEXT_REDO => "⇧⌘Z",
        MENU_ID_CUT | IDC_CONTENT_CONTEXT_CUT | IDC_CUT => "⌘X",
        MENU_ID_COPY | IDC_CONTENT_CONTEXT_COPY | IDC_COPY => "⌘C",
        MENU_ID_PASTE | IDC_CONTENT_CONTEXT_PASTE | IDC_PASTE => "⌘V",
        MENU_ID_PASTE_MATCH_STYLE | IDC_CONTENT_CONTEXT_PASTE_AND_MATCH_STYLE => "⌥⇧⌘V",
        MENU_ID_SELECT_ALL | IDC_CONTENT_CONTEXT_SELECTALL => "⌘A",
        MENU_ID_PRINT | IDC_PRINT => "⌘P",
        _ => "",
    }
}

fn icon_for_native(id: i32, label_lower: &str) -> &'static rune::Icon {
    match id {
        MENU_ID_UNDO | IDC_CONTENT_CONTEXT_UNDO => &icons::ROTATE_CCW,
        MENU_ID_REDO | IDC_CONTENT_CONTEXT_REDO => &icons::RELOAD,
        MENU_ID_CUT | IDC_CONTENT_CONTEXT_CUT | IDC_CUT => &icons::PENCIL,
        MENU_ID_COPY | IDC_CONTENT_CONTEXT_COPY | IDC_COPY => &icons::COPY,
        MENU_ID_PASTE | MENU_ID_PASTE_MATCH_STYLE | IDC_CONTENT_CONTEXT_PASTE | IDC_CONTENT_CONTEXT_PASTE_AND_MATCH_STYLE | IDC_PASTE => &icons::DOCUMENT,
        MENU_ID_DELETE | IDC_CONTENT_CONTEXT_DELETE => &icons::TRASH,
        MENU_ID_SELECT_ALL | IDC_CONTENT_CONTEXT_SELECTALL => &icons::STACK,
        MENU_ID_PRINT | IDC_PRINT => &icons::PRINT,
        MENU_ID_VIEW_SOURCE | IDC_VIEW_SOURCE | IDC_CONTENT_CONTEXT_VIEWPAGESOURCE => &icons::DOCUMENT,
        MENU_ID_ADD_TO_DICTIONARY | IDC_SPELLCHECK_ADD_TO_DICTIONARY => &icons::PLUS,
        _ if (MENU_ID_SPELLCHECK_FIRST..=MENU_ID_SPELLCHECK_LAST).contains(&id)
            || (IDC_SPELLCHECK_SUGGESTION_FIRST..=IDC_SPELLCHECK_SUGGESTION_LAST).contains(&id) =>
        {
            &icons::CHECK
        }
        _ if label_lower.contains("save") || label_lower.contains("download") => &icons::DOWNLOAD,
        _ if label_lower.contains("copy") => &icons::COPY,
        _ if label_lower.contains("open") => &icons::OPEN_IN_TAB,
        _ if label_lower.contains("search") => &icons::SEARCH,
        _ if label_lower.contains("reload") => &icons::RELOAD,
        _ if label_lower.contains("frame") => &icons::SPLIT,
        _ => &icons::GLOBE,
    }
}

fn shorten_selection(text: &str) -> String {
    let trimmed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (i, ch) in trimmed.chars().enumerate() {
        if i >= 22 {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

fn copyable_page_url(s: &State, menu: &PageMenu) -> Option<String> {
    let candidate = if !menu.ctx.page_url.is_empty() {
        menu.ctx.page_url.as_str()
    } else {
        s.b.tab(menu.tab).map(|t| t.url.as_str()).unwrap_or("")
    };
    let trimmed = candidate.trim();
    if trimmed.is_empty() || trimmed == "about:blank" || url::is_internal(trimmed) {
        None
    } else {
        Some(trimmed.to_string())
    }
}

// ---- Menu entries -------------------------------------------------------------------------------

/// Builds the ordered row list for the current menu section.
pub fn entries(s: &State, menu: &PageMenu) -> Vec<Entry> {
    match &menu.section {
        Section::Root => root_entries(s, menu),
        Section::Zoom => zoom_entries(s, menu),
        Section::ExtensionSubmenu(stack) => match stack.last() {
            Some(frame) => extension_submenu_entries(frame),
            None => root_entries(s, menu),
        },
    }
}

fn extension_submenu_entries(frame: &SubmenuFrame) -> Vec<Entry> {
    let mut out = vec![Entry {
        label: frame.title.clone(),
        shortcut: String::new(),
        icon: &icons::BACK,
        action: Action::ReturnRoot,
        enabled: true,
        checked: false,
        submenu: false,
        sep_before: false,
    }];
    let mut pending_sep = true;
    for item in &frame.items {
        if item.separator {
            pending_sep = true;
            continue;
        }
        if !lointain_engine::is_extension_menu_command(item.command_id) {
            continue;
        }
        let lower = item.label.to_lowercase();
        let has_sub = !item.submenu.is_empty();
        if has_sub && !has_displayable_extension_items(&item.submenu) {
            continue;
        }
        out.push(Entry {
            label: item.label.clone(),
            shortcut: String::new(),
            icon: icon_for_native(item.command_id, &lower),
            action: if has_sub {
                Action::OpenExtensionSubmenu { title: item.label.clone(), items: item.submenu.clone() }
            } else {
                Action::NativeCommand(item.command_id)
            },
            enabled: item.enabled,
            checked: item.checked,
            submenu: has_sub,
            sep_before: pending_sep,
        });
        pending_sep = false;
    }
    out
}

fn zoom_state(s: &State, menu: &PageMenu) -> (u32, bool, bool) {
    if let Some(z) = s.zoom.get(&menu.tab) {
        (z.percent, z.can_in, z.can_out)
    } else {
        let p = if menu.ctx.zoom_percent == 0 { 100 } else { menu.ctx.zoom_percent };
        (p, menu.ctx.zoom_can_in, menu.ctx.zoom_can_out)
    }
}

fn zoom_entries(s: &State, menu: &PageMenu) -> Vec<Entry> {
    let (percent, can_in, can_out) = zoom_state(s, menu);
    vec![
        Entry {
            label: format!("Zoom ({percent}%)"),
            shortcut: String::new(),
            icon: &icons::BACK,
            action: Action::ReturnRoot,
            enabled: true,
            checked: false,
            submenu: false,
            sep_before: false,
        },
        Entry {
            label: "Zoom In".into(),
            shortcut: s.keymap.hint("page.zoom_in"),
            icon: &icons::ZOOM_IN,
            action: Action::ZoomIn,
            enabled: can_in,
            checked: false,
            submenu: false,
            sep_before: true,
        },
        Entry {
            label: "Zoom Out".into(),
            shortcut: s.keymap.hint("page.zoom_out"),
            icon: &icons::ZOOM_OUT,
            action: Action::ZoomOut,
            enabled: can_out,
            checked: false,
            submenu: false,
            sep_before: false,
        },
        Entry {
            label: "Actual Size".into(),
            shortcut: s.keymap.hint("page.zoom_reset"),
            icon: &icons::ZOOM_RESET,
            action: Action::ZoomReset,
            enabled: percent != 100,
            checked: false,
            submenu: false,
            sep_before: false,
        },
        Entry {
            label: "Zoom Controls…".into(),
            shortcut: String::new(),
            icon: &icons::SETTINGS,
            action: Action::ZoomControls,
            enabled: true,
            checked: false,
            submenu: false,
            sep_before: true,
        },
    ]
}

fn push_group_entry(out: &mut Vec<Entry>, mut entry: Entry, group_start: &mut bool) {
    if *group_start && !out.is_empty() {
        entry.sep_before = true;
    }
    *group_start = false;
    out.push(entry);
}

fn root_entries(s: &State, menu: &PageMenu) -> Vec<Entry> {
    let ctx = &menu.ctx;
    let has_link = !ctx.link_url.trim().is_empty();
    let has_selection = !ctx.selection_text.trim().is_empty();
    let has_media = ctx.media_type != 0 || ctx.has_image || !ctx.source_url.trim().is_empty();
    let is_editable = ctx.is_editable;
    let plain_page = !has_link && !has_selection && !has_media && !is_editable;
    let link_only = has_link && !has_selection && !has_media && !is_editable;

    let mut out: Vec<Entry> = Vec::new();
    let mut consumed_native: Vec<i32> = Vec::new();

    // 1. Spellcheck suggestions (editable field with misspelled word).
    if is_editable {
        let mut group_start = true;
        for item in &ctx.native_items {
            if !item.separator && item.submenu.is_empty() && item.command_id > 0 && is_spellcheck_command(item.command_id) {
                consumed_native.push(item.command_id);
                let lower = item.label.to_lowercase();
                push_group_entry(
                    &mut out,
                    Entry {
                        label: item.label.clone(),
                        shortcut: String::new(),
                        icon: icon_for_native(item.command_id, &lower),
                        action: Action::NativeCommand(item.command_id),
                        enabled: item.enabled,
                        checked: item.checked,
                        submenu: false,
                        sep_before: false,
                    },
                    &mut group_start,
                );
            }
        }
    }

    // 2. Link actions (exact match to review.html start(7) link mode).
    if has_link {
        let mut group_start = true;
        let web_link = is_web_url(&ctx.link_url);
        push_group_entry(
            &mut out,
            Entry {
                label: "Open link in new tab".into(),
                shortcut: "⌘↵".into(),
                icon: &icons::OPEN_IN_TAB,
                action: Action::OpenLinkNewTab,
                enabled: true,
                checked: false,
                submenu: false,
                sep_before: false,
            },
            &mut group_start,
        );
        if web_link {
            push_group_entry(
                &mut out,
                Entry {
                    label: "Preview link".into(),
                    shortcut: "⇧ Click".into(),
                    icon: &icons::SPARK,
                    action: Action::PreviewLink,
                    enabled: true,
                    checked: false,
                    submenu: false,
                    sep_before: false,
                },
                &mut group_start,
            );
        }
        push_group_entry(
            &mut out,
            Entry {
                label: "Copy link".into(),
                shortcut: String::new(),
                icon: &icons::COPY,
                action: Action::CopyLink,
                enabled: true,
                checked: false,
                submenu: false,
                sep_before: false,
            },
            &mut group_start,
        );
        if web_link {
            push_group_entry(
                &mut out,
                Entry {
                    label: "Download linked file".into(),
                    shortcut: String::new(),
                    icon: &icons::DOWNLOAD,
                    action: Action::DownloadLink,
                    enabled: true,
                    checked: false,
                    submenu: false,
                    sep_before: false,
                },
                &mut group_start,
            );
        }
    }

    // 3. Selection actions (non-editable text selection, or selection search).
    if has_selection {
        let mut group_start = true;
        if !is_editable {
            let native_copy = ctx
                .native_items
                .iter()
                .find(|i| !i.separator && i.submenu.is_empty() && i.command_id > 0 && is_copy_command(i.command_id));
            if let Some(nc) = native_copy {
                consumed_native.push(nc.command_id);
            }
            push_group_entry(
                &mut out,
                Entry {
                    label: native_copy
                        .map(|n| n.label.clone())
                        .filter(|l| !l.is_empty())
                        .unwrap_or_else(|| "Copy".into()),
                    shortcut: "⌘C".into(),
                    icon: &icons::COPY,
                    action: if let Some(nc) = native_copy {
                        Action::NativeCommand(nc.command_id)
                    } else {
                        Action::CopySelection
                    },
                    enabled: native_copy.map(|n| n.enabled).unwrap_or(true),
                    checked: false,
                    submenu: false,
                    sep_before: false,
                },
                &mut group_start,
            );
        }
        let snippet = shorten_selection(&ctx.selection_text);
        if !snippet.is_empty() {
            push_group_entry(
                &mut out,
                Entry {
                    label: format!("Search for “{snippet}”"),
                    shortcut: String::new(),
                    icon: &icons::SEARCH,
                    action: Action::SearchSelection,
                    enabled: true,
                    checked: false,
                    submenu: false,
                    sep_before: false,
                },
                &mut group_start,
            );
        }
    }

    // 4. Editable field commands (only real commands offered by Chromium's MenuModel — never fabricated).
    if is_editable {
        let mut group_start = true;
        for item in &ctx.native_items {
            if !item.separator && item.submenu.is_empty() && item.command_id > 0 && is_edit_command(item.command_id) {
                consumed_native.push(item.command_id);
                let lower = item.label.to_lowercase();
                push_group_entry(
                    &mut out,
                    Entry {
                        label: item.label.clone(),
                        shortcut: shortcut_for_native(item.command_id).into(),
                        icon: icon_for_native(item.command_id, &lower),
                        action: Action::NativeCommand(item.command_id),
                        enabled: item.enabled,
                        checked: item.checked,
                        submenu: false,
                        sep_before: false,
                    },
                    &mut group_start,
                );
            }
        }
    }

    // 5. Media commands (images, video, audio, canvas).
    if has_media {
        let mut group_start = true;
        let mut added_media = false;
        for item in &ctx.native_items {
            if item.separator || consumed_native.contains(&item.command_id) {
                continue;
            }
            let lower = item.label.to_lowercase();
            // Omit Chromium native submenus: CEF's root `cont(id)` cannot dispatch separate
            // submenu delegates safely.
            if !item.submenu.is_empty() || item.command_id <= 0 {
                continue;
            }
            if is_media_command(item.command_id, &lower) {
                consumed_native.push(item.command_id);
                added_media = true;
                push_group_entry(
                    &mut out,
                    Entry {
                        label: item.label.clone(),
                        shortcut: shortcut_for_native(item.command_id).into(),
                        icon: icon_for_native(item.command_id, &lower),
                        action: Action::NativeCommand(item.command_id),
                        enabled: item.enabled,
                        checked: item.checked,
                        submenu: false,
                        sep_before: false,
                    },
                    &mut group_start,
                );
            }
        }
        if !added_media && is_web_url(&ctx.source_url) {
            let noun = match ctx.media_type {
                2 => "video",
                3 => "audio",
                _ => "image",
            };
            push_group_entry(
                &mut out,
                Entry {
                    label: format!("Open {noun} in new tab"),
                    shortcut: String::new(),
                    icon: &icons::OPEN_IN_TAB,
                    action: Action::OpenSourceNewTab,
                    enabled: true,
                    checked: false,
                    submenu: false,
                    sep_before: false,
                },
                &mut group_start,
            );
            push_group_entry(
                &mut out,
                Entry {
                    label: format!("Copy {noun} address"),
                    shortcut: String::new(),
                    icon: &icons::COPY,
                    action: Action::CopySourceUrl,
                    enabled: true,
                    checked: false,
                    submenu: false,
                    sep_before: false,
                },
                &mut group_start,
            );
            push_group_entry(
                &mut out,
                Entry {
                    label: format!("Save {noun} as…"),
                    shortcut: String::new(),
                    icon: &icons::DOWNLOAD,
                    action: Action::DownloadSource,
                    enabled: true,
                    checked: false,
                    submenu: false,
                    sep_before: false,
                },
                &mut group_start,
            );
        }
    }

    // 6. Plain web page actions (exact match to review.html start(7) page mode).
    let (percent, _, _) = zoom_state(s, menu);
    if plain_page {
        let nav = s.nav.get(&menu.tab).copied();
        let can_back = nav.map(|n| n.back).unwrap_or(ctx.can_back);
        let can_forward = nav.map(|n| n.forward).unwrap_or(ctx.can_forward);
        let is_loading = s.b.tab(menu.tab).map(|t| t.loading).unwrap_or(ctx.is_loading);

        let mut nav_group = true;
        push_group_entry(
            &mut out,
            Entry {
                label: "Back".into(),
                shortcut: s.keymap.hint("page.back"),
                icon: &icons::BACK,
                action: Action::Back,
                enabled: can_back,
                checked: false,
                submenu: false,
                sep_before: false,
            },
            &mut nav_group,
        );
        push_group_entry(
            &mut out,
            Entry {
                label: "Forward".into(),
                shortcut: s.keymap.hint("page.forward"),
                icon: &icons::FORWARD,
                action: Action::Forward,
                enabled: can_forward,
                checked: false,
                submenu: false,
                sep_before: false,
            },
            &mut nav_group,
        );
        push_group_entry(
            &mut out,
            if is_loading {
                Entry {
                    label: "Stop".into(),
                    shortcut: "⌘.".into(),
                    icon: &icons::STOP,
                    action: Action::Stop,
                    enabled: true,
                    checked: false,
                    submenu: false,
                    sep_before: false,
                }
            } else {
                Entry {
                    label: "Reload".into(),
                    shortcut: s.keymap.hint("page.reload"),
                    icon: &icons::RELOAD,
                    action: Action::Reload,
                    enabled: true,
                    checked: false,
                    submenu: false,
                    sep_before: false,
                }
            },
            &mut nav_group,
        );

        let mut tools_group = true;
        push_group_entry(
            &mut out,
            Entry {
                label: "Copy link".into(),
                shortcut: s.keymap.hint("page.copy_url"),
                icon: &icons::COPY,
                action: Action::CopyPageLink,
                enabled: copyable_page_url(s, menu).is_some(),
                checked: false,
                submenu: false,
                sep_before: false,
            },
            &mut tools_group,
        );
        push_group_entry(
            &mut out,
            Entry {
                label: "Find in page".into(),
                shortcut: "⌘F".into(),
                icon: &icons::SEARCH,
                action: Action::FindInPage,
                enabled: true,
                checked: false,
                submenu: false,
                sep_before: false,
            },
            &mut tools_group,
        );
        push_group_entry(
            &mut out,
            Entry {
                label: "Zoom".into(),
                shortcut: format!("{percent}%"),
                icon: &icons::ZOOM_IN,
                action: Action::OpenZoomSubmenu,
                enabled: true,
                checked: false,
                submenu: true,
                sep_before: false,
            },
            &mut tools_group,
        );
    } else if !link_only {
        // Rich context (edit / selection / media): keep Zoom reachable in one row.
        let mut zoom_group = true;
        push_group_entry(
            &mut out,
            Entry {
                label: "Zoom".into(),
                shortcut: format!("{percent}%"),
                icon: &icons::ZOOM_IN,
                action: Action::OpenZoomSubmenu,
                enabled: true,
                checked: false,
                submenu: true,
                sep_before: false,
            },
            &mut zoom_group,
        );
    }

    // 7. Preserve any remaining non-redundant root-level Chromium leaf items (frame actions,
    //    extensions, Print/View source in non-plain contexts) AND safe Chromium extension submenus
    //    (`49000..=50000`, which share root `RenderViewContextMenu` as their delegate). Other
    //    Chromium native submenus (such as macOS Writing Direction and Speech) are omitted here
    //    because CEF's root `RunContextMenuCallback::cont(id)` cannot invoke separate submenu
    //    delegates safely.
    {
        let mut extra_group = true;
        for item in &ctx.native_items {
            if item.separator || consumed_native.contains(&item.command_id) {
                continue;
            }
            let is_ext_sub = is_safe_extension_submenu(item);
            if !item.submenu.is_empty() && !is_ext_sub {
                continue;
            }
            if !is_ext_sub && item.command_id <= 0 {
                continue;
            }
            let lower = item.label.to_lowercase();
            if !is_ext_sub && is_superseded_nav_command(item.command_id, &lower, has_link) {
                continue;
            }
            if !is_ext_sub && (plain_page || link_only) && is_plain_page_superseded(item.command_id, &lower) {
                continue;
            }
            if !is_ext_sub && has_selection && is_search_selection_command(item.command_id, &lower) {
                continue;
            }
            if !is_ext_sub && (is_edit_command(item.command_id) || is_spellcheck_command(item.command_id)) {
                continue;
            }
            push_group_entry(
                &mut out,
                Entry {
                    label: item.label.clone(),
                    shortcut: if is_ext_sub { String::new() } else { shortcut_for_native(item.command_id).into() },
                    icon: icon_for_native(item.command_id, &lower),
                    action: if is_ext_sub {
                        Action::OpenExtensionSubmenu { title: item.label.clone(), items: item.submenu.clone() }
                    } else {
                        Action::NativeCommand(item.command_id)
                    },
                    enabled: item.enabled,
                    checked: item.checked,
                    submenu: is_ext_sub,
                    sep_before: false,
                },
                &mut extra_group,
            );
        }
    }

    // 8. Inspect (always last after a hairline divider, matching review.html start(7)).
    let mut inspect_group = true;
    push_group_entry(
        &mut out,
        Entry {
            label: "Inspect".into(),
            shortcut: String::new(),
            icon: &icons::PENCIL,
            action: Action::Inspect,
            enabled: true,
            checked: false,
            submenu: false,
            sep_before: false,
        },
        &mut inspect_group,
    );

    out
}

// ---- Stepping & placement -----------------------------------------------------------------------

fn first_enabled(list: &[Entry]) -> usize {
    list.iter().position(|e| e.enabled).unwrap_or(0)
}

fn step_enabled(list: &[Entry], cur: usize, dir: isize) -> usize {
    if list.is_empty() {
        return 0;
    }
    let len = list.len();
    for step in 1..=len {
        let idx = ((cur as isize + dir * step as isize).rem_euclid(len as isize)) as usize;
        if list[idx].enabled {
            return idx;
        }
    }
    cur
}

pub fn menu_width(win_w: f32) -> f32 {
    MENU_W.min((win_w - EDGE_PAD * 2.0).max(188.0))
}

pub fn menu_height(list: &[Entry], win_h: f32) -> f32 {
    let rows_h = list.len() as f32 * ITEM_H;
    let seps_h = list.iter().filter(|e| e.sep_before).count() as f32 * SEP_H;
    let natural = CARD_PAD * 2.0 + rows_h + seps_h;
    natural.min((win_h - EDGE_PAD * 2.0).max(100.0))
}

/// Computes the clamped `[left, top, width, height]` of the floating menu card from the click point.
/// Opens down-right from the click by default, flipping left or up when near the window edge so
/// the entire menu stays visible inside the browser window (including split panes and narrow sizes).
pub fn card_rect(pos: [f32; 2], w: f32, h: f32, win_w: f32, win_h: f32) -> [f32; 4] {
    let [px, py] = pos;
    let max_x = (win_w - w - EDGE_PAD).max(EDGE_PAD);
    let max_y = (win_h - h - EDGE_PAD).max(EDGE_PAD);

    let left = if px + w <= win_w - EDGE_PAD {
        px.clamp(EDGE_PAD, max_x)
    } else if px - w >= EDGE_PAD {
        (px - w).clamp(EDGE_PAD, max_x)
    } else {
        px.clamp(EDGE_PAD, max_x)
    };

    let top = if py + h <= win_h - EDGE_PAD {
        py.clamp(EDGE_PAD, max_y)
    } else if py - h >= EDGE_PAD {
        (py - h).clamp(EDGE_PAD, max_y)
    } else {
        py.clamp(EDGE_PAD, max_y)
    };

    [left, top, w, h]
}

// ---- Opening, closing & running the menu --------------------------------------------------------

impl State {
    /// Opens the native page/link context menu for `ctx` (triggered by CEF's `run_context_menu`).
    pub fn open_page_menu(&mut self, ctx: PageContextMenu, tx: &mut Tx) -> bool {
        let tab = TabId(ctx.tab);
        if self.b.tab(tab).is_none() || self.is_native_tab(tab) {
            self.engine.send(Command::PageMenuCancel { req: ctx.req });
            return false;
        }
        // Cancel any previous pending page menu callback cleanly before replacing it.
        if let Some(prev) = self.page_menu.take() {
            self.engine.send(Command::PageMenuCancel { req: prev.ctx.req });
        }
        // Close competing transient overlays (bar, sidebar tab menu, zoom, nav history, hover).
        if self.bar.open {
            self.close_bar(tx);
        }
        self.dismiss_tab_menu_quiet();
        self.close_zoom_popover();
        self.close_nav_history();
        self.hover_preview.dismiss_hard();

        // Sync zoom snapshot from CEF if present.
        if ctx.zoom_percent > 0 {
            self.zoom.insert(
                tab,
                crate::zoom::ZoomLevel {
                    percent: ctx.zoom_percent,
                    can_in: ctx.zoom_can_in,
                    can_out: ctx.zoom_can_out,
                },
            );
        }

        let mut menu = PageMenu {
            ctx,
            tab,
            section: Section::Root,
            sel: 0,
            highlight: false,
            blurred: None,
            last_pointer: None,
        };
        let list = entries(self, &menu);
        menu.sel = first_enabled(&list);
        self.page_menu = Some(menu);
        if let Some(w) = &self.bar_window {
            crate::overlay::show(self.engine.as_mut(), w, true); // sweep: allow, live overlay window absent in headless runs
        }
        tx.animated();
        true
    }

    /// Closes the open page context menu, cancelling the pending CEF callback and restoring focus
    /// to the right-clicked page pane (or active target).
    pub fn close_page_menu(&mut self, tx: &mut Tx) {
        let Some(menu) = self.page_menu.take() else { return };
        self.engine.send(Command::PageMenuCancel { req: menu.ctx.req });
        if let Some(w) = &self.bar_window {
            crate::overlay::show(self.engine.as_mut(), w, false); // sweep: allow, live overlay window absent in headless runs
        }
        if !self.bar_inline {
            self.focus_page_menu_target(menu.tab);
        }
        tx.animated();
    }

    /// Silently dismisses an open page context menu without stealing focus (used when another
    /// navigation, bar, sidebar menu, or tab switch is taking over). Always cancels the pending
    /// CEF callback so Chromium never hangs waiting for a menu result.
    pub fn dismiss_page_menu_quiet(&mut self) {
        if let Some(menu) = self.page_menu.take() {
            self.engine.send(Command::PageMenuCancel { req: menu.ctx.req });
            if let Some(w) = &self.bar_window && !self.bar.open && self.tab_menu.is_none() {
                crate::overlay::show(self.engine.as_mut(), w, false); // sweep: allow, live overlay window absent in headless runs
            }
        }
    }

    /// Handles Chromium's `Event::PageContextMenuDismiss { req }` (e.g. page navigated or closed).
    pub fn on_page_menu_dismissed(&mut self, req: u64, tx: &mut Tx) -> bool {
        if !self.page_menu.as_ref().is_some_and(|m| m.ctx.req == req) {
            return false;
        }
        self.page_menu = None;
        if let Some(w) = &self.bar_window && !self.bar.open && self.tab_menu.is_none() {
            crate::overlay::show(self.engine.as_mut(), w, false); // sweep: allow, live overlay window absent in headless runs
        }
        tx.animated();
        true
    }

    fn focus_page_menu_target(&mut self, tab: TabId) {
        if self.b.tab(tab).is_some() && !self.is_native_tab(tab) && self.b.current().contains(tab) {
            self.engine.send(Command::FocusPage(tab.0));
        } else if let Some(t) = self.b.current().active && !self.is_native_tab(t) {
            self.engine.send(Command::FocusPage(t.0));
        } else {
            self.engine.send(Command::FocusUi);
        }
    }

    fn open_url_for_pane(&mut self, source_tab: TabId, target_url: &str) {
        let space = self
            .b
            .spaces
            .iter()
            .find(|sp| sp.contains(source_tab))
            .map(|sp| sp.id)
            .unwrap_or(self.b.active_space);
        if space != self.b.active_space {
            let _ = self.b.switch_space(space);
        }
        let clean = url::strip_pdf_navpanes(target_url);
        let Ok(id) = self.b.new_tab(space, &clean) else {
            return;
        };
        if !self.b.is_private(id) {
            self.record_visit(&clean, "");
        }
        let cmd = if self.b.is_private(id) {
            Command::CreatePrivateTab { tab: id.0, url: clean }
        } else {
            Command::CreateTab { tab: id.0, url: clean }
        };
        self.engine.send(cmd);
        self.engine.send(Command::FocusPage(id.0));
        self.dirty = true;
    }

    fn set_page_menu_section(&mut self, section: Section, tx: &mut Tx) {
        let Some(mut menu) = self.page_menu.take() else { return };
        menu.section = section;
        let list = entries(self, &menu);
        menu.sel = first_enabled(&list);
        menu.highlight = true;
        menu.last_pointer = None;
        self.page_menu = Some(menu);
        tx.animated();
    }

    fn pop_page_menu_section(&mut self, tx: &mut Tx) {
        let next = match self.page_menu.as_ref().map(|m| &m.section) {
            Some(Section::ExtensionSubmenu(stack)) if stack.len() > 1 => {
                Section::ExtensionSubmenu(stack[..stack.len() - 1].to_vec())
            }
            _ => Section::Root,
        };
        self.set_page_menu_section(next, tx);
    }

    /// Executes the chosen page context menu action, targeting `menu.tab` precisely.
    pub fn run_page_menu_action(&mut self, action: Action, tx: &mut Tx) {
        match action {
            Action::OpenZoomSubmenu => {
                self.set_page_menu_section(Section::Zoom, tx);
                return;
            }
            Action::OpenExtensionSubmenu { title, items } => {
                let mut stack = match self.page_menu.as_ref().map(|m| &m.section) {
                    Some(Section::ExtensionSubmenu(prev)) => prev.clone(),
                    _ => Vec::new(),
                };
                stack.push(SubmenuFrame { title, items });
                self.set_page_menu_section(Section::ExtensionSubmenu(stack), tx);
                return;
            }
            Action::ReturnRoot => {
                self.pop_page_menu_section(tx);
                return;
            }
            _ => {}
        }

        let Some(menu) = self.page_menu.take() else { return };
        let tab = menu.tab;
        let req = menu.ctx.req;
        let private = menu.ctx.private || self.b.is_private(tab);

        if let Some(w) = &self.bar_window {
            crate::overlay::show(self.engine.as_mut(), w, false); // sweep: allow, live overlay window absent in headless runs
        }

        match action {
            Action::NativeCommand(command_id) => {
                // Only forward enabled root leaves and enabled nested extension submenu leaves
                // actually offered by this Chromium menu; cancel safely otherwise so Chromium
                // never receives fabricated, disabled, disabled-ancestor, or unsupported submenu
                // delegate command IDs.
                if is_valid_native_command(&menu.ctx.native_items, command_id) {
                    self.engine.send(Command::PageMenuCommand { req, command_id });
                } else {
                    self.engine.send(Command::PageMenuCancel { req });
                }
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::Back => {
                self.engine.send(Command::PageMenuCancel { req });
                self.engine.send(Command::Back(tab.0));
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::Forward => {
                self.engine.send(Command::PageMenuCancel { req });
                self.engine.send(Command::Forward(tab.0));
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::Reload => {
                self.engine.send(Command::PageMenuCancel { req });
                self.engine.send(Command::Reload(tab.0));
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::Stop => {
                self.engine.send(Command::PageMenuCancel { req });
                self.engine.send(Command::Stop(tab.0));
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::CopyPageLink => {
                self.engine.send(Command::PageMenuCancel { req });
                if let Some(u) = copyable_page_url(self, &menu) {
                    tx.copy(u);
                    self.notify_success("Link copied");
                }
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::FindInPage => {
                self.engine.send(Command::PageMenuCancel { req });
                // Target the exact right-clicked pane (in split view, make that pane active so
                // Find searches inside it without breaking the split pair).
                if self.b.current().active != Some(tab) && self.b.current().contains(tab) {
                    let _ = self.b.select_tab(tab);
                }
                crate::find::open(self, tx);
            }
            Action::ZoomIn => {
                self.engine.send(Command::PageMenuCancel { req });
                self.engine.send(Command::Zoom { tab: tab.0, dir: 1 });
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::ZoomOut => {
                self.engine.send(Command::PageMenuCancel { req });
                self.engine.send(Command::Zoom { tab: tab.0, dir: -1 });
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::ZoomReset => {
                self.engine.send(Command::PageMenuCancel { req });
                self.engine.send(Command::Zoom { tab: tab.0, dir: 0 });
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::ZoomControls => {
                self.engine.send(Command::PageMenuCancel { req });
                if self.b.current().active != Some(tab) && self.b.current().contains(tab) {
                    let _ = self.b.select_tab(tab);
                }
                self.open_zoom_popover(tab, false, tx);
            }
            Action::OpenLinkNewTab => {
                self.engine.send(Command::PageMenuCancel { req });
                self.open_url_for_pane(tab, &menu.ctx.link_url);
            }
            Action::PreviewLink => {
                self.engine.send(Command::PageMenuCancel { req });
                self.open_link_preview(Some(tab), &menu.ctx.link_url, private, tx);
            }
            Action::CopyLink => {
                self.engine.send(Command::PageMenuCancel { req });
                tx.copy(menu.ctx.link_url);
                self.notify_success("Link copied");
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::DownloadLink => {
                self.engine.send(Command::PageMenuCancel { req });
                self.engine.send(Command::StartDownload { tab: tab.0, url: menu.ctx.link_url });
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::OpenSourceNewTab => {
                self.engine.send(Command::PageMenuCancel { req });
                self.open_url_for_pane(tab, &menu.ctx.source_url);
            }
            Action::CopySourceUrl => {
                self.engine.send(Command::PageMenuCancel { req });
                tx.copy(menu.ctx.source_url);
                self.notify_success("Link copied");
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::DownloadSource => {
                self.engine.send(Command::PageMenuCancel { req });
                self.engine.send(Command::StartDownload { tab: tab.0, url: menu.ctx.source_url });
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::CopySelection => {
                self.engine.send(Command::PageMenuCancel { req });
                tx.copy(menu.ctx.selection_text);
                self.notify_success("Copied");
                if !self.bar_inline {
                    self.focus_page_menu_target(tab);
                }
            }
            Action::SearchSelection => {
                self.engine.send(Command::PageMenuCancel { req });
                let q = menu.ctx.selection_text.trim();
                if !q.is_empty() {
                    let target = url::search_url(&self.config.search.url, q);
                    self.open_url_for_pane(tab, &target);
                }
            }
            Action::Inspect => {
                self.engine.send(Command::PageMenuCancel { req });
                let cmd = Command::InspectElement {
                    tab: tab.0,
                    x: menu.ctx.page_x,
                    y: menu.ctx.page_y,
                };
                self.engine.send(cmd);
            }
            Action::OpenZoomSubmenu | Action::OpenExtensionSubmenu { .. } | Action::ReturnRoot => {}
        }
        tx.animated();
    }
}

// ---- Keys & focus -------------------------------------------------------------------------------

/// Keyboard navigation inside the open page context menu.
pub fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(menu) = s.page_menu.clone() else {
        return false;
    };
    let list = entries(s, &menu);
    if list.is_empty() {
        s.close_page_menu(tx);
        return true;
    }
    match ev.key {
        Key::Escape => {
            if menu.section != Section::Root {
                s.pop_page_menu_section(tx);
            } else {
                s.close_page_menu(tx);
            }
            true
        }
        Key::Down => {
            let next = if menu.highlight {
                step_enabled(&list, menu.sel, 1)
            } else {
                first_enabled(&list)
            };
            if let Some(m) = &mut s.page_menu {
                m.sel = next;
                m.highlight = true;
            }
            tx.instant();
            true
        }
        Key::Up => {
            let next = if menu.highlight {
                step_enabled(&list, menu.sel, -1)
            } else {
                list.iter().rposition(|e| e.enabled).unwrap_or(0)
            };
            if let Some(m) = &mut s.page_menu {
                m.sel = next;
                m.highlight = true;
            }
            tx.instant();
            true
        }
        Key::Home => {
            if let Some(m) = &mut s.page_menu {
                m.sel = first_enabled(&list);
                m.highlight = true;
            }
            tx.instant();
            true
        }
        Key::End => {
            if let Some(m) = &mut s.page_menu {
                m.sel = list.iter().rposition(|e| e.enabled).unwrap_or(0);
                m.highlight = true;
            }
            tx.instant();
            true
        }
        Key::Right => {
            if let Some(item) = list.get(menu.sel)
                && item.enabled
                && item.submenu
            {
                s.run_page_menu_action(item.action.clone(), tx);
                return true;
            }
            true
        }
        Key::Left => {
            if menu.section != Section::Root {
                s.pop_page_menu_section(tx);
            } else {
                s.close_page_menu(tx);
            }
            true
        }
        Key::Enter => {
            if let Some(item) = list.get(menu.sel)
                && item.enabled
            {
                s.run_page_menu_action(item.action.clone(), tx);
            }
            true
        }
        Key::Text(ref t) if t == " " => {
            if let Some(item) = list.get(menu.sel)
                && item.enabled
            {
                s.run_page_menu_action(item.action.clone(), tx);
            }
            true
        }
        _ => false,
    }
}

/// Overlay window focus changes while the page menu is open.
pub fn on_focus(s: &mut State, focused: bool, tx: &mut Tx) {
    let Some(m) = &mut s.page_menu else { return };
    if focused {
        m.blurred = None;
    } else {
        m.blurred = Some(f64::NAN);
        tx.wake_after(BLUR_GRACE);
    }
}

/// Settles focus after a brief grace period: re-focuses if Lointain is still active (background
/// Chromium load stole key), or closes if the user switched apps. Also closes if the target tab
/// disappeared or left the active space.
pub fn settle_focus(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let Some(menu) = &s.page_menu else { return false };
    let target_valid = s.b.tab(menu.tab).is_some() && s.b.current().contains(menu.tab);
    if !target_valid {
        s.close_page_menu(tx);
        return true;
    }
    let Some(at) = menu.blurred else { return false };
    if at.is_nan() {
        if let Some(m) = &mut s.page_menu {
            m.blurred = Some(clock);
        }
        tx.wake_after(BLUR_GRACE);
        return false;
    }
    let waited = clock - at;
    if waited < BLUR_GRACE.as_secs_f64() {
        tx.wake_after(BLUR_GRACE - Duration::from_secs_f64(waited.max(0.0)));
        return false;
    }
    if let Some(m) = &mut s.page_menu {
        m.blurred = None;
    }
    if s.engine.app_active() {
        if let Some(w) = s.bar_window.clone() {
            crate::overlay::show(s.engine.as_mut(), &w, true); // sweep: allow, live overlay window absent in headless runs
        }
    } else {
        s.close_page_menu(tx);
    }
    true
}

// ---- Palette & view -----------------------------------------------------------------------------

/// Menu surface tokens for Air light and Private Night / dark themes.
struct Palette {
    bg: Color,
    border: Color,
    rim: Color,
    sep: Color,
    ink: Color,
    icon: Color,
    muted: Color,
    hover_bg: Color,
    shadow_far: (f32, f32, Color),
    shadow_near: Shadow,
}

fn palette(l: &Look, blur: bool) -> Palette {
    if l.dark {
        Palette {
            bg: if blur { color("#1A1724").alpha(0.96) } else { color("#1A1724") },
            border: l.bar_border_or(l.line),
            rim: l.ink.alpha(0.07),
            sep: l.line,
            ink: l.ink,
            icon: l.muted,
            muted: l.muted,
            hover_bg: l.wash(0.085),
            shadow_far: (14.0, 42.0, Color::BLACK.alpha(0.56)),
            shadow_near: contact_shadow(7.0, Color::BLACK.alpha(0.32)),
        }
    } else {
        Palette {
            bg: if blur { Color::WHITE.alpha(0.96) } else { Color::WHITE },
            border: Color::BLACK.alpha(0.08),
            rim: Color::WHITE.alpha(if blur { 0.70 } else { 0.45 }),
            sep: Color::BLACK.alpha(0.08),
            ink: color("#19191B"),
            icon: color("#515157"),
            muted: color("#64646A"),
            hover_bg: color("#171717").alpha(0.055),
            shadow_far: (14.0, 42.0, color("#142135").alpha(0.16)),
            shadow_near: contact_shadow(7.0, Color::BLACK.alpha(0.07)),
        }
    }
}

/// Renders the page/link context menu inside the full-window overlay (live) or inline layer (headless).
pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let l = look(s);
    cx.focus_ring(2.0, 2.0, l.accent);
    let root = el().w_full().h_full().key("page-menu-root");
    let Some(menu) = &s.page_menu else {
        return root;
    };
    let list = entries(s, menu);
    if list.is_empty() {
        return root;
    }

    let (win_w, win_h) = cx.window_size();
    let reduced_transparency = cx.system_reduced_transparency();
    let reduced_motion = cx.system_reduced_motion();
    let blur = s.theme.effects.bar_blur && !reduced_transparency;
    let pal = palette(&l, blur);

    let w = menu_width(win_w);
    let h = menu_height(&list, win_h);
    let [left, top, _, _] = card_rect(menu.ctx.pos, w, h, win_w, win_h);

    let mut rows_col = col().w_full();
    for (idx, item) in list.iter().enumerate() {
        if item.sep_before {
            rows_col = rows_col.child(
                el().key(format!("page-menu-sep-{idx}"))
                    .w_full()
                    .px(7.0)
                    .py(5.0)
                    .child(el().w_full().h(1.0).fill(pal.sep)),
            );
        }
        let selected = menu.highlight && menu.sel == idx && item.enabled;
        let is_return = item.action == Action::ReturnRoot;
        let row_bg = if selected { pal.hover_bg } else { Color::TRANSPARENT };

        let lead_el = icon(item.icon, if is_return { 14.0 } else { 15.0 }).color(pal.icon).shrink_by(0.0);
        let label_el = text(item.label.clone())
            .font(l.font(12.5, if is_return { 540.0 } else { 450.0 }))
            .color(pal.ink)
            .truncate()
            .min_w(0.0)
            .shrink();

        let mut r = row()
            .key(format!("page-menu-item-{idx}"))
            .role("menuitem")
            .label(item.label.clone())
            .w_full()
            .h(ITEM_H)
            .px(9.0)
            .gap(9.0)
            .center_y()
            .radius(8.0)
            .fill(row_bg)
            .child(lead_el)
            .child(label_el);

        if item.submenu {
            r = r.child(spacer());
            if !item.shortcut.is_empty() {
                r = r.child(
                    text(item.shortcut.clone())
                        .font(l.font(12.0, 450.0))
                        .color(pal.muted)
                        .shrink_by(0.0),
                );
            }
            r = r.child(icon(&icons::FORWARD, 13.0).color(pal.muted).shrink_by(0.0));
        } else if item.checked {
            r = r.child(spacer()).child(icon(&icons::CHECK, 13.0).color(pal.muted).shrink_by(0.0));
        } else if !item.shortcut.is_empty() {
            r = r.child(spacer()).child(
                text(item.shortcut.clone())
                    .font(l.font(12.0, 450.0))
                    .color(pal.muted)
                    .shrink_by(0.0),
            );
        }

        if item.enabled {
            let act = item.action.clone();
            r = r
                .cursor(Cursor::Pointer)
                .on_pointer_move_local(move |s: &mut State, ev: PointerEvent, tx: &mut Tx| {
                    let pos = [ev.window_x, ev.window_y];
                    if let Some(m) = &mut s.page_menu
                        && m.last_pointer != Some(pos)
                    {
                        m.last_pointer = Some(pos);
                        if !m.highlight || m.sel != idx {
                            m.sel = idx;
                            m.highlight = true;
                            tx.instant();
                        }
                    }
                })
                .on_press(move |s: &mut State, tx: &mut rune::Tx| s.run_page_menu_action(act.clone(), tx));
        } else {
            r = r.aria_disabled(true).opacity(0.40).cursor(Cursor::Default);
        }
        rows_col = rows_col.child(r);
    }

    let max_body_h = (win_h - EDGE_PAD * 2.0 - CARD_PAD * 2.0).max(90.0);
    let body = col()
        .w_full()
        .max_h(max_body_h)
        .scroll(rune::ScrollSpec::default())
        .child(rows_col);

    let r = 12.0_f32;
    let mut glass_layer = col()
        .w_full()
        .padding(CARD_PAD)
        .radius(r)
        .clip_rounded(r)
        .fill(pal.bg)
        .border(1.0, pal.rim)
        .child(body);
    if blur {
        if s.bar_inline {
            glass_layer = glass_layer.backdrop_blur(19.0);
        } else {
            glass_layer = glass_layer.system_material(rune::SystemMaterial::Popover);
        }
    }

    let menu_label = if !menu.ctx.link_url.is_empty() {
        "Link context menu"
    } else {
        "Page context menu"
    };
    let mut card = col()
        .key("page-menu")
        .role("menu")
        .label(menu_label)
        .w(w)
        .radius(r)
        .focusable(true)
        .autofocus()
        .focus_ring(0.0, 0.0, Color::TRANSPARENT)
        .shade(Some(pal.shadow_far))
        .box_shadow(pal.shadow_near)
        .outline(1.0, 0.0, pal.border)
        .on_key(on_key)
        .on_press(|_s: &mut State| {})
        .on_secondary_press(|_s: &mut State, _, _| {})
        .modal_tx(true, |s: &mut State, tx| s.close_page_menu(tx)) // sweep: allow, paired with backdrop click dismissal below
        .child(glass_layer);

    if menu.highlight {
        card = card.active_descendant(format!("page-menu-item-{}", menu.sel));
    }

    let dur = s.theme.motion.bar;
    if dur > 0.0 && !reduced_motion {
        let enter = Transition::scale(0.975).combined(Transition::opacity());
        card = card
            .transition(Transition::asymmetric(enter, Transition::opacity()))
            .transition_motion(Spring::new((dur * 0.65).max(0.08), 0.0), Spring::new(0.08, 0.0));
    } else {
        card = card.transition(Transition::none());
    }

    root.on_press(|s: &mut State, tx: &mut rune::Tx| s.close_page_menu(tx)) // sweep: allow, paired with modal dismissal above
        .on_secondary_press(|s: &mut State, _, tx| s.close_page_menu(tx))
        .child(card.absolute(left, top))
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::wcag::{blend, wcag_contrast};

    #[test]
    fn page_menu_palettes_meet_wcag_aa_in_air_and_private_night() {
        let air = lointain_core::theme::Theme::default_theme();
        let night = crate::private::night(&air);
        for (name, theme, page_bg) in [("air", &air, Color::WHITE), ("private-night", &night, color("#12101A"))] {
            let l = Look::new(theme, theme.space_color(0));
            let p = palette(&l, true);
            let surf = blend(p.bg, page_bg);
            let hov = blend(p.hover_bg, surf);
            assert!(wcag_contrast(p.ink, surf) >= 7.0, "{name}: ink on surface < 7.0");
            assert!(wcag_contrast(p.ink, hov) >= 4.5, "{name}: ink on hover < 4.5");
            assert!(wcag_contrast(p.muted, surf) >= 4.5, "{name}: muted shortcut on surface < 4.5");
        }
    }

    #[test]
    fn card_rect_flips_and_clamps_near_window_edges() {
        // Comfortably inside window: opens down-right from click.
        assert_eq!(card_rect([420.0, 200.0], 240.0, 260.0, 1280.0, 800.0), [420.0, 200.0, 240.0, 260.0]);
        // Near right edge: flips left of click point.
        assert_eq!(card_rect([1200.0, 200.0], 240.0, 260.0, 1280.0, 800.0), [960.0, 200.0, 240.0, 260.0]);
        // Near bottom edge: flips above click point.
        assert_eq!(card_rect([420.0, 740.0], 240.0, 260.0, 1280.0, 800.0), [420.0, 480.0, 240.0, 260.0]);
        // Extreme narrow/short window: clamped inside EDGE_PAD.
        let [l, t, w, h] = card_rect([10.0, 10.0], 240.0, 260.0, 260.0, 280.0);
        assert!(l >= EDGE_PAD && l + w <= 260.0 - EDGE_PAD + 0.01);
        assert!(t >= EDGE_PAD && t + h <= 280.0 - EDGE_PAD + 0.01);
    }
}
