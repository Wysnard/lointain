use super::*;

// ---------------------------------------------------------------------------------------------
// Origin-bound site permissions & site data (RequestContext + CookieManager + internal CDP)

/// Internal CDP message-id base for Site Info storage queries/clearing, disjoint from IPC CDP IDs.
pub(crate) const SITE_CDP_BASE: i32 = 1_000_000_000;

pub(crate) enum SiteCdpOp {
    Usage { tab: TabKey, origin: String, req: u64 },
    ClearStorage { tab: TabKey, req: u64 },
    /// The page's answer to "is anything playing?" for [`ask_busy`].
    Busy { tab: TabKey, req: u64 },
    /// Fire-and-forget `Media.enable` / `WebAudio.enable` subscription acknowledgement.
    AudioSubscribe { tab: TabKey },
    /// Fire-and-forget, to hear of a page's first paint ([`crate::loading`]).
    FirstPaint { tab: TabKey },
    /// Fire-and-forget [`set_frozen`] acknowledgement.
    Freeze { tab: TabKey },
    /// Per-tab `Page.getNavigationHistory` query for Back/Forward history popover.
    NavHistory { tab: TabKey, req: u64 },
    /// Fire-and-forget `Page.navigateToHistoryEntry` direct jump acknowledgement.
    NavHistoryJump { tab: TabKey },
}

impl SiteCdpOp {
    fn tab(&self) -> TabKey {
        match *self {
            SiteCdpOp::Usage { tab, .. }
            | SiteCdpOp::ClearStorage { tab, .. }
            | SiteCdpOp::Busy { tab, .. }
            | SiteCdpOp::AudioSubscribe { tab }
            | SiteCdpOp::FirstPaint { tab }
            | SiteCdpOp::Freeze { tab }
            | SiteCdpOp::NavHistory { tab, .. }
            | SiteCdpOp::NavHistoryJump { tab } => tab,
        }
    }

    fn rekey(&mut self, from: TabKey, to: TabKey) {
        let slot = match self {
            SiteCdpOp::Usage { tab, .. }
            | SiteCdpOp::ClearStorage { tab, .. }
            | SiteCdpOp::Busy { tab, .. }
            | SiteCdpOp::AudioSubscribe { tab }
            | SiteCdpOp::FirstPaint { tab }
            | SiteCdpOp::Freeze { tab }
            | SiteCdpOp::NavHistory { tab, .. }
            | SiteCdpOp::NavHistoryJump { tab } => tab,
        };
        if *slot == from {
            *slot = to;
        }
    }
}

struct PendingClearOp {
    tab: TabKey,
    origin: String,
    req: u64,
    cookies_done: bool,
    cookies_deleted: Option<u32>,
    storage_done: bool,
    storage_cleared: bool,
    error: Option<String>,
}

pub(crate) static PENDING_SITE_CDP: LazyLock<Mutex<HashMap<i32, SiteCdpOp>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static PENDING_CLEAR_OPS: LazyLock<Mutex<HashMap<u64, PendingClearOp>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

thread_local! {
    static NEXT_SITE_CDP_ID: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

pub(crate) fn next_site_cdp_id() -> i32 {
    NEXT_SITE_CDP_ID.with(|c| {
        let n = c.get().wrapping_add(1) & 0x1FFF_FFFF;
        c.set(n);
        SITE_CDP_BASE + n
    })
}

/// Extracts canonical `scheme://host[:port]` for `http://` or `https://` URLs.
pub fn canonical_origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme_l = scheme.to_ascii_lowercase();
    if scheme_l != "http" && scheme_l != "https" {
        return None;
    }
    let authority = rest.split(['/', '\\', '?', '#']).next().filter(|h| !h.is_empty())?;
    let host_port = authority.rsplit('@').next().filter(|h| !h.is_empty())?.to_ascii_lowercase();
    let default_port = if scheme_l == "https" { "443" } else { "80" };
    let normalized = if let Some(close) = host_port.strip_prefix('[').and_then(|s| s.find(']').map(|i| i + 1)) {
        let host = &host_port[..=close];
        let tail = &host_port[close + 1..];
        if tail.is_empty() {
            host.to_string()
        } else if let Some(port) = tail.strip_prefix(':') {
            if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u16>().is_err() {
                return None;
            }
            if port == default_port { host.to_string() } else { format!("{host}:{port}") }
        } else {
            return None;
        }
    } else if let Some((host, port)) = host_port.rsplit_once(':') {
        if host.is_empty() || port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) || port.parse::<u16>().is_err() {
            return None;
        }
        if port == default_port { host.to_string() } else { format!("{host}:{port}") }
    } else {
        host_port
    };
    Some(format!("{scheme_l}://{normalized}"))
}

