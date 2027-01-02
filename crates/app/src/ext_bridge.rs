//! Settings → Extensions' line to Chromium's own extension manager.
//!
//! Lointain shows one extension manager, its own (Settings → Extensions), but never decides
//! anything about an extension itself. Chromium's `chrome://extensions` page is loaded once, on
//! first use, under the reserved key [`lointain_engine::PageKey::Manager`], in a window that is never
//! shown and never takes focus. Each change is a DevTools `Runtime.evaluate` on that page
//! calling the API Chromium's page itself uses (`chrome.developerPrivate`, `chrome.management`,
//! built by [`lointain_core::ext_manage::script`]), so Chromium checks it, applies it, saves it
//! in its signed prefs and enforces it. Every call ends with a fresh read, and the screen shows
//! that read ([`Bridge::snapshot`]), never what the person clicked.
//!
//! The flow: [`State::ext_request`] queues an [`ExtOp`]; with no page yet it sends
//! `CreateTab { tab: PageKey::Manager }`; the page's `Loading { loading: false }` makes it ready; one call
//! runs at a time (`Command::Cdp`), and its `CdpResult` answers the request (a toast, or the
//! CLI's reply) and runs the next. A page that closes or crashes fails what was waiting, and the
//! next request opens it again. A call that gets no answer in [`TIMEOUT`] fails too.
//!
//! Two calls need more than a script. Removing an extension makes Chromium ask the person in
//! its own dialog, parented to the manager page's window: for that call the window is laid,
//! invisible and click-through, over Lointain's (`Host::ManagerConsent`), so the dialog shows
//! centred over Lointain while the manager page itself never does, and the call may wait
//! [`ext_manage::PERSON_TIMEOUT_SECS`] for the answer. Loading an unpacked folder makes
//! Chromium ask for the folder through its file dialog, which the engine answers for this page
//! only with the folder the person already picked (`Host::ManagerFolder`): Chromium loads it at
//! once, with its own checks, and keeps it in the profile for the next launch.

use std::collections::VecDeque;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use lointain_core::cli::IpcResponse;
use lointain_core::ext_manage::{self, ExtOp, Snapshot};
use lointain_engine::seam::Host;
use lointain_engine::{Command, PageKey};

use crate::state::State;

/// How long the manager page may take to load, or one call to answer.
pub const TIMEOUT: Duration = Duration::from_secs(20);

/// The manager page, as far as the app knows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    /// Not loaded (never asked for, or it closed or crashed).
    #[default]
    Closed,
    /// Asked for; waiting for its first finished load.
    Loading,
    /// Loaded: calls may run.
    Ready,
}

/// One change waiting for Chromium, and who to tell when it answers.
pub struct Request {
    pub op: ExtOp,
    /// The CLI's connection, waiting for the answer; `None` for a click in Settings.
    pub reply: Option<mpsc::Sender<IpcResponse>>,
}

/// What the app knows of Chromium's extension manager.
#[derive(Default)]
pub struct Bridge {
    pub page: Page,
    queue: VecDeque<Request>,
    /// The call on its way: its DevTools id and when it was sent.
    inflight: Option<(u64, Request)>,
    /// When the page was asked for, or the call sent: what [`poll`] times out.
    since: Option<Instant>,
    /// Chromium's latest read of every extension and the profile's extension settings.
    pub snapshot: Option<Snapshot>,
    /// Chromium's refusal of the last change, or why it could not be asked, until the next one.
    pub error: Option<String>,
    /// macOS's folder picker for Load unpacked, open off the UI thread: its answer.
    pub picker: Option<mpsc::Receiver<Result<Option<String>, ()>>>,
}

impl Bridge {
    /// The change on its way (or next), so its control can say so.
    pub fn busy(&self) -> Option<&ExtOp> {
        self.inflight.as_ref().map(|(_, r)| &r.op).or_else(|| self.queue.front().map(|r| &r.op))
    }

    /// True while something waits for Chromium or for the folder picker: only then does
    /// [`poll`] look.
    pub fn waiting(&self) -> bool {
        self.inflight.is_some() || !self.queue.is_empty() || self.picker.is_some()
    }

    /// True while the Load unpacked folder picker is open.
    pub fn picking(&self) -> bool {
        self.picker.is_some()
    }

