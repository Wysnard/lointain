//! Sleeping tabs: a tab you have not looked at for a while lets its page go and keeps its place
//! in the sidebar.
//!
//! "Asleep" is a state the app already had: an open tab with no Chromium page (`State::pages`
//! holds the live pages). Tabs restored at launch start that way and get their page the
//! first time they are shown (`State::ensure_engine_tab`). Putting a tab to sleep closes its page
//! and drops its live record from `pages`; waking it is that same lazy path, so the page loads again at
//! the tab's address (scroll position, back history and form input are gone, as after a
//! restart). Nothing here is saved: after a restart every tab but the ones in view is asleep.
//!
//! **In view** is the active tab of the current space and its split partner. Those never sleep.
//! Every other tab with a page counts the time since it left view (a tab opened in the
//! background counts from when it opened), on Rune's clock. A tab becomes eligible to sleep when
//! either (a) it has been out of view for `[tabs] sleep_after` minutes, or (b) the number of
//! awake non-private tabs exceeds `[tabs] max_awake` (default 0 = no limit; opt-in) and the tab has
//! been out of view for at least [`CAP_GRACE_SECS`] (30 s, in least-recently-used order). In
//! both cases the app asks the page whether it is busy (`Command::AskBusy`: playing, in a call,
//! downloading, or holding unsaved form/contenteditable/checkbox/select edits) and puts it to
//! sleep only on a clear "no". Setting `sleep_after = 0` disables automatic sleeping altogether.
//!
//! A tab sent to sleep with no fresh Snapshot (`crate::hover_preview`) hands one over first,
//! while its page still exists, so the sleeping row can show the page as it was left: the page
//! is closed when the capture is answered, or after [`SNAPSHOT_WAIT_SECS`] without an answer.
//!
//! Known limit, accepted: the busy question sees `video` and `audio` elements of the page and
//! of its same-origin frames. A player embedded from another site (a cross-origin frame) is not
//! seen, so such a tab can go to sleep while it plays (`lointain_engine::ask_busy`).
//!
//! The frame loop pays a look at which tabs are in view and one comparison for this ([`poll`]):
//! the rules run again only when the tabs in view changed, a page was made, the setting
//! changed, or the earliest deadline came (a wake is asked for at that time, once).

use std::collections::HashMap;

use lointain_core::TabId;
use lointain_core::url;
use lointain_engine::{Command, TabKey};
use rune::Tx;

use crate::state::State;

/// A tab found busy (or loading, or silent) is looked at again after this long at most.
pub const RECHECK_SECS: f64 = 600.0;

/// How early a deadline may be taken as come: a wake asked for a time may land a hair before
/// it, and no other frame would follow to notice the deadline.
const SLACK_SECS: f64 = 0.05;

/// How long a tab on its way to sleep waits for its last Snapshot. A page that does not hand
/// one over in this time (it is hung, or Chromium draws nothing for it) sleeps without.
pub const SNAPSHOT_WAIT_SECS: f64 = 2.0;

/// Grace period (seconds) a background tab stays awake before the `[tabs] max_awake` working-set
/// cap considers evicting it, so switching tabs or opening background links never discards a
/// freshly left page.
pub const CAP_GRACE_SECS: f64 = 30.0;

/// Active awake-tab cap from `[tabs] max_awake` (0 = no limit), with optional once-cached env
/// override (`LOINTAIN_MAX_AWAKE`) and planted-regression disable (`LOINTAIN_MEM_AUDIT_PLANT=no_cap`).
pub fn effective_max_awake(configured: u32) -> usize {
    if lointain_engine::planted_memory_regression("no_cap") {
        return 0;
    }
    static ENV_CAP: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    if let Some(n) = *ENV_CAP.get_or_init(|| std::env::var("LOINTAIN_MAX_AWAKE").ok().and_then(|v| v.trim().parse().ok())) {
        return n;
    }
    configured as usize
}

