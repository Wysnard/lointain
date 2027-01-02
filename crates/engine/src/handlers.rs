use super::*;

// ---- CEF handlers: the client, dialogs and permissions --------------------------------------

wrap_client! {
    pub(crate) struct LointainClient {
        key: SharedKey,
    }
    impl Client {
        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(LointainDisplay::new(self.key.clone()))
        }
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(LointainLifeSpan::new(self.key.clone()))
        }
        fn load_handler(&self) -> Option<LoadHandler> {
            Some(LointainLoad::new(self.key.clone()))
        }
        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(LointainKeys::new(self.key.clone()))
        }
        fn find_handler(&self) -> Option<FindHandler> {
            Some(LointainFind::new(self.key.clone()))
        }
        fn request_handler(&self) -> Option<RequestHandler> {
            Some(LointainRequests::new(self.key.clone()))
        }
        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(LointainFocus::new(self.key.clone()))
        }
        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(LointainDownloads::new(self.key.clone()))
        }
        fn dialog_handler(&self) -> Option<DialogHandler> {
            // Only the hidden extension manager page, a closed tab's kept page and an agent's page
            // out of view: pages on screen keep Chromium's own file picker.
            let k = self.key.get();
            if asks_nobody(k) { Some(HeldFileDialogs::new()) } else { (k == PageKey::Manager).then(LointainManagerDialogs::new) }
        }
        fn permission_handler(&self) -> Option<PermissionHandler> {
            // A page on screen keeps Chromium's own prompts.
            asks_nobody(self.key.get()).then(HeldPermissions::new)
        }
        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(LointainJsDialogs::new(self.key.clone()))
        }
        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            let k = self.key.get();
            if matches!(k, PageKey::Popover | PageKey::Popup | PageKey::Stray) {
                None
            } else {
                Some(LointainContextMenu::new(self.key.clone()))
            }
        }
    }
}

// JavaScript dialogs keep Chromium's own, with one exception. Chromium runs a page's
// `beforeunload` even when Lointain closes its tab or puts it to sleep (a forced close in a
// Chrome-style browser still asks), so its "Leave site?" came up after the tab was gone: over the
// window, for a page nobody could see, and Cancel left that page running with no tab (a ghost
// that kept its network, timers and sound until quit). The person already chose to close it:
// such a page is let go at once. A closed tab's page kept for its text (`hold_tab`) says nothing
// either: it is not on screen, so its own dialogs are dropped, and leaving by itself is refused,
// as the text it guards is what Undo, ⇧⌘T and the shelf bring back.
wrap_jsdialog_handler! {
    pub(crate) struct LointainJsDialogs {
        key: SharedKey,
    }
    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            _origin_url: Option<&CefString>,
            _dialog_type: JsdialogType,
            _message_text: Option<&CefString>,
            _default_prompt_text: Option<&CefString>,
            _callback: Option<&mut JsdialogCallback>,
            suppress_message: Option<&mut ::std::os::raw::c_int>,
        ) -> ::std::os::raw::c_int {
            if let Some(suppress) = suppress_message
                && asks_nobody(self.key.get())
            {
                *suppress = 1;
            }
            0
        }
        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _message_text: Option<&CefString>,
            _is_reload: ::std::os::raw::c_int,
            callback: Option<&mut JsdialogCallback>,
        ) -> ::std::os::raw::c_int {
            let key = self.key.get();
            let kept = has_tab(key);
            if !leaving_page(key, kept) && !key.is_held() {
                return 0;
            }
            let Some(cb) = callback else { return 0 };
            if kept {
                cb.cont(0, None);
                return 1;
            }
            if debug() {
                eprintln!("[unload] tab {key} is closed: its \"Leave site?\" answered Leave");
            }
            cb.cont(1, None);
            1
        }
    }
}

/// Whether whatever `key`'s page asks the person for is refused with nothing shown: a closed
/// tab's kept page, and a page an agent's run works in while it is out of view (an `alert()` would
/// otherwise jam the agent's tab, and a prompt would appear over whatever the person is doing).
fn asks_nobody(key: PageKey) -> bool {
    key.is_held() || key.is_silenced() || (is_run_tab(key) && out_of_view(key))
}

/// Whether a page's "Leave site?" is to be answered Leave without asking: its tab is an ordinary
/// one (not a preview, popup or other window of the app's own) whose page Lointain already let go.
fn leaving_page(key: PageKey, page_kept: bool) -> bool {
    let tabs_page = match key {
        PageKey::Tab(_) | PageKey::Closing | PageKey::Lingering(_) | PageKey::Held(_) => true,
        PageKey::Preview(_) | PageKey::Mirror | PageKey::Sweeper | PageKey::Manager | PageKey::Anchor | PageKey::Popover | PageKey::Stray | PageKey::Popup => false,
    };
    tabs_page && !page_kept
}

#[cfg(test)]
mod unload_tests {
    use lointain_core::HeldPage;
    use crate::tab_page as tab;
    use super::*;

    #[test]
    fn only_a_closed_tab_s_leave_site_is_answered_without_asking() {
        assert!(leaving_page(tab(7), false), "a closed tab's page is let go");
        assert!(!leaving_page(tab(7), true), "an open tab's page asks the person");
        assert!(leaving_page(PageKey::Held(HeldPage(1)), false), "a closed tab's kept page is let go without asking");
        assert!(!leaving_page(PageKey::Preview(1), false), "a preview window keeps Chromium's dialog");
        assert!(!leaving_page(PageKey::Popover, false), "the extension popup keeps Chromium's dialog");
        assert!(leaving_page(PageKey::Closing, false), "a closed tab's page is let go even while a new one has its number");
    }
}

// The hidden extension manager page's file dialogs (Chromium's "Load unpacked" asks for a
// folder): nobody could answer one there, so each gets the folder the person already picked in
// Lointain (`Host::ManagerFolder`), or is cancelled.
wrap_dialog_handler! {
    pub(crate) struct LointainManagerDialogs;
    impl DialogHandler {
        fn on_file_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _mode: FileDialogMode,
            _title: Option<&CefString>,
            _default_file_path: Option<&CefString>,
            _accept_filters: Option<&mut CefStringList>,
            _accept_extensions: Option<&mut CefStringList>,
            _accept_descriptions: Option<&mut CefStringList>,
            callback: Option<&mut FileDialogCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(cb) = callback else { return 0 };
            match crate::take_manager_folder() {
                Some(folder) => {
                    let mut list = CefStringList::new();
                    list.append(&folder.to_string_lossy());
                    cb.cont(Some(&mut list));
                }
                None => cb.cancel(),
            }
            1
        }
    }
}

// A closed tab's page kept for its text (`hold_tab`) is out of sight for minutes: whatever it
// asks the person for is refused at once, with nothing shown.
wrap_permission_handler! {
    pub(crate) struct HeldPermissions;
    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _requesting_origin: Option<&CefString>,
            _requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(cb) = callback else { return 0 };
            cb.cancel();
            1
        }
        fn on_show_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            _prompt_id: u64,
            _requesting_origin: Option<&CefString>,
            _requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(cb) = callback else { return 0 };
            // Not a "no" Chromium would remember for the site.
            cb.cont(PermissionRequestResult::DISMISS);
            1
        }
    }
}

wrap_dialog_handler! {
    pub(crate) struct HeldFileDialogs;
    impl DialogHandler {
        fn on_file_dialog(
            &self,
            _browser: Option<&mut Browser>,
            _mode: FileDialogMode,
            _title: Option<&CefString>,
            _default_file_path: Option<&CefString>,
            _accept_filters: Option<&mut CefStringList>,
            _accept_extensions: Option<&mut CefStringList>,
            _accept_descriptions: Option<&mut CefStringList>,
            callback: Option<&mut FileDialogCallback>,
        ) -> ::std::os::raw::c_int {
            let Some(cb) = callback else { return 0 };
            cb.cancel();
            1
        }
    }
}

thread_local! {
    /// Downloads refused to an agent's page, by id: they are never shown.
    static REFUSED_DOWNLOADS: RefCell<std::collections::HashSet<u32>> = RefCell::new(std::collections::HashSet::new());
}

// ---- Downloads and extension installs -------------------------------------------------------

/// Notes a download refused to `key`'s page and says so once.
fn refuse_download(key: PageKey, id: u32) {
    if REFUSED_DOWNLOADS.with(|d| d.borrow_mut().insert(id)) {
        if debug() {
            eprintln!("[download] refused id={id} of an agent's tab {key}");
        }
        emit(Event::DownloadRefused { tab: key });
    }
}

