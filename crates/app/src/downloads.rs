//! Downloads in the sidebar: one grouped rounded panel with hairlines, compact file/status tiles,
//! thin progress bars, and direct actions (Preview, Show in Finder, Retry, Cancel/Dismiss, Clear
//! finished). Files go straight to ~/Downloads (see the engine's download handler), so Chromium's
//! own download bubble never covers the page.
//!
//! Cut: delete this file and its `mod downloads;` line in lib.rs; in state.rs drop the
//! `downloads` field and the `E::Download` arm; in view.rs drop the `downloads::view` call.
//! Downloads then fall back to Chromium's default handling. To hide the panel but keep the
//! straight-to-folder downloads, set `[downloads] sidebar = false` in config.toml.

use crate::look::Text;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use lointain_core::toast::{Toast, ToastAction, ToastSource};
use lointain_engine::{self as engine, Download, DownloadState};
use lointain_ui::button::IconButton;
use lointain_ui::button::Button;
use rune::{Color, Cursor, El, col, el, icon, row, spacer, text};

use crate::icons;
use crate::look::{Edges, Look};
use crate::state::State;

/// In-flight pause/resume command awaiting CEF confirmation via `Event::Download`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PendingOp {
    Pausing,
    Resuming,
}

/// Returns the pending pause/resume operation for `id`, if one is awaiting CEF confirmation.
pub fn pending_op(s: &State, id: u32) -> Option<PendingOp> {
    s.download_pending.get(&id).copied()
}

pub fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: u32,
    pub name: String,
    pub path: String,
    pub received: i64,
    pub total: i64,
    pub speed: i64,
    pub state: DownloadState,
    pub started: Instant,
    /// Unix timestamp (seconds) when the download started, for Today/Yesterday/Earlier grouping.
    pub started_unix: u64,
    /// Where it came from, for "Retry".
    pub url: String,
    /// True when this download started inside a private browsing session.
    pub private: bool,
}

/// True when `item` is visible in the current space (`in_private`): normal downloads show
/// everywhere; private downloads show only inside private browsing.
pub fn is_visible(item: &Item, in_private: bool) -> bool {
    !item.private || in_private
}

/// Height in points of the collapsed single-row progress summary card used when sidebar height
/// runs short (keeping the Spaces footer, selection tray, and tab list inside the window).
pub const COMPACT_SUMMARY_H: f32 = 44.0;

/// How the sidebar downloads surface should render for the available vertical budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelMode {
    /// Hide the sidebar summary (the top-toolbar Downloads button still opens the full drawer).
    Hidden,
    /// One compact progress/status card (`COMPACT_SUMMARY_H`) that opens the full Downloads drawer.
    CompactSummary,
    /// Full grouped panel with `rows` (`1..=3`) rows, header, and optional overflow row.
    Grouped(usize),
}

/// Conservative vertical height (points) of a grouped downloads panel with `rows` visible rows
/// out of `visible_count` total visible downloads. Uses a single density independent of window
/// height so resizing never oscillates between compact and grouped modes.
pub fn grouped_panel_height(rows: usize, visible_count: usize, scale: f32) -> f32 {
    if rows == 0 {
        return 0.0;
    }
    const HEAD_H: f32 = 30.0;
    const ROW_H: f32 = 72.0;
    let seps_h = rows.saturating_sub(1) as f32;
    let more_h = if visible_count > rows { 30.0 } else { 0.0 };
    (HEAD_H + (rows as f32) * ROW_H + more_h) * scale + 2.0 + seps_h
}

/// Extra vertical headroom (points) required before expanding from the 44pt compact summary card
/// into a multi-line grouped panel, so the grouped panel never greedily crushes the tab list or
/// adjacent folders to a single tight row.
const GROUPED_HEADROOM_H: f32 = 12.0;

/// Chooses the downloads sidebar presentation for window height `win_h`, available vertical
/// `budget` (after reserving the Spaces footer, selection tray, top chrome, and usable tab list),
/// and `visible_count` visible downloads.
pub fn panel_mode(win_h: f32, budget: f32, visible_count: usize, scale: f32) -> PanelMode {
    if visible_count == 0 {
        return PanelMode::Hidden;
    }
    let max_rows = shown_for_height(win_h).min(visible_count);
    for rows in (1..=max_rows).rev() {
        if grouped_panel_height(rows, visible_count, scale) + GROUPED_HEADROOM_H <= budget + 0.5 {
            return PanelMode::Grouped(rows);
        }
    }
    if budget + 0.5 >= COMPACT_SUMMARY_H * scale {
        PanelMode::CompactSummary
    } else {
        PanelMode::Hidden
    }
}

/// How many rows the grouped downloads panel shows at once for a window height `h` (newest first).
/// Keeps the tab list usable on compact windows (720×480 shows one compact row + overflow link).
pub fn shown_for_height(h: f32) -> usize {
    if h < 440.0 {
        0
    } else if h < 600.0 {
        1
    } else if h < 760.0 {
        2
    } else {
        3
    }
}

/// How many rows the sidebar shows at once (newest first); the rest wait their turn.
pub fn shown(s: &State) -> usize {
    match s.slot.map(|r| r[1] + r[3]) {
        Some(h) => shown_for_height(h),
        None => 3,
    }
}

/// Clears stale failed/canceled download notifications for the same `(url, private)` lane without
/// ever crossing the private boundary. When `remove_rows` is true (on completion), also drops the
/// dead failed/canceled rows from the sidebar list.
fn clear_stale_failures(s: &mut State, current_id: u32, url: &str, private: bool, remove_rows: bool) {
    if url.is_empty() {
        return;
    }
    let stale_ids: Vec<u32> = s
        .downloads
        .iter()
        .filter(|i| {
            i.id != current_id
                && i.private == private
                && matches!(i.state, DownloadState::Failed | DownloadState::Canceled)
                && i.url == url
        })
        .map(|i| i.id)
        .collect();
    let mut cleared_toast = false;
    for old_id in stale_ids {
        cleared_toast |= s.toast.clear_source_for(private, ToastSource::Download(old_id));
    }
    if cleared_toast {
        s.toast_last_clock = None;
        s.toast_measured_size = None;
    }
    if remove_rows {
        s.downloads.retain(|i| {
            i.id == current_id
                || !(i.private == private
                    && matches!(i.state, DownloadState::Failed | DownloadState::Canceled)
                    && i.url == url)
        });
        s.download_confirmed.retain(|id, _| s.downloads.iter().any(|i| i.id == *id));
        s.download_pending.retain(|id, _| s.downloads.iter().any(|i| i.id == *id));
        s.download_jars.retain(|id, _| s.downloads.iter().any(|i| i.id == *id));
    }
}

fn is_terminal(state: DownloadState) -> bool {
    matches!(state, DownloadState::Done | DownloadState::Failed | DownloadState::Canceled)
}

