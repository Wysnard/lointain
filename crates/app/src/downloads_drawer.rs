//! In-place Downloads sidebar view (approved 11 `downloads.html`, Air & Private Night).
//!
//! Replaces the sidebar in place while keeping the active web page visible:
//! - Back button, `"Tabs"` footer button, or `Esc` returns to the tabs sidebar.
//! - Live search filters visible downloads across `In progress`, `Today`, `Yesterday`, and `Earlier`.
//! - Supports pause/resume (via CEF `DownloadItemCallback`), cancel/dismiss, retry, Reveal in Finder,
//!   and opening the configured Downloads folder in Finder.
//! - Completed local files on disk are draggable via `crate::file_drag` (native macOS file URL
//!   `NSDraggingSession` with `Copy` only and `within_app` enabled for CEF web upload areas and
//!   Finder/external apps), while preserving website input and strict private isolation.

use lointain_engine::DownloadState;
use rune::{Color, Cursor, El, Key, KeyEvent, ScrollSpec, TextEdit, Transition, Tx, col, el, icon, row, spacer, text, text_input};

use crate::downloads::{self, Item};
use crate::file_drag;
use crate::icons;
use crate::look::{Look, color};
use crate::state::State;

pub const SEARCH_KEY: &str = "downloads-search";

/// Transient UI state for the in-place Downloads sidebar view (`State::downloads_drawer`).
#[derive(Clone, Debug, Default)]
pub struct DownloadsDrawerState {
    /// True while the Downloads view replaces the tabs sidebar in place.
    pub open: bool,
    /// Live search input filtering visible downloads by filename.
    pub query: TextEdit,
    /// Download id currently being dragged out via native OS file drag (for 0.45 pulling opacity).
    pub dragging_id: Option<u32>,
    /// Currently hovered download row id (reveals the Show in Finder action button).
    pub hovered_id: Option<u32>,
    /// Currently keyboard-focused download row id (reveals the Show in Finder action button).
    pub focused_id: Option<u32>,
}

impl DownloadsDrawerState {
    pub fn reset_transient(&mut self) {
        self.dragging_id = None;
        self.hovered_id = None;
        self.focused_id = None;
    }

    pub fn clear_search(&mut self) {
        self.query = TextEdit::new("");
    }
}

/// Time/progress grouping for downloads in the sidebar list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DownloadGroup {
    InProgress,
    Today,
    Yesterday,
    Earlier,
}

impl DownloadGroup {
    pub fn heading(self) -> &'static str {
        match self {
            DownloadGroup::InProgress => "IN PROGRESS",
            DownloadGroup::Today => "TODAY",
            DownloadGroup::Yesterday => "YESTERDAY",
            DownloadGroup::Earlier => "EARLIER",
        }
    }
}

/// Assigns `item` to its display group relative to `now_unix` (seconds since UNIX epoch).
pub fn group_of(item: &Item, now_unix: u64) -> DownloadGroup {
    if matches!(item.state, DownloadState::Going | DownloadState::Paused) {
        return DownloadGroup::InProgress;
    }
    const DAY: u64 = 86_400;
    let now_day = now_unix / DAY;
    let item_day = item.started_unix / DAY;
    if item_day >= now_day {
        DownloadGroup::Today
    } else if item_day + 1 == now_day {
        DownloadGroup::Yesterday
    } else {
        DownloadGroup::Earlier
    }
}

/// Filters visible downloads by private isolation and case-insensitive filename query,
/// returning `(DownloadGroup, &Item)` ordered by group (`InProgress`, `Today`, `Yesterday`,
/// `Earlier`) and newest-first within each group.
pub fn grouped_visible<'a>(items: &'a [Item], in_private: bool, query: &str, now_unix: u64) -> Vec<(DownloadGroup, &'a Item)> {
    let q = query.trim().to_ascii_lowercase();
    let mut out: Vec<(DownloadGroup, usize, &'a Item)> = items
        .iter()
        .enumerate()
        .filter(|(_, i)| downloads::is_visible(i, in_private))
        .filter(|(_, i)| q.is_empty() || i.name.to_ascii_lowercase().contains(&q))
        .map(|(idx, i)| (group_of(i, now_unix), idx, i))
        .collect();
    // Group order ascending (`InProgress` first), then newest first (higher index in `State::downloads`).
    out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    out.into_iter().map(|(g, _, i)| (g, i)).collect()
}

/// Short uppercase extension label for the 31×35pt file badge (`"ZIP"`, `"PDF"`, `"TXT"`, `"GPX"`).
pub fn extension_label(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_uppercase())
        .filter(|e| !e.is_empty() && e.len() <= 4)
        .unwrap_or_else(|| "FILE".into())
}

