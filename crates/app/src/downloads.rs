//! Downloads in the sidebar: each one a small card with its name and progress while it runs,
//! then "Show in Finder". Files go straight to ~/Downloads (see the engine's download handler),
//! so Chromium's own download bubble never covers the page.
//!
//! Cut: delete this file and its `mod downloads;` line in lib.rs; in state.rs drop the
//! `downloads` field and the `E::Download` arm; in view.rs drop the `downloads::view` call.
//! Downloads then fall back to Chromium's default handling. To hide the cards but keep the
//! straight-to-folder downloads, set `[downloads] sidebar = false` in config.toml.

use std::time::Instant;

use lointain_engine::{self as engine, Download, DownloadState};
use rune::{Cursor, El, Transition, col, el, icon, row, text};

use crate::icons;
use crate::look::{Edges, Look};
use crate::state::State;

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
    /// Where it came from, for "Try again".
    pub url: String,
    /// True when this download started inside a private browsing session.
    pub private: bool,
}

/// How many cards the sidebar shows at once (newest first); the rest wait their turn. A short
/// window shows one, so the tabs keep their room.
pub fn shown(s: &State) -> usize {
    match s.slot.map(|r| r[1] + r[3]) {
        Some(h) if h < 560.0 => 0,
        Some(h) if h < 640.0 => 1,
        Some(h) if h < 780.0 => 2,
        _ => 3,
    }
}

pub fn on_event(s: &mut State, d: Download) {
    let was_going = s.downloads.iter().find(|i| i.id == d.id).map(|i| i.state == DownloadState::Going);
    match s.downloads.iter_mut().find(|i| i.id == d.id) {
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
            eprintln!("lointain: download started: {}", d.name);
            s.downloads.push(Item { id: d.id, name: d.name, path: d.path, received: d.received, total: d.total, speed: d.speed, state: d.state, started: Instant::now(), url: d.url, private: d.private });
        }
    }
    let now = s.downloads.iter().find(|i| i.id == d.id).map(|i| i.state);
    if was_going == Some(true) && now != Some(DownloadState::Going) { // sweep: allow, logging only: the line printed when a download ends
        eprintln!("lointain: download {:?}: {}", now.unwrap(), s.downloads.iter().find(|i| i.id == d.id).map(|i| i.path.as_str()).unwrap_or(""));
    }
    if was_going != Some(false) && now == Some(DownloadState::Failed) {
        if let Some(item) = s.downloads.iter().find(|i| i.id == d.id).cloned() {
            let msg = format!("Download failed — {}", item.name);
            let mut toast = lointain_core::toast::Toast::error(msg)
                .with_source(lointain_core::toast::ToastSource::Download(item.id))
                .with_private(item.private);
            if !item.url.is_empty() {
                toast = toast.with_action(lointain_core::toast::ToastAction::RetryDownload(item.id));
            }
            s.push_toast(toast);
        }
    } else if was_going == Some(true) && now == Some(DownloadState::Done) {
        if let Some(item) = s.downloads.iter().find(|i| i.id == d.id).cloned() {
            // Clear any older failed download error + dead failed card for the same URL.
            if !item.url.is_empty() {
                let stale_ids: Vec<u32> = s
                    .downloads
                    .iter()
                    .filter(|i| i.id != item.id && i.state == DownloadState::Failed && i.url == item.url)
                    .map(|i| i.id)
                    .collect();
                for old_id in stale_ids {
                    s.toast.clear_source(lointain_core::toast::ToastSource::Download(old_id));
                }
                s.downloads.retain(|i| i.id == item.id || !(i.state == DownloadState::Failed && i.url == item.url));
            }
            let mut toast = lointain_core::toast::Toast::success(format!("Downloaded {}", item.name))
                .with_source(lointain_core::toast::ToastSource::Download(item.id))
                .with_private(item.private);
            if !item.path.is_empty() {
                toast = toast.with_action(lointain_core::toast::ToastAction::RevealDownload(item.id));
            }
            s.push_toast(toast);
        }
    }
}