pub(crate) fn same_origin(a: &str, b: &str) -> bool {
    match (canonical_origin(a), canonical_origin(b)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

/// Security invariant: `Allow` may only be granted on a verified HTTPS origin (`secure == true`).
pub fn can_grant_permission(origin: &str, is_secure: bool, setting: PermissionSetting) -> bool {
    if setting != PermissionSetting::Allow {
        return true;
    }
    is_secure && canonical_origin(origin).is_some_and(|o| o.starts_with("https://"))
}

/// Extracts `(is_https, host_without_port_or_brackets)` from a canonical `http://` or `https://` origin.
fn origin_host_parts(origin: &str) -> Option<(bool, String)> {
    let canon = canonical_origin(origin)?;
    let (scheme, authority) = canon.split_once("://")?;
    let host = if let Some(rest) = authority.strip_prefix('[') {
        rest.split(']').next().filter(|h| !h.is_empty())?
    } else {
        authority.split(':').next().filter(|h| !h.is_empty())?
    };
    Some((scheme == "https", host.trim_end_matches('.').to_ascii_lowercase()))
}

/// True when a CEF cookie (`domain`, `secure`) applies to `origin` across any path on that host.
/// Domain cookies (`.example.com`) match the bare domain and subdomains; host cookies match only
/// the exact host; `Secure` cookies are never matched for plain `http://` origins.
pub fn cookie_matches_origin(cookie_domain: &str, cookie_secure: bool, origin: &str) -> bool {
    let Some((is_https, host)) = origin_host_parts(origin) else { return false };
    if cookie_secure && !is_https {
        return false;
    }
    let dom = cookie_domain.trim().trim_end_matches('.').to_ascii_lowercase();
    if dom.is_empty() {
        return false;
    }
    if let Some(bare) = dom.strip_prefix('.') {
        !bare.is_empty() && (host == bare || host.ends_with(&dom))
    } else {
        host == dom
    }
}

fn content_setting_type(p: SitePermission) -> ContentSettingTypes {
    match p {
        SitePermission::Camera => ContentSettingTypes::MEDIASTREAM_CAMERA,
        SitePermission::Microphone => ContentSettingTypes::MEDIASTREAM_MIC,
        SitePermission::Location => ContentSettingTypes::GEOLOCATION,
        SitePermission::Notifications => ContentSettingTypes::NOTIFICATIONS,
    }
}

fn from_cef_setting(v: ContentSettingValues) -> PermissionSetting {
    if v == ContentSettingValues::ALLOW {
        PermissionSetting::Allow
    } else if v == ContentSettingValues::BLOCK {
        PermissionSetting::Block
    } else {
        PermissionSetting::Ask
    }
}

fn to_cef_setting(s: PermissionSetting) -> ContentSettingValues {
    match s {
        PermissionSetting::Ask => ContentSettingValues::DEFAULT,
        PermissionSetting::Allow => ContentSettingValues::ALLOW,
        PermissionSetting::Block => ContentSettingValues::BLOCK,
    }
}

fn read_permissions(ctx: &RequestContext, origin: &str) -> SitePermissions {
    let o = CefString::from(origin);
    let mut perms = SitePermissions::default();
    for p in SitePermission::ALL {
        let v = ctx.content_setting(Some(&o), Some(&o), content_setting_type(p));
        perms.set(p, from_cef_setting(v));
    }
    perms
}

pub(crate) fn parse_cdp_usage_bytes(json_text: &str) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(json_text).ok()?;
    let usage = v.get("usage")?;
    if let Some(n) = usage.as_u64() {
        return Some(n);
    }
    usage.as_f64().filter(|f| f.is_finite() && *f >= 0.0).map(|f| f.round() as u64)
}

pub(crate) fn send_internal_site_cdp(key: TabKey, method: &str, params: serde_json::Value, op: SiteCdpOp) -> bool {
    let id = next_site_cdp_id();
    let msg = serde_json::json!({
        "id": id,
        "method": method,
        "params": params,
    })
    .to_string();
    PENDING_SITE_CDP.lock().unwrap().insert(id, op);
    let sent = TABS.with(|t| {
        let mut map = t.borrow_mut();
        let Some(tab) = map.get_mut(&key) else { return false };
        let Some(browser) = tab.view.browser() else { return false };
        let Some(host) = browser.host() else { return false };
        ensure_devtools_observer(&tab.shared_key, &host);
        host.send_dev_tools_message(Some(msg.as_bytes())) != 0
    });
    if !sent {
        PENDING_SITE_CDP.lock().unwrap().remove(&id);
    }
    sent
}

fn finish_clear_if_ready(req: u64) {
    let ready = {
        let mut map = PENDING_CLEAR_OPS.lock().unwrap();
        if map.get(&req).is_some_and(|op| op.cookies_done && op.storage_done) {
            map.remove(&req)
        } else {
            None
        }
    };
    if let Some(op) = ready {
        let ok = op.cookies_deleted.is_some() && op.storage_cleared;
        let error = if ok {
            None
        } else {
            op.error.or_else(|| {
                if op.cookies_deleted.is_none() && !op.storage_cleared {
                    Some("Could not clear cookies or site storage".into())
                } else if op.cookies_deleted.is_none() {
                    Some("Cleared site storage, but could not access cookies".into())
                } else {
                    Some("Cleared cookies, but Chromium could not clear site storage".into())
                }
            })
        };
        emit(Event::SiteDataCleared {
            tab: op.tab,
            origin: op.origin,
            req: op.req,
            ok,
            cookies_deleted: op.cookies_deleted,
            storage_cleared: op.storage_cleared,
            error,
        });
    }
}

pub(crate) fn handle_site_cdp_result(message_id: i32, ok: bool, text: &str) -> bool {
    let Some(op) = PENDING_SITE_CDP.lock().unwrap().remove(&message_id) else {
        return false;
    };
    match op {
        SiteCdpOp::Usage { tab, origin, req } => {
            let bytes = if ok { parse_cdp_usage_bytes(text) } else { None };
            emit(Event::SiteStorage { tab, origin, req, bytes });
        }
        SiteCdpOp::ClearStorage { req, .. } => {
            if let Some(st) = PENDING_CLEAR_OPS.lock().unwrap().get_mut(&req) {
                st.storage_done = true;
                st.storage_cleared = ok;
                if !ok && st.error.is_none() {
                    st.error = Some("Chromium rejected clearing origin storage".into());
                }
            }
            finish_clear_if_ready(req);
        }
        SiteCdpOp::Busy { tab, req } => {
            // A page that answered with an error is left awake: only a clear "nothing is
            // playing" lets it sleep.
            let answer = if ok { page_busy_reason(text) } else { None };
            let busy = answer != Some(None);
            if debug() {
                eprintln!("[busy] tab={tab} req={req} ok={ok} busy={busy} {text}");
            }
            if let Some(Some(why)) = answer {
                emit(Event::BusyReason { tab, req, why: why.into() });
                if is_held_key(tab) && why != "playing" {
                    freeze_later(tab);
                }
            }
            emit(Event::Busy { tab, req, busy });
        }
        SiteCdpOp::AudioSubscribe { .. } | SiteCdpOp::FirstPaint { .. } | SiteCdpOp::Freeze { .. } => {}
        SiteCdpOp::NavHistory { tab, req } => {
            let (current_index, entries) = if ok {
                parse_nav_history_result(text).unwrap_or_default()
            } else {
                (0, Vec::new())
            };
            emit(Event::NavHistory { tab, req, current_index, entries });
        }
        SiteCdpOp::NavHistoryJump { .. } => {}
    }
    true
}

// ---------------------------------------------------------------------------------------------
// Busy pages (asked before a tab goes to sleep)

/// Tabs whose page uses the camera or the microphone now (`on_media_access_change`).
pub(crate) static MEDIA_ACCESS: LazyLock<Mutex<std::collections::HashSet<TabKey>>> = LazyLock::new(|| Mutex::new(std::collections::HashSet::new()));
/// Running downloads, by id, and the tab each came from.
pub(crate) static DOWNLOAD_TABS: LazyLock<Mutex<HashMap<u32, TabKey>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// What the page is asked: `'typing'` when the user has unsaved form edits (text inputs,
/// textareas, `contenteditable` composers, toggled checkboxes/radios, or changed `<select>`
/// choices, including inside open shadow roots), `'playing'` when a `video` or `audio` element
/// is playing (not paused, not ended), in the page or any same-origin frame. Text comes first:
/// a page doing both is one that holds something Undo must bring back. Cross-origin frames and
/// closed shadow roots cannot be read and count as not busy.
pub(crate) const PLAYING_JS: &str = r#"(() => {
  const roots = (root) => {
    const out = [root];
    for (const el of root.querySelectorAll('*')) {
      if (el.shadowRoot) out.push(...roots(el.shadowRoot));
      if (el.tagName === 'IFRAME' || el.tagName === 'FRAME') {
        try { if (el.contentDocument) out.push(...roots(el.contentDocument)); } catch (e) {}
      }
    }
    return out;
  };
  const all = roots(document);
  const typed = all.some((r) => {
    if ([...r.querySelectorAll('input, textarea')].some((e) => {
      if (e.type === 'checkbox' || e.type === 'radio') return e.checked !== e.defaultChecked;
      if (['hidden', 'submit', 'button', 'file', 'image', 'reset'].includes(e.type)) return false;
      return e.value !== e.defaultValue;
    })) return true;
    if ([...r.querySelectorAll('select')].some((s) => [...s.options].some((o) => o.selected !== o.defaultSelected))) return true;
    if ([...r.querySelectorAll('[contenteditable]')].some((e) => e.isContentEditable && (e.innerText || '').trim().length > 0)) return true;
    return false;
  });
  if (typed) return 'typing';
  const playing = all.some((r) => [...r.querySelectorAll('video, audio')].some((m) => !m.paused && !m.ended));
  if (playing) return 'playing';
  // A page that asks "Leave site?" before it goes (a beforeunload guard, once the person has
  // used the page: Chromium's own rule for showing that dialog) holds work it means to keep.
  // `getEventListeners` exists because the question is asked with the console's API.
  try {
    const listeners = typeof getEventListeners === 'function' ? (getEventListeners(window).beforeunload || []).length : 0;
    const used = navigator.userActivation ? navigator.userActivation.hasBeenActive : true;
    if ((listeners > 0 || typeof window.onbeforeunload === 'function') && used) return 'guarded';
  } catch (e) {}
  return false;
})()"#;