/// Semantic accent colour for the file-type badge label (aligned with `downloads.html` + Private Night).
fn extension_color(ext: &str, dark: bool) -> Color {
    match ext {
        "ZIP" | "GZ" | "TAR" | "7Z" | "DMG" | "PKG" => {
            if dark { color("#E5BC6E") } else { color("#96691C") }
        }
        "PDF" => {
            if dark { color("#F2958B") } else { color("#B64B40") }
        }
        "TXT" | "MD" | "LOG" | "DOC" | "DOCX" | "RS" | "TOML" | "HTML" => {
            if dark { color("#95BCE8") } else { color("#456386") }
        }
        "GPX" | "KML" | "CSV" | "JSON" | "XLS" | "XLSX" => {
            if dark { color("#84CCA3") } else { color("#417A58") }
        }
        "JPG" | "JPEG" | "PNG" | "WEBP" | "GIF" | "SVG" | "HEIC" => {
            if dark { color("#C6B7FF") } else { color("#6B558E") }
        }
        _ => {
            if dark { color("#C4BED9") } else { color("#606269") }
        }
    }
}

#[derive(Clone, Copy)]
struct DrawerPalette {
    paper: Color,
    doc_bg: Color,
    wash: Color,
    line: Color,
    bar: Color,
    coral: Color,
    soft: Color,
}

fn palette(l: &Look) -> DrawerPalette {
    if l.dark {
        DrawerPalette {
            paper: color("#211E2E"),
            doc_bg: color("#2A2539"),
            wash: Color::WHITE.alpha(0.07),
            line: Color::WHITE.alpha(0.11),
            bar: crate::private::mark(l),
            coral: color("#F06449"),
            soft: l.muted,
        }
    } else {
        DrawerPalette {
            paper: Color::WHITE.alpha(0.95),
            doc_bg: Color::WHITE,
            wash: color("#171717").alpha(0.06),
            line: color("#13151B").alpha(0.10),
            bar: color("#202124"),
            coral: color("#B64335"),
            soft: l.muted,
        }
    }
}

fn action_icon_button(
    l: &Look,
    pal: &DrawerPalette,
    key: String,
    glyph: &'static rune::Icon,
    label: &'static str,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let rest = if l.dark { l.ink.alpha(0.80) } else { crate::view::sidebar_icon(l) };
    let mut g = icon(glyph, 14.5).color(rest);
    if !l.dark {
        g = g.group_color(l.ink);
    }
    row()
        .key(key)
        .size(25.0, 26.0)
        .center()
        .radius(6.0)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .tab_always(true)
        .shrink_by(0.0)
        .hover_group()
        .hover_fill(pal.wash)
        .cursor(Cursor::Pointer)
        .help(label)
        .on_press(on_press)
        .child(g)
}

fn disabled_icon_button(
    l: &Look,
    key: String,
    glyph: &'static rune::Icon,
    label: &'static str,
) -> El {
    let rest = if l.dark { l.ink.alpha(0.38) } else { crate::view::sidebar_icon(l).alpha(0.42) };
    row()
        .key(key)
        .size(25.0, 26.0)
        .center()
        .radius(6.0)
        .role("button")
        .label(label)
        .shrink_by(0.0)
        .help(label)
        .child(icon(glyph, 14.5).color(rest))
}

