//! Settings → Extensions' line to Chromium's own extension manager.
//!
//! Lointain shows one extension manager, its own (Settings → Extensions), but never decides
//! anything about an extension itself. Chromium's `chrome://extensions` page is loaded once, on
//! first use, under the reserved key [`lointain_engine::MANAGER`], in a window that is never
//! shown and never takes focus. Each change is a DevTools `Runtime.evaluate` on that page
//! calling the API Chromium's page itself uses (`chrome.developerPrivate`, `chrome.management`,
//! built by [`lointain_core::ext_manage::script`]), so Chromium checks it, applies it, saves it
//! in its signed prefs and enforces it. Every call ends with a fresh read, and the screen shows
//! that read ([`Bridge::snapshot`]), never what the person clicked.
//!
//! The flow: [`State::ext_request`] queues an [`ExtOp`]; with no page yet it sends
//! `CreateTab { tab: MANAGER }`; the page's `Loading { loading: false }` makes it ready; one call
//! runs at a time (`Command::Cdp`), and its `CdpResult` answers the request (a toast, or the
//! CLI's reply) and runs the next. A page that closes or crashes fails what was waiting, and the
//! next request opens it again. A call that gets no answer in [`TIMEOUT`] fails too.

use std::collections::VecDeque;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use lointain_core::cli::IpcResponse;
use lointain_core::ext_manage::{self, ExtOp, Snapshot};
use lointain_engine::{Command, MANAGER};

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
}

impl Bridge {
    /// The change on its way (or next), so its control can say so.
    pub fn busy(&self) -> Option<&ExtOp> {
        self.inflight.as_ref().map(|(_, r)| &r.op).or_else(|| self.queue.front().map(|r| &r.op))
    }

    /// True while something waits for Chromium: only then does [`poll`] look at the clock.
    pub fn waiting(&self) -> bool {
        self.inflight.is_some() || !self.queue.is_empty()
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
        if op.needs_developer_mode() && self.ext_bridge.snapshot.as_ref().is_some_and(|s| !s.developer_mode) {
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
            s.engine.send(Command::CreateTab { tab: MANAGER, url: ext_manage::MANAGER_URL.into() });
        }
        Page::Loading => {}
        Page::Ready => {
            if s.ext_bridge.inflight.is_some() {
                return;
            }
            let Some(req) = s.ext_bridge.queue.pop_front() else { return };
            let id = crate::ipc::next_cdp_id();
            s.engine.send(Command::Cdp { id, tab: MANAGER, method: "Runtime.evaluate".into(), params: ext_manage::eval_params(&req.op) });
            s.ext_bridge.inflight = Some((id, req));
            s.ext_bridge.since = Some(Instant::now());
        }
    }
}