pub fn on_event(s: &mut State, d: Download) {
    let prev_state = s.downloads.iter().find(|i| i.id == d.id && i.private == d.private).map(|i| i.state);
    // Ignore stale non-terminal progress/pause ticks arriving after a terminal state for the same id.
    if prev_state.is_some_and(is_terminal) && !is_terminal(d.state) {
        return;
    }
    // Never let a mismatched privacy lane overwrite an existing download row (defense-in-depth;
    // the engine already assigns globally unique IDs across Spaces and Private sessions).
    if s.downloads.iter().any(|i| i.id == d.id && i.private != d.private) {
        return;
    }
    let prev_confirmed = s.download_confirmed.get(&d.id).copied();
    let prev_effective = prev_confirmed.or(prev_state);
    let was_going = prev_effective.map(|st| matches!(st, DownloadState::Going | DownloadState::Paused));
    let mut close_transient = None;
    match s.downloads.iter_mut().find(|i| i.id == d.id && i.private == d.private) {
        Some(i) => {
            // A failed download's last update can come with no name or path: keep the ones it had.
            if !d.name.is_empty() {
                i.name = d.name;
            }
            if !d.path.is_empty() {
                i.path = d.path;
            }
            i.received = d.received;
            i.total = d.total;
            i.speed = d.speed;
            i.state = d.state;
        }
        None => {
            if d.name.is_empty() && d.path.is_empty() {
                return;
            }
            if !d.private { // sweep: allow, logging only: the line printed when a download starts
                eprintln!("lointain: download started: {}", d.name);
            }
            // The tab that started it, when it was a tab's page.
            let from = d.tab.and_then(lointain_engine::PageKey::tab);
            if !d.private
                && let Some(jar) = from.and_then(|tab| s.b.tab_jar(tab))
            {
                s.download_jars.insert(d.id, jar);
            }
            if from.is_some_and(|tab| s.pages.take_transient_download(tab)) {
                close_transient = from;
            }
            s.downloads.push(Item {
                id: d.id,
                name: d.name,
                path: d.path,
                received: d.received,
                total: d.total,
                speed: d.speed,
                state: d.state,
                started: Instant::now(),
                started_unix: now_unix(),
                url: d.url,
                private: d.private,
            });
        }
    }
    if let Some(tab) = close_transient {
        // A tab opened solely by a `target="_blank"` link or download Retry became a download
        // before showing a page: close it so no empty untitled tab stays in front (the engine's
        // lingering-download keep-alive keeps the transfer running until completion).
        s.close_for_good(tab);
    }
    let now = s.downloads.iter().find(|i| i.id == d.id).map(|i| i.state);
    if let Some(st) = now {
        s.download_confirmed.insert(d.id, st);
        // Clear pending pause/resume only once CEF confirms the target state or any terminal state.
        // Stale in-flight ticks matching the old state leave the pending indicator intact.
        match st {
            DownloadState::Paused => {
                if s.download_pending.get(&d.id) == Some(&PendingOp::Pausing) {
                    s.download_pending.remove(&d.id);
                }
            }
            DownloadState::Going => {
                if s.download_pending.get(&d.id) == Some(&PendingOp::Resuming) {
                    s.download_pending.remove(&d.id);
                }
            }
            DownloadState::Done | DownloadState::Failed | DownloadState::Canceled => {
                s.download_pending.remove(&d.id);
            }
        }
    }
    if !d.private && was_going == Some(true) && now != Some(DownloadState::Going) { // sweep: allow, logging only: the line printed when a download ends
        eprintln!(
            "lointain: download {:?}: {}",
            now.unwrap(),
            s.downloads.iter().find(|i| i.id == d.id).map(|i| i.path.as_str()).unwrap_or("")
        );
    }
    if prev_confirmed.is_none() && prev_state.is_none() && now == Some(DownloadState::Going) {
        if let Some(item) = s.downloads.iter().find(|i| i.id == d.id).cloned() {
            clear_stale_failures(s, item.id, &item.url, item.private, false);
            let toast = Toast::info(format!("Downloading {}", item.name))
                .with_source(ToastSource::Download(item.id))
                .with_private(item.private);
            s.push_toast(toast);
        }
    } else if prev_effective != Some(DownloadState::Paused) && now == Some(DownloadState::Paused) {
        if let Some(item) = s.downloads.iter().find(|i| i.id == d.id).cloned() {
            let toast = Toast::info(format!("Paused {}", item.name))
                .with_source(ToastSource::Download(item.id))
                .with_private(item.private);
            s.push_toast(toast);
        }
    } else if prev_effective == Some(DownloadState::Paused) && now == Some(DownloadState::Going) {
        if let Some(item) = s.downloads.iter().find(|i| i.id == d.id).cloned() {
            let toast = Toast::info(format!("Resumed {}", item.name))
                .with_source(ToastSource::Download(item.id))
                .with_private(item.private);
            s.push_toast(toast);
        }
    } else if was_going != Some(false) && now == Some(DownloadState::Failed) {
        if let Some(item) = s.downloads.iter().find(|i| i.id == d.id).cloned() {
            let msg = format!("Download failed · {}", item.name);
            let mut toast = Toast::error(msg)
                .with_source(ToastSource::Download(item.id))
                .with_private(item.private);
            if can_retry(s, &item) {
                toast = toast.with_action(ToastAction::RetryDownload(item.id));
            }
            s.push_toast(toast);
        }
    } else if was_going != Some(false) && now == Some(DownloadState::Done) {
        if let Some(item) = s.downloads.iter().find(|i| i.id == d.id).cloned() {
            // Clear any older failed/canceled download error + dead row for the same (URL, privacy).
            clear_stale_failures(s, item.id, &item.url, item.private, true);
            let mut toast = Toast::success(format!("Downloaded {}", item.name))
                .with_source(ToastSource::Download(item.id))
                .with_private(item.private);
            if !item.path.is_empty() {
                toast = toast.with_action(ToastAction::RevealDownload(item.id));
            }
            s.push_toast(toast);
        }
    } else if was_going == Some(true) && now == Some(DownloadState::Canceled) {
        if let Some(item) = s.downloads.iter().find(|i| i.id == d.id)
            && s.toast.clear_source_for(item.private, ToastSource::Download(item.id))
        {
            s.toast_last_clock = None;
            s.toast_measured_size = None;
        }
    }
}

/// Whether `item` can be retried without guessing a Space's cookie jar.
/// Used identically by the toast action, sidebar download panel, and downloads drawer so no
/// surface shows a dead Retry button that [`retry`] would refuse. Private downloads are only shown
/// inside Private browsing, so they remain eligible whenever they have a URL (even if the failure
/// event arrived while a normal Space was active). Normal downloads require a known cookie jar
/// belonging to a live Space (either a live tab or a Space we can switch to).
pub fn can_retry(s: &State, item: &Item) -> bool {
    if item.url.is_empty() {
        return false;
    }
    if item.private {
        return true;
    }
    let Some(&jar) = s.download_jars.get(&item.id) else {
        return false;
    };
    s.b.spaces.iter().any(|sp| !sp.private && sp.jar == jar)
}

