//! Native local file drag seam for completed downloads.
//!
//! Completed downloaded files that actually exist on disk are exposed as real OS file URL drags
//! (`rune::El::drag_out` -> macOS `NSDraggingSession` with `NSPasteboardTypeFileURL` only).
//!
//! Security and integrity invariants:
//! - Only `DownloadState::Done` items are draggable; running, paused, failed, and canceled items
//!   are never draggable.
//! - Private downloads are never draggable outside Private browsing (`downloads::is_visible`).
//! - The target path must be absolute and exist on disk as a regular file (`metadata().is_file()`).
//! - Only `DragOperation::Copy` is offered (never Move/Delete), so dropping into Finder or an app
//!   never deletes the downloaded file.
//! - `files_only()`: the file and nothing else. Without it Rune offers the path as text too, and a
//!   web page that takes the drop reads it (the person's name is in it) with
//!   `dataTransfer.getData('text/plain')`.
//! - `within_app()` is enabled so same-process CEF page windows (`CefNSWindow` /
//!   `WebContentsViewCocoa`) accept the native file URL drop into web upload areas (`<input
//!   type="file">`, dropzones) without disabling page mouse events (`PagesIgnoreMouse` is never
//!   touched) and without simulating path text or auto-submitting uploads.

use std::path::{Path, PathBuf};

use lointain_engine::DownloadState;
use rune::{Color, DragItem, DragOutcome, El, Tx};

use crate::downloads::{self, Item};
use crate::state::State;

/// Returns the canonical local file path eligible for a native OS file drag, or `None` when
/// the download is hidden by private isolation, not completed, or missing/non-file on disk.
pub fn draggable_path(item: &Item, in_private: bool) -> Option<PathBuf> {
    if !downloads::is_visible(item, in_private) || item.state != DownloadState::Done {
        return None;
    }
    if item.path.is_empty() {
        return None;
    }
    let path = Path::new(&item.path);
    if !path.is_absolute() {
        return None;
    }
    std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some(path.to_path_buf())
}

/// Builds the native OS `rune::DragItem` for `item` when eligible:
/// - carries the local file (macOS `public.file-url`) and never its path as text or as a URL,
/// - offers `Copy` only (never `Move`),
/// - enables `within_app()` so CEF web upload areas inside Lointain accept the drop,
/// - composites the drag snapshot over `backing` so it stays crisp over translucent chrome.
pub fn drag_item(item: &Item, in_private: bool, backing: Color) -> Option<DragItem> {
    let path = draggable_path(item, in_private)?;
    Some(DragItem::new().file(path).files_only().within_app().opaque(backing))
}

/// Attaches the native OS file drag source to a completed download row `el`.
///
/// Never calls `Host::PagesIgnoreMouse(true)`, so live CEF pages keep full hit-testing and
/// native `NSDraggingDestination` delivery while the file is dragged across the page card.
pub fn attach(el: El, id: u32, backing: Color) -> El {
    el.drag_threshold(crate::drag::THRESHOLD)
        .drag_out(move |s: &State| {
            let item = s.downloads.iter().find(|i| i.id == id)?;
            drag_item(item, s.b.in_private(), backing)
        })
        .on_drag_start(move |s: &mut State, tx: &mut Tx| {
            s.downloads_drawer.dragging_id = Some(id);
            tx.instant();
        })
        .on_drag_end(move |s: &mut State, _outcome: DragOutcome, tx: &mut Tx| {
            if s.downloads_drawer.dragging_id == Some(id) {
                s.downloads_drawer.dragging_id = None;
                tx.instant();
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn make_item(path: impl Into<String>, state: DownloadState, private: bool) -> Item {
        Item {
            id: 1,
            name: "sample.pdf".into(),
            path: path.into(),
            received: 1024,
            total: 1024,
            speed: 0,
            state,
            started: Instant::now(),
            started_unix: 1_700_000_000,
            url: "https://example.com/sample.pdf".into(),
            private,
        }
    }

    #[test]
    fn completed_existing_local_file_produces_copy_only_within_app_file_drag() {
        let dir = std::env::temp_dir().join(format!("lointain-file-drag-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("itinerary.pdf");
        std::fs::write(&file, b"%PDF-1.4\n").expect("write temp file");

        let item = make_item(file.to_string_lossy(), DownloadState::Done, false);
        let drag = drag_item(&item, false, Color::WHITE).expect("completed real file must be draggable");
        assert_eq!(drag.paths(), &[file.clone()]);
        assert!(drag.offers(rune::DragOperation::Copy));
        assert!(!drag.allows_move(), "download drag must never offer Move/Delete");
        assert!(drag.drops_within_app(), "must allow drops into same-process CEF page windows");
        assert!(drag.plain_text().is_none(), "must not simulate path text");
        assert!(drag.is_files_only(), "a page that takes the drop must never read the file's path");

        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn incomplete_missing_directory_relative_and_hidden_private_files_are_rejected() {
        let dir = std::env::temp_dir().join(format!("lointain-file-drag-neg-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("partial.zip");
        std::fs::write(&file, b"part").expect("write temp file");
        let path_str = file.to_string_lossy().to_string();

        // Incomplete states must never drag, even if a partial file exists on disk.
        for state in [DownloadState::Going, DownloadState::Paused, DownloadState::Failed, DownloadState::Canceled] {
            let it = make_item(&path_str, state, false);
            assert!(drag_item(&it, false, Color::WHITE).is_none(), "{state:?} must not be draggable");
        }

        // Missing file must not drag.
        let missing = make_item(dir.join("does-not-exist.pdf").to_string_lossy(), DownloadState::Done, false);
        assert!(drag_item(&missing, false, Color::WHITE).is_none());

        // Directory must not drag.
        let folder = make_item(dir.to_string_lossy(), DownloadState::Done, false);
        assert!(drag_item(&folder, false, Color::WHITE).is_none());

        // Relative path must not drag.
        let rel = make_item("relative/report.pdf", DownloadState::Done, false);
        assert!(drag_item(&rel, false, Color::WHITE).is_none());

        // Private completed file must NOT drag in normal mode, MUST drag in private mode.
        let priv_item = make_item(&path_str, DownloadState::Done, true);
        assert!(drag_item(&priv_item, false, Color::WHITE).is_none(), "private file hidden in normal space");
        assert!(drag_item(&priv_item, true, Color::BLACK).is_some(), "private file draggable in private space");

        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&dir);
    }
}
