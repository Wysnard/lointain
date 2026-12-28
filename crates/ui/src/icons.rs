//! Lointain's glyphs: 24-unit strokes, round caps, 1.7 weight (1.45 for the thin ones), tinted
//! with `.color()`. Shared by the browser and the site; the brand pictures (PNG favicons) and the
//! browser-only lookups (`for_action`, browsers, AI providers) stay in `crates/app/src/icons.rs`.

use lointain_core::commands::Kind;
use rune::Icon;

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
stroke!(STOP_SQUARE, "stop-square", r#"<rect x="5" y="5" width="14" height="14" rx="2.5" fill="currentColor" stroke="none"/>"#);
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
stroke!(FOLDER_CLOSED, "folder-closed", r#"<path d="M4 7.5A2.5 2.5 0 0 1 6.5 5h3.2l2 2.2h5.8A2.5 2.5 0 0 1 20 9.7v6.8a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 16.5z" fill="currentColor" fill-opacity="0.38"/><path d="M4.3 10.8h15.4"/>"#);
stroke!(FOLDER_OPEN, "folder-open", r#"<path d="M3.6 16.8V7.2A2.2 2.2 0 0 1 5.8 5h3.4l2 2.2h5.6A2.2 2.2 0 0 1 19 9.4v1.2"/><path d="M7.6 10.6h12.2a1.6 1.6 0 0 1 1.5 2.1l-1.6 4.9A2 2 0 0 1 17.8 19H5.4a1.7 1.7 0 0 1-1.6-2.3l2.1-4.9a1.9 1.9 0 0 1 1.7-1.2z" fill="currentColor" fill-opacity="0.38"/>"#);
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
stroke!(MONITOR, "monitor", r#"<rect x="3.5" y="4.5" width="17" height="11.5" rx="2.2"/><path d="M12 16v3.5M8.5 19.5h7"/>"#);
stroke!(CONTRAST, "contrast", r#"<circle cx="12" cy="12" r="8"/><path d="M12 4v16" /><path d="M12 4a8 8 0 0 1 0 16z" fill="currentColor" stroke="none"/>"#);
stroke!(AIR_LOOK, "air-look", r#"<rect x="3.5" y="5" width="17" height="14" rx="3.5"/><path d="M8 15.5l6.5-6.5M12.5 16l4-4" opacity="0.75"/>"#);
stroke!(GLASS_NONE, "glass-none", r#"<rect x="4.5" y="4.5" width="15" height="15" rx="3" fill="currentColor"/>"#);
stroke!(GLASS_LOW, "glass-low", r#"<rect x="4.5" y="4.5" width="15" height="15" rx="3"/><path d="M5.5 14.5l9-9M8.5 18.5l10-10" opacity="0.45"/><rect x="4.5" y="4.5" width="15" height="15" rx="3" fill="currentColor" fill-opacity="0.55" stroke="none"/>"#);
stroke!(GLASS_MEDIUM, "glass-medium", r#"<rect x="4.5" y="4.5" width="15" height="15" rx="3"/><path d="M5.5 11.5l6-6M5.5 17.5l12-12M11.5 18.5l7-7" opacity="0.65"/><rect x="4.5" y="4.5" width="15" height="15" rx="3" fill="currentColor" fill-opacity="0.22" stroke="none"/>"#);
stroke!(GLASS_HIGH, "glass-high", r#"<rect x="4.5" y="4.5" width="15" height="15" rx="3" stroke-dasharray="2.6 2.2"/><path d="M8 10.5l4-4M8 15.5l8-8M13 16.5l3-3"/>"#);
stroke!(TRASH, "trash", r#"<path d="M4.5 7h15"/><path d="M9.5 7V5.2A1.2 1.2 0 0 1 10.7 4h2.6a1.2 1.2 0 0 1 1.2 1.2V7"/><path d="M6.5 7l1 11.8A1.8 1.8 0 0 0 9.3 20.5h5.4a1.8 1.8 0 0 0 1.8-1.7L17.5 7"/>"#);
stroke!(ARCHIVE, "archive", r#"<path d="M3 4h18v4H3zM5 8v12h14V8M10 12h4"/>"#);
stroke!(SHELF, "shelf", r#"<path d="M3.5 19.5h17M6 5v11M10 5v11M13.6 5.8l3.5 10.2"/>"#);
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

// ---- Lookups ------------------------------------------------------------------------------------

/// Every icon and the name it has in the code.
pub static ALL: &[(&str, &Icon)] = &[
    ("BACK", &BACK),
    ("FORWARD", &FORWARD),
    ("CHEVRON_UP", &CHEVRON_UP),
    ("CHEVRON_DOWN", &CHEVRON_DOWN),
    ("CHEVRON_LEFT", &CHEVRON_LEFT),
    ("CHEVRON_RIGHT", &CHEVRON_RIGHT),
    ("CHEVRONS_UP_DOWN", &CHEVRONS_UP_DOWN),
    ("RELOAD", &RELOAD),
    ("STOP", &STOP),
    ("STOP_SQUARE", &STOP_SQUARE),
    ("CLOSE", &CLOSE),
    ("MINUS", &MINUS),
    ("BOOKMARK", &BOOKMARK),
    ("BOOKMARK_FILLED", &BOOKMARK_FILLED),
    ("FOLDER_PLUS", &FOLDER_PLUS),
    ("MOVE_SPACE", &MOVE_SPACE),
    ("PENCIL", &PENCIL),
    ("MORE_HORIZONTAL", &MORE_HORIZONTAL),
    ("STACK", &STACK),
    ("RETURN_ORIGIN", &RETURN_ORIGIN),
    ("CANCEL_CIRCLE", &CANCEL_CIRCLE),
    ("PLUS", &PLUS),
    ("SEARCH", &SEARCH),
    ("LOCK", &LOCK),
    ("GLOBE", &GLOBE),
    ("SIDEBAR", &SIDEBAR),
    ("SIDEBAR_LEFT", &SIDEBAR_LEFT),
    ("SIDEBAR_RIGHT", &SIDEBAR_RIGHT),
    ("PIN", &PIN),
    ("COMMAND", &COMMAND),
    ("HISTORY", &HISTORY),
    ("PUZZLE", &PUZZLE),
    ("SPARK", &SPARK),
    ("PALETTE", &PALETTE),
    ("SPACE", &SPACE),
    ("COPY", &COPY),
    ("LINK", &LINK),
    ("PREVIEW_PAGE", &PREVIEW_PAGE),
    ("OPEN_IN_TAB", &OPEN_IN_TAB),
    ("FOLDER", &FOLDER),
    ("FOLDER_CLOSED", &FOLDER_CLOSED),
    ("FOLDER_OPEN", &FOLDER_OPEN),
    ("FOLDER_MOVE", &FOLDER_MOVE),
    ("RETURN", &RETURN),
    ("ARROW_UP_RIGHT", &ARROW_UP_RIGHT),
    ("DOWNLOAD", &DOWNLOAD),
    ("PAUSE", &PAUSE),
    ("PLAY", &PLAY),
    ("CHECK", &CHECK),
    ("ALERT", &ALERT),
    ("ALERT_TRIANGLE", &ALERT_TRIANGLE),
    ("CAMERA", &CAMERA),
    ("MICROPHONE", &MICROPHONE),
    ("LOCATION", &LOCATION),
    ("BELL", &BELL),
    ("COOKIE", &COOKIE),
    ("FINDER", &FINDER),
    ("KEYBOARD", &KEYBOARD),
    ("SPLIT", &SPLIT),
    ("SPLIT_STACK", &SPLIT_STACK),
    ("SPLIT_SEPARATE", &SPLIT_SEPARATE),
    ("SWAP", &SWAP),
    ("SWAP_VERTICAL", &SWAP_VERTICAL),
    ("MASK", &MASK),
    ("SETTINGS", &SETTINGS),
    ("ROTATE_CCW", &ROTATE_CCW),
    ("DOCUMENT", &DOCUMENT),
    ("SUN", &SUN),
    ("MOON", &MOON),
    ("MONITOR", &MONITOR),
    ("CONTRAST", &CONTRAST),
    ("AIR_LOOK", &AIR_LOOK),
    ("GLASS_NONE", &GLASS_NONE),
    ("GLASS_LOW", &GLASS_LOW),
    ("GLASS_MEDIUM", &GLASS_MEDIUM),
    ("GLASS_HIGH", &GLASS_HIGH),
    ("TRASH", &TRASH),
    ("ARCHIVE", &ARCHIVE),
    ("SHELF", &SHELF),
    ("ZOOM_IN", &ZOOM_IN),
    ("ZOOM_OUT", &ZOOM_OUT),
    ("ZOOM_RESET", &ZOOM_RESET),
    ("PRINT", &PRINT),
    ("TERMINAL", &TERMINAL),
    ("KEY", &KEY),
    ("ARROW_UP", &ARROW_UP),
    ("ARROW_DOWN", &ARROW_DOWN),
    ("POWER", &POWER),
    ("BACKSPACE", &BACKSPACE),
    ("VOLUME_HIGH", &VOLUME_HIGH),
    ("VOLUME_MUTED", &VOLUME_MUTED),
    ("RECOVERY_UNAVAILABLE", &RECOVERY_UNAVAILABLE),
    ("RECOVERY_OFFLINE", &RECOVERY_OFFLINE),
    ("RECOVERY_CRASHED", &RECOVERY_CRASHED),
];

/// The command bar's fallback icon for each kind of result.
pub fn for_kind(kind: Kind) -> &'static Icon {
    match kind {
        Kind::Tab => &GLOBE,
        Kind::Open => &ARROW_UP_RIGHT,
        Kind::Search => &SEARCH,
        Kind::History => &HISTORY,
        Kind::Command | Kind::Here => &COMMAND,
        Kind::Space => &SPACE,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_icon_is_in_the_list() {
        let drawn = include_str!("icons.rs").lines().filter(|l| l.starts_with("stroke!(") || l.starts_with("stroke_thin!(")).count();
        assert_eq!(super::ALL.len(), drawn);
    }
}