/// Retries a failed or canceled download directly through CEF's `StartDownload` on a live Chromium
/// tab in the same Space/cookie jar (skipping native `lointain://settings` tabs which have no
/// Chromium host). If that Space has no live tab, switches to the download's own Space and opens
/// the URL there so Retry always runs in the originating cookie jar and never silently fails.
/// Never crosses private or Space cookie-jar boundaries.
pub fn retry(s: &mut State, id: u32) -> bool {
    let Some(item) = s.downloads.iter().find(|i| i.id == id).cloned() else { return false };
    if item.url.is_empty() || (item.private && !s.b.in_private()) {
        return false;
    }
    let want_jar = if item.private {
        None
    } else {
        // Fail closed: if the originating tab's cookie jar was not known when the download started
        // (e.g. tab closed before first event, popup window, or missing tab id), never guess the
        // currently visible Space's jar.
        let Some(&jar) = s.download_jars.get(&item.id) else {
            return false;
        };
        Some(jar)
    };
    let same_lane = |t: lointain_core::TabId| {
        !s.is_native_tab(t)
            && s.pages.is_live(t)
            && s.b.is_private(t) == item.private
            && (item.private || s.b.tab_jar(t) == want_jar)
    };
    let host_tab = s
        .b
        .current()
        .active
        .filter(|&t| same_lane(t))
        .or_else(|| s.b.tabs.keys().copied().find(|&t| same_lane(t)));
    if let Some(tab) = host_tab {
        s.engine.send(engine::Command::StartDownload { tab: tab.into(), url: item.url.clone() });
    } else if s.b.in_private() == item.private && (item.private || s.b.space_jar(s.b.active_space) == want_jar) {
        s.open_tab(&item.url);
        if let Some(t) = s.b.current().active {
            s.pages.mark_transient_download(t);
        }
    } else if !item.private
        && let Some(jar) = want_jar
        && let Some(target_space) = s.b.spaces.iter().find(|sp| !sp.private && sp.jar == jar).map(|sp| sp.id)
    {
        // The download's Space has no live tab and is not on screen: switch to its own Space and
        // start the download via a transient tab that closes automatically once the download starts.
        s.switch_space(target_space);
        s.open_tab(&item.url);
        if let Some(t) = s.b.current().active {
            s.pages.mark_transient_download(t);
        }
    } else {
        return false;
    }
    s.toast.clear_source_for(item.private, ToastSource::Download(item.id));
    clear_stale_failures(s, item.id, &item.url, item.private, false);
    let toast = Toast::info(format!("Retrying {}…", item.name))
        .with_source(ToastSource::Download(item.id))
        .with_private(item.private);
    s.push_toast(toast);
    true
}

/// Requests Chromium to pause a running download visible in the current space.
///
/// Row state, controls, and the "Paused" toast all reflect CEF-confirmed state in [`on_event`];
/// while awaiting confirmation, `s.download_pending` records [`PendingOp::Pausing`] so the row
/// shows `"Pausing…"` and blocks duplicate or premature resume commands.
pub fn pause(s: &mut State, id: u32) -> bool {
    let in_private = s.b.in_private();
    if s.download_pending.contains_key(&id) {
        return false;
    }
    let Some(item) = s.downloads.iter().find(|i| i.id == id && is_visible(i, in_private)) else {
        return false;
    };
    if item.state != DownloadState::Going {
        return false;
    }
    s.download_pending.insert(id, PendingOp::Pausing);
    s.engine.send(engine::Command::PauseDownload(id));
    true
}

/// Requests Chromium to resume a paused download visible in the current space.
///
/// Row state, controls, and the "Resumed" toast all reflect CEF-confirmed state in [`on_event`];
/// while awaiting confirmation, `s.download_pending` records [`PendingOp::Resuming`] so the row
/// shows `"Resuming…"` and blocks duplicate or premature pause commands.
pub fn resume(s: &mut State, id: u32) -> bool {
    let in_private = s.b.in_private();
    if s.download_pending.contains_key(&id) {
        return false;
    }
    let Some(item) = s.downloads.iter().find(|i| i.id == id && is_visible(i, in_private)) else {
        return false;
    };
    if item.state != DownloadState::Paused {
        return false;
    }
    s.download_pending.insert(id, PendingOp::Resuming);
    s.engine.send(engine::Command::ResumeDownload(id));
    true
}

/// Cancels a running or paused download or dismisses a finished one, only when visible in the
/// active space, clearing only its own lane's notification.
pub fn dismiss(s: &mut State, id: u32) {
    let in_private = s.b.in_private();
    let Some(item) = s.downloads.iter().find(|i| i.id == id && is_visible(i, in_private)).cloned() else {
        return;
    };
    if matches!(item.state, DownloadState::Going | DownloadState::Paused) {
        s.engine.send(engine::Command::CancelDownload(id));
    }
    s.downloads.retain(|i| i.id != id);
    s.download_confirmed.remove(&id);
    s.download_pending.remove(&id);
    s.download_jars.remove(&id);
    // sweep: allow, toast clock and size caches only: poll drops the clock when no toast shows, and the toast view measures itself again
    if s.toast.clear_source_for(item.private, ToastSource::Download(id)) {
        s.toast_last_clock = None;
        s.toast_measured_size = None;
    }
}

/// Clears only the finished downloads visible in the current space and their matching-lane
/// notifications. Hidden private downloads and their notifications are never lost or exposed when
/// invoked from a normal space; running/paused downloads and unrelated notifications stay untouched.
pub fn clear_finished(s: &mut State) -> bool {
    let in_private = s.b.in_private();
    let cleared: Vec<(u32, bool)> = s
        .downloads
        .iter()
        .filter(|i| is_visible(i, in_private) && !matches!(i.state, DownloadState::Going | DownloadState::Paused))
        .map(|i| (i.id, i.private))
        .collect();
    if cleared.is_empty() {
        return false;
    }
    s.downloads.retain(|i| !is_visible(i, in_private) || matches!(i.state, DownloadState::Going | DownloadState::Paused));
    let mut cleared_toast = false;
    for (id, private) in cleared {
        s.download_confirmed.remove(&id);
        s.download_pending.remove(&id);
        cleared_toast |= s.toast.clear_source_for(private, ToastSource::Download(id));
    }
    if cleared_toast {
        s.toast_last_clock = None;
        s.toast_measured_size = None;
    }
    true
}

pub fn reveal(path: &str) {
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
}

/// Opens the configured downloads folder in Finder.
pub fn reveal_folder(s: &State) {
    let dir = crate::files::resolve(&s.dir, &s.config().downloads.folder);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::process::Command::new("open").arg(&dir).spawn();
}

pub fn open(path: &str) {
    let _ = std::process::Command::new("open").arg(path).spawn();
}

/// Returns the `file://` URL to preview `path` in a Lointain tab when it is a PDF and
/// `[downloads] preview_pdfs` is enabled, else `None` (open externally).
/// Appends `#navpanes=0` so Chromium's dark thumbnail sidebar starts collapsed beside Lointain's sidebar.
pub fn preview_url(path: &str, preview_pdfs: bool) -> Option<String> {
    if !preview_pdfs || !lointain_core::url::is_pdf_path(path) {
        return None;
    }
    lointain_core::url::file_url_from_path(path).map(|u| lointain_core::url::with_pdf_navpanes_hidden(&u))
}

/// Opens a finished download: PDFs preview in a Lointain tab when enabled (reusing an existing
/// tab in the current space if already open), other files (or PDFs when disabled) open with
/// macOS's default app.
pub fn open_download(s: &mut State, path: &str) {
    if let Some(url) = preview_url(path, s.config().downloads.preview_pdfs) {
        let base = url.split('#').next().unwrap_or(&url);
        let existing = {
            let sp = s.b.current();
            sp.ordered()
                .find(|id| s.b.tab(*id).is_some_and(|t| t.url.split('#').next().unwrap_or(&t.url) == base))
        };
        if let Some(id) = existing {
            s.select(id);
        } else {
            s.open_tab(&url);
        }
    } else {
        open(path);
    }
}

/// "8.1 MB", "640 KB", "12 bytes".
pub fn size(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} KB", b / 1e3)
    } else {
        format!("{} bytes", bytes.max(0))
    }
}