/// Answers `req` with `msg` as a failure: the CLI's connection, or a toast and Settings' line.
fn fail(s: &mut State, req: Request, msg: &str) {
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
/// `State::on_engine` for every event whose tab is [`MANAGER`], which no Lointain tab uses.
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
    match ext_manage::parse_answer(ok, result) {
        Err(e) => fail(s, req, &format!("Chromium could not do it: {e}")),
        Ok(answer) => {
            let name = req
                .op
                .target()
                .and_then(|t| answer.snapshot.item(t).or_else(|| s.ext_bridge.snapshot.as_ref().and_then(|old| old.item(t))))
                .map(|i| i.name.clone())
                .unwrap_or_else(|| "the extension".into());
            s.ext_bridge.snapshot = Some(answer.snapshot);
            after_change(s, &req.op);
            match answer.error {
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
    if gone(&s.ext_manager.confirm_remove, s) {
        s.ext_manager.confirm_remove = None;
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
    if !s.ext_bridge.waiting() && s.ext_bridge.page != Page::Loading {
        return false;
    }
    let Some(since) = s.ext_bridge.since else { return false };
    if since.elapsed() < TIMEOUT {
        return false;
    }
    if s.ext_bridge.page == Page::Loading {
        // Let the half-made page go, so the next request starts clean.
        s.engine.send(Command::CloseTab(MANAGER));
    }
    closed(s, "Chromium's extension manager did not answer in time");
    true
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
    engine.send(Command::CreateTab { tab: MANAGER, url: ext_manage::MANAGER_URL.into() });
    let until = deadline(30);
    'load: loop {
        if Instant::now() > until {
            return Err("chrome://extensions did not load".into());
        }
        turn();
        for e in engine.take_events() {
            if matches!(e, E::Loading { tab: MANAGER, loading: false, .. }) {
                break 'load;
            }
        }
    }
    let mut run = |op: ExtOp| -> Result<ext_manage::Answer, String> {
        let id = crate::ipc::next_cdp_id();
        engine.send(Command::Cdp { id, tab: MANAGER, method: "Runtime.evaluate".into(), params: ext_manage::eval_params(&op) });
        let until = deadline(20);
        loop {
            if Instant::now() > until {
                return Err(format!("{op:?}: no answer"));
            }
            turn();
            for e in engine.take_events() {
                if let E::CdpResult { id: got, ok, result, .. } = e
                    && got == id
                {
                    return ext_manage::parse_answer(ok, &result).map_err(|e| format!("{op:?}: {e}"));
                }
            }
        }
    };
    let mut lines = vec![];
    let probe = |a: &ext_manage::Answer| a.snapshot.items.iter().find(|i| i.name == "Lointain Probe").cloned();
    let first = run(ExtOp::Refresh)?;
    let it = probe(&first).ok_or("the probe extension is not loaded (LOINTAIN_HIDDEN_EXTENSIONS)")?;
    let id = it.id.clone();
    lines.push(format!("read: {} {} {} host access {:?}", it.name, it.version, it.state, it.host_access));
    let mut expect = |what: &str, op: ExtOp, check: &dyn Fn(&ext_manage::Answer) -> bool| -> Result<(), String> {
        let a = run(op)?;
        if let Some(e) = &a.error {
            return Err(format!("{what}: Chromium refused: {e}"));
        }
        if !check(&a) {
            return Err(format!("{what}: Chromium's read does not show it: {:?}", probe(&a)));
        }
        lines.push(format!("ok   {what}"));
        Ok(())
    };
    let item = |a: &ext_manage::Answer| a.snapshot.items.iter().find(|i| i.name == "Lointain Probe").cloned().unwrap_or_default();
    expect("developer mode on", ExtOp::SetDeveloperMode(true), &|a| a.snapshot.developer_mode)?;
    expect("site access on click", ExtOp::SetHostAccess { id: id.clone(), access: HostAccess::OnClick }, &|a| {
        item(a).host_access == Some(HostAccess::OnClick) && item(a).granted_sites().is_empty()
    })?;
    let site = ext_manage::site_pattern("example.com").expect("a site");
    expect("allow example.com", ExtOp::AllowSite { id: id.clone(), site: site.clone() }, &|a| {
        item(a).host_access == Some(HostAccess::OnSpecificSites) && item(a).hosts.iter().any(|h| h.granted && h.site.contains("example.com"))
    })?;
    expect("revoke example.com", ExtOp::RevokeSite { id: id.clone(), site }, &|a| {
        !item(a).hosts.iter().any(|h| h.granted && h.site.contains("example.com"))
    })?;
    expect("site access on all sites", ExtOp::SetHostAccess { id: id.clone(), access: HostAccess::OnAllSites }, &|a| {
        item(a).host_access == Some(HostAccess::OnAllSites)
    })?;
    expect("allowed in private", ExtOp::SetIncognito { id: id.clone(), on: true }, &|a| item(a).incognito.on)?;
    expect("file access off", ExtOp::SetFileAccess { id: id.clone(), on: false }, &|a| !item(a).file_access.on)?;
    expect("collect errors", ExtOp::SetErrorCollection { id: id.clone(), on: true }, &|a| item(a).error_collection.on)?;
    expect("turn off", ExtOp::SetEnabled { id: id.clone(), on: false }, &|a| item(a).state == "DISABLED")?;
    expect("turn on", ExtOp::SetEnabled { id: id.clone(), on: true }, &|a| item(a).enabled())?;
    expect("reload", ExtOp::Reload { id: id.clone() }, &|a| item(a).enabled())?;
    expect("developer mode off", ExtOp::SetDeveloperMode(false), &|a| !a.snapshot.developer_mode)?;
    Ok(lines)
}