/// Active grace period for working-set eviction (defaults to [`CAP_GRACE_SECS`], 30 s).
pub fn cap_grace_secs() -> f64 {
    static ENV_GRACE: std::sync::OnceLock<Option<f64>> = std::sync::OnceLock::new();
    ENV_GRACE
        .get_or_init(|| std::env::var("LOINTAIN_CAP_GRACE_SECS").ok().and_then(|v| v.trim().parse::<f64>().ok()).filter(|&v| v >= 0.0))
        .unwrap_or(CAP_GRACE_SECS)
}

/// The tabs on screen: the current space's active tab and its split partner.
pub type View = [Option<TabId>; 2];

/// What the app keeps for sleeping tabs. All of it is this session's and on Rune's clock.
pub struct Sleep {
    /// A live Chromium is starting (set once by `main`): restored tabs out of view show asleep
    /// from the first frame, before Chromium says it is ready, so they do not dim a moment later.
    pub starting: bool,
    /// The rules must run again at the next poll (a page was made).
    stale: bool,
    /// The clock at the last poll, for "last seen 2 h ago".
    now: f64,
    /// The tabs in view when the rules last ran.
    view: View,
    /// `[tabs] sleep_after` when the rules last ran.
    minutes: u32,
    /// `[tabs] max_awake` when the rules last ran.
    max_awake: u32,
    /// When each tab with a page that is out of view left view (or got its page, out of view).
    away: HashMap<TabId, f64>,
    /// Not before this time: a tab that was due and stayed awake (busy, loading, no answer).
    retry: HashMap<TabId, f64>,
    /// The question a tab's page has not answered yet, by its request number.
    asked: HashMap<TabId, u64>,
    /// Tabs currently asked for sleep due to the `[tabs] max_awake` cap.
    cap_asked: std::collections::HashSet<TabId>,
    /// Tabs the person has viewed at least once this session (unread background links are never
    /// evicted by `[tabs] max_awake` before the person looks at them).
    seen: std::collections::HashSet<TabId>,
    /// Tabs explicitly marked "Keep awake" for this session (never automatically slept).
    pinned_awake: std::collections::HashSet<TabId>,
    /// Tabs that were put to sleep by `[tabs] max_awake` (so their hover card says why).
    slept_by_cap: std::collections::HashSet<TabId>,
    /// Whether the one-time notice toast was already shown when `[tabs] max_awake` slept a tab.
    cap_toast_shown: bool,
    /// Whether the one-time discovery hint was already shown when 15+ tabs were awake with `max_awake = 0`.
    many_awake_hint_shown: bool,
    req: u64,
    /// The earliest time a tab falls due; infinite when none can.
    next: f64,
    /// The deadline a wake was last asked for.
    armed: f64,
    /// When each sleeping tab was last in view. A tab restored asleep has none.
    last_seen: HashMap<TabId, f64>,
    /// Tabs on their way to sleep, waiting for a last Snapshot of their page: the capture
    /// request, and the time after which the tab sleeps without one.
    snapping: HashMap<TabId, (u64, f64)>,
    /// The Snapshot deadline a wake was last asked for.
    snap_armed: f64,
}

impl Default for Sleep {
    fn default() -> Sleep {
        Sleep {
            starting: false,
            stale: true,
            now: 0.0,
            view: [None, None],
            minutes: 0,
            max_awake: 0,
            away: HashMap::new(),
            retry: HashMap::new(),
            asked: HashMap::new(),
            cap_asked: std::collections::HashSet::new(),
            seen: std::collections::HashSet::new(),
            pinned_awake: std::collections::HashSet::new(),
            slept_by_cap: std::collections::HashSet::new(),
            cap_toast_shown: false,
            many_awake_hint_shown: false,
            req: 0,
            next: f64::INFINITY,
            armed: f64::INFINITY,
            last_seen: HashMap::new(),
            snapping: HashMap::new(),
            snap_armed: f64::INFINITY,
        }
    }
}

impl Sleep {
    /// A page was made for `id` (it woke, or it is new): it is asleep no more, and the rules
    /// run at the next poll so a page made out of view starts counting.
    pub fn woke(&mut self, id: TabId) {
        self.last_seen.remove(&id);
        self.cap_asked.remove(&id);
        self.slept_by_cap.remove(&id);
        self.snapping.remove(&id);
        self.asked.remove(&id);
        if self.snapping.is_empty() {
            self.snap_armed = f64::INFINITY;
        }
        self.stale = true;
    }

