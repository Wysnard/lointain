//! Pages inside the browser window (`LOINTAIN_HOST_VIEW=1`; off by default while it is proven).
//!
//! A page is Chromium's own window (`CefNSWindow`), laid over the browser window as a child of it.
//! AppKit moves a child window with its parent and does nothing else: it does not resize it, take it
//! into full screen, or give it hover and focus as part of the window. `display_sync` and the
//! pointer code in `mac/mod.rs` do that by hand.
//!
//! Hosted, the page's view lives in the browser window, where AppKit does all of it, and Chromium's
//! window stays behind as a *stub*: invisible, deaf to the mouse and never key, at the place its
//! view has on screen, because Chromium reads a page's size, display and position from it (and hangs
//! its prompts on it). Chromium does the same to its own toolbar in full screen
//! (`immersive_mode_controller_cocoa.mm`).
//!
//! The rest of the engine goes on naming a page by its stub. What differs is asked here: which
//! window its events come in ([`place`]), whether it has the keys ([`has_keys`]), and which page an
//! event in the browser window is for ([`page_number`]).

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSAutoresizingMaskOptions as Mask, NSEvent, NSEventType, NSView, NSWindow};
use objc2_foundation::{NSNotificationCenter, NSObject, NSPoint, NSRect};

struct Hosted {
    stub: Retained<NSWindow>,
    view: Retained<NSView>,
}

thread_local! {
    static HOSTED: RefCell<Vec<Hosted>> = const { RefCell::new(Vec::new()) };
    static OBSERVER: Retained<Observer> = unsafe { msg_send![<Observer as objc2::AnyThread>::alloc(), init] };
}

define_class!(
    /// Hears that a hosted view, or the window it is in, moved or changed size.
    #[unsafe(super(NSObject))]
    #[name = "LointainHostedPageObserver"]
    struct Observer;

    impl Observer {
        #[unsafe(method(placeChanged:))]
        fn place_changed(&self, _note: *mut AnyObject) {
            if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(stubs_follow)) {
                super::log_hook_panic("LointainHostedPageObserver.placeChanged:", payload);
            }
        }
    }
);

/// Whether pages are hosted in the browser window.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LOINTAIN_HOST_VIEW").is_ok_and(|v| v == "1"))
}

fn same(a: &NSWindow, b: &NSWindow) -> bool {
    std::ptr::eq(a, b)
}

/// The view of the page whose stub is `stub`; `None` for a page in a window of its own.
pub fn view_of(stub: &NSWindow) -> Option<Retained<NSView>> {
    HOSTED.with(|h| h.try_borrow().ok()?.iter().find(|p| same(&p.stub, stub)).map(|p| p.view.clone()))
}

/// The window `page`'s events come in, and its view there.
pub fn place(page: &NSWindow) -> Option<(Retained<NSWindow>, Retained<NSView>)> {
    let view = view_of(page)?;
    Some((view.window()?, view))
}

fn all() -> Vec<(Retained<NSWindow>, Retained<NSView>)> {
    HOSTED.with(|h| h.try_borrow().map(|h| h.iter().map(|p| (p.stub.clone(), p.view.clone())).collect()).unwrap_or_default())
}

/// Whether `w`'s keys go to a view inside `view`.
fn keys_go_into(w: &NSWindow, view: &NSView) -> bool {
    w.firstResponder().is_some_and(|r| r.downcast_ref::<NSView>().is_some_and(|r| r.isDescendantOf(view)))
}

/// Whether the hosted page has the keys; `None` for a page in a window of its own.
pub fn has_keys(page: &NSWindow) -> Option<bool> {
    place(page).map(|(w, view)| w.isKeyWindow() && keys_go_into(&w, &view))
}

