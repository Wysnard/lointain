//! Native floating Link Preview and standalone lightweight external-URL window.
//!
//! Two distinct entry points share the same restrained header (`host` + `Open in tab` + `×`) and
//! live ephemeral CEF preview plumbing:
//! 1. **In-app Link Preview** (`LinkPreview`): rounded floating panel over a subtle scrim above
//!    the originating content area. Opened automatically for outbound cross-site web clicks from
//!    pinned tabs, via Shift+click on any web link in any tab, or via `"Preview link"` in the
//!    native link context menu. Never enters the sidebar, session, or recents until promoted.
//! 2. **Lightweight External Window** (`QuickPreview`): separate standalone browser window for
//!    HTTP(S) links opened from other macOS apps via system Open URL (`GURL` /
//!    `application:openURLs:`), warm or cold start. Always uses the normal (non-private) profile
//!    and Air chrome so external links stay isolated from Private Night windows.

use crate::look::Text;
use lointain_core::link_preview::display_host;
use lointain_core::{SpaceId, TabId};
use lointain_engine::PageKey;
use lointain_ui::button::{Button, IconButton};
use rune::{Color, Cursor, Cx, El, Key, KeyEvent, Tx, col, el, icon, row, text};

use crate::icons;
use crate::look::{Edges, Look, color};
use crate::state::State;

/// Compact header height matching the approved prototype (`44px`).
pub const HEADER_H: f32 = 44.0;
/// Floating panel corner radius (`16px`).
pub const CARD_RADIUS: f32 = 16.0;
/// Scrim inset around the floating card on desktop viewports (`18px`).
pub const PAD_DESKTOP: f32 = 18.0;
/// Scrim inset around the floating card on compact viewports (`<= 680px`).
pub const PAD_COMPACT: f32 = 8.0;
/// Maximum floating card width on desktop (`520px`, matching prototype `510px` with breathing room).
pub const MAX_CARD_W: f32 = 520.0;
/// Default standalone lightweight external window dimensions.
pub const QUICK_DEFAULT_W: f64 = 560.0;
pub const QUICK_DEFAULT_H: f64 = 680.0;

/// Optional preview page mockup shown in headless scenes where no live CEF viewport exists.
#[derive(Clone, Debug)]
pub struct DemoPreviewContent {
    pub kicker: String,
    pub heading: String,
    pub meta: String,
    pub paragraphs: Vec<String>,
}

/// Active in-app floating Link Preview state.
#[derive(Clone, Debug)]
pub struct LinkPreview {
    /// Ephemeral engine key ([`lointain_engine::PageKey::Preview`]), never present in `Browser.tabs`.
    pub key: PageKey,
    /// Originating tab (if any) to restore focus to on dismiss.
    pub source_tab: Option<TabId>,
    /// Originating space so `Open in tab` promotes into the exact right space.
    pub source_space: SpaceId,
    /// True when opened from a private tab: uses the private RequestContext and Private Night UI.
    pub private: bool,
    /// The cookie jar of the space it opened from (unused when private). It becomes a tab only
    /// in a space with the same jar; anywhere else its address opens afresh.
    pub jar: u64,
    /// Current destination URL (updated live as the user navigates inside the preview).
    pub url: String,
    /// Current destination page title (updated live for seamless promotion).
    pub title: String,
    pub loading: bool,
    pub secure: bool,
    pub failed: bool,
    /// Optional content rendered in headless scenes (`s.bar_inline`) with no live CEF.
    pub demo: Option<DemoPreviewContent>,
}

/// Active standalone lightweight window for external macOS HTTP(S) Open URL events.
#[derive(Clone, Debug)]
pub struct QuickPreview {
    /// Ephemeral engine key ([`lointain_engine::PageKey::Preview`]), always created in a normal space's jar:
    /// the one of the space it would become a tab in.
    pub key: PageKey,
    /// That cookie jar (see [`LinkPreview::jar`]).
    pub jar: u64,
    /// Current destination URL (updated live as the user navigates inside the window).
    pub url: String,
    /// Current destination page title.
    pub title: String,
    pub loading: bool,
    pub secure: bool,
    pub failed: bool,
    /// Top-left screen frame `[x, y, w, h]` of the lightweight window.
    pub frame: [f64; 4],
    /// Optional content rendered in headless scenes (`s.bar_inline`) with no live CEF.
    pub demo: Option<DemoPreviewContent>,
}

/// Mutable view over the shared page-state fields of an active ephemeral preview
/// (`LinkPreview` inside the main window, or `QuickPreview` in its own lightweight window).
pub(crate) struct PreviewPageMut<'a> {
    pub url: &'a mut String,
    pub title: &'a mut String,
    pub loading: &'a mut bool,
    pub secure: &'a mut bool,
    pub failed: &'a mut bool,
}