/// The page's answer to [`PLAYING_JS`] with its reason: `Some(Some("playing" | "typing" | "guarded"))`
/// busy, `Some(None)` not busy, `None` when the page gave no answer. A plain `true` (an older
/// script) reads as playing.
pub(crate) fn page_busy_reason(result_json: &str) -> Option<Option<&'static str>> {
    let v: serde_json::Value = serde_json::from_str(result_json).ok()?;
    if v.get("exceptionDetails").is_some() {
        return None;
    }
    match v.get("result")?.get("value")? {
        serde_json::Value::Bool(false) => Some(None),
        serde_json::Value::Bool(true) => Some(Some("playing")),
        serde_json::Value::String(s) if s == "typing" => Some(Some("typing")),
        serde_json::Value::String(s) if s == "guarded" => Some(Some("guarded")),
        serde_json::Value::String(s) if s == "playing" => Some(Some("playing")),
        _ => None,
    }
}

/// Stops `key`'s page where it is, or lets it go on: Chromium's own page freezing, which keeps the
/// document and everything typed in it but runs no timer, script or request. A closed tab's page
/// waits frozen (`hold_tab`), so it does nothing behind the person's back: it stops talking to its
/// site, costs no processor time and asks for nothing. One with a download running is not frozen:
/// the page may be making the file.
pub(crate) fn set_frozen(key: TabKey, frozen: bool) {
    send_internal_site_cdp(key, "Page.setWebLifecycleState", serde_json::json!({ "state": if frozen { "frozen" } else { "active" } }), SiteCdpOp::Freeze { tab: key });
}

