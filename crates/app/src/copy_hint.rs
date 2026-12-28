//! Quiet, noninteractive shortcut discovery hint for copying the active page link.
//!
//! Hovering (or keyboard-focusing) the editable domain portion of the sidebar address pill for
//! 650ms shows a quiet click-through shortcut hint reflecting the live configured `page.copy_url`
//! chord (default `⇧⌘C`):
//! - When the domain leaves enough trailing room inside the address pill, `Copy` + keycaps appear
//!   inline at the trailing edge of `address-domain` with zero layout shift and no permanent button.
//! - When space is tight (long domain, zoom badge, Not secure badge, or long shortcut chord), a
//!   labeled `"Copy link"` + keycaps card sits above the address pill so the Space name and Private
//!   banner below the address remain visible (falling back below in peeking mode where the card
//!   clips at `y = 0`).
//!
//! The automatic hint retires permanently (for normal browsing) ONLY when the user invokes the
//! actual keyboard shortcut to copy a valid current URL (from either the Rune window or a focused
//! CEF page), never on right-click menu or command bar actions, invalid URLs, or mere hover.
//! Private browsing never writes persistent state and isolates any in-session learning to that
//! private session alone.

use std::cell::Cell;
use std::time::Duration;

use lointain_core::TabId;
use rune::{Color, El, Transition, Tx, row, text};

use crate::look::{Look, color};
use crate::state::State;

/// Hover / focus dwell time before showing the copy shortcut hint (`650ms`).
pub const DELAY_SECS: f64 = 0.650;
/// Top offset inside the docked `252pt` sidebar when sitting above the address pill (`y = 48`):
/// `12pt` top + `31pt` card = `43pt`, leaving a crisp `5pt` gap above the address pill.
pub const PANEL_TOP_ABOVE: f32 = 12.0;
/// Top offset inside the peeking sidebar (`8pt` top pad + `36pt` address + `5pt` gap) where the
/// card clips at `y = 0`.
pub const PANEL_TOP_PEEK: f32 = 49.0;
/// Horizontal inset inside the `252pt` sidebar (`252 - 10 - 10 = 232pt` inner width).
pub const PANEL_INSET_X: f32 = 10.0;
/// Minimum breathing gap (points) between the rendered domain text and an inline `Copy` hint.
const INLINE_MIN_GAP: f32 = 10.0;

/// Element key for the editable domain hover/focus target inside the address pill.
pub const DOMAIN_KEY: &str = "address-domain";
/// Element key for the domain text node inside `address-domain`.
pub const DOMAIN_TEXT_KEY: &str = "address-domain-text";
/// Element key for the noninteractive copy-link hint (both inline and above-address fallback).
pub const TOOLTIP_KEY: &str = "copy-hint";

/// Where the copy-link hint renders for the current address pill geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Inline at the trailing edge of `address-domain` (short domain, enough room).
    Inline,
    /// Labeled floating card above the address pill (tight space / long domain / badges).
    AboveAddress,
}

#[derive(Clone, Debug, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Pending {
        tab: TabId,
        url: String,
        since: f64,
    },
    Visible {
        tab: TabId,
        url: String,
    },
}

/// Complete copy-shortcut discovery controller stored on [`State`].
#[derive(Clone, Debug, Default)]
pub struct CopyHint {
    phase: Phase,
    /// Pointer is currently over the editable domain portion of the address pill.
    hovered: bool,
    /// Keyboard focus is currently on the editable domain portion of the address pill.
    focused: bool,
    /// Prevents immediate re-arming after Escape until pointer/focus leaves and re-enters fresh.
    suppress_rebound: bool,
    /// Retired for normal browsing (persisted via minimal local UI state marker, no URL stored).
    pub learned: bool,
    /// Retired only for the current private session (never persisted; cleared on `end_private`).
    pub learned_private: bool,
    /// Last measured available width (points) of `address-domain`.
    domain_width: Cell<f32>,
    /// Last measured rendered width (points) of `address-domain-text`.
    text_width: Cell<f32>,
    /// Tab whose `text_width` was measured, so switching tabs never reuses a stale width.
    measured_tab: Cell<Option<TabId>>,
}

impl CopyHint {
    pub fn with_learned(learned: bool) -> Self {
        Self { learned, ..Default::default() }
    }

    pub fn is_learned(&self, in_private: bool) -> bool {
        self.learned || (in_private && self.learned_private)
    }

    pub fn is_visible(&self) -> bool {
        matches!(self.phase, Phase::Visible { .. })
    }

