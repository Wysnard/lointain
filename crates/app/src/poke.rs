//! Dev and test hook: `LOINTAIN_POKE="6:bar,7.5:type=wiki,9:down,10:enter"` drives the running
//! app through the same code paths a key press takes. macOS will not let scripts send real
//! keystrokes without accessibility rights, so live checks use this.
//!
//! Steps can use absolute timestamps (`6:bar`), relative delays after the previous step
//! (`+0.3:dump`, `then:dump`), or event-driven wait gates (`wait-loaded`, `wait-loaded=SUBSTR`,
//! `wait-url=SUBSTR`, `wait-title=SUBSTR`, `wait-rect`, `wait-popover`, `wait-no-popover`,
//! `wait-download-done`, `wait-recovery`, `wait-tabs=N`, `wait-space=NAME`; optional `@SECS`
//! timeout, default 15 s). Every step prints `[poke] …` to stderr. Unset, it does nothing.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use lointain_engine as engine;
use rune::{TextEdit, Tx};

use crate::state::State;

/// 0 = uninitialized, 1 = disabled (idle fast path), 2 = active poke plan.
static POKE_STATE: AtomicU8 = AtomicU8::new(0);

thread_local! {
    static KEEP_BAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FORCED_OVERLAY: std::cell::Cell<Option<crate::Overlay>> = const { std::cell::Cell::new(None) };
}

/// True after a `keep-bar` step: the bar then stays open when the app loses focus, so a
/// test shot still finds it even when someone is using the machine meanwhile.
pub fn keeps_bar() -> bool {
    KEEP_BAR.with(|k| k.get())
}

/// True while a background live-check `overlay=peek|hover|status` step asks that overlay's real
/// `place_*` caller to show through `OverlayRegistry` even though `LOINTAIN_BACKGROUND=1` keeps
/// `app_active()` false. Always false outside `LOINTAIN_POKE`.
#[inline]
pub(crate) fn overlay_forced(o: crate::Overlay) -> bool {
    FORCED_OVERLAY.with(|f| f.get() == Some(o))
}

#[derive(Clone, Debug, PartialEq)]
enum Schedule {
    /// Absolute seconds from plan start (`3.5:step`).
    At(f64),
    /// Relative seconds after the previous step finished (`+0.5:step`, `then:step`, or bare `wait-*`).
    After(f64),
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    when: Schedule,
    action: String,
}

struct Plan {
    start: Instant,
    last_done: Instant,
    sequential: bool,
    /// Ordered front-to-back; next step is at `next`.
    steps: Vec<Entry>,
    next: usize,
    wait_started: Option<Instant>,
    /// Hard wall-clock deadline `(secs, terminal_action)` extracted from a trailing `N:quit` or
    /// `N:plan-end` in a sequential plan so stuck wait gates can never delay the safety exit.
    deadline: Option<(f64, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum WaitCheck {
    Ready,
    Pending,
    Unknown,
    Failed(String),
}

#[derive(Debug, Default)]
enum StepOutcome {
    #[default]
    Ok,
    Pending,
    Err(String),
}

#[derive(Debug, Default)]
struct PollOut {
    due: Vec<String>,
    logs: Vec<String>,
    wake_after: Option<Duration>,
    done: bool,
}

thread_local! {
    static PLAN: RefCell<Option<Plan>> = RefCell::new(
        std::env::var("LOINTAIN_POKE").ok().filter(|v| !v.is_empty()).map(|v| {
            POKE_STATE.store(2, Ordering::Release);
            Plan::from_str(&v, Instant::now())
        })
    );
}

// ---- Step catalog & typo suggestions ----

/// Catalog of supported poke steps and `wait-*` gates: `(name, arg_hint, summary)`.
pub const POKE_STEPS: &[(&str, &str, &str)] = &[
    // Wait gates (prefix with @SECS before '=' to override the 15s default timeout)
    ("wait-loaded", "[@SECS][=URL_SUBSTR]", "Wait until active tab finishes loading (fails on recovery or cert/security error)"),
    ("wait-url", "[@SECS]=SUBSTR", "Wait until active tab URL contains SUBSTR"),
    ("wait-title", "[@SECS]=SUBSTR", "Wait until active tab title contains SUBSTR"),
    ("wait-rect", "[@SECS]", "Wait until active tab has a placed page rect"),
    ("wait-popover", "[@SECS]", "Wait until an extension popup popover is placed"),
    ("wait-no-popover", "[@SECS]", "Wait until no extension popup popover is open"),
    ("wait-download-done", "[@SECS][=NAME]", "Wait until a download finishes"),
    ("wait-recovery", "[@SECS]", "Wait until active tab shows native recovery screen"),
    ("wait-tabs", "[@SECS]=N", "Wait until at least N tabs exist"),
    ("wait-space", "[@SECS]=NAME", "Wait until active Space is NAME"),
    // Inspection & diagnostics
    ("status?", "", "One-line active tab health summary (exits non-zero on recovery or load error)"),
    ("state?", "", "Dump active Space, tabs, cookie jars, confirm dialog, and toast"),
    ("check?", "", "Verify Browser::check invariants, single modal, and no stray page windows"),
    ("dump", "", "Dump bar, tabs, theme, sidebar, find, active page, and recovery details"),
    ("focus?", "", "Print active tab and whether its page window is key"),
    ("split?", "", "Print split view axis, partner rects, and active tab"),
    ("space?", "", "Print active Space, swipe offset, and visible pages"),
    ("pages?", "", "Print AppKit page window flags and coordinates"),
    ("windows", "[TAG]", "Dump AppKit windows"),
    ("overlays?", "[TAG]", "Print native overlay windows (Bar, Peek, Hover, Status, etc.)"),
    ("extra-windows?", "", "List visible windows outside browser, pages, and overlays"),
    ("page-rect", "", "Print active page rect in window coordinates"),
    ("frame", "[X;Y;W;H]", "Get or set main browser window frame (bounds: w,h <= 20000)"),
    ("downloads", "", "List current downloads and states"),
    ("history?", "", "List history URLs"),
    ("kept?", "", "Print kept/pinned tab and shelf state"),
    ("hover?", "", "Print hovered sidebar row and page key state"),
    ("fs?", "", "Print fullscreen and traffic-light state"),
    ("numbers?", "[TAG]", "Print tab number overlay visibility"),
    ("sidebar-keys?", "", "Print sidebar keyboard focus and tab/kept counts"),
    ("drag-status", "", "Print drag overlay window state"),
    ("popup-place", "", "Print extension popover placement and state"),
    ("pill?", "", "Print agent pill state and placement"),
    ("tasks?", "", "Print running and completed agent tasks"),
    ("report?", "", "Print crash report card state"),
    ("shot", "=PREFIX", "Capture window-server PNGs to LOINTAIN_SHOTS/PREFIX-*.png"),
    // Navigation, tabs, splits & Spaces
    ("open", "=URL", "Open URL in a new tab"),
    ("go", "=URL", "Navigate active tab to URL"),
    ("split-open", "=URL", "Open URL in split view beside active tab"),
    ("split-flip", "", "Toggle side-by-side / stacked split axis"),
    ("select", "=TAB_ID", "Select tab by numeric ID"),
    ("close", "", "Close active tab"),
    ("reopen", "", "Reopen last closed tab"),
    ("next-tab", "", "Switch to next tab"),
    ("back", "", "Navigate active tab back"),
    ("retry-recovery", "", "Retry active tab's recovery screen"),
    ("space", "=NAME", "Switch to Space NAME"),
    ("next-space", "", "Switch to next Space"),
    ("move", "=SPACE", "Move active tab to Space NAME"),
    ("folder", "=NAME", "Put active tab into a new folder NAME"),
    ("sleep-wake", "", "Sleep and immediately wake active tab"),
    ("stray", "=SPACE", "Test helper: put SPACE's active page on screen behind engine"),
    // Bar, find, UI & dialogs
    ("bar", "", "Open command bar in NewTab mode"),
    ("toggle-bar", "", "Toggle command bar"),
    ("edit", "", "Open command bar in EditUrl mode"),
    ("type", "=TEXT", "Set command bar query text (use 'type=' to clear)"),
    ("down", "", "Move command bar selection down"),
    ("enter", "", "Submit command bar"),
    ("esc", "", "Close command bar"),
    ("keep-bar", "", "Keep bar/popover open in background checks"),
    ("sidebar", "", "Toggle sidebar"),
    ("find", "", "Open find in page"),
    ("find-next", "", "Find next match"),
    ("accept", "", "Accept open confirm dialog"),
    ("cancel", "", "Cancel open confirm dialog"),
    ("toast-action", "", "Trigger visible toast action (e.g. Undo)"),
    ("click-dialog", "=cancel|leave|X;Y", "Click Chromium dialog button or point"),
    ("overlay", "=peek|hover|status|nav|preview|gone", "Open or close a native overlay"),
    ("scheme", "=dark|light|system", "Set color scheme"),
    ("glass", "", "Toggle window glass transparency"),
    ("toggle-fs", "", "Toggle native macOS fullscreen"),
    ("strip-back", "", "Test helper: restore macOS fullscreen strip"),
    ("front", "", "Activate Lointain window"),
    // Input, pointer & scrolling
    ("key", "=CHORD", "Dispatch page-table shortcut chord (e.g. cmd+w)"),
    ("press", "=CHORD|esc", "Send real AppKit key event to active page"),
    ("hold", "=CHORD", "Send repeated AppKit key events to active page"),
    ("press-window", "=KEY", "Send real AppKit key to key window (esc, enter, up, down, char, chord)"),
    ("hold-window", "=KEY", "Send repeated AppKit key to key window"),
    ("modifiers", "=[cmd|cmd+KEY]", "Hold or release modifier flags over page"),
    ("type-page", "=TEXT", "Type lowercase text into active page"),
    ("click-page", "", "Click center of active page"),
    ("click-partner", "", "Click center of split partner page"),
    ("click-ui", "=X;Y", "Click browser UI at window point X;Y"),
    ("rclick-ui", "=X;Y", "Right-click browser UI at X;Y"),
    ("cmd-click-ui", "=X;Y", "Cmd-click browser UI at X;Y"),
    ("shift-click-ui", "=X;Y", "Shift-click browser UI at X;Y"),
    ("dclick-ui", "=X;Y", "Double-click browser UI at X;Y"),
    ("drag-ui", "=X;Y;X2;Y2", "Drag browser UI from X;Y to X2;Y2"),
    ("drag-at", "=X;Y", "Start/move simulated sidebar tab drag at X;Y"),
    ("drag-end", "", "End simulated tab drag"),
    ("place", "=X;Y;W;H", "Place active page rect directly (bounds: w,h <= 20000)"),
    ("scroll", "[=SECS]", "Drive trackpad scroll on active page"),
    ("point", "", "Move synthetic pointer over sidebar"),
    ("point-real", "", "Move real macOS cursor over sidebar (requires LOINTAIN_E2E=1 in background)"),
    ("point-at", "=X;Y", "Move real macOS cursor to X;Y (requires LOINTAIN_E2E=1 in background)"),
    ("point-top", "=X", "Move real macOS cursor to screen top at X (requires LOINTAIN_E2E=1 in background)"),
    ("swipe", "[=DX]", "Drive two-finger Space swipe over sidebar"),
    ("swipe-late", "[=DX]", "Drive late-momentum Space swipe over sidebar"),
    // Extensions, history, agents & reports
    ("popup", "", "Toggle first loaded extension popup"),
    ("popup-dock", "", "Open first docked extension popup"),
    ("popup-tile", "", "Open first docked extension popup"),
    ("click-ext-btn", "[=strip|settings]", "Click first extension button (dock, top strip, or Settings Open)"),
    ("open-ext", "", "Open first loaded extension"),
    ("probe", "", "Write test extension marker status to document.title"),
    ("title-from", "=JS", "Set document.title from JS expression"),
    ("clear-history", "=hour|today|week|all", "Clear browsing history for range"),
    ("remove-page", "=URL", "Remove URL from browsing history"),
    ("ask", "=TEXT", "Start agent task from command bar"),
    ("add", "=TEXT", "Add words to running agent task"),
    ("answers-seen", "", "Mark open agent answers visible on screen"),
    ("reply", "=yes|no", "Answer open agent questions"),
    ("task", "=stop|again|read|signin|install", "Press button on newest agent task"),
    ("pill-open", "", "Expand agent pill card"),
    ("pill-small", "", "Shrink agent pill card"),
    ("pill-put", "=X:Y", "Position agent pill at X:Y"),
    ("report-read", "", "Expand crash report card"),
    ("report-write", "=TEXT", "Set crash report note"),
    ("report-send", "", "Submit open crash report"),
    ("quit", "", "Quit Lointain cleanly"),
    ("plan-end", "", "Marker step logged at end of a plan"),
    ("crash-plant", "", "Abort process (for crash harness checks)"),
];

/// Formatted table of all poke steps and `wait-*` gates (`lointain poke --list`).
pub fn step_list_text() -> String {
    let mut out = String::from("Lointain dev poke steps (use with `scripts/session.sh poke NAME STEP...` or `LOINTAIN_POKE`):\n\n");
    for (name, arg, desc) in POKE_STEPS {
        let sig = if arg.is_empty() { (*name).to_string() } else { format!("{name}{arg}") };
        out.push_str(&format!("  {sig:<34} {desc}\n"));
    }
    out
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut dp: Vec<usize> = (0..=b.len()).collect();
    for (i, &ca) in a.iter().enumerate() {
        let mut prev = dp[0];
        dp[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let tmp = dp[j + 1];
            dp[j + 1] = (dp[j + 1] + 1).min(dp[j] + 1).min(prev + usize::from(ca != cb));
            prev = tmp;
        }
    }
    dp[b.len()]
}

fn suggest_step(unknown: &str) -> Option<&'static str> {
    let head = unknown.split_once('=').map_or(unknown, |(h, _)| h);
    let head = head.split_once('@').map_or(head, |(h, _)| h);
    let max_d = (head.len() / 2).clamp(1, 3);
    POKE_STEPS
        .iter()
        .map(|(name, _, _)| (*name, edit_distance(head, name)))
        .filter(|(_, d)| *d <= max_d)
        .min_by_key(|(_, d)| *d)
        .map(|(name, _)| name)
}

fn unknown_step_msg(kind: &str, step: &str) -> String {
    match suggest_step(step) {
        Some(s) => format!("unknown {kind}: {step} (did you mean '{s}'? run 'lointain poke --list' for all steps)"),
        None => format!("unknown {kind}: {step} (run 'lointain poke --list' for all steps)"),
    }
}

fn misplaced_timeout_hint(wname: &str, warg: &str) -> String {
    if let Some((prefix, raw)) = warg.rsplit_once('@')
        && !raw.is_empty()
        && raw.parse::<f64>().is_ok_and(|v| v.is_finite() && v > 0.0)
    {
        return format!("; hint: put @SECS before '=', e.g. {wname}@{raw}={prefix}");
    }
    String::new()
}

fn allow_real_pointer() -> bool {
    !engine::is_background() || std::env::var("LOINTAIN_E2E").ok().as_deref() == Some("1")
}

fn is_wait_step(action: &str) -> bool {
    action.starts_with("wait-")
}

/// Parses `N` finite numbers separated by `sep`, rejecting extra/missing/non-finite fields.
fn parse_finite_list<const N: usize>(arg: &str, sep: char) -> Option<[f64; N]> {
    let mut out = [0.0; N];
    let mut parts = arg.split(sep);
    for slot in &mut out {
        let v: f64 = parts.next()?.trim().parse().ok()?;
        if !v.is_finite() {
            return None;
        }
        *slot = v;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(out)
}

/// Parses `"wait-loaded@8=foo"` -> `Ok(("wait-loaded", 8.0, "foo"))`.
/// Rejects non-finite or non-positive `@SECS` values so callers never panic on `Duration::from_secs_f64`.
fn parse_wait(action: &str) -> Result<(&str, f64, &str), String> {
    let (head, arg) = action.split_once('=').unwrap_or((action, ""));
    let (name, timeout) = match head.split_once('@') {
        Some((n, raw)) => {
            let t = raw
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0)
                .ok_or_else(|| format!("invalid wait timeout {raw:?} in {action:?} (must be > 0)"))?;
            (n, t)
        }
        None => (head, 15.0),
    };
    if matches!(name, "wait-rect" | "wait-popover" | "wait-no-popover" | "wait-recovery") && !arg.is_empty() {
        return Err(format!("{name} takes no argument (got {arg:?}; put @SECS before '=')"));
    }
    if matches!(name, "wait-url" | "wait-title" | "wait-space" | "wait-tabs") && arg.is_empty() {
        return Err(format!("{name} requires an argument (use {name}=VALUE, with optional @SECS before '=')"));
    }
    if name == "wait-tabs" && !arg.parse::<usize>().is_ok_and(|n| n > 0) {
        return Err(format!("invalid tab count {arg:?} in {action:?} (want positive integer)"));
    }
    Ok((name, timeout, arg))
}

// ---- Plan parsing & scheduling ----

fn parse(v: &str) -> (Vec<Entry>, bool) {
    let mut steps = Vec::new();
    let mut sequential = false;
    for raw in v.split(',') {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        if let Some((prefix, action)) = raw.split_once(':') {
            let p = prefix.trim();
            let a = action.trim().to_string();
            if p == "then" {
                sequential = true;
                steps.push(Entry { when: Schedule::After(0.0), action: a });
            } else if let Some(rel) = p.strip_prefix('+')
                && let Ok(dt) = rel.parse::<f64>()
                && dt.is_finite()
                && dt >= 0.0
            {
                sequential = true;
                steps.push(Entry { when: Schedule::After(dt), action: a });
            } else if let Ok(t) = p.parse::<f64>()
                && t.is_finite()
                && t >= 0.0
            {
                if is_wait_step(&a) {
                    sequential = true;
                }
                steps.push(Entry { when: Schedule::At(t), action: a });
            } else {
                eprintln!("[poke] malformed step {raw:?}");
            }
        } else if is_wait_step(raw) {
            sequential = true;
            steps.push(Entry { when: Schedule::After(0.0), action: raw.to_string() });
        } else {
            eprintln!("[poke] malformed step {raw:?}");
        }
    }
    if !sequential {
        steps.sort_by(|a, b| match (&a.when, &b.when) {
            (Schedule::At(x), Schedule::At(y)) => x.total_cmp(y),
            _ => std::cmp::Ordering::Equal,
        });
    }
    (steps, sequential)
}

impl Plan {
    fn from_str(v: &str, now: Instant) -> Self {
        let (mut steps, sequential) = parse(v);
        let deadline = if sequential
            && let Some(Entry { when: Schedule::At(t), action }) = steps.last()
            && matches!(action.as_str(), "quit" | "plan-end")
        {
            let pair = (*t, action.clone());
            steps.pop();
            Some(pair)
        } else {
            None
        };
        Self { start: now, last_done: now, sequential, steps, next: 0, wait_started: None, deadline }
    }