thread_local! {
    static FREEZE_DUE: RefCell<Vec<TabKey>> = const { RefCell::new(Vec::new()) };
}

/// [`set_frozen`] on the next turn of the main loop: Chromium takes no new question from inside
/// the answer to another. A page given back to its tab meanwhile has another key, and stays awake.
fn freeze_later(key: TabKey) {
    FREEZE_DUE.with(|d| d.borrow_mut().push(key));
    extern "C" fn due(_: *mut c_void) {
        for key in FREEZE_DUE.with(|d| std::mem::take(&mut *d.borrow_mut())) {
            set_frozen(key, true);
        }
    }
    #[cfg(target_os = "macos")]
    mac::on_main_after(0, due);
    #[cfg(not(target_os = "macos"))]
    due(std::ptr::null_mut());
}

/// Drops the questions `key`'s page has not answered, so they do not pile up behind a page that
/// never answers. A late answer to one of them is then no busy answer at all.
pub(crate) fn forget_busy_questions(key: TabKey) {
    PENDING_SITE_CDP.lock().unwrap().retain(|_, op| !matches!(op, SiteCdpOp::Busy { tab, .. } if *tab == key));
}

/// Drops every in-flight per-tab site CDP operation and pending clear op when `key`'s page
/// closes so neither `PENDING_SITE_CDP` nor `PENDING_CLEAR_OPS` leaks and a late response never
/// lands on a new page reusing `key`.
pub(crate) fn forget_site_cdp_for_tab(key: TabKey) {
    PENDING_SITE_CDP.lock().unwrap().retain(|_, op| op.tab() != key);
    PENDING_CLEAR_OPS.lock().unwrap().retain(|_, op| op.tab != key);
}

/// Moves every in-flight per-tab site CDP and clear operation from `from` to `to` when a page
/// is promoted without reloading ([`promote_tab`]).
pub(crate) fn rekey_site_cdp(from: TabKey, to: TabKey) {
    for op in PENDING_SITE_CDP.lock().unwrap().values_mut() {
        op.rekey(from, to);
    }
    for op in PENDING_CLEAR_OPS.lock().unwrap().values_mut() {
        if op.tab == from {
            op.tab = to;
        }
    }
}

/// Answers [`seam::Command::AskBusy`] with an [`Event::Busy`]: is `key`'s page doing something
/// a person would miss if the page were let go?
///
/// Busy at once when the page uses the camera or the microphone, or a download that came from
/// it is still running. Otherwise the page itself is asked, over the DevTools channel, whether
/// a `video` or `audio` element is playing. CEF has no "audible" callback, and its audio handler
/// mutes the page's sound while it listens, so this is the only way to know.
///
/// Known limits, accepted: a player inside a frame of another origin (an embedded video from
/// another site) is not seen, nor is sound made without a media element (Web Audio), nor an
/// element inside a shadow root. A page that cannot run script now (a JavaScript dialog is
/// open) does not answer, and the app leaves a tab that did not answer awake.
pub fn ask_busy(key: TabKey, req: u64) {
    if !has_tab(key) {
        // No page to keep: nothing is busy.
        emit(Event::Busy { tab: key, req, busy: false });
        return;
    }
    let in_call = MEDIA_ACCESS.lock().unwrap().contains(&key);
    let downloading = DOWNLOAD_TABS.lock().unwrap().values().any(|t| *t == key);
    if in_call || downloading {
        if debug() {
            eprintln!("[busy] tab={key} req={req} in_call={in_call} downloading={downloading}");
        }
        let why = if in_call { "in a call" } else { "downloading" };
        emit(Event::BusyReason { tab: key, req, why: why.into() });
        emit(Event::Busy { tab: key, req, busy: true });
        return;
    }
    // One question a page: an earlier one it never answered is dropped.
    forget_busy_questions(key);
    let asked = send_internal_site_cdp(
        key,
        "Runtime.evaluate",
        serde_json::json!({ "expression": PLAYING_JS, "returnByValue": true, "includeCommandLineAPI": true }),
        SiteCdpOp::Busy { tab: key, req },
    );
    if !asked {
        // The question could not be put: leave the page awake.
        emit(Event::Busy { tab: key, req, busy: true });
    }
}

struct CookieCountGuard {
    tab: TabKey,
    origin: String,
    req: u64,
    armed: AtomicBool,
    count: std::sync::atomic::AtomicU32,
}

impl Drop for CookieCountGuard {
    fn drop(&mut self) {
        if self.armed.swap(false, Ordering::SeqCst) {
            emit(Event::SiteCookies {
                tab: self.tab,
                origin: self.origin.clone(),
                req: self.req,
                count: Some(self.count.load(Ordering::SeqCst)),
            });
        }
    }
}

wrap_cookie_visitor! {
    struct SiteCookieCounter {
        guard: std::sync::Arc<CookieCountGuard>,
    }
    impl CookieVisitor {
        fn visit(&self, cookie: Option<&Cookie>, _count: i32, _total: i32, _delete_cookie: Option<&mut i32>) -> i32 {
            if let Some(c) = cookie
                && cookie_matches_origin(&c.domain.to_string(), c.secure != 0, &self.guard.origin)
            {
                self.guard.count.fetch_add(1, Ordering::SeqCst);
            }
            1
        }
    }
}

struct CookieDeleteGuard {
    origin: String,
    req: u64,
    armed: AtomicBool,
    deleted: std::sync::atomic::AtomicU32,
    flush: Mutex<Option<CookieManager>>,
}

