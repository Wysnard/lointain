//! The command bar's window: a borderless, transparent Rune window that sits over the browser
//! window, above the page, so the system material can blur the live page behind the bar.

pub const KEY: &str = "command-bar";

pub fn show(w: &rune::WindowHandle, visible: bool) {
    if visible {
        w.show();
    }
    if let Some(n) = w.window_number() {
        lointain_engine::overlay(n, visible);
    }
    if visible {
        w.focus();
    } else {
        w.hide();
    }
}
