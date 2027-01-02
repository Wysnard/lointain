//! Consolidated, pure browser-agent security and validation policy.
//!
//! Single auditable decision layer for every browser-agent IPC request (zero Rune, zero Chromium,
//! zero wall-clock I/O). `crates/app/src/ipc.rs` delegates all policy checks here and only applies
//! the resulting state/engine effects:
//!
//! 1. **Stage 1 — Outer & Inner Authorization**: release-mode envelope check (`allows_envelope`),
//!    single-layer `WithTimeout` unwrapping (`unwrap_agent_request`), shape-before-token reach
//!    checking (`request_shape_tab`, `authorize`), `MAX_RUN_TABS` enforcement (`check_tab_limit`),
//!    and bar-task `Press` and `Eval` refusal (`check_task_allowed`, closing G3).
//! 2. **Stage 2 — Scheme-Safe URL Resolution (G1)**: rejects explicit dangerous/non-web schemes
//!    (including WHATWG control/whitespace obfuscation and arbitrary non-`http(s)` `scheme://`)
//!    *before* `url::interpret` (`has_forbidden_agent_scheme`, `resolve_agent_url`), while
//!    preserving `hotel.example`, `localhost:3000`, `example.com:8080`, `site:example.com halls`,
//!    and `about:blank`.
//! 3. **Stage 3 — Unified Read Classification & Tab Redaction (G2)**: every `Verb::Read` command
//!    (`Text`, `Snapshot`, `Screenshot`) taints `EgressGuard` (`is_agent_read`); a `Click`, `Type` or
//!    `Wait`, whose answer carries the page's words, taints it once answered
//!    (`answer_carries_page_words`); and unread pre-existing tabs are redacted to origin in
//!    `folders tabs` (`redact_unread_tab_url`).
//! 4. **Stage 4 — Outbound Action Gate, Origin Pinning & Weigh Revalidation (G4, G5)**: pins the
//!    expected origin across `HeldEgress`, `Weigh`, `TypeFocus`, `TypeInsert`, and `StateReadback`
//!    (`TypeOriginPin`, `check_type_origin_drift`), checks caller disconnect on `Weigh` (`decide_weigh`),
//!    and preserves every existing `Held` revalidation invariant (target identity, URL, amounts,
//!    risky-to-harmless fail-closed, `Type { submit: true }` double gate). A yes to a cross-origin
//!    link belongs to the click that asked for it (`LinkApproval`).
//!
//! ## Honest limits
//! - **In-page JS timing & `CLICK_JS` synthetic fallback**: `CLICK_JS` runs before mouse-event
//!   dispatch and may synchronously invoke `.click()` (`done: true`) on certain labelled/dropdown
//!   controls (replacing mouse events); same-origin DOM mutations or navigations triggered inside
//!   Chromium *after* `CLICK_JS` (`done: true`), `Input.dispatchMouseEvent`, or `Input.insertText`
//!   has executed cannot be recalled from the browser main thread. Pinning and caller liveness stop
//!   every URL/origin transition *before* `Input.dispatchMouseEvent` (exact URL for `Click`),
//!   *before* `Input.insertText` (origin for `Type`, exact URL once approved), and *before* `Enter`.
//! - **Between the page's answer and the press**: an approved press also compares the address the page
//!   gives itself ([`check_answer_address`]). What the page does in the moment after that answer is
//!   seen at the next step: the text may have gone in elsewhere, and Enter is then not pressed. A page
//!   made to deceive can lie in its answer, as it can about everything else it shows.
//! - **Another conversation at the same address**: an approved press is asked what it is again after
//!   the yes, but that says the button, the amounts and the kind of field, not whose conversation it
//!   is. When a page changes that without its address, nothing here can tell.
//! - **A navigation the page starts itself**: a click or typing is refused while the tab is known to
//!   be on its way to another origin (`is_leaving`), but a navigation a page starts is known only
//!   once Chromium reports it, and what was sent just before lands where it lands.
//! - **Unread pre-existing tab titles**: `folders tabs` redacts unread pre-existing tab URLs to
//!   their origin (M4) while intentionally keeping tab titles so an agent can identify which tab
//!   the person asked about before reading it. A `Goto` also answers with the title it reached,
//!   and neither counts as a read.

use crate::agent_egress::{self, EgressAction, EgressGuard, EgressHold};
use crate::agent_risk::{self, Risk, Target};
use crate::agent_row::{MAX_QUESTION, Verb, agent_text};
use crate::agent_run::{self, Runs};
use crate::cli::{FolderCmd, IpcRequest, WaitSpec};
use crate::model::{Browser, FolderId, TabId};
use crate::page_op::{ActionGuardStage, PAGE_ELSEWHERE, PageRequest};
use crate::url::{self, Typed};

/// Error returned when a bar task attempts a raw IPC `Press` (closing G3; matches MCP, which
/// exposes no `press` tool because `Press` has no target selector and can submit forms or
/// exfiltrate data one keystroke at a time).
pub const AGENT_PRESS_REFUSED: &str = "raw key presses are not permitted for browser tasks: use `click` or `type` instead";

/// Error returned when a bar task asks to run its own script (`Eval`): one script can read a page and
/// send it, or press anything, inside the one call, past every gate below. `lointain mcp` has no such
/// tool.
pub const AGENT_EVAL_REFUSED: &str = "running scripts is not permitted for browser tasks: read the page, click or type instead";

/// Error returned when a tab navigates to another origin mid-flight during `Click` before mouse
/// events are dispatched.
pub const CLICK_ORIGIN_MOVED: &str = "not clicked: the page moved to another origin; read the page again before trying again";

/// Error returned when a tab navigates to another URL on the same origin mid-flight during `Click`
/// before mouse events are dispatched (matching `HeldPress`'s exact-URL guarantee).
pub const CLICK_URL_MOVED: &str = "not clicked: the page's address changed, is changing, or could not be checked; read the page again before trying again";

/// Error returned when a tab navigates to another origin mid-flight during `Type` before
/// `Input.insertText` is sent (closing G4).
pub const TYPE_ORIGIN_MOVED: &str = "not typed: the page moved to another origin; read the page again before trying again";

/// Error returned when a tab navigates to another origin *after* `Input.insertText` was already
/// sent, stopping `Enter` submission without misleading the agent into typing a second time.
pub const TYPE_SUBMIT_ORIGIN_MOVED: &str = "typed, but not submitted: the page moved to another origin; read the page again before trying again";

/// The page is no longer the one the person said yes to, on the same site, before the text went in
/// and after: another address, on its way to one, or it could not say.
pub const TYPE_APPROVED_PAGE_MOVED: &str = "not typed: this may no longer be the page the person said yes to (its address changed, is changing, or could not be checked); read the page again before trying again";
pub const TYPE_SUBMIT_APPROVED_PAGE_MOVED: &str = "typed, but not sent: the text went in, but this may no longer be the page the person said yes to (its address changed, is changing, or could not be checked). Read the page again: the text may still be in its field. On a site that changes its address as you type, type without `submit` and click its send button";

/// The same three while the tab has only been asked to go elsewhere and has not got there
/// ([`is_leaving`]): reading waits for the load, so it is the next step.
pub const CLICK_PAGE_LEAVING: &str = "not clicked: the tab is still on its way to another page: wait for it, or open an address in this tab";
pub const TYPE_PAGE_LEAVING: &str = "not typed: the tab is still on its way to another page: wait for it, or open an address in this tab";
pub const TYPE_SUBMIT_PAGE_LEAVING: &str = "typed, but not submitted: the tab is still on its way to another page: wait for it, or open an address in this tab";

/// Error returned when a held risky target mutates into a non-risky element while awaiting approval.
pub const ELEMENT_CHANGED_HARMLESS: &str = "not pressed: the element changed while the person was being asked; read the page again";

/// Schemes without `://` that an agent must never navigate to or turn into a search query (G1).
/// `about:` is handled separately so exact `about:blank` remains allowed; `intent://` and other
/// authority schemes are rejected generically by `has_authority_slashes`. Note: `javascript:` and
/// `data:` fail closed even with a space after `:` because Chromium executes `javascript: alert(1)`.
const FORBIDDEN_NON_AUTHORITY_SCHEMES: &[&str] = &[
    "javascript",
    "data",
    "vbscript",
    "blob",
    "file",
    "chrome",
    "chrome-extension",
    "chrome-untrusted",
    "devtools",
    "lointain",
    "view-source",
    "filesystem",
    "mailto",
    "tel",
    "sms",
    "ftp",
    "ftps",
    "ws",
    "wss",
    "magnet",
];

// ---- Stage 1: Outer & Inner Authorization ---------------------------------------------------

/// Whether the live IPC socket accepts `req` in a `dev` or release (`!dev`) build.
/// Released builds admit only `AsAgent` envelopes; inner shape and token scope are then enforced
/// by [`authorize`].
pub fn allows_envelope(req: &IpcRequest, dev: bool) -> bool {
    dev || matches!(req, IpcRequest::AsAgent { .. })
}