impl Drop for CookieDeleteGuard {
    fn drop(&mut self) {
        if self.armed.swap(false, Ordering::SeqCst) {
            if let Some(cm) = self.flush.lock().unwrap().take() {
                cm.flush_store(None);
            }
            let deleted = self.deleted.load(Ordering::SeqCst);
            if let Some(st) = PENDING_CLEAR_OPS.lock().unwrap().get_mut(&self.req) {
                st.cookies_done = true;
                st.cookies_deleted = Some(deleted);
            }
            finish_clear_if_ready(self.req);
        }
    }
}

wrap_cookie_visitor! {
    struct SiteCookieDeleter {
        guard: std::sync::Arc<CookieDeleteGuard>,
    }
    impl CookieVisitor {
        fn visit(&self, cookie: Option<&Cookie>, _count: i32, _total: i32, delete_cookie: Option<&mut i32>) -> i32 {
            if let (Some(c), Some(del)) = (cookie, delete_cookie)
                && cookie_matches_origin(&c.domain.to_string(), c.secure != 0, &self.guard.origin)
            {
                *del = 1;
                self.guard.deleted.fetch_add(1, Ordering::SeqCst);
            }
            1
        }
    }
}

fn tab_context_for_origin(key: TabKey, origin: &str) -> Result<(RequestContext, bool), String> {
    let mut found: Result<(RequestContext, bool), String> = Err("Tab not ready in Chromium".into());
    with_browser(key, |b| {
        let Some(frame_url) = b.main_frame().map(|f| CefString::from(&f.url()).to_string()) else {
            found = Err("Page is not loaded".into());
            return;
        };
        if !same_origin(&frame_url, origin) {
            found = Err("Page navigated to another site".into());
            return;
        }
        let Some(ctx) = b.host().and_then(|h| h.request_context()) else {
            found = Err("Browser profile context unavailable".into());
            return;
        };
        let is_priv = in_private(&mut b.clone());
        found = Ok((ctx, is_priv));
    });
    found
}

/// Inspects real origin-bound permissions, cookie count, and origin storage usage for `key`.
pub fn inspect_site(key: TabKey, origin: &str, url: &str, req: u64) {
    let Some(canon) = canonical_origin(origin) else {
        emit(Event::SitePermissions {
            tab: key,
            origin: origin.to_string(),
            req,
            permissions: None,
            error: Some("Site settings are available for http and https pages only".into()),
        });
        emit(Event::SiteCookies { tab: key, origin: origin.to_string(), req, count: None });
        emit(Event::SiteStorage { tab: key, origin: origin.to_string(), req, bytes: None });
        return;
    };
    let (ctx, _is_priv) = match tab_context_for_origin(key, &canon) {
        Ok(v) => v,
        Err(err) => {
            emit(Event::SitePermissions { tab: key, origin: canon.clone(), req, permissions: None, error: Some(err) });
            emit(Event::SiteCookies { tab: key, origin: canon.clone(), req, count: None });
            emit(Event::SiteStorage { tab: key, origin: canon, req, bytes: None });
            return;
        }
    };
    let perms = read_permissions(&ctx, &canon);
    emit(Event::SitePermissions { tab: key, origin: canon.clone(), req, permissions: Some(perms), error: None });

    // Real origin-wide cookie count from this tab's own RequestContext (private tabs read only the
    // private jar; visit_all_cookies catches path-scoped cookies on other paths of the same origin).
    let _ = url;
    if let Some(cm) = ctx.cookie_manager(None) {
        let guard = std::sync::Arc::new(CookieCountGuard {
            tab: key,
            origin: canon.clone(),
            req,
            armed: AtomicBool::new(true),
            count: std::sync::atomic::AtomicU32::new(0),
        });
        let mut visitor = SiteCookieCounter::new(guard.clone());
        if cm.visit_all_cookies(Some(&mut visitor)) == 0 {
            guard.armed.store(false, Ordering::SeqCst);
            emit(Event::SiteCookies { tab: key, origin: canon.clone(), req, count: None });
        }
    } else {
        emit(Event::SiteCookies { tab: key, origin: canon.clone(), req, count: None });
    }

    // Real origin storage usage from Chromium's QuotaManager via internal CDP on this tab's host.
    let ok = send_internal_site_cdp(
        key,
        "Storage.getUsageAndQuota",
        serde_json::json!({ "origin": canon }),
        SiteCdpOp::Usage { tab: key, origin: canon.clone(), req },
    );
    if !ok {
        emit(Event::SiteStorage { tab: key, origin: canon, req, bytes: None });
    }
}

/// Applies one origin-bound permission setting to `key`'s RequestContext and reads back the truth.
pub fn set_site_permission(key: TabKey, origin: &str, permission: SitePermission, setting: PermissionSetting, req: u64) {
    let Some(canon) = canonical_origin(origin) else {
        emit(Event::SitePermissions {
            tab: key,
            origin: origin.to_string(),
            req,
            permissions: None,
            error: Some("Site permissions require an http or https origin".into()),
        });
        return;
    };
    let (ctx, _is_priv) = match tab_context_for_origin(key, &canon) {
        Ok(v) => v,
        Err(err) => {
            emit(Event::SitePermissions { tab: key, origin: canon, req, permissions: None, error: Some(err) });
            return;
        }
    };
    if !can_grant_permission(&canon, secure(key), setting) {
        let perms = read_permissions(&ctx, &canon);
        emit(Event::SitePermissions {
            tab: key,
            origin: canon,
            req,
            permissions: Some(perms),
            error: Some("Permissions cannot be allowed on an insecure connection".into()),
        });
        return;
    }
    let o = CefString::from(canon.as_str());
    ctx.set_content_setting(Some(&o), Some(&o), content_setting_type(permission), to_cef_setting(setting));
    let perms = read_permissions(&ctx, &canon);
    let actual = perms.get(permission);
    let error = if actual != setting {
        Some(format!("{} remained {} for this site", permission.label(), actual.label()))
    } else {
        None
    };
    emit(Event::SitePermissions { tab: key, origin: canon, req, permissions: Some(perms), error });
}