    /// True when the person explicitly asked to keep `id` awake for this session.
    pub fn is_kept_awake(&self, id: TabId) -> bool {
        self.pinned_awake.contains(&id)
    }

    /// Toggles "Keep awake" for `id` for this session. Returns the new state.
    pub fn toggle_keep_awake(&mut self, id: TabId) -> bool {
        self.stale = true;
        if self.pinned_awake.remove(&id) {
            false
        } else {
            self.pinned_awake.insert(id);
            true
        }
    }

    /// Marks sleep rules stale so the next poll re-evaluates deadlines and the awake-tab cap
    /// (for example when a background tab finishes loading).
    pub fn mark_stale(&mut self) {
        self.stale = true;
    }

    /// Updates sleep bookkeeping when `id`'s live Chromium page goes to sleep: records `last_seen`,
    /// clears pending timers/questions/snapshots, and marks sleep rules stale for next poll.
    pub(crate) fn on_tab_slept(&mut self, id: TabId, clock: f64) {
        let seen = self.away.remove(&id).unwrap_or(clock);
        self.last_seen.insert(id, seen);
        self.retry.remove(&id);
        self.asked.remove(&id);
        self.cap_asked.remove(&id);
        self.snapping.remove(&id);
        if self.snapping.is_empty() {
            self.snap_armed = f64::INFINITY;
        }
        self.now = clock;
        // One tab fewer to wait for: the earliest deadline is worked out again at the next poll.
        self.stale = true;
    }

    /// The tab is gone.
    pub fn forget(&mut self, id: TabId) {
        self.away.remove(&id);
        self.retry.remove(&id);
        self.asked.remove(&id);
        self.cap_asked.remove(&id);
        self.seen.remove(&id);
        self.pinned_awake.remove(&id);
        self.slept_by_cap.remove(&id);
        self.last_seen.remove(&id);
        self.snapping.remove(&id);
        if self.snapping.is_empty() {
            self.snap_armed = f64::INFINITY;
        }
    }

    /// The tab is waiting for its last Snapshot before it sleeps (for tests).
    pub fn is_snapping(&self, id: TabId) -> bool {
        self.snapping.contains_key(&id)
    }

    /// When the earliest tab falls due, if any can (for tests and the debug log).
    pub fn next_deadline(&self) -> Option<f64> {
        self.next.is_finite().then_some(self.next)
    }

    /// The tabs counting toward sleep and since when, for tests.
    pub fn away_since(&self, id: TabId) -> Option<f64> {
        self.away.get(&id).copied()
    }

    /// Says a sleeping tab was last in view at `at`, on Rune's clock (headless scenes and tests).
    pub fn seed_last_seen(&mut self, id: TabId, at: f64) {
        self.last_seen.insert(id, at);
    }

    /// Rune's clock at the last poll.
    pub fn now(&self) -> f64 {
        self.now
    }

    /// When a sleeping tab was last in view, if it was this session.
    pub fn last_seen(&self, id: TabId) -> Option<f64> {
        self.last_seen.get(&id).copied()
    }
}

/// How long after a tab stayed awake it is looked at again: one full interval, or ten minutes,
/// whichever is shorter.
pub fn recheck_secs(minutes: u32) -> f64 {
    (minutes as f64 * 60.0).min(RECHECK_SECS)
}

/// The tabs in view: the current space's active tab and its split partner.
pub fn in_view(s: &State) -> View {
    let sp = s.b.current();
    let Some(active) = sp.active else { return [None, None] };
    [Some(active), sp.split_of(active).and_then(|pair| pair.partner(active))]
}

