//! Native in-pane page recovery (01 Horizon): restrained outline icon, heading, explanation,
//! stable Try again / Reload and expandable truthful Details controls centered above a soft
//! bottom-anchored Alpine horizon.
//!
//! Covers three real browser states:
//! - [`RecoveryKind::Unavailable`]: main-frame load failure (DNS, refused, timed out, etc.)
//! - [`RecoveryKind::Offline`]: ONLY when Chromium reported genuine `ERR_INTERNET_DISCONNECTED`
//! - [`RecoveryKind::Crashed`]: renderer process terminated unexpectedly (with unsaved changes note)
//!
//! Chromium certificate/security interstitials, `ERR_ABORTED` cancellations/downloads, and subframe
//! errors are never replaced by this view.

use lointain_core::TabId;
use lointain_core::url;
use lointain_ui::button::Button;
use rune::{El, Family, LiveRegion, Pixels, SurfaceFit, TextStyle, col, el, icon, row, text};

use crate::icons;
use crate::look::Look;
use crate::state::State;

/// Bottom-anchored horizon height as a fraction of the pane height (matching 01 Horizon's `42%`).
pub const HORIZON_CARD_RATIO: f32 = 0.42;
/// Bottom-edge opacity on light themes (`opacity: 0.28`, matching 01 Horizon).
pub const HORIZON_LIGHT_OPACITY: f32 = 0.28;
/// Bottom-edge opacity on Private Night (`opacity: 0.30`).
pub const HORIZON_PRIVATE_OPACITY: f32 = 0.30;

/// The three truthful recovery states rendered natively inside the affected tab or split pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecoveryKind {
    Unavailable,
    Offline,
    Crashed,
}

/// Per-tab recovery state stored in [`State::recovery`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryState {
    pub kind: RecoveryKind,
    /// The failing or crashed page URL (used for truthful copy, details, and stale-event checks).
    pub url: String,
    /// Chromium `cef_errorcode_t` or crash exit code when reported.
    pub code: Option<i32>,
    /// Canonical Chromium error symbol (e.g. `ERR_NAME_NOT_RESOLVED`) when reported.
    pub error_name: Option<String>,
    /// Canonical Chromium renderer termination summary when reported.
    pub termination_status: Option<String>,
    /// Truthful crash termination summary or additional engine note when reported.
    pub detail_note: Option<String>,
    /// Unix seconds when this tab crashed, for matching a renderer `.ips` file.
    pub crashed_at: Option<u64>,
    /// Whether the user expanded the technical details disclosure.
    pub details_open: bool,
    /// True while a real retry (`Command::Reload` / `Command::Navigate`) is in flight.
    pub retrying: bool,
}

impl RecoveryState {
    pub fn unavailable(url: impl Into<String>) -> Self {
        Self {
            kind: RecoveryKind::Unavailable,
            url: url.into(),
            code: None,
            error_name: None,
            termination_status: None,
            detail_note: None,
            crashed_at: None,
            details_open: false,
            retrying: false,
        }
    }

    pub fn offline(url: impl Into<String>) -> Self {
        Self {
            kind: RecoveryKind::Offline,
            url: url.into(),
            code: Some(-106),
            error_name: Some("ERR_INTERNET_DISCONNECTED".into()),
            termination_status: None,
            detail_note: None,
            crashed_at: None,
            details_open: false,
            retrying: false,
        }
    }