impl LinkPreview {
    pub fn host_label(&self) -> String {
        display_host(&self.url)
    }

    pub(crate) fn page_mut(&mut self) -> PreviewPageMut<'_> {
        PreviewPageMut {
            url: &mut self.url,
            title: &mut self.title,
            loading: &mut self.loading,
            secure: &mut self.secure,
            failed: &mut self.failed,
        }
    }
}

impl QuickPreview {
    pub fn host_label(&self) -> String {
        display_host(&self.url)
    }

    pub(crate) fn page_mut(&mut self) -> PreviewPageMut<'_> {
        PreviewPageMut {
            url: &mut self.url,
            title: &mut self.title,
            loading: &mut self.loading,
            secure: &mut self.secure,
            failed: &mut self.failed,
        }
    }
}

/// Content area covered by the in-app Link Preview scrim (`[x, y, w, h]` in main-window coords).
pub fn overlay_area(s: &State) -> [f64; 4] {
    if let Some([x, y, w, h]) = s.slot {
        [x as f64, y as f64, w as f64, h as f64]
    } else {
        [0.0, 0.0, crate::WINDOW.0 as f64, crate::WINDOW.1 as f64]
    }
}

/// Floating card rect `[x, y, w, h]` inside `area` (same coordinate space as `area`).
pub fn card_rect(area: [f64; 4], window_w: f64) -> [f64; 4] {
    let [ax, ay, aw, ah] = area;
    let compact = window_w <= 680.0;
    let pad = if compact { PAD_COMPACT as f64 } else { PAD_DESKTOP as f64 };
    let avail_w = (aw - pad * 2.0).max(220.0);
    let avail_h = (ah - pad * 2.0).max(180.0);
    let w = avail_w.min(MAX_CARD_W as f64).min(aw);
    let h = (avail_h * 0.94).clamp(180.0_f64.min(avail_h), avail_h);
    let x = ax + ((aw - w) * 0.5).max(0.0);
    let y = ay + ((ah - h) * 0.5).max(0.0);
    [x, y, w, h]
}

/// Live CEF viewport rect relative to the in-app overlay window (`area` origin at `(0, 0)`).
pub fn cef_rect_in_overlay(area: [f64; 4], window_w: f64) -> [f64; 4] {
    let [ax, ay, _, _] = area;
    let [cx, cy, cw, ch] = card_rect(area, window_w);
    let inset = 1.0;
    [
        (cx - ax + inset).max(0.0),
        (cy - ay + HEADER_H as f64).max(0.0),
        (cw - inset * 2.0).max(1.0),
        (ch - HEADER_H as f64 - inset).max(1.0),
    ]
}

/// Live CEF viewport rect relative to the standalone lightweight external window.
pub fn quick_cef_rect(frame: [f64; 4]) -> [f64; 4] {
    let w = frame[2].max(320.0);
    let h = frame[3].max(240.0);
    [1.0, HEADER_H as f64, (w - 2.0).max(1.0), (h - HEADER_H as f64 - 1.0).max(1.0)]
}

/// Computes an initial screen frame for the standalone lightweight external window, centered on
/// the primary screen (or slightly offset beside the main window).
pub fn default_quick_frame(screens: &[[f64; 4]], main_frame: Option<[f64; 4]>) -> [f64; 4] {
    if let Some(&[sx, sy, sw, sh]) = screens.first() {
        let w = QUICK_DEFAULT_W.min((sw - 40.0).max(360.0));
        let h = QUICK_DEFAULT_H.min((sh - 60.0).max(360.0));
        let x = sx + ((sw - w) * 0.5).max(0.0);
        let y = sy + ((sh - h) * 0.45).max(0.0);
        return [x, y, w, h];
    }
    if let Some([mx, my, mw, mh]) = main_frame {
        let w = QUICK_DEFAULT_W.min((mw - 40.0).max(360.0));
        let h = QUICK_DEFAULT_H.min((mh - 40.0).max(360.0));
        let x = mx + ((mw - w) * 0.5).max(0.0);
        let y = my + ((mh - h) * 0.5).max(0.0);
        return [x, y, w, h];
    }
    [220.0, 110.0, QUICK_DEFAULT_W, QUICK_DEFAULT_H]
}

struct Palette {
    scrim: Color,
    card_bg: Color,
    header_bg: Color,
    border: Color,
    border_w: f32,
    header_line: Color,
    ink: Color,
    muted: Color,
    accent: Color,
    divider: Color,
    shadow: Option<(f32, f32, Color)>,
}

