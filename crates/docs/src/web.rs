//! What the page asks its browser: which address it is at, the document title, scroll top, and
//! the look picked last time.

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = "
export function path() { return location.pathname; }
export function read_night() { try { return localStorage.getItem('look') === 'night'; } catch { return false; } }
export function write_night(on) { try { localStorage.setItem('look', on ? 'night' : 'air'); } catch {} }
export function set_title(title) { document.title = title; }
export function scroll_top() { window.scrollTo(0, 0); }
")]
extern "C" {
    pub fn path() -> String;
    pub fn read_night() -> bool;
    pub fn write_night(on: bool);
    pub fn set_title(title: &str);
    pub fn scroll_top();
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
    pub fn scroll_top() {}
}
#[cfg(not(target_arch = "wasm32"))]
pub use native::{is_static_export, path, read_night, scroll_top, set_static_export, set_title, write_night};