/// Retries a failed download directly through CEF's `StartDownload` on a live Chromium tab's host
/// (skipping native `lointain://settings` tabs which have no Chromium host, and falling back to
/// `open_tab` only if no live page exists), refusing to leak a private download into a normal
/// space. Clears the old failure toast only after the retry is actually dispatched.
pub fn retry(s: &mut State, id: u32) -> bool {
    let Some(item) = s.downloads.iter().find(|i| i.id == id).cloned() else { return false };
    if item.url.is_empty() || (item.private && !s.b.in_private()) {
        return false;
    }
    let host_tab = s
        .b
        .current()
        .active
        .filter(|&t| !s.is_settings_tab(t) && s.created.contains(&t) && s.b.is_private(t) == item.private)
        .or_else(|| {
            s.b.tabs
                .keys()
                .copied()
                .find(|&t| !s.is_settings_tab(t) && s.created.contains(&t) && s.b.is_private(t) == item.private)
        });
    if let Some(tab) = host_tab {
        s.engine.send(engine::Command::StartDownload { tab: tab.0, url: item.url.clone() });
    } else {
        s.open_tab(&item.url);
    }
    s.toast.clear_source(lointain_core::toast::ToastSource::Download(item.id));
    let toast = lointain_core::toast::Toast::info(format!("Retrying {}…", item.name))
        .with_source(lointain_core::toast::ToastSource::Download(item.id))
        .with_private(item.private);
    s.push_toast(toast);
    true
}

pub fn dismiss(s: &mut State, id: u32) {
    if s.downloads.iter().any(|i| i.id == id && i.state == DownloadState::Going) {
        s.engine.send(engine::Command::CancelDownload(id));
    }
    s.downloads.retain(|i| i.id != id);
    s.toast.clear_source(lointain_core::toast::ToastSource::Download(id));
}

pub fn reveal(path: &str) {
    let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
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
    if let Some(url) = preview_url(path, s.config.downloads.preview_pdfs) {
        let base = url.split('#').next().unwrap_or(&url);
        let existing = {
            let sp = s.b.current();
            sp.pinned
                .iter()
                .chain(sp.tabs.iter())
                .copied()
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

/// The line under the name.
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
        DownloadState::Done => format!("Done · {}", size(i.received.max(i.total))),
        DownloadState::Canceled => "Canceled".into(),
        DownloadState::Failed => "Stopped before the end".into(),
    }
}

/// The file's kind as a short label for its tile: "PDF", "ZIP", "DMG".
fn kind(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_uppercase()).filter(|e| !e.is_empty() && e.len() <= 4).unwrap_or_else(|| "FILE".into())
}

pub fn view(s: &State, l: &Look) -> Option<El> {
    if !s.config.downloads.sidebar {
        return None;
    }
    let visible: Vec<&Item> = s.downloads.iter().filter(|i| !i.private || s.b.in_private()).collect();
    if visible.is_empty() {
        return None;
    }
    let finished = visible.iter().filter(|i| i.state != DownloadState::Going).count();
    let mut head = row()
        .w_full()
        .h(22.0)
        .px(6.0)
        .gap(8.0)
        .center_y()
        .child(el().size(8.0, 8.0).radius(4.0).border(1.5, l.muted))
        .child(text("DOWNLOADS").font(l.label()).color(l.ink.alpha(0.78)))
        .child(rune::spacer());
    if finished > 0 {
        // Aligned with the space header's "5 tabs" above: text at the same inset, no box.
        head = head.child(
            text("Clear finished")
                .font(l.small())
                .color(l.muted)
                .role("button")
                .label("Clear finished downloads")
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    let cleared: Vec<u32> = s.downloads.iter().filter(|i| i.state != DownloadState::Going).map(|i| i.id).collect();
                    s.downloads.retain(|i| i.state == DownloadState::Going);
                    for id in cleared {
                        s.toast.clear_source(lointain_core::toast::ToastSource::Download(id));
                    }
                    tx.animated();
                }),
        );
    }
    let mut list = col().key("downloads").w_full().gap(6.0).child(head);
    let n = shown(s);
    if n == 0 {
        // A very short window: one line for the newest download, so the tabs keep their room.
        let i = visible.last().expect("not empty");
        return Some(
            list.child(
                row()
                    .w_full()
                    .px(6.0)
                    .gap(6.0)
                    .center_y()
                    .role("button")
                    .label("Show all downloads")
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut State| s.open_tab("chrome://downloads")) // sweep: allow, the one-line card shows only in a window too short for the list; same call as the tested Show all row
                    .child(text(short_name(&i.name, 18)).font(l.font(l.size - 1.5, 600.0)).color(l.ink).truncate().min_w(0.0))
                    .child(text(status(i)).font(l.small()).color(l.muted).truncate().grow(1.0).min_w(0.0)),
            ),
        );
    }
    for i in visible.iter().rev().take(n) {
        list = list.child(card(s, l, i));
    }
    let more = visible.len().saturating_sub(n);
    if more > 0 {
        list = list.child(
            text(format!("Show all downloads ({more} more)"))
                .font(l.small())
                .color(l.muted)
                .mx(6.0)
                .role("button")
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State| s.open_tab("chrome://downloads")),
        );
    }
    Some(list)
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