    pub fn crashed(url: impl Into<String>) -> Self {
        Self {
            kind: RecoveryKind::Crashed,
            url: url.into(),
            code: None,
            error_name: None,
            termination_status: None,
            detail_note: Some("The page process ended unexpectedly.".into()),
            crashed_at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs()),
            details_open: false,
            retrying: false,
        }
    }

    /// Applies truthful CEF load-error metadata to an active load-failure recovery state.
    /// Returns `false` when the detail is stale or refers to a protected security error.
    pub fn apply_load_detail(&mut self, url: &str, code: i32, error: &str) -> bool {
        if self.kind == RecoveryKind::Crashed {
            return false;
        }
        if lointain_engine::is_ignored_load_error(code, error) {
            return false;
        }
        if !url.is_empty() && !self.url.is_empty() && !urls_match(&self.url, url) {
            return false;
        }
        if self.url.is_empty() && !url.is_empty() {
            self.url = url.to_string();
        }
        let offline = lointain_engine::is_offline_error(code, error);
        self.kind = if offline { RecoveryKind::Offline } else { RecoveryKind::Unavailable };
        self.code = (code != 0).then_some(code);
        let sym = lointain_engine::error_code_name(code, error);
        self.error_name = (!sym.is_empty()).then_some(sym);
        true
    }

    /// Applies truthful CEF renderer termination metadata to an active crash recovery state.
    pub fn apply_crash_detail(&mut self, status: &str, code: i32, error: &str) -> bool {
        if self.kind != RecoveryKind::Crashed {
            return false;
        }
        let status = status.trim();
        let err = error.trim();
        let note = match (status.is_empty(), err.is_empty()) {
            (false, true) => status.to_string(),
            (false, false) => format!("{status} ({err})"),
            (true, false) => err.to_string(),
            (true, true) => "The page process ended unexpectedly.".to_string(),
        };
        self.termination_status = (!status.is_empty()).then(|| status.to_string());
        self.error_name = (!err.is_empty()).then(|| err.to_string());
        self.detail_note = Some(note);
        self.code = (code != 0).then_some(code);
        true
    }

    pub fn heading(&self) -> &'static str {
        match self.kind {
            RecoveryKind::Unavailable => "This page didn’t load",
            RecoveryKind::Offline => "You’re offline",
            RecoveryKind::Crashed => "This tab stopped working",
        }
    }

    pub fn primary_label(&self) -> &'static str {
        if self.retrying {
            return "Loading…";
        }
        match self.kind {
            RecoveryKind::Crashed => "Reload",
            RecoveryKind::Unavailable | RecoveryKind::Offline => "Try again",
        }
    }

    /// Short display target (host or clean URL) for natural explanation copy.
    pub fn target_display(&self, fallback_url: &str) -> Option<String> {
        let raw = if !self.url.is_empty() { self.url.as_str() } else { fallback_url };
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("chrome-error:") || trimmed.eq_ignore_ascii_case("about:blank") {
            return None;
        }
        if let Some(host) = url::host(trimmed) {
            if !host.is_empty() {
                return Some(host);
            }
        }
        let shown = url::display(trimmed);
        (!shown.is_empty()).then_some(shown)
    }

    pub fn explanation(&self, fallback_url: &str) -> String {
        let target = self.target_display(fallback_url);
        match (self.kind, target) {
            (RecoveryKind::Unavailable, Some(host)) => {
                format!("Check the address for {host} or try again in a moment.")
            }
            (RecoveryKind::Unavailable, None) => {
                "Check the address or try again in a moment.".to_string()
            }
            (RecoveryKind::Offline, Some(host)) => {
                format!("Check your internet connection, then try loading {host} again.")
            }
            (RecoveryKind::Offline, None) => {
                "Check your internet connection, then try loading this page again.".to_string()
            }
            (RecoveryKind::Crashed, Some(host)) => {
                format!("Reload {host} to continue. Unsaved changes may be lost.")
            }
            (RecoveryKind::Crashed, None) => {
                "Reload this page to continue. Unsaved changes may be lost.".to_string()
            }
        }
    }

    /// Truthful technical details shown when the user clicks Details.
    /// Never fabricates an error code when Chromium did not report one.
    pub fn technical_details(&self, fallback_url: &str) -> String {
        let url_str = if !self.url.is_empty() { self.url.as_str() } else { fallback_url };
        match self.kind {
            RecoveryKind::Crashed => {
                let base = self.detail_note.as_deref().unwrap_or("The page process ended unexpectedly.");
                if let Some(code) = self.code {
                    format!("{base} (code {code})")
                } else {
                    base.to_string()
                }
            }
            RecoveryKind::Unavailable | RecoveryKind::Offline => {
                if let Some(sym) = self.error_name.as_deref().filter(|s| !s.is_empty()) {
                    sym.to_string()
                } else if let Some(code) = self.code {
                    format!("ERR_CODE_{code}")
                } else if !url_str.trim().is_empty() {
                    format!("Failed to load {}", url::display(url_str))
                } else {
                    "The page could not be loaded.".to_string()
                }
            }
        }
    }

    fn icon(&self) -> &'static rune::Icon {
        match self.kind {
            RecoveryKind::Unavailable => &icons::RECOVERY_UNAVAILABLE,
            RecoveryKind::Offline => &icons::RECOVERY_OFFLINE,
            RecoveryKind::Crashed => &icons::RECOVERY_CRASHED,
        }
    }
}

/// Compares two URLs ignoring trivial trailing-slash differences.
pub(crate) fn urls_match(a: &str, b: &str) -> bool {
    a.trim().trim_end_matches('/') == b.trim().trim_end_matches('/')
}

/// Computes the bottom-anchored Alpine horizon height in points (`42%` of pane height).
pub fn horizon_height(pane_h: f32) -> f32 {
    if !pane_h.is_finite() || pane_h <= 0.0 {
        return 0.0;
    }
    (pane_h * HORIZON_CARD_RATIO).max(0.0)
}