/// "48 of 131 MB": one unit when both sizes share it, so the line fits a narrow sidebar.
pub fn of(received: i64, total: i64) -> String {
    let (r, t) = (size(received), size(total));
    match (r.rsplit_once(' '), t.rsplit_once(' ')) {
        (Some((rn, ru)), Some((_, tu))) if ru == tu => {
            let rn = rn.parse::<f64>().map(|v| if v >= 10.0 { format!("{v:.0}") } else { rn.to_string() }).unwrap_or(rn.to_string());
            let tn = t.rsplit_once(' ').map(|(n, _)| n.parse::<f64>().map(|v| if v >= 10.0 { format!("{v:.0}") } else { n.to_string() }).unwrap_or(n.to_string())).unwrap_or_default();
            format!("{rn} of {tn} {tu}")
        }
        _ => format!("{r} of {t}"),
    }
}

/// The status line under the filename (compact, scannable, aligned with Air Refined / Private Night).
pub fn status(i: &Item) -> String {
    match i.state {
        DownloadState::Going if i.total > 0 && i.received > 0 => {
            let left = if i.speed > 0 { ((i.total - i.received).max(0) + i.speed - 1) / i.speed } else { -1 };
            let eta = match left {
                l if l < 0 => String::new(),
                l if l < 60 => format!(" · {l}s"),
                l => format!(" · {} min", (l + 59) / 60),
            };
            format!("{}{eta}", of(i.received, i.total))
        }
        DownloadState::Going if i.received == 0 => "Starting…".into(),
        DownloadState::Going => format!("{} so far", size(i.received)),
        DownloadState::Paused => "Paused".into(),
        DownloadState::Done => size(i.received.max(i.total)),
        DownloadState::Canceled => "Canceled".into(),
        DownloadState::Failed => "Download failed".into(),
    }
}

/// Status line for `i` taking into account any pending pause/resume request awaiting CEF.
pub fn status_for(s: &State, i: &Item) -> String {
    match (i.state, pending_op(s, i.id)) {
        (DownloadState::Going, Some(PendingOp::Pausing)) => "Pausing…".into(),
        (DownloadState::Paused, Some(PendingOp::Resuming)) => "Resuming…".into(),
        _ => status(i),
    }
}

/// The file's kind as a short label for its tile: "PDF", "ZIP", "DMG".
fn kind(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_uppercase()).filter(|e| !e.is_empty() && e.len() <= 4).unwrap_or_else(|| "FILE".into())
}

/// Visual tokens for the grouped downloads panel (Air Refined light & Private Night dark).
#[derive(Clone, Copy)]
struct Palette {
    paper: Color,
    wash: Color,
    line: Color,
    bar: Color,
    coral: Color,
    soft: Color,
    panel_edge: (f32, Color),
}

fn palette(l: &Look) -> Palette {
    Palette {
        paper: l.card,
        // Thin in the dark, so that the letters on a tile keep >= 4.5:1.
        wash: l.muted,
        line: l.border,
        bar: file_mark(l),
        coral: l.failed,
        soft: l.muted_foreground,
        panel_edge: if l.dark { (1.0, l.rim) } else { (0.0, Color::TRANSPARENT) },
    }
}

/// How far a download is, and the kind of its file: the Space's colour in the dark, violet in Private
/// Night.
pub(crate) fn file_mark(l: &Look) -> Color {
    if l.deep {
        l.space
    } else if l.dark {
        l.private
    } else {
        l.muted_foreground
    }
}

/// Picks the highest-priority item to represent the collapsed compact downloads summary:
/// newest active transfer first, then newest failed/paused item, else newest visible download.
fn summary_lead<'a>(visible: &[&'a Item]) -> &'a Item {
    visible
        .iter()
        .rev()
        .copied()
        .find(|i| i.state == DownloadState::Going)
        .or_else(|| visible.iter().rev().copied().find(|i| i.state == DownloadState::Failed))
        .or_else(|| visible.iter().rev().copied().find(|i| i.state == DownloadState::Paused))
        .unwrap_or_else(|| visible.last().expect("not empty"))
}

pub fn view(s: &State, l: &Look, win_h: f32, budget: f32, reduced_motion: bool) -> Option<El> {
    if !s.config().downloads.sidebar {
        return None;
    }
    let in_private = s.b.in_private();
    let visible: Vec<&Item> = s.downloads.iter().filter(|i| is_visible(i, in_private)).collect();
    if visible.is_empty() {
        return None;
    }
    let pal = palette(l);
    let h = if win_h.is_finite() && win_h > 0.0 {
        win_h
    } else {
        s.slot.map(|r| r[1] + r[3]).unwrap_or(crate::WINDOW.1)
    };
    let mode = panel_mode(h, budget, visible.len(), s.theme.font.scale);
    let n = match mode {
        PanelMode::Hidden => return None,
        PanelMode::CompactSummary => {
            let lead = summary_lead(&visible);
            let going = matches!(lead.state, DownloadState::Going | DownloadState::Paused);
            let paused = lead.state == DownloadState::Paused;
            let done = lead.state == DownloadState::Done;
            let failed = lead.state == DownloadState::Failed;
            let extra = visible.len().saturating_sub(1);

            let glyph = if done {
                icon(&icons::CHECK, 13.5).color(pal.bar)
            } else if paused {
                icon(&icons::PAUSE, 13.5).color(pal.soft)
            } else if going {
                icon(&icons::DOWNLOAD, 13.5).color(pal.bar)
            } else if failed {
                icon(&icons::ALERT, 13.5).color(pal.coral)
            } else {
                icon(&icons::CLOSE, 12.5).color(pal.bar)
            };
            let tile = row()
                .size(24.0, 24.0)
                .center()
                .radius(6.0)
                .fill(pal.wash)
                .shrink_by(0.0)
                .child(glyph);

            let mut top_line = row()
                .w_full()
                .gap(5.0)
                .center_y()
                .child(
                    text(short_name(&lead.name, 16))
                        .font(l.font(Text::Note, 560.0))
                        .color(l.foreground)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                );
            if extra > 0 {
                top_line = top_line.child(
                    text(format!("+{extra}"))
                        .key("downloads-summary-count")
                        .font(l.font(Text::Note, 600.0))
                        .color(pal.soft)
                        .shrink_by(0.0),
                );
            }
            let status_txt = status_for(s, lead);
            let status_color = if failed { pal.coral } else { pal.soft };
            let mut body = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.5)
                .child(top_line)
                .child(
                    text(status_txt.clone())
                        .font(l.font(Text::Note, 450.0).features("'tnum' 1"))
                        .color(status_color)
                        .truncate()
                        .min_w(0.0),
                );
            if going {
                let frac = if lead.total > 0 { (lead.received as f32 / lead.total as f32).clamp(0.0, 1.0) } else { 0.0 };
                let bar = if lead.total > 0 {
                    el().h_full().w_frac(frac).radius(1.5).fill(pal.bar)
                } else {
                    el().h_full().w(20.0).radius(1.5).fill(pal.bar).opacity(0.6)
                };
                body = body.child(
                    el().key(format!("download-track-{}", lead.id))
                        .w_full()
                        .h(3.0)
                        .mt(1.5)
                        .radius(1.5)
                        .fill(pal.wash)
                        .child(bar),
                );
            }

            let aria = if extra > 0 {
                format!("Show all downloads — {}, {} (+{extra} more)", lead.name, status_txt)
            } else {
                format!("Show all downloads — {}, {}", lead.name, status_txt)
            };
            let mut card = row()
                .key("downloads-panel")
                .w_full()
                .h(l.tall(COMPACT_SUMMARY_H))
                .px(9.0)
                .gap(8.0)
                .center_y()
                .radius(12.0)
                .fill(pal.paper)
                .edge(pal.panel_edge)
                .role("button")
                .label(aria)
                .focusable(true)
                .press_on_return()
                .tab_always(true)
                .hover_fill(pal.wash)
                .cursor(Cursor::Pointer)
                .shrink_by(0.0)
                .on_press(|s: &mut State, tx: &mut rune::Tx| s.open_downloads_drawer(tx))
                .child(tile)
                .child(body)
                .child(icon(&icons::CHEVRON_RIGHT, 12.0).color(pal.soft).shrink_by(0.0));
            if !l.dark {
                card = card.shade(l.shadow_control);
            }
            return Some(col().key("downloads").w_full().shrink_by(0.0).child(card));
        }
        PanelMode::Grouped(rows) => rows,
    };
    let finished = visible.iter().filter(|i| !matches!(i.state, DownloadState::Going | DownloadState::Paused)).count();

    let mut head = row()
        .key("downloads-head")
        .w_full()
        .h(l.tall(30.0))
        .px(6.0)
        .gap(7.0)
        .center_y()
        .child(icon(&icons::DOWNLOAD, 14.0).color(pal.soft))
        .child(text("DOWNLOADS").font(l.label()).color(pal.soft))
        .child(spacer());
    // The sidebar keeps its width: at a larger text size its buttons say less.
    let larger = s.theme.font.scale > 1.0;
    if finished > 0 {
        head = head.child(
            Button::new(l, if larger { "Clear" } else { "Clear finished" }).small().quiet().press(move |s: &mut State, tx: &mut rune::Tx| {
                    if clear_finished(s) {
                        if reduced_motion {
                            tx.instant();
                        } else {
                            tx.animated();
                        }
                    }
                }).label("Clear finished downloads").key("downloads-clear").tab_always(true).mr(-6.0),
        );
    }

    let mut section = col().key("downloads").w_full().gap(2.0).shrink_by(0.0).child(head);

    // One grouped rounded panel containing the visible download rows separated by 1px hairlines.
    let mut panel = col()
        .key("downloads-panel")
        .role("region")
        .label("Downloads")
        .w_full()
        .px(9.0)
        .radius(12.0)
        .fill(pal.paper)
        .edge(pal.panel_edge);
    if !l.dark {
        panel = panel.shade(l.shadow_control);
    }
    for (idx, i) in visible.iter().rev().take(n).enumerate() {
        if idx > 0 {
            panel = panel.child(el().key(format!("download-sep-{idx}")).w_full().h(1.0).fill(pal.line));
        }
        panel = panel.child(download_row(s, l, &pal, i, reduced_motion));
    }
    section = section.child(panel);

    let more = visible.len().saturating_sub(n);
    if more > 0 {
        section = section.child(
            Button::new(l, if larger { format!("Show all ({more} more)") } else { format!("Show all downloads ({more} more)") })
                .small()
                .quiet()
                .press(|s: &mut State, tx: &mut rune::Tx| s.open_downloads_drawer(tx))
                .label(format!("Show all downloads ({more} more)"))
                .key("downloads-more")
                .tab_always(true)
                .w_full()
                .mt(4.0),
        );
    }
    Some(section)
}