    fn advance(
        &mut self,
        now: Instant,
        mut check_wait: impl FnMut(&str, &str) -> WaitCheck,
        mut describe_state: impl FnMut() -> String,
    ) -> PollOut {
        let mut out = PollOut::default();
        let elapsed = now.duration_since(self.start).as_secs_f64();

        // Hard deadline preempts blocked wait gates or delayed sequential steps.
        if let Some((d, ref term)) = self.deadline
            && elapsed >= d
        {
            let term = term.clone();
            if let Some(blocked) = self.steps.get(self.next) {
                out.logs.push(format!(
                    "[poke] {term} (deadline {d:.1}s exceeded while waiting on {}; {})",
                    blocked.action,
                    describe_state(),
                ));
            }
            out.due.push(term);
            self.deadline = None;
            self.next = self.steps.len();
            self.wait_started = None;
            out.done = true;
            return out;
        }

        while let Some(entry) = self.steps.get(self.next) {
            let remaining = match entry.when {
                Schedule::At(t) => t - now.duration_since(self.start).as_secs_f64(),
                Schedule::After(dt) => dt - now.duration_since(self.last_done).as_secs_f64(),
            };
            if remaining > 0.0 {
                out.wake_after = Some(Duration::from_secs_f64(remaining.max(0.01)));
                break;
            }
            if is_wait_step(&entry.action) {
                // Yield one tick after an immediately preceding mutating step so engine events and
                // layout can settle before checking the wait gate.
                if !out.due.is_empty() {
                    out.wake_after = Some(Duration::from_millis(16));
                    break;
                }
                let (wname, timeout_s, warg) = match parse_wait(&entry.action) {
                    Ok(v) => v,
                    Err(e) => {
                        out.logs.push(format!("[poke] {} FAILED ({e})", entry.action));
                        self.wait_started = None;
                        self.last_done = now;
                        self.next += 1;
                        continue;
                    }
                };
                let started = *self.wait_started.get_or_insert(now);
                let waited = now.duration_since(started).as_secs_f64();
                match check_wait(wname, warg) {
                    WaitCheck::Ready => {
                        out.logs.push(format!("[poke] {} ok ({waited:.2}s)", entry.action));
                        self.wait_started = None;
                        self.last_done = now;
                        self.next += 1;
                        continue;
                    }
                    WaitCheck::Failed(reason) => {
                        out.logs.push(format!("[poke] {} FAILED ({reason}; {})", entry.action, describe_state()));
                        self.wait_started = None;
                        self.last_done = now;
                        self.next += 1;
                        continue;
                    }
                    WaitCheck::Unknown => {
                        out.logs.push(format!("[poke] unknown wait {}", entry.action));
                        self.wait_started = None;
                        self.last_done = now;
                        self.next += 1;
                        continue;
                    }
                    WaitCheck::Pending => {
                        if waited >= timeout_s {
                            let hint = misplaced_timeout_hint(wname, warg);
                            out.logs.push(format!("[poke] {} TIMEOUT ({waited:.1}s; {}{hint})", entry.action, describe_state()));
                            self.wait_started = None;
                            self.last_done = now;
                            self.next += 1;
                            continue;
                        }
                        out.wake_after = Some(Duration::from_millis(50));
                        break;
                    }
                }
            }
            let action = entry.action.clone();
            if matches!(action.as_str(), "quit" | "plan-end") {
                self.deadline = None;
            }
            out.due.push(action);
            self.last_done = now;
            self.next += 1;
            if self.sequential && self.steps.get(self.next).is_some() {
                out.wake_after = Some(Duration::from_millis(16));
                break;
            }
        }

        if let Some((d, _)) = self.deadline {
            let until_deadline = (d - now.duration_since(self.start).as_secs_f64()).max(0.01);
            let dl_dur = Duration::from_secs_f64(until_deadline);
            out.wake_after = Some(match out.wake_after {
                Some(w) => w.min(dl_dur),
                None => dl_dur,
            });
        }

        if self.next >= self.steps.len() && self.deadline.is_none() && out.due.is_empty() {
            out.done = true;
        }
        out
    }
}

fn wait_ready(s: &State, name: &str, arg: &str) -> WaitCheck {
    if name == "wait-loaded" {
        let Some(id) = s.b.current().active else {
            return WaitCheck::Pending;
        };
        // A retrying recovery screen stays up until Event::Loaded replaces it; wait while
        // loading or retrying is still in flight, then fail immediately if recovery/failed persists.
        let loading = s.pages.has_pending(id) || s.b.tab(id).is_some_and(|t| t.loading);
        if let Some(rec) = s.pages.recovery(id) {
            if rec.retrying || loading {
                return WaitCheck::Pending;
            }
            return WaitCheck::Failed(format!("recovery kind={:?} heading={:?}", rec.kind, rec.heading()));
        }
        if loading {
            return WaitCheck::Pending;
        }
        if let Some(err) = engine::last_load_error(id.into()) {
            return WaitCheck::Failed(format!("load error {err}"));
        }
        let ok = s.b.tab(id).is_some_and(|t| !t.url.is_empty() && (arg.is_empty() || t.url.contains(arg)));
        return if ok { WaitCheck::Ready } else { WaitCheck::Pending };
    }
    let ok = match name {
        "wait-url" => s.b.active_tab().is_some_and(|t| t.url.contains(arg)),
        "wait-title" => s.b.active_tab().is_some_and(|t| t.title.contains(arg)),
        "wait-rect" => s.b.current().active.is_some_and(|t| engine::page_rect(t.into()).is_some()),
        "wait-popover" => engine::popover_place().is_some(),
        "wait-no-popover" => engine::popover_place().is_none(),
        "wait-download-done" => s.downloads.iter().any(|d| {
            matches!(d.state, engine::DownloadState::Done) && (arg.is_empty() || d.name.contains(arg))
        }),
        "wait-recovery" => s.b.current().active.is_some_and(|t| s.pages.is_failed(t)),
        "wait-tabs" => arg.parse::<usize>().is_ok_and(|n| s.b.tabs.len() >= n),
        "wait-space" => s.b.current().name == arg,
        _ => return WaitCheck::Unknown,
    };
    if ok { WaitCheck::Ready } else { WaitCheck::Pending }
}

fn describe_wait_state(s: &State) -> String {
    let active = s.b.current().active;
    let tab_info = active.and_then(|id| s.b.tab(id)).map_or_else(
        || "active=None".to_string(),
        |t| format!(
            "active={:?} url={:?} title={:?} loading={} pending={} rect={} recovery={}",
            t.id,
            t.url,
            t.title,
            t.loading,
            s.pages.has_pending(t.id),
            engine::page_rect(t.id.into()).is_some(),
            s.pages.is_failed(t.id),
        ),
    );
    format!(
        "space={:?} tabs={} popover={} downloads={} {tab_info}",
        s.b.current().name,
        s.b.tabs.len(),
        engine::popover_place().is_some(),
        s.downloads.len(),
    )
}

/// Runs the steps that are due. True when it changed something.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    match POKE_STATE.load(Ordering::Relaxed) {
        1 => return false,
        0 => {
            if std::env::var("LOINTAIN_POKE").ok().is_some_and(|v| !v.is_empty()) {
                POKE_STATE.store(2, Ordering::Release);
            } else {
                POKE_STATE.store(1, Ordering::Release);
                return false;
            }
        }
        _ => {}
    }
    let out = PLAN.with(|p| {
        let mut p = p.borrow_mut();
        let Some(plan) = p.as_mut() else {
            POKE_STATE.store(1, Ordering::Release);
            return PollOut::default();
        };
        let out = plan.advance(Instant::now(), |n, a| wait_ready(s, n, a), || describe_wait_state(s));
        if out.done {
            *p = None;
            POKE_STATE.store(1, Ordering::Release);
        } else if let Some(wake) = out.wake_after {
            tx.wake_after_key(crate::wakes::POKES, wake);
        }
        out
    });
    for line in &out.logs {
        eprintln!("{line}");
    }
    for step in &out.due {
        eprintln!("[poke] {step}");
        run(s, step, tx);
    }
    !out.due.is_empty()
}