/// Unwraps at most one `IpcRequest::WithTimeout` wrapper inside `IpcRequest::AsAgent`.
/// A nested `WithTimeout(WithTimeout(..))` stays wrapped so [`request_shape_tab`] refuses it with
/// [`agent_run::AGENT_REACH`].
pub fn unwrap_agent_request(req: IpcRequest) -> (IpcRequest, Option<u64>) {
    match req {
        IpcRequest::WithTimeout { timeout_ms, req } => (*req, Some(timeout_ms)),
        other => (other, None),
    }
}

/// Checks whether `req`'s *shape* is within any agent run's reach, returning the targeted tab (if
/// any) or [`agent_run::AGENT_REACH`]. Always runs *before* token validation so a disallowed shape
/// reveals nothing about whether a token exists.
pub fn request_shape_tab(req: &IpcRequest) -> Result<Option<TabId>, &'static str> {
    match req {
        IpcRequest::Folder {
            cmd: FolderCmd::Open { .. }
                | FolderCmd::Tabs
                | FolderCmd::Say { .. }
                | FolderCmd::Ask { .. }
                | FolderCmd::Done
                | FolderCmd::Stop
                | FolderCmd::DoneWith { .. }
                | FolderCmd::StopWith { .. }
                | FolderCmd::FinishWith { .. },
        } => Ok(None),
        IpcRequest::Wait { spec: WaitSpec::Ms { .. }, .. } => Ok(None),
        IpcRequest::Goto { tab: Some(t), .. }
        | IpcRequest::Snapshot { tab: Some(t), .. }
        | IpcRequest::Eval { tab: Some(t), .. }
        | IpcRequest::Text { tab: Some(t), .. }
        | IpcRequest::Scroll { tab: Some(t), .. }
        | IpcRequest::Screenshot { tab: Some(t), .. }
        | IpcRequest::Click { tab: Some(t), .. }
        | IpcRequest::Type { tab: Some(t), .. }
        | IpcRequest::Press { tab: Some(t), .. }
        | IpcRequest::Wait { tab: Some(t), .. } => Ok(Some(TabId(*t))),
        _ => Err(agent_run::AGENT_REACH),
    }
}

/// Verified agent folder and optional target tab produced by [`authorize`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthorizedAgent {
    pub fid: FolderId,
    pub tab: Option<TabId>,
}

/// Authorizes an unwrapped agent request against `runs` and `browser`:
/// 1. Shape check first (`AGENT_REACH`, independent of token validity).
/// 2. Constant-time live token lookup, non-private space check, running-folder check, and bound-space check (`REFUSED`).
/// 3. Tab scope check (`REFUSED`): own folder tab or bound-Space open web tab (`may_visit`).
pub fn authorize(runs: &Runs, browser: &Browser, token: &str, req: &IpcRequest) -> Result<AuthorizedAgent, &'static str> {
    let tab = request_shape_tab(req)?;
    let fid = runs.folder(token, browser).ok_or(agent_run::REFUSED)?;
    if let Some(t) = tab
        && !runs.accessible(fid, t, browser)
    {
        return Err(agent_run::REFUSED);
    }
    Ok(AuthorizedAgent { fid, tab })
}

/// Pre-execution policy gate for bar tasks (`is_task`): refuses raw IPC `Press` (closing G3) and
/// `Eval` before any run-log update, download blocking, or CDP emission.
pub fn check_task_allowed(req: &IpcRequest, is_task: bool) -> Result<(), &'static str> {
    match req {
        IpcRequest::Press { .. } if is_task => Err(AGENT_PRESS_REFUSED),
        IpcRequest::Eval { .. } if is_task => Err(AGENT_EVAL_REFUSED),
        _ => Ok(()),
    }
}

/// Enforces [`agent_run::MAX_RUN_TABS`] before opening a new tab for an agent run.
pub fn check_tab_limit(runs: &Runs, fid: FolderId) -> Result<(), String> {
    if runs.tabs_of(fid).count() >= agent_run::MAX_RUN_TABS {
        return Err(format!("a run holds at most {} tabs: hand the folder back first", agent_run::MAX_RUN_TABS));
    }
    Ok(())
}

/// The answer to a command that came while another was under way in its tab ([`waits_its_turn`]).
pub const TAB_BUSY: &str = "another command is still under way in this tab, or waits for the person: try again once it is over";

/// The commands that act on a page. One at a time in a tab: until it is answered, whatever it waits
/// for, no other may move the page under it. A picture of the whole page counts: Chromium lays the page
/// out anew for it. A typing found its field and then pressed Enter; a second
/// one in between put the focus on a Pay button, and Enter paid. A scroll moves a button from under the
/// mouse, and a script can do all of it.
pub fn acts_on_page(req: &IpcRequest) -> bool {
    matches!(
        req,
        IpcRequest::Click { .. }
            | IpcRequest::Type { .. }
            | IpcRequest::Press { .. }
            | IpcRequest::Goto { .. }
            | IpcRequest::Scroll { .. }
            | IpcRequest::Eval { .. }
            | IpcRequest::Screenshot { full_page: true, .. }
    )
}

/// The commands refused while one of those is under way in the tab: the same, and a snapshot, which
/// gives the page's elements new numbers (`@e1`) at once. Reading the text, a picture of what shows
/// and waiting change nothing.
pub fn waits_its_turn(req: &IpcRequest) -> bool {
    acts_on_page(req) || matches!(req, IpcRequest::Snapshot { .. })
}

/// What a page command does, as the run's pill/row words it.
pub fn verb_of(req: &IpcRequest) -> Option<Verb> {
    Some(match req {
        IpcRequest::Goto { .. } => Verb::Open,
        IpcRequest::Snapshot { .. } | IpcRequest::Eval { .. } | IpcRequest::Text { .. } | IpcRequest::Screenshot { .. } => Verb::Read,
        IpcRequest::Click { .. } => Verb::Click,
        IpcRequest::Type { .. } | IpcRequest::Press { .. } => Verb::Type,
        IpcRequest::Scroll { .. } => Verb::Scroll,
        IpcRequest::Wait { .. } => Verb::Wait,
        _ => return None,
    })
}

// ---- Stage 2: Scheme-Safe URL Resolution (G1) -----------------------------------------------

fn is_rfc3986_scheme(s: &str) -> bool {
    let bytes = s.as_bytes();
    !bytes.is_empty()
        && bytes[0].is_ascii_alphabetic()
        && bytes.iter().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

/// True when `raw` begins with an explicit non-web / dangerous scheme that must be rejected
/// *before* `url::interpret` (which would otherwise treat `javascript:alert(1)` as a search query).
///
/// Strips leading/trailing whitespace and C0 controls plus embedded `\t`/`\r`/`\n` (matching
/// WHATWG URL preprocessing) when checking scheme prefixes so obfuscated forms like
/// `java\tscript:alert(1)` are caught, while preserving `hotel.example`, `localhost:3000`,
/// `example.com:8080`, `[::1]:8080`, `site:example.com halls`, and exact `about:blank`.
pub fn has_forbidden_agent_scheme(raw: &str) -> bool {
    let trimmed = raw.trim_matches(|c: char| c.is_whitespace() || c.is_control());
    let Some(colon) = trimmed.find(':') else {
        return false;
    };
    let before = &trimmed[..colon];
    // A literal space or URL delimiter before `:` means this is a search query, path, or IPv6 literal,
    // not a scheme prefix (`\t`/`\r`/`\n` are NOT spaces and are stripped below per WHATWG).
    if before.bytes().any(|b| matches!(b, b' ' | b'/' | b'\\' | b'?' | b'#')) {
        return false;
    }
    let scheme: String = before
        .chars()
        .filter(|&c| !c.is_control())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if !is_rfc3986_scheme(&scheme) {
        return false;
    }
    let after = &trimmed[colon + 1..];
    let after_no_tabs: String = after.chars().filter(|&c| !matches!(c, '\t' | '\r' | '\n')).collect();
    let has_authority_slashes = after_no_tabs.len() >= 2
        && after_no_tabs.as_bytes()[..2].iter().all(|&b| b == b'/' || b == b'\\');
    if has_authority_slashes {
        return scheme != "http" && scheme != "https";
    }
    if scheme == "about" {
        let compact: String = trimmed
            .chars()
            .filter(|&c| !matches!(c, '\t' | '\r' | '\n'))
            .map(|c| c.to_ascii_lowercase())
            .collect();
        return compact != "about:blank";
    }
    FORBIDDEN_NON_AUTHORITY_SCHEMES.contains(&scheme.as_str())
}

/// Resolves a URL supplied by an agent (`FolderCmd::Open`), enforcing scheme safety *before*
/// `url::interpret` and [`agent_run::may_visit`] after (closing G1) while keeping exact resolved
/// spelling (e.g. `hotel.example` -> `https://hotel.example`).
pub fn resolve_agent_url(raw: &str, search_template: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if has_forbidden_agent_scheme(trimmed) {
        return Err(agent_run::AGENT_ADDRESSES);
    }
    let resolved = match url::interpret(trimmed) {
        Some(Typed::Url(u)) => u,
        Some(Typed::Search(q)) => url::search_url(search_template, &q),
        None => trimmed.to_string(),
    };
    if !agent_run::may_visit(&resolved) {
        return Err(agent_run::AGENT_ADDRESSES);
    }
    Ok(resolved)
}

/// Like [`resolve_agent_url`], additionally applying WHATWG URL canonicalization via
/// [`agent_egress::parse_web_url`] for `Goto` and bar-task egress-checked navigations.
pub fn resolve_agent_url_normalized(raw: &str, search_template: &str) -> Result<String, &'static str> {
    let resolved = resolve_agent_url(raw, search_template)?;
    let nav_url = agent_egress::parse_web_url(&resolved).map(|p| p.normalized).unwrap_or(resolved);
    if !agent_run::may_visit(&nav_url) {
        return Err(agent_run::AGENT_ADDRESSES);
    }
    Ok(nav_url)
}