    /// True while `op`'s extension has a change on its way.
    pub fn busy_with(&self, id: &str) -> bool {
        self.busy().is_some_and(|op| op.target() == Some(id))
    }
}

impl State {
    /// Asks Chromium to make `op` (or just to read, [`ExtOp::Refresh`]). `reply` gets the answer
    /// (the CLI); without one, the answer shows as a toast and in Settings.
    pub fn ext_request(&mut self, op: ExtOp, reply: Option<mpsc::Sender<IpcResponse>>) {
        if let Err(e) = op.validate() {
            fail(self, Request { op, reply }, &e);
            return;
        }
        // Developer mode asked for just before (Load unpacked turns it on first) counts.
        let dev_coming = self.ext_bridge.inflight.iter().map(|(_, r)| &r.op).chain(self.ext_bridge.queue.iter().map(|r| &r.op)).any(|o| *o == ExtOp::SetDeveloperMode(true));
        if op.needs_developer_mode() && !dev_coming && self.ext_bridge.snapshot.as_ref().is_some_and(|s| !s.developer_mode) {
            fail(self, Request { op, reply }, "Turn on Developer mode first");
            return;
        }
        if !self.engine_live {
            fail(self, Request { op, reply }, "Chromium is not running yet");
            return;
        }
        // A read already waiting answers this one too.
        if op == ExtOp::Refresh && reply.is_none() && self.ext_bridge.queue.iter().any(|r| r.op == ExtOp::Refresh) {
            return;
        }
        self.ext_bridge.queue.push_back(Request { op, reply });
        pump(self);
    }

    /// Asks Chromium for a fresh read when Settings → Extensions comes on screen, so what it
    /// shows is Chromium's state now (an install from the Web Store, a change by policy).
    pub fn ext_refresh(&mut self) {
        if self.engine_live {
            self.ext_request(ExtOp::Refresh, None);
        }
    }

    /// The watcher saw the profile's extensions change (an install from the Web Store, a change
    /// by policy, files gone while Chromium runs): takes in what it read, and asks Chromium for
    /// a fresh read. Once Chromium has been read, every change asks again, whatever tab is in
    /// front: an extension is added from the store's tab, with Settings open behind or beside
    /// it, and an old read would also keep one turned on again out of the dock. True when the
    /// extensions shown changed.
    pub fn extensions_changed_on_disk(&mut self, scanned: Option<crate::extensions::DiskSnapshot>) -> bool {
        let (reloaded, needs_refresh) = match scanned {
            Some(snap) => self.apply_extension_snapshot(snap),
            None => self.reload_extensions_checked(),
        };
        let on_screen = self.settings_active() && self.settings.section == crate::settings::Section::Extensions;
        if needs_refresh || self.ext_bridge.snapshot.is_some() || (reloaded && on_screen) {
            self.ext_refresh();
        }
        reloaded
    }
}

/// Sends what can go now: the page when there is none, else the next call when none is out.
fn pump(s: &mut State) {
    match s.ext_bridge.page {
        Page::Closed => {
            if s.ext_bridge.queue.is_empty() {
                return;
            }
            s.ext_bridge.page = Page::Loading;
            s.ext_bridge.since = Some(Instant::now());
            s.engine.send(Command::CreateTab { tab: PageKey::Manager, url: ext_manage::MANAGER_URL.into(), jar: 0 });
        }
        Page::Loading => {}
        Page::Ready => {
            if s.ext_bridge.inflight.is_some() {
                return;
            }
            let Some(req) = s.ext_bridge.queue.pop_front() else { return };
            if let ExtOp::LoadUnpacked { path } = &req.op {
                s.engine.host(Host::ManagerFolder(Some(path.into())));
            }
            if req.op.waits_for_person() {
                s.engine.host(Host::ManagerConsent(true));
            }
            let id = crate::ipc::next_cdp_id();
            s.engine.send(Command::Cdp { id, tab: PageKey::Manager, method: "Runtime.evaluate".into(), params: ext_manage::eval_params(&req.op) });
            s.ext_bridge.inflight = Some((id, req));
            s.ext_bridge.since = Some(Instant::now());
        }
    }
}