/// Resets Camera, Microphone, Location and Notifications for `origin` back to Chromium's default (Ask).
pub fn reset_site_permissions(key: TabKey, origin: &str, req: u64) {
    let Some(canon) = canonical_origin(origin) else {
        emit(Event::SitePermissions {
            tab: key,
            origin: origin.to_string(),
            req,
            permissions: None,
            error: Some("Site permissions require an http or https origin".into()),
        });
        return;
    };
    let (ctx, _is_priv) = match tab_context_for_origin(key, &canon) {
        Ok(v) => v,
        Err(err) => {
            emit(Event::SitePermissions { tab: key, origin: canon, req, permissions: None, error: Some(err) });
            return;
        }
    };
    let o = CefString::from(canon.as_str());
    for p in SitePermission::ALL {
        ctx.set_content_setting(Some(&o), Some(&o), content_setting_type(p), ContentSettingValues::DEFAULT);
    }
    let perms = read_permissions(&ctx, &canon);
    emit(Event::SitePermissions { tab: key, origin: canon, req, permissions: Some(perms), error: None });
}

/// Clears real cookies (host + domain matching `url`) and origin-bound storage in `key`'s RequestContext.
pub fn clear_site_data(key: TabKey, origin: &str, url: &str, req: u64) {
    let Some(canon) = canonical_origin(origin) else {
        emit(Event::SiteDataCleared {
            tab: key,
            origin: origin.to_string(),
            req,
            ok: false,
            cookies_deleted: None,
            storage_cleared: false,
            error: Some("Site data can only be cleared for web origins".into()),
        });
        return;
    };
    let (ctx, is_priv) = match tab_context_for_origin(key, &canon) {
        Ok(v) => v,
        Err(err) => {
            emit(Event::SiteDataCleared {
                tab: key,
                origin: canon,
                req,
                ok: false,
                cookies_deleted: None,
                storage_cleared: false,
                error: Some(err),
            });
            return;
        }
    };
    PENDING_CLEAR_OPS.lock().unwrap().insert(
        req,
        PendingClearOp {
            tab: key,
            origin: canon.clone(),
            req,
            cookies_done: false,
            cookies_deleted: None,
            storage_done: false,
            storage_cleared: false,
            error: None,
        },
    );

    // Leg 1: delete all matching host & domain cookies for this origin across all paths via
    // CookieVisitor in this tab's own RequestContext (normal vs. private jar isolated).
    let _ = url;
    if let Some(cm) = ctx.cookie_manager(None) {
        let guard = std::sync::Arc::new(CookieDeleteGuard {
            origin: canon.clone(),
            req,
            armed: AtomicBool::new(true),
            deleted: std::sync::atomic::AtomicU32::new(0),
            flush: Mutex::new((!is_priv).then(|| cm.clone())),
        });
        let mut visitor = SiteCookieDeleter::new(guard.clone());
        if cm.visit_all_cookies(Some(&mut visitor)) == 0 {
            guard.armed.store(false, Ordering::SeqCst);
            if let Some(st) = PENDING_CLEAR_OPS.lock().unwrap().get_mut(&req) {
                st.cookies_done = true;
                st.cookies_deleted = None;
            }
        }
    } else if let Some(st) = PENDING_CLEAR_OPS.lock().unwrap().get_mut(&req) {
        st.cookies_done = true;
        st.cookies_deleted = None;
    }

    // Leg 2: clear origin-bound web storage (localStorage, IndexedDB, CacheStorage, ServiceWorkers,
    // cookies, storage buckets, etc.) via internal CDP on this tab's StoragePartition.
    let cdp_sent = send_internal_site_cdp(
        key,
        "Storage.clearDataForOrigin",
        serde_json::json!({ "origin": canon, "storageTypes": "all" }),
        SiteCdpOp::ClearStorage { tab: key, req },
    );
    if !cdp_sent {
        if let Some(st) = PENDING_CLEAR_OPS.lock().unwrap().get_mut(&req) {
            st.storage_done = true;
            st.storage_cleared = false;
            if st.error.is_none() {
                st.error = Some("Chromium could not run origin storage clearing".into());
            }
        }
    }
    finish_clear_if_ready(req);
}

/// Sends a Chrome DevTools Protocol method to `key`'s tab. The JSON result arrives as
/// [`Event::CdpResult`] with the same `id`.
pub fn send_cdp(id: u64, key: TabKey, method: &str, params_json: &str) {
    let params: serde_json::Value = serde_json::from_str(params_json).unwrap_or_else(|_| serde_json::json!({}));
    let msg = serde_json::json!({
        "id": id as i32,
        "method": method,
        "params": params,
    })
    .to_string();
    let sent = TABS.with(|t| {
        let mut map = t.borrow_mut();
        let Some(tab) = map.get_mut(&key) else {
            return Err("tab not found in Chromium".to_string());
        };
        let Some(browser) = tab.view.browser() else {
            return Err("tab browser not ready".to_string());
        };
        let Some(host) = browser.host() else {
            return Err("tab host not ready".to_string());
        };
        ensure_devtools_observer(&tab.shared_key, &host);
        if host.send_dev_tools_message(Some(msg.as_bytes())) != 0 {
            Ok(())
        } else {
            Err("Chromium rejected DevTools message".to_string())
        }
    });
    if let Err(err) = sent {
        let body = serde_json::json!({ "error": err }).to_string();
        emit(Event::CdpResult { id, tab: key, ok: false, result: body });
    }
}