thread_local! {
    /// Running downloads' cancel handles, by Chromium's download id.
    static DOWNLOADS: RefCell<HashMap<u32, DownloadItemCallback>> = RefCell::new(HashMap::new());
    /// Downloads that are an extension being installed (see `is_extension_package`), by id.
    static EXTENSION_DOWNLOADS: RefCell<std::collections::HashSet<u32>> = RefCell::new(std::collections::HashSet::new());
}

/// Whether a download is an extension's package that Chrome installs itself (the Chrome Web
/// Store's "Add to Chrome", Edge Add-ons, a `.crx` link), not a file for the person: it never
/// goes to the Downloads folder or the sidebar's Downloads.
pub(crate) fn is_extension_package(url: &str, mime: &str, path: &str) -> bool {
    let url = url.to_ascii_lowercase();
    let address = url.split(['?', '#']).next().unwrap_or("");
    mime.eq_ignore_ascii_case("application/x-chrome-extension")
        || url.contains("/service/update2/crx")
        || url.contains("/extensionwebstorebase/")
        || address.ends_with(".crx")
        || path.to_ascii_lowercase().ends_with(".crx")
        || path.contains("Webstore Downloads")
}

thread_local! {
    /// Until when a window Chromium opens on its own is taken for the one its extension
    /// installer opens (see [`after_extension_install`]).
    static INSTALL_UI_UNTIL: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    /// Chrome's own tabbed windows opened for an install, kept hidden for good (see
    /// [`hide_install_window`]).
    static INSTALL_WINDOWS: RefCell<Vec<Browser>> = const { RefCell::new(Vec::new()) };
    /// A window for an install was asked for and is not in [`INSTALL_WINDOWS`] yet.
    static INSTALL_WINDOW_PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A page Chrome opens in a window of its own when it has nothing else to show: its New Tab
/// page, its apps page, or a blank page.
pub(crate) fn is_chrome_start_page(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.is_empty()
        || u == "about:blank"
        || ["chrome://newtab", "chrome://new-tab-page", "chrome-search://local-ntp", "chrome://apps"].iter().any(|p| u.starts_with(p))
}

/// After an extension's package is saved, Chrome installs it and then wants to show its "added
/// to Chrome" bubble in one of its own tabbed windows. Lointain's pages are not in one, so Chrome
/// would open a new window on its New Tab page for it: [`ensure_install_window`] gives it a blank
/// one first. For a while, that one, any Chrome opens and the hidden anchor window are kept out
/// of sight.
fn after_extension_install(browser: Option<&mut Browser>) {
    INSTALL_UI_UNTIL.with(|u| u.set(Some(std::time::Instant::now() + std::time::Duration::from_secs(60))));
    if let Some(b) = browser {
        ensure_install_window(b);
    }
    #[cfg(target_os = "macos")]
    for ms in [0, 50, 150, 400, 900, 1600, 2500, 4000, 6500, 10_000, 20_000, 30_000] {
        mac::on_main_after(ms, keep_anchor_hidden);
        mac::on_main_after(ms, keep_install_windows_hidden);
    }
}

/// Makes the hidden window Chrome shows its "added to Chrome" bubble in, in the profile `browser`
/// installs into, unless that profile has one. Left to itself Chrome opens one on its New Tab
/// page, which stays loaded, asks Google for its content, and makes Chromium log "Requested load
/// of chrome://newtab/ for incorrect profile type" when an extension goes through the open tabs
/// (Bitwarden does as it is installed).
fn ensure_install_window(browser: &mut Browser) {
    if HIDDEN.load(Ordering::SeqCst) || in_private(browser) || INSTALL_WINDOW_PENDING.with(|p| p.get()) {
        return;
    }
    let Some(ctx) = browser.host().and_then(|h| h.request_context()) else { return };
    let has_one = INSTALL_WINDOWS.with(|w| {
        w.borrow().iter().filter_map(|b| b.host()?.request_context()).any(|mut c| ctx.is_same(Some(&mut c)) != 0 || ctx.is_sharing_with(Some(&mut c)) != 0)
    });
    if has_one {
        return;
    }
    install_window_pending(true);
    if !crate::make_hidden_window(PageKey::Popup, Some(ctx)) {
        install_window_pending(false);
    }
}

/// Notes that a window for an install is on its way, or is here. Until then macOS is told to
/// keep the next window Chrome shows off the screen: shown even for a moment, it takes the keys
/// from the page and the browser blinks.
fn install_window_pending(pending: bool) {
    INSTALL_WINDOW_PENDING.with(|p| p.set(pending));
    #[cfg(target_os = "macos")]
    mac::expect_unshown(pending);
}

/// Hides a window opened for an extension install, by [`ensure_install_window`] or by Chromium
/// itself (see [`after_extension_install`]). It is never closed: Chrome's post-install bubble
/// still refers to it, and closing it under that bubble crashes Chromium. Hidden, it is also the
/// tabbed window Chrome finds next time, so it opens no other. True when it was one.
fn hide_install_window(browser: &mut Browser, url: &str) -> bool {
    let recent = INSTALL_UI_UNTIL.with(|u| u.get().is_some_and(|t| std::time::Instant::now() < t));
    if !recent || browser.is_popup() != 0 || !is_chrome_start_page(url) {
        return false;
    }
    let id = browser.identifier();
    install_window_pending(false);
    INSTALL_WINDOWS.with(|w| {
        let mut w = w.borrow_mut();
        if !w.iter().any(|b| b.identifier() == id) {
            w.push(browser.clone());
        }
    });
    if debug() {
        eprintln!("[extension] hid Chrome's post-install window id={id} url={url}");
    }
    #[cfg(target_os = "macos")]
    {
        keep_install_windows_hidden(std::ptr::null_mut());
        for ms in [0, 16, 50, 150, 400] {
            mac::on_main_after(ms, keep_install_windows_hidden);
        }
    }
    true
}

#[cfg(target_os = "macos")]
extern "C" fn keep_install_windows_hidden(_: *mut c_void) {
    let windows: Vec<_> = INSTALL_WINDOWS.with(|w| w.borrow().iter().filter_map(|b| b.host()).filter_map(|h| mac::window_of_view(h.window_handle())).collect());
    for ns in windows {
        mac::never_show(&ns);
        if ns.isVisible() || ns.alphaValue() > 0.0 {
            mac::set_visible(&ns, false);
        }
    }
}

fn item_is_extension(item: &DownloadItem, id: u32) -> bool {
    if EXTENSION_DOWNLOADS.with(|d| d.borrow().contains(&id)) {
        return true;
    }
    let found = is_extension_package(
        &CefString::from(&item.original_url()).to_string(),
        &CefString::from(&item.mime_type()).to_string(),
        &CefString::from(&item.full_path()).to_string(),
    ) || is_extension_package(&CefString::from(&item.url()).to_string(), "", "");
    if found {
        EXTENSION_DOWNLOADS.with(|d| d.borrow_mut().insert(id));
    }
    found
}

static DOWNLOAD_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Where downloads go from now on (config.toml `[downloads] folder`).
pub fn set_download_dir(dir: PathBuf) {
    *DOWNLOAD_DIR.lock().unwrap() = Some(dir);
}

/// Where downloads go: `LOINTAIN_DOWNLOADS` (test runs), the configured folder, else
/// `~/Downloads`; made if missing.
fn downloads_dir() -> PathBuf {
    let dir = std::env::var("LOINTAIN_DOWNLOADS")
        .map(PathBuf::from)
        .ok()
        .or_else(|| DOWNLOAD_DIR.lock().unwrap().clone())
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into())).join("Downloads"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// `name` in `dir`, or `name (1)`, `name (2)`… when a file already has it, as Safari and Chrome do.
pub fn unique_path(dir: &std::path::Path, name: &str) -> PathBuf {
    let name = name.replace(['/', ':'], "_");
    let name = if name.trim().is_empty() || name.starts_with('.') { format!("download{name}") } else { name };
    let first = dir.join(&name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    (1..10_000).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// Stops a running or paused download.
pub fn cancel_download(id: u32) {
    if let Some(cb) = DOWNLOADS.with(|d| d.borrow_mut().remove(&id)) {
        cb.cancel();
    }
}

/// Pauses a running download (keeps its callback so it can be resumed or canceled).
pub fn pause_download(id: u32) {
    let cb = DOWNLOADS.with(|d| d.borrow().get(&id).cloned());
    if let Some(cb) = cb {
        cb.pause();
    }
}

/// Resumes a paused download.
pub fn resume_download(id: u32) {
    let cb = DOWNLOADS.with(|d| d.borrow().get(&id).cloned());
    if let Some(cb) = cb {
        cb.resume();
    }
}

/// Maps `(is_private, scope_id, cef_download_id)` to a globally unique monotonic engine download
/// id so separate Chromium profiles (Personal jar 0, Work jar 1, Private sessions) can never
/// collide on bare `DownloadItem::id() == 1`.
fn engine_download_id(scope: (bool, u64), cef_id: u32) -> u32 {
    thread_local! {
        static MAP: RefCell<std::collections::HashMap<(bool, u64, u32), u32>> = RefCell::new(std::collections::HashMap::new());
    }
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    MAP.with(|m| {
        *m.borrow_mut()
            .entry((scope.0, scope.1, cef_id))
            .or_insert_with(|| NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    })
}

wrap_download_handler! {
    struct LointainDownloads {
        key: SharedKey,
    }
    impl DownloadHandler {
        fn can_download(&self, _browser: Option<&mut Browser>, _url: Option<&CefString>, _request_method: Option<&CefString>) -> i32 {
            let key = self.key.get();
            if saves_nothing(key) {
                // No item yet, so no id: the app hears of it from the event alone.
                emit(Event::DownloadRefused { tab: key });
                return 0;
            }
            1
        }
        fn on_before_download(&self, browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, suggested_name: Option<&CefString>, callback: Option<&mut BeforeDownloadCallback>) -> i32 {
            let (Some(item), Some(cb)) = (item, callback) else { return 0 };
            let mut browser = browser;
            let scope = browser.as_deref_mut().map(crate::settled_download_scope).unwrap_or((false, 0));
            let id = engine_download_id(scope, item.id());
            // An agent's page saves nothing: handled, with the callback never run, cancels it.
            // An extension's package too: a run installs nothing.
            if saves_nothing(self.key.get()) {
                refuse_download(self.key.get(), id);
                return 1;
            }
            if item_is_extension(item, id) {
                // Chrome's installer installs the package once it is saved. Saved out of sight,
                // not in Downloads, and never through Chrome's default handling: that hands the
                // finished `.crx` to macOS, which opens it in Google Chrome.
                let dir = std::env::temp_dir().join("lointain-extension-packages");
                let _ = std::fs::create_dir_all(&dir);
                let name = suggested_name.map(|n| n.to_string()).unwrap_or_default();
                let path = unique_path(&dir, if name.is_empty() { "extension.crx" } else { &name });
                cb.cont(Some(&CefString::from(path.to_string_lossy().as_ref())), 0);
                return 1;
            }
            if scope.0 {
                PRIVATE_DOWNLOADS.with(|d| d.borrow_mut().insert(id));
            }
            let name = suggested_name.map(|n| n.to_string()).unwrap_or_default();
            let path = unique_path(&downloads_dir(), &name);
            if debug() {
                eprintln!("[download] start id={id} cef_id={} tab={} private={} scope={} -> {}", item.id(), self.key.get(), scope.0, scope.1, path.display());
            }
            // Straight to the folder, no dialog: the sidebar shows it, not Chromium's bubble.
            cb.cont(Some(&CefString::from(path.to_string_lossy().as_ref())), 0);
            let _ = self.key;
            1
        }
        fn on_download_updated(&self, browser: Option<&mut Browser>, item: Option<&mut DownloadItem>, callback: Option<&mut DownloadItemCallback>) {
            let Some(item) = item else { return };
            let mut browser = browser;
            let scope = browser.as_deref_mut().map(crate::settled_download_scope).unwrap_or((false, 0));
            let id = engine_download_id(scope, item.id());
            // Refused, or about to be: it never reaches the Downloads list. One that was running
            // before its page became a run's is the person's and is left alone.
            let key = self.key.get();
            if REFUSED_DOWNLOADS.with(|d| d.borrow().contains(&id)) || (saves_nothing(key) && !DOWNLOADS.with(|d| d.borrow().contains_key(&id))) {
                if item.is_in_progress() != 0 {
                    refuse_download(key, id);
                    if let Some(cb) = callback {
                        cb.cancel();
                    }
                }
                return;
            }
            if item_is_extension(item, id) {
                if item.is_in_progress() == 0 {
                    EXTENSION_DOWNLOADS.with(|d| d.borrow_mut().remove(&id));
                }
                if item.is_complete() != 0 {
                    after_extension_install(browser);
                }
                return;
            }
            let state = if item.is_complete() != 0 {
                DownloadState::Done
            } else if item.is_canceled() != 0 {
                DownloadState::Canceled
            } else if item.is_interrupted() != 0 {
                DownloadState::Failed
            } else if item.is_paused() != 0 {
                DownloadState::Paused
            } else {
                DownloadState::Going
            };
            if matches!(state, DownloadState::Going | DownloadState::Paused) {
                if let Some(cb) = callback {
                    DOWNLOADS.with(|d| d.borrow_mut().insert(id, cb.clone()));
                }
                // The page it came from stays awake while it runs (see `ask_busy`).
                DOWNLOAD_TABS.lock().unwrap().insert(id, self.key.get());
            } else {
                DOWNLOADS.with(|d| d.borrow_mut().remove(&id));
                let tab = DOWNLOAD_TABS.lock().unwrap().remove(&id);
                if let Some(tab) = tab {
                    crate::let_lingering_page_go_later(tab);
                }
            }
            let path = CefString::from(&item.full_path()).to_string();
            let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| CefString::from(&item.suggested_file_name()).to_string());
            // A private page's download never tells the app where it came from: the file is the
            // person's, the address is not kept ("Retry" is not offered for it).
            let private = scope.0 || PRIVATE_DOWNLOADS.with(|d| d.borrow().contains(&id));
            let url = if private { String::new() } else { CefString::from(&item.original_url()).to_string() };
            crate::emit_download(scope, Download { id, tab: Some(self.key.get()), name, path, received: item.received_bytes(), total: item.total_bytes().max(0), speed: item.current_speed(), state, url, private });
            // Chrome opens its download bubble over the page as a download starts and ends; the
            // sidebar shows it instead. No setting turns the bubble off in this CEF, so it is
            // ordered out as it appears.
            #[cfg(target_os = "macos")]
            for ms in [0, 16, 40, 80, 150, 250, 400, 900, 1600, 2500, 4000, 6500] {
                mac::on_main_after(ms, hide_download_bubbles);
            }
        }
    }
}

extern "C" fn hide_download_bubbles(_: *mut c_void) {
    // Chrome hangs the bubble on whichever of its windows is active: a tab's, or the extension
    // popup panel's. Every window of the app is checked.
    #[cfg(target_os = "macos")]
    if mac::hide_download_bubbles() && debug() {
        eprintln!("[download] hid Chromium's bubble");
    }
}

pub(crate) fn debug() -> bool {
    std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty())
}

// ---- Tab display, popups and lifespan -------------------------------------------------------

wrap_display_handler! {
    struct LointainDisplay {
        key: SharedKey,
    }
    impl DisplayHandler {
        fn on_address_change(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, url: Option<&CefString>) {
            let key = self.key.get();
            if key == PageKey::Popover {
                if debug() && frame.map(|f| f.is_main() != 0).unwrap_or(false) {
                    eprintln!("[popover] url {}", url.map(|u| u.to_string()).unwrap_or_default());
                }
                return;
            }
            if key == PageKey::Popup {
                if frame.is_some_and(|f| f.is_main() != 0)
                    && let (Some(b), Some(u)) = (_browser, url)
                {
                    hide_install_window(b, &u.to_string());
                }
                return;
            }
            let main = frame.map(|f| f.is_main() != 0).unwrap_or(false);
            if key == PageKey::Anchor {
                if main && let (Some(b), Some(u)) = (_browser, url) {
                    handoff_shadow_tab(b, &u.to_string());
                }
                return;
            }
            if key == PageKey::Stray {
                if main && let (Some(b), Some(u)) = (_browser, url) {
                    adopt_stray(b, &u.to_string());
                }
                return;
            }
            if key.is_silenced() {
                return;
            }
            if main {
                let u = url.map(|u| u.to_string()).unwrap_or_default();
                mirror_url_to_shadow(key, &u);
                emit(Event::Url(key, u));
                if let Some(b) = _browser {
                    sync_tab_zoom(key, b);
                }
            }
        }
        fn on_cursor_change(&self, _browser: Option<&mut Browser>, cursor: OsCursor, _type: CursorType, _custom: Option<&CursorInfo>) -> ::std::os::raw::c_int {
            let key = self.key.get();
            #[cfg(target_os = "macos")]
            if !matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Stray | PageKey::Anchor) && !key.is_silenced() {
                mac::page_cursor(cursor.cast());
            }
            // Chromium still sets it itself whenever the page's window is key.
            0
        }
        fn on_title_change(&self, browser: Option<&mut Browser>, title: Option<&CefString>) {
            let key = self.key.get();
            if key.is_silenced() {
                return;
            }
            let title = title.map(|t| t.to_string()).unwrap_or_default();
            if key == PageKey::Popover {
                if debug() {
                    eprintln!("[popover] title {title}");
                }
                return;
            }
            if key == PageKey::Anchor {
                return;
            }
            if key == PageKey::Popup {
                // A popup's window says what it is and where it really is: "Sign in — github.com".
                if let Some(b) = browser {
                    let url = b.main_frame().map(|f| CefString::from(&f.url()).to_string()).unwrap_or_default();
                    let host = url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or("").to_string();
                    let line = match (title.is_empty() || title == host, host.is_empty()) {
                        (true, _) => host,
                        (false, true) => title.clone(),
                        (false, false) => format!("{title} — {host}"),
                    };
                    if let Some(w) = browser_view_get_for_browser(Some(b)).and_then(|v| v.window()) {
                        w.set_title(Some(&CefString::from(line.as_str())));
                    }
                }
                return;
            }
            if title.starts_with("BENCH:") && std::env::var_os("LOINTAIN_PERF").is_some() {
                eprintln!("perf: page {}", &title[6..]);
            }
            emit(Event::Title(key, title));
        }
        fn on_favicon_urlchange(&self, _browser: Option<&mut Browser>, icon_urls: Option<&mut CefStringList>) {
            let key = self.key.get();
            if matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Anchor) || key.is_silenced() {
                return;
            }
            if let Some(list) = icon_urls {
                if let Some(u) = list.clone().into_iter().next() {
                    if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
                        eprintln!("[favicon] url {u}");
                    }
                    emit(Event::Favicon(key, u.to_string()));
                }
            }
        }
        fn on_media_access_change(&self, _browser: Option<&mut Browser>, has_video_access: ::std::os::raw::c_int, has_audio_access: ::std::os::raw::c_int) {
            let key = self.key.get();
            // A page using the camera or the microphone (a call) is busy: kept for `ask_busy`.
            if matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Stray) || key.is_silenced() {
                return;
            }
            let using = has_video_access != 0 || has_audio_access != 0;
            if debug() {
                eprintln!("[media] tab={} camera={} microphone={}", key, has_video_access != 0, has_audio_access != 0);
            }
            page::update(key, |p| p.media_access = using);
            if using && key.is_held() {
                // A closed tab's page never holds the camera or the microphone: the app lets it go.
                emit(Event::BusyReason { tab: key, req: 0, why: "in a call".into() });
                emit(Event::Busy { tab: key, req: 0, busy: true });
            }
        }
        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, fullscreen: ::std::os::raw::c_int) {
            let key = self.key.get();
            if matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Anchor | PageKey::Stray | PageKey::Preview(_) | PageKey::Held(_)) || key.is_silenced() {
                return;
            }
            set_tab_html_fullscreen(key, fullscreen != 0);
        }
        fn on_auto_resize(&self, browser: Option<&mut Browser>, new_size: Option<&Size>) -> i32 {
            if self.key.get() != PageKey::Popover {
                return 0;
            }
            if let Some(sz) = new_size {
                popover::on_resized(browser.map(|b| b.identifier()), sz.width, sz.height);
            }
            1
        }
        fn on_console_message(
            &self,
            _browser: Option<&mut Browser>,
            level: LogSeverity,
            message: Option<&CefString>,
            source: Option<&CefString>,
            line: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            if debug() {
                let msg = message.map(|m| m.to_string()).unwrap_or_default();
                let src = source.map(|s| s.to_string()).unwrap_or_default();
                eprintln!("[console key={} {:?}] {src}:{line} {msg}", self.key.get(), level);
            }
            0
        }
        fn on_status_message(&self, _browser: Option<&mut Browser>, value: Option<&CefString>) {
            let key = self.key.get();
            if matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Stray | PageKey::Anchor | PageKey::Preview(_)) || key.is_silenced() {
                return;
            }
            let url = value.map(|v| v.to_string()).unwrap_or_default();
            let next = (!url.is_empty()).then(|| url.clone());
            let changed = page::update(key, |p| std::mem::replace(&mut p.link_status, next.clone()) != next);
            if changed != Some(true) {
                return;
            }
            #[cfg(target_os = "macos")]
            let pointer = if url.is_empty() { None } else { mac::pointer_in_parent_top_left() };
            #[cfg(not(target_os = "macos"))]
            let pointer = None;
            emit(Event::LinkStatus { tab: key, url, pointer });
        }
    }
}