/// An open tab with no page, in a state where that can read as asleep: an ordinary web tab (not
/// private, not one of Lointain's own pages) of a browser whose Chromium runs or is starting.
/// Without a Chromium (headless scenes) no tab is dormant. A dormant tab in view is not asleep:
/// its page is about to be made ([`is_asleep`] is what the sidebar asks). A tab with a page
/// leaves at the first check, so a sidebar of awake tabs pays one set lookup a row.
pub fn is_dormant(s: &State, id: TabId) -> bool {
    if s.pages.is_live(id) || !(s.engine_live || s.sleep.starting) {
        return false;
    }
    s.b.tab(id).is_some_and(|t| t.open && !url::is_native(&t.url)) && !s.b.is_private(id)
}

/// The tab is asleep: open, out of view, with no page.
pub fn is_asleep(s: &State, id: TabId) -> bool {
    is_dormant(s, id) && !in_view(s).contains(&Some(id))
}

/// "Put to sleep" can take this tab: it has a page, is out of view, is not private, and no
/// running agent drives it (a tab in a folder whose run is still going).
pub fn can_sleep(s: &State, id: TabId) -> bool {
    s.pages.is_live(id) && !s.b.is_private(id) && !in_view(s).contains(&Some(id)) && !agent_drives(s, id)
}

/// The tab is in a folder whose agent run is still going: the agent may be driving its page.
fn agent_drives(s: &State, id: TabId) -> bool {
    crate::agent_task::run_of(s, id).is_some() || s.b.tab(id).and_then(|t| s.b.space(t.space)).and_then(|sp| sp.folder_of(id)).is_some_and(|f| f.agent_running())
}

/// The tabs "Sleep other tabs" would take: every tab of the current space that can sleep.
pub fn others(s: &State) -> Vec<TabId> {
    if s.b.in_private() {
        return vec![];
    }
    s.b.current().ordered().filter(|id| can_sleep(s, *id)).collect()
}

/// Number of open web tabs currently asleep across all non-private spaces.
pub fn asleep_count(s: &State) -> usize {
    s.b.tabs.keys().filter(|&&id| is_asleep(s, id)).count()
}

/// What the Snapshot preview says of a sleeping tab: "Asleep · over awake tab limit",
/// "Asleep · last seen 2 h ago", or just "Asleep" for a tab not seen this session (restored
/// asleep). `None` for a tab that is awake.
pub fn status_line(s: &State, id: TabId) -> Option<String> {
    if !is_asleep(s, id) {
        return None;
    }
    if s.sleep.slept_by_cap.contains(&id) {
        return Some("Asleep · over awake tab limit".into());
    }
    Some(match s.sleep.last_seen.get(&id) {
        Some(at) => format!("Asleep · last seen {}", ago(s.sleep.now - at)),
        None => "Asleep".into(),
    })
}

/// Seconds as "just now", "12 min ago", "2 h ago", "3 d ago".
pub fn ago(secs: f64) -> String {
    let minutes = (secs.max(0.0) / 60.0).floor() as u64;
    match minutes {
        0 => "just now".into(),
        1..=59 => format!("{minutes} min ago"),
        60..=1439 => format!("{} h ago", (minutes as f64 / 60.0).round() as u64),
        _ => format!("{} d ago", (minutes as f64 / 1440.0).round() as u64),
    }
}

/// Lets `id`'s page go now and keeps its row, as sleeping does (a tab whose page must be made
/// again in another cookie jar, `jars.rs`). False when the tab has no page.
pub(crate) fn let_page_go(s: &mut State, id: TabId) -> bool {
    let now = s.sleep.now();
    put_to_sleep(s, id, now)
}

/// Lets `id`'s page go and keeps its row: closes the page, and forgets what belonged to the
/// page (back and forward, a failed load, a typed address). The title, the icon and a cached
/// Snapshot stay. False when the tab has no page.
fn put_to_sleep(s: &mut State, id: TabId, clock: f64) -> bool {
    if s.pages.take_live(id).is_none() {
        return false;
    }
    s.engine.send(Command::CloseTab(id.0));
    let z = &mut s.sleep;
    let seen = z.away.remove(&id).unwrap_or(clock);
    z.last_seen.insert(id, seen);
    z.retry.remove(&id);
    z.asked.remove(&id);
    z.cap_asked.remove(&id);
    z.now = clock;
    // One tab fewer to wait for: the earliest deadline is worked out again at the next poll.
    z.stale = true;
    s.link_status.clear_tab(id);
    crate::find::on_page_gone(s, id);
    s.forget_tab_visits(id);
    s.audio.on_tab_slept(id);
    if let Some(t) = s.b.tab_mut(id) {
        t.loading = false;
    }
    if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
        eprintln!("[sleep] tab={} asleep", id.0);
    }
    true
}