// ---- Cookies in other Spaces' jars (the sign-in hint) ---------------------------------------

/// What a [`cookies_elsewhere`] question has found so far; answers when the last jar is read.
struct ElsewhereAnswer {
    tab: TabKey,
    req: u64,
    remaining: std::sync::atomic::AtomicUsize,
    found: Mutex<Vec<u64>>,
}

impl ElsewhereAnswer {
    fn done_with(&self, jar: u64, has: bool) {
        if has {
            self.found.lock().unwrap().push(jar);
        }
        if self.remaining.fetch_sub(1, Ordering::SeqCst) == 1 {
            let mut jars = std::mem::take(&mut *self.found.lock().unwrap());
            jars.sort();
            emit(Event::CookiesElsewhere { tab: self.tab, req: self.req, jars });
        }
    }
}

/// One jar's part of the question: counts the origin's cookies, reports when CEF lets it go.
struct JarCookieCount {
    jar: u64,
    origin: String,
    count: std::sync::atomic::AtomicU32,
    answer: std::sync::Arc<ElsewhereAnswer>,
}

impl Drop for JarCookieCount {
    fn drop(&mut self) {
        self.answer.done_with(self.jar, self.count.load(Ordering::SeqCst) > 0);
    }
}

wrap_cookie_visitor! {
    struct JarCookieVisitor {
        part: std::sync::Arc<JarCookieCount>,
    }
    impl CookieVisitor {
        fn visit(&self, cookie: Option<&Cookie>, _count: i32, _total: i32, _delete_cookie: Option<&mut i32>) -> i32 {
            if let Some(c) = cookie
                && cookie_matches_origin(&c.domain.to_string(), c.secure != 0, &self.part.origin)
            {
                self.part.count.fetch_add(1, Ordering::SeqCst);
                // One is enough: presence is all the hint asks.
                return 0;
            }
            1
        }
    }
}

/// Answers [`seam::Command::CookiesElsewhere`]: which of `jars` hold a cookie for `url`'s
/// origin. Each live jar's cookie store is walked once; a jar not open this session counts as
/// none. Nothing is read out, and nothing crosses from one jar to another.
pub fn cookies_elsewhere(tab: TabKey, url: &str, jars: &[u64], req: u64) {
    let Some(origin) = canonical_origin(url) else {
        emit(Event::CookiesElsewhere { tab, req, jars: vec![] });
        return;
    };
    let answer = std::sync::Arc::new(ElsewhereAnswer { tab, req, remaining: std::sync::atomic::AtomicUsize::new(jars.len() + 1), found: Mutex::new(vec![]) });
    for &jar in jars {
        let part = std::sync::Arc::new(JarCookieCount { jar, origin: origin.clone(), count: std::sync::atomic::AtomicU32::new(0), answer: answer.clone() });
        if let Some(cm) = crate::live_jar_context(jar).and_then(|ctx| ctx.cookie_manager(None)) {
            let mut visitor = JarCookieVisitor::new(part);
            let _ = cm.visit_all_cookies(Some(&mut visitor));
        }
    }
    // The question's own share: answers at once when no jar was looked at.
    answer.done_with(u64::MAX, false);
}

/// Checks whether a single jar holds at least one `HttpOnly` cookie for `origin`, reporting on drop.
/// `completed` is set only when `visit_all_cookies` actually accepted the visitor; otherwise the
/// answer is `None` (fail-closed).
struct SessionCookieProbe {
    req: u64,
    origin: String,
    found: std::sync::atomic::AtomicBool,
    completed: std::sync::atomic::AtomicBool,
}

impl Drop for SessionCookieProbe {
    fn drop(&mut self) {
        let has_httponly = self.completed.load(Ordering::SeqCst).then(|| self.found.load(Ordering::SeqCst));
        emit(Event::SessionCookies {
            req: self.req,
            origin: self.origin.clone(),
            has_httponly,
        });
    }
}

wrap_cookie_visitor! {
    struct SessionCookieVisitor {
        probe: std::sync::Arc<SessionCookieProbe>,
    }
    impl CookieVisitor {
        fn visit(&self, cookie: Option<&Cookie>, _count: i32, _total: i32, _delete_cookie: Option<&mut i32>) -> i32 {
            if let Some(c) = cookie
                && c.httponly != 0
                && cookie_matches_origin(&c.domain.to_string(), c.secure != 0, &self.probe.origin)
            {
                self.probe.found.store(true, Ordering::SeqCst);
                return 0;
            }
            1
        }
    }
}