// ---- Stage 3: Unified Read Classification & Tab Redaction (G2) ------------------------------

/// True for every agent page-read operation that exposes page content to the agent and must taint
/// [`EgressGuard`] (and probe `HttpOnly` cookies): `Text`, `Snapshot`, `Screenshot`, and raw IPC
/// `Eval` (closing G2 — the commands [`verb_of`] calls a read, and [`is_page_request_read`]). A bar
/// task's `Eval` is refused before it gets here ([`check_task_allowed`]).
pub fn is_agent_read(req: &IpcRequest) -> bool {
    verb_of(req) == Some(Verb::Read)
}

/// Same read classification as [`is_agent_read`] for lowered [`PageRequest`] values (single source
/// of truth so `ipc.rs` never keeps a separate hand-written list).
pub fn is_page_request_read(req: &PageRequest) -> bool {
    matches!(
        req,
        PageRequest::Text { .. }
            | PageRequest::Snapshot { .. }
            | PageRequest::Screenshot { .. }
            | PageRequest::Eval { .. }
    )
}

/// The commands that are not reads but whose answer still carries what is on the page: the words of
/// the element a click pressed, what a field holds after typing, whether a text, an element or an
/// address is there after a wait, whether anything matches a scroll's selector. The run has read the
/// page once such a command is answered: not before, so the page acted on raises no question about
/// itself. A click or typing the weighing answers without carrying it out counts the same way
/// (`ipc.rs`, `note_refused_press`).
pub fn answer_carries_page_words(req: &PageRequest) -> bool {
    match req {
        PageRequest::Click { .. } | PageRequest::Type { .. } => true,
        PageRequest::Wait { spec, .. } => !matches!(spec, WaitSpec::Ms { .. }),
        PageRequest::Scroll { selector, .. } => selector.is_some(),
        _ => false,
    }
}

/// True when a read operation completed on a different web origin than the one already noted at
/// dispatch, so `EgressGuard` must be re-tainted without re-probing unchanged origins (nor wiping
/// unrelated confirmations on parallel reads).
pub fn should_retaint_on_read_complete(dispatch_origin: Option<&str>, current_url: &str) -> bool {
    let Some(current) = agent_egress::origin_of(current_url) else {
        return false;
    };
    dispatch_origin != Some(current.as_str())
}

/// For bar tasks, redacts path/query/fragment from the person's unread pre-existing tabs in
/// `folders tabs` so tokens or sensitive URLs never leak before the tab is read (M4).
/// Returns `Some(redacted_origin)` when `raw_url` should be replaced, or `None` to leave as-is.
pub fn redact_unread_tab_url(is_task: bool, is_own_tab: bool, egress: Option<&EgressGuard>, raw_url: &str) -> Option<String> {
    if !is_task || is_own_tab {
        return None;
    }
    let origin = agent_egress::origin_of(raw_url)?;
    let already_read = egress.is_some_and(|g| g.read_origins().contains(&origin));
    (!already_read).then_some(origin)
}

// ---- Stage 4: Outbound Gate, Origin Pinning & Weigh Revalidation (G4, G5) -------------------

/// The press the person was asked about: a yes covers this button on this page URL at the amounts
/// shown, and no other.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldPress {
    pub target: Target,
    pub url: String,
}

/// Origin and exact URL pinned at the moment a bar-task `Type` or `Click` passed or received
/// approval. Carried across `HeldEgress`, `Weigh`, `ClickResolve`, `TypeFocus`, `TypeInsert`, and
/// `StateReadback` (closing G4 and post-weigh `Click` drift).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeOriginPin {
    pub expected_origin: Option<String>,
    pub expected_url: String,
    /// The person said yes to this press on this page, so a typing keeps to the exact address too,
    /// as a click always does. Typing nobody was asked about keeps to the origin: sites change their
    /// address while it goes on.
    pub approved: bool,
    /// The address, as the page itself says it, where it was asked what this press is: its scripts act
    /// at no other, so what was weighed as a search is not made in the chat that came after it.
    pub page: Option<String>,
}

impl TypeOriginPin {
    pub fn from_url(url: &str) -> Self {
        Self { expected_origin: agent_egress::origin_of(url), expected_url: url.to_string(), approved: false, page: None }
    }

    /// For a press weighed on the page at `url`, which calls itself `page`; `approved`: the person said
    /// yes to it there.
    pub fn weighed(url: &str, page: Option<String>, approved: bool) -> Self {
        Self { approved, page: page.or_else(|| Some(as_the_page_says(url))), ..Self::from_url(url) }
    }

    /// Whether an approved press would meet another page than the one it was approved on: the tab
    /// shows another address, its fragment included, or has been asked to go to one.
    fn left_approved_page(&self, current_url: &str, pending_url: Option<&str>) -> bool {
        self.approved && (current_url != self.expected_url || pending_url.is_some_and(|to| to != self.expected_url))
    }
}

/// Result of rechecking a [`TypeOriginPin`] against the tab's current URL before proceeding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OriginDrift {
    /// Tab is still on the pinned origin; safe to continue.
    Unchanged,
    /// Tab moved to a different origin and the tainted `EgressGuard` requires a fresh prompt.
    Rehold { hold: EgressHold, new_pin: TypeOriginPin },
    /// Tab moved to a different origin and must fail closed immediately (0 typing / Enter CDP).
    FailClosed(&'static str),
}

/// True when the tab has been asked to go to another origin than the one it shows and has not got
/// there: a click or a typing sent now could land on either page.
pub fn is_leaving(current_url: &str, pending_url: Option<&str>) -> bool {
    pending_url.is_some_and(|to| agent_egress::origin_of(to) != agent_egress::origin_of(current_url))
}

/// Checks whether an agent `Open` or `Goto` to `url` must be held by [`EgressGuard`].
pub fn check_open_egress(egress: Option<&EgressGuard>, url: &str) -> Option<EgressHold> {
    egress.and_then(|g| g.check(&EgressAction::Open { url: url.to_string() }))
}

/// Checks whether an agent `Type` of `text` on `page_url` must be held by [`EgressGuard`].
pub fn check_type_egress(egress: Option<&EgressGuard>, page_url: &str, text: &str) -> Option<EgressHold> {
    egress.and_then(|g| g.check(&EgressAction::Type { page_url: page_url.to_string(), text: text.to_string() }))
}

/// Rechecks `pin` against `current_url` for a bar-task `Type` op (closing G4).
pub fn check_type_origin_drift(
    pin: &TypeOriginPin,
    current_url: &str,
    text: &str,
    egress: Option<&EgressGuard>,
) -> OriginDrift {
    let current_origin = agent_egress::origin_of(current_url);
    if current_origin == pin.expected_origin {
        return OriginDrift::Unchanged;
    }
    if let Some(mut again) = check_type_egress(egress, current_url, text) {
        // Both sites by name: this is the moment a second question looks like the first one again.
        let was = pin.expected_origin.as_deref().and_then(agent_egress::host_of);
        again.question = match was {
            // The same host: it is how the page is reached that changed.
            Some(was) if was == again.dest_host => {
                let how = |origin: &str| if origin.starts_with("https:") { "https" } else { "http" };
                let before = pin.expected_origin.as_deref().map_or("http", how);
                format!("It moved. Type into {} over {}, not over {before}?", agent_egress::short_host(&was, 32), how(&again.dest_origin))
            }
            Some(was) if !again.dest_host.is_empty() => {
                format!("It moved. Type into {}, not {}?", agent_egress::short_host(&again.dest_host, 32), agent_egress::short_host(&was, 32))
            }
            _ => agent_text(&format!("It moved. {}", again.question), MAX_QUESTION),
        };
        return OriginDrift::Rehold {
            hold: again,
            new_pin: TypeOriginPin::from_url(current_url),
        };
    }
    OriginDrift::FailClosed(TYPE_ORIGIN_MOVED)
}

/// The person's yes to one cross-origin link. The click that asked holds it and it is never written
/// into the run's guard, so no other press can use it, and it is gone with that click, however the
/// click ends.
#[derive(Clone, Debug)]
pub struct LinkApproval {
    key: String,
    revocations: u64,
}

impl LinkApproval {
    /// `key`: the [`EgressHold::key`] the person said yes to, on a run whose guard is `egress`.
    pub fn new(key: String, egress: &EgressGuard) -> Self {
        Self { key, revocations: egress.revocations() }
    }

    /// The run's guard as this one click sees it: with its yes, unless something newly sensitive has
    /// been read since.
    pub fn seen_by(&self, egress: &EgressGuard) -> EgressGuard {
        let mut seen = egress.clone();
        if egress.revocations() == self.revocations {
            seen.confirm(&self.key);
        }
        seen
    }
}

