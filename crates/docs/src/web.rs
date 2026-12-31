//! What the page asks its browser: which address it is at, the document title, per-entry scroll
//! position restoration across Back/Forward and reloads, and the look picked last time.

#[cfg(target_arch = "wasm32")]
use lointain_core::config::Appearance;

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
function stored(name) { try { return localStorage.getItem(name) ?? ''; } catch { return ''; } }
export function stored_look() { return stored('look'); }
export function stored_scheme() { return stored('scheme'); }
export function stored_colour() { return stored('colour'); }
export function store_look(look, scheme, colour, tint) {
  try {
    for (const [name, value] of Object.entries({ look, scheme, colour, tint })) localStorage.setItem(name, value);
  } catch {}
  // What is drawn by the page itself, not by Rune (index.html).
  window.wearLook?.(look, scheme, tint);
}
export function scroll_y() { return window.scrollY || 0; }
export function set_title(title) { document.title = title; }
export function save_scroll() {
  activeKey = urlKey(location.href);
  savedScroll.set(activeKey, Math.round(window.scrollY));
  writeStore(savedScroll);
}
export function scroll_top_for(dest) {
  restoring = true;
  if (!dest && location.hash) {
    history.replaceState(null, '', location.pathname + location.search);
  }
  activeKey = urlKey(dest || location.href);
  window.scrollTo(0, 0);
  requestAnimationFrame(() => { restoring = false; });
}
export function scroll_top() {
  scroll_top_for('');
}
export function scroll_top_smooth() {
  restoring = true;
  if (location.hash) {
    history.replaceState(null, '', location.pathname + location.search);
  }
  activeKey = urlKey(location.href);
  const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
  window.scrollTo({ top: 0, behavior: reduced ? 'auto' : 'smooth' });
  setTimeout(() => { restoring = false; }, reduced ? 50 : 600);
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
        const y = el.getBoundingClientRect().top + window.scrollY - 84;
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
    fn stored_look() -> String;
    fn stored_scheme() -> String;
    fn stored_colour() -> String;
    fn store_look(look: &str, scheme: &str, colour: &str, tint: &str);
    pub fn scroll_y() -> f32;
    pub fn set_title(title: &str);
    pub fn save_scroll();
    pub fn scroll_top();
    pub fn scroll_top_smooth();
    pub fn scroll_top_for(dest: &str);
    pub fn restore_scroll(url: &str);
}

#[cfg(target_arch = "wasm32")]
pub fn is_static_export() -> bool {
    false
}

/// Private Night was picked last time.
#[cfg(target_arch = "wasm32")]
pub fn read_night() -> bool {
    stored_look() == "night"
}

/// The mode picked last time: the system's, until one is.
#[cfg(target_arch = "wasm32")]
pub fn read_scheme() -> Appearance {
    match stored_scheme().as_str() {
        "light" => Appearance::Light,
        "dark" => Appearance::Dark,
        _ => Appearance::System,
    }
}

/// The colour picked last time. `Picked::new` takes a grey for what is none.
#[cfg(target_arch = "wasm32")]
pub fn read_colour() -> String {
    stored_colour()
}

/// Keeps the look for the next visit. A grey page has no tint: it is what the HTML is drawn in.
#[cfg(target_arch = "wasm32")]
pub fn write_look(night: bool, scheme: Appearance, colour: &str) {
    let tint = if colour == lointain_core::theme::DEFAULT_SPACE_COLOR { String::new() } else { crate::tint(colour) };
    store_look(if night { "night" } else { "air" }, scheme.id(), colour, &tint);
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use lointain_core::config::Appearance;
    use lointain_core::derive::Mode;
    use std::sync::RwLock;
    static STATIC_EXPORT: RwLock<Option<Mode>> = RwLock::new(None);

    fn exported() -> Option<Mode> {
        *STATIC_EXPORT.read().unwrap()
    }
    /// Every page opened from here on is for the HTML, in this look.
    pub fn set_static_export(look: Option<Mode>) {
        *STATIC_EXPORT.write().unwrap() = look;
    }
    pub fn is_static_export() -> bool {
        exported().is_some()
    }
    pub fn path() -> String {
        String::new()
    }
    pub fn read_night() -> bool {
        exported() == Some(Mode::Night)
    }
    pub fn read_scheme() -> Appearance {
        match exported() {
            Some(Mode::Light) => Appearance::Light,
            Some(Mode::Dark) => Appearance::Dark,
            _ => Appearance::System,
        }
    }
    pub fn read_colour() -> String {
        lointain_core::theme::DEFAULT_SPACE_COLOR.into()
    }
    pub fn write_look(_: bool, _: Appearance, _: &str) {}
    pub fn scroll_y() -> f32 {
        0.0
    }
    pub fn set_title(_: &str) {}
    pub fn save_scroll() {}
    pub fn scroll_top() {}
    pub fn scroll_top_smooth() {}
    pub fn scroll_top_for(_: &str) {}
    pub fn restore_scroll(_: &str) {}
}
#[cfg(not(target_arch = "wasm32"))]
pub use native::{is_static_export, path, read_colour, read_night, read_scheme, restore_scroll, save_scroll, scroll_top, scroll_top_for, scroll_top_smooth, scroll_y, set_static_export, set_title, write_look};
