//! What the page asks its browser: which address it is at, the document title, per-entry scroll
//! position restoration across Back/Forward and reloads, and the look picked last time.

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = "
const STORE_KEY = 'lointain-docs-scroll';
function readStore() {
  try {
    const raw = sessionStorage.getItem(STORE_KEY);
    return raw ? new Map(JSON.parse(raw)) : new Map();
  } catch { return new Map(); }
}
function writeStore(map) {
  try {
    const entries = [...map.entries()].slice(-64);
    sessionStorage.setItem(STORE_KEY, JSON.stringify(entries));
  } catch {}
}
const savedScroll = readStore();
function urlKey(href) {
  try {
    const u = new URL(href || location.href, location.href);
    return u.pathname + u.search + u.hash;
  } catch {
    return location.pathname + location.search + location.hash;
  }
}
let activeKey = urlKey(location.href);
let restoring = false;
let saveTimer = 0;
function persistScroll(key, y) {
  savedScroll.set(key, Math.round(y));
  if (!saveTimer) {
    saveTimer = setTimeout(() => { saveTimer = 0; writeStore(savedScroll); }, 120);
  }
}
addEventListener('popstate', () => { restoring = true; }, true);
addEventListener('scroll', () => {
  if (!restoring) persistScroll(activeKey, window.scrollY);
}, { passive: true });
addEventListener('pagehide', () => {
  if (!restoring) {
    savedScroll.set(activeKey, Math.round(window.scrollY));
    writeStore(savedScroll);
  }
});
addEventListener('hashchange', () => {
  activeKey = urlKey(location.href);
});
export function path() { return location.pathname; }
export function read_night() { try { return localStorage.getItem('look') === 'night'; } catch { return false; } }
export function write_night(on) {
  try {
    localStorage.setItem('look', on ? 'night' : 'air');
    document.documentElement.classList.toggle('night', Boolean(on));
  } catch {}
}
export function set_title(title) { document.title = title; }
export function save_scroll() {
  activeKey = urlKey(location.href);
  savedScroll.set(activeKey, Math.round(window.scrollY));
  writeStore(savedScroll);
}
export function scroll_top_for(dest) {
  restoring = true;
  activeKey = urlKey(dest || location.href);
  window.scrollTo(0, 0);
  requestAnimationFrame(() => { restoring = false; });
}
export function scroll_top() {
  scroll_top_for('');
}
export function restore_scroll(url) {
  const href = (url && url.includes('#')) ? url : location.href;
  const key = urlKey(href);
  activeKey = key;
  const hash = (() => { try { return new URL(href, location.href).hash.slice(1); } catch { return ''; } })();
  const targetY = savedScroll.has(key) ? savedScroll.get(key) : null;
  restoring = true;
  let tries = 0;
  const apply = () => {
    tries++;
    if (targetY !== null) {
      const maxScroll = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
      if (maxScroll + 4 < targetY && tries < 8) {
        requestAnimationFrame(apply);
        return;
      }
      window.scrollTo(0, targetY);
      requestAnimationFrame(() => { restoring = false; });
      return;
    }
    if (hash) {
      const el = document.getElementById(hash) || document.querySelector(`[data-rune-a11y] [id='${CSS.escape(hash)}']`);
      if (el) {
        const y = el.getBoundingClientRect().top + window.scrollY - 80;
        window.scrollTo(0, Math.max(0, Math.round(y)));
        requestAnimationFrame(() => { restoring = false; });
        return;
      }
      if (tries < 6) {
        requestAnimationFrame(apply);
        return;
      }
    }
    window.scrollTo(0, 0);
    requestAnimationFrame(() => { restoring = false; });
  };
  // Wait for Rune to paint the new page height before scrolling back to the saved position or fragment.
  requestAnimationFrame(() => requestAnimationFrame(apply));
}
")]
extern "C" {
    pub fn path() -> String;
    pub fn read_night() -> bool;
    pub fn write_night(on: bool);
    pub fn set_title(title: &str);
    pub fn save_scroll();
    pub fn scroll_top();
    pub fn scroll_top_for(dest: &str);
    pub fn restore_scroll(url: &str);
}

#[cfg(target_arch = "wasm32")]
pub fn is_static_export() -> bool {
    false
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::sync::atomic::{AtomicBool, Ordering};
    static STATIC_EXPORT: AtomicBool = AtomicBool::new(false);

    pub fn set_static_export(on: bool) {
        STATIC_EXPORT.store(on, Ordering::Relaxed);
    }
    pub fn is_static_export() -> bool {
        STATIC_EXPORT.load(Ordering::Relaxed)
    }
    pub fn path() -> String {
        String::new()
    }
    pub fn read_night() -> bool {
        false
    }
    pub fn write_night(_: bool) {}
    pub fn set_title(_: &str) {}
    pub fn save_scroll() {}
    pub fn scroll_top() {}
    pub fn scroll_top_for(_: &str) {}
    pub fn restore_scroll(_: &str) {}
}
#[cfg(not(target_arch = "wasm32"))]
pub use native::{is_static_export, path, read_night, restore_scroll, save_scroll, scroll_top, scroll_top_for, set_static_export, set_title, write_night};