/// Runs a single poke step or wait-gate check synchronously from a dev-only IPC request
/// (`lointain poke <step>`). Never called in release builds.
#[cfg(debug_assertions)]
pub(crate) fn run_live(s: &mut State, step: &str, tx: &mut Tx) -> Result<(serde_json::Value, bool), String> {
    let step = step.trim();
    if is_wait_step(step) {
        let (name, _timeout, arg) = parse_wait(step)?;
        return match wait_ready(s, name, arg) {
            WaitCheck::Ready => Ok((serde_json::json!({ "status": "ready" }), false)),
            WaitCheck::Pending => Ok((serde_json::json!({ "status": "pending", "state": describe_wait_state(s) }), false)),
            WaitCheck::Failed(reason) => Err(format!("{step} FAILED ({reason}; {})", describe_wait_state(s))),
            WaitCheck::Unknown => Err(unknown_step_msg("wait step", step)),
        };
    }
    eprintln!("[poke] {step}");
    let mut outcome = StepOutcome::Ok;
    if matches!(step, "accept" | "cancel") && s.confirm.is_none() {
        return Err(format!("{step}: no open confirmation dialog"));
    }
    if step == "enter" && !s.bar.open {
        return Err("enter: command bar is closed".into());
    }
    run_checked(s, step, tx, &mut outcome);
    match outcome {
        StepOutcome::Ok => Ok((serde_json::json!({ "step": step }), true)),
        StepOutcome::Pending => Ok((serde_json::json!({ "step": step, "status": "pending" }), false)),
        StepOutcome::Err(e) => Err(e),
    }
}

// ---- Live IPC & step dispatch ----

fn run(s: &mut State, step: &str, tx: &mut Tx) {
    let mut outcome = StepOutcome::Ok;
    run_checked(s, step, tx, &mut outcome);
    if let StepOutcome::Err(e) = outcome {
        // Avoid double-logging unknown steps (which already logged `[poke] unknown step`).
        if !e.starts_with("unknown poke step:") && !e.starts_with("check BAD:") {
            eprintln!("[poke] {step} FAILED ({e})");
        }
    }
}