/// Renders the full in-place Downloads sidebar view (`aside#rail` in `downloads.html`),
/// reusing the window's top traffic-light toolbar `top` while replacing tabs with grouped,
/// searchable, draggable downloads.
pub fn view(s: &State, l: &Look, top: El, peeking: bool, reduced_motion: bool) -> El {
    let w = s.theme.layout.sidebar_width;
    let pal = palette(l);
    let in_private = s.b.in_private();
    let now = downloads::now_unix();
    let query = s.downloads_drawer.query.text.as_str();

    let all_visible_count = s.downloads.iter().filter(|i| downloads::is_visible(i, in_private)).count();
    let finished_count = s
        .downloads
        .iter()
        .filter(|i| downloads::is_visible(i, in_private) && !matches!(i.state, DownloadState::Going | DownloadState::Paused))
        .count();
    let grouped = grouped_visible(&s.downloads, in_private, query, now);

    // Titlebar: Back button, "Downloads" heading, Downloads folder in Finder button.
    let titlebar = row()
        .key("downloads-titlebar")
        .w_full()
        .h(34.0)
        .gap(5.0)
        .center_y()
        .child(action_icon_button(
            l,
            &pal,
            "downloads-back".into(),
            &icons::BACK,
            "Back to tabs",
            |s, tx| s.close_downloads_drawer(tx),
        ))
        .child(text("Downloads").font(l.font(15.0, 620.0)).color(l.ink).truncate())
        .child(spacer())
        .child(action_icon_button(
            l,
            &pal,
            "downloads-open-folder".into(),
            &icons::FOLDER,
            "Downloads folder in Finder",
            |s, _tx| downloads::reveal_folder(s),
        ));

    // Search input box.
    let field = text_input(&s.downloads_drawer.query, l.font(12.5, 450.0))
        .key(SEARCH_KEY)
        .single_line()
        .label("Search downloads")
        .placeholder("Search downloads", pal.soft)
        .color(l.ink)
        .caret(l.accent, l.accent.alpha(0.28))
        .grow(1.0)
        .min_w(0.0)
        .h(28.0)
        .align_y(rune::Align::Center)
        .on_edit(|s: &mut State| &mut s.downloads_drawer.query)
        .on_input_change(|_s: &mut State, tx| tx.instant())
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            if s.downloads_drawer.query.preedit().is_some() {
                return false;
            }
            if ev.key == Key::Escape {
                s.close_downloads_drawer(tx);
                return true;
            }
            false
        });

    let mut search_box = row()
        .key("downloads-search-box")
        .w_full()
        .h(32.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(8.0)
        .fill(pal.paper)
        .border(1.0, pal.line)
        .child(icon(&icons::SEARCH, 14.0).color(pal.soft).shrink_by(0.0))
        .child(field);

    if !query.is_empty() {
        search_box = search_box.child(
            row()
                .key("downloads-search-clear")
                .size(20.0, 20.0)
                .center()
                .radius(5.0)
                .role("button")
                .label("Clear search")
                .focusable(true)
                .press_on_return()
                .hover_fill(pal.wash)
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    s.downloads_drawer.clear_search();
                    tx.instant();
                })
                .child(icon(&icons::CLOSE, 11.5).color(pal.soft)),
        );
    }

    // Grouped scrollable file list.
    let mut list_rows: Vec<El> = Vec::new();
    if grouped.is_empty() {
        let msg = if all_visible_count == 0 {
            "No downloads yet"
        } else {
            "No downloads found"
        };
        let sub = if all_visible_count == 0 {
            if in_private {
                "Private downloads stay on your Mac and clear from this list when private browsing ends."
            } else {
                "Files you download appear here and can be dragged into web pages or Finder."
            }
        } else {
            "Try a different filename or clear your search."
        };
        list_rows.push(
            col()
                .key("downloads-empty")
                .w_full()
                .py(28.0)
                .px(8.0)
                .gap(6.0)
                .center()
                .child(icon(&icons::DOWNLOAD, 22.0).color(pal.soft.alpha(0.75)))
                .child(text(msg).font(l.font(13.0, 560.0)).color(l.ink))
                .child(text(sub).font(l.font(11.5, 430.0)).color(pal.soft).wrap()),
        );
    } else {
        let mut last_group: Option<DownloadGroup> = None;
        for (group, item) in grouped {
            if last_group != Some(group) {
                list_rows.push(
                    text(group.heading())
                        .key(format!("dl-group-{:?}", group))
                        .font(l.font(10.0, 600.0).tracking(0.8))
                        .color(pal.soft)
                        .mt(if last_group.is_none() { 4.0 } else { 9.0 })
                        .mb(3.0)
                        .px(6.0),
                );
                last_group = Some(group);
            }
            list_rows.push(file_row(s, l, &pal, item, in_private, reduced_motion));
        }
    }

    let files = col()
        .key("downloads-files")
        .role("region")
        .label("Downloads list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(1.0)
        .scroll(ScrollSpec::default())
        .children(list_rows);

    // Footer: "Tabs" on the left, file count separated in the middle, optional "Clear" on the right.
    let count_label = if all_visible_count == 1 {
        "1 file".to_string()
    } else {
        format!("{all_visible_count} files")
    };
    let tabs_btn = row()
        .key("downloads-tabs-btn")
        .h(28.0)
        .px(6.0)
        .gap(6.0)
        .center_y()
        .radius(7.0)
        .role("button")
        .label("Back to tabs")
        .focusable(true)
        .press_on_return()
        .tab_always(true)
        .hover_group()
        .hover_fill(pal.wash)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut rune::Tx| s.close_downloads_drawer(tx))
        .child(icon(&icons::SIDEBAR, 15.0).color(if l.dark { l.ink.alpha(0.84) } else { crate::view::sidebar_icon(l) }))
        .child(text("Tabs").font(l.font(12.0, 550.0)).color(l.ink));

    let count_el = text(count_label)
        .key("downloads-count")
        .font(l.font(11.0, 400.0).features("'tnum' 1"))
        .color(pal.soft)
        .shrink_by(0.0);

    let mut footer = row()
        .key("downloads-footer")
        .w_full()
        .h(36.0)
        .pt(5.0)
        .gap(6.0)
        .center_y()
        .child(tabs_btn)
        .child(spacer())
        .child(if finished_count > 0 { count_el } else { count_el.pr(6.0) });

    if finished_count > 0 {
        footer = footer.child(spacer()).child(
            row()
                .key("downloads-drawer-clear")
                .h(26.0)
                .px(7.0)
                .center_y()
                .radius(6.0)
                .role("button")
                .label("Clear finished downloads")
                .focusable(true)
                .press_on_return()
                .tab_always(true)
                .hover_fill(pal.wash)
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    if downloads::clear_finished(s) {
                        if reduced_motion {
                            tx.instant();
                        } else {
                            tx.animated();
                        }
                    }
                })
                .child(text("Clear").font(l.font(12.0, 550.0)).color(l.ink)),
        );
    }

    let footer_wrap = col()
        .w_full()
        .child(el().w_full().h(1.0).fill(pal.line))
        .child(footer);

    let mut c = col()
        .key("downloads-sidebar")
        .role("region")
        .label("Downloads")
        .w(w)
        .h_full()
        .px(10.0)
        .pb(if peeking { 6.0 } else { 10.0 })
        .gap(6.0);
    if peeking {
        c = c.pt(8.0);
    } else {
        c = c.child(top);
    }
    c.child(titlebar)
        .child(search_box)
        .child(files)
        .child(footer_wrap)
}