/// Answers `req` with `msg` as a failure: the CLI's connection, or a toast and Settings' line.
fn fail(s: &mut State, req: Request, msg: &str) {
    if let ExtOp::Uninstall { id } = &req.op
        && s.ext_manager.removing.as_deref() == Some(id.as_str())
    {
        s.ext_manager.removing = None;
    }
    match req.reply {
        Some(r) => {
            let _ = r.send(IpcResponse::err(msg));
        }
        None => {
            // A read nobody asked for out loud fails quietly: Settings keeps what it showed.
            if req.op != ExtOp::Refresh {
                s.notify(msg);
            }
            s.ext_bridge.error = Some(msg.to_string());
        }
    }
    s.dirty = true;
}

/// An engine event about the manager page. True when the screen changed. Called by
/// `State::on_engine` for every event whose tab is [`PageKey::Manager`], which no Lointain tab uses.
pub fn on_event(s: &mut State, e: &lointain_engine::Event) -> bool {
    use lointain_engine::Event as E;
    match e {
        E::Loading { loading: false, .. } if s.ext_bridge.page == Page::Loading => {
            s.ext_bridge.page = Page::Ready;
            s.ext_bridge.since = None;
            pump(s);
            false
        }
        E::CdpResult { id, ok, result, .. } => on_answer(s, *id, *ok, result),
        E::Closed(_) | E::Crashed(_) | E::CrashedDetail { .. } | E::LoadFailed(..) => {
            closed(s, "Chromium's extension manager stopped; try again");
            true
        }
        _ => false,
    }
}

/// The page is gone: what waited fails, and the next request opens it again.
fn closed(s: &mut State, why: &str) {
    s.ext_bridge.page = Page::Closed;
    s.ext_bridge.since = None;
    if let Some((_, req)) = s.ext_bridge.inflight.take() {
        settle(s, &req.op);
        fail(s, req, why);
    }
    for req in std::mem::take(&mut s.ext_bridge.queue) {
        fail(s, req, why);
    }
}

fn on_answer(s: &mut State, id: u64, ok: bool, result: &str) -> bool {
    let Some((want, _)) = &s.ext_bridge.inflight else { return false };
    if *want != id {
        return false;
    }
    let (_, req) = s.ext_bridge.inflight.take().expect("checked above");
    s.ext_bridge.since = None;
    settle(s, &req.op);
    match ext_manage::parse_answer(ok, result) {
        Err(e) => fail(s, req, &format!("Chromium could not do it: {e}")),
        Ok(answer) => {
            let old = s.ext_bridge.snapshot.as_ref();
            let name = match &req.op {
                // The one Chromium did not have before.
                ExtOp::LoadUnpacked { .. } => answer.snapshot.items.iter().find(|i| old.is_none_or(|o| o.item(&i.id).is_none())),
                op => op.target().and_then(|t| answer.snapshot.item(t).or_else(|| old.and_then(|o| o.item(t)))),
            }
            .map(|i| i.name.clone())
            .unwrap_or_else(|| "the extension".into());
            let removed = match &req.op {
                ExtOp::Uninstall { id } if answer.error.is_none() && answer.snapshot.item(id).is_none() => Some(id.clone()),
                _ => None,
            };
            s.ext_bridge.snapshot = Some(answer.snapshot);
            s.mirror_snapshot();
            if let Some(id) = removed {
                // A startup folder would load it again at the next launch: it leaves config.toml.
                for raw in crate::ext_manager::startup_folders_of(s, &id) {
                    crate::ext_manager::forget_unpacked(s, &raw);
                }
            }
            after_change(s, &req.op);
            match answer.error {
                // The person said no in Chromium's dialog: nothing went wrong.
                Some(e) if matches!(req.op, ExtOp::Uninstall { .. }) && e.to_ascii_lowercase().contains("cancel") => {
                    let msg = format!("Kept {name}");
                    match req.reply {
                        Some(r) => {
                            let _ = r.send(IpcResponse::err(format!("{msg}: removal cancelled in Chromium's dialog")));
                        }
                        None => s.notify(&msg),
                    }
                    s.ext_bridge.error = None;
                }
                Some(e) => fail(s, req, &e),
                None => {
                    s.ext_bridge.error = None;
                    let msg = req.op.done_message(&name);
                    match req.reply {
                        Some(r) => {
                            let _ = r.send(IpcResponse::ok(serde_json::json!({
                                "done": msg,
                                "snapshot": s.ext_bridge.snapshot,
                            })));
                        }
                        None if req.op != ExtOp::Refresh => s.notify_success(&msg),
                        None => {}
                    }
                }
            }
        }
    }
    s.dirty = true;
    pump(s);
    true
}

