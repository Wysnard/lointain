//! Lointain's icons: 24-unit strokes, round caps, 1.7 weight, tinted with `.color()`.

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

stroke!(BACK, "back", r#"<path d="M15 5l-7 7 7 7"/>"#);
stroke!(FORWARD, "forward", r#"<path d="M9 5l7 7-7 7"/>"#);
stroke!(RELOAD, "reload", r#"<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"/><path d="M19.5 4.5v4h-4"/>"#);
stroke!(STOP, "stop", r#"<path d="M7 7l10 10M17 7L7 17"/>"#);
stroke!(CLOSE, "close", r#"<path d="M7.5 7.5l9 9M16.5 7.5l-9 9"/>"#);
stroke!(PLUS, "plus", r#"<path d="M12 5.5v13M5.5 12h13"/>"#);
stroke!(SEARCH, "search", r#"<circle cx="11" cy="11" r="6.2"/><path d="M15.6 15.6L20 20"/>"#);
stroke!(LOCK, "lock", r#"<rect x="6" y="11" width="12" height="9" rx="2.2"/><path d="M8.8 11V8.3a3.2 3.2 0 0 1 6.4 0V11"/>"#);
stroke!(GLOBE, "globe", r#"<circle cx="12" cy="12" r="8"/><path d="M4 12h16M12 4c2.4 2.3 3.4 5 3.4 8s-1 5.7-3.4 8c-2.4-2.3-3.4-5-3.4-8s1-5.7 3.4-8z"/>"#);
stroke!(SIDEBAR, "sidebar", r#"<rect x="3.5" y="5" width="17" height="14" rx="3"/><path d="M9.5 5v14"/>"#);
stroke!(PIN, "pin", r#"<path d="M14.5 4.5l5 5-3 1.5-3.5 3.5.5 4-1.5 1.5-3-3-4.5 4.5M9 15l-3-3 1.5-1.5 4 .5L15 7.5z"/>"#);
stroke!(COMMAND, "command", r#"<path d="M9 9V6.5A2.5 2.5 0 1 0 6.5 9H9zm0 0h6m-6 0v6m6-6V6.5A2.5 2.5 0 1 1 17.5 9H15zm0 0v6m0 0h-6m6 0v2.5a2.5 2.5 0 1 0 2.5-2.5H15zm-6 0v2.5A2.5 2.5 0 1 1 6.5 15H9z"/>"#);
stroke!(HISTORY, "history", r#"<path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3L4.5 9"/><path d="M4.5 4.5V9H9"/><path d="M12 8v4.2l2.8 1.8"/>"#);
stroke!(PUZZLE, "puzzle", r#"<path d="M9 4.5h3.5v2a1.8 1.8 0 1 0 3.6 0v-2H19.5V9h-2a1.8 1.8 0 1 0 0 3.6h2v6.9H15v-2a1.8 1.8 0 1 0-3.6 0v2H4.5V15h2a1.8 1.8 0 1 0 0-3.6h-2V4.5H9z"/>"#);
stroke!(SPARK, "spark", r#"<path d="M12 3.5l1.9 5.6 5.6 1.9-5.6 1.9L12 18.5l-1.9-5.6L4.5 11l5.6-1.9z"/>"#);
stroke!(PALETTE, "palette", r#"<path d="M12 4a8 8 0 1 0 0 16c1.2 0 1.8-.9 1.4-2l-.3-.8c-.4-1.1.4-2.2 1.6-2.2H17a3 3 0 0 0 3-3c0-4.4-3.6-8-8-8z"/><circle cx="8" cy="11" r=".9"/><circle cx="11" cy="7.8" r=".9"/><circle cx="15" cy="8.2" r=".9"/>"#);
stroke!(SPACE, "space", r#"<rect x="4" y="4" width="7" height="7" rx="2"/><rect x="13" y="4" width="7" height="7" rx="2"/><rect x="4" y="13" width="7" height="7" rx="2"/><rect x="13" y="13" width="7" height="7" rx="2"/>"#);
stroke!(COPY, "copy", r#"<rect x="8.5" y="8.5" width="11" height="11" rx="2.4"/><path d="M15.5 8.5V6.9a2.4 2.4 0 0 0-2.4-2.4H6.9a2.4 2.4 0 0 0-2.4 2.4v6.2a2.4 2.4 0 0 0 2.4 2.4h1.6"/>"#);
stroke!(FOLDER, "folder", r#"<path d="M4 7.5A2.5 2.5 0 0 1 6.5 5h3.2l2 2.2h5.8A2.5 2.5 0 0 1 20 9.7v6.8a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 16.5z"/>"#);
stroke!(RETURN, "return", r#"<path d="M19 6v4.5a3 3 0 0 1-3 3H6"/><path d="M9.5 9.5L5.5 13.5l4 4"/>"#);
stroke!(ARROW_UP_RIGHT, "open", r#"<path d="M8 16L16.5 7.5M9 7.5h7.5V15"/>"#);

/// The command bar's icon for each kind of result.
pub fn for_kind(kind: lointain_core::commands::Kind) -> &'static Icon {
    use lointain_core::commands::Kind::*;
    match kind {
        Tab => &GLOBE,
        Open => &ARROW_UP_RIGHT,
        Search => &SEARCH,
        History => &HISTORY,
        Command => &COMMAND,
        Space => &SPACE,
    }
}
stroke!(DOWNLOAD, "download", r#"<path d="M12 4.5v10"/><path d="M7.5 10.5L12 15l4.5-4.5"/><path d="M5 19.5h14"/>"#);
stroke!(CHECK, "check", r#"<path d="M5.5 12.5l4 4 9-9.5"/>"#);
stroke!(FINDER, "reveal", r#"<circle cx="10.5" cy="10.5" r="5"/><path d="M14.2 14.2L19 19"/><path d="M8.5 10.5h4M10.5 8.5v4"/>"#);
stroke!(KEYBOARD, "keyboard", r#"<rect x="3.5" y="6.5" width="17" height="11" rx="2.4"/><path d="M7 10h.01M10 10h.01M13 10h.01M16 10h.01M8 14h8"/>"#);
stroke!(SPLIT, "split", r#"<rect x="3.5" y="5" width="17" height="14" rx="3"/><path d="M12 5v14"/>"#);
stroke!(SPLIT_STACK, "split-stack", r#"<rect x="3.5" y="5" width="17" height="14" rx="3"/><path d="M3.5 12h17"/>"#);
stroke!(SWAP, "swap", r#"<path d="M7 8h11.5M15 4.5L18.5 8 15 11.5"/><path d="M17 16H5.5M9 12.5L5.5 16 9 19.5"/>"#);
stroke!(MASK, "private", r#"<path d="M3.5 11.5h17"/><path d="M6.2 11.5l1.7-5.4a1.6 1.6 0 0 1 2.1-1l1.4.6a1.6 1.6 0 0 0 1.2 0l1.4-.6a1.6 1.6 0 0 1 2.1 1l1.7 5.4"/><circle cx="8" cy="16.3" r="2.7"/><circle cx="16" cy="16.3" r="2.7"/><path d="M10.7 16.1c.8-.6 1.8-.6 2.6 0"/>"#);
stroke!(SETTINGS, "settings", r#"<circle cx="12" cy="12" r="3.2"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.08a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>"#);
stroke!(ROTATE_CCW, "reset", r#"<path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3L4.5 9"/><path d="M4.5 4.5V9H9"/>"#);
stroke!(DOCUMENT, "document", r#"<path d="M7 3.5h6.8L18.5 8.2V19a1.5 1.5 0 0 1-1.5 1.5H7A1.5 1.5 0 0 1 5.5 19V5A1.5 1.5 0 0 1 7 3.5z"/><path d="M13.5 3.5V8.5h5"/><path d="M9 12.5h6M9 16h4"/>"#);
