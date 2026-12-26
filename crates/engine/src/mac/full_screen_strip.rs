//! The strip macOS slides down over a full-screen window: its title bar, with the real close,
//! minimize and zoom buttons. Lointain draws its own three in full screen
//! (`lointain_ui::window_buttons`), so the strip would show them twice, over the page.
//!
//! In full screen AppKit moves the title bar to a window of its own and slides that one down with
//! the menu bar. The only public way to it is the close button's `window`. AppKit makes that window
//! opaque again each time the pointer reaches the top edge, so what is hidden is the view that
//! holds everything in it, which AppKit leaves alone. The menu bar is another window, so it still
//! comes down.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow, NSWindowButton};

struct Hidden {
    strip: Retained<NSWindow>,
    all: Retained<NSView>,
}

thread_local! {
    /// The strip hidden now, to be given back when full screen ends.
    static HIDDEN: RefCell<Option<Hidden>> = const { RefCell::new(None) };
}

/// The window AppKit moved `w`'s title bar to, and the outermost view in it; `None` while the
/// buttons sit in `w` itself.
fn strip_of(w: &NSWindow) -> Option<Hidden> {
    let close = w.standardWindowButton(NSWindowButton::CloseButton)?;
    let strip = close.window()?;
    if std::ptr::eq(Retained::as_ptr(&strip), w) {
        return None;
    }
    let mut all: Retained<NSView> = Retained::into_super(Retained::into_super(close));
    // SAFETY: AppKit's own live view tree, on the main thread.
    while let Some(up) = unsafe { all.superview() } {
        all = up;
    }
    Some(Hidden { strip, all })
}

/// Hides `w`'s strip. Does nothing to `w` itself, so a window that is not in full screen keeps its
/// buttons.
pub fn hide(w: &NSWindow) {
    let Some(now) = strip_of(w) else { return };
    let same = HIDDEN.with(|h| h.borrow().as_ref().is_some_and(|had| Retained::as_ptr(&had.all) == Retained::as_ptr(&now.all)));
    if !same {
        show();
    }
    now.all.setHidden(true);
    now.strip.setIgnoresMouseEvents(true);
    HIDDEN.with(|h| *h.borrow_mut() = Some(now));
}

/// Gives the strip back as macOS had it.
pub fn show() {
    if let Some(had) = HIDDEN.with(|h| h.borrow_mut().take()) {
        had.all.setHidden(false);
        had.strip.setIgnoresMouseEvents(false);
    }
}

/// What the live checks print: `none` while the buttons are in `w` itself, else whether the strip
/// that holds them shows anything.
pub fn describe(w: &NSWindow) -> String {
    match strip_of(w) {
        None => "none".into(),
        Some(s) => {
            let f = s.strip.frame();
            let hidden = s.all.isHidden() || s.strip.alphaValue() <= 0.0;
            format!("hidden={hidden} deaf={} alpha={} y={} h={}", s.strip.ignoresMouseEvents(), s.strip.alphaValue(), f.origin.y, f.size.height)
        }
    }
}