/// What came of sending a tab to sleep.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sent {
    /// The tab has no page to let go.
    No,
    /// Its page is handing over a last Snapshot; the tab sleeps when it has ([`on_snapshot`]),
    /// or after [`SNAPSHOT_WAIT_SECS`] without one.
    Snapping,
    Asleep,
}

/// Sends `id` to sleep. A page with no fresh Snapshot is asked for one first, while it still
/// exists, so the sleeping row has a picture of the page as it was left: the tab sleeps a
/// moment later. Nothing is captured for a page that cannot be (private, failed, loading).
fn send_to_sleep(s: &mut State, id: TabId, clock: f64) -> Sent {
    if !s.pages.is_live(id) {
        return Sent::No;
    }
    if s.sleep.snapping.contains_key(&id) {
        return Sent::Snapping;
    }
    match crate::hover_preview::capture_before_sleep(s, id) {
        Some(request) => {
            s.sleep.snapping.insert(id, (request, clock + SNAPSHOT_WAIT_SECS));
            Sent::Snapping
        }
        None if put_to_sleep(s, id, clock) => Sent::Asleep,
        None => Sent::No,
    }
}

/// Chromium answered capture `request` (with a picture of `bytes` bytes as sent, or not). True when a tab was waiting
/// for it and is now asleep (the row dims). A tab that came into view meanwhile stays awake.
pub fn on_snapshot(s: &mut State, request: u64, ok: bool, bytes: usize, clock: f64) -> bool {
    let Some(id) = s.sleep.snapping.iter().find_map(|(id, (r, _))| (*r == request).then_some(*id)) else { return false };
    s.sleep.snapping.remove(&id);
    if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
        eprintln!("[sleep] tab={} snapshot ok={ok} bytes={bytes}", id.0);
    }
    can_sleep(s, id) && put_to_sleep(s, id, clock)
}

/// Tabs whose last Snapshot did not come in time sleep without it; the others get a wake at
/// their deadline. True when a tab went to sleep.
fn finish_snapping(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    let late: Vec<TabId> = s.sleep.snapping.iter().filter_map(|(id, (_, by))| (*by <= clock + SLACK_SECS).then_some(*id)).collect();
    let mut slept = false;
    for id in late {
        s.sleep.snapping.remove(&id);
        slept |= can_sleep(s, id) && put_to_sleep(s, id, clock);
    }
    let next = s.sleep.snapping.values().map(|(_, by)| *by).fold(f64::INFINITY, f64::min);
    if next.is_finite() && s.sleep.snap_armed != next {
        tx.wake_at(next);
    }
    s.sleep.snap_armed = next;
    slept
}

impl State {
    /// The tab is asleep: open, out of view, with no page (`sleep::is_asleep`).
    pub fn is_asleep(&self, id: TabId) -> bool {
        is_asleep(self, id)
    }

    /// "Put to sleep" on a tab: explicit, so the page is not asked whether it is busy. False
    /// when the tab cannot sleep (it is in view, private, or already has no page). The tab is
    /// asleep at once, or a moment later when its page first hands over a Snapshot.
    pub fn sleep_tab(&mut self, id: TabId, clock: f64) -> bool {
        let slept = can_sleep(self, id) && send_to_sleep(self, id, clock) != Sent::No;
        if slept {
            self.reports.note(self.b.private_space().is_some(), "tab slept");
        }
        slept
    }

    /// "Sleep other tabs": every tab of the current space that can sleep. How many it took.
    pub fn sleep_others(&mut self, clock: f64) -> usize {
        let ids = others(self);
        ids.into_iter().filter(|id| send_to_sleep(self, *id, clock) != Sent::No).count()
    }
}