fn map_disposition(d: WindowOpenDisposition) -> lointain_core::link_preview::NavigationDisposition {
    use lointain_core::link_preview::NavigationDisposition as N;
    if d == WindowOpenDisposition::CURRENT_TAB {
        N::CurrentTab
    } else if d == WindowOpenDisposition::NEW_FOREGROUND_TAB {
        N::NewForegroundTab
    } else if d == WindowOpenDisposition::NEW_BACKGROUND_TAB {
        N::NewBackgroundTab
    } else if d == WindowOpenDisposition::NEW_WINDOW {
        N::NewWindow
    } else if d == WindowOpenDisposition::NEW_POPUP {
        N::NewPopup
    } else {
        N::Other
    }
}

fn current_modifiers() -> lointain_core::link_preview::ClickModifiers {
    #[cfg(target_os = "macos")]
    return mac::current_modifiers();
    #[cfg(not(target_os = "macos"))]
    lointain_core::link_preview::ClickModifiers::default()
}

wrap_life_span_handler! {
    struct LointainLifeSpan {
        key: SharedKey,
    }
    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: i32,
            target_url: Option<&CefString>,
            target_frame_name: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: i32,
            popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            let key = self.key.get();
            if key.is_held() || key.is_silenced() {
                // A closed tab's page opens nothing.
                return 1;
            }
            let url = target_url.map(|u| u.to_string()).unwrap_or_default();
            // An agent's page opens tabs only: a popup or preview window of its own would appear
            // over whatever the person is doing, and could save files.
            if is_run_tab(key) {
                if !is_spa_placeholder_url(&url) {
                    let private = browser.is_some_and(in_private);
                    emit(Event::OpenTab { from: key, url, foreground: target_disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB, private });
                }
                return 1;
            }
            let frame_name = target_frame_name.map(|n| n.to_string()).unwrap_or_default();
            let unnamed_blank = frame_name.is_empty() || frame_name.eq_ignore_ascii_case("_blank");
            // SPAs (e.g. ticket and invoice portals) open an unnamed blank tab synchronously in a
            // click handler (`window.open("", "_blank")` or `window.open("about:blank", "_blank")`),
            // fetch a PDF with auth headers, and then navigate `w.location.href = blobUrl`.
            // Cancelling `about:blank` makes `window.open` return `null` and breaks that flow.
            // Let Chromium create the window under `PageKey::Stray` so `window.open` returns a real handle;
            // once the page navigates it off `about:blank`, `adopt_stray` opens it as a Lointain
            // tab and closes the temporary window. Named targets (e.g. form POSTs to `pay`) stay
            // untouched.
            if is_spa_placeholder_url(&url)
                && unnamed_blank
                && target_disposition != WindowOpenDisposition::NEW_POPUP
            {
                NEXT_POPUP_STRAY.with(|s| s.set(true));
                if let Some(c) = client {
                    *c = Some(LointainClient::new(SharedKey::new(PageKey::Stray)));
                }
                return 0;
            }
            // A real popup (window.open with a size: "Sign in with Google", payment and OAuth
            // windows) opens as its own small window and keeps `window.opener`, so it can report
            // back to the page and close itself. Links and plain window.open become tabs.
            if target_disposition == WindowOpenDisposition::NEW_POPUP {
                NEXT_POPUP_STRAY.with(|s| s.set(false));
                let size = popup_features.map(|f| {
                    let w = if f.width_set != 0 { f.width } else { 0 };
                    let h = if f.height_set != 0 { f.height } else { 0 };
                    (w, h)
                });
                NEXT_POPUP_SIZE.with(|s| s.set(size.unwrap_or((0, 0))));
                if let Some(c) = client {
                    // Its own client, so its title and closing never reach the tab that opened it.
                    *c = Some(LointainClient::new(SharedKey::new(PageKey::Popup)));
                }
                return 0;
            }
            // Inside a Link Preview or lightweight window, plain target=_blank web links navigate
            // inside the preview itself instead of spawning a surprise background tab.
            if key.is_preview()
                && target_disposition == WindowOpenDisposition::NEW_FOREGROUND_TAB
                && current_modifiers().is_plain()
                && lointain_core::link_preview::is_web_url(&url)
            {
                if let Some(f) = browser.and_then(|b| b.main_frame()) {
                    f.load_url(Some(&CefString::from(url.as_str())));
                }
                return 1;
            }
            let source_url = browser
                .as_deref()
                .and_then(|b| b.main_frame())
                .map(|f| CefString::from(&f.url()).to_string())
                .unwrap_or_default();
            let private = browser.is_some_and(in_private);
            if !key.is_preview() && !matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Stray) {
                let source_kind = if is_pinned_tab(key) {
                    lointain_core::link_preview::SourceTabKind::Pinned
                } else {
                    lointain_core::link_preview::SourceTabKind::Regular
                };
                let req = lointain_core::link_preview::LinkRequest {
                    source_kind,
                    source_url: &source_url,
                    target_url: &url,
                    disposition: map_disposition(target_disposition),
                    modifiers: current_modifiers(),
                    user_gesture: user_gesture != 0,
                    is_redirect: false,
                    is_link_transition: true,
                    is_get_or_head: true,
                    is_main_frame: true,
                    is_spa_placeholder: is_spa_placeholder_url(&url),
                    from_context_menu: false,
                };
                if lointain_core::link_preview::route_link(&req) == lointain_core::link_preview::LinkRoute::Preview {
                    emit(Event::LinkPreview { from: key, url, private });
                    return 1;
                }
            }
            let foreground = target_disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB;
            // Which side of the private line the asking page is on, from its own profile: the
            // app places the new tab by this, never by the space on screen.
            emit(Event::OpenTab { from: key, url, foreground, private });
            1
        }
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            let mut browser = browser;
            if let Some(b) = browser.as_deref_mut() {
                // Settle this browser's profile scope eagerly while its RequestContext is live so
                // an in-flight private download stays private even after `end_private()` runs.
                let _ = crate::settled_download_scope(b);
            }
            let key = self.key.get();
            if key == PageKey::Anchor {
                ANCHOR_PENDING.with(|p| p.set(false));
                if let Some(b) = browser {
                    let is_initial = ANCHOR_WIN.with(|a| a.borrow().is_none());
                    if is_initial {
                        #[cfg(target_os = "macos")]
                        let ns = b.host().and_then(|h| mac::window_of_view(h.window_handle()));
                        #[cfg(not(target_os = "macos"))]
                        let ns = None;
                        #[cfg(target_os = "macos")]
                        {
                            if let Some(n) = ns.as_ref() {
                                // Before Chrome first shows it: in a full-screen app it would
                                // open a black full-screen Space of its own.
                                mac::keep_out_of_full_screen(n);
                                mac::set_visible(n, false);
                            }
                            for ms in [0, 16, 50, 150, 400] {
                                mac::on_main_after(ms, keep_anchor_hidden);
                            }
                        }
                        if debug() {
                            #[cfg(target_os = "macos")]
                            eprintln!("[anchor] initial ready id={} ns_some={} vis={:?}", b.identifier(), ns.is_some(), ns.as_ref().map(|n| n.isVisible()));
                        }
                        ANCHOR_WIN.with(|a| *a.borrow_mut() = Some(AnchorWin { browser: b.clone(), ns }));
                    } else {
                        // Keep the anchor window hidden even when Chromium opens a new tab inside it.
                        #[cfg(target_os = "macos")]
                        for ms in [0, 16, 50, 150] {
                            mac::on_main_after(ms, keep_anchor_hidden);
                        }
                        if let Some(u) = b.main_frame().map(|f| CefString::from(&f.url()).to_string()) {
                            handoff_shadow_tab(b, &u);
                        }
                    }
                }
                return;
            }
            if key == PageKey::Popup
                && let Some(mut b) = browser.as_deref().cloned()
            {
                let url = b.main_frame().map(|f| CefString::from(&f.url()).to_string()).unwrap_or_default();
                if hide_install_window(&mut b, &url) {
                    return;
                }
            }
            // A private page's popup window (a sign-in) closes when private browsing ends.
            if key == PageKey::Popup
                && let Some(b) = browser.as_deref()
                && in_private(&mut b.clone())
            {
                PRIVATE_POPUPS.with(|p| p.borrow_mut().push(b.clone()));
            }
            if key == PageKey::Popover
                && let Some(b) = browser.as_deref()
            {
                popover::on_after_created(b.identifier());
                if let Some(h) = b.host() {
                    // Chrome sizes a popup to its page, from 25x25 to 800x600.
                    h.set_auto_resize_enabled(1, Some(&Size { width: 25, height: 25 }), Some(&Size { width: 800, height: 600 }));
                }
            }
            if !matches!(key, PageKey::Popup | PageKey::Popover | PageKey::Stray) && !key.is_silenced()
                && let Some(h) = browser.and_then(|b| b.host())
            {
                if page::existing(key, |p| p.muted) == Some(true) {
                    h.set_audio_muted(1);
                }
                subscribe_audio_events(&self.key, &h);
                crate::loading::watch(key, &h);
            }
        }
        fn on_before_close(&self, _browser: Option<&mut Browser>) {
            if let Some(id) = _browser.as_deref().map(|b| b.identifier()) {
                crate::forget_download_scope(id);
            }
            let key = self.key.get();
            if key == PageKey::Popup
                && let Some(id) = _browser.as_deref().map(|b| b.identifier())
            {
                INSTALL_WINDOWS.with(|w| w.borrow_mut().retain(|b| b.identifier() != id));
            }
            if key == PageKey::Popover {
                popover::on_browser_gone(_browser.as_deref().map(|b| b.identifier()));
                return;
            }
            if key == PageKey::Anchor {
                let closing_id = _browser.map(|b| b.identifier());
                let is_initial = ANCHOR_WIN.with(|a| a.borrow().as_ref().is_some_and(|w| Some(w.browser.identifier()) == closing_id));
                if is_initial {
                    ANCHOR_WIN.with(|a| *a.borrow_mut() = None);
                    ANCHOR_PENDING.with(|p| p.set(false));
                } else if let Some(sid) = closing_id {
                    ADOPTED_SHADOWS.with(|s| s.borrow_mut().remove(&sid));
                    let mut found = None;
                    page::each(|tab, p| {
                        if p.shadow.as_ref().is_some_and(|(id, _, _)| *id == sid) {
                            found = Some((tab, p.shadow.take()));
                        }
                    });
                    if let Some((lointain_key, _shadow)) = found {
                        if debug() {
                            eprintln!("[shadow] extension closed shadow id={sid} -> closing Lointain tab {lointain_key}");
                        }
                        close_tab(lointain_key);
                        emit(Event::Closed(lointain_key));
                    }
                }
                return;
            }
            on_page_before_close(key);
        }
    }
}