/// Puts back what a call needed around it: the manager window behind its dialog, the folder
/// for its file dialog, the removal Settings showed as asked.
fn settle(s: &mut State, op: &ExtOp) {
    if op.waits_for_person() {
        s.engine.host(Host::ManagerConsent(false));
    }
    if matches!(op, ExtOp::LoadUnpacked { .. }) {
        s.engine.host(Host::ManagerFolder(None));
    }
    if let ExtOp::Uninstall { id } = op
        && s.ext_manager.removing.as_deref() == Some(id.as_str())
    {
        s.ext_manager.removing = None;
    }
}

/// Brings the rest of the app in line with Chromium's new read: the dock shows only what is
/// on, a removed extension's open details and its confirmation go (removed on its store page,
/// say), a removed or turned-off extension's popup closes.
fn after_change(s: &mut State, _op: &ExtOp) {
    if s.dir.as_os_str() != "/nonexistent" && s.reload_extensions() {
        s.dirty = true;
    }
    filter_to_enabled(s);
    let gone = |id: &Option<String>, s: &State| id.as_deref().is_some_and(|id| s.ext_bridge.snapshot.as_ref().is_some_and(|x| x.item(id).is_none()));
    if gone(&s.ext_manager.expanded, s) {
        s.ext_manager.expanded = None;
    }
    if gone(&s.ext_manager.recording_shortcut.as_ref().map(|(id, _)| id.clone()), s) {
        s.ext_manager.recording_shortcut = None;
    }
    if let Some(p) = s.popover.clone()
        && !s.extensions.iter().any(|e| e.id == p)
    {
        s.engine.send(Command::ClosePopover);
        s.popover = None;
    }
}

/// Keeps out of the dock what Chromium says is off (a startup extension from `config.toml` is
/// read from its folder, which says nothing about whether it is on).
pub fn filter_to_enabled(s: &mut State) {
    if let Some(snap) = &s.ext_bridge.snapshot {
        s.extensions.retain(|e| snap.item(&e.id).is_none_or(|i| i.enabled()));
    }
}