fn run_checked(s: &mut State, step: &str, tx: &mut Tx, outcome: &mut StepOutcome) {
    let (name, arg, has_arg) = match step.split_once('=') {
        Some((n, a)) => (n, a, true),
        None => (step, "", false),
    };
    // Reject unexpected `=arg` on steps that take no argument.
    const NO_ARG_STEPS: &[&str] = &[
        "bar", "toggle-bar", "edit", "close", "reopen", "next-tab", "next-space", "history?",
        "sidebar", "sidebar-keys?", "answers-seen", "point", "point-real", "space?", "pages?",
        "kept?", "focus?", "fs?", "hover?", "strip-back", "toggle-fs", "popup-dock", "popup-tile",
        "popup", "open-ext", "popup-place", "downloads", "glass", "front", "probe", "find",
        "find-next", "drag-status", "drag-end", "split-flip", "click-partner", "click-page",
        "split?", "cancel", "accept", "toast-action", "status?", "state?", "pill?", "report?", "report-read",
        "report-send", "pill-open", "pill-small", "tasks?", "back", "retry-recovery", "sleep-wake",
        "page-rect", "check?", "check?again", "crash-plant", "extra-windows?", "keep-bar", "down",
        "enter", "esc", "dump", "quit", "plan-end",
    ];
    if has_arg && NO_ARG_STEPS.contains(&name) {
        *outcome = StepOutcome::Err(format!("{name} takes no argument (got {arg:?})"));
        return;
    }
    match name {
        "bar" => s.open_bar(crate::state::BarMode::NewTab, tx),
        "toggle-bar" => s.shortcut("bar.open", tx),
        "edit" => s.shortcut("bar.edit", tx),
        "close" => s.shortcut("tab.close", tx),
        "reopen" => s.shortcut("tab.reopen", tx),
        "next-tab" => s.shortcut("tab.next", tx),
        "next-space" => s.shortcut("space.next", tx),
        // The History tab's own actions: "clear-history=today" (hour, today, week, all) and
        // "remove-page=URL".
        "clear-history" => {
            use lointain_core::history::ClearRange;
            let range = match arg {
                "hour" => ClearRange::LastHour,
                "today" => ClearRange::Today,
                "week" => ClearRange::Last7Days,
                "all" => ClearRange::All,
                _ => {
                    *outcome = StepOutcome::Err(format!("clear-history {arg:?}: want hour|today|week|all"));
                    return;
                }
            };
            s.clear_history(range);
        }
        // The pages in the list, oldest first.
        "history?" => {
            let urls: Vec<&str> = s.history.iter().map(|h| h.url.as_str()).collect();
            eprintln!("[poke] history {}: {}", urls.len(), urls.join(" "));
        }
        "remove-page" => {
            if arg.trim().is_empty() || !arg.contains("://") {
                *outcome = StepOutcome::Err(format!("remove-page {arg:?}: want URL"));
                return;
            }
            s.remove_history_urls(vec![arg.to_string()]);
        }
        "sidebar" => s.shortcut("sidebar.toggle", tx),
        // A key as the page would send it: "key=cmd+s" goes through the page side's table,
        // exactly as a key press in the page does (a bound key runs its command, else nothing).
        "key" => match lointain_core::keys::Chord::parse(arg) {
            Ok(c) => match engine::shortcut_for(c.key.vk(), c.flags()) {
                Some(id) => {
                    eprintln!("[poke] key {} -> {id}", c.text());
                    s.shortcut(&id, tx)
                }
                None => eprintln!("[poke] key {} -> page", c.text()),
            },
            Err(e) => {
                eprintln!("[poke] key {arg}: {e}");
                *outcome = StepOutcome::Err(format!("key {arg}: {e}"));
            }
        },
        // A real key event into the page, through AppKit: "press=cmd+s" or "press=esc".
        // "hold=ctrl+d" keeps the key down for five repeats.
        "press" | "hold" => {
            if arg.eq_ignore_ascii_case("esc") || arg.eq_ignore_ascii_case("escape") {
                if let Some(t) = s.b.current().active {
                    eprintln!("[poke] press esc into the page");
                    engine::send_key(t.into(), 53, '\x1b', 0, 0);
                }
            } else {
                match lointain_core::keys::Chord::parse(arg) {
                    Ok(c) => {
                        let lointain_core::keys::Key::Char(ch) = c.key else {
                            *outcome = StepOutcome::Err(format!("{name} {arg}: unsupported non-char key"));
                            return;
                        };
                        const MAC: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm.";
                        let mac = MAC.find(ch).map(|i| i as u16).unwrap_or(0);
                        if let Some(t) = s.b.current().active {
                            eprintln!("[poke] {name} {} into the page", c.text());
                            engine::send_key(t.into(), mac, ch, c.flags(), if name == "hold" { 5 } else { 0 });
                        }
                    }
                    Err(e) => {
                        eprintln!("[poke] press {arg}: {e}");
                        *outcome = StepOutcome::Err(format!("{name} {arg}: {e}"));
                    }
                }
            }
        }
        // A real key into whichever window has the keys: "press-window=l", "press-window=esc",
        // "press-window=cmd+2", "hold-window=l" (kept down for five repeats).
        "press-window" | "hold-window" => {
            const MAC: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm.";
            let (mac, ch) = match arg {
                "esc" => (53, '\x1b'),
                "enter" => (36, '\r'),
                "down" => (125, '\u{F701}'),
                "up" => (126, '\u{F700}'),
                _ if arg.contains('+') => match lointain_core::keys::Chord::parse(arg) {
                    Ok(lointain_core::keys::Chord { key: lointain_core::keys::Key::Char(c), .. }) => (MAC.find(c).unwrap_or(0) as u16, c),
                    _ => {
                        eprintln!("[poke] {name} {arg}: no such chord");
                        *outcome = StepOutcome::Err(format!("{name} {arg}: no such chord"));
                        return;
                    }
                },
                _ => match arg.chars().next().filter(|_| arg.chars().count() == 1).and_then(|c| Some((MAC.find(c)? as u16, c))) {
                    Some(k) => k,
                    None => {
                        eprintln!("[poke] {name} {arg}: no such key");
                        *outcome = StepOutcome::Err(format!("{name} {arg}: no such key"));
                        return;
                    }
                },
            };
            let mods = lointain_core::keys::Chord::parse(arg).map_or(0, |c| c.flags());
            engine::press_in_key_window(mac, ch, mods, if name == "hold-window" { 5 } else { 0 });
        }
        // ⌘ held over the page: "modifiers=cmd", with a letter "modifiers=cmd+j", let go "modifiers=".
        "modifiers" => {
            const MAC: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm.";
            let (flags, letter) = if arg.is_empty() {
                (0, None)
            } else if arg == "cmd" {
                (128, None)
            } else if let Some(rest) = arg.strip_prefix("cmd+")
                && rest.chars().count() == 1
                && let Some(c) = rest.chars().next()
                && let Some(idx) = MAC.find(c)
            {
                (128, Some((idx as u16, c)))
            } else {
                *outcome = StepOutcome::Err(format!("modifiers {arg:?}: want '', 'cmd', or 'cmd+<key>'"));
                return;
            };
            if let Some(t) = s.b.current().active {
                engine::hold_modifiers(t.into(), flags, letter);
            }
        }
        // "numbers?=WHEN" names the moment in the line it prints.
        "numbers?" => eprintln!("[poke] numbers {arg} shown={}", s.tab_numbers.shown()),
        // The row the keys are on in the sidebar, whether the page has them instead, and how many
        // tabs and shelved folders there are.
        "sidebar-keys?" => eprintln!(
            "[poke] sidebar-keys row={:?} focused={:?} page_is_key={} sidebar={} tabs={} kept={}",
            s.sidebar_keys.row(),
            tx.focused(),
            s.b.current().active.is_some_and(|t| engine::page_is_key(t.into())),
            s.sidebar,
            s.b.current().tabs.len(),
            s.b.current().kept.len()
        ),
        // Says the open questions' answers are on screen, as the sidebar does once it has drawn
        // them: a background run's covered window never draws, so nothing else would say so.
        // The wait, the click and the reply to `folders ask` stay the real ones.
        "answers-seen" => {
            let open: Vec<_> = s.agent_rows.desk.folders().collect();
            eprintln!("[poke] answers on screen: {}", open.len());
            for fid in open {
                crate::agent_rows::buttons_in_view(s, fid, true);
            }
        }
        // Presses the first (`reply=yes`) or second answer of every open question, as a click
        // does; after `answers-seen` and the wait it starts.
        "reply" => {
            let yes = match arg {
                "yes" => true,
                "no" => false,
                _ => {
                    *outcome = StepOutcome::Err(format!("reply {arg:?}: want yes|no"));
                    return;
                }
            };
            let open: Vec<_> = s.agent_rows.desk.folders().filter_map(|f| Some((f, s.agent_rows.desk.on(f)?.id))).collect();
            if open.is_empty() {
                *outcome = StepOutcome::Err("reply: no open agent question".into());
                return;
            }
            for (fid, id) in open {
                let clock = tx.clock();
                eprintln!("[poke] answered: {}", crate::agent_rows::answer(s, fid, id, yes, clock));
                tx.animated();
            }
        }
        // Real typing into the page, through AppKit: "type-page=hello" (lower-case letters).
        "type-page" => {
            const MAC: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm.";
            if let Some(t) = s.b.current().active {
                for ch in arg.chars() {
                    engine::send_key(t.into(), MAC.find(ch).map(|i| i as u16).unwrap_or(0), ch, 0, 0);
                }
            }
        }
        // A real click in the middle of the page, through AppKit.
        "click-page" => {
            if let Some(t) = s.b.current().active {
                engine::click_page(t.into());
            }
        }
        // Scrolls the page like a trackpad for SECS (the live perf check, scripts/perf-live.sh).
        "scroll" => {
            let secs = if arg.is_empty() {
                6.0
            } else if let Ok(v) = arg.parse::<f64>()
                && v.is_finite()
                && v > 0.0
            {
                v
            } else {
                *outcome = StepOutcome::Err(format!("scroll {arg:?}: want positive finite seconds"));
                return;
            };
            if let Some(t) = s.b.current().active {
                engine::drive_scroll(t.into(), secs);
            }
        }
        // Moves the pointer over the sidebar's tab list, as far as the browser window knows.
        "point" => engine::move_pointer_to(SWIPE_AT),
        // The same with the real cursor (moves the person's cursor once).
        "point-real" => {
            if !allow_real_pointer() {
                *outcome = StepOutcome::Err("point-real: refused in background session (moves real cursor; set LOINTAIN_E2E=1)".into());
                return;
            }
            engine::move_real_pointer_to(SWIPE_AT);
        }
        // Swipes sideways over the sidebar like two fingers (DX points a move, then the system's
        // coasting), the pointer left where it is: space_swipe.rs's live check.
        "swipe" | "swipe-late" => {
            let dx = if arg.is_empty() {
                -8
            } else if let Ok(v) = arg.parse::<i32>() {
                v
            } else {
                *outcome = StepOutcome::Err(format!("{name} {arg:?}: want integer dx"));
                return;
            };
            engine::drive_swipe(SWIPE_AT, dx, name == "swipe-late");
        }
        // Prints the active Space and where a swipe stands.
        "space?" => eprintln!(
            "[poke] space {} dx={} key_page={} active={:?} on_screen={:?}",
            s.b.current().name,
            s.space_swipe.dx,
            s.b.current().active.is_some_and(|t| engine::page_is_key(t.into())),
            s.b.current().active.map(|t| t.0),
            engine::visible_pages()
        ),
        // Every page window as AppKit has it: (tab, engine flag, on screen, x, child of the window).
        "pages?" => eprintln!("[poke] pages {:?}", engine::page_windows()),
        // Puts the page of Space NAME's active tab on screen behind the engine's back (the stray
        // page a quick run of switches could leave).
        "stray" => {
            if let Some(t) = s.b.spaces.iter().find(|sp| sp.name == arg).and_then(|sp| sp.active) {
                engine::stray_page(t.into());
            } else {
                *outcome = StepOutcome::Err(format!("stray {arg:?}: no such Space with an active tab"));
            }
        }
        // Puts the active tab in a new folder NAME.
        "folder" => {
            if arg.trim().is_empty() {
                *outcome = StepOutcome::Err("folder: missing folder NAME (use folder=NAME)".into());
                return;
            }
            let sp = s.b.active_space;
            if let Some(t) = s.b.current().active {
                let _ = s.b.create_folder(sp, arg, lointain_core::Section::Regular, &[t]);
                tx.animated();
            } else {
                *outcome = StepOutcome::Err("folder: no active tab".into());
            }
        }
        // Prints whether the active tab is kept, its folder and whether that is kept, how many
        // folders wait on the shelf, and what question is on screen.
        "kept?" => {
            let t = s.b.current().active;
            let folder = s.b.active_folder().map(|f| (f.name.clone(), f.section == lointain_core::Section::Kept));
            eprintln!("[poke] kept tab={} folder={folder:?} shelf={} confirm={}", t.is_some_and(|t| s.b.current().is_preserved(t)), s.b.archived_folders.len(), s.confirm.is_some());
        }
        // Prints whether the active tab's page has the keys (its window is key).
        "focus?" => {
            let t = s.b.current().active;
            eprintln!("[poke] focus tab={:?} page_is_key={}", t.map(|t| t.0), t.is_some_and(|t| engine::page_is_key(t.into())));
        }
        // Toggles macOS native Full Screen on Lointain's main browser window (live check only).
        "toggle-fs" => engine::toggle_parent_fullscreen(),
        // Prints parent/HTML5 fullscreen state and traffic-light button visibility.
        "fs?" => {
            let t = s.b.current().active;
            eprintln!("[poke] fs {}", engine::fullscreen_diagnostics(t.map(Into::into)));
        }
        // Gives macOS's full-screen strip back, as if Lointain had not hidden it (the live check's
        // proof that it can tell).
        "strip-back" => engine::give_strip_back(),
        // The row the browser UI has under the pointer, and who has the keys.
        "hover?" => eprintln!("[poke] hover row={:?} page_is_key={}", s.hovered, s.b.current().active.is_some_and(|t| engine::page_is_key(t.into()))),
        // Moves the real cursor to "x;y", points from the browser window's top-left.
        "point-at" => {
            if !allow_real_pointer() {
                *outcome = StepOutcome::Err("point-at: refused in background session (moves real cursor; set LOINTAIN_E2E=1)".into());
                return;
            }
            if let Some([x, y]) = parse_finite_list::<2>(arg, ';')
                && (-100_000.0..=100_000.0).contains(&x)
                && (-100_000.0..=100_000.0).contains(&y)
            {
                engine::move_real_pointer_to((x, y));
            } else {
                *outcome = StepOutcome::Err(format!("point-at {arg:?}: want finite x;y within display bounds"));
            }
        }
        // The real cursor to the screen's top edge, X points from the window's left: what brings the
        // menu bar in full screen. On a Mac with a notch that is above the window.
        "point-top" => {
            if !allow_real_pointer() {
                *outcome = StepOutcome::Err("point-top: refused in background session (moves real cursor; set LOINTAIN_E2E=1)".into());
                return;
            }
            if let Ok(x) = arg.parse::<f64>()
                && x.is_finite()
                && (-100_000.0..=100_000.0).contains(&x)
            {
                engine::move_real_pointer_to_top(x);
            } else {
                *outcome = StepOutcome::Err(format!("point-top {arg:?}: want finite numeric x within display bounds"));
            }
        }
        "scheme" => {
            let val = match arg {
                "dark" => Some(true),
                "light" => Some(false),
                "" | "system" | "auto" => None,
                _ => {
                    *outcome = StepOutcome::Err(format!("scheme {arg:?}: want dark|light|system"));
                    return;
                }
            };
            s.engine.send(lointain_engine::Command::SetColorScheme(val));
        }
        "quit" => {
            let waiting = engine::keys_waiting();
            if waiting > 0 {
                eprintln!("[poke] keys lost: {waiting} still waiting at quit");
            }
            s.run(lointain_core::commands::Action::Quit, tx);
        }
        // Moves the browser window to "x;y;w;h" (top-left screen points), or prints where it is.
        "frame" => {
            if !arg.is_empty() {
                if let Some([x, y, w, h]) = parse_finite_list::<4>(arg, ';')
                    && (-100_000.0..=100_000.0).contains(&x)
                    && (-100_000.0..=100_000.0).contains(&y)
                    && w > 0.0
                    && w <= 20_000.0
                    && h > 0.0
                    && h <= 20_000.0
                {
                    engine::set_window_frame([x, y, w, h]);
                } else {
                    *outcome = StepOutcome::Err(format!("frame {arg:?}: want x;y;w;h within display bounds (w,h in 0..=20000)"));
                    return;
                }
            }
            eprintln!("[poke] frame {:?} screens {:?}", engine::window_frame().map(|r| r.map(f64::round)), engine::screen_areas().iter().map(|r| r.map(f64::round)).collect::<Vec<_>>());
        }
        "popup-dock" | "popup-tile" => {
            if let Some(id) = crate::extensions::dock_extensions(s).get(crate::extensions::dock_window(s).offset).map(|e| e.id.clone()) {
                crate::extensions::open_from_dock(s, &id);
                tx.animated();
            } else {
                *outcome = StepOutcome::Err(format!("{name}: no docked extension"));
            }
        }
        "click-ext-btn" => {
            let key = match arg {
                "" => crate::extensions::dock_extensions(s)
                    .get(crate::extensions::dock_window(s).offset)
                    .map(|e| e.id.clone()),
                "strip" => s.extensions.iter().find(|e| e.page.is_some()).map(|e| format!("strip:{}", e.id)),
                "settings" => s.extensions.iter().find(|e| e.page.is_some()).map(|e| format!("settings:{}", e.id)),
                _ => {
                    *outcome = StepOutcome::Err(format!("click-ext-btn {arg:?}: want empty, strip, or settings"));
                    return;
                }
            };
            if let Some(rect) = key.as_ref().and_then(|k| s.extension_buttons.get(k).copied()) {
                let p = (f64::from(rect[0] + rect[2] * 0.5), f64::from(rect[1] + rect[3] * 0.5));
                engine::ui_mouse(p, p, 0, false, false, 1);
                tx.animated();
            } else {
                *outcome = StepOutcome::Err(format!(
                    "click-ext-btn {arg:?}: button rect not drawn (want={key:?}, have={:?}, sidebar={}, section={:?})",
                    s.extension_buttons.keys().collect::<Vec<_>>(),
                    s.sidebar,
                    s.settings.section
                ));
            }
        }
        "popup" => {
            let id = s.extensions.iter().find(|e| e.page.is_some()).map(|e| e.id.clone());
            if let Some(id) = id {
                crate::extensions::toggle_popup(s, &id);
            } else {
                *outcome = StepOutcome::Err("popup: no extension with a popup is loaded".into());
            }
        }
        "open-ext" => {
            let id = s.extensions.iter().find(|e| e.page.is_some()).map(|e| e.id.clone());
            if let Some(id) = id {
                crate::extensions::open(s, &id);
            } else {
                *outcome = StepOutcome::Err("open-ext: no extension with a popup page is loaded".into());
            }
        }
        "popup-place" => eprintln!("[poke] popup-place {:?} page {:?} state={:?} tabs={}", engine::popover_place().map(|(k, r)| (k.and_then(engine::PageKey::tab).map_or(0, |t| t.0), r.map(f64::round))), s.b.current().active.and_then(|t| engine::page_rect(t.into())).map(|r| r.map(f64::round)), s.popover, s.b.tabs.len()),
        "downloads" => {
            for d in &s.downloads {
                eprintln!("[poke] download {:?} {} {}/{} {:?}", d.name, d.path, d.received, d.total, d.state);
            }
        }
        "glass" => crate::appearance::set_transparency(s, if s.config().glass() > 0.0 { "none" } else { "medium" }),
        "front" => engine::activate(),
        // Writes into the page title whether the test extension's marker is in the page; `dump`
        // then prints the title. Proves a content script ran, with no screenshot needed.
        "probe" => {
            if let Some(t) = s.b.current().active {
                engine::eval(
                    t.into(),
                    "document.title = (document.getElementById('lointain-hello') ? 'EXTENSION-MARKER:present' : 'EXTENSION-MARKER:absent')",
                );
            }
        }
        "find" => crate::find::open(s, tx),
        "find-next" => {
            let Some(t) = s.b.current().active else {
                *outcome = StepOutcome::Err("find-next: no active tab".into());
                return;
            };
            if s.find.searched.is_empty() {
                *outcome = StepOutcome::Err("find-next: no active find query".into());
                return;
            }
            s.engine.send(engine::Command::Find { tab: t.into(), text: s.find.searched.clone(), forward: true, next: true });
        }
        // ---- Page navigation, drags & splits ----
        "go" => {
            if arg.trim().is_empty() {
                *outcome = StepOutcome::Err("go: missing URL".into());
                return;
            }
            s.navigate_active(arg);
        }
        // Live background check for the native click-through drag overlay window: starts or moves a
        // simulated tab drag at window points `x;y`, logs attach state, and tears down cleanly.
        "drag-at" => {
            let Some([x, y]) = parse_finite_list::<2>(arg, ';') else {
                *outcome = StepOutcome::Err(format!("drag-at {arg:?}: want finite x;y"));
                return;
            };
            if let Some(tab) = s.b.current().tabs.last().copied().or(s.b.current().active) {
                if s.drag.is_none() {
                    s.engine.host(lointain_engine::seam::Host::PagesIgnoreMouse(true));
                }
                s.drag = Some(crate::drag::Drag { item: crate::drag::DragItem::Tab(tab), tab, over: None, last: None, at: Some([x as f32, y as f32]), grab: [110.0, 17.0] });
                tx.animated();
            }
        }
        "drag-status" => {
            let win = s.overlays.window_number(crate::Overlay::Drag);
            eprintln!(
                "[poke] drag-overlay shown={} attached={} win={win:?} at={:?}",
                s.overlays.is_shown(crate::Overlay::Drag),
                s.overlays.is_attached(crate::Overlay::Drag),
                s.drag.and_then(|d| d.at)
            );
        }
        "drag-end" => {
            if s.drag.is_none() {
                *outcome = StepOutcome::Err("drag-end: no active drag".into());
                return;
            }
            s.cancel_drag();
            tx.animated();
        }
        // A new tab at this address, as Enter on a typed address in the bar opens one (without
        // the bar, whose window a background run keeps closed).
        "open" => {
            if arg.trim().is_empty() {
                *outcome = StepOutcome::Err("open: missing URL".into());
                return;
            }
            s.open_tab(arg);
        }
        // A new tab at this address beside the active one, as ⌥⌘T and Enter do (split view).
        "split-open" => {
            if arg.trim().is_empty() {
                *outcome = StepOutcome::Err("split-open: missing URL".into());
                return;
            }
            s.open_in_split(arg);
        }
        "split-flip" => {
            if s.b.active_split().is_none() {
                *outcome = StepOutcome::Err("split-flip: no active split".into());
                return;
            }
            s.shortcut("split.flip", tx);
        }
        // A real click in the middle of the split's other page, through AppKit.
        "click-partner" => {
            if let Some(p) = s.b.active_split().zip(s.b.current().active).and_then(|(sp, a)| sp.partner(a)) {
                engine::click_page(p.into());
            } else {
                *outcome = StepOutcome::Err("click-partner: no active split".into());
            }
        }
        // Where each page of the split is, and which one has the keys.
        "split?" => match s.b.active_split() {
            Some(sp) => eprintln!(
                "[poke] split axis={:?} a={} {:?} b={} {:?} active={:?}",
                sp.axis,
                sp.a.0,
                engine::page_rect(sp.a.into()).map(|r| r.map(f64::round)),
                sp.b.0,
                engine::page_rect(sp.b.into()).map(|r| r.map(f64::round)),
                s.b.current().active.map(|t| t.0)
            ),
            None => eprintln!("[poke] split none active={:?} {:?}", s.b.current().active.map(|t| t.0), s.b.current().active.and_then(|t| engine::page_rect(t.into())).map(|r| r.map(f64::round))),
        },
        // Space cookie jars (jars.rs), for the live checks: go to a Space by name, move the active
        // tab there as the tab menu does, answer the confirm, run the toast's action, and print
        // what a log can prove (the confirm, the focus, each tab's jar, the toast).
        "space" => {
            if let Some(id) = s.b.spaces.iter().find(|sp| sp.name == arg).map(|sp| sp.id) {
                s.switch_space(id);
                tx.animated();
            } else {
                *outcome = StepOutcome::Err(format!("space {arg:?}: no such Space"));
            }
        }
        "move" => {
            let Some(dst) = s.b.spaces.iter().find(|sp| sp.name == arg).map(|sp| sp.id) else {
                *outcome = StepOutcome::Err(format!("move {arg:?}: no such Space"));
                return;
            };
            if let Some(t) = s.b.current().active {
                s.move_tab_to_space_by_id(t, dst);
                tx.animated();
            } else {
                *outcome = StepOutcome::Err("move: no active tab".into());
            }
        }
        "select" => {
            if let Ok(n) = arg.parse::<u64>() {
                let tid = lointain_core::TabId(n);
                if s.b.tab(tid).is_some() {
                    s.select(tid);
                    tx.animated();
                } else {
                    *outcome = StepOutcome::Err(format!("select {n}: no such tab"));
                }
            } else {
                *outcome = StepOutcome::Err(format!("select {arg:?}: want numeric tab id"));
            }
        }
        "cancel" => {
            s.cancel_confirm(tx);
        }
        "accept" => {
            s.accept_confirm(tx);
        }
        "toast-action" => {
            if let Some(a) = s.visible_toast().and_then(|t| t.action.clone()) {
                s.run_toast_action(&a, tx);
            } else {
                *outcome = StepOutcome::Err("toast-action: no visible toast action".into());
            }
        }
        "status?" => {
            let Some(id) = s.b.current().active else {
                eprintln!("[poke] active None OK");
                return;
            };
            let partner = s.b.active_split().and_then(|sp| sp.partner(id));
            let mut failed_msgs = Vec::new();
            for (role, tid) in [("active", Some(id)), ("split partner", partner)] {
                let Some(tid) = tid else { continue };
                let (url, title, loading) = s.b.tab(tid).map_or(("", "", false), |t| (t.url.as_str(), t.title.as_str(), t.loading));
                let pending = s.pages.has_pending(tid);
                if let Some(rec) = s.pages.recovery(tid)
                    && !rec.retrying
                    && !loading
                    && !pending
                {
                    let msg = format!("{role} tab {} {url} FAILED: {:?} {:?}", tid.0, rec.kind, rec.heading());
                    eprintln!("[poke] {msg}");
                    failed_msgs.push(msg);
                } else if let Some(err) = engine::last_load_error(tid.into())
                    && !loading
                    && !pending
                {
                    let msg = format!("{role} tab {} {url} FAILED: load error {err}", tid.0);
                    eprintln!("[poke] {msg}");
                    failed_msgs.push(msg);
                } else if loading || pending {
                    eprintln!("[poke] {role} tab {} {url} title={title:?} LOADING", tid.0);
                } else {
                    eprintln!("[poke] {role} tab {} {url} title={title:?} OK", tid.0);
                }
            }
            if !failed_msgs.is_empty() {
                *outcome = StepOutcome::Err(failed_msgs.join("; "));
            }
        }
        "state?" => {
            let confirm = s.confirm.as_ref().map(|c| match c {
                crate::confirm::SpaceConfirm::MoveBusy { title, why, dst, others, .. } => format!("MoveBusy {:?}", crate::confirm::move_busy_copy(title, why, dst, *others)),
                _ => "other".to_string(),
            });
            eprintln!("[poke] state space={:?} active={:?} confirm={confirm:?} focused={:?} pending_move={} kept={:?}", s.b.current().name, s.b.current().active.map(|t| t.0), tx.focused(), s.pending_move.is_some(), s.held.tabs().iter().map(|t| t.0).collect::<Vec<_>>());
            for t in s.b.tabs.values() {
                let sp = s.b.space(t.space).map(|sp| sp.name.clone()).unwrap_or_default();
                eprintln!("[poke]   tab {} space={sp:?} jar={:?} page_jar={:?} title={:?} url={}", t.id.0, s.b.tab_jar(t.id).map(|j| j.0), s.pages.jar(t.id).map(|j| j.map(|j| j.0)), t.title, t.url);
            }
            eprintln!("[poke]   toast={:?}", s.visible_toast().map(|t| (t.message.clone(), t.action.clone())));
        }
        // Words handed to the person's agent as ⌥↵ hands them over (a comma is written %2C).
        "ask" => {
            s.open_bar(crate::state::BarMode::NewTab, tx);
            let words = arg.replace("%2C", ",");
            let mut q = TextEdit::new(&words);
            q.set_selection(words.len(), words.len());
            s.bar.query = q;
            crate::agent_task::ask_from_bar(s, false, tx);
        }
        // Words added to the running task of the Space on screen, as the bar and the card add them.
        "add" => {
            let fid = crate::agent_task::busy_in(s, s.b.active_space);
            let ok = fid.is_some_and(|f| crate::agent_task::add(s, f, &arg.replace("%2C", ",")));
            eprintln!("[poke] added: {ok}");
            if !ok {
                *outcome = StepOutcome::Err("add: no running agent task in active Space".into());
            }
        }
        // What the pill is, where its window is, and who has the keys.
        "pill?" => eprintln!("[poke] pill {} key={:?} page_is_key={}", crate::agent_pill::describe(s), s.pills.key, s.b.current().active.is_some_and(|t| engine::page_is_key(t.into()))),
        // The crash report's card (`report.rs`): how it stands, opened, written on and sent.
        "report?" => eprintln!("[poke] report {}", crate::report::describe(s)),
        "report-read" => {
            if let Some(c) = &mut s.reports.card {
                c.reading = true;
                tx.animated();
            } else {
                *outcome = StepOutcome::Err("report-read: no open crash report".into());
            }
        }
        "report-write" => {
            if let Some(c) = &mut s.reports.card {
                c.note = rune::TextEdit::new(arg);
            } else {
                *outcome = StepOutcome::Err("report-write: no open crash report".into());
            }
        }
        "report-send" => {
            if s.reports.card.is_none() {
                *outcome = StepOutcome::Err("report-send: no open crash report".into());
                return;
            }
            crate::report::submit(s, tx);
        }
        // Opens the card, and makes it one line.
        "pill-open" => {
            if crate::agent_pill::describe(s) == "none" {
                *outcome = StepOutcome::Err("pill-open: no active agent pill".into());
                return;
            }
            crate::agent_pill::open(s, tx);
        }
        // Puts it there over the page, as a drag does: "pill-put=300:200", from the page's corner.
        "pill-put" => {
            if let Some([x, y]) = parse_finite_list::<2>(arg, ':') {
                use lointain_core::agent_place::{Across, Down, Place};
                s.pills.place = Some(Place { across: Across::Left, x: x as f32, down: Down::Top, y: y as f32 });
            } else {
                *outcome = StepOutcome::Err(format!("pill-put {arg:?}: want finite x:y"));
            }
        }
        "pill-small" => {
            if crate::agent_pill::describe(s) == "none" {
                *outcome = StepOutcome::Err("pill-small: no active agent pill".into());
                return;
            }
            crate::agent_pill::shrink(s, tx);
        }
        // Presses a button of the newest task's folder: stop, again, read, signin, install.
        "task" => {
            let Some(act) = crate::agent_rows::Act::ALL.into_iter().find(|a| a.name() == arg) else {
                *outcome = StepOutcome::Err(format!("task {arg:?}: want stop|again|read|signin|install"));
                return;
            };
            if let Some(fid) = s.tasks.handed.last().map(|h| h.0) {
                crate::agent_rows::press(s, fid, act, tx);
            } else {
                *outcome = StepOutcome::Err("task: no active agent task".into());
            }
        }
        "tasks?" => {
            for (sp, f) in s.b.spaces.iter().flat_map(|sp| sp.folders.iter().map(move |f| (sp, f))) {
                let Some(t) = f.task.as_deref() else { continue };
                eprintln!(
                    "[poke] task space={:?} folder={:?} running={} stoppable={} outcome={:?} detail={:?} sentence={:?} answer={:?} tabs={:?}",
                    sp.name,
                    f.name,
                    f.agent_running(),
                    crate::agent_task::stoppable(s, f.id),
                    t.outcome,
                    t.detail,
                    t.sentence,
                    t.answer,
                    f.tabs.iter().map(|&id| (id.0, s.b.tab(id).map(|x| x.url.clone()))).collect::<Vec<_>>(),
                );
            }
        }
        "back" => s.run(lointain_core::commands::Action::Back, tx),
        "retry-recovery" => {
            let Some(t) = s.b.current().active else {
                *outcome = StepOutcome::Err("retry-recovery: no active tab".into());
                return;
            };
            if !s.pages.is_failed(t) {
                *outcome = StepOutcome::Err("retry-recovery: active tab has no recovery screen".into());
                return;
            }
            s.retry_recovery(t);
            tx.animated();
        }
        // Runs page JS that copies some text into the title; `dump` prints it.
        "title-from" => {
            if arg.trim().is_empty() {
                *outcome = StepOutcome::Err("title-from: missing JS expression (use title-from=EXPR)".into());
                return;
            }
            if let Some(t) = s.b.current().active {
                engine::eval(t.into(), &format!("document.title = 'PAGE:' + (({arg}) || 'none')"));
            } else {
                *outcome = StepOutcome::Err("title-from: no active tab".into());
            }
        }
        // Lets the active tab's page go and makes a new one under the same key in one step
        // (the tightest sleep+wake race, proving `engine::close_tab` detaches the closing page).
        "sleep-wake" => {
            if let Some(t) = s.b.current().active {
                let slept = crate::sleep::let_page_go(s, t);
                s.ensure_engine_tab(t);
                eprintln!("[poke] sleep-wake tab={} slept={} created={}", t.0, slept, s.pages.is_live(t));
                tx.animated();
            }
        }
        // Places the active page at "x;y;w;h" directly (window not drawing is fine).
        "place" => {
            if let Some([x, y, w, h]) = parse_finite_list::<4>(arg, ';')
                && (-100_000.0..=100_000.0).contains(&x)
                && (-100_000.0..=100_000.0).contains(&y)
                && w > 0.0
                && w <= 20_000.0
                && h > 0.0
                && h <= 20_000.0
            {
                if let Some(t) = s.b.current().active {
                    engine::show(Some(t.into()), [x, y, w, h], None);
                }
            } else {
                *outcome = StepOutcome::Err(format!("place {arg:?}: want x;y;w;h within display bounds (w,h in 0..=20000)"));
            }
        }
        "page-rect" => {
            if let Some(t) = s.b.current().active {
                eprintln!("[poke] page-rect {:?}", engine::page_rect(t.into()).map(|r| r.map(f64::round)));
            }
        }
        // Real mouse input into the browser window's own UI at window points "x;y" (the sidebar,
        // the Spaces footer, menus), through AppKit, as a hand gives it: a click, a right click,
        // a ⌘-click, a ⇧-click, a double click, and a press dragged on to "x;y;x2;y2".
        "click-ui" | "rclick-ui" | "cmd-click-ui" | "shift-click-ui" | "dclick-ui" | "drag-ui" => {
            let (from, to) = if let Some([x, y]) = parse_finite_list::<2>(arg, ';') {
                ((x, y), (x, y))
            } else if let Some([x, y, x2, y2]) = parse_finite_list::<4>(arg, ';') {
                ((x, y), (x2, y2))
            } else {
                eprintln!("[poke] {name}: want finite x;y or x;y;x2;y2");
                *outcome = StepOutcome::Err(format!("{name} {arg:?}: want finite x;y or x;y;x2;y2"));
                return;
            };
            let (button, cmd, shift, clicks) = match name {
                "rclick-ui" => (1, false, false, 1),
                "cmd-click-ui" => (0, true, false, 1),
                "shift-click-ui" => (0, false, true, 1),
                "dclick-ui" => (0, false, false, 2),
                "drag-ui" => (2, false, false, 1),
                _ => (0, false, false, 1),
            };
            engine::ui_mouse(from, to, button, cmd, shift, clicks);
            tx.animated();
        }
        // The live oracle: the model's own invariants (`Browser::check`), at most one overlay
        // modal open, and no page on screen but the active tab and its split partner.
        // A page out of place is judged again half a second later (`check?again`): the frame
        // that makes a new tab active places its page a moment after, so only a page that stays
        // out of place is a fault.
        "check?" | "check?again" => {
            let mut bad = s.b.check();
            let mut stray = Vec::new();
            let modals = [
                ("bar", s.bar.open),
                ("confirm", s.confirm.is_some()),
                ("switcher", s.switcher.is_visible()),
                ("tab_menu", s.tab_menu.is_some()),
                ("page_menu", s.page_menu.is_some()),
            ];
            let open: Vec<&str> = modals.iter().filter(|m| m.1).map(|m| m.0).collect();
            if open.len() > 1 {
                bad.push(format!("modals overlap {open:?}"));
            }
            let active = s.b.current().active;
            let partner = s.b.active_split().zip(active).and_then(|(sp, a)| sp.partner(a));
            let want: Vec<engine::PageKey> = active.into_iter().chain(partner).map(Into::into).collect();
            let shown = engine::visible_pages();
            for k in &shown {
                if !want.contains(k) {
                    stray.push(format!("page {k} on screen but not the active tab or its partner {want:?}"));
                }
            }
            for (k, flag, on_screen, _, _) in engine::page_windows() {
                if on_screen && !flag {
                    stray.push(format!("page {k} window on screen behind the engine's back"));
                }
                if on_screen && !want.contains(&k) {
                    stray.push(format!("page {k} window on screen, wanted {want:?}"));
                }
            }
            if !stray.is_empty() {
                if name == "check?" {
                    eprintln!("[poke] check pending {stray:?}");
                    PLAN.with(|p| {
                        if let Some(plan) = p.borrow_mut().as_mut() {
                            if plan.sequential {
                                plan.steps.insert(plan.next, Entry { when: Schedule::After(0.5), action: "check?again".into() });
                            } else {
                                let at = plan.start.elapsed().as_secs_f64() + 0.5;
                                let offset = plan.steps[plan.next..]
                                    .iter()
                                    .position(|e| matches!(e.when, Schedule::At(t) if t > at))
                                    .map_or(plan.steps.len(), |i| plan.next + i);
                                plan.steps.insert(offset, Entry { when: Schedule::At(at), action: "check?again".into() });
                            }
                        }
                    });
                    if bad.is_empty() {
                        *outcome = StepOutcome::Pending;
                        return;
                    }
                } else {
                    bad.extend(stray);
                }
            }
            if bad.is_empty() {
                let order: Vec<u64> = s.b.current().ordered().map(|t| t.0).collect();
                let pinned: Vec<u64> = s.b.current().pinned.iter().map(|t| t.0).collect();
                eprintln!(
                    "[poke] check ok tabs={} spaces={} space={:?} active={:?} shown={shown:?} modal={open:?} order={order:?} pinned={pinned:?} spaces={:?}",
                    s.b.tabs.len(),
                    s.b.spaces.len(),
                    s.b.current().name,
                    active.map(|t| t.0),
                    s.b.spaces.iter().map(|sp| sp.name.as_str()).collect::<Vec<_>>()
                );
            } else {
                eprintln!("[poke] check BAD {bad:?}");
                *outcome = StepOutcome::Err(format!("check BAD: {bad:?}"));
            }
        }
        // Screenshots of the browser window and each page window on screen into
        // $LOINTAIN_SHOTS/NAME-ui.png and NAME-page-K.png (window-server captures, no focus).
        "shot" => {
            if arg.trim().is_empty() || arg.contains('/') || arg.contains('\\') || arg.contains("..") {
                *outcome = StepOutcome::Err(format!("shot {arg:?}: want plain filename prefix without path separators or '..'"));
                return;
            }
            tx.animated();
            let dir = std::env::var("LOINTAIN_SHOTS").unwrap_or_else(|_| "target/break-live/shots".into());
            let _ = std::fs::create_dir_all(&dir);
            let (ui, pages) = engine::window_numbers();
            let mut all: Vec<(String, isize)> = ui.map(|n| (format!("{arg}-ui"), n)).into_iter().collect();
            all.extend(pages.into_iter().map(|(k, n)| (format!("{arg}-page-{k}"), n)));
            for (n, title, f) in engine::visible_windows() {
                if !all.iter().any(|(_, m)| *m == n) {
                    eprintln!("[poke] shot window #{n} {title:?} frame={:?}", f.map(f64::round));
                    all.push((format!("{arg}-win-{n}"), n));
                }
            }
            for (file, n) in all {
                let path = format!("{dir}/{file}.png");
                eprintln!("[poke] shot {path}");
                // sweep: allow, a test-only screenshot that draws nothing
                let _ = std::process::Command::new("/usr/sbin/screencapture").args(["-x", "-o", "-l", &n.to_string(), &path]).spawn();
            }
        }
        // Answers Chromium's "Leave site?" dialog (260x226 points): "cancel" or "leave".
        "click-dialog" => {
            // Or "x;y": any point of the newest dialog window (a JavaScript alert or confirm).
            let at = if arg == "leave" {
                (189.0, 196.0)
            } else if arg == "cancel" {
                (71.0, 196.0)
            } else if let Some([x, y]) = parse_finite_list::<2>(arg, ';')
                && (-100_000.0..=100_000.0).contains(&x)
                && (-100_000.0..=100_000.0).contains(&y)
            {
                (x, y)
            } else {
                *outcome = StepOutcome::Err(format!("click-dialog {arg:?}: want cancel|leave|x;y"));
                return;
            };
            eprintln!("[poke] click-dialog {arg} -> window {:?}", engine::click_dialog(at));
        }
        // Planted failure for the break-live harness's own check (scripts/break-live/planted/):
        // the process ends as a crash does.
        "crash-plant" => std::process::abort(),
        // Windows on screen that are neither the browser window, a page, nor one of the app's own
        // overlays: a picker or dialog left behind (break-live REJECTs "extra windows [(").
        "extra-windows?" => {
            let (ui, pages) = engine::window_numbers();
            let extra: Vec<(isize, String, [f64; 4])> = engine::visible_windows()
                .into_iter()
                .filter(|(n, title, _)| Some(*n) != ui && !pages.iter().any(|(_, m)| m == n) && !title.starts_with("Lointain"))
                .map(|(n, t, f)| (n, t, f.map(f64::round)))
                .collect();
            eprintln!("[poke] extra windows {extra:?}");
        }
        "windows" => engine::dump_windows(arg),
        // Opens one of the overlays over the page, or closes them all. The peek, a tab's preview and a
        // link's address show only while Lointain is the active app, which a background run never is:
        // `FORCED_OVERLAY` asks their real `place_*` callers to present them through `OverlayRegistry`
        // (`step_panel` / `step_hud`) on this frame instead of bypassing the lifecycle seam.
        "overlay" => {
            use crate::Overlay as O;
            match arg {
                "peek" => FORCED_OVERLAY.with(|f| f.set(Some(O::Peek))),
                "hover" => FORCED_OVERLAY.with(|f| f.set(Some(O::Hover))),
                "status" => FORCED_OVERLAY.with(|f| f.set(Some(O::Status))),
                "nav" => {
                    FORCED_OVERLAY.with(|f| f.set(None));
                    crate::nav_history::open(s, crate::nav_history::NavDirection::Back, [60.0, 8.0, 28.0, 28.0], false, true, tx);
                }
                "preview" => {
                    FORCED_OVERLAY.with(|f| f.set(None));
                    let Some(tab) = s.b.current().active else {
                        *outcome = StepOutcome::Err("overlay preview: no active tab".into());
                        return;
                    };
                    s.open_link_preview(Some(tab), "http://127.0.0.1:9/", false, tx);
                }
                "gone" | "none" | "" => {
                    FORCED_OVERLAY.with(|f| f.set(None));
                    s.close_nav_history();
                    s.close_link_preview_quiet();
                }
                _ => {
                    *outcome = StepOutcome::Err(format!("overlay {arg:?}: want peek|hover|status|nav|preview|gone"));
                    return;
                }
            }
            tx.animated();
        }
        "overlays?" => {
            for o in crate::Overlay::ALL.into_iter().filter(|o| o.is_child()) {
                let said = o.window(s).and_then(|w| w.window_number()).map_or("none".into(), engine::describe_overlay);
                eprintln!("[poke] overlay {arg} {o:?} {said}");
            }
        }
        "keep-bar" => {
            KEEP_BAR.with(|k| k.set(true));
            engine::keep_popover_open(true);
        }
        "type" => {
            if !has_arg {
                *outcome = StepOutcome::Err("type: missing '=TEXT' (use 'type=' to clear the bar)".into());
                return;
            }
            let mut q = TextEdit::new(arg);
            q.set_selection(arg.len(), arg.len());
            s.bar.query = q;
            s.bar.sel = 0;
        }
        "down" => s.bar.sel = (s.bar.sel + 1).min(s.results().len().saturating_sub(1)),
        "enter" => {
            let item = s.results().into_iter().nth(s.bar.sel);
            s.choose(item, false, tx);
        }
        "esc" => s.close_bar(tx),
        "dump" => {
            let r = s.results();
            eprintln!("[poke] bar open={} query={:?} results={}", s.bar.open, s.bar.query.text, r.len());
            for (i, it) in r.iter().take(8).enumerate() {
                eprintln!("[poke]   {}{} {:?} — {}", if i == s.bar.sel { ">" } else { " " }, i, it.kind, it.title);
            }
            eprintln!("[poke] tabs={} active={:?} first_frame_ms={:?}", s.b.tabs.len(), s.b.current().active, s.bar.first_frame_ms);
            eprintln!("[poke] transparency={:?} space colour={:?}", s.config().transparency, s.b.current().color(&s.theme));
            eprintln!("[poke] sidebar={} keys: bar={:?} sidebar={:?} binds={}", s.sidebar, s.keymap().hint("bar.open"), s.keymap().hint("sidebar.toggle"), s.keymap().binds.len());
            eprintln!("[poke] find mode={} searched={:?} found={:?}", s.bar.mode == crate::state::BarMode::Find, s.find.searched, s.find.found);
            if let Some(t) = s.b.active_tab() {
                eprintln!("[poke] active title={:?} url={}", t.title, t.url);
                eprintln!("[poke] secure={:?} pending={:?} failed={}", s.pages.secure(t.id), s.pages.pending(t.id), s.is_failed(t.id));
                if let Some(rec) = s.pages.recovery(t.id) {
                    eprintln!("[poke] recovery kind={:?} heading={:?} retrying={}", rec.kind, rec.heading(), rec.retrying);
                } else {
                    eprintln!("[poke] recovery none");
                }
            }
        }
        // Its own line in the log is all it is for: a script waits for it (check-live-focus.sh).
        "plan-end" => {}
        _ => {
            let msg = unknown_step_msg("poke step", step);
            *outcome = StepOutcome::Err(msg);
            eprintln!("[poke] unknown step {step:?}");
        }
    }
}

