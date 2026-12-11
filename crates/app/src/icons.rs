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

// ---- Core chrome & navigation -------------------------------------------------------------------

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
stroke!(FOLDER, "folder", r#"<path d="M4 7.5A2.5 2.5 0 0 1 6.5 5h3.2l2 2.2h5.8A2.5 2.5 0 0 1 20 9.7v6.8a2.5 2.5 0 0 1-2.5 2.5h-11A2.5 2.5 0 0 1 4 16.5z"/>"#);
stroke!(RETURN, "return", r#"<path d="M19 6v4.5a3 3 0 0 1-3 3H6"/><path d="M9.5 9.5L5.5 13.5l4 4"/>"#);
stroke!(ARROW_UP_RIGHT, "open", r#"<path d="M8 16L16.5 7.5M9 7.5h7.5V15"/>"#);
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

// ---- Browser brand silhouettes ------------------------------------------------------------------

stroke!(CHROME, "browser-chrome", r#"<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="3.3"/><path d="M12 8.7h8.2"/><path d="M9.1 13.6L5 6.6"/><path d="M14.9 13.6L10.8 20.4"/>"#);
stroke!(ARC, "browser-arc", r#"<path d="M5.5 19.5C6.8 11.8 9.2 5 12 5s5.2 6.8 6.5 14.5"/><path d="M8.8 19.5c.7-4.5 1.8-8.2 3.2-8.2s2.5 3.7 3.2 8.2"/><path d="M6.8 15c3.2-1.5 7.2-1.5 10.4 0"/>"#);
stroke!(SAFARI, "browser-safari", r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 3.5v1.3M12 19.2v1.3M3.5 12h1.3M19.2 12h1.3"/><path d="M16.3 7.7l-2.6 6-6 2.6 2.6-6z"/><path d="M16.3 7.7l-2.6 6-3.4-3.4z" fill="currentColor" stroke="none"/>"#);
stroke!(BRAVE, "browser-brave", r#"<path d="M12 3.5l6.5 2.4-1.1 3.8 1.1 2.2-2.2 5.3L12 20.5l-4.3-3.3-2.2-5.3 1.1-2.2L5.5 5.9z"/><path d="M8.5 9.8l3.5 1.6 3.5-1.6"/><path d="M12 11.4v4.6M10.1 14.4L12 16l1.9-1.6"/>"#);
stroke!(FIREFOX, "browser-firefox", r#"<path d="M19.2 9.4A8.2 8.2 0 1 1 8.8 4.4c-1.4 1.4-2 3.4-1.4 5.2.5 1.5 1.9 2.6 3.6 2.8 1.9.2 3.4-.9 4-2.5"/><path d="M7.5 5.6L9 3.6l1.5 2.4 2.4-.7-1 2.5"/><path d="M14.5 14.2c1.6-.6 2.8-1.9 3.2-3.6"/>"#);

// ---- Search engines & reference sites -----------------------------------------------------------

stroke!(WIKIPEDIA, "site-wikipedia", r#"<path d="M3.2 6.5h3.2M10.4 6.5h3.2M17.6 6.5h3.2"/><path d="M4.8 6.5l4.2 11.2 3.6-9.2"/><path d="M11.6 6.5l4.2 11.2 3.4-11.2"/>"#);
stroke!(GITHUB, "site-github", r#"<path d="M9.5 19.5c-3.5 1.1-3.5-1.8-5-2.2"/><path d="M15 20.5v-3.1a2.7 2.7 0 0 0-.8-2.1c2.6-.3 5.3-1.3 5.3-5.8a4.5 4.5 0 0 0-1.2-3.1 4.2 4.2 0 0 0-.1-3.1s-1-.3-3.2 1.2a11 11 0 0 0-6 0C6.8 3.1 5.8 3.4 5.8 3.4a4.2 4.2 0 0 0-.1 3.1 4.5 4.5 0 0 0-1.2 3.1c0 4.5 2.7 5.5 5.3 5.8a2.7 2.7 0 0 0-.8 2.1v3.1"/>"#);
stroke!(GOOGLE, "site-google", r#"<path d="M19.5 12.2H12"/><path d="M18.4 7.6A7.8 7.8 0 1 0 19.5 12.2"/>"#);
stroke!(DUCKDUCKGO, "site-duckduckgo", r#"<path d="M6 19.5c.3-2.6 1.5-4.3 2.2-5.4-.9-1.2-1.4-2.8-1.4-4.5 0-3.2 2.4-5.6 5.4-5.6 2.5 0 4.5 1.7 4.9 4.2"/><path d="M16.5 9.2c2.2 0 4.4.8 4.5 2.1.1 1.4-2.1 2.3-4.8 2.1"/><circle cx="13.2" cy="8.2" r="1.1" fill="currentColor" stroke="none"/><path d="M13.5 13.6c.4 2.1 1.2 4 1.8 5.9"/>"#);
stroke!(KAGI, "site-kagi", r#"<path d="M7.5 4.5v15"/><path d="M17 4.5L9.2 12 17 19.5"/><circle cx="17.5" cy="12" r="1.4" fill="currentColor" stroke="none"/>"#);
stroke!(PERPLEXITY, "site-perplexity", r#"<path d="M12 3.5v17"/><path d="M5.5 7.5L12 12l6.5-4.5"/><path d="M5.5 16.5L12 12l6.5 4.5"/><path d="M5.5 7.5v9M18.5 7.5v9"/><path d="M8 5l4 3 4-3"/>"#);
stroke!(STARTPAGE, "site-startpage", r#"<path d="M16.5 6.8a5 5 0 0 0-8.2 1.6c-.7 2 1 3.3 3.7 3.8s4.4 1.8 3.7 3.8a5 5 0 0 1-8.2 1.6"/><path d="M18.5 4.5l.6 1.6 1.6.6-1.6.6-.6 1.6-.6-1.6-1.6-.6 1.6-.6z" fill="currentColor" stroke="none"/>"#);

// ---- AI provider silhouettes --------------------------------------------------------------------

stroke!(OPENROUTER, "ai-openrouter", r#"<circle cx="5.5" cy="12" r="2"/><circle cx="18.5" cy="6.5" r="2"/><circle cx="18.5" cy="17.5" r="2"/><path d="M7.5 12h3.5l5.5-5.5M11 12l5.5 5.5"/>"#);
stroke!(OPENAI, "ai-openai", r#"<path d="M12 8.2L15.3 10.1v3.8L12 15.8 8.7 13.9v-3.8z"/><path d="M12 8.2V4.5a3 3 0 0 1 5.1 1.5L15.3 10.1"/><path d="M15.3 10.1l3.2-1.9a3 3 0 0 1 1.5 5.2l-4.7 0.5"/><path d="M15.3 13.9l1.8 3.2a3 3 0 0 1-5.1 2.4V15.8"/><path d="M12 15.8l-3.3 1.9a3 3 0 0 1-3.6-4.1l3.6-1.5"/><path d="M8.7 13.9l-3.2-1.9a3 3 0 0 1 1.5-5.2l3.6 1.5"/><path d="M8.7 10.1L6.9 6.9A3 3 0 0 1 12 4.5"/>"#);
stroke!(OLLAMA, "ai-ollama", r#"<path d="M8.5 10.5V5.2a1.5 1.5 0 0 1 3 0v3.3h1V5.2a1.5 1.5 0 0 1 3 0v5.3"/><path d="M7 10.5h10a2.5 2.5 0 0 1 2.5 2.5v2.2a4.8 4.8 0 0 1-4.8 4.8H9.3a4.8 4.8 0 0 1-4.8-4.8V13A2.5 2.5 0 0 1 7 10.5z"/><circle cx="9.8" cy="14" r=".9" fill="currentColor" stroke="none"/><circle cx="14.2" cy="14" r=".9" fill="currentColor" stroke="none"/><path d="M10.5 17c.9.6 2.1.6 3 0"/>"#);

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

/// Brand silhouette for each supported migration browser.
pub fn for_browser(kind: BrowserKind) -> &'static Icon {
    match kind {
        BrowserKind::Chrome => &CHROME,
        BrowserKind::Arc => &ARC,
        BrowserKind::Safari => &SAFARI,
        BrowserKind::Brave => &BRAVE,
        BrowserKind::Firefox => &FIREFOX,
    }
}

/// Best-effort browser icon from a macOS application name (e.g. `"Safari"`, `"Google Chrome"`).
pub fn for_browser_name(name: &str) -> Option<&'static Icon> {
    let lower = name.to_ascii_lowercase();
    if lower.contains("chrome") {
        Some(&CHROME)
    } else if lower.contains("arc") {
        Some(&ARC)
    } else if lower.contains("safari") {
        Some(&SAFARI)
    } else if lower.contains("brave") {
        Some(&BRAVE)
    } else if lower.contains("firefox") {
        Some(&FIREFOX)
    } else {
        None
    }
}

/// Brand silhouette for a known search engine or reference site name.
pub fn for_site(name: &str) -> Option<&'static Icon> {
    let lower = name.trim().to_ascii_lowercase();
    match lower.as_str() {
        "wikipedia" | "wiki" => Some(&WIKIPEDIA),
        "github" | "gh" => Some(&GITHUB),
        "google" => Some(&GOOGLE),
        "duckduckgo" | "ddg" => Some(&DUCKDUCKGO),
        "kagi" => Some(&KAGI),
        "brave" | "brave search" => Some(&BRAVE),
        "perplexity" => Some(&PERPLEXITY),
        "startpage" => Some(&STARTPAGE),
        _ => None,
    }
}

/// Brand silhouette for a known host (e.g. `"en.wikipedia.org"`, `"github.com"`), used as a crisp
/// vector fallback in the sidebar before a page's raster favicon arrives.
pub fn for_host(host: &str) -> Option<&'static Icon> {
    let h = host.trim().to_ascii_lowercase();
    if h == "wikipedia.org" || h.ends_with(".wikipedia.org") {
        Some(&WIKIPEDIA)
    } else if h == "github.com" || h.ends_with(".github.com") {
        Some(&GITHUB)
    } else if h == "google.com" || h.ends_with(".google.com") {
        Some(&GOOGLE)
    } else if h == "duckduckgo.com" || h.ends_with(".duckduckgo.com") {
        Some(&DUCKDUCKGO)
    } else if h == "kagi.com" || h.ends_with(".kagi.com") {
        Some(&KAGI)
    } else if h == "search.brave.com" || h == "brave.com" {
        Some(&BRAVE)
    } else if h == "perplexity.ai" || h.ends_with(".perplexity.ai") {
        Some(&PERPLEXITY)
    } else if h == "startpage.com" || h.ends_with(".startpage.com") {
        Some(&STARTPAGE)
    } else {
        None
    }
}

/// Brand silhouette for an AI provider in onboarding and settings.
pub fn for_ai(provider: AiProvider) -> &'static Icon {
    match provider {
        AiProvider::OpenRouter => &OPENROUTER,
        AiProvider::ChatGpt => &OPENAI,
        AiProvider::Ollama => &OLLAMA,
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
        Action::NewPrivate | Action::EndPrivate => &MASK,
        Action::DeleteSpace => &TRASH,
        Action::NextSpace | Action::PrevSpace => &SPACE,
        Action::ToggleSidebar => &SIDEBAR,
        Action::Appearance => &PALETTE,
        Action::Settings | Action::ChromiumSettings => &SETTINGS,
        Action::Welcome => &SPARK,
        Action::CloseTab => &CLOSE,
        Action::PinTab => &PIN,
        Action::MoveTabUp => &ARROW_UP,
        Action::MoveTabDown => &ARROW_DOWN,
        Action::Reload => &RELOAD,
        Action::Back => &BACK,
        Action::Forward => &FORWARD,
        Action::CopyUrl => &COPY,
        Action::OpenConfig => &FOLDER,
        Action::LoadExtension | Action::Extensions => &PUZZLE,
        Action::History => &HISTORY,
        Action::Downloads => &DOWNLOAD,
        Action::ZoomIn => &ZOOM_IN,
        Action::ZoomOut => &ZOOM_OUT,
        Action::ZoomReset => &ZOOM_RESET,
        Action::Print => &PRINT,
        Action::DevTools => &TERMINAL,
        Action::SplitWith | Action::NewTabInSplit | Action::Unsplit => &SPLIT,
        Action::FlipSplit => &SPLIT_STACK,
        Action::SwapSplit => &SWAP,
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
        for kind in BrowserKind::ALL {
            assert_valid_svg(for_browser(kind), kind.id());
            assert!(for_browser_name(kind.name()).is_some(), "name lookup failed for {}", kind.name());
        }
        for preset in SEARCH_PRESETS {
            let ic = for_site(preset.name).unwrap_or_else(|| panic!("missing icon for search preset {}", preset.name));
            assert_valid_svg(ic, preset.name);
        }
        for site in ["DuckDuckGo", "Google", "Kagi", "Wikipedia", "GitHub"] {
            let ic = for_site(site).unwrap_or_else(|| panic!("missing icon for search target {site}"));
            assert_valid_svg(ic, site);
        }
        for ai in [AiProvider::OpenRouter, AiProvider::ChatGpt, AiProvider::Ollama] {
            assert_valid_svg(for_ai(ai), ai.id());
        }
        for action in Action::ALL {
            assert_valid_svg(for_action(action), action.id());
        }
        for scheme in ["light", "system", "dark"] {
            assert_valid_svg(for_scheme(scheme), scheme);
        }
        for side in ["left", "right"] {
            assert_valid_svg(for_sidebar_side(side), side);
        }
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