/// Fails a page that never loaded or a call that never came back. Looks at the clock only
/// while something waits, so idle frames cost nothing.
pub fn poll(s: &mut State) -> bool {
    if let Some(rx) = &s.ext_bridge.picker {
        match rx.try_recv() {
            Ok(picked) => {
                s.ext_bridge.picker = None;
                crate::ext_manager::picked_folder(s, picked);
                return true;
            }
            Err(mpsc::TryRecvError::Disconnected) => s.ext_bridge.picker = None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
    }
    if !(s.ext_bridge.inflight.is_some() || !s.ext_bridge.queue.is_empty()) && s.ext_bridge.page != Page::Loading {
        return false;
    }
    let Some(since) = s.ext_bridge.since else { return false };
    let limit = match &s.ext_bridge.inflight {
        Some((_, r)) if r.op.waits_for_person() => Duration::from_secs(ext_manage::PERSON_TIMEOUT_SECS),
        _ => TIMEOUT,
    };
    if since.elapsed() < limit {
        return false;
    }
    if s.ext_bridge.page != Page::Closed {
        // Close the hidden manager page in every state (Loading or Ready, including unanswered
        // Chromium dialogs) so a timed-out request never leaks a hung PageKey::Manager tab.
        s.engine.send(Command::CloseTab(PageKey::Manager));
    }
    closed(s, "Chromium's extension manager did not answer in time");
    true
}

/// Time until the current extension-bridge timeout, if something is waiting.
pub fn wake_in(s: &State) -> Option<Duration> {
    if !(s.ext_bridge.inflight.is_some() || !s.ext_bridge.queue.is_empty()) && s.ext_bridge.page != Page::Loading {
        return None;
    }
    let since = s.ext_bridge.since?;
    let limit = match &s.ext_bridge.inflight {
        Some((_, r)) if r.op.waits_for_person() => Duration::from_secs(ext_manage::PERSON_TIMEOUT_SECS),
        _ => TIMEOUT,
    };
    Some(limit.saturating_sub(since.elapsed()).max(Duration::from_millis(50)))
}

// ---- The Chromium side, checked hidden ------------------------------------------------------

/// `lointain --check-ext-api`: runs the very calls Settings makes against real Chromium, hidden
/// (no window, no focus), on the unpacked extension in `LOINTAIN_HIDDEN_EXTENSIONS` (named
/// "Lointain Probe"), and checks Chromium did each one. Each line says what was checked.
/// `scripts/check-ext-api.sh` runs it after `scripts/bundle.sh`.
#[cfg(target_os = "macos")]
pub fn check_chromium(engine: &mut dyn lointain_engine::Engine, turn: &mut dyn FnMut()) -> Result<Vec<String>, String> {
    use lointain_core::ext_manage::HostAccess;
    use lointain_engine::Event as E;

    let deadline = |secs: u64| Instant::now() + Duration::from_secs(secs);
    let until = deadline(30);
    while !engine.ready() {
        if Instant::now() > until {
            return Err("Chromium did not start".into());
        }
        turn();
    }
    engine.send(Command::CreateTab { tab: PageKey::Manager, url: ext_manage::MANAGER_URL.into(), jar: 0 });
    let until = deadline(30);
    'load: loop {
        if Instant::now() > until {
            return Err("chrome://extensions did not load".into());
        }
        turn();
        for e in engine.take_events() {
            if matches!(e, E::Loading { tab: PageKey::Manager, loading: false, .. }) {
                break 'load;
            }
        }
    }
    let mut p = Probe { engine, turn, lines: vec![] };
    let probe = |a: &ext_manage::Answer| a.snapshot.items.iter().find(|i| i.name == "Lointain Probe").cloned();
    let item = |a: &ext_manage::Answer| probe(a).unwrap_or_default();
    let first = p.run(ExtOp::Refresh)?;
    let it = probe(&first).ok_or("the probe extension is not loaded (LOINTAIN_HIDDEN_EXTENSIONS)")?;
    let id = it.id.clone();
    p.lines.push(format!("read: {} {} {} host access {:?}", it.name, it.version, it.state, it.host_access));
    p.expect("developer mode on", ExtOp::SetDeveloperMode(true), &|a| a.snapshot.developer_mode)?;
    p.expect("site access on click", ExtOp::SetHostAccess { id: id.clone(), access: HostAccess::OnClick }, &|a| {
        item(a).host_access == Some(HostAccess::OnClick) && item(a).granted_sites().is_empty()
    })?;
    let site = ext_manage::site_pattern("example.com").expect("a site");
    p.expect("allow example.com", ExtOp::AllowSite { id: id.clone(), site: site.clone() }, &|a| {
        item(a).host_access == Some(HostAccess::OnSpecificSites) && item(a).hosts.iter().any(|h| h.granted && h.site.contains("example.com"))
    })?;
    p.expect("revoke example.com", ExtOp::RevokeSite { id: id.clone(), site }, &|a| {
        !item(a).hosts.iter().any(|h| h.granted && h.site.contains("example.com"))
    })?;
    p.expect("site access on all sites", ExtOp::SetHostAccess { id: id.clone(), access: HostAccess::OnAllSites }, &|a| {
        item(a).host_access == Some(HostAccess::OnAllSites)
    })?;
    p.expect("allowed in private", ExtOp::SetIncognito { id: id.clone(), on: true }, &|a| item(a).incognito.on)?;
    p.expect("file access off", ExtOp::SetFileAccess { id: id.clone(), on: false }, &|a| !item(a).file_access.on)?;
    p.expect("collect errors", ExtOp::SetErrorCollection { id: id.clone(), on: true }, &|a| item(a).error_collection.on)?;
    p.expect("turn off", ExtOp::SetEnabled { id: id.clone(), on: false }, &|a| item(a).state == "DISABLED")?;
    p.expect("turn on", ExtOp::SetEnabled { id: id.clone(), on: true }, &|a| item(a).enabled())?;
    p.expect("reload", ExtOp::Reload { id: id.clone() }, &|a| item(a).enabled())?;

    // Keyboard shortcuts: the manifest's, then set, made global and back, and cleared.
    let cmd = |a: &ext_manage::Answer, name: &str| item(a).commands.into_iter().find(|c| c.name == name).unwrap_or_default();
    let a = p.run(ExtOp::Refresh)?;
    let popup = cmd(&a, "_execute_action");
    if ext_manage::parse_keybinding(&popup.keybinding).as_deref() != Some("Command+Shift+Y") || !popup.action {
        return Err(format!("read shortcuts: the manifest's Ctrl+Shift+Y should be ⌘⇧Y on the popup: {:?}", item(&a).commands));
    }
    p.lines.push(format!("ok   read shortcuts: {}", item(&a).commands.iter().map(|c| format!("{}={}", c.name, c.keybinding)).collect::<Vec<_>>().join(", ")));
    let keys = ext_manage::parse_keybinding("alt+shift+8").expect("a shortcut");
    p.expect("set a shortcut", ExtOp::SetShortcut { id: id.clone(), command: "probe-ping".into(), keybinding: keys.clone() }, &|a| ext_manage::parse_keybinding(&cmd(a, "probe-ping").keybinding).as_deref() == Some(keys.as_str()))?;
    p.expect("shortcut everywhere", ExtOp::SetShortcutScope { id: id.clone(), command: "probe-ping".into(), global: true }, &|a| cmd(a, "probe-ping").global)?;
    p.expect("shortcut in Lointain only", ExtOp::SetShortcutScope { id: id.clone(), command: "probe-ping".into(), global: false }, &|a| !cmd(a, "probe-ping").global)?;
    p.expect("clear a shortcut", ExtOp::SetShortcut { id: id.clone(), command: "probe-ping".into(), keybinding: String::new() }, &|a| cmd(a, "probe-ping").keybinding.is_empty())?;

    // Load unpacked: Chromium's own call, its folder dialog answered by the engine.
    let two_dir = std::env::var("LOINTAIN_HIDDEN_LOAD").map_err(|_| "LOINTAIN_HIDDEN_LOAD names no folder to load".to_string())?;
    let two = |a: &ext_manage::Answer| a.snapshot.items.iter().find(|i| i.name == "Lointain Probe Two").cloned();
    let a = p.run(ExtOp::LoadUnpacked { path: two_dir.clone() })?;
    if let Some(e) = &a.error {
        return Err(format!("load unpacked: Chromium refused: {e}"));
    }
    let loaded = two(&a).ok_or_else(|| format!("load unpacked: {two_dir} is not in Chromium's read"))?;
    if !(loaded.enabled() && loaded.unpacked()) {
        return Err(format!("load unpacked: loaded but {} / {}", loaded.state, loaded.location));
    }
    p.lines.push(format!("ok   load unpacked now (no restart): {} {} {}", loaded.name, loaded.state, loaded.location));
    // A folder that is no extension comes back as Chromium's refusal.
    match p.run(ExtOp::LoadUnpacked { path: "/nonexistent-lointain-probe".into() }) {
        Ok(a) if a.error.is_some() => p.lines.push(format!("ok   a folder that is not an extension is refused: {}", a.error.unwrap_or_default())),
        other => return Err(format!("load unpacked of no extension should be refused: {other:?}")),
    }

    // Removal: Chromium never removes without the person. Without a gesture it refuses;
    // with one it shows its dialog and waits (here nobody answers, so it is still asking).
    let quoted = serde_json::to_string(&loaded.id).unwrap_or_default();
    // The calls above carried the person's gesture; Chromium counts one for about 5 s.
    let calm = Instant::now() + Duration::from_secs(7);
    while Instant::now() < calm {
        (p.turn)();
    }
    let no_gesture = serde_json::json!({
        "expression": format!("chrome.management.uninstall({quoted}, {{showConfirmDialog: false}}).then(() => 'removed', (e) => 'refused: ' + e.message)"),
        "returnByValue": true, "awaitPromise": true,
    })
    .to_string();
    let (_, r) = p.call(no_gesture, "remove without a gesture")?;
    if !r.contains("refused") || !r.to_ascii_lowercase().contains("gesture") {
        return Err(format!("remove without a gesture: Chromium did not refuse: {r}"));
    }
    p.lines.push("ok   remove without the person's gesture: Chromium refuses".into());
    let asking = serde_json::json!({
        "expression": format!(
            "Promise.race([chrome.management.uninstall({quoted}, {{showConfirmDialog: true}}).then(() => 'removed', (e) => 'refused: ' + e.message), \
             new Promise((r) => setTimeout(() => r('asking'), 2000))])"
        ),
        "returnByValue": true, "awaitPromise": true, "userGesture": true,
    })
    .to_string();
    let (_, r) = p.call(asking, "remove with a gesture")?;
    if !r.contains("\"asking\"") {
        return Err(format!("remove: Chromium should ask the person and wait, it answered {r}"));
    }
    let a = p.run(ExtOp::Refresh)?;
    if two(&a).is_none() {
        return Err("remove: the extension went without the person's yes".into());
    }
    p.lines.push("ok   remove with a gesture: Chromium shows its own confirmation and waits; nothing removed".into());
    p.expect("developer mode off", ExtOp::SetDeveloperMode(false), &|a| !a.snapshot.developer_mode)?;
    Ok(p.lines)
}