/// Per-page `on_before_close` cleanup and notification. Silenced pages (`Closing`, `Lingering`)
/// return immediately without touching another page's mute/audio/zoom state or emitting `Closed`.
pub(crate) fn on_page_before_close(key: PageKey) {
    if matches!(key, PageKey::Stray | PageKey::Popup) || key.is_silenced() {
        return;
    }
    clear_tab_audio(key, false);
    // The rest of the record stays for `close_tab`, which closes the shadow tab.
    let _observer = page::existing(key, |p| {
        p.muted = false;
        p.zoom = None;
        p.observer.take()
    });
    emit(Event::Closed(key));
}

wrap_request_handler! {
    struct LointainRequests {
        key: SharedKey,
    }
    impl RequestHandler {
        fn on_before_browse(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            user_gesture: ::std::os::raw::c_int,
            is_redirect: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            let key = self.key.get();
            if key.is_silenced() {
                return 1;
            }
            if key.is_preview() || matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Stray) {
                return 0;
            }
            let (Some(frame), Some(request)) = (frame, request) else { return 0 };
            let is_main = frame.is_main() != 0;
            if is_main && key.is_held() {
                // A closed tab's page is kept for what is typed in it: leaving by itself (a
                // timed sign-out, a redirect, a mail link) would lose that.
                return 1;
            }
            if !is_main || user_gesture == 0 || is_redirect != 0 {
                return 0;
            }
            let target_url = CefString::from(&request.url()).to_string();
            let method = CefString::from(&request.method()).to_string();
            let is_get_or_head = method.eq_ignore_ascii_case("GET") || method.eq_ignore_ascii_case("HEAD");
            let tt_raw: u32 = request.transition_type().get_raw() as u32;
            let source_type = tt_raw & (cef::sys::cef_transition_type_t::TT_SOURCE_MASK as u32);
            let is_redirect_flag = (tt_raw & (cef::sys::cef_transition_type_t::TT_IS_REDIRECT_MASK as u32)) != 0;
            let is_link_transition = source_type == (cef::sys::cef_transition_type_t::TT_LINK as u32) && !is_redirect_flag;
            let source_url = CefString::from(&frame.url()).to_string();
            let source_kind = if is_pinned_tab(key) {
                lointain_core::link_preview::SourceTabKind::Pinned
            } else {
                lointain_core::link_preview::SourceTabKind::Regular
            };
            let req = lointain_core::link_preview::LinkRequest {
                source_kind,
                source_url: &source_url,
                target_url: &target_url,
                disposition: lointain_core::link_preview::NavigationDisposition::CurrentTab,
                modifiers: current_modifiers(),
                user_gesture: true,
                is_redirect: false,
                is_link_transition,
                is_get_or_head,
                is_main_frame: true,
                is_spa_placeholder: is_spa_placeholder_url(&target_url),
                from_context_menu: false,
            };
            if lointain_core::link_preview::route_link(&req) == lointain_core::link_preview::LinkRoute::Preview {
                let private = browser.is_some_and(in_private);
                emit(Event::LinkPreview { from: key, url: target_url, private });
                return 1;
            }
            0
        }
        fn on_open_urlfrom_tab(
            &self,
            browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            target_url: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            user_gesture: ::std::os::raw::c_int,
        ) -> ::std::os::raw::c_int {
            let key = self.key.get();
            if key.is_silenced() {
                return 1;
            }
            if key.is_preview() || matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Stray) {
                return 0;
            }
            let Some(target) = target_url.map(|u| u.to_string()) else { return 0 };
            let is_main = frame.as_deref().map(|f| f.is_main() != 0).unwrap_or(true);
            let source_url = frame
                .map(|f| CefString::from(&f.url()).to_string())
                .or_else(|| browser.as_deref().and_then(|b| b.main_frame()).map(|f| CefString::from(&f.url()).to_string()))
                .unwrap_or_default();
            let source_kind = if is_pinned_tab(key) {
                lointain_core::link_preview::SourceTabKind::Pinned
            } else {
                lointain_core::link_preview::SourceTabKind::Regular
            };
            let req = lointain_core::link_preview::LinkRequest {
                source_kind,
                source_url: &source_url,
                target_url: &target,
                disposition: map_disposition(target_disposition),
                modifiers: current_modifiers(),
                user_gesture: user_gesture != 0,
                is_redirect: false,
                is_link_transition: true,
                is_get_or_head: true,
                is_main_frame: is_main,
                is_spa_placeholder: is_spa_placeholder_url(&target),
                from_context_menu: false,
            };
            if lointain_core::link_preview::route_link(&req) == lointain_core::link_preview::LinkRoute::Preview {
                let private = browser.is_some_and(in_private);
                emit(Event::LinkPreview { from: key, url: target, private });
                return 1;
            }
            0
        }
        fn on_render_process_terminated(&self, browser: Option<&mut Browser>, status: TerminationStatus, error_code: i32, error_string: Option<&CefString>) {
            let key = self.key.get();
            if key == PageKey::Popover {
                popover::on_browser_crashed(browser.map(|b| b.identifier()));
                return;
            }
            if matches!(key, PageKey::Popup | PageKey::Stray) || key.is_silenced() {
                return;
            }
            clear_tab_audio(key, true);
            emit(Event::Crashed(key));
            emit(Event::CrashedDetail {
                tab: key,
                status: termination_status_summary(status).to_string(),
                code: error_code,
                error: error_string.map(|s| s.to_string()).unwrap_or_default(),
            });
        }
    }
}