fn card(s: &State, l: &Look, i: &Item) -> El {
    let id = i.id;
    let done = i.state == DownloadState::Done;
    let going = i.state == DownloadState::Going;
    let bad = matches!(i.state, DownloadState::Failed | DownloadState::Canceled);
    let tint = if bad { l.muted } else { l.space };
    let previews_pdf = done && preview_url(&i.path, s.config.downloads.preview_pdfs).is_some();
    let tile = col()
        .size(32.0, 32.0)
        .center()
        .radius(8.0)
        .fill(tint.alpha(0.16))
        .child(if done {
            icon(&icons::CHECK, 14.0).color(tint)
        } else if going {
            icon(&icons::DOWNLOAD, 14.0).color(tint)
        } else {
            icon(&icons::CLOSE, 12.0).color(tint)
        })
        .child(text(kind(&i.name)).font(l.font(7.5, 750.0).tracking(0.3)).color(tint));
    let path = i.path.clone();
    let close = row()
        .size(20.0, 20.0)
        .center()
        .radius(5.0)
        .role("button")
        .label(if going { "Cancel download" } else { "Dismiss" })
        .hover_fill(l.wash(0.10))
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            dismiss(s, id);
            tx.animated();
        })
        .child(icon(&icons::CLOSE, 11.0).color(l.muted));
    // The name has the card's whole width but for the small close button.
    let name = row()
        .w_full()
        .gap(4.0)
        .center_y()
        .child(text(short_name(&i.name, 20)).font(l.font(l.size - 0.5, 600.0)).color(if bad { l.muted } else { l.ink }).truncate().grow(1.0).min_w(0.0))
        .child(close);
    // On finished PDF cards the check icon already indicates Done; showing just the file size
    // leaves room for both "Preview" and "Finder" without truncating the size.
    let sub_text = if previews_pdf { size(i.received.max(i.total)) } else { status(i) };
    let mut line = row().w_full().gap(8.0).center_y().child(text(sub_text).font(l.font(l.size - 2.5, 500.0)).color(l.muted).truncate().grow(1.0).min_w(0.0));
    if bad && !i.url.is_empty() {
        let dl_id = i.id;
        line = line.child(
            text("Retry")
                .font(l.font(l.size - 2.5, 650.0))
                .color(if l.dark { l.accent } else { l.ink.alpha(0.75) })
                .role("button")
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State| {
                    retry(s, dl_id);
                }),
        );
    }
    if done {
        let p = path.clone();
        let action_color = if l.dark { l.accent } else { l.ink.alpha(0.75) };
        if previews_pdf {
            let p_prev = path.clone();
            line = line
                .child(
                    text("Preview")
                        .font(l.font(l.size - 2.5, 650.0))
                        .color(action_color)
                        .role("button")
                        .label(format!("Preview {}", i.name))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut State| open_download(s, &p_prev)),
                )
                .child(
                    row()
                        .gap(3.0)
                        .px(4.0)
                        .h(18.0)
                        .center_y()
                        .radius(4.0)
                        .hover_fill(l.wash(0.10))
                        .cursor(Cursor::Pointer)
                        .role("button")
                        .label("Show in Finder")
                        .on_press(move |_s: &mut State| reveal(&p))
                        .child(icon(&icons::FOLDER, 11.0).color(if l.dark { l.accent } else { l.ink.alpha(0.7) }))
                        .child(text("Finder").font(l.font(l.size - 2.5, 600.0)).color(if l.dark { l.accent } else { l.ink.alpha(0.7) })),
                );
        } else {
            line = line.child(
                row()
                    .gap(4.0)
                    .center_y()
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .label("Show in Finder")
                    .on_press(move |_s: &mut State| reveal(&p))
                    .child(icon(&icons::FOLDER, 11.0).color(if l.dark { l.accent } else { l.ink.alpha(0.7) }))
                    .child(text("Show in Finder").font(l.font(l.size - 2.5, 650.0)).color(action_color)),
            );
        }
    }
    let mut body = col().grow(1.0).min_w(0.0).gap(3.0).child(name).child(line);
    if going {
        let frac = if i.total > 0 { (i.received as f32 / i.total as f32).clamp(0.0, 1.0) } else { 0.0 };
        // An unknown size gets a short bar that sits still, not a fake percentage.
        let bar = if i.total > 0 { el().h_full().w_frac(frac).radius(2.0).fill(l.space) } else { el().h_full().w(24.0).radius(2.0).fill(l.space.alpha(0.6)) };
        body = body.child(el().w_full().h(3.0).mt(2.0).radius(2.0).fill(l.wash(0.10)).child(bar));
    }
    let mut c = row()
        .key(format!("download-{id}"))
        .w_full()
        .padding(8.0)
        .pr(6.0)
        .gap(10.0)
        .center_y()
        .radius(s.theme.radius.control)
        .fill(l.surface)
        .transition(Transition::offset(0.0, 8.0).combined(Transition::opacity()))
        .child(tile)
        .child(body);
    // A finished or failed download steps back: a quieter edge, no shadow.
    c = if bad { c.edge((l.border_notice.0, l.line)) } else { c.edge(l.border_notice).shade(l.shadow_notice) };
    if done {
        // The card itself previews a PDF in a tab (when enabled) or opens the file externally.
        let previews = preview_url(&path, s.config.downloads.preview_pdfs).is_some();
        let label = if previews { format!("Preview {}", i.name) } else { format!("Open {}", i.name) };
        c = c.cursor(Cursor::Pointer).label(label).on_press(move |s: &mut State| open_download(s, &path));
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(received: i64, total: i64, speed: i64, state: DownloadState) -> Item {
        Item { id: 1, name: "report.pdf".into(), path: "/tmp/report.pdf".into(), received, total, speed, state, started: Instant::now(), url: String::new(), private: false }
    }

    #[test]
    fn status_lines() {
        assert_eq!(status(&item(2_400_000, 8_100_000, 1_000_000, DownloadState::Going)), "2.4 of 8.1 MB · 6s");
        assert_eq!(status(&item(48_200_000, 131_000_000, 9_400_000, DownloadState::Going)), "48 of 131 MB · 9s");
        assert_eq!(status(&item(900_000, 131_000_000, 0, DownloadState::Going)), "900 KB of 131.0 MB");
        assert_eq!(status(&item(2_400_000, 0, 0, DownloadState::Going)), "2.4 MB so far");
        assert_eq!(status(&item(0, 6_000_000, 0, DownloadState::Going)), "Starting…");
        assert_eq!(status(&item(8_100_000, 8_100_000, 0, DownloadState::Done)), "Done · 8.1 MB");
        assert_eq!(status(&item(0, 0, 0, DownloadState::Done)), "Done · 0 bytes");
        assert_eq!(status(&item(5_000_000, 0, 0, DownloadState::Done)), "Done · 5.0 MB", "a server that sent no size");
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
}
