//! The command bar's window: a borderless, transparent Rune window that sits over the browser
//! window, above the page, so the system material can blur the live page behind the bar.

pub const KEY: &str = "command-bar";
pub const DRAG_KEY: &str = "drag-overlay";

pub fn show(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, visible: bool) {
    if visible {
        w.show();
    }
    if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::Overlay(n, visible));
    }
    if visible {
        w.focus();
    } else {
        w.hide();
    }
}

/// Shows or hides the click-through drag overlay above every page window without taking focus.
/// Returns whether the native overlay window was already created and attached.
pub fn show_drag(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, visible: bool) -> bool {
    if visible {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::DragOverlay(n, visible));
        true
    } else {
        false
    };
    if !visible {
        w.hide();
    }
    attached
}