// ---- Loading, find, focus and keys ----------------------------------------------------------

wrap_load_handler! {
    struct LointainLoad {
        key: SharedKey,
    }
    impl LoadHandler {
        fn on_loading_state_change(&self, browser: Option<&mut Browser>, is_loading: i32, can_go_back: i32, can_go_forward: i32) {
            let key = self.key.get();
            // Chromium skips the address-change call for some pages (plain http after an
            // https-first try, certificate error pages): when a load ends, the main frame's
            // address is the truth.
            if key == PageKey::Stray {
                if let Some(b) = browser
                    && let Some(u) = b.main_frame().map(|f| CefString::from(&f.url()).to_string())
                {
                    adopt_stray(b, &u);
                }
                return;
            }
            if key == PageKey::Popover {
                let id = browser.as_deref().map(|b| b.identifier());
                if debug() {
                    let u = browser.and_then(|b| b.main_frame()).map(|f| CefString::from(&f.url()).to_string()).unwrap_or_default();
                    eprintln!("[popover] loading={} url={u}", is_loading != 0);
                }
                if is_loading == 0 {
                    popover::on_loaded(id);
                }
                return;
            }
            if key == PageKey::Anchor {
                if let Some(b) = browser
                    && let Some(u) = b.main_frame().map(|f| CefString::from(&f.url()).to_string())
                {
                    handoff_shadow_tab(b, &u);
                }
                return;
            }
            if key == PageKey::Popup || key.is_silenced() {
                return;
            }
            if is_loading == 0
                && let Some(b) = browser.as_deref()
            {
                if let Some(u) = b.main_frame().map(|f| CefString::from(&f.url()).to_string())
                    && !u.is_empty()
                    && !u.starts_with("chrome-error:")
                {
                    emit(Event::Url(key, u));
                }
                sync_tab_zoom(key, b);
            }
            if is_loading == 0
                && let Some(b) = browser
            {
                crate::loading::painted(key, b, "load-end");
            }
            emit(Event::Loading { tab: key, loading: is_loading != 0, back: can_go_back != 0, forward: can_go_forward != 0, secure: secure(key) });
        }
        fn on_load_start(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, _transition_type: TransitionType) {
            let key = self.key.get();
            if !matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Stray) && !key.is_silenced()
                && let Some(f) = frame.filter(|f| f.is_main() != 0)
            {
                clear_tab_audio(key, true);
                clear_load_error(key);
                crate::loading::arrived(key, &CefString::from(&f.url()).to_string());
            }
        }
        fn on_load_end(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, http_status_code: i32) {
            let key = self.key.get();
            if matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Anchor) || key.is_silenced() {
                return;
            }
            let main = frame.filter(|f| f.is_main() != 0);
            if http_status_code > 0 && main.is_some() {
                clear_load_error(key);
                emit(Event::Loaded(key));
                if let Some(f) = main {
                    for js in crate::site_scripts::scripts_for(&CefString::from(&f.url()).to_string(), HIDDEN.load(Ordering::SeqCst)) {
                        f.execute_java_script(Some(&CefString::from(js.as_str())), Some(&CefString::from("lointain://site-script")), 0);
                    }
                }
                if let Some(b) = _browser {
                    sync_tab_zoom(key, b);
                }
            }
        }
        fn on_load_error(&self, _browser: Option<&mut Browser>, frame: Option<&mut Frame>, error_code: Errorcode, error_text: Option<&CefString>, failed_url: Option<&CefString>) {
            let key = self.key.get();
            if matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Stray | PageKey::Anchor) || key.is_silenced() || !frame.map(|f| f.is_main() != 0).unwrap_or(false) {
                return;
            }
            let code = error_code.get_raw() as i32;
            let text = error_text.map(|s| s.to_string()).unwrap_or_default();
            if code == 0 || code == -3 {
                return;
            }
            let error = error_code_name(code, &text);
            if is_protected_security_error(code, &text) {
                record_load_error(key, error);
                return;
            }
            let url = failed_url.map(|u| u.to_string()).unwrap_or_default();
            emit(Event::LoadFailed(key, url.clone()));
            emit(Event::LoadFailedDetail { tab: key, url, code, error });
        }
    }
}