/// The window number of the page `event` is for: the page under a mouse event in the browser
/// window, the page with the keys for a key event. Any other event keeps its own window's number.
pub fn page_number(event: &NSEvent) -> isize {
    use NSEventType as T;
    let number = event.windowNumber();
    if !on() {
        return number;
    }
    let keys = matches!(event.r#type(), T::KeyDown | T::KeyUp | T::FlagsChanged);
    all()
        .into_iter()
        .find(|(_, view)| {
            !view.isHidden()
                && view.window().is_some_and(|w| {
                    w.windowNumber() == number && if keys { keys_go_into(&w, view) } else { contains(view, event.locationInWindow()) }
                })
        })
        .map_or(number, |(stub, _)| stub.windowNumber())
}

/// Whether `at` (points in the view's window) is in `view`.
fn contains(view: &NSView, at: NSPoint) -> bool {
    let (p, b) = (view.convertPoint_fromView(at, None), view.bounds());
    p.x >= b.origin.x && p.y >= b.origin.y && p.x < b.origin.x + b.size.width && p.y < b.origin.y + b.size.height
}

/// Chromium's view that takes the page's keys and pointer, somewhere inside `view`.
pub fn input_view(view: &NSView) -> Option<Retained<NSView>> {
    for sub in view.subviews().iter() {
        if sub.class().name().to_bytes().ends_with(b"RenderWidgetHostViewCocoa") {
            return Some(sub);
        }
        if let Some(found) = input_view(&sub) {
            return Some(found);
        }
    }
    None
}

/// Gives the hosted page the keys. False for a page in a window of its own.
pub fn focus(page: &NSWindow) -> bool {
    let Some((w, view)) = place(page) else { return false };
    if !keys_go_into(&w, &view) {
        w.makeFirstResponder(Some(input_view(&view).as_deref().unwrap_or(&view)));
    }
    w.makeKeyWindow();
    true
}

/// `w` itself is to have the keys, not a page in it: they go back to the browser UI's view.
pub fn focus_host(w: &NSWindow) {
    if all().iter().any(|(_, view)| keys_go_into(w, view)) {
        w.makeFirstResponder(w.contentView().as_deref().map(|v| -> &objc2_app_kit::NSResponder { v }));
    }
}

/// Moves `page`'s view into `parent`, above the browser UI. Does nothing when it is there already.
pub fn host(parent: &NSWindow, page: &NSWindow) {
    if !on() || view_of(page).is_some() {
        return;
    }
    let (Some(mtm), Some(view), Some(into)) = (MainThreadMarker::new(), page.contentView(), parent.contentView()) else { return };
    never_key(page);
    let empty = NSView::initWithFrame(NSView::alloc(mtm), view.frame());
    page.setContentView(Some(&empty));
    view.removeFromSuperview();
    let place = into.convertRect_fromView(parent.convertRectFromScreen(page.frame()), None);
    into.addSubview(&view);
    if let Some(layer) = view.layer() {
        // Rune draws the browser UI in a layer beside this one, and hosts its own native views at 2.
        layer.setZPosition(2.0);
    }
    view.setFrame(place);
    view.setHidden(page.alphaValue() <= 0.0);
    // The window's size changes with the sidebar's width kept, so the page takes all of it: right
    // from AppKit's first frame of the change, before the browser UI has laid itself out again.
    view.setAutoresizingMask(Mask::ViewWidthSizable | Mask::ViewHeightSizable);
    view.setPostsFrameChangedNotifications(true);
    page.setAlphaValue(0.0);
    page.setIgnoresMouseEvents(true);
    HOSTED.with(|h| h.borrow_mut().push(Hosted { stub: super::retained(page), view: view.clone() }));
    let nc = NSNotificationCenter::defaultCenter();
    OBSERVER.with(|o| unsafe {
        let o: &AnyObject = o;
        let (view, parent): (&AnyObject, &AnyObject) = (&view, parent);
        nc.addObserver_selector_name_object(o, sel!(placeChanged:), Some(objc2_app_kit::NSViewFrameDidChangeNotification), Some(view));
        // Once per window: every page in it is placed by one call.
        nc.removeObserver_name_object(o, Some(objc2_app_kit::NSWindowDidMoveNotification), Some(parent));
        nc.addObserver_selector_name_object(o, sel!(placeChanged:), Some(objc2_app_kit::NSWindowDidMoveNotification), Some(parent));
    });
    if crate::debug() {
        eprintln!("[hosted] page #{} is in window #{}", page.windowNumber(), parent.windowNumber());
    }
}

/// Gives `page` its view back, so it is an ordinary window again: before Chromium takes the window
/// down, and while a video fills a screen the browser window does not.
pub fn unhost(page: &NSWindow) {
    let Some(Hosted { stub, view }) = HOSTED.with(|h| {
        let mut h = h.borrow_mut();
        let i = h.iter().position(|p| same(&p.stub, page))?;
        Some(h.swap_remove(i))
    }) else {
        return;
    };
    let nc = NSNotificationCenter::defaultCenter();
    OBSERVER.with(|o| unsafe {
        nc.removeObserver_name_object(o, Some(objc2_app_kit::NSViewFrameDidChangeNotification), Some(&view));
    });
    if let Some(w) = view.window() {
        focus_host(&w);
    }
    let shown = !view.isHidden();
    view.removeFromSuperview();
    view.setHidden(false);
    stub.setContentView(Some(&view));
    stub.setAlphaValue(if shown { 1.0 } else { 0.0 });
    stub.setIgnoresMouseEvents(!shown);
    if crate::debug() {
        eprintln!("[hosted] page #{} is its own window again", stub.windowNumber());
    }
}

/// Puts the hosted page at `want` (screen points, from the bottom left). False for a page in a
/// window of its own.
pub fn set_frame(page: &NSWindow, want: NSRect) -> bool {
    let Some((w, view)) = place(page) else { return false };
    let Some(up) = (unsafe { view.superview() }) else { return false };
    let r = up.convertRect_fromView(w.convertRectFromScreen(want), None);
    if view.frame() != r {
        view.setFrame(r);
    }
    stubs_follow();
    true
}

/// Puts each shown page's stub where its view is: geometry goes this way only.
fn stubs_follow() {
    for (stub, view) in all() {
        let Some(w) = view.window().filter(|_| !view.isHidden()) else { continue };
        let want = w.convertRectToScreen(view.convertRect_toView(view.bounds(), None));
        if stub.frame() != want {
            stub.setFrame_display(want, false);
        }
    }
}

/// Keeps a stub from ever becoming key. Chromium asks for it (a page that focuses itself), and the
/// browser window would lose the keys to a window nobody sees: Chromium then takes the page in it
/// for unfocused, and refuses it full screen.
fn never_key(page: &NSWindow) {
    use objc2::runtime::{AnyClass, Imp};
    static ORIGINAL: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();
    if ORIGINAL.get().is_some() {
        return;
    }
    let mut cls: &'static AnyClass = page.class();
    while cls.name().to_bytes().starts_with(b"NSKVONotifying_") {
        let Some(up) = cls.superclass() else { return };
        cls = up;
    }
    if cls.name().to_bytes() != b"CefNSWindow" {
        eprintln!("lointain: page window is a {:?}, not CefNSWindow; its stub can take the keys", cls.name());
        return;
    }
    unsafe extern "C-unwind" fn can_be_key(this: *mut AnyObject, cmd: Sel) -> Bool {
        let hosted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| view_of(unsafe { &*(this as *const NSWindow) }).is_some())).unwrap_or(false);
        if hosted {
            return Bool::NO;
        }
        ORIGINAL.get().map_or(Bool::YES, |imp| {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool = unsafe { std::mem::transmute(*imp) };
            unsafe { f(this, cmd) }
        })
    }
    if let Some(original) = super::replace(cls, sel!(canBecomeKeyWindow), can_be_key) {
        let _ = ORIGINAL.set(original);
    }
}