    pub fn is_pending(&self) -> bool {
        matches!(self.phase, Phase::Pending { .. })
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    /// Cancels any pending timer and hides any visible tooltip. Returns `true` if it was visible.
    pub fn dismiss(&mut self) -> bool {
        let was_visible = self.is_visible();
        self.phase = Phase::Idle;
        was_visible
    }

    /// Records the laid-out width of `address-domain` without requesting a redraw.
    pub fn record_domain_width(&self, width: f32) {
        if width.is_finite() && width > 0.0 {
            self.domain_width.set(width);
        }
    }

    /// Records the laid-out width of `address-domain-text` for `tab` without requesting a redraw.
    pub fn record_text_width(&self, tab: Option<TabId>, width: f32) {
        if width.is_finite() && width > 0.0 {
            self.text_width.set(width);
            self.measured_tab.set(tab);
        }
    }

    /// Dismisses and clears tracked hover/focus/rebound state (used on window blur or privacy end).
    pub fn dismiss_clear_interaction(&mut self) -> bool {
        let was_visible = self.is_visible();
        self.phase = Phase::Idle;
        self.hovered = false;
        self.focused = false;
        self.suppress_rebound = false;
        was_visible
    }

    /// Dismisses on Escape and suppresses rebound while the pointer or focus remains on the domain.
    pub fn dismiss_escape(&mut self) -> bool {
        let was_visible = self.is_visible();
        self.phase = Phase::Idle;
        self.suppress_rebound = self.hovered || self.focused;
        was_visible
    }

    /// Clears private-session learning and dismisses any active hint when private browsing ends.
    pub fn on_private_ended(&mut self) {
        self.learned_private = false;
        self.dismiss_clear_interaction();
    }

    /// Directly shows the tooltip for deterministic headless tooling scenes.
    pub fn show_for_scene(&mut self, tab: TabId, url: impl Into<String>) {
        self.learned = false;
        self.learned_private = false;
        self.suppress_rebound = false;
        self.phase = Phase::Visible { tab, url: url.into() };
    }
}

/// Returns `Some(url)` when `url` is a valid, copyable page URL.
/// Rejects empty/whitespace strings, URLs containing whitespace, `about:blank`, and malformed
/// strings without a valid scheme and non-empty body.
pub fn copyable_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) || trimmed.eq_ignore_ascii_case("about:blank") {
        return None;
    }
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        let valid_scheme = !scheme.is_empty()
            && scheme.bytes().enumerate().all(|(i, b)| {
                if i == 0 {
                    b.is_ascii_alphabetic()
                } else {
                    b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')
                }
            });
        if valid_scheme && !rest.is_empty() {
            return Some(trimmed.to_string());
        }
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("about:")
        && !rest.is_empty()
    {
        return Some(trimmed.to_string());
    }
    None
}

/// Returns `(tab_id, url)` for the active tab if it has a valid, copyable URL.
pub fn active_copy_target(s: &State) -> Option<(TabId, String)> {
    let t = s.b.active_tab()?;
    let shown = s.pending.get(&t.id).filter(|_| t.loading).unwrap_or(&t.url);
    copyable_url(shown).map(|u| (t.id, u))
}

/// Returns the active tab's valid, copyable URL, if any.
pub fn active_copyable_url(s: &State) -> Option<String> {
    active_copy_target(s).map(|(_, u)| u)
}

/// Returns the individual keycaps for the first configured `page.copy_url` chord, or empty when unbound.
pub fn shortcut_keycaps(s: &State) -> Vec<String> {
    s.keymap.chords("page.copy_url").first().map(|c| c.keycaps()).unwrap_or_default()
}

/// Global eligibility gate: the hint is shown only when unlearned, `page.copy_url` is bound,
/// the active tab has a copyable URL, the sidebar (or peeking sidebar) is visible, the app is
/// active, and no overlay/popover/menu/editor/drag is open.
pub fn can_show(s: &State) -> bool {
    if s.copy_hint.is_learned(s.b.in_private()) {
        return false;
    }
    if s.keymap.chords("page.copy_url").is_empty() {
        return false;
    }
    if active_copy_target(s).is_none() {
        return false;
    }
    let sidebar_accessible = (s.sidebar && s.sidebar_shown >= 0.99) || (!s.sidebar && s.peek.is_visible());
    sidebar_accessible
        && !s.welcome.open
        && !s.bar.open
        && s.tab_menu.is_none()
        && s.site_info.is_none()
        && s.zoom_popover.is_none()
        && !s.nav_history.is_visible()
        && s.popover.is_none()
        && s.link_preview.is_none()
        && s.drag.is_none()
        && !s.spaces_footer.is_reordering()
        && !s.divider_held
        && s.folder_editor.is_none()
        && s.renaming.is_none()
        && s.creating_space.is_none()
        && s.engine.app_active()
}