fn palette(s: &State, l: &Look, private: bool) -> Palette {
    if private {
        let night = crate::private::night(&s.theme);
        let l = Look::new(&night, night.space_color(0));
        Palette {
            scrim: l.scrim,
            card_bg: l.background,
            header_bg: l.card,
            border: l.tint_edge(l.private),
            border_w: 1.5,
            header_line: l.border,
            ink: l.foreground,
            muted: l.muted_foreground,
            accent: l.primary,
            divider: l.border,
            shadow: l.shadow_dialog,
        }
    } else {
        Palette {
            scrim: l.scrim,
            card_bg: l.sheet,
            header_bg: l.card,
            border: l.border_float.1,
            border_w: 1.0,
            header_line: l.border,
            ink: l.foreground,
            muted: l.muted_foreground,
            accent: l.foreground,
            divider: l.border,
            shadow: l.shadow_dialog,
        }
    }
}

/// Restrained compact header shared by both in-app Link Preview and the standalone lightweight
/// external window: host icon + destination host, `Open in tab` button, hairline, and `×` close.
fn preview_header(
    l: &Look,
    p: &Palette,
    host: &str,
    private: bool,
    compact: bool,
    draggable: bool,
    on_promote: impl Fn(&mut State, &mut Tx) + 'static,
    on_close: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let lead_icon = if private { &icons::MASK } else { &icons::PREVIEW_PAGE };
    let lead_color = if private { p.accent } else { p.muted };
    let host_style = l.font(if compact { Text::Note } else { Text::Detail }, 500.0);

    let mut host_group = row()
        .grow(1.0)
        .min_w(0.0)
        .h(HEADER_H)
        .center_y()
        .gap(7.0)
        .child(icon(lead_icon, 15.0).color(lead_color).shrink_by(0.0))
        .child(
            text(host.to_string())
                .key("link-preview-host")
                .font(host_style)
                .color(p.ink)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    if draggable {
        host_group = host_group.window_drag();
    }

    let open_btn = Button::new(l, "Open in tab").small().quiet().icon(&icons::OPEN_IN_TAB).press(on_promote).key("link-preview-open-in-tab");

    let divider = el().w(1.0).h(l.tall(18.0)).fill(p.divider).mx(2.0).shrink_by(0.0);

    let close_btn = IconButton::new(l, &icons::CLOSE, "Close preview").press(on_close).key("link-preview-close");

    col()
        .w_full()
        .shrink_by(0.0)
        .child(
            row()
                .key("link-preview-header")
                .w_full()
                .h(HEADER_H - 1.0)
                .px(10.0)
                .gap(if compact { 2.0 } else { 4.0 })
                .center_y()
                .fill(p.header_bg)
                .child(host_group)
                .child(open_btn)
                .child(divider)
                .child(close_btn),
        )
        .child(el().w_full().h(1.0).fill(p.header_line))
}

/// Optional demo preview body shown only in headless scenes where no live CEF viewport exists.
fn demo_body(l: &Look, p: &Palette, demo: &DemoPreviewContent, private: bool) -> El {
    let mut body = col()
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .fill(p.card_bg)
        .px(24.0)
        .py(20.0)
        .gap(12.0);

    // The page of a site that has a dark look of its own, as a dark Lointain asks for.
    let night = private || l.deep;
    let hero_bg = if private { color("#241F38") } else if night { color("#24332D") } else { color("#DFE8E4") };
    let hero_accent = if private { l.tint_lit(p.accent) } else if night { color("#A9CDBF26") } else { color("#415F5426") };
    body = body.child(
        col()
            .w_full()
            .h(108.0)
            .radius(8.0)
            .fill(hero_bg)
            .edge((1.0, hero_accent))
            .px(14.0)
            .py(14.0)
            .child(el().grow(1.0))
            .child(
                text(demo.kicker.clone())
                    .font(l.fixed(10.0, 650.0).tracking(1.4))
                    .color(if private { p.accent } else if night { color("#A9CDBF") } else { color("#37564B") }),
            ),
    );

    body = body.child(
        text(demo.heading.clone())
            .font(l.fixed(24.0, 500.0).tracking(-0.5))
            .color(p.ink)
            .wrap(),
    );
    if !demo.meta.is_empty() {
        body = body.child(
            text(demo.meta.clone())
                .font(l.fixed(12.0, 500.0))
                .color(p.muted)
                .wrap(),
        );
    }
    for para in &demo.paragraphs {
        body = body.child(
            text(para.clone())
                .font(l.fixed(13.5, 420.0))
                .color(if night { p.muted } else { color("#52615A") })
                .wrap(),
        );
    }
    body
}

/// Floating card + scrim rendered inside the live in-app overlay window (`overlay::PREVIEW_KEY`).
pub fn overlay_view(s: &State, cx: &mut Cx<State>) -> El {
    crate::motion::still(cx);
    let Some(preview) = &s.link_preview else {
        return el().w_full().h_full();
    };
    let (vw, _) = cx.window_size();
    let area = overlay_area(s);
    render_in_app(s, preview, area, vw as f64, false)
}

/// Inline rendering of the in-app Link Preview inside the page card for headless scenes
/// (`s.bar_inline == true`) so `--snap` and `App::headless_runtime` exercise the exact same UI.
pub fn inline_view(s: &State, area: [f64; 4], window_w: f64) -> Option<El> {
    if !s.bar_inline {
        return None;
    }
    let preview = s.link_preview.as_ref()?;
    Some(render_in_app(s, preview, area, window_w, true))
}

fn render_in_app(s: &State, preview: &LinkPreview, area: [f64; 4], window_w: f64, inline_body: bool) -> El {
    let l = if preview.private {
        let night = crate::private::night(&s.theme);
        Look::new(&night, night.space_color(0))
    } else {
        crate::view::look(s)
    };
    let p = palette(s, &l, preview.private);
    let compact = window_w <= 680.0;
    let [_, _, cw, ch] = card_rect(area, window_w);
    let host = preview.host_label();

    let header = preview_header(
        &l,
        &p,
        &host,
        preview.private,
        compact,
        false,
        |s, tx| {
            s.promote_link_preview(tx);
        },
        |s, tx| {
            s.dismiss_link_preview(tx);
        },
    );

    let body = if inline_body && let Some(demo) = &preview.demo {
        demo_body(&l, &p, demo, preview.private)
    } else {
        el().grow(1.0).w_full().min_h(0.0).fill(p.card_bg)
    };

    let card = col()
        .key("link-preview-card")
        .role("dialog")
        .label("Link preview")
        .size(cw as f32, ch as f32)
        .radius(CARD_RADIUS)
        .clip_rounded(CARD_RADIUS)
        .fill(p.card_bg)
        .edge((p.border_w, p.border))
        .shade(p.shadow)
        // Absorb clicks on the card so they don't dismiss via the scrim behind it.
        .on_press(|_: &mut State| {})
        .child(header)
        .child(body);

    el()
        .key("link-preview-scrim")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .fill(p.scrim)
        .center()
        .cursor(Cursor::Default)
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.dismiss_link_preview(tx);
        })
        .child(card)
}