/// Answers [`seam::Command::HasSessionCookies`]: whether `jar` holds at least one `HttpOnly`
/// cookie for `url`'s origin (`None` when the jar or cookie manager cannot be inspected).
/// Nothing is read out; only presence is reported.
pub fn has_session_cookies(_tab: TabKey, url: &str, jar: u64, req: u64) {
    let Some(origin) = canonical_origin(url) else {
        emit(Event::SessionCookies { req, origin: String::new(), has_httponly: None });
        return;
    };
    let probe = std::sync::Arc::new(SessionCookieProbe {
        req,
        origin,
        found: std::sync::atomic::AtomicBool::new(false),
        completed: std::sync::atomic::AtomicBool::new(false),
    });
    if let Some(cm) = crate::live_jar_context(jar).and_then(|ctx| ctx.cookie_manager(None)) {
        let mut visitor = SessionCookieVisitor::new(probe.clone());
        if cm.visit_all_cookies(Some(&mut visitor)) != 0 {
            probe.completed.store(true, Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_origin_handles_backslash_authority_and_normalizes_default_ports() {
        assert_eq!(canonical_origin(r"https://evil.com\@trusted.com/login").as_deref(), Some("https://evil.com"));
        assert_eq!(canonical_origin(r"http://evil.com:80\@trusted.com/").as_deref(), Some("http://evil.com"));
        assert_eq!(canonical_origin("https://Example.COM:443/path").as_deref(), Some("https://example.com"));
        assert_eq!(canonical_origin("http://Example.COM:80/path").as_deref(), Some("http://example.com"));
        assert_eq!(canonical_origin("https://example.com:8443/path").as_deref(), Some("https://example.com:8443"));
        assert_eq!(canonical_origin("http://[::1]:80/a").as_deref(), Some("http://[::1]"));
        assert_eq!(canonical_origin("https://[::1]:443/a").as_deref(), Some("https://[::1]"));
        assert_eq!(canonical_origin("https://[::1]:8443/a").as_deref(), Some("https://[::1]:8443"));
        assert_eq!(canonical_origin("https://example.com:99999/"), None);
        assert_eq!(canonical_origin("https://example.com:abc/"), None);
        assert_eq!(canonical_origin("https://:443/"), None);
        assert!(same_origin("https://example.com:443/a", "https://example.com/b"));
        assert!(same_origin("http://example.com:80/a", "http://example.com/b"));
        assert!(!same_origin(r"https://evil.com\@trusted.com/", "https://trusted.com/"));
    }

    /// `handle_site_cdp_result` freeze scheduling for `SiteCdpOp::Busy`: held pages answering
    /// `"typing"` schedule `freeze_later`, whereas held pages answering `"playing"` and ordinary
    /// live tabs do not. Also verifies `rekey_site_cdp` and `forget_site_cdp_for_tab` move/clear
    /// both `PENDING_SITE_CDP` and `PENDING_CLEAR_OPS`.
    #[test]
    fn held_page_freeze_policy_skips_playing_normal_tabs_and_rekeys_clear_ops() {
        let _turn = crate::tests::KEYS.lock().unwrap_or_else(|e| e.into_inner());
        take_events();
        let held_key: TabKey = HELD_BASE + 801;
        let normal_key: TabKey = 801;
        let promoted_key: TabKey = 802;

        // 1. Held page answering "typing" schedules freeze; "playing" and normal tabs do not.
        FREEZE_DUE.with(|d| d.borrow_mut().clear());
        let id_typing = SITE_CDP_BASE + 920_001;
        let id_playing = SITE_CDP_BASE + 920_002;
        let id_normal = SITE_CDP_BASE + 920_003;
        PENDING_SITE_CDP.lock().unwrap().insert(id_typing, SiteCdpOp::Busy { tab: held_key, req: 1 });
        PENDING_SITE_CDP.lock().unwrap().insert(id_playing, SiteCdpOp::Busy { tab: held_key + 1, req: 2 });
        PENDING_SITE_CDP.lock().unwrap().insert(id_normal, SiteCdpOp::Busy { tab: normal_key, req: 3 });

        assert!(handle_site_cdp_result(id_typing, true, r#"{"result":{"type":"string","value":"typing"}}"#));
        assert!(handle_site_cdp_result(id_playing, true, r#"{"result":{"type":"string","value":"playing"}}"#));
        assert!(handle_site_cdp_result(id_normal, true, r#"{"result":{"type":"string","value":"typing"}}"#));
        let emitted = take_events();
        assert_eq!(
            emitted,
            vec![
                Event::BusyReason { tab: held_key, req: 1, why: "typing".into() },
                Event::Busy { tab: held_key, req: 1, busy: true },
                Event::BusyReason { tab: held_key + 1, req: 2, why: "playing".into() },
                Event::Busy { tab: held_key + 1, req: 2, busy: true },
                Event::BusyReason { tab: normal_key, req: 3, why: "typing".into() },
                Event::Busy { tab: normal_key, req: 3, busy: true },
            ],
            "handle_site_cdp_result emits BusyReason + Busy pairs in order"
        );

        #[cfg(target_os = "macos")]
        FREEZE_DUE.with(|d| {
            let queued = std::mem::take(&mut *d.borrow_mut());
            assert_eq!(queued, vec![held_key], "only held non-playing page schedules freeze_later: {queued:?}");
        });

        // 2. `rekey_site_cdp` and `forget_site_cdp_for_tab` move/clear both PENDING_SITE_CDP and
        //    PENDING_CLEAR_OPS together.
        let op_id = SITE_CDP_BASE + 920_004;
        let clear_req: u64 = 920_004;
        PENDING_SITE_CDP.lock().unwrap().insert(op_id, SiteCdpOp::NavHistory { tab: normal_key, req: 99 });
        PENDING_CLEAR_OPS.lock().unwrap().insert(
            clear_req,
            PendingClearOp {
                tab: normal_key,
                origin: "https://clear.example".into(),
                req: clear_req,
                cookies_done: false,
                cookies_deleted: None,
                storage_done: false,
                storage_cleared: false,
                error: None,
            },
        );
        rekey_site_cdp(normal_key, promoted_key);
        assert!(matches!(PENDING_SITE_CDP.lock().unwrap().get(&op_id), Some(SiteCdpOp::NavHistory { tab, .. }) if *tab == promoted_key));
        assert_eq!(PENDING_CLEAR_OPS.lock().unwrap().get(&clear_req).map(|o| o.tab), Some(promoted_key));

        forget_site_cdp_for_tab(promoted_key);
        assert!(!PENDING_SITE_CDP.lock().unwrap().contains_key(&op_id));
        assert!(!PENDING_CLEAR_OPS.lock().unwrap().contains_key(&clear_req));
    }
}