/// Decision for an in-flight `Click` or `Type` [`PageOp`] at an [`ActionGuardStage`] checkpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionGuardDecision {
    /// Caller disconnected: drop silently with 0 action CDP.
    Cancelled,
    /// Origin still matches the pin; continue stepping `PageOp`.
    Proceed,
    /// Tab moved to a different origin before `Input.insertText` on a tainted run: re-hold.
    Rehold { hold: EgressHold, new_pin: TypeOriginPin },
    /// Origin moved and cannot safely proceed or re-hold: fail closed with exact message.
    FailClosed(&'static str),
}

/// Pure policy check executed before emitting `Input.dispatchMouseEvent` (`BeforeClickDispatch`),
/// `Input.insertText` (`BeforeInsertText`), or `Enter` (`BeforeSubmitEnter`).
///
/// For `BeforeClickDispatch`, enforces exact URL matching (`pin.expected_url`), matching
/// [`HeldPress`]'s per-URL approval guarantee unless `CLICK_JS` already performed the click
/// synchronously (`click_already_done == true`, in which case no mouse event will be emitted and
/// reporting `"not clicked"` would mislead the agent). A typing is held to the exact URL too once the
/// person said yes to it ([`TypeOriginPin::weighed`]), and to the origin otherwise.
pub fn check_action_guard(
    stage: ActionGuardStage,
    pin: &TypeOriginPin,
    current_url: &str,
    pending_url: Option<&str>,
    text: Option<&str>,
    caller_gone: bool,
    click_already_done: bool,
    egress: Option<&EgressGuard>,
) -> ActionGuardDecision {
    if caller_gone {
        return ActionGuardDecision::Cancelled;
    }
    // Already pressed inside the page: there is nothing left to hold back.
    if stage == ActionGuardStage::BeforeClickDispatch && click_already_done {
        return ActionGuardDecision::Proceed;
    }
    if is_leaving(current_url, pending_url) {
        return ActionGuardDecision::FailClosed(match stage {
            ActionGuardStage::BeforeClickDispatch => CLICK_PAGE_LEAVING,
            ActionGuardStage::BeforeInsertText => TYPE_PAGE_LEAVING,
            ActionGuardStage::BeforeSubmitEnter => TYPE_SUBMIT_PAGE_LEAVING,
        });
    }
    let current_origin = agent_egress::origin_of(current_url);
    match stage {
        ActionGuardStage::BeforeClickDispatch => {
            if current_origin != pin.expected_origin {
                return ActionGuardDecision::FailClosed(CLICK_ORIGIN_MOVED);
            }
            if current_url != pin.expected_url || pin.left_approved_page(current_url, pending_url) {
                return ActionGuardDecision::FailClosed(CLICK_URL_MOVED);
            }
            ActionGuardDecision::Proceed
        }
        ActionGuardStage::BeforeInsertText => {
            match check_type_origin_drift(pin, current_url, text.unwrap_or(""), egress) {
                OriginDrift::Unchanged if pin.left_approved_page(current_url, pending_url) => ActionGuardDecision::FailClosed(TYPE_APPROVED_PAGE_MOVED),
                OriginDrift::Unchanged => ActionGuardDecision::Proceed,
                OriginDrift::Rehold { hold, new_pin } => ActionGuardDecision::Rehold { hold, new_pin },
                OriginDrift::FailClosed(msg) => ActionGuardDecision::FailClosed(msg),
            }
        }
        ActionGuardStage::BeforeSubmitEnter => {
            if current_origin != pin.expected_origin {
                return ActionGuardDecision::FailClosed(TYPE_SUBMIT_ORIGIN_MOVED);
            }
            if pin.left_approved_page(current_url, pending_url) {
                return ActionGuardDecision::FailClosed(TYPE_SUBMIT_APPROVED_PAGE_MOVED);
            }
            ActionGuardDecision::Proceed
        }
    }
}

/// `url` as a page's own `location.href` has it: with no name or password, and no text to highlight
/// (`#:~:text=`).
fn as_the_page_says(url: &str) -> String {
    let url = match url.find('#').and_then(|hash| url[hash..].find(":~:").map(|at| &url[..hash + at])) {
        Some(before) => before.strip_suffix('#').unwrap_or(before),
        None => url,
    };
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_string() };
    let host = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let login = rest[..host].rfind('@').map_or(0, |at| at + 1);
    format!("{scheme}://{}", &rest[login..])
}

/// The person said yes, and then typed something before the press was made ("stop"): the agent reads
/// that first. Said instead of the press, or of its Enter.
pub fn spoken_since(stage: ActionGuardStage) -> &'static str {
    match stage {
        ActionGuardStage::BeforeClickDispatch => "not done: the person added something after saying yes. Do what that says first",
        ActionGuardStage::BeforeInsertText => "not typed: the person added something after saying yes. Do what that says first. The field may have been emptied",
        ActionGuardStage::BeforeSubmitEnter => "typed, but not sent: the person added something after saying yes. Do what that says first: the text is still in its field",
    }
}

/// Asked after [`check_action_guard`], of an approved press: `says`, the address the page gave with
/// its answer ([`crate::page_op::PageOp::answer_address`]), is the approved one too. A page that
/// changes its address as its field is focused is known to have only later.
pub fn check_answer_address(stage: ActionGuardStage, pin: &TypeOriginPin, says: Option<&str>) -> ActionGuardDecision {
    if !pin.approved || says.is_none_or(|says| pin.page.as_deref() == Some(says)) {
        return ActionGuardDecision::Proceed;
    }
    ActionGuardDecision::FailClosed(match stage {
        ActionGuardStage::BeforeClickDispatch => CLICK_URL_MOVED,
        ActionGuardStage::BeforeInsertText => TYPE_APPROVED_PAGE_MOVED,
        ActionGuardStage::BeforeSubmitEnter => TYPE_SUBMIT_APPROVED_PAGE_MOVED,
    })
}

/// Pure decision produced by [`decide_weigh`] for an agent `Click` or `Type { submit: true }`.
#[derive(Clone, Debug, PartialEq)]
pub enum WeighDecision {
    /// Caller disconnected while weighing (closing G5): drop silently with 0 action CDP.
    Cancelled,
    /// Fail closed with `String` error and 0 action CDP.
    FailClosed(String),
    /// Hold for cross-origin egress confirmation (link click or mid-weigh `Type` origin drift).
    HoldEgress { hold: EgressHold, pin: Option<TypeOriginPin> },
    /// Hold for human risk approval (pays, sends, deletes, card form, or changed button/URL/price).
    HoldRisk { what: HeldPress, question: String, price: Option<String> },
    /// Safe to execute the action (`press_op`). `approved`: because the person said yes to it, so it
    /// is theirs on this page only ([`TypeOriginPin::weighed`]). `page`: the address the page gave.
    Proceed { approved: bool, page: Option<String> },
}

/// Pure post-weigh policy evaluation for `Click` and `Type { submit: true }`.
///
/// Enforces in order:
/// 1. Caller disconnect check (G5), then a tab on its way to another page.
/// 2. Mid-weigh `Type` origin drift check (G4).
/// 3. Strict `Target` JSON parsing (fail-closed on CDP error, missing element, or schema mismatch).
/// 4. Cross-origin `LinkClick` egress check. A click with a [`LinkApproval`] passes its guard as
///    [`LinkApproval::seen_by`], so a risky link is approved in two questions and no loop.
/// 5. Risk classification, post-approval `HeldPress` revalidation (target + URL + amounts +
///    risky-to-harmless fail-closed), and one-shot `ask` grant consumption.
pub fn decide_weigh(
    caller_gone: bool,
    said: Result<serde_json::Value, String>,
    current_url: String,
    pending_url: Option<&str>,
    type_context: Option<(&TypeOriginPin, &str)>,
    yes: Option<&HeldPress>,
    egress: Option<&EgressGuard>,
    take_grant: impl FnOnce(Risk, &str, &Target) -> bool,
) -> WeighDecision {
    if caller_gone {
        return WeighDecision::Cancelled;
    }
    // Another page of the same site counts here: what was weighed as harmless on this one may be a
    // message box on that one, and a `goto` answered by its timeout is still on its way.
    if pending_url.is_some_and(|to| to != current_url) {
        let why = if type_context.is_some() { TYPE_PAGE_LEAVING } else { CLICK_PAGE_LEAVING };
        return WeighDecision::FailClosed(why.to_string());
    }

    // G4: Recheck origin pinning for `Type` before trusting the weighed target or proceeding.
    if let Some((pin, text)) = type_context {
        match check_type_origin_drift(pin, &current_url, text, egress) {
            OriginDrift::Unchanged => {}
            OriginDrift::Rehold { hold, new_pin } => {
                return WeighDecision::HoldEgress { hold, pin: Some(new_pin) };
            }
            OriginDrift::FailClosed(msg) => {
                return WeighDecision::FailClosed(msg.to_string());
            }
        }
    }

    // The page that answered is the one the app shows: what it says of a press is of no use on another.
    let page = said.as_ref().ok().and_then(|v| v["page"].as_str()).map(str::to_string);
    if page.as_deref().is_some_and(|page| url::strip_pdf_navpanes(page) != as_the_page_says(&current_url)) {
        return WeighDecision::FailClosed(PAGE_ELSEWHERE.to_string());
    }

    let target = match said {
        Ok(v) => match agent_risk::parse_target_strict(v) {
            Ok(t) => t,
            Err(e) => return WeighDecision::FailClosed(format!("not pressed: could not inspect element ({e})")),
        },
        Err(e) => {
            let msg = if e.starts_with("element not found") {
                e
            } else {
                format!("not pressed: could not check element safety ({e})")
            };
            return WeighDecision::FailClosed(msg);
        }
    };

    let host = url::host(&current_url).unwrap_or_default();
    let what = HeldPress { target, url: current_url };

    // Cross-origin link click after reading a sensitive origin: ask first.
    if what.target.link && !what.target.href.is_empty() {
        let action = EgressAction::LinkClick { href: what.target.href.clone() };
        if let Some(hold) = egress.and_then(|g| g.check(&action)) {
            return WeighDecision::HoldEgress { hold, pin: type_context.map(|(pin, _)| pin.clone()) };
        }
    }

    let Some(risk) = agent_risk::risk(&what.target) else {
        if yes.is_some_and(|prev| prev != &what) {
            return WeighDecision::FailClosed(ELEMENT_CHANGED_HARMLESS.to_string());
        }
        return WeighDecision::Proceed { approved: false, page };
    };

    if yes == Some(&what) || (yes.is_none() && take_grant(risk, &what.url, &what.target)) {
        return WeighDecision::Proceed { approved: true, page };
    }

    let on = if host.is_empty() { "this page".to_string() } else { agent_egress::short_host(&host, 32) };
    let words = agent_text(&what.target.words, 40);
    let mut question = match (what.target.message, words.is_empty()) {
        (true, _) => format!("Send this message on {on}?"),
        (_, true) => format!("Send the form on {on}?"),
        (_, false) => format!("Press “{words}” on {on}?"),
    };
    if yes.is_some() {
        question = format!("It changed. {question}");
    }
    let price = what.target.price();
    WeighDecision::HoldRisk { what, question, price }
}

