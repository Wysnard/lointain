//! Chromium's helper processes (renderer, GPU, utility). The bundle copies this binary into
//! `Lointain Helper (*).app`; it loads the framework and runs the process it is asked to.
//!
//! In renderers it does one more thing: the extension popup panel (engine `open_popover`) is a
//! page of its own, so its "current window" is itself. Before the popup's scripts run, its
//! `chrome.tabs.query({active, currentWindow})` and `chrome.windows.getCurrent()` are pointed at
//! the page's window, as they are in Chrome's own popup.
#![cfg_attr(not(target_os = "macos"), allow(unused, dead_code))]

use std::cell::RefCell;
use std::collections::HashMap;

use cef::{args::Args, *};

thread_local! {
    /// Popup panels in this renderer, by browser id: the page window's bounds.
    static TARGETS: RefCell<HashMap<i32, String>> = RefCell::new(HashMap::new());
}

/// Runs before the popup's own scripts. `B` is the page window's [left, top, width, height], or
/// empty when the popup opened with no page on screen (Settings, History, a Space with no tab).
const SHIM: &str = r#"(() => {
  const B = __BOUNDS__;
  // Chrome adds `chrome` just after this context is made, and before the popup's first script
  // runs; a DOM observer's callback runs in that gap (the parser checks microtasks first).
  const install = () => {
    const c = globalThis.chrome;
    if (!c || !c.tabs || !c.windows) return false;
    if (c.__lointain) return true;
    Object.defineProperty(c, "__lointain", { value: true });
    const near = (a, b) => Math.abs(a - b) <= 2;
    let found = null;
    const target = () => found || (found = c.windows.getAll({}).then(ws => {
      const w = ws.find(w => near(w.left, B[0]) && near(w.top, B[1]) && near(w.width, B[2]) && near(w.height, B[3]));
      return w ? w.id : null;
    }).catch(() => null));
    const wrap = (fn, cb) => { const p = fn(); if (typeof cb === "function") { p.then(r => cb(r), () => cb(undefined)); return; } return p; };
    const query = c.tabs.query.bind(c.tabs);
    // The popup's own window, asked with the unpatched call (patched below to answer the page's).
    const ownWindow = c.windows.getCurrent.bind(c.windows);
    let own = null;
    const self = () => own || (own = ownWindow({}).then(w => w.id).catch(() => null));
    c.tabs.query = function (info, cb) {
      return wrap(() => Promise.all([target(), self()]).then(([id, me]) => {
        const q = Object.assign({}, info || {});
        // Each Lointain tab is its own Chromium window, so "the active tab" with no window named
        // would be one per tab: the page under the popup is the one meant, as in one Chrome window.
        const here = q.currentWindow === true || q.lastFocusedWindow === true || q.windowId === c.windows.WINDOW_ID_CURRENT || (q.active === true && q.windowId === undefined);
        // No page on screen: the current tab is a blank one (the popup's own, unnamed), as over
        // Chrome's new tab page. Never a page that happens to be loaded out of sight.
        if (B.length === 0 && here) {
          if (me === null || q.url !== undefined || q.title !== undefined) return [];
          return query({ windowId: me }).then(ts => ts.slice(0, 1).map(t => Object.assign({}, t, { url: "about:blank", title: "", active: true, pendingUrl: undefined, favIconUrl: undefined })));
        }
        if (id !== null && here) {
          delete q.currentWindow; delete q.lastFocusedWindow; q.windowId = id;
        }
        // A popup is not a tab: its own page never shows up in a list of tabs.
        return query(q).then(tabs => tabs.filter(t => me === null || t.windowId !== me));
      }), cb);
    };
    const get = c.windows.get.bind(c.windows);
    const current = c.windows.getCurrent.bind(c.windows);
    const here = function (opts, cb) {
      if (typeof opts === "function") { cb = opts; opts = {}; }
      return wrap(() => target().then(id => id !== null ? get(id, opts || {}) : current(opts || {})), cb);
    };
    c.windows.getCurrent = here;
    c.windows.getLastFocused = here;
    // A real popup is not a tab, and chrome.extension.getViews({ type: "popup" }) includes it
    // (Bitwarden checks this on boot to size its popup body to 480px instead of collapsing to 48px).
    if (c.tabs.getCurrent) c.tabs.getCurrent = function (cb) { return wrap(() => Promise.resolve(undefined), cb); };
    if (c.extension && c.extension.getViews) {
      const getViews = c.extension.getViews.bind(c.extension);
      c.extension.getViews = function (opts) {
        const list = getViews(opts) || [];
        if ((!opts || !opts.type || opts.type === "popup") && !list.includes(window)) list.push(window);
        return list;
      };
    }
    return true;
  };
  if (install()) return;
  queueMicrotask(install);
  const mo = new MutationObserver(() => { if (install()) mo.disconnect(); });
  mo.observe(document, { childList: true, subtree: true });
})();"#;