fn file_row(s: &State, l: &Look, pal: &DrawerPalette, item: &Item, in_private: bool, reduced_motion: bool) -> El {
    let id = item.id;
    let done = item.state == DownloadState::Done;
    let going = item.state == DownloadState::Going;
    let paused = item.state == DownloadState::Paused;
    let failed = item.state == DownloadState::Failed;
    let bad = matches!(item.state, DownloadState::Failed | DownloadState::Canceled);
    let draggable = file_drag::draggable_path(item, in_private).is_some();
    let pulling = s.downloads_drawer.dragging_id == Some(id);
    let hovered = s.downloads_drawer.hovered_id == Some(id);
    let focused = s.downloads_drawer.focused_id == Some(id);
    let ext = extension_label(&item.name);
    let ext_col = extension_color(&ext, l.dark);

    let badge = col()
        .size(29.0, 33.0)
        .center()
        .radius(5.0)
        .fill(pal.doc_bg)
        .border(1.0, pal.line)
        .shrink_by(0.0)
        .child(text(ext).font(l.font(9.0, 650.0).tracking(0.2)).color(ext_col));

    let status_text = match item.state {
        DownloadState::Failed => "Failed".to_string(),
        _ => downloads::status_for(s, item),
    };
    let status_color = if failed { pal.coral } else { pal.soft };
    let pending = downloads::pending_op(s, id);

    let mut middle = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.5)
        .child(
            text(downloads::short_name(&item.name, 22))
                .font(l.font(12.5, 500.0))
                .color(l.ink)
                .truncate(),
        )
        .child(
            text(status_text)
                .font(l.font(11.0, 400.0).features("'tnum' 1"))
                .color(status_color)
                .truncate(),
        );

    if going || paused {
        let frac = if item.total > 0 {
            (item.received as f32 / item.total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fill_color = if paused { pal.bar.alpha(0.45) } else { pal.bar };
        let bar = if item.total > 0 {
            el().h_full().w_frac(frac).radius(1.5).fill(fill_color)
        } else {
            el().h_full().w(24.0).radius(1.5).fill(fill_color.alpha(0.65))
        };
        middle = middle.child(
            el()
                .key(format!("dl-progress-{id}"))
                .w_full()
                .h(3.0)
                .mt(3.0)
                .radius(1.5)
                .fill(pal.line)
                .child(bar),
        );
    }

    let mut actions = row().gap(2.0).center_y().shrink_by(0.0);
    if going {
        let pause_btn = if pending == Some(downloads::PendingOp::Pausing) {
            disabled_icon_button(l, format!("dl-pause-{id}"), &icons::PAUSE, "Pausing")
        } else {
            action_icon_button(
                l,
                pal,
                format!("dl-pause-{id}"),
                &icons::PAUSE,
                "Pause",
                move |s, tx| {
                    if downloads::pause(s, id) {
                        tx.instant();
                    }
                },
            )
        };
        actions = actions
            .child(pause_btn)
            .child(action_icon_button(
                l,
                pal,
                format!("dl-dismiss-{id}"),
                &icons::CLOSE,
                "Cancel download",
                move |s, tx| {
                    downloads::dismiss(s, id);
                    if reduced_motion { tx.instant(); } else { tx.animated(); }
                },
            ));
    } else if paused {
        let resume_btn = if pending == Some(downloads::PendingOp::Resuming) {
            disabled_icon_button(l, format!("dl-resume-{id}"), &icons::PLAY, "Resuming")
        } else {
            action_icon_button(
                l,
                pal,
                format!("dl-resume-{id}"),
                &icons::PLAY,
                "Resume",
                move |s, tx| {
                    if downloads::resume(s, id) {
                        tx.instant();
                    }
                },
            )
        };
        actions = actions
            .child(resume_btn)
            .child(action_icon_button(
                l,
                pal,
                format!("dl-dismiss-{id}"),
                &icons::CLOSE,
                "Cancel download",
                move |s, tx| {
                    downloads::dismiss(s, id);
                    if reduced_motion { tx.instant(); } else { tx.animated(); }
                },
            ));
    } else if bad {
        if !item.url.is_empty() && (!item.private || in_private) {
            actions = actions.child(action_icon_button(
                l,
                pal,
                format!("dl-retry-{id}"),
                &icons::RELOAD,
                "Retry",
                move |s, tx| {
                    downloads::retry(s, id);
                    if reduced_motion { tx.instant(); } else { tx.animated(); }
                },
            ));
        }
        actions = actions.child(action_icon_button(
            l,
            pal,
            format!("dl-dismiss-{id}"),
            &icons::CLOSE,
            "Dismiss",
            move |s, tx| {
                downloads::dismiss(s, id);
                if reduced_motion { tx.instant(); } else { tx.animated(); }
            },
        ));
    } else if done && !item.path.is_empty() && (hovered || focused) {
        let p = item.path.clone();
        actions = actions.child(action_icon_button(
            l,
            pal,
            format!("dl-finder-{id}"),
            &icons::FOLDER,
            "Show in Finder",
            move |_s, _tx| downloads::reveal(&p),
        ));
    }

    let a11y_label = if draggable {
        format!("{}, drag to attach or press to open", item.name)
    } else if done {
        format!("{}, completed", item.name)
    } else {
        format!("{}, {}", item.name, downloads::status_for(s, item))
    };

    let mut r = row()
        .key(format!("dl-row-{id}"))
        .w_full()
        .min_h(if going || paused { 48.0 } else { 42.0 })
        .px(6.0)
        .py(if going || paused { 5.0 } else { 4.0 })
        .gap(10.0)
        .center_y()
        .radius(8.0)
        .role("button")
        .label(a11y_label)
        .focusable(true)
        .press_on_return()
        .hover_fill(pal.wash)
        .transition(if reduced_motion {
            Transition::none()
        } else {
            Transition::offset(0.0, 4.0).combined(Transition::opacity())
        })
        .on_hover_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
            if inside {
                if s.downloads_drawer.hovered_id != Some(id) {
                    s.downloads_drawer.hovered_id = Some(id);
                    tx.instant();
                }
            } else if s.downloads_drawer.hovered_id == Some(id) {
                s.downloads_drawer.hovered_id = None;
                tx.instant();
            }
        })
        .on_focus_within_change(move |s: &mut State, inside: bool, tx: &mut Tx| {
            if inside {
                if s.downloads_drawer.focused_id != Some(id) {
                    s.downloads_drawer.focused_id = Some(id);
                    tx.instant();
                }
            } else if s.downloads_drawer.focused_id == Some(id) {
                s.downloads_drawer.focused_id = None;
                tx.instant();
            }
        })
        .child(badge)
        .child(middle)
        .child(actions);

    if pulling {
        r = r.opacity(0.45).cursor(Cursor::Grabbing);
    } else if draggable {
        r = r.cursor(Cursor::Grab);
    } else if done {
        r = r.cursor(Cursor::Pointer);
    }

    if done && !item.path.is_empty() {
        let open_path = item.path.clone();
        r = r.on_press(move |s: &mut State| downloads::open_download(s, &open_path));
    }

    if draggable {
        r = file_drag::attach(r, id, pal.paper);
    }

    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn sample(id: u32, name: &str, state: DownloadState, started_unix: u64, private: bool) -> Item {
        Item {
            id,
            name: name.into(),
            path: format!("/tmp/{name}"),
            received: 100,
            total: 200,
            speed: 10,
            state,
            started: Instant::now(),
            started_unix,
            url: format!("https://example.com/{name}"),
            private,
        }
    }

    #[test]
    fn groups_by_progress_and_day_and_filters_by_query_and_privacy() {
        let now = 20_000 * 86_400 + 3600;
        let yesterday = 19_999 * 86_400 + 3600;
        let earlier = 19_995 * 86_400 + 3600;
        let items = vec![
            sample(1, "Old archive.zip", DownloadState::Done, earlier, false),
            sample(2, "Alta Via.gpx", DownloadState::Failed, yesterday, false),
            sample(3, "Hotel booking.pdf", DownloadState::Done, now, false),
            sample(4, "Trail maps.zip", DownloadState::Going, now, false),
            sample(5, "Paused pack.zip", DownloadState::Paused, now, false),
            sample(6, "Secret itinerary.pdf", DownloadState::Done, now, true),
        ];

        // Normal space excludes private item #6 and orders InProgress -> Today -> Yesterday -> Earlier.
        let normal = grouped_visible(&items, false, "", now);
        let summary: Vec<(DownloadGroup, u32)> = normal.iter().map(|(g, i)| (*g, i.id)).collect();
        assert_eq!(
            summary,
            vec![
                (DownloadGroup::InProgress, 5),
                (DownloadGroup::InProgress, 4),
                (DownloadGroup::Today, 3),
                (DownloadGroup::Yesterday, 2),
                (DownloadGroup::Earlier, 1),
            ]
        );

        // Private space sees private item #6 as well.
        let priv_list = grouped_visible(&items, true, "secret", now);
        assert_eq!(priv_list.len(), 1);
        assert_eq!(priv_list[0].1.id, 6);

        // Normal space search for "secret" returns nothing (no private leak).
        assert!(grouped_visible(&items, false, "secret", now).is_empty());

        // Case-insensitive search matches across groups.
        let zips = grouped_visible(&items, false, "ZIP", now);
        assert_eq!(zips.iter().map(|(_, i)| i.id).collect::<Vec<_>>(), vec![5, 4, 1]);
    }
}
