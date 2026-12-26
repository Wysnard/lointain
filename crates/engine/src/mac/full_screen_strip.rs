//! The strip macOS slides down over a full-screen window: its title bar, with the real close,
//! minimize and zoom buttons. Lointain draws its own three in full screen
//! (`lointain_ui::window_buttons`), so the strip would show them twice, over the page.
//!
//! In full screen AppKit moves the title bar to a window of its own and slides that one down with
//! the menu bar. The only public way to it is the close button's `window`. AppKit makes that window
//! opaque again each time the pointer reaches the top edge, so what is hidden is the view that
//! holds everything in it, which AppKit leaves alone. The menu bar is another window, so it still
//! comes down.
//!
//! Two limits. On a screen with no notch the menu bar comes down over the window's top, so it covers
//! Lointain's buttons while it is there. And a page's video in full screen covers the whole window:
//! no buttons show over it, and Escape leaves it.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindow, NSWindowButton};

struct Hidden {
    strip: Retained<NSWindow>,
    all: Retained<NSView>,
}

thread_local! {
    /// The strip hidden now, to be given back when full screen ends.
    static STRIP: RefCell<Option<Hidden>> = const { RefCell::new(None) };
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
    let same = STRIP.with(|h| h.borrow().as_ref().is_some_and(|had| Retained::as_ptr(&had.all) == Retained::as_ptr(&now.all)));
    if !same {
        show();
    }
    now.all.setHidden(true);
    now.strip.setIgnoresMouseEvents(true);
    STRIP.with(|h| *h.borrow_mut() = Some(now));
}

/// Gives the strip back as macOS had it.
pub fn show() {
    if let Some(had) = STRIP.with(|h| h.borrow_mut().take()) {
        had.all.setHidden(false);
        had.strip.setIgnoresMouseEvents(false);
    }
}

/// Whether `w` has the three buttons as they were before macOS 26: smaller and closer together.
pub fn small_buttons(w: &NSWindow) -> bool {
    let x = |b| w.standardWindowButton(b).map(|b| b.frame().origin.x);
    matches!((x(NSWindowButton::CloseButton), x(NSWindowButton::MiniaturizeButton)), (Some(a), Some(b)) if (b - a).abs() < 22.0)
}

/// What the live checks print: where the buttons are while they are in `w` itself, else whether the
/// strip that holds them shows anything, and whether macOS has slid it down (`down`).
pub fn describe(w: &NSWindow) -> String {
    match strip_of(w) {
        None => {
            use NSWindowButton as B;
            let x = [B::CloseButton, B::MiniaturizeButton, B::ZoomButton].map(|b| {
                w.standardWindowButton(b).map(|b| {
                    let r = b.convertRect_toView(b.bounds(), None);
                    [r.origin.x, w.frame().size.height - r.origin.y - r.size.height, r.size.width, r.size.height]
                })
            });
            format!("in window {x:?}")
        }
        Some(s) => {
            let f = s.strip.frame();
            let down = s.strip.alphaValue() > 0.0;
            format!("down={down} seen={} deaf={} y={} h={}", down && !s.all.isHidden(), s.strip.ignoresMouseEvents(), f.origin.y, f.size.height)
        }
    }
}