/// Shows or hides the hosted `view`. False for a page in a window of its own.
pub fn set_shown(page: &NSWindow, shown: bool) -> bool {
    let Some(view) = view_of(page) else { return false };
    if shown && view.isHidden()
        && let Some(w) = view.window()
    {
        // Chromium tells a page it is visible a second late in a window another app covers. It never
        // looked at the page's own window, a child, and an agent works in a covered Lointain. So the
        // page is shown to a window not marked covered; Chromium marks it again at its next look.
        let covered = sel!(setOccluded:);
        let known: Bool = unsafe { msg_send![&*w, respondsToSelector: covered] };
        if known.as_bool() {
            let _: () = unsafe { msg_send![&*w, setOccluded: Bool::NO] };
        }
    }
    view.setHidden(!shown);
    view.setAlphaValue(1.0);
    true
}

/// Every hosted page in a line, for the live checks: whether it is shown, and whether its stub is
/// where it is.
pub fn describe() -> String {
    let of = |(stub, view): (Retained<NSWindow>, Retained<NSView>)| {
        let at = view.window().map(|w| w.convertRectToScreen(view.convertRect_toView(view.bounds(), None)));
        format!("#{} shown={} agree={} keys={:?} stub_key={}", stub.windowNumber(), !view.isHidden(), at == Some(stub.frame()), has_keys(&stub), stub.isKeyWindow())
    };
    all().into_iter().map(of).collect::<Vec<_>>().join("; ")
}
