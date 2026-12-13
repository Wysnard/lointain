//! The command bar's window: a borderless, transparent Rune window that sits over the browser
//! window, above the page, so the system material can blur the live page behind the bar.

pub const KEY: &str = "command-bar";
pub const DRAG_KEY: &str = "drag-overlay";
pub const HOVER_KEY: &str = "hover-preview";
pub const STATUS_KEY: &str = "link-status";
pub const TOAST_KEY: &str = "toast-overlay";
pub const PEEK_KEY: &str = "sidebar-peek";
pub const PREVIEW_KEY: &str = "link-preview";
pub const QUICK_WINDOW_KEY: &str = "quick-preview";
pub const NAV_HISTORY_KEY: &str = "nav-history";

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

/// Shows or hides the click-through hover preview overlay above every page window without taking
/// keyboard focus. Returns whether the native overlay window was already created and attached.
pub fn show_hover(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, visible: bool) -> bool {
    if visible {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::HoverOverlay(n, visible));
        true
    } else {
        false
    };
    if !visible {
        w.hide();
    }
    attached
}

/// Shows or hides the click-through link-status overlay above every page window without taking
/// keyboard focus. Returns whether the native overlay window was already created and attached.
pub fn show_status(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, visible: bool) -> bool {
    if visible {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::StatusOverlay(n, visible));
        true
    } else {
        false
    };
    if !visible {
        w.hide();
    }
    attached
}

/// Shows (or hides) the non-activating toast overlay window tightly framed over `rect` (top-left
/// content-view coordinates), without ever stealing keyboard focus.
pub fn show_toast(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>) -> bool {
    if rect.is_some() {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::ToastOverlay(n, rect));
        true
    } else {
        false
    };
    if rect.is_none() {
        w.hide();
    }
    attached
}

/// Shows (or hides) the non-activating interactive sidebar peek panel tightly framed over `rect`
/// (top-left content-view coordinates) above every CEF page window, without stealing keyboard focus.
pub fn show_peek(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>) -> bool {
    if rect.is_some() {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::PeekOverlay(n, rect));
        true
    } else {
        false
    };
    if rect.is_none() {
        w.hide();
    }
    attached
}

/// Shows (or hides) the in-app Link Preview overlay above every normal CEF page window at `rect`
/// (top-left content-view coordinates of the browser window).
pub fn show_preview_overlay(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>) -> Option<u32> {
    if rect.is_some() {
        w.show();
    }
    let win_num = w.window_number();
    if let Some(n) = win_num {
        engine.host(lointain_engine::seam::Host::PreviewOverlay(n, rect));
    }
    if rect.is_none() {
        w.hide();
    }
    win_num
}

/// Shows (or hides) the standalone lightweight browser window for external macOS HTTP(S) URLs.
pub fn show_quick_window(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>) -> Option<u32> {
    if rect.is_some() {
        w.show();
    }
    let win_num = w.window_number();
    if let Some(n) = win_num {
        engine.host(lointain_engine::seam::Host::QuickWindow(n, rect));
    }
    if rect.is_none() {
        w.hide();
    }
    win_num
}

/// Shows (or hides) the non-activating interactive Back/Forward history popover tightly framed
/// over `rect` (top-left content-view coordinates) above every CEF page window, without stealing
/// keyboard focus.
pub fn show_nav_history(engine: &mut dyn lointain_engine::Engine, w: &rune::WindowHandle, rect: Option<[f64; 4]>) -> bool {
    if rect.is_some() {
        w.show();
    }
    let attached = if let Some(n) = w.window_number() {
        engine.host(lointain_engine::seam::Host::NavHistoryOverlay(n, rect));
        true
    } else {
        false
    };
    if rect.is_none() {
        w.hide();
    }
    attached
}