wrap_find_handler! {
    struct LointainFind {
        key: SharedKey,
    }
    impl FindHandler {
        fn on_find_result(
            &self,
            _browser: Option<&mut Browser>,
            _identifier: i32,
            count: i32,
            _selection_rect: Option<&Rect>,
            active_match_ordinal: i32,
            final_update: i32,
        ) {
            emit(Event::Found { tab: self.key.get(), count: count.max(0) as u32, active: active_match_ordinal.max(0) as u32, last: final_update != 0 });
        }
    }
}

wrap_focus_handler! {
    struct LointainFocus {
        key: SharedKey,
    }
    impl FocusHandler {
        fn on_got_focus(&self, browser: Option<&mut Browser>) {
            let key = self.key.get();
            if key == PageKey::Popover || key.is_silenced() {
                return;
            }
            if let Some(b) = browser {
                sync_tab_zoom(key, b);
            }
            emit(Event::PageFocused(key));
        }
    }
}

pub(crate) const CMD: u32 = 128;
pub(crate) const SHIFT: u32 = 2;
pub(crate) const CTRL: u32 = 4;
pub(crate) const ALT: u32 = 8;

/// The browser's own shortcut for a page key event (Windows key code, Chromium's modifier bits),
/// from the table [`set_page_keys`] gave.
pub fn shortcut_for(code: i32, mods: u32) -> Option<String> {
    let mods = mods & (CMD | SHIFT | CTRL | ALT);
    PAGE_KEYS.lock().unwrap().iter().find(|(c, m, _)| *c == code && *m == mods).map(|(_, _, id)| id.clone())
}