/// Renders the native 01 Horizon recovery view inside a single page card or split pane.
pub fn view(s: &State, l: &Look, id: TabId, pane_w: Option<f32>, pane_h: Option<f32>) -> El {
    let Some(rec) = s.recovery.get(&id) else {
        return el().w_full().h_full();
    };
    let tab_url = s.b.tab(id).map(|t| t.url.as_str()).unwrap_or("");
    let w = pane_w.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(800.0);
    let h = pane_h.filter(|v| v.is_finite() && *v > 0.0).unwrap_or(600.0);
    let compact_w = w < 420.0;
    let compact_h = h < 480.0;
    let r = s.theme.radius.page;

    let private_night = s.b.in_private();
    let horizon_pixels: Option<(&'static Pixels, f32)> = if !l.dark {
        Some((crate::start::horizon_pixels(), HORIZON_LIGHT_OPACITY))
    } else if private_night {
        Some((crate::private::horizon_pixels(), HORIZON_PRIVATE_OPACITY))
    } else if l.deep {
        Some((crate::start::night_pixels(), crate::start::NIGHT_OPACITY))
    } else {
        None
    };

    let mut root = col()
        .key(format!("recovery-view-{}", id.0))
        .role("region")
        .label(rec.heading())
        .live_region(LiveRegion::Polite)
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0);

    // Soft bottom-anchored Alpine horizon behind all foreground controls (inert, zero idle cost).
    if let Some((pixels, opacity)) = horizon_pixels {
        let hh = horizon_height(h);
        if hh > 0.0 {
            root = root.child(
                el().key(format!("recovery-horizon-{}", id.0))
                    .pin(Some(0.0), None, Some(0.0), Some(0.0))
                    .h(hh)
                    .inert()
                    .clip_fade_linear(0.0, hh, 0.0, 0.0)
                    .child(
                        el().key(format!("recovery-horizon-image-{}", id.0))
                            .w_full()
                            .h_full()
                            .corners([0.0, 0.0, r, r])
                            .pixels_fit(pixels, SurfaceFit::Fill)
                            .opacity(opacity),
                    ),
            );
        }
    }

    let icon_color = if private_night {
        l.private.alpha(0.86)
    } else if l.dark {
        l.muted_foreground
    } else {
        crate::look::mix_oklab(l.foreground, l.background, 0.28)
    };

    let pad_x = if compact_w { 16.0 } else { 24.0 };
    let avail_w = (w - pad_x * 2.0).max(160.0);
    let copy_max_w = avail_w.min(290.0);
    let details_max_w = avail_w.min(300.0);

    let glyph = icon(rec.icon(), 32.0).color(icon_color).mb(17.0);

    let heading = text(rec.heading())
        .key(format!("recovery-heading-{}", id.0))
        .role("heading")
        .font(l.font(21.0, 600.0).tracking(-0.6))
        .color(l.foreground)
        .align(rune::Align::Center)
        .wrap()
        .max_w(avail_w.min(380.0))
        .mb(8.0);

    let explanation = text(rec.explanation(tab_url))
        .key(format!("recovery-copy-{}", id.0))
        .font(l.font(13.0, 450.0).lh(20.8))
        .color(l.muted_foreground)
        .align(rune::Align::Center)
        .wrap()
        .max_w(copy_max_w);

    let retrying = rec.retrying;
    let primary_label = rec.primary_label();
    let mut retry = Button::new(l, primary_label).primary().disabled(retrying);
    if !retrying {
        retry = retry.icon(&icons::ROTATE_CCW);
    }
    let retry_btn = retry
        .press(move |s: &mut State, tx: &mut rune::Tx| {
            s.retry_recovery(id);
            tx.animated();
        })
        .key(format!("recovery-retry-{}", id.0))
        .min_w(104.0);

    let details_key = format!("recovery-details-{}", id.0);
    let details_btn_label = if rec.details_open { "Hide details" } else { "Details" };
    let details_btn = Button::new(l, details_btn_label).press(move |s: &mut State, tx: &mut rune::Tx| {
        s.toggle_recovery_details(id);
        tx.animated();
    }).key(format!("recovery-details-toggle-{}", id.0)).expanded(rec.details_open).controls(details_key.clone()).min_w(108.0);

    let report_btn = (rec.kind == RecoveryKind::Crashed && crate::report::available() && s.reports.card.is_none()).then(|| {
        Button::new(l, "Send a report").quiet().press(move |s: &mut State, tx: &mut rune::Tx| crate::report::open_page(s, id, tx)).key(format!("recovery-report-{}", id.0))
    });

    let buttons = row()
        .key(format!("recovery-actions-{}", id.0))
        .mt(20.0)
        .gap(8.0)
        .flex_wrap()
        .justify_center()
        .center_y()
        .child(retry_btn)
        .child(details_btn)
        .children(report_btn);

    // Out-of-flow details anchor keeps the icon, heading, explanation, and buttons completely
    // stationary when toggling Details / Hide details.
    let mut details_anchor = col()
        .key(format!("recovery-details-anchor-{}", id.0))
        .w_full()
        .h(0.0)
        .items_center();
    if rec.details_open {
        let details_text = rec.technical_details(tab_url);
        let detail_color = if l.dark { l.muted_foreground } else { crate::look::mix_oklab(l.foreground, l.background, 0.36) };
        details_anchor = details_anchor.child(
            col()
                .key(format!("recovery-details-wrap-{}", id.0))
                .pin(Some(0.0), Some(0.0), Some(0.0), None)
                .pt(15.0)
                .items_center()
                .child(
                    text(details_text)
                        .key(details_key)
                        .role("region")
                        .label("Technical details")
                        .font(TextStyle::new(11.0, 450.0).family(Family::SystemMono).lh(16.0))
                        .color(detail_color)
                        .align(rune::Align::Center)
                        .wrap_anywhere()
                        .max_w(details_max_w),
                ),
        );
    }

    // Gentle upward optical lift so the stack rests calmly above the lower Alpine horizon
    // and expanded technical details stay cleanly inside the card even on compact 720×480 windows.
    let lift = if compact_h { 36.0 } else { (h * 0.05).clamp(24.0, 44.0) };

    root.child(
        col()
            .key(format!("recovery-content-{}", id.0))
            .w_full()
            .grow(1.0)
            .pl(pad_x)
            // Beside a report being written about it, not under it.
            .pr(pad_x + crate::report::beside(s, w))
            .pb(lift)
            .items_center()
            .justify_center()
            .child(glyph)
            .child(heading)
            .child(explanation)
            .child(buttons)
            .child(details_anchor),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_only_on_genuine_internet_disconnected_evidence() {
        let mut r = RecoveryState::unavailable("https://fieldnotes.travel/");
        assert_eq!(r.kind, RecoveryKind::Unavailable);
        assert_eq!(r.heading(), "This page didn’t load");

        // DNS failure stays Unavailable, never Offline.
        assert!(r.apply_load_detail("https://fieldnotes.travel/", -105, "ERR_NAME_NOT_RESOLVED"));
        assert_eq!(r.kind, RecoveryKind::Unavailable);
        assert_eq!(r.technical_details(""), "ERR_NAME_NOT_RESOLVED");

        // Genuine ERR_INTERNET_DISCONNECTED upgrades to Offline.
        assert!(r.apply_load_detail("https://fieldnotes.travel/", -106, "ERR_INTERNET_DISCONNECTED"));
        assert_eq!(r.kind, RecoveryKind::Offline);
        assert_eq!(r.heading(), "You’re offline");
        assert_eq!(r.technical_details(""), "ERR_INTERNET_DISCONNECTED");
    }

    #[test]
    fn stale_or_security_details_are_rejected() {
        let mut r = RecoveryState::unavailable("https://fieldnotes.travel/alps");
        // Mismatched URL is rejected as stale.
        assert!(!r.apply_load_detail("https://other.example/", -106, "ERR_INTERNET_DISCONNECTED"));
        assert_eq!(r.kind, RecoveryKind::Unavailable);

        // Protected certificate / security errors are rejected.
        assert!(!r.apply_load_detail("https://fieldnotes.travel/alps", -202, "ERR_CERT_AUTHORITY_INVALID"));
        assert_eq!(r.error_name, None);
    }

    #[test]
    fn crashed_copy_includes_unsaved_changes_warning_and_reload_label() {
        let r = RecoveryState::crashed("https://fieldnotes.travel/dolomites");
        assert_eq!(r.heading(), "This tab stopped working");
        assert_eq!(r.primary_label(), "Reload");
        assert!(r.explanation("").contains("Unsaved changes may be lost."));
        assert!(r.explanation("").contains("fieldnotes.travel"));
        assert_eq!(r.technical_details(""), "The page process ended unexpectedly.");
    }

    #[test]
    fn missing_error_code_never_fabricates_a_fake_err_symbol() {
        let r = RecoveryState::unavailable("http://127.0.0.1:1/nothing.html");
        let details = r.technical_details("");
        assert!(!details.contains("ERR_NAME_NOT_RESOLVED"));
        assert!(!details.contains("ERR_INTERNET_DISCONNECTED"));
        assert!(details.contains("127.0.0.1:1/nothing.html"));
    }

    #[test]
    fn horizon_height_handles_valid_and_degenerate_heights() {
        assert!((horizon_height(600.0) - 252.0).abs() < 0.01);
        assert!((horizon_height(464.0) - 194.88).abs() < 0.01);
        assert_eq!(horizon_height(0.0), 0.0);
        assert_eq!(horizon_height(-10.0), 0.0);
        assert_eq!(horizon_height(f32::NAN), 0.0);
    }
}