/// A long file name shortened in the middle, so its end and its extension stay readable:
/// "Quarterly report for the boa…d 2026.zip".
pub fn short_name(name: &str, max: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max || max < 8 {
        return name.to_string();
    }
    let tail = (max / 3).max(5);
    let head = max - tail - 1;
    format!("{}…{}", chars[..head].iter().collect::<String>(), chars[chars.len() - tail..].iter().collect::<String>())
}

fn meta_button(
    l: &Look,
    pal: &Palette,
    key: String,
    text_label: &'static str,
    a11y_label: String,
    on_press: impl Fn(&mut State, &mut rune::Tx) + 'static,
) -> El {
    row()
        .key(key)
        .h(l.tall(20.0))
        .px(5.0)
        .center_y()
        .radius(5.0)
        .role("button")
        .label(a11y_label)
        .focusable(true)
        .press_on_return()
        .tab_always(true)
        .hover_fill(pal.wash)
        .cursor(Cursor::Pointer)
        .on_press(on_press)
        .child(text(text_label).font(l.font(Text::Note, 540.0)).color(l.foreground))
}

fn download_row(s: &State, l: &Look, pal: &Palette, i: &Item, reduced_motion: bool) -> El {
    let id = i.id;
    let done = i.state == DownloadState::Done;
    let going = matches!(i.state, DownloadState::Going | DownloadState::Paused);
    let paused = i.state == DownloadState::Paused;
    let failed = i.state == DownloadState::Failed;
    let bad = matches!(i.state, DownloadState::Failed | DownloadState::Canceled);
    let previews_pdf = done && preview_url(&i.path, s.config().downloads.preview_pdfs).is_some();

    let tile_icon = if done {
        icon(&icons::CHECK, 15.0).color(pal.bar)
    } else if paused {
        icon(&icons::PAUSE, 15.0).color(pal.soft)
    } else if going {
        icon(&icons::DOWNLOAD, 15.0).color(pal.bar)
    } else if failed {
        icon(&icons::ALERT, 15.0).color(pal.coral)
    } else {
        icon(&icons::CLOSE, 14.0).color(pal.bar)
    };
    let tile = col()
        .size(32.0, 36.0)
        .center()
        .gap(1.0)
        .radius(8.0)
        .fill(pal.wash)
        .shrink_by(0.0)
        .child(tile_icon)
        .child(text(kind(&i.name)).font(l.fixed(8.0, 650.0).tracking(0.2)).color(if l.deep { l.command_tone().ink } else { pal.bar }));

    let path = i.path.clone();
    let close = IconButton::new(l, if going { &icons::CANCEL_CIRCLE } else { &icons::CLOSE }, if going { "Cancel download" } else { "Dismiss" }).small().press(move |s: &mut State, tx: &mut rune::Tx| {
        dismiss(s, id);
        if reduced_motion {
            tx.instant();
        } else {
            tx.animated();
        }
    }).key(format!("download-dismiss-{id}")).mr(-3.0).tab_always(true);

    let name_line = row()
        .key(format!("download-name-{id}"))
        .w_full()
        .gap(4.0)
        .center_y()
        .child(
            text(short_name(&i.name, 22))
                .font(l.font(Text::Detail, 560.0))
                .color(l.foreground)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(close);

    let mut meta = row()
        .key(format!("download-meta-{id}"))
        .w_full()
        .mt(2.0)
        .gap(3.0)
        .min_h(l.tall(18.0))
        .center_y()
        .child(
            text(status_for(s, i))
                .font(l.font(Text::Note, 450.0).features("'tnum' 1"))
                .color(pal.soft)
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );

    if bad && can_retry(s, i) {
        let dl_id = i.id;
        meta = meta.child(
            meta_button(
                l,
                pal,
                format!("download-retry-{id}"),
                "Retry",
                format!("Retry {}", i.name),
                move |s, tx| {
                    retry(s, dl_id);
                    if reduced_motion {
                        tx.instant();
                    } else {
                        tx.animated();
                    }
                },
            )
            .mr(-4.0),
        );
    }
    if done {
        let p = path.clone();
        if previews_pdf {
            let p_prev = path.clone();
            meta = meta
                .child(meta_button(
                    l,
                    pal,
                    format!("download-preview-{id}"),
                    "Preview",
                    format!("Preview {}", i.name),
                    move |s, _tx| open_download(s, &p_prev),
                ))
                .child(
                    meta_button(
                        l,
                        pal,
                        format!("download-finder-{id}"),
                        "Finder",
                        "Show in Finder".into(),
                        move |_s, _tx| reveal(&p),
                    )
                    .mr(-4.0),
                );
        } else {
            meta = meta.child(
                meta_button(
                    l,
                    pal,
                    format!("download-finder-{id}"),
                    if l.t.font.scale > 1.0 { "Finder" } else { "Show in Finder" },
                    "Show in Finder".into(),
                    move |_s, _tx| reveal(&p),
                )
                .mr(-4.0),
            );
        }
    }

    let mut body = col().grow(1.0).min_w(0.0).child(name_line).child(meta);
    if going {
        let frac = if i.total > 0 { (i.received as f32 / i.total as f32).clamp(0.0, 1.0) } else { 0.0 };
        // An unknown size gets a short bar that sits still, not a fake percentage.
        let bar = if i.total > 0 {
            el().h_full().w_frac(frac).radius(2.0).fill(pal.bar)
        } else {
            el().h_full().w(24.0).radius(2.0).fill(pal.bar).opacity(0.6)
        };
        body = body.child(el().key(format!("download-track-{id}")).w_full().h(3.0).mt(5.0).radius(2.0).fill(pal.wash).child(bar));
    }

    let mut r = row()
        .key(format!("download-{id}"))
        .w_full()
        .min_h(l.tall(66.0))
        .py(10.0)
        .gap(9.0)
        .center_y()
        .child(tile)
        .child(body);
    if done {
        // Clicking the finished row previews a PDF in a tab (when enabled) or opens externally.
        let label = if previews_pdf { format!("Preview {}", i.name) } else { format!("Open {}", i.name) };
        r = r.cursor(Cursor::Pointer).label(label).on_press(move |s: &mut State| open_download(s, &path));
    }
    r
}

#[cfg(test)]
mod tests {
    use lointain_engine::tab_page;
    use super::*;

    fn item(received: i64, total: i64, speed: i64, state: DownloadState) -> Item {
        Item {
            id: 1,
            name: "report.pdf".into(),
            path: "/tmp/report.pdf".into(),
            received,
            total,
            speed,
            state,
            started: Instant::now(),
            started_unix: now_unix(),
            url: String::new(),
            private: false,
        }
    }

    #[test]
    fn status_lines() {
        assert_eq!(status(&item(2_400_000, 8_100_000, 1_000_000, DownloadState::Going)), "2.4 of 8.1 MB · 6s");
        assert_eq!(status(&item(48_200_000, 131_000_000, 9_400_000, DownloadState::Going)), "48 of 131 MB · 9s");
        assert_eq!(status(&item(900_000, 131_000_000, 0, DownloadState::Going)), "900 KB of 131.0 MB");
        assert_eq!(status(&item(2_400_000, 0, 0, DownloadState::Going)), "2.4 MB so far");
        assert_eq!(status(&item(0, 6_000_000, 0, DownloadState::Going)), "Starting…");
        assert_eq!(status(&item(8_100_000, 8_100_000, 0, DownloadState::Done)), "8.1 MB");
        assert_eq!(status(&item(0, 0, 0, DownloadState::Done)), "0 bytes");
        assert_eq!(status(&item(5_000_000, 0, 0, DownloadState::Done)), "5.0 MB", "a server that sent no size");
        assert_eq!(status(&item(0, 0, 0, DownloadState::Failed)), "Download failed");
        assert_eq!(status(&item(0, 0, 0, DownloadState::Canceled)), "Canceled");
        assert_eq!(kind("report.pdf"), "PDF");
        assert_eq!(kind("archive.tar.gz"), "GZ");
        assert_eq!(kind("README"), "FILE");
        assert_eq!(short_name("report.pdf", 30), "report.pdf");
        assert_eq!(short_name("Quarterly report, final v2.zip!", 30).chars().count(), 30, "one character over is shortened too");
        let s = short_name("Quarterly report for the board meeting 2026.zip", 30);
        assert_eq!(s.chars().count(), 30);
        assert!(s.ends_with("2026.zip") && s.starts_with("Quarterly report"), "{s}");
        assert_eq!(preview_url("/tmp/My Report.pdf", true), Some("file:///tmp/My%20Report.pdf#navpanes=0".into()));
        assert_eq!(preview_url("/tmp/My Report.PDF", true), Some("file:///tmp/My%20Report.PDF#navpanes=0".into()));
        assert_eq!(preview_url("/tmp/My Report.pdf", false), None);
        assert_eq!(preview_url("/tmp/archive.zip", true), None);
        assert_eq!(preview_url("relative.pdf", true), None);
    }

    #[test]
    fn clear_finished_and_stale_failures_never_cross_private_boundary() {
        let mut s = State::demo();
        let shared_url = "https://example.com/shared.pdf";
        // Seed a normal finished download, a normal running download, and a hidden private failed download.
        on_event(
            &mut s,
            Download {
                id: 1,
                tab: None,
                name: "public-done.zip".into(),
                path: "/tmp/public-done.zip".into(),
                received: 100,
                total: 100,
                speed: 0,
                state: DownloadState::Done,
                url: "https://example.com/public-done.zip".into(),
                private: false,
            },
        );
        on_event(
            &mut s,
            Download {
                id: 2,
                tab: None,
                name: "public-going.zip".into(),
                path: "/tmp/public-going.zip".into(),
                received: 50,
                total: 100,
                speed: 10,
                state: DownloadState::Going,
                url: "https://example.com/public-going.zip".into(),
                private: false,
            },
        );
        on_event(
            &mut s,
            Download {
                id: 3,
                tab: None,
                name: "secret-failed.pdf".into(),
                path: "/tmp/secret-failed.pdf".into(),
                received: 0,
                total: 100,
                speed: 0,
                state: DownloadState::Failed,
                url: shared_url.into(),
                private: true,
            },
        );
        assert!(!s.b.in_private());
        // Clearing finished in normal space clears only id 1, leaving running id 2 and hidden private id 3 + its toast.
        assert!(clear_finished(&mut s));
        assert!(s.downloads.iter().all(|i| i.id != 1), "visible finished download cleared");
        assert!(s.downloads.iter().any(|i| i.id == 2), "running download kept");
        assert!(s.downloads.iter().any(|i| i.id == 3 && i.private), "hidden private finished download preserved");
        assert!(
            s.toast.active_for(true).is_some_and(|t| t.private && t.message.contains("secret-failed.pdf")),
            "hidden private failure toast preserved"
        );
        // Calling clear_finished again in normal space is a no-op (only hidden private finished exists).
        assert!(!clear_finished(&mut s));
        assert!(s.downloads.iter().any(|i| i.id == 3 && i.private));

        // Completing a normal download of the exact same URL must NOT clear the hidden private failure or its toast.
        on_event(
            &mut s,
            Download {
                id: 4,
                tab: None,
                name: "shared.pdf".into(),
                path: "/tmp/shared.pdf".into(),
                received: 100,
                total: 100,
                speed: 0,
                state: DownloadState::Done,
                url: shared_url.into(),
                private: false,
            },
        );
        assert!(s.downloads.iter().any(|i| i.id == 3 && i.private), "normal completion must not remove private failure");
        assert!(
            s.toast.active_for(true).is_some_and(|t| t.private && t.message.contains("secret-failed.pdf")),
            "normal completion must not clear private failure toast"
        );

        // Conversely, a private completion of the same URL clears only the private failure (id 3), not normal rows/toasts.
        on_event(
            &mut s,
            Download {
                id: 5,
                tab: None,
                name: "normal-failed.pdf".into(),
                path: "/tmp/normal-failed.pdf".into(),
                received: 0,
                total: 100,
                speed: 0,
                state: DownloadState::Failed,
                url: shared_url.into(),
                private: false,
            },
        );
        on_event(
            &mut s,
            Download {
                id: 6,
                tab: None,
                name: "shared.pdf".into(),
                path: "/tmp/shared.pdf".into(),
                received: 100,
                total: 100,
                speed: 0,
                state: DownloadState::Done,
                url: shared_url.into(),
                private: true,
            },
        );
        assert!(s.downloads.iter().all(|i| i.id != 3), "private completion clears same-side stale private failure");
        assert!(s.downloads.iter().any(|i| i.id == 5 && !i.private), "private completion must not remove normal failure");
        assert!(
            s.toast.active_for(false).is_some_and(|t| !t.private && t.message.contains("normal-failed.pdf")),
            "private completion must not clear normal failure toast"
        );
    }

    #[test]
    fn grouped_panel_layout_compact_overflow_keyboard_and_reduced_motion() {
        use rune::{App, Env, Key, KeyEvent, Mods};

        let make_state = |private: bool, extra: usize| {
            let mut s = State::demo();
            if private {
                let (p, _) = s.b.open_private("Private");
                let id = s.b.new_tab(p, "https://example.com/").unwrap();
                s.b.tab_mut(id).unwrap().title = "Example".into();
                s.b.tab_mut(id).unwrap().loading = false;
                s.b.select_tab(id).unwrap();
            }
            let at = Instant::now();
            let mk = |id, name: &str, received, total, speed, state| Item {
                id,
                name: name.into(),
                path: format!("/Users/you/Downloads/{name}"),
                received,
                total,
                speed,
                state,
                started: at,
                started_unix: now_unix(),
                url: format!("https://example.com/{name}"),
                private,
            };
            s.downloads = vec![
                mk(1, "Alta Via.gpx", 0, 1_200_000, 0, DownloadState::Failed),
                mk(2, "Trail guide.pdf", 8_100_000, 8_100_000, 0, DownloadState::Done),
                mk(3, "Dolomites.zip", 48_500_000, 131_000_000, 11_800_000, DownloadState::Going),
            ];
            if !private && let Some(jar) = s.b.space_jar(s.b.active_space) {
                s.download_jars.insert(1, jar);
            }
            for k in 0..extra {
                s.downloads.insert(0, mk(10 + k as u32, &format!("archive-{k}.zip"), 1_000_000, 1_000_000, 0, DownloadState::Done));
            }
            s
        };

        // Desktop Air & Private Night: single grouped panel with 2 hairlines and focusable buttons.
        for (label, private) in [("air-desktop", false), ("private-desktop", true)] {
            crate::INITIAL.with(|i| *i.borrow_mut() = Some(make_state(private, 0)));
            let mut rt = App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0);
            let els = rt.elements();
            let find = |key: &str| els.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting).unwrap_or_else(|| panic!("{label}: missing {key}"));
            let sb = find("sidebar").rect;
            let panel = find("downloads-panel").rect;
            assert!(panel[0] >= sb[0] && panel[0] + panel[2] <= sb[0] + sb[2] + 0.5, "{label}: panel inside sidebar");
            assert!(els.iter().any(|e| e.key.as_deref() == Some("download-sep-1")));
            assert!(els.iter().any(|e| e.key.as_deref() == Some("download-sep-2")));
            for btn_key in ["downloads-clear", "download-dismiss-3", "download-preview-2", "download-finder-2", "download-retry-1"] {
                let b = find(btn_key);
                assert_eq!(b.role, "button", "{label}: {btn_key} role");
                assert!(b.focusable, "{label}: {btn_key} must be keyboard focusable");
                assert!(b.rect[0] + b.rect[2] <= sb[0] + sb[2] + 0.5, "{label}: {btn_key} overflows sidebar");
            }
            // Keyboard Enter on Clear finished clears only finished rows (id 1 & 2) and keeps running id 3.
            let clear = find("downloads-clear").rect;
            rt.pointer_move(clear[0] + clear[2] * 0.5, clear[1] + clear[3] * 0.5);
            rt.key(KeyEvent { key: Key::Tab, mods: Mods::default() });
            rt.frame(1.0 / 60.0);
            rt.click("downloads-clear");
            rt.frame(1.0 / 60.0);
            assert_eq!(rt.state.downloads.iter().map(|i| i.id).collect::<Vec<_>>(), vec![3]);
        }

        // Compact 720×480 (with reduced motion): 1 compact row in panel + overflow row + usable tab list.
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(make_state(false, 0)));
        let mut rt = App::new(crate::spec()).headless_runtime((720.0, 480.0), Env::new(true, 1.0));
        rt.set_system_reduced_motion(true);
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        let els = rt.elements();
        let panel = els.iter().find(|e| e.key.as_deref() == Some("downloads-panel")).expect("compact panel");
        let more = els.iter().find(|e| e.key.as_deref() == Some("downloads-more")).expect("compact overflow row");
        // The sidebar's list stays usable.
        let frame = els.iter().find(|e| e.key.as_deref() == Some("sidebar-scroll")).expect("the sidebar's list");
        assert!(frame.rect[3] >= 50.0, "tab list must stay usable at 720x480 (got h={})", frame.rect[3]);
        let tabs = els.iter().find(|e| e.key.as_deref() == Some("tab-list")).expect("tab list");
        assert!(tabs.rect[3] >= rt.state.theme.layout.row_height, "tab list shows at least one whole row (got h={})", tabs.rect[3]);
        assert!(panel.rect[1] + panel.rect[3] < more.rect[1] + 1.0, "overflow row sits below panel");
        assert!(more.label.as_deref().unwrap_or("").contains("2 more"));

        // Overflow at desktop (6 downloads): shows 3 rows + "Show all downloads (3 more)".
        crate::INITIAL.with(|i| *i.borrow_mut() = Some(make_state(false, 3)));
        let mut rt = App::new(crate::spec()).headless_runtime((1320.0, 860.0), Env::new(true, 1.0));
        rt.frame(0.0);
        rt.frame(1.0);
        let more = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("downloads-more")).expect("desktop overflow row");
        assert_eq!(more.label.as_deref(), Some("Show all downloads (3 more)"));
    }

    #[test]
    fn retry_never_borrows_live_tab_from_another_spaces_cookie_jar() {
        let mut s = State::demo();
        let personal = s.b.spaces[0].id;
        let work = s.b.spaces[1].id;
        assert_ne!(s.b.space_jar(personal), s.b.space_jar(work));
        s.b.switch_space(personal).unwrap();
        let personal_tabs: Vec<_> = s.b.tabs.values().filter(|t| t.space == personal).map(|t| t.id).collect();
        for t in personal_tabs {
            let _ = s.b.close_tab(t);
        }
        s.pages.retain_live(|_| false);
        let work_tab = s.b.new_tab(work, "https://work.example/").unwrap();
        s.pages.attach_live(work_tab, s.b.tab_jar(work_tab));
        s.b.switch_space(personal).unwrap();

        let personal_src = s.b.new_tab(personal, "https://bank.example/").unwrap();
        // Close the source tab after recording the download so Personal has no live tab left when
        // retrying, forcing the active-Space fallback (`open_tab`) rather than borrowing Work's tab.
        on_event(
            &mut s,
            Download {
                id: 77,
                tab: Some(personal_src.into()),
                name: "statement.pdf".into(),
                path: "/tmp/statement.pdf".into(),
                received: 0,
                total: 100,
                speed: 0,
                state: DownloadState::Failed,
                url: "https://bank.example/statement.pdf".into(),
                private: false,
            },
        );
        let _ = s.b.close_tab(personal_src);
        let before_tabs = s.b.tabs.len();
        assert!(retry(&mut s, 77));
        assert_eq!(s.b.tabs.len(), before_tabs + 1, "must open a fresh tab in Personal's jar, not reuse Work's tab");
        assert_eq!(s.b.tab_jar(s.b.current().active.unwrap()), s.b.space_jar(personal));

        let personal_tabs: Vec<_> = s.b.tabs.values().filter(|t| t.space == personal).map(|t| t.id).collect();
        for t in personal_tabs {
            let _ = s.b.close_tab(t);
        }
        s.pages.retain_live(|t| s.b.tab(t).is_some());
        s.b.switch_space(work).unwrap();
        // From Work with Personal's tabs closed, Retry switches back to Personal and opens in
        // Personal's jar (never Work's jar, and never silently fails).
        assert!(can_retry(&s, s.downloads.iter().find(|i| i.id == 77).unwrap()));
        assert!(retry(&mut s, 77), "Retry from Work switches to Personal and retries in Personal's jar");
        assert_eq!(s.b.active_space, personal, "must switch to Personal rather than retrying in Work");
        let retry_tab = s.b.current().active.unwrap();
        assert_eq!(s.b.tab_jar(retry_tab), s.b.space_jar(personal));
        assert!(s.pages.is_transient_download(retry_tab), "Retry-opened tab is marked transient");
        on_event(&mut s, Download { id: 1, tab: Some(retry_tab.into()), name: "personal.zip".into(), path: "/tmp/personal.zip".into(), received: 10, total: 10, speed: 0, state: DownloadState::Done, url: "https://personal.example/p.zip".into(), private: false });
        assert!(s.b.tab(retry_tab).is_none(), "transient Retry tab auto-closes once its download begins");
        assert!(s.downloads.iter().any(|i| i.name == "personal.zip" && !i.private), "personal.zip recorded");
        // Mismatched private flag on existing normal id=1 must never overwrite personal.zip.
        on_event(&mut s, Download { id: 1, tab: Some(tab_page(999)), name: "secret-gift.zip".into(), path: "/tmp/secret-gift.zip".into(), received: 10, total: 10, speed: 0, state: DownloadState::Done, url: String::new(), private: true });
        assert!(s.downloads.iter().any(|i| i.name == "personal.zip" && !i.private), "personal.zip preserved");
        assert!(!s.downloads.iter().any(|i| i.name == "secret-gift.zip"), "private collision never leaks to normal row");

        // If the download's Space is archived/gone, can_retry hides Retry and retry refuses.
        let temp_sp = s.b.new_space("Temp");
        let temp_tab = s.b.new_tab(temp_sp, "https://temp.example/").unwrap();
        on_event(
            &mut s,
            Download {
                id: 78,
                tab: Some(temp_tab.into()),
                name: "temp.pdf".into(),
                path: "/tmp/temp.pdf".into(),
                received: 0,
                total: 100,
                speed: 0,
                state: DownloadState::Failed,
                url: "https://temp.example/temp.pdf".into(),
                private: false,
            },
        );
        let _ = s.b.archive_space(temp_sp, 1_700_000_000);
        assert!(!can_retry(&s, s.downloads.iter().find(|i| i.id == 78).unwrap()));
        assert!(!retry(&mut s, 78), "archived Space download must refuse Retry");

        // Cross-Space late first event (F3 & F4): a download initiated in Work's tab whose first
        // Download event arrives after the user switched to Personal must STILL record Work's jar!
        let personal_tab = s.b.new_tab(personal, "https://personal.example/").unwrap();
        s.pages.attach_live(personal_tab, s.b.tab_jar(personal_tab));
        s.b.switch_space(personal).unwrap();
        let (engine, replay) = engine::seam::Replay::shared(vec![]);
        s.engine = engine;
        on_event(
            &mut s,
            Download {
                id: 88,
                tab: Some(work_tab.into()),
                name: "payslip.pdf".into(),
                path: "/tmp/payslip.pdf".into(),
                received: 0,
                total: 100,
                speed: 0,
                state: DownloadState::Failed,
                url: "https://work.example/payslip.pdf".into(),
                private: false,
            },
        );
        assert_eq!(s.download_jars.get(&88).copied(), s.b.space_jar(work), "must bind to originating Work tab's jar");
        // Retrying while on Personal MUST use Work's live tab (Work's jar), NEVER Personal's tab/jar.
        assert!(retry(&mut s, 88));
        assert!(
            replay.borrow().sent.iter().any(|c| matches!(c, engine::Command::StartDownload { tab, url } if *tab == work_tab.into() && url == "https://work.example/payslip.pdf")),
            "retry must target Work's live tab, sent: {:?}",
            replay.borrow().sent
        );
        assert!(
            !replay.borrow().sent.iter().any(|c| matches!(c, engine::Command::StartDownload { tab, .. } if *tab == personal_tab.into())),
            "retry must never target Personal's tab"
        );
        // Back in Work with Work's live tab, retry also succeeds via Work's live tab (no F4 regression).
        s.b.switch_space(work).unwrap();
        assert!(retry(&mut s, 88));

        // Fail-closed on closed/unknown/popup/zero tabs (G2): when a Work tab closes BEFORE the
        // first Download event arrives (or the event comes from a POPUP/unknown/0 tab) while
        // Personal is on screen, NO jar is guessed and retry MUST refuse (never leak to Personal).
        let closed_work_tab = s.b.new_tab(work, "https://work.example/").unwrap();
        let _ = s.b.close_tab(closed_work_tab);
        s.b.switch_space(personal).unwrap();
        let (engine2, replay2) = engine::seam::Replay::shared(vec![]);
        s.engine = engine2;
        for (dl_id, src_tab, label) in [
            (89, Some(closed_work_tab.into()), "closed Work tab"),
            (90, Some(engine::PageKey::Popover), "the extension popup"),
            (91, None, "no page"),
        ] {
            on_event(
                &mut s,
                Download {
                    id: dl_id,
                    tab: src_tab,
                    name: format!("{dl_id}.pdf"),
                    path: format!("/tmp/{dl_id}.pdf"),
                    received: 0,
                    total: 100,
                    speed: 0,
                    state: DownloadState::Failed,
                    url: format!("https://work.example/{dl_id}.pdf"),
                    private: false,
                },
            );
            assert!(!s.download_jars.contains_key(&dl_id), "{label}: must record no jar");
            let item = s.downloads.iter().find(|i| i.id == dl_id).unwrap().clone();
            assert!(!can_retry(&s, &item), "{label}: can_retry must hide dead Retry button");
            assert!(!retry(&mut s, dl_id), "{label}: retry must fail closed");
        }
        assert!(
            replay2.borrow().sent.is_empty(),
            "refused retries must send zero StartDownload commands, got: {:?}",
            replay2.borrow().sent
        );
    }
}