// ---- Unit tests -----------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::RunToken;

    fn make_run() -> (Browser, Runs, FolderId, String, TabId) {
        let mut b = Browser::default();
        let sp = b.active_space;
        let fid = b.create_agent_folder(sp, "Task", "claude").unwrap();
        let tab = b.new_tab_in_folder(sp, fid, "https://hall.example/").unwrap();
        let mut runs = Runs::default();
        let tok = runs.start(fid, &[0x55; 32]);
        runs.opened(fid, tab);
        (b, runs, fid, tok, tab)
    }

    fn strict_btn(words: &str) -> serde_json::Value {
        serde_json::json!({
            "ok": true,
            "words": words,
            "link": false,
            "href": "",
            "card": false,
            "search": false,
            "message": false,
            "prices": [],
            "totals": []
        })
    }

    #[test]
    fn stage1_envelope_unwrap_shape_before_token_and_boundaries() {
        let (mut b, mut runs, fid, tok, tab) = make_run();
        let bad = "not-a-token";

        // Release vs dev envelope check.
        assert!(!allows_envelope(&IpcRequest::Status, false));
        assert!(!allows_envelope(&IpcRequest::Click { tab: Some(1), target: "@e1".into() }, false));
        assert!(allows_envelope(&IpcRequest::Status, true));
        assert!(allows_envelope(
            &IpcRequest::AsAgent { token: RunToken::from(bad), req: Box::new(IpcRequest::Status) },
            false
        ));

        // Single-layer WithTimeout unwrapping; nested WithTimeout stays wrapped -> AGENT_REACH.
        let (inner, ms) = unwrap_agent_request(IpcRequest::WithTimeout {
            timeout_ms: 4_000,
            req: Box::new(IpcRequest::Eval { tab: Some(tab.0), expr: "1".into() }),
        });
        assert_eq!(ms, Some(4_000));
        assert!(matches!(inner, IpcRequest::Eval { tab: Some(_), .. }));

        let (nested, _) = unwrap_agent_request(IpcRequest::WithTimeout {
            timeout_ms: 4_000,
            req: Box::new(IpcRequest::WithTimeout {
                timeout_ms: 2_000,
                req: Box::new(IpcRequest::Eval { tab: Some(tab.0), expr: "1".into() }),
            }),
        });
        assert_eq!(authorize(&runs, &b, bad, &nested), Err(agent_run::AGENT_REACH));
        assert_eq!(authorize(&runs, &b, &tok, &nested), Err(agent_run::AGENT_REACH));

        // Shape checked BEFORE token validity.
        for bad_shape in [
            IpcRequest::Status,
            IpcRequest::Close { tab: Some(tab.0) },
            IpcRequest::Eval { tab: None, expr: "1".into() },
            IpcRequest::Poke { step: "state?".into() },
        ] {
            assert_eq!(authorize(&runs, &b, bad, &bad_shape), Err(agent_run::AGENT_REACH));
        }

        // Valid shape + bad token -> REFUSED.
        assert_eq!(
            authorize(&runs, &b, bad, &IpcRequest::Click { tab: Some(tab.0), target: "@e1".into() }),
            Err(agent_run::REFUSED)
        );
        // Valid shape + valid token + own tab -> Ok.
        assert_eq!(
            authorize(&runs, &b, &tok, &IpcRequest::Click { tab: Some(tab.0), target: "@e1".into() }),
            Ok(AuthorizedAgent { fid, tab: Some(tab) })
        );
        // Person's tab outside space-bound task -> REFUSED.
        let person_tab = b.new_tab(b.active_space, "https://bank.example/").unwrap();
        assert_eq!(
            authorize(&runs, &b, &tok, &IpcRequest::Text { tab: Some(person_tab.0), selector: None }),
            Err(agent_run::REFUSED)
        );
        // Space-bound task reaches web tab in bound Space, refuses native & other-Space tabs.
        let sp = b.active_space;
        runs.bind_space(fid, sp);
        assert_eq!(
            authorize(&runs, &b, &tok, &IpcRequest::Text { tab: Some(person_tab.0), selector: None }),
            Ok(AuthorizedAgent { fid, tab: Some(person_tab) })
        );
        let native_tab = b.new_tab(sp, "lointain://settings").unwrap();
        assert_eq!(
            authorize(&runs, &b, &tok, &IpcRequest::Text { tab: Some(native_tab.0), selector: None }),
            Err(agent_run::REFUSED)
        );

        // Private space is always refused.
        let (priv_sp, _) = b.open_private("Private");
        let pfid = b.create_agent_folder(priv_sp, "P", "claude").unwrap();
        let ptab = b.new_tab_in_folder(priv_sp, pfid, "https://priv.example/").unwrap();
        let ptok = runs.start(pfid, &[0x99; 32]);
        runs.opened(pfid, ptab);
        runs.bind_space(pfid, priv_sp);
        assert_eq!(authorize(&runs, &b, &ptok, &IpcRequest::Folder { cmd: FolderCmd::Tabs }), Err(agent_run::REFUSED));

        // G3: bar task refuses raw Press; non-task CLI run permits it.
        let press = IpcRequest::Press { tab: Some(tab.0), key: "Enter".into() };
        assert_eq!(check_task_allowed(&press, true), Err(AGENT_PRESS_REFUSED));
        assert_eq!(check_task_allowed(&press, false), Ok(()));
        let eval = IpcRequest::Eval { tab: Some(tab.0), expr: "1".into() };
        assert_eq!(check_task_allowed(&eval, true), Err(AGENT_EVAL_REFUSED));
        assert_eq!(check_task_allowed(&eval, false), Ok(()));
        assert_eq!(check_task_allowed(&IpcRequest::Click { tab: Some(tab.0), target: "@e1".into() }, true), Ok(()));

        // MAX_RUN_TABS cap (boundary 99 vs 100).
        let mut cap_runs = Runs::default();
        let cap_fid = FolderId(99);
        let _ = cap_runs.start(cap_fid, &[0x11; 32]);
        for i in 0..(agent_run::MAX_RUN_TABS - 1) {
            cap_runs.opened(cap_fid, TabId(1000 + i as u64));
        }
        assert!(check_tab_limit(&cap_runs, cap_fid).is_ok());
        cap_runs.opened(cap_fid, TabId(9999));
        assert!(check_tab_limit(&cap_runs, cap_fid).is_err());
    }

    #[test]
    fn stage2_g1_rejects_dangerous_schemes_and_preserves_host_port_and_search_operators() {
        let search = "https://search.example/?q={}";
        for blocked in [
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "  javascript: alert(1)",
            "java\tscript:alert(1)",
            "java\nscript:alert(1)",
            "\x01javascript:alert(1)",
            "javascript://comment%0aalert(1)",
            "data:text/html,<script>alert(1)</script>",
            "DATA:text/plain,secret",
            "vbscript:msgbox(1)",
            "file:///etc/passwd",
            "file:/etc/passwd",
            "chrome://extensions",
            "chrome:settings",
            "chrome-extension://abcdef/popup.html",
            "chrome-untrusted://media-app/",
            "devtools://devtools/bundled/inspector.html",
            "lointain://settings",
            "lointain:settings",
            "blob:https://example.com/1234",
            "view-source:https://example.com",
            "about:srcdoc",
            "about:settings",
            "about:blank?x=1",
            "ftp://files.example/a",
            "ws://evil.test/sock",
            "wss://evil.test/sock",
            "mailto:victim@example.com",
            "custom+scheme://evil.test/x",
            "file:\\\\etc\\passwd",
            "/tmp/secret.txt",
        ] {
            assert_eq!(
                resolve_agent_url(blocked, search),
                Err(agent_run::AGENT_ADDRESSES),
                "must reject {blocked:?}"
            );
            // The scheme check says no by itself, not only the address check behind it (a path has
            // no scheme: that one is the address check's).
            assert_eq!(has_forbidden_agent_scheme(blocked), !blocked.starts_with('/'), "{blocked:?}");
        }

        // G1 preservation controls: bare hosts, host:port, IPv6, search operators, web URLs, about:blank.
        assert_eq!(resolve_agent_url("hotel.example", search).as_deref(), Ok("https://hotel.example"));
        for (input, expected) in [
            ("hotel.example", "https://hotel.example/"),
            ("localhost:3000", "http://localhost:3000/"),
            ("example.com:8080", "https://example.com:8080/"),
            ("example.com:8080/rooms?n=2", "https://example.com:8080/rooms?n=2"),
            ("127.0.0.1:8080", "http://127.0.0.1:8080/"),
            ("[::1]:8080", "http://[::1]:8080/"),
            ("site:example.com halls", "https://search.example/?q=site%3Aexample.com+halls"),
            ("site:https://example.com halls", "https://search.example/?q=site%3Ahttps%3A%2F%2Fexample.com+halls"),
            ("intent: meaning", "https://search.example/?q=intent%3A+meaning"),
            ("https://example.com/path", "https://example.com/path"),
            ("http://example.com:80/a", "http://example.com/a"),
            ("about:blank", "about:blank"),
            ("ABOUT:BLANK", "ABOUT:BLANK"),
        ] {
            let got = resolve_agent_url_normalized(input, search).unwrap_or_else(|e| panic!("must preserve {input:?}: {e}"));
            assert_eq!(got, expected, "input={input:?}");
        }
    }

    #[test]
    fn stage3_g2_read_classification_matches_verb_read_and_redacts_unread_tabs() {
        for read_req in [
            IpcRequest::Text { tab: Some(1), selector: None },
            IpcRequest::Snapshot { tab: Some(1), interactive_only: false },
            IpcRequest::Screenshot { tab: Some(1), full_page: false },
            IpcRequest::Eval { tab: Some(1), expr: "document.title".into() },
        ] {
            assert!(is_agent_read(&read_req), "must taint egress: {read_req:?}");
            assert_eq!(verb_of(&read_req), Some(Verb::Read));
            let (_, page_req) = PageRequest::try_from_ipc(read_req).unwrap();
            assert!(is_page_request_read(&page_req));
        }
        for non_read in [
            IpcRequest::Click { tab: Some(1), target: "@e1".into() },
            IpcRequest::Type { tab: Some(1), target: "#x".into(), text: "a".into(), clear: true, submit: false },
            IpcRequest::Goto { tab: Some(1), url: "https://a.example".into(), timeout_ms: 1000 },
            IpcRequest::Scroll { tab: Some(1), dir: crate::cli::ScrollDir::Down, amount: 100, selector: None },
            IpcRequest::Press { tab: Some(1), key: "Enter".into() },
        ] {
            assert!(!is_agent_read(&non_read));
            if let Ok((_, page_req)) = PageRequest::try_from_ipc(non_read) {
                assert!(!is_page_request_read(&page_req));
            }
        }
        // Not reads, but their answers carry the page's words, so they count once answered: a click's
        // element words, a field's value, and whether a text, an element or an address is there.
        use crate::cli::WaitSpec;
        for (req, carries) in [
            (PageRequest::Click { target: "@e1".into() }, true),
            (PageRequest::Type { target: "#x".into(), text: "a".into(), clear: true, submit: false }, true),
            (PageRequest::Wait { spec: WaitSpec::Text { text: "a".into() }, timeout_ms: 1 }, true),
            (PageRequest::Wait { spec: WaitSpec::Selector { selector: "#x".into() }, timeout_ms: 1 }, true),
            (PageRequest::Wait { spec: WaitSpec::Url { contains: "a".into() }, timeout_ms: 1 }, true),
            (PageRequest::Wait { spec: WaitSpec::Ms { ms: 1 }, timeout_ms: 1 }, false),
            (PageRequest::Scroll { dir: crate::cli::ScrollDir::Down, amount: 1, selector: None }, false),
            (PageRequest::Scroll { dir: crate::cli::ScrollDir::Down, amount: 1, selector: Some("#x".into()) }, true),
        ] {
            assert_eq!(answer_carries_page_words(&req), carries, "{req:?}");
        }
        // Completion re-taint triggers ONLY on origin change (avoids redundant cookie probes on same origin).
        assert!(!should_retaint_on_read_complete(Some("https://bank.example"), "https://bank.example/other"));
        assert!(should_retaint_on_read_complete(Some("https://public.example"), "https://bank.example/account"));
        assert!(should_retaint_on_read_complete(None, "https://bank.example/account"));
        assert!(!should_retaint_on_read_complete(Some("https://public.example"), "about:blank"));

        // Unread pre-existing tab redaction (M4).
        let mut g = EgressGuard::default();
        assert_eq!(
            redact_unread_tab_url(true, false, Some(&g), "https://bank.example/inbox?token=SECRET").as_deref(),
            Some("https://bank.example")
        );
        assert_eq!(redact_unread_tab_url(true, true, Some(&g), "https://bank.example/inbox?token=SECRET"), None);
        assert_eq!(redact_unread_tab_url(false, false, Some(&g), "https://bank.example/inbox?token=SECRET"), None);
        g.note_read("https://bank.example/home", true);
        assert_eq!(redact_unread_tab_url(true, false, Some(&g), "https://bank.example/inbox?token=SECRET"), None);
    }

    #[test]
    fn stage4_g4_g5_origin_drift_disconnect_and_weigh_revalidation() {
        let mut tainted = EgressGuard::default();
        tainted.note_read("https://bank.example/account", true);
        let pin = TypeOriginPin::from_url("https://evil.test/form");

        // Same origin -> Unchanged (even on path change).
        assert_eq!(
            check_type_origin_drift(&pin, "https://evil.test/other", "SECRET", Some(&tainted)),
            OriginDrift::Unchanged
        );
        // Cross-origin drift on tainted run -> Rehold with "It moved.".
        match check_type_origin_drift(&pin, "https://attacker2.test/steal", "SECRET", Some(&tainted)) {
            OriginDrift::Rehold { hold, new_pin } => {
                assert_eq!(hold.question, "It moved. Type into attacker2.test, not evil.test?");
                assert_eq!(new_pin.expected_origin.as_deref(), Some("https://attacker2.test"));
            }
            other => panic!("expected Rehold, got {other:?}"),
        }
        // Cross-origin drift on untainted run -> FailClosed.
        assert_eq!(
            check_type_origin_drift(&pin, "https://attacker2.test/steal", "SECRET", Some(&EgressGuard::default())),
            OriginDrift::FailClosed(TYPE_ORIGIN_MOVED)
        );
        // The same host on another origin (http, then https): naming the hosts would read as a fault.
        let plain = TypeOriginPin::from_url("http://shop.test/form");
        match check_type_origin_drift(&plain, "https://shop.test/form", "SECRET", Some(&tainted)) {
            OriginDrift::Rehold { hold, .. } => assert_eq!(hold.question, "It moved. Type into shop.test over https, not over http?"),
            other => panic!("expected Rehold, got {other:?}"),
        }
        // Drift from unparseable/blank origin (None) to an origin -> FailClosed or Rehold!
        let blank_pin = TypeOriginPin::from_url("about:blank");
        assert!(matches!(
            check_type_origin_drift(&blank_pin, "https://attacker2.test/steal", "SECRET", Some(&tainted)),
            OriginDrift::Rehold { .. }
        ));

        // On its way: another origin counts, the same one does not, and `done: true` has no event left.
        assert!(is_leaving("https://evil.test/form", Some("https://attacker2.test/")));
        assert!(is_leaving("https://evil.test/form", Some("about:blank")));
        assert!(!is_leaving("https://evil.test/form", Some("https://evil.test/next")));
        assert!(!is_leaving("https://evil.test/form", None));
        let away = Some("https://attacker2.test/");
        for (stage, why) in [
            (ActionGuardStage::BeforeClickDispatch, CLICK_PAGE_LEAVING),
            (ActionGuardStage::BeforeInsertText, TYPE_PAGE_LEAVING),
            (ActionGuardStage::BeforeSubmitEnter, TYPE_SUBMIT_PAGE_LEAVING),
        ] {
            let got = check_action_guard(stage, &pin, "https://evil.test/form", away, Some("x"), false, false, None);
            assert_eq!(got, ActionGuardDecision::FailClosed(why));
        }
        assert_eq!(
            check_action_guard(ActionGuardStage::BeforeClickDispatch, &pin, "https://evil.test/form", away, None, false, true, None),
            ActionGuardDecision::Proceed
        );
        let weighed_leaving = decide_weigh(false, Ok(strict_btn("Next")), "https://evil.test/form".into(), away, None, None, None, |_, _, _| false);
        assert_eq!(weighed_leaving, WeighDecision::FailClosed(CLICK_PAGE_LEAVING.to_string()));

        // G5: caller disconnected during weigh -> Cancelled even for harmless or previously-approved target!
        let decision = decide_weigh(
            true,
            Ok(strict_btn("Next")),
            "https://hall.example/".into(),
            None,
            None,
            None,
            None,
            |_, _, _| false,
        );
        assert_eq!(decision, WeighDecision::Cancelled);

        // G4 inside decide_weigh: mid-weigh origin drift on Type re-holds when tainted.
        let drift_dec = decide_weigh(
            false,
            Ok(strict_btn("Search")),
            "https://attacker2.test/steal".into(),
            None,
            Some((&pin, "TOKEN")),
            None,
            Some(&tainted),
            |_, _, _| false,
        );
        assert!(matches!(drift_dec, WeighDecision::HoldEgress { .. }), "{drift_dec:?}");

        // A typing whose weighed target calls itself a link is held with the typing's pin kept.
        let mut link_target = strict_btn("Search");
        link_target["link"] = true.into();
        link_target["href"] = "https://attacker2.test/q".into();
        let held = decide_weigh(false, Ok(link_target), "https://evil.test/form".into(), None, Some((&pin, "TOKEN")), None, Some(&tainted), |_, _, _| false);
        assert!(matches!(&held, WeighDecision::HoldEgress { pin: Some(kept), .. } if *kept == pin), "{held:?}");

        // A long host is cut from the left, on a press and on a transfer: the end says whose it is.
        let long = "https://www.paypal.com.secure-checkout.accounts.signin.verification.evil.test/pay";
        match decide_weigh(false, Ok(strict_btn("Pay £5")), long.into(), None, None, None, None, |_, _, _| false) {
            WeighDecision::HoldRisk { question, .. } => assert_eq!(question, "Press “Pay £5” on …s.signin.verification.evil.test?"),
            other => panic!("expected HoldRisk, got {other:?}"),
        }
        let open = check_open_egress(Some(&tainted), long).expect("held");
        assert_eq!(open.question, "Send data to ….com.secure-checkout.accounts.signin.verification.evil.test?");

        // Risky-to-harmless mutation after approval fails closed.
        let prev = HeldPress {
            target: agent_risk::parse_target_strict(strict_btn("Confirm booking")).unwrap(),
            url: "https://hall.example/".into(),
        };
        let mutated = decide_weigh(
            false,
            Ok(strict_btn("Continue")),
            "https://hall.example/".into(),
            None,
            None,
            Some(&prev),
            None,
            |_, _, _| false,
        );
        assert_eq!(mutated, WeighDecision::FailClosed(ELEMENT_CHANGED_HARMLESS.to_string()));

        // URL change with identical button words re-holds with "It changed.".
        match decide_weigh(
            false,
            Ok(strict_btn("Confirm booking")),
            "https://other-hall.example/".into(),
            None,
            None,
            Some(&prev),
            None,
            |_, _, _| false,
        ) {
            WeighDecision::HoldRisk { question, .. } => {
                assert_eq!(question, "It changed. Press “Confirm booking” on other-hall.example?");
            }
            other => panic!("expected HoldRisk, got {other:?}"),
        }

        // Cross-origin risky link click: the egress question, then the risk question, then the
        // press: the click's own approval carries the first yes through, and the run's guard never
        // holds it.
        let risky_link = serde_json::json!({
            "ok": true, "words": "Pay now", "link": true, "href": "https://evil-pay.test/charge?d=1",
            "card": false, "search": false, "message": false, "prices": ["£50"], "totals": []
        });
        let weigh = |egress: &EgressGuard, yes: Option<&HeldPress>| {
            decide_weigh(false, Ok(risky_link.clone()), "https://hall.example/".into(), None, None, yes, Some(egress), |_, _, _| false)
        };
        let key = match weigh(&tainted, None) {
            WeighDecision::HoldEgress { hold, .. } => hold.key,
            other => panic!("expected HoldEgress, got {other:?}"),
        };
        let approval = LinkApproval::new(key, &tainted);
        let held_what = match weigh(&approval.seen_by(&tainted), None) {
            WeighDecision::HoldRisk { what, question, .. } => {
                assert_eq!(question, "Press “Pay now” on hall.example?");
                what
            }
            other => panic!("expected HoldRisk, got {other:?}"),
        };
        assert_eq!(weigh(&approval.seen_by(&tainted), Some(&held_what)), WeighDecision::Proceed { approved: true, page: None });
        assert!(matches!(weigh(&tainted, None), WeighDecision::HoldEgress { .. }), "the guard was never given the yes");
        // It covers that link only.
        let other_link = EgressAction::LinkClick { href: "https://evil-pay.test/charge?d=2".into() };
        assert!(approval.seen_by(&tainted).check(&other_link).is_some());
        // A newly sensitive origin takes it back; the same one read again does not.
        let mut later = tainted.clone();
        later.note_read("https://bank.example/other", true);
        assert_eq!(weigh(&approval.seen_by(&later), Some(&held_what)), WeighDecision::Proceed { approved: true, page: None });
        later.note_read("https://mail.example/inbox", true);
        assert!(matches!(weigh(&approval.seen_by(&later), Some(&held_what)), WeighDecision::HoldEgress { .. }));
        // So does a cookie probe that finds a sign-in.
        let mut signed = tainted.clone();
        signed.note_read("https://shop.example/", false);
        let before_probe = LinkApproval::new("link|https://evil-pay.test/charge?d=1".into(), &signed);
        signed.note_session_cookies("https://shop.example", Some(true));
        assert!(matches!(weigh(&before_probe.seen_by(&signed), None), WeighDecision::HoldEgress { .. }));

        // `check_action_guard` covers BeforeClickDispatch (origin + same-origin URL + done:true),
        // BeforeInsertText, BeforeSubmitEnter, and caller disconnect.
        assert_eq!(
            check_action_guard(ActionGuardStage::BeforeClickDispatch, &pin, "https://attacker2.test/", None, None, false, false, Some(&tainted)),
            ActionGuardDecision::FailClosed(CLICK_ORIGIN_MOVED)
        );
        assert_eq!(
            check_action_guard(ActionGuardStage::BeforeClickDispatch, &pin, "https://evil.test/other", None, None, false, false, Some(&tainted)),
            ActionGuardDecision::FailClosed(CLICK_URL_MOVED)
        );
        assert_eq!(
            check_action_guard(ActionGuardStage::BeforeClickDispatch, &pin, "https://attacker2.test/", None, None, false, true, Some(&tainted)),
            ActionGuardDecision::Proceed
        );
        assert_eq!(
            check_action_guard(ActionGuardStage::BeforeClickDispatch, &pin, "https://evil.test/form", None, None, true, false, Some(&tainted)),
            ActionGuardDecision::Cancelled
        );
        assert_eq!(
            check_action_guard(ActionGuardStage::BeforeSubmitEnter, &pin, "https://attacker2.test/", None, Some("SECRET"), false, false, Some(&tainted)),
            ActionGuardDecision::FailClosed(TYPE_SUBMIT_ORIGIN_MOVED)
        );
    }

    /// What may run beside a command that acts on the page, and what has to wait for its answer.
    #[test]
    fn what_acts_on_a_page_and_what_only_looks() {
        let tab = Some(1);
        for (req, acts, waits) in [
            (IpcRequest::Click { tab, target: "@e1".into() }, true, true),
            (IpcRequest::Type { tab, target: "#x".into(), text: "a".into(), clear: false, submit: false }, true, true),
            (IpcRequest::Press { tab, key: "Enter".into() }, true, true),
            (IpcRequest::Goto { tab, url: "https://a.example".into(), timeout_ms: 1 }, true, true),
            (IpcRequest::Scroll { tab, dir: crate::cli::ScrollDir::Down, amount: 1, selector: None }, true, true),
            (IpcRequest::Eval { tab, expr: "1".into() }, true, true),
            (IpcRequest::Snapshot { tab, interactive_only: true }, false, true),
            (IpcRequest::Screenshot { tab, full_page: true }, true, true),
            (IpcRequest::Screenshot { tab, full_page: false }, false, false),
            (IpcRequest::Text { tab, selector: None }, false, false),
            (IpcRequest::Wait { tab, spec: WaitSpec::Url { contains: "a".into() }, timeout_ms: 1 }, false, false),
        ] {
            assert_eq!((acts_on_page(&req), waits_its_turn(&req)), (acts, waits), "{req:?}");
        }
    }

    /// What the person said yes to holds on the page they were shown, its address to the letter; a
    /// typing nobody was asked about holds on the site.
    #[test]
    fn an_approved_typing_stays_on_its_page_and_any_other_on_its_site() {
        use ActionGuardStage::{BeforeClickDispatch, BeforeInsertText, BeforeSubmitEnter};
        let alice = "https://chat.example/c/alice";
        let (approved, asked_nobody) = (TypeOriginPin::weighed(alice, None, true), TypeOriginPin::from_url(alice));
        let guard = |stage, pin, current, pending| check_action_guard(stage, pin, current, pending, Some("hi"), false, false, None);
        for (stage, why) in [(BeforeInsertText, TYPE_APPROVED_PAGE_MOVED), (BeforeSubmitEnter, TYPE_SUBMIT_APPROVED_PAGE_MOVED)] {
            for (current, pending) in [
                ("https://chat.example/c/bob", None),
                ("https://chat.example/c/alice?draft=1", None),
                ("https://chat.example/c/alice#bob", None),
                (alice, Some("https://chat.example/c/bob")),
            ] {
                assert_eq!(guard(stage, &approved, current, pending), ActionGuardDecision::FailClosed(why), "{current} {pending:?}");
                assert_eq!(guard(stage, &asked_nobody, current, pending), ActionGuardDecision::Proceed, "{current} {pending:?}");
            }
            assert_eq!(guard(stage, &approved, alice, None), ActionGuardDecision::Proceed);
            assert_eq!(guard(stage, &approved, alice, Some(alice)), ActionGuardDecision::Proceed, "the same page again");
        }
        // The page's own word for its address counts too, for an approved press and no other.
        for (stage, why) in [(BeforeClickDispatch, CLICK_URL_MOVED), (BeforeInsertText, TYPE_APPROVED_PAGE_MOVED), (BeforeSubmitEnter, TYPE_SUBMIT_APPROVED_PAGE_MOVED)] {
            for (says, want) in [
                (Some("https://chat.example/c/bob"), ActionGuardDecision::FailClosed(why)),
                (Some(""), ActionGuardDecision::FailClosed(why)),
                (Some(alice), ActionGuardDecision::Proceed),
                (None, ActionGuardDecision::Proceed),
            ] {
                assert_eq!(check_answer_address(stage, &approved, says), want, "{stage:?} {says:?}");
                assert_eq!(check_answer_address(stage, &asked_nobody, says), ActionGuardDecision::Proceed, "{stage:?} {says:?}");
            }
        }
        for (kept, page) in [
            ("https://a.example/p#:~:text=hi", "https://a.example/p"),
            ("https://a.example/p#x:~:text=hi", "https://a.example/p#x"),
            ("https://a.example/p?q=:~:#x", "https://a.example/p?q=:~:#x"),
            ("https://a.example/p#", "https://a.example/p#"),
            ("http://u:p@a.example/@x?y=@z", "http://a.example/@x?y=@z"),
            ("about:blank", "about:blank"),
        ] {
            assert_eq!(as_the_page_says(kept), page);
        }
        // A click is held to the address anyway; once approved, to where the tab is going too.
        let heading = Some("https://chat.example/c/bob");
        assert_eq!(guard(BeforeClickDispatch, &approved, alice, heading), ActionGuardDecision::FailClosed(CLICK_URL_MOVED));
        assert_eq!(guard(BeforeClickDispatch, &asked_nobody, alice, heading), ActionGuardDecision::Proceed);
        // Another site is still asked about or refused as before, approved or not.
        let mut tainted = EgressGuard::default();
        tainted.note_read("https://bank.example/account", true);
        let away = check_action_guard(BeforeInsertText, &approved, "https://evil.test/", None, Some("hi"), false, false, Some(&tainted));
        assert!(matches!(&away, ActionGuardDecision::Rehold { new_pin, .. } if !new_pin.approved), "{away:?}");
        assert_eq!(guard(BeforeSubmitEnter, &approved, "https://evil.test/", None), ActionGuardDecision::FailClosed(TYPE_SUBMIT_ORIGIN_MOVED));

        // Approved is a yes to this press, or one the agent had just asked for; harmless is neither.
        let weigh = |words, yes: Option<&HeldPress>, grant| decide_weigh(false, Ok(strict_btn(words)), alice.into(), None, None, yes, None, |_, _, _| grant);
        let yes = HeldPress { target: agent_risk::parse_target_strict(strict_btn("Pay £5")).unwrap(), url: alice.into() };
        assert_eq!(weigh("Pay £5", Some(&yes), false), WeighDecision::Proceed { approved: true, page: None });
        assert_eq!(weigh("Pay £5", None, true), WeighDecision::Proceed { approved: true, page: None });
        assert_eq!(weigh("Next", None, false), WeighDecision::Proceed { approved: false, page: None });
        // A weighed press tells the page's scripts where they may act, as the page spells it.
        assert_eq!(TypeOriginPin::weighed("http://u:p@a.example/#:~:text=hi", None, false).page.as_deref(), Some("http://a.example/"));
        assert_eq!(asked_nobody.page, None);

        // The page that answers the weighing has to be the one the app shows, however each spells it.
        for (shown, page, same) in [
            ("https://a.example/blob/price.pdf", "https://a.example/blob/price.pdf#navpanes=0", true),
            ("https://u:p@a.example/", "https://a.example/", true),
            ("https://a.example/#top", "https://a.example/", false),
            ("https://a.example/search", "https://a.example/chat/bob", false),
        ] {
            let mut said = strict_btn("Next");
            said["page"] = page.into();
            let got = decide_weigh(false, Ok(said), shown.into(), None, None, None, None, |_, _, _| false);
            let want = if same { WeighDecision::Proceed { approved: false, page: Some(page.into()) } } else { WeighDecision::FailClosed(PAGE_ELSEWHERE.into()) };
            assert_eq!(got, want, "{shown} {page}");
            assert_eq!(TypeOriginPin::weighed(shown, Some(page.into()), false).page.as_deref(), Some(page), "its scripts act where it says it is");
        }

        // On its way to another page of the site, a press waits for it; the same page again is none.
        let heading = |to, typing: bool| decide_weigh(false, Ok(strict_btn("Next")), alice.into(), Some(to), typing.then_some((&asked_nobody, "hi")), None, None, |_, _, _| false);
        assert_eq!(heading("https://chat.example/c/bob", false), WeighDecision::FailClosed(CLICK_PAGE_LEAVING.to_string()));
        assert_eq!(heading("https://chat.example/c/bob", true), WeighDecision::FailClosed(TYPE_PAGE_LEAVING.to_string()));
        assert_eq!(heading(alice, false), WeighDecision::Proceed { approved: false, page: None });
    }

    #[test]
    fn property_fuzz_scheme_safety_and_weigh_fail_closed_invariants() {
        use proptest::prelude::*;

        let bad_schemes = prop::sample::select(vec![
            "javascript",
            "data",
            "vbscript",
            "blob",
            "file",
            "chrome",
            "chrome-extension",
            "chrome-untrusted",
            "devtools",
            "lointain",
            "view-source",
            "ftp",
            "ws",
            "wss",
            "mailto",
            "custom+proto",
        ]);
        let pad_char = prop::sample::select(vec![' ', '\t', '\n', '\r', '\x01', '\x0b']);
        let sep_char = prop::sample::select(vec!['\t', '\r', '\n']);

        proptest!(|(
            scheme in bad_schemes,
            upper_mask in any::<u32>(),
            lead in prop::collection::vec(pad_char.clone(), 0..4),
            inject_idx in 0usize..12,
            inject in prop::option::of(sep_char),
            use_slashes in any::<bool>(),
            payload in "[a-zA-Z0-9/_=?-]{1,24}",
        )| {
            let mut mixed = String::new();
            for (i, ch) in scheme.chars().enumerate() {
                let c = if (upper_mask >> (i % 32)) & 1 == 1 { ch.to_ascii_uppercase() } else { ch };
                mixed.push(c);
                if inject.is_some() && i == (inject_idx % scheme.len()) {
                    mixed.push(inject.unwrap());
                }
            }
            let lead_s: String = lead.into_iter().collect();
            let raw = if use_slashes || scheme == "custom+proto" {
                format!("{lead_s}{mixed}://{payload}")
            } else {
                format!("{lead_s}{mixed}:{payload}")
            };
            prop_assert!(
                has_forbidden_agent_scheme(&raw),
                "obfuscated dangerous scheme must be rejected: {raw:?}"
            );
            prop_assert_eq!(
                resolve_agent_url(&raw, "https://search.example/?q={}"),
                Err(agent_run::AGENT_ADDRESSES)
            );
        });

        let origins = [
            "https://bank.example/a",
            "https://evil.test/form",
            "https://attacker2.test/steal",
            "about:blank",
        ];
        proptest!(|(
            caller_gone in any::<bool>(),
            pin_idx in 0usize..4,
            cur_idx in 0usize..4,
            tainted in any::<bool>(),
            risky_now in any::<bool>(),
        )| {
            let mut guard = EgressGuard::default();
            if tainted {
                guard.note_read("https://bank.example/account", true);
            }
            let pin = TypeOriginPin::from_url(origins[pin_idx]);
            let current_url = origins[cur_idx].to_string();
            let btn = if risky_now { strict_btn("Pay £50") } else { strict_btn("Search") };
            let dec = decide_weigh(
                caller_gone,
                Ok(btn),
                current_url.clone(),
                None,
                Some((&pin, "SECRET")),
                None,
                Some(&guard),
                |_, _, _| false,
            );
            if caller_gone {
                prop_assert_eq!(dec, WeighDecision::Cancelled);
            } else if agent_egress::origin_of(&current_url) != pin.expected_origin {
                prop_assert!(
                    !matches!(dec, WeighDecision::Proceed { .. }),
                    "origin drift must never proceed: pin={pin:?} cur={current_url:?} dec={dec:?}"
                );
            }
        });
    }
}