fn arm_if_eligible(s: &mut State, tx: &mut Tx) {
    if s.copy_hint.suppress_rebound || s.copy_hint.is_active() || !can_show(s) {
        return;
    }
    let Some((tab, url)) = active_copy_target(s) else {
        return;
    };
    s.copy_hint.phase = Phase::Pending { tab, url, since: tx.clock() };
    tx.wake_after(Duration::from_secs_f64(DELAY_SECS));
}

/// Called from `address-domain`'s `on_hover_change`.
pub fn on_hover(s: &mut State, inside: bool, tx: &mut Tx) {
    s.copy_hint.hovered = inside;
    if inside {
        arm_if_eligible(s, tx);
    } else if !s.copy_hint.focused {
        s.copy_hint.suppress_rebound = false;
        if s.copy_hint.dismiss() {
            tx.instant();
        }
    }
}

/// Called from `address-domain`'s `on_focus_change` for keyboard accessibility.
pub fn on_focus(s: &mut State, focused: bool, tx: &mut Tx) {
    s.copy_hint.focused = focused;
    if focused {
        arm_if_eligible(s, tx);
    } else if !s.copy_hint.hovered {
        s.copy_hint.suppress_rebound = false;
        if s.copy_hint.dismiss() {
            tx.instant();
        }
    }
}

/// Advances the 650ms dwell timer on Rune's virtual clock and enforces dismissal invariants.
/// Zero work when idle (single branch, zero allocations, zero redraws).
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    if !s.copy_hint.is_active() {
        return false;
    }
    if !can_show(s) {
        return s.copy_hint.dismiss();
    }
    let Some((cur_tab, cur_url)) = active_copy_target(s) else {
        return s.copy_hint.dismiss();
    };
    match s.copy_hint.phase.clone() {
        Phase::Idle => false,
        Phase::Pending { tab, url, since } => {
            if tab != cur_tab || url != cur_url {
                return s.copy_hint.dismiss();
            }
            let elapsed = (clock - since).max(0.0);
            if elapsed + 1e-6 < DELAY_SECS {
                let rem = (DELAY_SECS - elapsed).max(0.001);
                tx.wake_after(Duration::from_secs_f64(rem));
                return false;
            }
            s.copy_hint.phase = Phase::Visible { tab, url };
            true
        }
        Phase::Visible { tab, url } => {
            if tab != cur_tab || url != cur_url {
                return s.copy_hint.dismiss();
            }
            false
        }
    }
}

/// Estimated width (points) of the inline `Copy` + keycaps cluster.
pub fn inline_hint_width(keycaps: &[String]) -> f32 {
    if keycaps.is_empty() {
        return 0.0;
    }
    let label_w = 28.0_f32; // "Copy" at 11pt + 2pt trailing margin
    let mut caps_w = 0.0_f32;
    for (i, cap) in keycaps.iter().enumerate() {
        if i > 0 {
            caps_w += 2.0;
        }
        let chars = cap.chars().count();
        caps_w += if chars > 1 { (chars as f32) * 6.5 + 8.0 } else { 18.0 };
    }
    label_w + 2.0 + caps_w
}

/// Decides whether the copy-link hint fits inline at the trailing edge of `address-domain`
/// without overlapping the domain text, zoom badge, security badge, or extension icon.
pub fn placement(
    s: &State,
    addr: &str,
    has_site_trigger: bool,
    unsafe_page: bool,
    has_zoom_badge: bool,
) -> Placement {
    let keycaps = shortcut_keycaps(s);
    if keycaps.is_empty() {
        return Placement::AboveAddress;
    }
    let hint_w = inline_hint_width(&keycaps);
    let active_tab = s.b.current().active;
    let measured_avail = s.copy_hint.domain_width.get();
    let measured_text = if s.copy_hint.measured_tab.get() == active_tab {
        s.copy_hint.text_width.get()
    } else {
        0.0
    };
    let avail_w = if measured_avail > 1.0 {
        measured_avail
    } else {
        // Deterministic frame-0 fallback before first layout pass.
        let inner = (s.theme.layout.sidebar_width - 20.0).max(0.0);
        let leading = if has_site_trigger { 4.0 + 26.0 + 3.0 } else { 10.0 + 16.0 + 8.0 };
        let trailing = (if has_zoom_badge { 52.0 } else { 0.0 })
            + (if unsafe_page { 74.0 } else { 0.0 })
            + if has_zoom_badge { 5.0 } else { 10.0 };
        (inner - leading - trailing).max(0.0)
    };
    let text_w = if measured_text > 1.0 {
        measured_text
    } else {
        (addr.chars().count() as f32) * 6.8
    };
    if text_w + INLINE_MIN_GAP + hint_w <= avail_w {
        Placement::Inline
    } else {
        Placement::AboveAddress
    }
}

