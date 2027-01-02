//! Lointain's icons: 24-unit strokes, round caps, 1.7 weight, tinted with `.color()`.
//!
//! Includes chrome glyphs, brand silhouettes (browsers, search engines, reference sites, AI
//! providers), and semantic action icons so controls stay minimalist and immediately legible
//! in both Air (light) and Private Night (dark).

use std::sync::OnceLock;

use lointain_core::agent_row::Provider;
use lointain_core::commands::Action;
use lointain_core::import::BrowserKind;
use rune::{El, Icon, Pixels, el};

use crate::ai::AiProvider;
use crate::look::Look;

// The glyphs (and `for_kind`) live in `lointain_ui::icons`, shared with the site.
pub use lointain_ui::icons::*;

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
        other @ png::ColorType::Indexed => panic!("unsupported embedded PNG color type: {other:?}"),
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
brand_png!(px_search, "../assets/icons/search.png");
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
brand_png!(px_claude, "../assets/icons/claude.png");
brand_png!(px_bitwarden, "../assets/icons/bitwarden.png");
brand_png!(px_1password, "../assets/icons/1password.png");

/// OpenAI's mark as Codex wears it: the knot alone, cut out of the white tile `openai.png` has it
/// on, black in the light and white in the dark. On its tile it is half as big and a white square
/// in the dark, at the 12 to 28 pt an agent's mark is drawn at.
fn px_codex(dark: bool) -> &'static Pixels {
    static CELLS: [OnceLock<Pixels>; 2] = [OnceLock::new(), OnceLock::new()];
    CELLS[usize::from(dark)].get_or_init(|| {
        let mut r = png::Decoder::new(std::io::Cursor::new(include_bytes!("../assets/icons/openai.png"))).read_info().expect("embedded icon PNG header");
        let mut buf = vec![0; r.output_buffer_size().expect("embedded icon PNG size")];
        let info = r.next_frame(&mut buf).expect("embedded icon PNG frame");
        assert_eq!(info.color_type, png::ColorType::Rgba, "openai.png");
        let (w, h) = (info.width as usize, info.height as usize);
        // How much of the knot covers a pixel: black and there.
        let cover = |x: usize, y: usize| {
            let p = &buf[(y * w + x) * 4..][..4];
            (255 - u32::from(p[0])) * u32::from(p[3]) / 255
        };
        // The square around it, with a pixel to spare.
        let inked = (0..w * h).filter(|i| cover(i % w, i / w) > 40).map(|i| (i % w, i / w));
        let (x0, y0, x1, y1) = inked.fold((w, h, 0, 0), |(a, b, c, d), (x, y)| (a.min(x), b.min(y), c.max(x), d.max(y)));
        let side = ((x1 - x0).max(y1 - y0) + 3).min(w.min(h));
        let from = |lo: usize, hi: usize, max: usize| ((lo + hi + 1).saturating_sub(side) / 2).min(max - side);
        let (left, top) = (from(x0, x1, w), from(y0, y1, h));
        let ink = if dark { 255 } else { 0 };
        let rgba = (0..side * side).flat_map(|i| {
            let a = cover(left + i % side, top + i / side) as u8;
            let c = (u32::from(a) * ink / 255) as u8;
            [c, c, c, a]
        });
        let out = Pixels::new();
        out.set(side as u32, side as u32, rgba.collect());
        out
    })
}

/// Renders an official full-colour brand icon at `size` pt with rounded corners.
pub fn brand_el(px: &'static Pixels, size: f32, radius: f32) -> El {
    el().size(size, size).radius(radius).pixels(px)
}

/// An agent's own mark at `size` pt, by the name it runs under; the spark for one Lointain does not
/// know. The mark stands in for the name, which only a screen reader says.
pub fn agent_el(l: &Look, name: &str, size: f32) -> El {
    let px = match lointain_core::agent_row::provider(name) {
        Some(Provider::Claude) => px_claude(),
        Some(Provider::Codex) => px_codex(l.dark),
        None => return lointain_ui::agent_pill::spark(l, size).label(format!("Agent: {name}")),
    };
    brand_el(px, size, size * 0.2).shrink_by(0.0).label(format!("Agent: {name}"))
}

/// OpenAI's mark at `size` pt, on a button that leads to ChatGPT.
pub fn chatgpt_el(l: &Look, size: f32) -> El {
    brand_el(px_codex(l.dark), size, 0.0).shrink_by(0.0)
}

/// Official full-colour browser icon for migration and default-browser steps.
pub fn browser_pixels(kind: BrowserKind) -> &'static Pixels {
    match kind {
        BrowserKind::Chrome => px_chrome(),
        BrowserKind::Arc => px_arc(),
        BrowserKind::Safari => px_safari(),
        BrowserKind::Brave => px_brave(),
        BrowserKind::Firefox => px_firefox(),
        BrowserKind::Search => px_search(),
    }
}

