//! Lointain's icons: 24-unit strokes, round caps, 1.7 weight, tinted with `.color()`.
//!
//! Includes chrome glyphs, brand silhouettes (browsers, search engines, reference sites, AI
//! providers), and semantic action icons so controls stay minimalist and immediately legible
//! in both Air (light) and Private Night (dark).

use std::sync::OnceLock;

use lointain_core::commands::{Action, Kind};
use lointain_core::import::BrowserKind;
use rune::{El, Icon, Pixels, el};

use crate::ai::AiProvider;

macro_rules! stroke {
    ($name:ident, $id:literal, $paths:literal) => {
        pub static $name: Icon = Icon::svg(
            $id,
            concat!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">"##,
                $paths,
                "</svg>"
            ),
        );
    };
}

macro_rules! stroke_thin {
    ($name:ident, $id:literal, $paths:literal) => {
        pub static $name: Icon = Icon::svg(
            $id,
            concat!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">"##,
                $paths,
                "</svg>"
            ),
        );
    };
}

// ---- Core chrome & navigation -------------------------------------------------------------------

stroke!(BACK, "back", r#"<path d="M15 5l-7 7 7 7"/>"#);
stroke!(FORWARD, "forward", r#"<path d="M9 5l7 7-7 7"/>"#);
stroke!(CHEVRON_UP, "chevron-up", r#"<path d="M6 15l6-6 6 6"/>"#);
stroke!(CHEVRON_DOWN, "chevron-down", r#"<path d="M6 9l6 6 6-6"/>"#);
stroke!(CHEVRON_LEFT, "chevron-left", r#"<path d="M15 6l-6 6 6 6"/>"#);
stroke!(CHEVRON_RIGHT, "chevron-right", r#"<path d="M9 6l6 6-6 6"/>"#);
stroke!(CHEVRONS_UP_DOWN, "chevrons-up-down", r#"<path d="M8 9.5l4-3.5 4 3.5M8 14.5l4 3.5 4-3.5"/>"#);
stroke!(RELOAD, "reload", r#"<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"/><path d="M19.5 4.5v4h-4"/>"#);
stroke!(STOP, "stop", r#"<path d="M7 7l10 10M17 7L7 17"/>"#);
stroke!(CLOSE, "close", r#"<path d="M7.5 7.5l9 9M16.5 7.5l-9 9"/>"#);
stroke!(MINUS, "minus", r#"<path d="M5.5 12h13"/>"#);
stroke!(BOOKMARK, "bookmark", r#"<path d="M6 4.5A1.5 1.5 0 0 1 7.5 3h9A1.5 1.5 0 0 1 18 4.5V21l-6-4-6 4Z"/>"#);
stroke!(BOOKMARK_FILLED, "bookmark-filled", r#"<path d="M6 4.5A1.5 1.5 0 0 1 7.5 3h9A1.5 1.5 0 0 1 18 4.5V21l-6-4-6 4Z" fill="currentColor"/>"#);
stroke!(FOLDER_PLUS, "folder-plus", r#"<path d="M4 7.5A2.5 2.5 0 0 1 6.5 5h3.2l2 2.2h5.8A2.5 2.5 0 0 1 20 9.7v6.8a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 16.5z"/><path d="M12 10.5v5M9.5 13h5"/>"#);
stroke!(MOVE_SPACE, "move-space", r#"<path d="M11 5H4v14h7m-2-7h12m-5-5 5 5-5 5"/>"#);
stroke!(PENCIL, "pencil", r#"<path d="M4.5 16.5L16 5a2.1 2.1 0 0 1 3 3L7.5 19.5 4 20.5z"/><path d="M14 7l3 3"/>"#);
stroke!(MORE_HORIZONTAL, "more-horizontal", r#"<circle cx="6" cy="12" r="1.4" fill="currentColor" stroke="none"/><circle cx="12" cy="12" r="1.4" fill="currentColor" stroke="none"/><circle cx="18" cy="12" r="1.4" fill="currentColor" stroke="none"/>"#);
stroke!(STACK, "stack", r#"<rect x="4" y="4.5" width="12.5" height="12.5" rx="2"/><path d="M19.5 8v10a2 2 0 0 1-2 2H7.5"/>"#);
stroke!(RETURN_ORIGIN, "return-origin", r#"<path d="M9 5L4 10l5 5"/><path d="M4 10h10.5a5 5 0 0 1 0 10H12"/>"#);
stroke!(CANCEL_CIRCLE, "cancel-circle", r#"<circle cx="12" cy="12" r="8.5"/><path d="M9.2 9.2l5.6 5.6M14.8 9.2l-5.6 5.6"/>"#);
stroke!(PLUS, "plus", r#"<path d="M12 5.5v13M5.5 12h13"/>"#);
stroke!(SEARCH, "search", r#"<circle cx="11" cy="11" r="6.2"/><path d="M15.6 15.6L20 20"/>"#);
stroke!(LOCK, "lock", r#"<rect x="6" y="11" width="12" height="9" rx="2.2"/><path d="M8.8 11V8.3a3.2 3.2 0 0 1 6.4 0V11"/>"#);
stroke!(GLOBE, "globe", r#"<circle cx="12" cy="12" r="8"/><path d="M4 12h16M12 4c2.4 2.3 3.4 5 3.4 8s-1 5.7-3.4 8c-2.4-2.3-3.4-5-3.4-8s1-5.7 3.4-8z"/>"#);
stroke!(SIDEBAR, "sidebar", r#"<rect x="3.5" y="5" width="17" height="14" rx="3"/><path d="M9.5 5v14"/>"#);
stroke!(SIDEBAR_LEFT, "sidebar-left", r#"<rect x="3.5" y="5" width="17" height="14" rx="3"/><path d="M9.5 5v14"/><path d="M6.5 9h0.01M6.5 12h0.01M6.5 15h0.01"/>"#);
stroke!(SIDEBAR_RIGHT, "sidebar-right", r#"<rect x="3.5" y="5" width="17" height="14" rx="3"/><path d="M14.5 5v14"/><path d="M17.5 9h0.01M17.5 12h0.01M17.5 15h0.01"/>"#);
stroke!(PIN, "pin", r#"<path d="M14.5 4.5l5 5-3 1.5-3.5 3.5.5 4-1.5 1.5-3-3-4.5 4.5M9 15l-3-3 1.5-1.5 4 .5L15 7.5z"/>"#);
stroke!(COMMAND, "command", r#"<path d="M9 9V6.5A2.5 2.5 0 1 0 6.5 9H9zm0 0h6m-6 0v6m6-6V6.5A2.5 2.5 0 1 1 17.5 9H15zm0 0v6m0 0h-6m6 0v2.5a2.5 2.5 0 1 0 2.5-2.5H15zm-6 0v2.5A2.5 2.5 0 1 1 6.5 15H9z"/>"#);
stroke!(HISTORY, "history", r#"<path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3L4.5 9"/><path d="M4.5 4.5V9H9"/><path d="M12 8v4.2l2.8 1.8"/>"#);
stroke!(PUZZLE, "puzzle", r#"<path d="M9 4.5h3.5v2a1.8 1.8 0 1 0 3.6 0v-2H19.5V9h-2a1.8 1.8 0 1 0 0 3.6h2v6.9H15v-2a1.8 1.8 0 1 0-3.6 0v2H4.5V15h2a1.8 1.8 0 1 0 0-3.6h-2V4.5H9z"/>"#);
stroke!(SPARK, "spark", r#"<path d="M12 3.5l1.9 5.6 5.6 1.9-5.6 1.9L12 18.5l-1.9-5.6L4.5 11l5.6-1.9z"/>"#);
stroke!(PALETTE, "palette", r#"<path d="M12 4a8 8 0 1 0 0 16c1.2 0 1.8-.9 1.4-2l-.3-.8c-.4-1.1.4-2.2 1.6-2.2H17a3 3 0 0 0 3-3c0-4.4-3.6-8-8-8z"/><circle cx="8" cy="11" r=".9"/><circle cx="11" cy="7.8" r=".9"/><circle cx="15" cy="8.2" r=".9"/>"#);
stroke!(SPACE, "space", r#"<rect x="4" y="4" width="7" height="7" rx="2"/><rect x="13" y="4" width="7" height="7" rx="2"/><rect x="4" y="13" width="7" height="7" rx="2"/><rect x="13" y="13" width="7" height="7" rx="2"/>"#);
stroke!(COPY, "copy", r#"<rect x="8.5" y="8.5" width="11" height="11" rx="2.4"/><path d="M15.5 8.5V6.9a2.4 2.4 0 0 0-2.4-2.4H6.9a2.4 2.4 0 0 0-2.4 2.4v6.2a2.4 2.4 0 0 0 2.4 2.4h1.6"/>"#);
stroke!(LINK, "link", r#"<path d="M10 13a4 4 0 0 0 6 0l4-4a4 4 0 0 0-6-6l-2 2M14 11a4 4 0 0 0-6 0l-4 4a4 4 0 0 0 6 6l2-2"/>"#);
stroke!(PREVIEW_PAGE, "preview-page", r#"<path d="M3 5h18v14H3zM7 9h10M7 13h5"/>"#);
stroke!(OPEN_IN_TAB, "open-in-tab", r#"<path d="M10 5H4v15h15v-6M13 4h7v7M20 4L9 15"/>"#);
stroke!(FOLDER, "folder", r#"<path d="M4 7.5A2.5 2.5 0 0 1 6.5 5h3.2l2 2.2h5.8A2.5 2.5 0 0 1 20 9.7v6.8a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 16.5z"/>"#);
stroke!(FOLDER_MOVE, "folder-move", r#"<path d="M3 7h7l2-3h9v15H3Zm5 6h8m-3-3 3 3-3 3"/>"#);
stroke!(RETURN, "return", r#"<path d="M19 6v4.5a3 3 0 0 1-3 3H6"/><path d="M9.5 9.5L5.5 13.5l4 4"/>"#);
stroke!(ARROW_UP_RIGHT, "open", r#"<path d="M8 16L16.5 7.5M9 7.5h7.5V15"/>"#);
stroke!(DOWNLOAD, "download", r#"<path d="M12 4.5v10"/><path d="M7.5 10.5L12 15l4.5-4.5"/><path d="M5 19.5h14"/>"#);
stroke!(PAUSE, "pause", r#"<path d="M9 6v12M15 6v12"/>"#);
stroke!(PLAY, "play", r#"<path d="M7 5l12 7-12 7z"/>"#);
stroke!(CHECK, "check", r#"<path d="M5.5 12.5l4 4 9-9.5"/>"#);
stroke!(ALERT, "alert", r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 8.2v4.3M12 15.8h.01"/>"#);
stroke!(ALERT_TRIANGLE, "alert-triangle", r#"<path d="M12 3.5L2.8 20h18.4Z"/><path d="M12 10v4.2"/><path d="M12 17.2h.01"/>"#);
stroke!(CAMERA, "camera", r#"<rect x="3" y="6.5" width="12.5" height="11" rx="2"/><path d="M15.5 10.5l5.5-3v9l-5.5-3"/>"#);
stroke!(MICROPHONE, "microphone", r#"<rect x="9" y="4.5" width="6" height="10" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3"/>"#);
stroke!(LOCATION, "location", r#"<path d="M12 21s-7-6.6-7-11.5a7 7 0 0 1 14 0C19 14.4 12 21 12 21Z"/><circle cx="12" cy="9.5" r="2.5"/>"#);
stroke!(BELL, "bell", r#"<path d="M5 16.5h14l-1.8-3.5V9.5a5.2 5.2 0 0 0-10.4 0V13Z"/><path d="M10 19.5a2.2 2.2 0 0 0 4 0"/>"#);
stroke!(COOKIE, "cookie", r#"<path d="M20.5 12a8.5 8.5 0 1 1-8.5-8.5c-.8 4.2 3.3 4.2 3.3 4.2s0 4.3 5.2 4.3Z"/><path d="M8.5 10h.01M12 15.5h.01M7.8 14.5h.01"/>"#);
stroke!(FINDER, "reveal", r#"<circle cx="10.5" cy="10.5" r="5"/><path d="M14.2 14.2L19 19"/><path d="M8.5 10.5h4M10.5 8.5v4"/>"#);
stroke!(KEYBOARD, "keyboard", r#"<rect x="3.5" y="6.5" width="17" height="11" rx="2.4"/><path d="M7 10h.01M10 10h.01M13 10h.01M16 10h.01M8 14h8"/>"#);
stroke!(SPLIT, "split", r#"<rect x="3.5" y="5" width="17" height="14" rx="3"/><path d="M12 5v14"/>"#);
stroke!(SPLIT_STACK, "split-stack", r#"<rect x="3.5" y="5" width="17" height="14" rx="3"/><path d="M3.5 12h17"/>"#);
stroke!(SPLIT_SEPARATE, "split-separate", r#"<path d="M9.5 5H6.5a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h3M14.5 5h3a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-3M9.5 12H2.5M5.5 9l-3 3 3 3M14.5 12h7M18.5 9l3 3-3 3"/>"#);
stroke!(SWAP, "swap", r#"<path d="M7 8h11.5M15 4.5L18.5 8 15 11.5"/><path d="M17 16H5.5M9 12.5L5.5 16 9 19.5"/>"#);
stroke!(SWAP_VERTICAL, "swap-vertical", r#"<path d="M8 7v11.5M4.5 15L8 18.5 11.5 15"/><path d="M16 17V5.5M12.5 9L16 5.5 19.5 9"/>"#);
stroke!(MASK, "private", r#"<path d="M3.5 11.5h17"/><path d="M6.2 11.5l1.7-5.4a1.6 1.6 0 0 1 2.1-1l1.4.6a1.6 1.6 0 0 0 1.2 0l1.4-.6a1.6 1.6 0 0 1 2.1 1l1.7 5.4"/><circle cx="8" cy="16.3" r="2.7"/><circle cx="16" cy="16.3" r="2.7"/><path d="M10.7 16.1c.8-.6 1.8-.6 2.6 0"/>"#);
stroke!(SETTINGS, "settings", r#"<circle cx="12" cy="12" r="3.2"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.08a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>"#);
stroke!(ROTATE_CCW, "reset", r#"<path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3L4.5 9"/><path d="M4.5 4.5V9H9"/>"#);
stroke!(DOCUMENT, "document", r#"<path d="M7 3.5h6.8L18.5 8.2V19a1.5 1.5 0 0 1-1.5 1.5H7A1.5 1.5 0 0 1 5.5 19V5A1.5 1.5 0 0 1 7 3.5z"/><path d="M13.5 3.5V8.5h5"/><path d="M9 12.5h6M9 16h4"/>"#);

// ---- Appearance, scheme & command actions -------------------------------------------------------

stroke!(SUN, "sun", r#"<circle cx="12" cy="12" r="4"/><path d="M12 3.5v2M12 18.5v2M3.5 12h2M18.5 12h2M6 6l1.4 1.4M16.6 16.6L18 18M18 6l-1.4 1.4M7.4 16.6L6 18"/>"#);
stroke!(MOON, "moon", r#"<path d="M19.2 14.5A7.5 7.5 0 1 1 9.5 4.8a6 6 0 0 0 9.7 9.7z"/>"#);
stroke!(CONTRAST, "contrast", r#"<circle cx="12" cy="12" r="8"/><path d="M12 4v16" /><path d="M12 4a8 8 0 0 1 0 16z" fill="currentColor" stroke="none"/>"#);
stroke!(AIR_LOOK, "air-look", r#"<rect x="3.5" y="5" width="17" height="14" rx="3.5"/><path d="M8 15.5l6.5-6.5M12.5 16l4-4" opacity="0.75"/>"#);
stroke!(GLASS_NONE, "glass-none", r#"<rect x="4.5" y="4.5" width="15" height="15" rx="3" fill="currentColor"/>"#);
stroke!(GLASS_LOW, "glass-low", r#"<rect x="4.5" y="4.5" width="15" height="15" rx="3"/><path d="M5.5 14.5l9-9M8.5 18.5l10-10" opacity="0.45"/><rect x="4.5" y="4.5" width="15" height="15" rx="3" fill="currentColor" fill-opacity="0.55" stroke="none"/>"#);
stroke!(GLASS_MEDIUM, "glass-medium", r#"<rect x="4.5" y="4.5" width="15" height="15" rx="3"/><path d="M5.5 11.5l6-6M5.5 17.5l12-12M11.5 18.5l7-7" opacity="0.65"/><rect x="4.5" y="4.5" width="15" height="15" rx="3" fill="currentColor" fill-opacity="0.22" stroke="none"/>"#);
stroke!(GLASS_HIGH, "glass-high", r#"<rect x="4.5" y="4.5" width="15" height="15" rx="3" stroke-dasharray="2.6 2.2"/><path d="M8 10.5l4-4M8 15.5l8-8M13 16.5l3-3"/>"#);
stroke!(TRASH, "trash", r#"<path d="M4.5 7h15"/><path d="M9.5 7V5.2A1.2 1.2 0 0 1 10.7 4h2.6a1.2 1.2 0 0 1 1.2 1.2V7"/><path d="M6.5 7l1 11.8A1.8 1.8 0 0 0 9.3 20.5h5.4a1.8 1.8 0 0 0 1.8-1.7L17.5 7"/>"#);
stroke!(ARCHIVE, "archive", r#"<path d="M3 4h18v4H3zM5 8v12h14V8M10 12h4"/>"#);
stroke!(ZOOM_IN, "zoom-in", r#"<circle cx="11" cy="11" r="6.2"/><path d="M15.6 15.6L20 20"/><path d="M8.5 11h5M11 8.5v5"/>"#);
stroke!(ZOOM_OUT, "zoom-out", r#"<circle cx="11" cy="11" r="6.2"/><path d="M15.6 15.6L20 20"/><path d="M8.5 11h5"/>"#);
stroke!(ZOOM_RESET, "zoom-reset", r#"<circle cx="11" cy="11" r="6.2"/><path d="M15.6 15.6L20 20"/><circle cx="11" cy="11" r="1.4" fill="currentColor" stroke="none"/>"#);
stroke!(PRINT, "print", r#"<path d="M7 8.5V4.5h10v4"/><rect x="4.5" y="8.5" width="15" height="7" rx="2"/><path d="M7 13.5h10v6H7z"/>"#);
stroke!(TERMINAL, "terminal", r#"<rect x="3.5" y="5" width="17" height="14" rx="2.8"/><path d="M7.5 10l3 2.5-3 2.5M12.5 15h4"/>"#);
stroke!(KEY, "key", r#"<circle cx="8.5" cy="12" r="3.8"/><path d="M12.3 12H20M17.5 12v2.8M15 12v2"/>"#);
stroke!(ARROW_UP, "arrow-up", r#"<path d="M12 19V5.5M6.5 11L12 5.5 17.5 11"/>"#);
stroke!(ARROW_DOWN, "arrow-down", r#"<path d="M12 5v13.5M6.5 13L12 18.5 17.5 13"/>"#);
stroke!(POWER, "power", r#"<path d="M12 4v7"/><path d="M7.2 6.8a7.5 7.5 0 1 0 9.6 0"/>"#);
stroke!(BACKSPACE, "backspace", r#"<path d="M9.5 6.5h9a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-9l-5.5-5.5z"/><path d="M12.5 10l4 4M16.5 10l-4 4"/>"#);
stroke!(VOLUME_HIGH, "volume-high", r#"<path d="M3 9h4l5-4v14l-5-4H3z"/><path d="M16 8q4 4 0 8"/><path d="M19 5q6 7 0 14"/>"#);
stroke!(VOLUME_MUTED, "volume-muted", r#"<path d="M3 9h4l5-4v14l-5-4H3z"/><path d="M16 9l6 6M22 9l-6 6"/>"#);
stroke_thin!(RECOVERY_UNAVAILABLE, "recovery-unavailable", r#"<path d="M10 13a5 5 0 0 0 7.5.5l3-3a5 5 0 0 0-7-7L12 5M14 11a5 5 0 0 0-7.5-.5l-3 3a5 5 0 0 0 7 7L12 19M3 3l3 3m12 12 3 3"/>"#);
stroke_thin!(RECOVERY_OFFLINE, "recovery-offline", r#"<path d="M2 2l20 20M3 8q1-1 3-2M10 5Q16 4 22 9M6 12q2-2 4-2M15 10q2 0 3 2M9 16q3-3 6 0M12 20h.01"/>"#);
stroke_thin!(RECOVERY_CRASHED, "recovery-crashed", r#"<path d="M14 2H5v20h14V7zM14 2v6h5M12 11v4m0 3h.01"/>"#);

// ---- Official full-colour brand favicons (embedded 128x128 PNGs) --------------------------------

fn decode_embedded_png(bytes: &[u8]) -> Pixels {
    let mut d = png::Decoder::new(std::io::Cursor::new(bytes));
    d.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
    let mut r = d.read_info().expect("embedded icon PNG header");
    let mut buf = vec![0; r.output_buffer_size().expect("embedded icon PNG size")];
    let info = r.next_frame(&mut buf).expect("embedded icon PNG frame");
    let (w, h) = (info.width, info.height);
    let px = &buf[..info.buffer_size()];
    let mut rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::GrayscaleAlpha => px.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        other => panic!("unsupported embedded PNG color type: {other:?}"),
    };
    // Rune takes premultiplied RGBA8 pixels.
    for c in rgba.chunks_exact_mut(4) {
        let a = c[3] as u16;
        c[0] = ((c[0] as u16 * a + 127) / 255) as u8;
        c[1] = ((c[1] as u16 * a + 127) / 255) as u8;
        c[2] = ((c[2] as u16 * a + 127) / 255) as u8;
    }
    let out = Pixels::new();
    out.set(w, h, rgba);
    out
}

macro_rules! brand_png {
    ($fn_name:ident, $path:literal) => {
        pub fn $fn_name() -> &'static Pixels {
            static CELL: OnceLock<Pixels> = OnceLock::new();
            CELL.get_or_init(|| decode_embedded_png(include_bytes!($path)))
        }
    };
}

brand_png!(px_chrome, "../assets/icons/chrome.png");
brand_png!(px_arc, "../assets/icons/arc.png");
brand_png!(px_safari, "../assets/icons/safari.png");
brand_png!(px_brave, "../assets/icons/brave.png");
brand_png!(px_firefox, "../assets/icons/firefox.png");
brand_png!(px_duckduckgo, "../assets/icons/duckduckgo.png");
brand_png!(px_kagi, "../assets/icons/kagi.png");
brand_png!(px_google, "../assets/icons/google.png");
brand_png!(px_perplexity, "../assets/icons/perplexity.png");
brand_png!(px_startpage, "../assets/icons/startpage.png");
brand_png!(px_wikipedia, "../assets/icons/wikipedia.png");
brand_png!(px_github, "../assets/icons/github.png");
brand_png!(px_openrouter, "../assets/icons/openrouter.png");
brand_png!(px_openai, "../assets/icons/openai.png");
brand_png!(px_ollama, "../assets/icons/ollama.png");

/// Renders an official full-colour brand icon at `size` pt with rounded corners.
pub fn brand_el(px: &'static Pixels, size: f32, radius: f32) -> El {
    el().size(size, size).radius(radius).pixels(px)
}

/// Official full-colour browser icon for migration and default-browser steps.
pub fn browser_pixels(kind: BrowserKind) -> &'static Pixels {
    match kind {
        BrowserKind::Chrome => px_chrome(),
        BrowserKind::Arc => px_arc(),
        BrowserKind::Safari => px_safari(),
        BrowserKind::Brave => px_brave(),
        BrowserKind::Firefox => px_firefox(),
    }
}

/// Best-effort official browser icon from a macOS application name (e.g. `"Safari"`).
pub fn browser_name_pixels(name: &str) -> Option<&'static Pixels> {
    let lower = name.to_ascii_lowercase();
    if lower.contains("chrome") {
        Some(px_chrome())
    } else if lower.contains("arc") {
        Some(px_arc())
    } else if lower.contains("safari") {
        Some(px_safari())
    } else if lower.contains("brave") {
        Some(px_brave())
    } else if lower.contains("firefox") {
        Some(px_firefox())
    } else {
        None
    }
}

/// Official full-colour favicon for a known search engine or reference site name.
pub fn site_pixels(name: &str) -> Option<&'static Pixels> {
    match name.trim().to_ascii_lowercase().as_str() {
        "wikipedia" | "wiki" => Some(px_wikipedia()),
        "github" | "gh" => Some(px_github()),
        "google" => Some(px_google()),
        "duckduckgo" | "ddg" => Some(px_duckduckgo()),
        "kagi" => Some(px_kagi()),
        "brave" | "brave search" => Some(px_brave()),
        "perplexity" => Some(px_perplexity()),
        "startpage" => Some(px_startpage()),
        _ => None,
    }
}

/// Official full-colour favicon for a known host (never matching unrelated `*.github.io` docs).
pub fn host_pixels(host: &str) -> Option<&'static Pixels> {
    let h = host.trim().to_ascii_lowercase();
    if h == "wikipedia.org" || h.ends_with(".wikipedia.org") {
        Some(px_wikipedia())
    } else if h == "github.com" || h.ends_with(".github.com") {
        Some(px_github())
    } else if h == "google.com" || h.ends_with(".google.com") {
        Some(px_google())
    } else if h == "duckduckgo.com" || h.ends_with(".duckduckgo.com") {
        Some(px_duckduckgo())
    } else if h == "kagi.com" || h.ends_with(".kagi.com") {
        Some(px_kagi())
    } else if h == "search.brave.com" || h == "brave.com" {
        Some(px_brave())
    } else if h == "perplexity.ai" || h.ends_with(".perplexity.ai") {
        Some(px_perplexity())
    } else if h == "startpage.com" || h.ends_with(".startpage.com") {
        Some(px_startpage())
    } else {
        None
    }
}

/// Official full-colour icon for an AI provider.
pub fn ai_pixels(provider: AiProvider) -> &'static Pixels {
    match provider {
        AiProvider::OpenRouter => px_openrouter(),
        AiProvider::ChatGpt => px_openai(),
        AiProvider::Ollama => px_ollama(),
    }
}

// ---- Pure lookup helpers ------------------------------------------------------------------------

/// The command bar's fallback icon for each kind of result.
pub fn for_kind(kind: Kind) -> &'static Icon {
    match kind {
        Kind::Tab => &GLOBE,
        Kind::Open => &ARROW_UP_RIGHT,
        Kind::Search => &SEARCH,
        Kind::History => &HISTORY,
        Kind::Command => &COMMAND,
        Kind::Space => &SPACE,
    }
}

/// Semantic icon for a web page colour scheme (`"light"`, `"system"`, `"dark"`).
pub fn for_scheme(scheme: &str) -> &'static Icon {
    match scheme.to_ascii_lowercase().as_str() {
        "light" => &SUN,
        "dark" => &MOON,
        _ => &CONTRAST,
    }
}

/// Semantic icon for a transparency / glass level (`"none"`, `"low"`, `"medium"`, `"high"`).
pub fn for_glass(level: &str) -> &'static Icon {
    match level.to_ascii_lowercase().as_str() {
        "none" => &GLASS_NONE,
        "low" => &GLASS_LOW,
        "high" => &GLASS_HIGH,
        _ => &GLASS_MEDIUM,
    }
}

/// Semantic icon for a sidebar side (`"left"`, `"right"`).
pub fn for_sidebar_side(side: &str) -> &'static Icon {
    if side.eq_ignore_ascii_case("right") {
        &SIDEBAR_RIGHT
    } else {
        &SIDEBAR_LEFT
    }
}

/// Semantic icon for any built-in browser `Action` in the command bar.
pub fn for_action(action: Action) -> &'static Icon {
    match action {
        Action::NewSpace => &PLUS,
        Action::RenameSpace => &PENCIL,
        Action::NewPrivate | Action::EndPrivate => &MASK,
        Action::DeleteSpace => &TRASH,
        Action::ArchiveSpace | Action::ArchivedSpaces => &ARCHIVE,
        Action::NextSpace | Action::PrevSpace => &SPACE,
        Action::ToggleSidebar => &SIDEBAR,
        Action::Appearance => &PALETTE,
        Action::Settings | Action::ChromiumSettings => &SETTINGS,
        Action::Welcome => &SPARK,
        Action::CloseTab => &CLOSE,
        Action::PinTab => &PIN,
        Action::KeepTab => &BOOKMARK,
        Action::ReleaseTab => &BOOKMARK_FILLED,
        Action::ReturnToOriginal => &RETURN_ORIGIN,
        Action::UpdateSavedUrl => &PENCIL,
        Action::NewKeptFolder | Action::NewRegularFolder => &FOLDER_PLUS,
        Action::MoveTabUp => &ARROW_UP,
        Action::MoveTabDown => &ARROW_DOWN,
        Action::Reload => &RELOAD,
        Action::Back => &BACK,
        Action::Forward => &FORWARD,
        Action::CopyUrl => &COPY,
        Action::OpenConfig => &FOLDER,
        Action::LoadExtension | Action::Extensions | Action::ExtensionDeveloperMode => &PUZZLE,
        Action::ExtensionShortcuts => &KEYBOARD,
        Action::History => &HISTORY,
        Action::Downloads => &DOWNLOAD,
        Action::ZoomIn => &ZOOM_IN,
        Action::ZoomOut => &ZOOM_OUT,
        Action::ZoomReset => &ZOOM_RESET,
        Action::Print => &PRINT,
        Action::DevTools => &TERMINAL,
        Action::SplitWith | Action::NewTabInSplit => &SPLIT,
        Action::Unsplit => &SPLIT_SEPARATE,
        Action::FlipSplit => &SPLIT_STACK,
        Action::SwapSplit => &SWAP,
        Action::SleepOthers => &MOON,
        Action::DismissToast => &CLOSE,
        Action::ToastAction => &RETURN,
        Action::Quit => &POWER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lointain_core::config_edit::SEARCH_PRESETS;

    fn assert_valid_svg(ic: &Icon, ctx: &str) {
        let src = ic.body;
        assert!(src.starts_with("<svg "), "{ctx}: must start with <svg");
        assert_eq!(ic.view_box(), Some([0.0, 0.0, 24.0, 24.0]), "{ctx}: must resolve to 24x24 viewBox");
        assert!(src.contains("currentColor"), "{ctx}: must tint via currentColor");
        assert!(src.ends_with("</svg>"), "{ctx}: must close </svg>");
    }

    #[test]
    fn every_browser_preset_site_ai_and_action_resolves_to_valid_svg() {
        for action in Action::ALL {
            assert_valid_svg(for_action(action), action.id());
        }
        for scheme in ["light", "system", "dark"] {
            assert_valid_svg(for_scheme(scheme), scheme);
        }
        for level in ["none", "low", "medium", "high"] {
            assert_valid_svg(for_glass(level), level);
        }
        for side in ["left", "right"] {
            assert_valid_svg(for_sidebar_side(side), side);
        }
        assert_valid_svg(&AIR_LOOK, "air-look");
        assert_valid_svg(&SPLIT_SEPARATE, "split-separate");
        assert_valid_svg(&SWAP_VERTICAL, "swap-vertical");
        assert_valid_svg(&CHEVRON_UP, "chevron-up");
        assert_valid_svg(&CHEVRON_DOWN, "chevron-down");
        assert_valid_svg(&CHEVRON_LEFT, "chevron-left");
        assert_valid_svg(&CHEVRON_RIGHT, "chevron-right");
        assert_valid_svg(&CHEVRONS_UP_DOWN, "chevrons-up-down");
        assert_valid_svg(&ALERT_TRIANGLE, "alert-triangle");
        assert_valid_svg(&CAMERA, "camera");
        assert_valid_svg(&MICROPHONE, "microphone");
        assert_valid_svg(&LOCATION, "location");
        assert_valid_svg(&BELL, "bell");
        assert_valid_svg(&COOKIE, "cookie");
        assert_valid_svg(&CANCEL_CIRCLE, "cancel-circle");
        assert_valid_svg(&LINK, "link");
        assert_valid_svg(&FOLDER_MOVE, "folder-move");
        assert_valid_svg(&MINUS, "minus");
        assert_valid_svg(&BOOKMARK, "bookmark");
        assert_valid_svg(&BOOKMARK_FILLED, "bookmark-filled");
        assert_valid_svg(&FOLDER_PLUS, "folder-plus");
        assert_valid_svg(&PENCIL, "pencil");
        assert_valid_svg(&MORE_HORIZONTAL, "more-horizontal");
        assert_valid_svg(&STACK, "stack");
        assert_valid_svg(&RETURN_ORIGIN, "return-origin");
        assert_valid_svg(&ARCHIVE, "archive");
        assert_valid_svg(&VOLUME_HIGH, "volume-high");
        assert_valid_svg(&VOLUME_MUTED, "volume-muted");
        assert_valid_svg(&RECOVERY_UNAVAILABLE, "recovery-unavailable");
        assert_valid_svg(&RECOVERY_OFFLINE, "recovery-offline");
        assert_valid_svg(&RECOVERY_CRASHED, "recovery-crashed");
        assert_valid_svg(&PAUSE, "pause");
        assert_valid_svg(&PLAY, "play");
        // Official full-colour embedded PNG favicons decode cleanly for every browser, preset, site, and AI.
        for kind in BrowserKind::ALL {
            let _ = browser_pixels(kind);
            assert!(browser_name_pixels(kind.name()).is_some());
        }
        for preset in SEARCH_PRESETS {
            assert!(site_pixels(preset.name).is_some(), "missing official PNG for {}", preset.name);
        }
        for site in ["DuckDuckGo", "Google", "Kagi", "Wikipedia", "GitHub"] {
            assert!(site_pixels(site).is_some(), "missing official PNG for {site}");
        }
        for ai in [AiProvider::OpenRouter, AiProvider::ChatGpt, AiProvider::Ollama] {
            let _ = ai_pixels(ai);
        }
        assert!(host_pixels("github.com").is_some());
        assert!(host_pixels("rust-lang.github.io").is_none(), "github.io docs must not get GitHub favicon");
    }
}