fn keycap_el(l: &Look, idx: usize, cap: String, cap_bg: Color) -> El {
    let wide = cap.chars().count() > 1;
    row()
        .key(format!("copy-hint-key-{idx}"))
        .min_w(18.0)
        .h(20.0)
        .px(if wide { 4.0 } else { 0.0 })
        .center()
        .radius(5.0)
        .fill(cap_bg)
        .child(text(cap).font(l.font(11.0, 550.0)).color(l.ink))
}

/// Renders the inline `Copy` + keycaps hint pinned to the trailing edge of `address-domain`
/// (zero layout shift, click-through so clicking the domain still edits the address).
pub fn inline_el(
    s: &State,
    l: &Look,
    addr: &str,
    has_site_trigger: bool,
    unsafe_page: bool,
    has_zoom_badge: bool,
    reduced_motion: bool,
) -> Option<El> {
    if !s.copy_hint.is_visible() || !can_show(s) {
        return None;
    }
    if placement(s, addr, has_site_trigger, unsafe_page, has_zoom_badge) != Placement::Inline {
        return None;
    }
    let keycaps = shortcut_keycaps(s);
    if keycaps.is_empty() {
        return None;
    }
    let cap_bg = if l.dark { Color::WHITE.alpha(if l.deep { 0.05 } else { 0.12 }) } else { l.ink.alpha(0.075) };
    let aria_shortcut = keycaps.concat();
    let mut cluster = row()
        .key(TOOLTIP_KEY)
        .role("tooltip")
        .label(format!("Copy link {aria_shortcut}"))
        .inert()
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .gap(2.0)
        .center_y()
        .transition(if reduced_motion { Transition::none() } else { Transition::opacity() })
        .child(
            text("Copy")
                .key("copy-hint-label")
                .font(l.font(11.0, 450.0))
                .color(if l.deep { l.quiet } else { l.muted })
                .mr(2.0),
        );
    for (idx, cap) in keycaps.into_iter().enumerate() {
        cluster = cluster.child(keycap_el(l, idx, cap, cap_bg));
    }
    Some(cluster)
}

/// Renders the quiet, noninteractive `"Copy link"` tooltip above the address pill when space
/// inside the address pill is too tight for the inline hint, keeping the Space name and Private
/// banner below the address visible. In peeking mode (where the card clips at `y = 0`), places
/// cleanly below the address so it is never clipped.
pub fn panel(
    s: &State,
    l: &Look,
    addr: &str,
    has_site_trigger: bool,
    unsafe_page: bool,
    has_zoom_badge: bool,
    reduced_motion: bool,
    peeking: bool,
) -> Option<El> {
    if !s.copy_hint.is_visible() || !can_show(s) {
        return None;
    }
    if placement(s, addr, has_site_trigger, unsafe_page, has_zoom_badge) != Placement::AboveAddress {
        return None;
    }
    let keycaps = shortcut_keycaps(s);
    if keycaps.is_empty() {
        return None;
    }

    let panel_top = if peeking { PANEL_TOP_PEEK } else { PANEL_TOP_ABOVE };
    let (bg, border, shadow_col, cap_bg) = if l.dark {
        (
            l.raised(color("#201C30"), 0.05),
            Color::WHITE.alpha(0.14),
            Color::BLACK.alpha(0.38),
            Color::WHITE.alpha(if l.deep { 0.05 } else { 0.11 }),
        )
    } else {
        (
            l.on_surface(color("#FCFCFB")),
            Color::BLACK.alpha(0.08),
            color("#111827").alpha(0.10),
            l.ink.alpha(0.075),
        )
    };

    let aria_shortcut = keycaps.concat();
    let mut card = row()
        .key(TOOLTIP_KEY)
        .role("tooltip")
        .label(format!("Copy link {aria_shortcut}"))
        .inert()
        .py(5.0)
        .pl(9.0)
        .pr(7.0)
        .gap(2.0)
        .center_y()
        .radius(8.0)
        .fill(bg)
        .border(1.0, border)
        .shadow(2.0, if l.dark { 10.0 } else { 8.0 }, shadow_col)
        .transition(if reduced_motion { Transition::none() } else { Transition::opacity() })
        .child(
            text("Copy link")
                .key("copy-hint-label")
                .font(l.font(11.5, 450.0))
                .color(if l.deep { l.quiet } else { l.muted })
                .mr(5.0),
        );

    for (idx, cap) in keycaps.into_iter().enumerate() {
        card = card.child(keycap_el(l, idx, cap, cap_bg));
    }

    Some(
        row()
            .key("copy-hint-anchor")
            .pin(Some(PANEL_INSET_X), Some(panel_top), Some(PANEL_INSET_X), None)
            .inert()
            .child(card),
    )
}