/// Best-effort official browser icon from a macOS application name (e.g. `"Safari"`).
pub fn browser_name_pixels(name: &str) -> Option<&'static Pixels> {
    let lower = name.trim().to_ascii_lowercase();
    if lower.contains("chrome") {
        Some(px_chrome())
    } else if lower == "search" || lower == "search.app" || lower.contains("search browser") || lower.contains("searchbrowser") {
        Some(px_search())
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
        Action::ArchiveSpace | Action::LetGoFolder => &ARCHIVE,
        Action::Shelf => &SHELF,
        Action::SignOutSpace | Action::ForgetUnusedLogins => &COOKIE,
        Action::NextSpace | Action::PrevSpace => &SPACE,
        Action::ToggleSidebar | Action::FocusSidebar => &SIDEBAR,
        Action::Appearance => &PALETTE,
        Action::Settings | Action::ChromiumSettings => &SETTINGS,
        Action::SavedPasswords => &LOCK,
        Action::Welcome => &SPARK,
        Action::NewTab => &PLUS,
        Action::CloseTab => &CLOSE,
        Action::MuteTab => &VOLUME_MUTED,
        Action::PinTab => &PIN,
        Action::KeepTab => &BOOKMARK,
        Action::ReleaseTab => &BOOKMARK_FILLED,
        Action::ReturnToOriginal => &RETURN_ORIGIN,
        Action::UpdateSavedUrl => &PENCIL,
        Action::NewKeptFolder | Action::NewRegularFolder => &FOLDER_PLUS,
        Action::KeepFolder => &BOOKMARK,
        Action::ReleaseFolder => &STACK,
        Action::CloseFolderTabs => &CLOSE,
        Action::SplitInFolder => &SPLIT,
        Action::DuplicateFolder => &COPY,
        Action::SearchInFolder => &SEARCH,
        Action::FolderColour => &PALETTE,
        Action::MoveTabUp => &ARROW_UP,
        Action::MoveTabDown => &ARROW_DOWN,
        Action::Reload => &RELOAD,
        Action::Back => &BACK,
        Action::Forward => &FORWARD,
        Action::CopyUrl => &COPY,
        Action::FindInPage => &SEARCH,
        Action::Shortcuts => &KEYBOARD,
        Action::ImportBookmarks => &BOOKMARK,
        Action::OpenConfig => &FOLDER,
        Action::LoadExtension | Action::Extensions | Action::ExtensionDeveloperMode => &PUZZLE,
        Action::ExtensionShortcuts => &KEYBOARD,
        Action::History => &HISTORY,
        Action::ClearHistory => &TRASH,
        Action::Downloads => &DOWNLOAD,
        Action::ZoomIn => &ZOOM_IN,
        Action::ZoomOut => &ZOOM_OUT,
        Action::ZoomReset => &ZOOM_RESET,
        Action::Print => &PRINT,
        Action::DevTools => &TERMINAL,
        Action::SplitWith | Action::NewTabInSplit | Action::FocusOtherSplit => &SPLIT,
        Action::Unsplit => &SPLIT_SEPARATE,
        Action::FlipSplit => &SPLIT_STACK,
        Action::SwapSplit => &SWAP,
        Action::SleepOthers => &MOON,
        Action::DismissToast => &CLOSE,
        Action::ToastAction => &RETURN,
        Action::CheckForUpdates => &DOWNLOAD,
        Action::Feedback => &PENCIL,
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
        assert_valid_svg(&SHELF, "shelf");
        assert_valid_svg(&VOLUME_HIGH, "volume-high");
        assert_valid_svg(&VOLUME_MUTED, "volume-muted");
        assert_valid_svg(&RECOVERY_UNAVAILABLE, "recovery-unavailable");
        assert_valid_svg(&RECOVERY_OFFLINE, "recovery-offline");
        assert_valid_svg(&RECOVERY_CRASHED, "recovery-crashed");
        assert_valid_svg(&PAUSE, "pause");
        assert_valid_svg(&PLAY, "play");
        // Official full-colour embedded PNG favicons decode cleanly for every browser, preset, site, and AI.
        for kind in BrowserKind::ALL {
            let expected = browser_pixels(kind);
            let got = browser_name_pixels(kind.name()).expect("missing browser_name_pixels");
            assert!(std::ptr::eq(got, expected), "browser_name_pixels({}) returned wrong browser icon", kind.name());
        }
        assert!(std::ptr::eq(browser_name_pixels("Search").unwrap(), browser_pixels(BrowserKind::Search)), "\"Search\" must match Search Browser, not Arc");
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