wrap_keyboard_handler! {
    struct LointainKeys {
        key: SharedKey,
    }
    impl KeyboardHandler {
        fn on_pre_key_event(&self, browser: Option<&mut Browser>, event: Option<&KeyEvent>, _os_event: OsKeyEvent<'_>, is_shortcut: Option<&mut i32>) -> i32 {
            let key = self.key.get();
            let Some(e) = event else { return 0 };
            if debug() {
                eprintln!("[key] page={} type={:?} code={:#x} mods={}", key, e.type_, e.windows_key_code, e.modifiers);
            }
            if e.type_ != KeyEventType::RAWKEYDOWN {
                return 0;
            }
            if key == PageKey::Popover {
                // Escape, ⌘W or the popup's own key closes the extension popup. Any other browser
                // key closes it too and then does its job (⌘T opens the bar, ⌘2 goes to a tab);
                // the rest are the popup's.
                if e.windows_key_code == 0x1B {
                    close_popover();
                    return 1;
                }
                return match shortcut_for(e.windows_key_code, e.modifiers).filter(|id| !page_first(id)) {
                    Some(id) => {
                        close_popover();
                        if id != "tab.close" && id != "extension.popup" {
                            emit(Event::Shortcut(id));
                        }
                        1
                    }
                    None => 0,
                };
            }
            if key == PageKey::Popup {
                // In a popup, ⌘W closes the popup; the browser's own keys stay with the browser.
                if shortcut_for(e.windows_key_code, e.modifiers).as_deref() == Some("tab.close") {
                    if let Some(h) = browser.and_then(|b| b.host()) {
                        h.close_browser(0);
                    }
                    return 1;
                }
                return 0;
            }
            // In a Link Preview or lightweight external window, Escape or ⌘W dismisses the
            // preview without closing the originating browser tab.
            if key.is_preview() {
                if (e.windows_key_code == 0x1B && (e.modifiers & (CMD | CTRL | ALT)) == 0)
                    || shortcut_for(e.windows_key_code, e.modifiers).as_deref() == Some("tab.close")
                {
                    emit(Event::LinkPreviewEscape { key });
                    return 1;
                }
                return 0;
            }
            // Plain Escape while the Back/Forward history popover is open above a focused CEF page
            // dismisses it instead of leaking to the web page.
            if e.windows_key_code == 0x1B && (e.modifiers & (CMD | CTRL | ALT)) == 0 && nav_history_open() {
                emit(Event::NavHistoryDismiss);
                return 1;
            }
            // Plain Escape while the zoom popover is open above/beside a focused CEF page
            // dismisses it instead of leaking to the web page.
            if e.windows_key_code == 0x1B && (e.modifiers & (CMD | CTRL | ALT)) == 0 && zoom_popover_open() {
                emit(Event::ZoomDismiss);
                return 1;
            }
            // Plain Escape while the floating sidebar peek card is visible above a focused CEF page
            // dismisses peek (or its nested sidebar overlay) instead of leaking to the web page.
            if e.windows_key_code == 0x1B && (e.modifiers & (CMD | CTRL | ALT)) == 0 && peek_card_visible() {
                emit(Event::Peek(PeekSignal::Escape));
                return 1;
            }
            // While the lightweight Ctrl+Tab switcher is armed or visible above a focused CEF page,
            // intercept navigation, commit, and cancel keys so they never leak to the web page.
            if switcher_active() {
                let no_cmd_alt = (e.modifiers & (CMD | ALT)) == 0;
                if e.windows_key_code == 0x1B && no_cmd_alt {
                    set_switcher_active(false);
                    emit(Event::SwitcherCancel);
                    return 1;
                }
                if e.windows_key_code == 0x0D && no_cmd_alt {
                    set_switcher_active(false);
                    emit(Event::SwitcherCommit);
                    return 1;
                }
                if matches!(e.windows_key_code, 0x25 | 0x26) && no_cmd_alt {
                    emit(Event::SwitcherStep { reverse: true });
                    return 1;
                }
                if matches!(e.windows_key_code, 0x27 | 0x28) && no_cmd_alt {
                    emit(Event::SwitcherStep { reverse: false });
                    return 1;
                }
                if e.windows_key_code == 0x09 && no_cmd_alt {
                    emit(Event::SwitcherStep { reverse: (e.modifiers & SHIFT) != 0 });
                    return 1;
                }
            }
            // Ctrl+Tab / Ctrl+Shift+Tab invokes the lightweight MRU tab switcher when bound to
            // tab.next / tab.prev (keeping Ctrl+Cmd+Down/Up as direct sidebar-order cycling).
            if e.windows_key_code == 0x09
                && (e.modifiers & CTRL) != 0
                && (e.modifiers & (CMD | ALT)) == 0
                && matches!(shortcut_for(e.windows_key_code, e.modifiers).as_deref(), Some("tab.next" | "tab.prev"))
            {
                set_switcher_active(true);
                emit(Event::SwitcherStep { reverse: (e.modifiers & SHIFT) != 0 });
                return 1;
            }
            match shortcut_for(e.windows_key_code, e.modifiers) {
                // A page-first key goes on to the page: `on_key_event` has it if the page leaves
                // it. Naming a ⌘ chord a shortcut keeps Chrome from running its own use of it
                // before the page (⇧⌘W closes the window). Not a ⌃ chord, which Chrome leaves
                // alone: it would cost the page the key's `keypress`.
                Some(s) if page_first(&s) => {
                    if let Some(flag) = is_shortcut.filter(|_| e.modifiers & CMD != 0) {
                        *flag = 1;
                    }
                    0
                }
                Some(s) => {
                    emit(Event::Shortcut(s));
                    1
                }
                None => 0,
            }
        }
        /// A key the page and its text field left unused. The page-first commands
        /// (`lointain_core::keys::PAGE_FIRST`) run here, never before the page. Chromium does not
        /// call this for a key the page used, a page no longer shown, or an input method's key.
        fn on_key_event(&self, _browser: Option<&mut Browser>, event: Option<&KeyEvent>, os_event: OsKeyEvent<'_>) -> i32 {
            let key = self.key.get();
            let Some(e) = event.filter(|e| e.type_ == KeyEventType::RAWKEYDOWN) else { return 0 };
            if matches!(key, PageKey::Popup | PageKey::Preview(_)) {
                return 0;
            }
            #[cfg(target_os = "macos")]
            let press = mac::key_press(os_event);
            #[cfg(not(target_os = "macos"))]
            let press: Option<KeyPress> = { let _ = os_event; None };
            let Some(press) = press else { return 0 };
            let by_chord = press.chord.and_then(|(code, mods)| shortcut_for(code, mods));
            let Some(id) = by_chord.or_else(|| shortcut_for(e.windows_key_code, e.modifiers)).filter(|id| page_first(id)) else { return 0 };
            if left_by_page(&id, e.focus_on_editable_field != 0, &press) {
                if key == PageKey::Popover {
                    close_popover();
                }
                emit(Event::Shortcut(id));
            }
            // Lointain's either way: Chromium's own use of the chord (⌘D bookmarks) never runs.
            1
        }
    }
}

// ---- Browser views, windows and DevTools messages -----------------------------------------------

wrap_browser_view_delegate! {
    pub(crate) struct LointainBrowserViewDelegate {
        key: PageKey,
    }
    impl ViewDelegate {
        fn on_theme_changed(&self, view: Option<&mut View>) {
            // On every theme change (a dark Mac, a dark page scheme) CEF swaps the view's
            // background for the theme's grey, and a page with no background of its own shows
            // through as black text on dark grey. Keep it white, as the web expects; pages that
            // support dark mode paint their own. While no site is there, `loading` says.
            if let Some(v) = view {
                v.set_background_color(crate::loading::ground(self.key));
            }
        }
    }
    impl BrowserViewDelegate {
        fn browser_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::CHROME
        }
        fn chrome_toolbar_type(&self, browser_view: Option<&mut BrowserView>) -> ChromeToolbarType {
            // A popup shows Chromium's own address bar, so a sign-in form says where it is.
            if self.key == PageKey::Popup || browser_view.and_then(|v| v.browser()).is_some_and(|b| b.is_popup() != 0) {
                return ChromeToolbarType::LOCATION;
            }
            match std::env::var("LOINTAIN_TOOLBAR").as_deref() {
                Ok("normal") => ChromeToolbarType::NORMAL,
                Ok("location") => ChromeToolbarType::LOCATION,
                _ => ChromeToolbarType::NONE,
            }
        }
        fn on_popup_browser_view_created(&self, _bv: Option<&mut BrowserView>, popup: Option<&mut BrowserView>, _is_devtools: i32) -> i32 {
            // Sign-in popups, DevTools and extension windows get their own framed window;
            // temporary `PageKey::Stray` placeholders (`about:blank`, `loading.html`) stay hidden off-screen
            // until `adopt_stray` opens their real target URL in a Lointain tab.
            let key = if NEXT_POPUP_STRAY.with(|s| s.replace(false)) { PageKey::Stray } else { PageKey::Popup };
            let mut wdel = LointainWindowDelegate::new(key, RefCell::new(popup.cloned()));
            window_create_top_level(Some(&mut wdel));
            1
        }
    }
}

