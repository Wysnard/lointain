//! Quiet, noninteractive shortcut discovery tooltip for copying the active page link
//! (approved `target/copy-review/shortcut.html`).
//!
//! Hovering (or keyboard-focusing) the editable domain portion of the sidebar address pill for
//! 650ms shows a quiet click-through `"Copy link"` tooltip below the address with individual
//! keycaps reflecting the live configured `page.copy_url` chord (default `⇧⌘C`).
//!
//! The automatic hint retires permanently (for normal browsing) ONLY when the user invokes the
//! actual keyboard shortcut to copy a valid current URL (from either the Rune window or a focused
//! CEF page), never on right-click menu or command bar actions, invalid URLs, or mere hover.
//! Private browsing never writes persistent state and isolates any in-session learning to that
//! private session alone.

use std::time::Duration;

use lointain_core::TabId;
use rune::{Color, El, Transition, Tx, el, row, text};

use crate::look::{Look, color};
use crate::state::State;

/// Hover / focus dwell time before showing the copy shortcut hint (`650ms`).
pub const DELAY_SECS: f64 = 0.650;
/// Top offset inside the docked `252pt` sidebar: `38pt` top row + `10pt` gap + `36pt` address + `5pt` gap.
pub const PANEL_TOP: f32 = 89.0;
/// Top offset inside the peeking sidebar (`8pt` top pad + `36pt` address + `5pt` gap).
pub const PANEL_TOP_PEEK: f32 = 49.0;
/// Horizontal inset inside the `252pt` sidebar (`252 - 10 - 10 = 232pt` inner width).
pub const PANEL_INSET_X: f32 = 10.0;
/// Default left offset inside the `232pt` address width (matches `shortcut.html`'s `left: 22px`).
const DEFAULT_INDENT_X: f32 = 22.0;

/// Element key for the editable domain hover/focus target inside the address pill.
pub const DOMAIN_KEY: &str = "address-domain";
/// Element key for the noninteractive tooltip card.
pub const TOOLTIP_KEY: &str = "copy-hint";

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
        && !s.appearance_open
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

/// Renders the quiet, noninteractive `"Copy link"` tooltip strictly inside the `252pt` sidebar
/// directly below the address pill (`5pt` gap). Works identically on left/right sidebars,
/// peeking sidebars, compact windows, Air, and Private Night.
pub fn panel(s: &State, l: &Look, reduced_motion: bool, peeking: bool) -> Option<El> {
    if !s.copy_hint.is_visible() || !can_show(s) {
        return None;
    }
    let keycaps = shortcut_keycaps(s);
    if keycaps.is_empty() {
        return None;
    }

    let panel_top = if peeking { PANEL_TOP_PEEK } else { PANEL_TOP };
    let (bg, border, shadow_col, cap_bg, cap_border) = if l.dark {
        (
            color("#211E2E"),
            color("#B8A6FF").alpha(0.22),
            Color::BLACK.alpha(0.40),
            Color::WHITE.alpha(0.08),
            color("#B8A6FF").alpha(0.24),
        )
    } else {
        (
            color("#FCFCFB"),
            Color::BLACK.alpha(0.055),
            color("#111827").alpha(0.095),
            color("#F1F1F0"),
            Color::BLACK.alpha(0.085),
        )
    };

    let total_cap_chars: usize = keycaps.iter().map(|k| k.chars().count()).sum();
    let indent_x = if keycaps.len() <= 3 && total_cap_chars <= 4 {
        DEFAULT_INDENT_X
    } else {
        0.0
    };

    let aria_shortcut = keycaps.concat();
    let mut card = row()
        .key(TOOLTIP_KEY)
        .role("tooltip")
        .label(format!("Copy link {aria_shortcut}"))
        .inert()
        .ml(indent_x)
        .pt(7.0)
        .pb(7.0)
        .pl(12.0)
        .pr(9.0)
        .gap(3.0)
        .center_y()
        .radius(10.0)
        .fill(bg)
        .border(1.0, border)
        .shadow(4.0, if l.dark { 16.0 } else { 14.0 }, shadow_col)
        .transition(if reduced_motion { Transition::none() } else { Transition::opacity() })
        .child(text("Copy link").key("copy-hint-label").font(l.font(12.0, 450.0)).color(l.ink))
        .child(el().w(9.0));

    for (idx, cap) in keycaps.into_iter().enumerate() {
        let wide = cap.chars().count() > 1;
        let kbd = row()
            .key(format!("copy-hint-key-{idx}"))
            .min_w(21.0)
            .h(21.0)
            .px(if wide { 5.0 } else { 0.0 })
            .center()
            .radius(5.0)
            .fill(cap_bg)
            .border(1.0, cap_border)
            .child(text(cap).font(l.font(12.0, 550.0)).color(l.ink));
        card = card.child(kbd);
    }

    Some(
        row()
            .key("copy-hint-anchor")
            .pin(Some(PANEL_INSET_X), Some(panel_top), Some(PANEL_INSET_X), None)
            .inert()
            .child(card),
    )
}