/// The hidden check's line to the manager page.
#[cfg(target_os = "macos")]
struct Probe<'a> {
    engine: &'a mut dyn lointain_engine::Engine,
    turn: &'a mut dyn FnMut(),
    lines: Vec<String>,
}

#[cfg(target_os = "macos")]
impl Probe<'_> {
    /// One DevTools call on the manager page: Chromium's (ok, result).
    fn call(&mut self, params: String, what: &str) -> Result<(bool, String), String> {
        use lointain_engine::Event as E;
        let id = crate::ipc::next_cdp_id();
        self.engine.send(Command::Cdp { id, tab: PageKey::Manager, method: "Runtime.evaluate".into(), params }); // sweep: allow, the hidden --check-ext-api probe, not the app's seam
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            if Instant::now() > until {
                return Err(format!("{what}: no answer"));
            }
            (self.turn)();
            for e in self.engine.take_events() {
                if let E::CdpResult { id: got, ok, result, .. } = e
                    && got == id
                {
                    return Ok((ok, result));
                }
            }
        }
    }

    /// `op` as the app runs it (`pump`): the folder for Chromium's file dialog first.
    fn run(&mut self, op: ExtOp) -> Result<ext_manage::Answer, String> {
        if let ExtOp::LoadUnpacked { path } = &op {
            self.engine.host(lointain_engine::seam::Host::ManagerFolder(Some(path.into()))); // sweep: allow, the hidden --check-ext-api probe, not the app's seam
        }
        let (ok, result) = self.call(ext_manage::eval_params(&op), &format!("{op:?}"))?;
        ext_manage::parse_answer(ok, &result).map_err(|e| format!("{op:?}: {e}"))
    }

    fn expect(&mut self, what: &str, op: ExtOp, check: &dyn Fn(&ext_manage::Answer) -> bool) -> Result<(), String> {
        let a = self.run(op)?; // sweep: allow, the hidden --check-ext-api probe, not the app's seam
        if let Some(e) = &a.error {
            return Err(format!("{what}: Chromium refused: {e}"));
        }
        if !check(&a) {
            return Err(format!("{what}: Chromium's read does not show it: {:?}", a.snapshot.items.iter().find(|i| i.name == "Lointain Probe")));
        }
        self.lines.push(format!("ok   {what}"));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_in_returns_bounded_timeout_only_while_active() {
        let mut s = State::demo();
        assert_eq!(wake_in(&s), None, "idle bridge schedules no wake");

        s.ext_bridge.page = Page::Loading;
        s.ext_bridge.since = Some(Instant::now());
        let w = wake_in(&s).expect("loading page schedules timeout wake");
        assert!(w <= TIMEOUT, "loading timeout within TIMEOUT: {w:?}");

        s.ext_bridge.page = Page::Closed;
        s.ext_bridge.since = None;
        assert_eq!(wake_in(&s), None, "closed idle bridge schedules no wake");
    }
}