/// Runs the sleep rules when something they depend on changed or a deadline came. Every other
/// frame this reads which tabs are in view and compares: nothing is sent, nothing redraws, no
/// wake is asked for. It never asks for a redraw itself: a tab dims when its page answers
/// ([`on_busy`]).
pub fn poll(s: &mut State, clock: f64, tx: &mut Tx) -> bool {
    // A tab waiting for its last Snapshot: rare, and gone within two seconds.
    let slept = !s.sleep.snapping.is_empty() && finish_snapping(s, clock, tx);
    let view = in_view(s);
    let minutes = s.config().tabs.sleep_after;
    let max_awake_cfg = s.config().tabs.max_awake;
    s.sleep.now = clock;
    if !s.sleep.stale
        && view == s.sleep.view
        && minutes == s.sleep.minutes
        && max_awake_cfg == s.sleep.max_awake
        && clock + SLACK_SECS < s.sleep.next
    {
        return slept;
    }
    let z = &mut s.sleep;
    if minutes != z.minutes || max_awake_cfg != z.max_awake {
        // A new interval or cap: every tab is judged afresh, a busy one included.
        z.retry.clear();
        z.asked.clear();
        z.cap_asked.clear();
    }
    z.stale = false;
    z.view = view;
    z.minutes = minutes;
    z.max_awake = max_awake_cfg;

    // Remember every tab that has been in view so unread background links are never evicted
    // by `[tabs] max_awake` before the person looks at them.
    for id in view.into_iter().flatten() {
        z.seen.insert(id);
    }
    // A tab with a page counts from the moment it is out of view; one in view counts nothing.
    let pages = &s.pages;
    z.away.retain(|id, _| pages.is_live(*id) && !view.contains(&Some(*id)));
    for id in pages.live_tabs() {
        if !view.contains(&Some(id)) && !z.away.contains_key(&id) && s.b.tab(id).is_some() && !s.b.is_private(id) {
            z.away.insert(id, clock);
        }
    }
    let away = &z.away;
    z.retry.retain(|id, _| away.contains_key(id));
    // A question not answered by the time its page is looked at again is given up: it holds no
    // place among the limit's sleeping tabs, and the page is asked anew.
    let retry = &z.retry;
    z.asked.retain(|id, _| away.contains_key(id) && retry.get(id).is_none_or(|&r| r > clock + SLACK_SECS));
    let asked = &z.asked;
    z.cap_asked.retain(|id| asked.contains_key(id));

    let recheck = if minutes > 0 { recheck_secs(minutes) } else { RECHECK_SECS };
    let mut next = f64::INFINITY;
    if minutes > 0 {
        let interval = minutes as f64 * 60.0;
        let mut due: Vec<TabId> = vec![];
        for (&id, &since) in &z.away {
            if z.pinned_awake.contains(&id) {
                continue;
            }
            let at = z.retry.get(&id).map_or(since + interval, |r| r.max(since + interval));
            if at <= clock + SLACK_SECS {
                due.push(id);
            } else {
                next = next.min(at);
            }
        }
        // In tab order, so the same state always asks in the same order.
        due.sort();
        for id in due {
            // Whatever comes of it, the tab is looked at again after `recheck`: a busy page, a page
            // that never answers and a page still loading all stay awake until then.
            z.retry.insert(id, clock + recheck);
            next = next.min(clock + recheck);
            if s.b.tab(id).is_none_or(|t| t.loading) || s.pages.has_pending(id) {
                continue;
            }
            z.req += 1;
            z.asked.insert(id, z.req);
            s.engine.send(Command::AskBusy { tab: id.0, req: z.req });
        }
    }
    // Awake-tab limit (`[tabs] max_awake`, independent of `sleep_after`): keep at most
    // `max_awake` viewed, non-kept, non-private pages live at once, asking the least-recently-used
    // eligible background tabs (past `cap_grace_secs()`) whether they are busy.
    let max_awake = effective_max_awake(max_awake_cfg);
    if max_awake == 0 && !z.many_awake_hint_shown {
        let awake_web = s.pages.live_tabs().filter(|&id| !s.b.is_private(id)).count();
        if awake_web >= 15 {
            z.many_awake_hint_shown = true;
            let toast = lointain_core::toast::Toast::info(
                "15+ tabs awake — set Tabs kept awake in Settings to save RAM (sleeping tabs reload when opened)",
            )
            .with_action(lointain_core::toast::ToastAction::OpenSettings);
            s.push_toast(toast);
            // Re-borrow `z` below is not needed since `max_awake == 0`.
            s.sleep.next = next;
            if next.is_finite() && s.sleep.armed != next {
                s.sleep.armed = next;
                tx.wake_at(next);
            }
            return slept;
        }
    }
    if max_awake > 0 {
        let grace = cap_grace_secs();
        let is_kept_tab = |id: TabId| {
            s.b.tab(id)
                .and_then(|t| s.b.space(t.space))
                .is_some_and(|sp| sp.is_preserved(id))
        };
        let awake_countable = s
            .pages
            .live_tabs()
            .filter(|&id| {
                !s.b.is_private(id)
                    && !z.snapping.contains_key(&id)
                    && !z.pinned_awake.contains(&id)
                    && !is_kept_tab(id)
                    && (view.contains(&Some(id)) || z.seen.contains(&id))
            })
            .count();
        let in_flight = z.cap_asked.len();
        let excess = awake_countable.saturating_sub(max_awake + in_flight);
        if excess > 0 {
            let mut lru: Vec<(f64, TabId)> = Vec::new();
            for (&id, &since) in &z.away {
                if z.asked.contains_key(&id)
                    || z.snapping.contains_key(&id)
                    || z.pinned_awake.contains(&id)
                    || !z.seen.contains(&id)
                    || is_kept_tab(id)
                {
                    continue;
                }
                if z.retry.get(&id).is_some_and(|&r| r > clock + SLACK_SECS) {
                    continue;
                }
                if s.b.tab(id).is_none_or(|t| t.loading) || s.pages.has_pending(id) {
                    continue;
                }
                if !s.pages.is_live(id) || s.b.is_private(id) || view.contains(&Some(id)) {
                    continue;
                }
                if s.tasks.claim(id).is_some_and(|fid| s.runs.owns(fid))
                    || s.b.tab(id).and_then(|t| s.b.space(t.space)).and_then(|sp| sp.folder_of(id)).is_some_and(|f| f.agent_running()) {
                    continue;
                }
                let ready_at = since + grace;
                if ready_at > clock + SLACK_SECS {
                    next = next.min(ready_at);
                    continue;
                }
                lru.push((since, id));
            }
            lru.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            for (_, id) in lru.into_iter().take(excess) {
                z.retry.insert(id, clock + recheck);
                next = next.min(clock + recheck);
                z.req += 1;
                z.asked.insert(id, z.req);
                z.cap_asked.insert(id);
                s.engine.send(Command::AskBusy { tab: id.0, req: z.req });
            }
        }
    }
    z.next = next;
    if next.is_finite() && z.armed != next {
        z.armed = next;
        tx.wake_at(next);
    }
    slept
}