wrap_window_delegate! {
    pub(crate) struct LointainWindowDelegate {
        key: PageKey,
        view: RefCell<Option<BrowserView>>,
    }
    impl ViewDelegate {}
    impl PanelDelegate {}
    impl WindowDelegate {
        fn on_window_created(&self, window: Option<&mut Window>) {
            let (Some(window), Some(view)) = (window, self.view.borrow().clone()) else { return };
            let mut v = View::from(&view);
            window.add_child_view(Some(&mut v));
            if !HIDDEN.load(Ordering::SeqCst) && self.key != PageKey::Stray {
                window.show();
            }
        }
        fn on_window_destroyed(&self, _window: Option<&mut Window>) {
            *self.view.borrow_mut() = None;
        }
        fn on_window_activation_changed(&self, _window: Option<&mut Window>, active: i32) {
            // The popup is a dropdown: clicking anywhere else closes it, as Chrome's does.
            if self.key == PageKey::Popover && active == 0 {
                #[cfg(target_os = "macos")]
                mac::on_main_after(0, popover::close_popover_soon);
            }
        }
        fn with_standard_window_buttons(&self, _window: Option<&mut Window>) -> i32 {
            // Popups get close, minimise and zoom buttons; tab windows have none.
            (self.key == PageKey::Popup) as i32
        }
        fn is_frameless(&self, _window: Option<&mut Window>) -> i32 {
            // Tab windows are frameless; popups (devtools, extension windows) get a frame.
            (self.key != PageKey::Popup) as i32
        }
        fn can_resize(&self, _window: Option<&mut Window>) -> i32 {
            // Only standalone popups (devtools, sign-in, extension windows) are user-resizable;
            // tab and popover child windows are sized by Lointain so macOS never puts native
            // resize borders over the split divider or lets a user drag a page out of its card.
            (self.key == PageKey::Popup) as i32
        }
        fn initial_bounds(&self, _window: Option<&mut Window>) -> Rect {
            if self.key == PageKey::Popup {
                let (w, h) = NEXT_POPUP_SIZE.with(|s| s.replace((0, 0)));
                let (w, h) = if w > 0 && h > 0 { (w.clamp(320, 1400), h.clamp(240, 1000)) } else { (900, 700) };
                // Centred over the browser window, as Chrome places a sign-in popup.
                #[cfg(target_os = "macos")]
                {
                    let (cx, cy) = parent().map(|p| { let f = p.frame(); ((f.origin.x + f.size.width / 2.0) as i32, (f.origin.y + f.size.height / 2.0) as i32) }).unwrap_or((w / 2 + 200, h / 2 + 200));
                    let screen_h = parent().and_then(|p| p.screen()).map(|s| s.frame().size.height as i32).unwrap_or(1000);
                    Rect { x: cx - w / 2, y: screen_h - cy - h / 2, width: w, height: h }
                }
                #[cfg(not(target_os = "macos"))]
                Rect { x: 0, y: 0, width: w, height: h }
            } else {
                Rect { x: -30000, y: 0, width: 800, height: 600 }
            }
        }
        fn window_runtime_style(&self) -> RuntimeStyle {
            RuntimeStyle::CHROME
        }
        fn can_close(&self, _window: Option<&mut Window>) -> i32 {
            let view = self.view.borrow();
            match view.as_ref().and_then(|v| v.browser()).and_then(|b| b.host()) {
                Some(h) => h.try_close_browser(),
                None => 1,
            }
        }
    }
}

// Its key is shared with the page, whose key may change (a preview kept, a close undone).
wrap_dev_tools_message_observer! {
    pub(crate) struct LointainDevToolsObserver {
        key: SharedKey,
    }
    impl DevToolsMessageObserver {
        fn on_dev_tools_method_result(&self, _browser: Option<&mut Browser>, message_id: i32, success: i32, result: Option<&[u8]>) {
            let key = self.key.get();
            if key.is_silenced() {
                return;
            }
            let text = result.map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_else(|| "{}".into());
            if handle_site_cdp_result(message_id, success != 0, &text) || message_id >= SITE_CDP_BASE {
                return;
            }
            emit(Event::CdpResult { id: message_id as u64, tab: key, ok: success != 0, result: text });
        }
        fn on_dev_tools_event(&self, browser: Option<&mut Browser>, method: Option<&CefString>, params: Option<&[u8]>) {
            let key = self.key.get();
            if key.is_silenced() {
                return;
            }
            let Some(m) = method.map(|s| s.to_string()) else { return };
            if let Some(b) = browser
                && crate::loading::on_dev_tools_event(key, &m, params.unwrap_or_default())
            {
                crate::loading::painted(key, b, "first-paint");
            }
            if !m.starts_with("Media.") && !m.starts_with("WebAudio.") {
                return;
            }
            let text = params.map(|b| String::from_utf8_lossy(b)).unwrap_or_default();
            if let Some(playing) = on_audio_cdp_event(key, &m, &text) {
                emit(Event::Audio { tab: key, playing });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{engine_download_id, is_extension_package};

    #[test]
    fn engine_download_id_separates_profiles_with_same_cef_id() {
        let personal = engine_download_id((false, 0), 1);
        let work = engine_download_id((false, 1), 1);
        let priv1 = engine_download_id((true, 1), 1);
        let priv2 = engine_download_id((true, 2), 1);
        assert_ne!(personal, work);
        assert_ne!(personal, priv1);
        assert_ne!(work, priv1);
        assert_ne!(priv1, priv2);
        // Same scope + cef_id stays stable across on_before_download and on_download_updated.
        assert_eq!(engine_download_id((false, 0), 1), personal);
        assert_eq!(engine_download_id((false, 1), 1), work);
        assert_eq!(engine_download_id((true, 1), 1), priv1);
    }

    #[test]
    fn extension_packages_are_not_downloads() {
        let store = "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=158&x=id%3Dabc%26installsource%3Dondemand";
        assert!(is_extension_package(store, "", ""));
        assert!(is_extension_package("https://edge.microsoft.com/extensionwebstorebase/v1/crx?x=id", "", ""));
        assert!(is_extension_package("https://example.com/tool.CRX?v=2", "", ""));
        assert!(is_extension_package("https://example.com/get", "application/x-chrome-extension", ""));
        assert!(is_extension_package("https://example.com/get", "", "/Users/me/Downloads/Webstore Downloads/abc_1.crx"));
        assert!(!is_extension_package("https://example.com/report.pdf", "application/pdf", "/Users/me/Downloads/report.pdf"));
        assert!(!is_extension_package("https://example.com/crx-notes.zip?f=a.crx", "application/zip", ""));
    }

    #[test]
    fn chrome_start_pages_are_what_its_post_install_window_shows() {
        use super::is_chrome_start_page;
        for u in ["", "about:blank", "chrome://newtab/", "chrome://new-tab-page/", "chrome://apps/", "CHROME://NEWTAB"] {
            assert!(is_chrome_start_page(u), "{u}");
        }
        for u in ["https://accounts.google.com/", "chrome-extension://abc/welcome.html", "chrome://extensions/"] {
            assert!(!is_chrome_start_page(u), "{u}");
        }
    }

    #[test]
    fn unique_path_sanitizes_and_numbers_collisions() {
        use super::unique_path;
        let dir = std::env::temp_dir().join(format!("lointain-unique-path-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Clean path when free.
        let p0 = unique_path(&dir, "report.pdf");
        assert_eq!(p0, dir.join("report.pdf"));
        std::fs::write(&p0, b"0").unwrap();

        // Collision increments (1), (2) while preserving extension.
        let p1 = unique_path(&dir, "report.pdf");
        assert_eq!(p1, dir.join("report (1).pdf"));
        std::fs::write(&p1, b"1").unwrap();
        assert_eq!(unique_path(&dir, "report.pdf"), dir.join("report (2).pdf"));

        // Extensionless file collisions append (1).
        let bare = dir.join("README");
        std::fs::write(&bare, b"x").unwrap();
        assert_eq!(unique_path(&dir, "README"), dir.join("README (1)"));

        // Path separators and colons are neutralized; leading-dot and blank names get a prefix.
        assert_eq!(unique_path(&dir, "../evil:file/name.txt"), dir.join("download.._evil_file_name.txt"));
        assert_eq!(unique_path(&dir, ".env"), dir.join("download.env"));
        assert_eq!(unique_path(&dir, "   "), dir.join("download   "));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
