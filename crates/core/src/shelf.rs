//! The shelf: what left the sidebar and can come back. Folders and Spaces let go wait in
//! [`Browser::archived_folders`](crate::Browser) and [`Browser::archived`](crate::Browser), which
//! the session saves; closed tabs are [`ClosedTab`]s, kept in memory only.

use crate::model::{ArchiveId, Tab, TabKind};

/// Closed tabs remembered for ⇧⌘T and the shelf, newest kept. In memory only: quitting forgets
/// them, so their number costs no disk, and more would bury the folders and Spaces beside them.
pub const MAX_CLOSED: usize = 100;

/// A tab that was closed, as it was: its address, title, Space and kept origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosedTab {
    /// Its own number: a tab reopened and closed again is another closed tab.
    pub id: u64,
    pub tab: Tab,
    /// Its Space's name when it closed.
    pub space_name: String,
    /// Pinned, kept or regular, as it was.
    pub kind: TabKind,
    /// Only its page closed: a pinned or kept tab whose link is still in the sidebar. Listed for
    /// as long as its page waits with what was typed in it.
    pub row_stays: bool,
    pub closed_at: u64,
    /// The next id the browser would have given then: orders it among folders and Spaces let go
    /// in the same second.
    pub order: u64,
    /// The Undo it was closed with.
    pub offer: u64,
    /// The key of its live page, while one waits (`held.rs` in the app).
    pub page: Option<u64>,
    /// Its Space was let go since: it waits with that Space, and comes back with it.
    pub with_space: Option<ArchiveId>,
}

/// How many days a let-go folder of regular tabs waits before it fades. Kept folders and Spaces
/// wait until the person deletes them.
pub const FADE_DAYS: u64 = 30;
/// How many of them wait at most, the newest kept, so a busy agent cannot fill the session file.
pub const MAX_FADING: usize = 100;

const DAY: u64 = 86_400;

/// Whole days left, rounded up, before what was let go at `at` fades: 0 when its time is up.
/// `None` when `at` was never recorded. A clock set back leaves it its full time.
pub fn fades_in(at: u64, now: u64) -> Option<u64> {
    (at > 0).then(|| (FADE_DAYS * DAY).saturating_sub(now.saturating_sub(at)).div_ceil(DAY))
}