/// Standalone lightweight browser window view for external macOS HTTP(S) Open URLs
/// (`overlay::QUICK_WINDOW_KEY`). Always Air light look, isolated from Private Night.
pub fn quick_window_view(s: &State, cx: &mut Cx<State>) -> El {
    crate::motion::still(cx);
    let Some(quick) = &s.quick_preview else {
        return el().w_full().h_full();
    };
    let (vw, _) = cx.window_size();
    let l = Look::new(&s.theme, s.theme.space_color(lointain_core::theme::DEFAULT_SPACE_HUE));
    let p = palette(s, &l, false);
    let compact = (vw as f64) <= 520.0;
    let host = quick.host_label();

    let header = preview_header(
        &l,
        &p,
        &host,
        false,
        compact,
        true,
        |s, tx| {
            s.promote_quick_preview(tx);
        },
        |s, tx| {
            s.dismiss_quick_preview(tx);
        },
    );

    let body = if s.bar_inline && let Some(demo) = &quick.demo {
        demo_body(&l, &p, demo, false)
    } else {
        el().grow(1.0).w_full().min_h(0.0).fill(p.card_bg)
    };

    col()
        .key("quick-preview-window")
        .role("dialog")
        .label("Quick browser window")
        .w_full()
        .h_full()
        .radius(CARD_RADIUS)
        .clip_rounded(CARD_RADIUS)
        .fill(p.card_bg)
        .edge((p.border_w, p.border))
        .child(header)
        .child(body)
}

/// Key handler for the in-app Link Preview overlay window.
pub fn on_overlay_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.link_preview.is_none() {
        return false;
    }
    if ev.key == Key::Escape || (ev.mods.cmd && matches!(ev.key, Key::Command('w'))) {
        s.dismiss_link_preview(tx);
        return true;
    }
    false
}

/// Key handler for the standalone lightweight external window.
pub fn on_quick_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.quick_preview.is_none() {
        return false;
    }
    if ev.key == Key::Escape || (ev.mods.cmd && matches!(ev.key, Key::Command('w'))) {
        s.dismiss_quick_preview(tx);
        return true;
    }
    false
}