wrap_app! {
    struct HelperApp;
    impl App {
        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(Renderer::new())
        }
    }
}

wrap_render_process_handler! {
    struct Renderer;
    impl RenderProcessHandler {
        fn on_browser_created(&self, browser: Option<&mut Browser>, extra_info: Option<&mut DictionaryValue>) {
            let (Some(b), Some(d)) = (browser, extra_info) else {
                if debug() { eprintln!("[helper] browser created without extra info"); }
                return;
            };
            if debug() { eprintln!("[helper] browser created id={} has_target={}", b.identifier(), d.has_key(Some(&CefString::from("lointain_target")))); }
            let key = CefString::from("lointain_target");
            if d.has_key(Some(&key)) == 0 {
                return;
            }
            let bounds = CefString::from(&d.string(Some(&key))).to_string();
            // Only numbers go into the script.
            if bounds.chars().all(|c| c.is_ascii_digit() || "[],-".contains(c)) {
                TARGETS.with(|t| t.borrow_mut().insert(b.identifier(), bounds));
            }
        }
        fn on_browser_destroyed(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser {
                TARGETS.with(|t| t.borrow_mut().remove(&b.identifier()));
            }
        }
        fn on_context_created(&self, browser: Option<&mut Browser>, frame: Option<&mut Frame>, context: Option<&mut V8Context>) {
            let (Some(b), Some(f), Some(ctx)) = (browser, frame, context) else { return };
            if debug() { eprintln!("[helper] context id={} main={} url={}", b.identifier(), f.is_main(), CefString::from(&f.url())); }
            let Some(bounds) = TARGETS.with(|t| t.borrow().get(&b.identifier()).cloned()) else { return };
            if f.is_main() == 0 || !CefString::from(&f.url()).to_string().starts_with("chrome-extension://") {
                return;
            }
            let js = SHIM.replace("__BOUNDS__", &bounds);
            let mut ret = None;
            let mut exc = None;
            ctx.enter();
            let ok = ctx.eval(Some(&CefString::from(js.as_str())), Some(&CefString::from("lointain://popup")), 0, Some(&mut ret), Some(&mut exc));
            ctx.exit();
            if debug() { eprintln!("[helper] shim ok={ok} exc={:?}", exc.map(|e| CefString::from(&e.message()).to_string())); }
        }
    }
}

fn debug() -> bool {
    std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty())
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    let args = Args::new();
    // Renderers run sandboxed, as in Chrome: the helper enters the sandbox before anything else.
    let _sandbox = {
        let mut sandbox = cef::sandbox::Sandbox::new();
        sandbox.initialize(args.as_main_args());
        sandbox
    };
    let loader = library_loader::LibraryLoader::new(&std::env::current_exe().expect("exe"), true);
    assert!(loader.load());
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let mut app = HelperApp::new();
    execute_process(Some(args.as_main_args()), Some(&mut app), std::ptr::null_mut());
}
