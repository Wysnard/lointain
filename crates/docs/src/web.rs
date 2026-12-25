//! What the page asks its browser: which address it is at, and the look picked last time.

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = "
export function path() { return location.pathname; }
export function read_night() { try { return localStorage.getItem('look') === 'night'; } catch { return false; } }
export function write_night(on) { try { localStorage.setItem('look', on ? 'night' : 'air'); } catch {} }
")]
extern "C" {
    pub fn path() -> String;
    pub fn read_night() -> bool;
    pub fn write_night(on: bool);
}

/// Whether pages link to each other's addresses: in a browser, and in the HTML written for one.
#[cfg(target_arch = "wasm32")]
pub fn links() -> bool {
    true
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    pub fn links() -> bool {
        rune::tooling::headless_run().is_some()
    }
    pub fn path() -> String {
        String::new()
    }
    pub fn read_night() -> bool {
        false
    }
    pub fn write_night(_: bool) {}
}
#[cfg(not(target_arch = "wasm32"))]
pub use native::{links, path, read_night, write_night};