/// Where the live swipe checks put the pointer: over the sidebar's tab list (window points).
const SWIPE_AT: (f64, f64) = (120.0, 330.0);

// ---- Unit tests ----

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_keeps_absolute_plans_sorted_and_non_sequential() {
        let (steps, seq) = parse("5:dump,1:keep-bar,3.5:open=https://a.test/");
        assert!(!seq);
        assert_eq!(steps, vec![
            Entry { when: Schedule::At(1.0), action: "keep-bar".into() },
            Entry { when: Schedule::At(3.5), action: "open=https://a.test/".into() },
            Entry { when: Schedule::At(5.0), action: "dump".into() },
        ]);
    }

    #[test]
    fn parse_preserves_order_for_relative_and_wait_steps() {
        let (steps, seq) = parse("wait-loaded,then:dump,+0.4:go=http://a.test/,wait-url@8=a.test,+0.2:quit");
        assert!(seq);
        assert_eq!(steps, vec![
            Entry { when: Schedule::After(0.0), action: "wait-loaded".into() },
            Entry { when: Schedule::After(0.0), action: "dump".into() },
            Entry { when: Schedule::After(0.4), action: "go=http://a.test/".into() },
            Entry { when: Schedule::After(0.0), action: "wait-url@8=a.test".into() },
            Entry { when: Schedule::After(0.2), action: "quit".into() },
        ]);
        assert_eq!(parse_wait("wait-url@8=a.test"), Ok(("wait-url", 8.0, "a.test")));
        assert_eq!(parse_wait("wait-loaded"), Ok(("wait-loaded", 15.0, "")));
        assert!(parse_wait("wait-popover@-1").is_err());
        assert!(parse_wait("wait-popover@0").is_err());
        assert!(parse_wait("wait-popover@nan").is_err());
        assert!(parse_wait("wait-popover@inf").is_err());
    }

    #[test]
    fn wait_loaded_fails_immediately_on_failed_page_and_rejects_bad_timeouts() {
        let t0 = Instant::now();
        let mut plan = Plan::from_str("wait-loaded,wait-popover@-1,then:dump,5:quit", t0);
        let r = plan.advance(
            t0 + Duration::from_millis(50),
            |name, _| if name == "wait-loaded" { WaitCheck::Failed("recovery kind=Unavailable".into()) } else { WaitCheck::Pending },
            || "failed=true".into(),
        );
        assert!(r.logs.iter().any(|l| l.contains("wait-loaded FAILED (recovery kind=Unavailable; failed=true)")));
        assert!(r.logs.iter().any(|l| l.contains("wait-popover@-1 FAILED (invalid wait timeout")));
        assert_eq!(r.due, vec!["dump"]);
    }

    #[test]
    fn wait_loaded_reports_failed_only_after_retry_finishes_and_rejects_bad_args() {
        let mut s = State::demo();
        let active = s.b.current().active.expect("active tab");
        let mut rec = crate::recovery::RecoveryState::unavailable("http://127.0.0.1:47184/");
        rec.retrying = true;
        s.pages.set_recovery(active, rec);
        // While a retry is in flight (as after `retry-recovery`), wait-loaded must stay Pending.
        assert_eq!(wait_ready(&s, "wait-loaded", ""), WaitCheck::Pending);
        // Once retry ends with recovery still present and not loading, wait-loaded fails immediately.
        s.pages.recovery_mut(active).unwrap().retrying = false;
        s.b.tab_mut(active).unwrap().loading = false;
        let check = wait_ready(&s, "wait-loaded", "");
        assert!(matches!(check, WaitCheck::Failed(ref msg) if msg.contains("Unavailable")), "got {check:?}");
        assert_eq!(wait_ready(&s, "wait-recovery", ""), WaitCheck::Ready);

        // Numeric list parser rejects NaN, Inf, and dropped junk fields.
        assert!(parse_finite_list::<4>("nan;nan;nan;nan", ';').is_none());
        assert!(parse_finite_list::<4>("253;oops;9;1058;842", ';').is_none());
        assert_eq!(parse_finite_list::<4>("253;9;1058;842", ';'), Some([253.0, 9.0, 1058.0, 842.0]));
        assert!(parse_wait("wait-tabs=abc").is_err());
        assert!(parse_wait("wait-space=").is_err());
    }

    #[test]
    fn live_check_bad_and_bad_args_return_err() {
        let mut rt = rune::App::new(crate::spec()).headless_runtime((1320.0, 860.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        // Overlapping modals trigger check BAD -> Err from run_live.
        let mut bad_res = None;
        let mut arg_errs = Vec::new();
        rt.update(|s, tx| {
            s.bar.open = true;
            s.confirm = Some(crate::confirm::SpaceConfirm::EndPrivate { return_focus: None });
            bad_res = Some(run_live(s, "check?", tx));
            s.bar.open = false;
            s.confirm = None;
            for step in [
                "clear-history=junk",
                "select=99999",
                "space=NoSuchSpace",
                "move=NoSuchSpace",
                "scheme=purple",
                "swipe=abc",
                "drag-at=junk",
                "scroll=junk",
                "click-page=junk",
                "popup-dock=junk",
                "modifiers=junk",
                "keep-bar=junk",
                "overlay=junk",
                "place=nan;nan;nan;nan",
                "place=253;oops;9;1058;842",
                "frame=nan;nan;nan;nan",
                "frame=1e300;0;1e300;1e300",
                "click-dialog=junk",
                "click-dialog=1;oops;2",
                "task=junk",
                "reply=junk",
                "remove-page=junk",
                "go=",
                "open=",
                "split-open=",
                "shot=../escape",
                "wait-recovery=junk@1",
                "point-top=1e300",
                "click-partner",
                "task=stop",
                "popup",
                "retry-recovery",
                "drag-end",
                "toast-action",
                "find-next",
                "type",
                "reply=yes",
                "stray=Nowhere",
                "popup-dock",
                "open-ext",
                "add=hi",
                "report-send",
                "split-flip",
                "accept",
                "cancel",
                "pill-open",
                "pill-small",
                "report-read",
                "report-write=x",
                "folder",
                "title-from=",
                "enter",
            ] {
                arg_errs.push((step, run_live(s, step, tx).is_err()));
            }
        });
        assert!(matches!(bad_res, Some(Err(ref e)) if e.contains("check BAD")), "expected check BAD Err, got {bad_res:?}");
        for (step, is_err) in arg_errs {
            assert!(is_err, "expected {step:?} to fail with Err");
        }
        assert_eq!(suggest_step("opne=https://example.com"), Some("open"));
        assert_eq!(suggest_step("wait-laoded"), Some("wait-loaded"));
        assert!(step_list_text().contains("wait-loaded"));
        assert!(step_list_text().contains("status?"));
    }

    #[test]
    fn wait_gates_block_until_ready_and_reject_unknown_names() {
        let t0 = Instant::now();
        let mut plan = Plan::from_str("wait-loaded,wait-tpyo=x,then:dump,+0.2:quit,10:quit", t0);
        assert_eq!(plan.deadline, Some((10.0, "quit".into())));

        // Still pending at t0 + 0.1s: nothing fires yet.
        let r1 = plan.advance(t0 + Duration::from_millis(100), |_, _| WaitCheck::Pending, || "st".into());
        assert!(r1.due.is_empty() && r1.logs.is_empty() && !r1.done);

        // Becomes ready at t0 + 0.5s; unknown wait immediately follows and logs unknown (never ok), then dump runs.
        let r2 = plan.advance(
            t0 + Duration::from_millis(500),
            |name, _| if name == "wait-loaded" { WaitCheck::Ready } else { WaitCheck::Unknown },
            || "st".into(),
        );
        assert!(r2.logs.iter().any(|l| l.starts_with("[poke] wait-loaded ok")));
        assert!(r2.logs.iter().any(|l| l == "[poke] unknown wait wait-tpyo=x"));
        assert!(!r2.logs.iter().any(|l| l.contains("wait-tpyo=x ok")));
        assert_eq!(r2.due, vec!["dump"]);

        // +0.2:quit fires after 0.2s and clears the trailing deadline.
        let r3 = plan.advance(t0 + Duration::from_millis(750), |_, _| WaitCheck::Ready, || "st".into());
        assert_eq!(r3.due, vec!["quit"]);
        assert_eq!(plan.deadline, None);
    }

    #[test]
    fn wait_timeout_logs_state_and_trailing_quit_is_a_hard_deadline() {
        let t0 = Instant::now();
        let mut plan = Plan::from_str("wait-popover@2,wait-rect@5,3:quit", t0);
        assert_eq!(plan.deadline, Some((3.0, "quit".into())));

        // At 0s wait-popover starts; at 2.1s it times out and wait-rect starts.
        let _ = plan.advance(t0, |_, _| WaitCheck::Pending, || "mock-state".into());
        let r1 = plan.advance(t0 + Duration::from_millis(2100), |_, _| WaitCheck::Pending, || "mock-state".into());
        assert!(r1.logs.iter().any(|l| l.contains("wait-popover@2 TIMEOUT") && l.contains("mock-state")));
        assert!(r1.due.is_empty());

        // At 3.05s the hard deadline fires quit even though wait-rect@5 has 4s left.
        let r2 = plan.advance(t0 + Duration::from_millis(3050), |_, _| WaitCheck::Pending, || "mock-state".into());
        assert_eq!(r2.due, vec!["quit"]);
        assert!(r2.done);
        assert!(r2.logs.iter().any(|l| l.contains("deadline 3.0s exceeded while waiting on wait-rect@5")));
    }
}