/// The page's answer to the busy question. Only a "not busy" to the latest question, for a tab
/// that is still due and still out of view, puts the tab to sleep. True when it did (the row
/// dims).
pub fn on_busy(s: &mut State, tab: TabKey, req: u64, busy: bool, clock: f64) -> bool {
    let id = TabId(tab);
    if s.sleep.asked.get(&id) != Some(&req) {
        return false;
    }
    s.sleep.asked.remove(&id);
    let from_cap = s.sleep.cap_asked.remove(&id);
    let minutes = s.config().tabs.sleep_after;
    let time_due = minutes != 0 && s.sleep.away.get(&id).is_some_and(|since| since + minutes as f64 * 60.0 <= clock + SLACK_SECS);
    let max_awake = effective_max_awake(s.config().tabs.max_awake);
    let is_kept = s.b.tab(id).and_then(|t| s.b.space(t.space)).is_some_and(|sp| sp.is_preserved(id));
    let view = in_view(s);
    let awake_countable = s
        .pages
        .live_tabs()
        .filter(|&tid| {
            !s.b.is_private(tid)
                && !s.sleep.snapping.contains_key(&tid)
                && !s.sleep.pinned_awake.contains(&tid)
                && !s.b.tab(tid).and_then(|t| s.b.space(t.space)).is_some_and(|sp| sp.is_preserved(tid))
                && (view.contains(&Some(tid)) || s.sleep.seen.contains(&tid))
        })
        .count();
    let cap_due = from_cap
        && max_awake > 0
        && !is_kept
        && s.sleep.seen.contains(&id)
        && awake_countable > max_awake;
    if busy
        || s.sleep.pinned_awake.contains(&id)
        || !(time_due || cap_due)
        || !can_sleep(s, id)
        || s.b.tab(id).is_none_or(|t| t.loading)
    {
        return false;
    }
    let sent = send_to_sleep(s, id, clock);
    if sent != Sent::No && cap_due && !time_due {
        s.sleep.slept_by_cap.insert(id);
        if !s.sleep.cap_toast_shown {
            s.sleep.cap_toast_shown = true;
            s.notify(format!("Put an idle tab to sleep to stay under {max_awake} awake tabs"));
        }
    }
    sent == Sent::Asleep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ago_reads_in_minutes_hours_and_days() {
        assert_eq!(ago(0.0), "just now");
        assert_eq!(ago(59.0), "just now");
        assert_eq!(ago(60.0), "1 min ago");
        assert_eq!(ago(59.0 * 60.0 + 59.0), "59 min ago");
        assert_eq!(ago(3600.0), "1 h ago");
        assert_eq!(ago(2.0 * 3600.0 + 600.0), "2 h ago");
        assert_eq!(ago(23.0 * 3600.0), "23 h ago");
        assert_eq!(ago(86400.0), "1 d ago");
        assert_eq!(ago(3.0 * 86400.0), "3 d ago");
        assert_eq!(ago(-5.0), "just now");
    }

    #[test]
    fn a_stay_awake_is_checked_again_within_ten_minutes() {
        assert_eq!(recheck_secs(120), 600.0);
        assert_eq!(recheck_secs(30), 600.0);
        assert_eq!(recheck_secs(10), 600.0);
        assert_eq!(recheck_secs(5), 300.0);
        assert_eq!(recheck_secs(1), 60.0);
    }

    /// Without a running (or starting) Chromium no tab reads as asleep, so headless scenes and
    /// the first frames of a test look as before; with one, an open web tab with no page does,
    /// unless it is in view, private, or one of Lointain's own pages.
    #[test]
    fn asleep_is_an_open_web_tab_with_no_page_out_of_view() {
        let mut s = State::demo();
        let active = s.b.current().active.unwrap();
        let regular: Vec<TabId> = s.b.current().tabs.iter().copied().filter(|t| *t != active).collect();
        let (other, third) = (regular[0], regular[1]);
        assert!(!is_asleep(&s, other), "no Chromium: nothing is asleep");
        s.engine_live = true;
        assert!(is_asleep(&s, other));
        assert!(!is_asleep(&s, active), "the tab in view is never asleep");
        assert!(is_dormant(&s, active), "though it has no page yet");
        s.pages.attach_live(other, s.b.tab_jar(other));
        assert!(!is_asleep(&s, other), "a tab with a page is awake");
        assert!(can_sleep(&s, other));
        assert!(!can_sleep(&s, active));
        // A closed kept link is resting, not asleep.
        s.pages.take_live(other);
        s.b.keep_tab(other).unwrap();
        s.b.close_page(other).unwrap();
        assert!(!is_asleep(&s, other));
        // Lointain's own pages have no Chromium page by nature.
        let sp = s.b.active_space;
        let settings = s.b.new_tab(sp, url::SETTINGS_URL).unwrap();
        s.b.select_tab(active).unwrap();
        assert!(!is_asleep(&s, settings));
        // Starting: the same answer before Chromium is ready.
        s.engine_live = false;
        assert!(!is_asleep(&s, third));
        s.sleep.starting = true;
        assert!(is_asleep(&s, third));
        assert!(!is_asleep(&s, active));
    }
}
