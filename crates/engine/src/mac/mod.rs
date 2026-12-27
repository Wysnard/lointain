//! The macOS side: an `NSApplication` subclass Chromium accepts, a main-queue pump, and the
//! child-window plumbing that keeps each tab's window glued to the page slot.
#![allow(unsafe_code)]

pub mod full_screen_strip;
pub mod updater;
mod windows;
pub use windows::*;
use std::cell::Cell;
use std::ffi::c_void;

use cef::application_mac::{CefAppProtocol, CrAppControlProtocol, CrAppProtocol};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol};
use objc2::{ClassType, DefinedClass, MainThreadMarker, define_class, extern_methods, msg_send};
use objc2_app_kit::{NSApp, NSApplication, NSColor, NSCursor, NSEvent, NSView, NSWindow, NSWindowOrderingMode};
use objc2_foundation::{NSNotification, NSPoint, NSRect, NSSize};

/// Logs a Rust panic caught at an Objective-C hook boundary without ever panicking itself.
pub(super) fn log_hook_panic(hook: &str, payload: Box<dyn std::any::Any + Send>) {
    use std::io::Write;
    let msg = if let Some(s) = payload.downcast_ref::<&str>() {
        *s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.as_str()
    } else {
        "non-string panic payload"
    };
    let _ = writeln!(std::io::stderr(), "lointain: ERROR: caught Rust panic in ObjC hook {hook}: {msg}");
}

// ---- URL & document Apple events ---------------------------------------------------------------

define_class!(
    /// Takes the "open this link" Apple event (a link clicked in Mail, Slack, the terminal's
    /// `open https://…`) and hands the address to the app as a new tab.
    #[unsafe(super(objc2_foundation::NSObject))]
    #[name = "LointainUrlHandler"]
    struct UrlHandler;

    impl UrlHandler {
        #[unsafe(method(handleGetURL:withReplyEvent:))]
        fn handle_get_url(&self, event: &objc2_foundation::NSAppleEventDescriptor, _reply: &objc2_foundation::NSAppleEventDescriptor) {
            const KEY_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
            if let Some(url) = event.paramDescriptorForKeyword(KEY_DIRECT_OBJECT).and_then(|d| d.stringValue()) {
                crate::opened_url(url.to_string());
            }
        }

        #[unsafe(method(handleOpenDocuments:withReplyEvent:))]
        fn handle_open_documents(&self, event: &objc2_foundation::NSAppleEventDescriptor, _reply: &objc2_foundation::NSAppleEventDescriptor) {
            const KEY_DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
            let Some(direct) = event.paramDescriptorForKeyword(KEY_DIRECT_OBJECT) else { return };
            let count = direct.numberOfItems();
            if count > 0 {
                for i in 1..=count {
                    if let Some(url) = direct.descriptorAtIndex(i).and_then(|d| d.fileURLValue()).and_then(|u| u.absoluteString()) {
                        crate::opened_url(url.to_string());
                    }
                }
            } else if let Some(url) = direct.fileURLValue().and_then(|u| u.absoluteString()) {
                crate::opened_url(url.to_string());
            }
        }
    }
);

/// Makes Lointain the receiver of "open this link" (`GURL`) and "open document" (`odoc`) events.
/// Call again after anything else (Chromium's or the UI toolkit's start-up) may have installed its
/// own handler.
pub fn listen_for_urls() {
    use std::sync::OnceLock;
    struct Keep(Retained<UrlHandler>);
    unsafe impl Send for Keep {}
    unsafe impl Sync for Keep {}
    static HANDLER: OnceLock<Keep> = OnceLock::new();
    if MainThreadMarker::new().is_none() {
        return;
    }
    let h = HANDLER.get_or_init(|| Keep(unsafe { msg_send![<UrlHandler as objc2::AllocAnyThread>::alloc(), init] }));
    const GURL: u32 = u32::from_be_bytes(*b"GURL");
    const AEVT: u32 = u32::from_be_bytes(*b"aevt");
    const ODOC: u32 = u32::from_be_bytes(*b"odoc");
    unsafe {
        let mgr = objc2_foundation::NSAppleEventManager::sharedAppleEventManager();
        mgr.setEventHandler_andSelector_forEventClass_andEventID(
            &h.0,
            objc2::sel!(handleGetURL:withReplyEvent:),
            GURL,
            GURL,
        );
        mgr.setEventHandler_andSelector_forEventClass_andEventID(
            &h.0,
            objc2::sel!(handleOpenDocuments:withReplyEvent:),
            AEVT,
            ODOC,
        );
    }
}

#[derive(Default)]
pub struct LointainApplicationIvars {
    handling_send_event: Cell<Bool>,
}

/// Objective-C method `-[delegate application:openURLs:]` added to the app delegate class before
/// `-[NSApplication finishLaunching]` so cold-start Finder "Open With" (`odoc`) and launch-time
/// URL events reach Lointain instead of being dropped by AppKit.
extern "C" fn app_open_urls(
    _this: *mut objc2::runtime::AnyObject,
    _cmd: objc2::runtime::Sel,
    _app: *mut objc2::runtime::AnyObject,
    urls: *mut objc2_foundation::NSArray<objc2_foundation::NSURL>,
) {
    if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if urls.is_null() {
            return;
        }
        let urls = unsafe { &*urls };
        for url in urls.iter() {
            if let Some(s) = url.absoluteString() {
                crate::opened_url(s.to_string());
            }
        }
    })) {
        log_hook_panic("application:openURLs:", payload);
    }
}

/// Attaches `application:openURLs:` to whatever `NSApplicationDelegate` is installed on `app`
/// (typically winit's delegate) if it does not already implement it.
fn install_open_urls_on_delegate(app: &NSApplication) {
    unsafe extern "C" {
        fn object_getClass(obj: *const objc2::runtime::AnyObject) -> *mut objc2::runtime::AnyClass;
        fn class_addMethod(
            cls: *mut objc2::runtime::AnyClass,
            name: objc2::runtime::Sel,
            imp: *const c_void,
            types: *const std::ffi::c_char,
        ) -> Bool;
    }
    let Some(delegate) = app.delegate() else {
        return;
    };
    unsafe {
        let cls = object_getClass(Retained::as_ptr(&delegate).cast());
        if !cls.is_null() {
            let _ = class_addMethod(
                cls,
                objc2::sel!(application:openURLs:),
                app_open_urls as *const c_void,
                c"v@:@@".as_ptr(),
            );
        }
    }
}

define_class!(
    /// `NSApplication` with the protocols Chromium checks for. winit (inside Rune) uses whatever
    /// class `sharedApplication` already returns and swizzles `sendEvent:` on it, so creating this
    /// first is all it takes for both to share one app and one run loop.
    #[unsafe(super(NSApplication))]
    #[ivars = LointainApplicationIvars]
    pub struct LointainApplication;

    impl LointainApplication {
        #[unsafe(method(finishLaunching))]
        unsafe fn finish_launching(&self) {
            // Attach `application:openURLs:` to the app delegate before AppKit dispatches
            // launch-time `odoc`/`GURL` AppleEvents (Finder "Open With" on cold start), then
            // re-install our AppleEvent handlers after `finishLaunching` for warm opens.
            install_open_urls_on_delegate(self);
            let _: () = unsafe { msg_send![super(self), finishLaunching] };
            listen_for_urls();
        }

        #[unsafe(method(sendEvent:))]
        unsafe fn send_event(&self, event: &NSEvent) {
            {
                use objc2_app_kit::NSEventType as T;
                if matches!(event.r#type(), T::LeftMouseDown | T::RightMouseDown | T::OtherMouseDown) {
                    crate::mouse_down_in(event.windowNumber());
                    crate::person_acted_in(event.windowNumber());
                    peek_mouse_down(event);
                }
                if matches!(event.r#type(), T::LeftMouseDragged | T::RightMouseDragged | T::OtherMouseDragged) {
                    peek_mouse_dragged();
                }
                if event.r#type() == T::KeyDown {
                    crate::person_acted_in(event.windowNumber());
                    tell_command(|h| h.key_down());
                }
                if event.r#type() == T::FlagsChanged {
                    use objc2_app_kit::NSEventModifierFlags as M;
                    let f = event.modifierFlags();
                    tell_command(|h| h.flags(f.contains(M::Command), f.intersects(M::Shift | M::Option | M::Control)));
                }
                if event.r#type() == T::ScrollWheel {
                    note_scroll(event);
                    if forward_overlay_scroll(event) {
                        return;
                    }
                }
                if event.r#type() == T::ScrollWheel && swipe_trace() {
                    let key = MainThreadMarker::new().and_then(|m| NSApp(m).keyWindow()).map(|w| w.windowNumber());
                    eprintln!(
                        "[swipe-mac] scroll to window {} key={key:?} parent={:?} phase={:?} momentum={:?}",
                        event.windowNumber(),
                        crate::parent_window().map(|p| p.windowNumber()),
                        event.phase(),
                        event.momentumPhase()
                    );
                }
                if event.r#type() == T::MouseMoved && update_nav_history_pointer(event) {
                    return;
                }
                if event.r#type() == T::MouseMoved && update_peek_pointer(event) {
                    return;
                }
                if event.r#type() == T::MouseExited {
                    peek_mouse_exited(event);
                }
                if event.r#type() == T::MouseMoved && !LEGACY_POINTER.with(|l| *l) && pointer_moved(event) {
                    return;
                }
                if matches!(event.r#type(), T::MouseEntered | T::MouseExited | T::CursorUpdate)
                    && !LEGACY_POINTER.with(|l| *l)
                    && crossing_over_page(event)
                {
                    MOVES_DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    return;
                }
                if quit_key(event) {
                    return;
                }
                if switcher_page_key(event) {
                    return;
                }
                // The page may get the key straight from here (`page_first_key`): Chromium is told
                // an event is being handled, as it is below.
                let was = self.ivars().handling_send_event.replace(Bool::YES);
                let taken = page_shortcut_key(event);
                self.ivars().handling_send_event.set(was);
                if taken {
                    return;
                }
                if fullscreen_escape_key(event) {
                    return;
                }
                if event.r#type() == T::FlagsChanged {
                    if crate::switcher_active()
                        && !event.modifierFlags().contains(objc2_app_kit::NSEventModifierFlags::Control)
                    {
                        crate::set_switcher_active(false);
                        crate::emit_switcher_commit();
                    }
                    if handle_modifier_flags_changed(event) {
                        return;
                    }
                }
            }
            let was = self.ivars().handling_send_event.get();
            if !was.as_bool() {
                self.ivars().handling_send_event.set(Bool::YES);
            }
            let _: () = unsafe { msg_send![super(self), sendEvent: event] };
            if !was.as_bool() {
                self.ivars().handling_send_event.set(Bool::NO);
                file_drag_guard::disarm_file_drag();
            }
        }

        /// Chromium calls `[NSApp cancelTerminate:]` when a page's "Leave site?" dialog is
        /// answered Cancel (Chrome's own application class stops a pending quit there). Lointain
        /// quits through its own path, so there is nothing to stop; without this method the
        /// selector is unrecognized and the whole browser crashes on that Cancel.
        #[unsafe(method(cancelTerminate:))]
        unsafe fn cancel_terminate(&self, _sender: Option<&objc2::runtime::AnyObject>) {}

        /// AppKit's last stop for an Objective-C exception thrown while it dispatched an event:
        /// its own handler ends the process with no word of why, so the name and the reason go
        /// to the log first.
        #[unsafe(method(reportException:))]
        unsafe fn report_exception(&self, exception: &objc2_foundation::NSException) {
            eprintln!(
                "lointain: uncaught Objective-C exception {} : {}",
                exception.name(),
                exception.reason().map(|r| r.to_string()).unwrap_or_default()
            );
            let _: () = unsafe { msg_send![super(self), reportException: exception] };
        }
    }

    unsafe impl CrAppControlProtocol for LointainApplication {
        #[unsafe(method(setHandlingSendEvent:))]
        unsafe fn _set_handling_send_event(&self, handling_send_event: Bool) {
            self.ivars().handling_send_event.set(handling_send_event);
        }
    }

    unsafe impl CrAppProtocol for LointainApplication {
        #[unsafe(method(isHandlingSendEvent))]
        unsafe fn _is_handling_send_event(&self) -> Bool {
            self.ivars().handling_send_event.get()
        }
    }

    unsafe impl CefAppProtocol for LointainApplication {}
);

thread_local! {
    /// `LOINTAIN_POINTER=legacy`: the browser window keeps getting moves over the page (the old
    /// behaviour), for the perf check's before/after.
    static LEGACY_POINTER: bool = std::env::var("LOINTAIN_POINTER").is_ok_and(|v| v == "legacy");
    /// The pointer is over the page on screen (as of the last mouse move).
    static OVER_PAGE: Cell<bool> = const { Cell::new(false) };
    /// Per-page `Control`/`Shift` modifier ledger ensuring every page sees balanced modifier
    /// down/up events across switcher commits, cancels, overlays, tab/pane focus changes, and
    /// macOS app deactivation. Stored in a `Cell` (Copy) so reentrant AppKit dispatch can never
    /// trigger a `RefCell` borrow panic.
    static MODIFIER_LEDGER: Cell<crate::ModifierLedger> = const { Cell::new(crate::ModifierLedger::new()) };
    static COMMAND_HOLD: Cell<crate::CommandHold> = const { Cell::new(crate::CommandHold::NONE) };
    /// Bitset of macOS keyCodes consumed on `KeyDown` by the switcher so their matching `KeyUp`
    /// never leaks an orphaned `keyup` (e.g. `Tab`, `Return`, `Escape`) into any Chromium page.
    static SWITCHER_KEYUP_GUARD: Cell<crate::SwitcherKeyupGuard> = const { Cell::new(crate::SwitcherKeyupGuard::new()) };
}

/// Tells the app when ⌘ alone goes down or up, or is used in a shortcut.
fn tell_command(f: impl FnOnce(&mut crate::CommandHold) -> Option<crate::CommandNews>) {
    let news = COMMAND_HOLD.with(|c| {
        let mut h = c.get();
        let news = f(&mut h);
        c.set(h);
        news
    });
    if let Some(n) = news {
        crate::emit_command(n);
    }
}

fn with_modifier_ledger<R>(f: impl FnOnce(&mut crate::ModifierLedger) -> R) -> R {
    MODIFIER_LEDGER.with(|l| {
        let mut m = l.get();
        let out = f(&mut m);
        l.set(m);
        out
    })
}

// ---- Pointer & cursor routing ------------------------------------------------------------------

/// Pointer moves the browser window received while the pointer was over the page (dropped).
pub static MOVES_DROPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Classifies the window receiving an AppKit pointer/crossing event relative to `page` and
/// `parent`.
fn classify_window(win_num: isize, page: &NSWindow, parent: &NSWindow) -> crate::pointer::WindowRole {
    use crate::pointer::WindowRole as R;
    if win_num == page.windowNumber() {
        return R::TargetPage;
    }
    if win_num == parent.windowNumber() {
        return R::Browser;
    }
    if crate::is_page_window(win_num) {
        return R::OtherPage;
    }
    if window_numbered(win_num).is_some_and(|w| w.ignoresMouseEvents()) {
        return R::ClickThroughOverlay;
    }
    R::InteractiveOverlay
}

/// Keeps Rune's `CursorLeft` cursor-reset path (`window_cursor`) from re-enabling or invalidating
/// `parent`'s cursor rects while the pointer is over a Chromium page.
///
/// When `pointer_moved` disables `parent`'s cursor rects and sends `mouseExited:` to Rune's
/// content view, Rune sees `areCursorRectsEnabled == false` on the next frame (mistaking it for
/// its own `Cursor::Image` mode), calls `enableCursorRects` + `invalidateCursorRectsForView:` +
/// `[NSCursor arrowCursor] set`, and leaves `parent`'s cursor rects enabled for the rest of the
/// time the pointer stays on the page. Guarding `enableCursorRects` and
/// `invalidateCursorRectsForView:` on `parent`'s `WinitWindow` class suppresses that re-enable
/// while `OVER_PAGE` is true and immediately restores the page's cursor on the next run-loop turn.
fn install_parent_cursor_guard(parent: &NSWindow) {
    use objc2::runtime::{AnyClass, Imp, Sel};
    use objc2::sel;
    static ORIG_ENABLE: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();
    static ORIG_INVALIDATE: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();
    if ORIG_ENABLE.get().is_some() {
        return;
    }
    let mut cls: &'static AnyClass = parent.class();
    while cls.name().to_bytes().starts_with(b"NSKVONotifying_") {
        let Some(up) = cls.superclass() else { return };
        cls = up;
    }
    // Never mutate base NSWindow itself; winit creates a dedicated subclass (`WinitWindow`).
    if cls.name().to_bytes() == b"NSWindow" {
        return;
    }
    extern "C" fn restore_page_cursor(_: *mut c_void) {
        force_apply_page_cursor();
    }
    let enable_sel = sel!(enableCursorRects);
    if let Some(m) = cls.instance_method(enable_sel) {
        let _ = ORIG_ENABLE.set(m.implementation());
        unsafe extern "C-unwind" fn guarded_enable(this: *mut AnyObject, cmd: Sel) {
            let suppress = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                !LEGACY_POINTER.with(|l| *l)
                    && !crate::pointer::allow_parent_cursor_rects(OVER_PAGE.with(|o| o.get()))
                    && crate::parent_window_number().is_some_and(|num| {
                        let w: &NSWindow = unsafe { &*(this as *const NSWindow) };
                        num == w.windowNumber()
                    })
            }))
            .unwrap_or_else(|payload| {
                log_hook_panic("WinitWindow.enableCursorRects", payload);
                false
            });
            if suppress {
                on_main_after(0, restore_page_cursor);
                return;
            }
            if let Some(imp) = ORIG_ENABLE.get() {
                let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) = unsafe { std::mem::transmute(*imp) };
                unsafe { f(this, cmd) };
            }
        }
        let ours: Imp = unsafe { std::mem::transmute(guarded_enable as unsafe extern "C-unwind" fn(*mut AnyObject, Sel)) };
        let added = unsafe { objc2::ffi::class_addMethod(cls as *const _ as *mut _, enable_sel, ours, c"v@:".as_ptr()) };
        if !added.as_bool() {
            unsafe { m.set_implementation(ours) };
        }
    }
    let inv_sel = sel!(invalidateCursorRectsForView:);
    if let Some(m) = cls.instance_method(inv_sel) {
        let _ = ORIG_INVALIDATE.set(m.implementation());
        unsafe extern "C-unwind" fn guarded_invalidate(this: *mut AnyObject, cmd: Sel, view: *mut AnyObject) {
            let suppress = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                !LEGACY_POINTER.with(|l| *l)
                    && !crate::pointer::allow_parent_cursor_rects(OVER_PAGE.with(|o| o.get()))
                    && crate::parent_window_number().is_some_and(|num| {
                        let w: &NSWindow = unsafe { &*(this as *const NSWindow) };
                        num == w.windowNumber()
                    })
            }))
            .unwrap_or_else(|payload| {
                log_hook_panic("WinitWindow.invalidateCursorRectsForView:", payload);
                false
            });
            if suppress {
                return;
            }
            if let Some(imp) = ORIG_INVALIDATE.get() {
                let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) = unsafe { std::mem::transmute(*imp) };
                unsafe { f(this, cmd, view) };
            }
        }
        let ours: Imp = unsafe { std::mem::transmute(guarded_invalidate as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject)) };
        let added = unsafe { objc2::ffi::class_addMethod(cls as *const _ as *mut _, inv_sel, ours, c"v@:@".as_ptr()) };
        if !added.as_bool() {
            unsafe { m.set_implementation(ours) };
        }
    }
}

/// The pointer moved. The page is a child window over the browser window, and AppKit hands
/// the browser window moves (and applies its cursor rects) as if the page were not there: Rune
/// then hit-tests and redraws for a pointer that is on the page, and its cursor fights the
/// page's (the hand over a link flickers back to an arrow, or stays a hand off a link). So while
/// the pointer is over the page, the browser window's cursor rects are off, it is told the
/// pointer left, and moves aimed at it (or at another split pane / click-through overlay) are
/// dropped. True when this move is dropped.
fn pointer_moved(event: &NSEvent) -> bool {
    if crate::pages_ignore_mouse() {
        return false;
    }
    // Where this move happened (not where the pointer is by now), in screen points.
    let at = match window_numbered(event.windowNumber()) {
        Some(w) => w.convertPointToScreen(event.locationInWindow()),
        None => NSEvent::mouseLocation(),
    };
    if pointer_over_peek_window(at) || pointer_over_nav_history_window(at) {
        return false;
    }
    // With a split, the page under the pointer (off both, either one: the step says "not over").
    let Some(page) = page_at(at).or_else(|| crate::pages_on_screen().into_iter().next()) else {
        return false;
    };
    let f = page.frame();
    let Some(parent) = page.parentWindow() else { return false };
    install_parent_cursor_guard(&parent);
    let role = classify_window(event.windowNumber(), &page, &parent);
    let was = OVER_PAGE.with(|o| o.get());
    let step = crate::pointer::step_for(was, (at.x, at.y), [f.origin.x, f.origin.y, f.size.width, f.size.height], role);
    OVER_PAGE.with(|o| o.set(step.over));
    if step.over
        && crate::status_dodge_zone().is_some()
        && let Some(local) = screen_to_parent_top_left(&parent, at)
    {
        crate::update_status_dodge(local);
    }
    if let Some(over) = step.crossed {
        crate::pointer_over_page(over);
        let view = parent.contentView();
        if over {
            parent.disableCursorRects();
        } else {
            let _old = PAGE_CURSOR.with(|c| c.try_borrow_mut().ok().and_then(|mut c| c.take()));
            parent.enableCursorRects();
        }
        if let Some(v) = &view {
            if over {
                v.mouseExited(event);
            } else {
                parent.invalidateCursorRectsForView(v);
                v.mouseEntered(event);
            }
        }
    } else if step.over && parent.areCursorRectsEnabled() {
        parent.disableCursorRects();
    }
    if step.drop {
        MOVES_DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // AppKit aims moves at the key window: while the browser UI (or the other split pane) is
        // key the target page would get none, and show no hover. Hand it the move, in its own
        // window's coordinates.
        if !page.isKeyWindow() {
            forward_move(event, &page, at);
        }
    }
    step.drop
}

thread_local! {
    /// The cursor the shown page last asked for (an `NSCursor`, retained).
    static PAGE_CURSOR: std::cell::RefCell<Option<Retained<NSCursor>>> = const { std::cell::RefCell::new(None) };
}

/// The page asked for `cursor` (an `NSCursor*`, from CEF's `on_cursor_change`). Chromium sets it
/// only while the page's window is key; while the browser UI is key (the person clicked the
/// sidebar) and the pointer is over the page, the app sets it, so a link still shows the hand.
pub fn page_cursor(cursor: *mut AnyObject) {
    let Some(obj) = (unsafe { Retained::retain(cursor) }) else { return };
    let Ok(cursor) = obj.downcast::<NSCursor>() else { return };
    let _old = PAGE_CURSOR.with(|c| c.try_borrow_mut().ok().and_then(|mut c| c.replace(cursor)));
    apply_page_cursor();
}

fn apply_page_cursor() {
    if LEGACY_POINTER.with(|l| *l) || crate::pages_ignore_mouse() || !OVER_PAGE.with(|o| o.get()) {
        return;
    }
    if page_at(NSEvent::mouseLocation()).is_some_and(|p| p.isKeyWindow()) {
        return;
    }
    let cursor = PAGE_CURSOR.with(|c| c.try_borrow().ok().and_then(|c| c.clone()));
    if let Some(cursor) = cursor {
        cursor.set();
    }
}

/// Restores the active page's cursor even when the page is key (used after suppressing a parent
/// cursor-rect re-enable where Rune's `window_cursor` may have just forced `arrowCursor`).
fn force_apply_page_cursor() {
    if LEGACY_POINTER.with(|l| *l) || crate::pages_ignore_mouse() || !OVER_PAGE.with(|o| o.get()) {
        return;
    }
    let cursor = PAGE_CURSOR.with(|c| c.try_borrow().ok().and_then(|c| c.clone()));
    if let Some(cursor) = cursor {
        cursor.set();
    }
}

/// The same pointer move, rebuilt for `page` (at `at`, screen points) and sent to it.
fn forward_move(event: &NSEvent, page: &NSWindow, at: NSPoint) {
    let local = page.convertPointFromScreen(at);
    let moved = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        objc2_app_kit::NSEventType::MouseMoved,
        local,
        event.modifierFlags(),
        event.timestamp(),
        page.windowNumber(),
        None,
        0,
        0,
        0.0,
    );
    if let Some(m) = moved {
        page.sendEvent(&m);
    }
    apply_page_cursor();
}

/// An enter, exit or cursor update aimed at the browser window, another split pane, or a
/// click-through overlay while the pointer is over the page: true when it is dropped (see
/// [`crate::pointer::drop_crossing_for`]).
fn crossing_over_page(event: &NSEvent) -> bool {
    if crate::pages_ignore_mouse() {
        return false;
    }
    let at = NSEvent::mouseLocation();
    if pointer_over_peek_window(at) || pointer_over_nav_history_window(at) {
        return false;
    }
    let Some(page) = page_at(at) else { return false };
    let Some(parent) = page.parentWindow() else { return false };
    let f = page.frame();
    let role = classify_window(event.windowNumber(), &page, &parent);
    crate::pointer::drop_crossing_for((at.x, at.y), [f.origin.x, f.origin.y, f.size.width, f.size.height], role)
}

/// The page window on screen under `at` (screen points): one of a split's two, or the only one.
fn page_at(at: NSPoint) -> Option<Retained<NSWindow>> {
    let pages = crate::pages_on_screen();
    let frames: Vec<[f64; 4]> = pages.iter().map(|p| p.frame()).map(|f| [f.origin.x, f.origin.y, f.size.width, f.size.height]).collect();
    crate::pointer::pick((at.x, at.y), &frames).map(|i| pages[i].clone())
}

/// Chromium ignores pointer moves over a page whose window is neither key nor main
/// (`-[RenderWidgetHostViewCocoa shouldIgnoreMouseEvent:]`), and a child window never becomes
/// main: once the person clicked the browser UI (the sidebar is key), the page stopped showing
/// hover until it was clicked. The page window reports itself main while its parent is, so hover
/// works whenever the browser window is the active one. Key is left alone: Chromium takes key
/// equivalents (⌘ shortcuts) only in the key window, and those must stay with the browser UI.
fn page_follows_main(child: &NSWindow) {
    use objc2::runtime::{AnyClass, Imp, Sel};
    use objc2::sel;
    static ORIG_IS_MAIN: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();
    static ORIG_CAN_MAIN: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();
    if std::env::var("LOINTAIN_POINTER").is_ok_and(|v| v == "legacy") || ORIG_IS_MAIN.get().is_some() {
        return;
    }
    // The page window's own class, under the subclass key-value observing may have put on it.
    let mut cls: &'static AnyClass = child.class();
    while cls.name().to_bytes().starts_with(b"NSKVONotifying_") {
        let Some(up) = cls.superclass() else { return };
        cls = up;
    }
    if cls.name().to_bytes() != b"CefNSWindow" {
        eprintln!("lointain: page window is a {:?}, not CefNSWindow; hover stays key-only", cls.name());
        return;
    }
    unsafe extern "C-unwind" fn is_main(this: *mut AnyObject, cmd: Sel) -> Bool {
        let own = ORIG_IS_MAIN.get().is_some_and(|imp| {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool = unsafe { std::mem::transmute(*imp) };
            unsafe { f(this, cmd) }.as_bool()
        });
        let parent_main = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let w: &NSWindow = unsafe { &*(this as *const NSWindow) };
            w.parentWindow().is_some_and(|p| p.isMainWindow())
        }))
        .unwrap_or_else(|payload| {
            log_hook_panic("CefNSWindow.isMainWindow", payload);
            false
        });
        Bool::new(own || parent_main)
    }
    /// A page (a child window) never becomes main itself: the browser window stays main, so its
    /// close, minimise and zoom buttons keep their colour while the page has the keys.
    unsafe extern "C-unwind" fn can_become_main(this: *mut AnyObject, cmd: Sel) -> Bool {
        let has_parent = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let w: &NSWindow = unsafe { &*(this as *const NSWindow) };
            w.parentWindow().is_some()
        }))
        .unwrap_or_else(|payload| {
            log_hook_panic("CefNSWindow.canBecomeMainWindow", payload);
            false
        });
        if has_parent {
            return Bool::NO;
        }
        ORIG_CAN_MAIN.get().is_some_and(|imp| {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool = unsafe { std::mem::transmute(*imp) };
            unsafe { f(this, cmd) }.as_bool()
        }).into()
    }
    let Some(original) = replace(cls, sel!(isMainWindow), is_main as unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool) else { return };
    let _ = ORIG_IS_MAIN.set(original);
    if let Some(orig_can) = replace(cls, sel!(canBecomeMainWindow), can_become_main as unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool) {
        let _ = ORIG_CAN_MAIN.set(orig_can);
    }
}

// ---- Fullscreen & page window hooks ------------------------------------------------------------

thread_local! {
    /// Tab `CefNSWindow` numbers currently in virtual HTML5 fullscreen (see `keep_page_out_of_full_screen`).
    static VIRTUAL_FS: std::cell::RefCell<std::collections::HashSet<isize>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    static PENDING_FS_NOTES: std::cell::RefCell<Vec<(isize, bool)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Delivers synthetic `windowWill{Enter,Exit}FullScreen:` and `windowDid{Enter,Exit}FullScreen:`
/// notifications to `w`'s current delegate.
///
/// `NSWindow.delegate` is weak/assign, so the delegate is retained for the `Will` callback and
/// re-fetched + retained before `Did`. If `Will` clears or deallocates the window's delegate
/// (e.g. synchronous window teardown), `Did` is never sent to a stale or freed pointer.
fn deliver_fs_notes_for_window(w: &AnyObject, entering: bool) {
    use objc2::sel;
    let (will_sel, did_sel, will_name, did_name) = if entering {
        (
            sel!(windowWillEnterFullScreen:),
            sel!(windowDidEnterFullScreen:),
            "NSWindowWillEnterFullScreenNotification",
            "NSWindowDidEnterFullScreenNotification",
        )
    } else {
        (
            sel!(windowWillExitFullScreen:),
            sel!(windowDidExitFullScreen:),
            "NSWindowWillExitFullScreenNotification",
            "NSWindowDidExitFullScreenNotification",
        )
    };
    let will_delegate: Option<Retained<AnyObject>> = unsafe { msg_send![w, delegate] };
    let Some(will_delegate) = will_delegate else {
        return;
    };
    let responds_will: Bool = unsafe { msg_send![&*will_delegate, respondsToSelector: will_sel] };
    if responds_will.as_bool() {
        let name = objc2_foundation::NSString::from_str(will_name);
        let note = unsafe { NSNotification::notificationWithName_object(&name, Some(w)) };
        if entering {
            let _: () = unsafe { msg_send![&*will_delegate, windowWillEnterFullScreen: &*note] };
        } else {
            let _: () = unsafe { msg_send![&*will_delegate, windowWillExitFullScreen: &*note] };
        }
    }
    drop(will_delegate);

    let did_delegate: Option<Retained<AnyObject>> = unsafe { msg_send![w, delegate] };
    let Some(did_delegate) = did_delegate else {
        return;
    };
    let responds_did: Bool = unsafe { msg_send![&*did_delegate, respondsToSelector: did_sel] };
    if responds_did.as_bool() {
        let name = objc2_foundation::NSString::from_str(did_name);
        let note = unsafe { NSNotification::notificationWithName_object(&name, Some(w)) };
        if entering {
            let _: () = unsafe { msg_send![&*did_delegate, windowDidEnterFullScreen: &*note] };
        } else {
            let _: () = unsafe { msg_send![&*did_delegate, windowDidExitFullScreen: &*note] };
        }
    }
}

/// Keeps tab `CefNSWindow`s from entering native macOS Full Screen Spaces on their own.
///
/// With CEF's Chrome runtime, HTML5 `Element.requestFullscreen()` (e.g. YouTube) and `Escape`
/// automatically call `-[CefNSWindow toggleFullScreen:]` on the tab's frameless child window.
/// Calling `toggleFullScreen:` on a child window while Lointain's parent window is in macOS Full
/// Screen drags the parent window out of full screen on `Escape` and leaves its top-left traffic
/// light buttons missing. Instead, tab windows stay `FullScreenAuxiliary`, ignore
/// `toggleFullScreen:`, and Lointain sizes them to full screen via
/// `DisplayHandler::on_fullscreen_mode_change`. Standalone `POPUP` windows keep their normal
/// behaviour.
fn keep_page_out_of_full_screen(child: &NSWindow) {
    use objc2::runtime::{AnyClass, Imp, Sel};
    use objc2::sel;
    static ORIG_TOGGLE: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();
    static ORIG_BEHAVIOR: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();
    if ORIG_TOGGLE.get().is_some() {
        return;
    }
    let mut cls: &'static AnyClass = child.class();
    while cls.name().to_bytes().starts_with(b"NSKVONotifying_") {
        let Some(up) = cls.superclass() else { return };
        cls = up;
    }
    if cls.name().to_bytes() != b"CefNSWindow" {
        return;
    }
    // 1. Swizzle `toggleFullScreen:` on `CefNSWindow` so tab windows never start a native macOS
    //    Space transition (Lointain handles HTML5 fullscreen in-place). We asynchronously notify
    //    the window's delegate (`ViewsNSWindowDelegate`) on the next run-loop turn so Chromium's
    //    `NativeWidgetNSWindowFullscreenController` completes its state transition cleanly without
    //    re-entering `EnterFullscreen()` on the stack, allowing repeated `requestFullscreen()` /
    //    `Escape` cycles.
    let toggle_sel = sel!(toggleFullScreen:);
    if let Some(m) = cls.instance_method(toggle_sel) {
        let _ = ORIG_TOGGLE.set(m.implementation());
        extern "C" fn deliver_fs_notes(_: *mut c_void) {
            if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let items = PENDING_FS_NOTES.with(|q| std::mem::take(&mut *q.borrow_mut()));
                for (win_num, entering) in items {
                    let Some(w) = window_numbered(win_num) else { continue };
                    let w_obj: &AnyObject = unsafe { &*(Retained::as_ptr(&w) as *const AnyObject) };
                    deliver_fs_notes_for_window(w_obj, entering);
                }
            })) {
                log_hook_panic("deliver_fs_notes", payload);
            }
        }
        unsafe extern "C-unwind" fn toggle_fs(this: *mut AnyObject, cmd: Sel, sender: *mut AnyObject) {
            let handled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let w: &NSWindow = unsafe { &*(this as *const NSWindow) };
                let win_num = w.windowNumber();
                if crate::is_tab_window(win_num) {
                    let entering = VIRTUAL_FS.with(|s| {
                        let mut set = s.borrow_mut();
                        if set.contains(&win_num) {
                            set.remove(&win_num);
                            false
                        } else {
                            set.insert(win_num);
                            true
                        }
                    });
                    PENDING_FS_NOTES.with(|q| q.borrow_mut().push((win_num, entering)));
                    on_main_after(0, deliver_fs_notes);
                    true
                } else {
                    false
                }
            }))
            .unwrap_or_else(|payload| {
                log_hook_panic("CefNSWindow.toggleFullScreen:", payload);
                false
            });
            if handled {
                return;
            }
            if let Some(imp) = ORIG_TOGGLE.get() {
                let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) = unsafe { std::mem::transmute(*imp) };
                unsafe { f(this, cmd, sender) };
            }
        }
        let ours: Imp = unsafe { std::mem::transmute(toggle_fs as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject)) };
        let added = unsafe { objc2::ffi::class_addMethod(cls as *const _ as *mut _, toggle_sel, ours, c"v@:@".as_ptr()) };
        if !added.as_bool() {
            unsafe { m.set_implementation(ours) };
        }
    }
    // 2. Swizzle `setCollectionBehavior:` on `CefNSWindow` so Chromium's `SetNSWindowCanFullscreen`
    //    cannot re-add `FullScreenPrimary` to a tab window.
    let beh_sel = sel!(setCollectionBehavior:);
    if let Some(m) = cls.instance_method(beh_sel) {
        let _ = ORIG_BEHAVIOR.set(m.implementation());
        unsafe extern "C-unwind" fn set_beh(this: *mut AnyObject, cmd: Sel, b: usize) {
            let adjusted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                use objc2_app_kit::NSWindowCollectionBehavior as B;
                let w: &NSWindow = unsafe { &*(this as *const NSWindow) };
                if crate::is_tab_window(w.windowNumber()) {
                    (b & !B::FullScreenPrimary.0) | B::FullScreenAuxiliary.0
                } else {
                    b
                }
            }))
            .unwrap_or_else(|payload| {
                log_hook_panic("CefNSWindow.setCollectionBehavior:", payload);
                b
            });
            if let Some(imp) = ORIG_BEHAVIOR.get() {
                let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, usize) = unsafe { std::mem::transmute(*imp) };
                unsafe { f(this, cmd, adjusted) };
            }
        }
        let ours: Imp = unsafe { std::mem::transmute(set_beh as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, usize)) };
        let added = unsafe { objc2::ffi::class_addMethod(cls as *const _ as *mut _, beh_sel, ours, c"v@:Q".as_ptr()) };
        if !added.as_bool() {
            unsafe { m.set_implementation(ours) };
        }
    }
}

/// Puts `ours` as `cls`'s `sel` (a `BOOL` getter): added on `cls` when it only inherits it (the
/// superclass keeps its own), replaced when `cls` defines it. Returns the implementation it had.
fn replace(cls: &objc2::runtime::AnyClass, sel: objc2::runtime::Sel, ours: unsafe extern "C-unwind" fn(*mut AnyObject, objc2::runtime::Sel) -> Bool) -> Option<objc2::runtime::Imp> {
    let m = cls.instance_method(sel)?;
    let original = m.implementation();
    let ours: objc2::runtime::Imp = unsafe { std::mem::transmute(ours) };
    let added = unsafe { objc2::ffi::class_addMethod(cls as *const _ as *mut _, sel, ours, c"c@:".as_ptr()) };
    if !added.as_bool() {
        unsafe { m.set_implementation(ours) };
    }
    Some(original)
}

/// Chrome's own tabbed windows (`BrowserNativeWidgetWindow`: the hidden anchor an extension's
/// `chrome.tabs.create` needs, the window Chrome opens after an install) are never shown in
/// Lointain. Chromium makes them full-screen capable, and macOS gives such a window, shown while
/// the app is full screen, a full-screen Space of its own: opening an extension popup in a
/// full-screen Lointain switched to that Space (black, the window hidden at once) or out and
/// back. Every behaviour Chromium sets on them is made auxiliary instead, from the first one
/// Chromium sets while it makes the window, before any show, so they stay inside whatever Space is already there. Lointain's
/// pages and panels are `CefNSWindow`s and keep their own behaviour.
pub fn keep_chrome_windows_out_of_full_screen() {
    use objc2::runtime::{AnyClass, Imp, Sel};
    use objc2::sel;
    static ORIGINAL: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();
    if ORIGINAL.get().is_some() {
        return;
    }
    let Some(cls) = AnyClass::get(c"BrowserNativeWidgetWindow") else {
        eprintln!("lointain: no BrowserNativeWidgetWindow class; a popup in full screen may switch Spaces");
        return;
    };
    let sel = sel!(setCollectionBehavior:);
    let Some(m) = cls.instance_method(sel) else { return };
    let _ = ORIGINAL.set(m.implementation());
    unsafe extern "C-unwind" fn set_behavior(this: *mut AnyObject, cmd: Sel, b: usize) {
        let adjusted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            use objc2_app_kit::NSWindowCollectionBehavior as B;
            (b & !B::FullScreenPrimary.0) | B::FullScreenAuxiliary.0
        }))
        .unwrap_or_else(|payload| {
            log_hook_panic("BrowserNativeWidgetWindow.setCollectionBehavior:", payload);
            b
        });
        if let Some(imp) = ORIGINAL.get() {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, usize) = unsafe { std::mem::transmute(*imp) };
            unsafe { f(this, cmd, adjusted) };
        }
    }
    let ours: Imp = unsafe { std::mem::transmute(set_behavior as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, usize)) };
    // Inherited from NSWindow: added on Chrome's class only, so no other window is touched.
    let added = unsafe { objc2::ffi::class_addMethod(cls as *const _ as *mut _, sel, ours, c"v@:Q".as_ptr()) };
    if !added.as_bool() {
        unsafe { m.set_implementation(ours) };
    }
}

/// No page is on screen any more (the last tab closed, an empty space): if the pointer was
/// over the page, the browser window gets its cursor rects back, or its cursors stay off.
pub fn page_left_screen(parent: &NSWindow) {
    if OVER_PAGE.with(|o| o.replace(false)) {
        let _old = PAGE_CURSOR.with(|c| c.try_borrow_mut().ok().and_then(|mut c| c.take()));
        crate::pointer_over_page(false);
        parent.enableCursorRects();
        if let Some(v) = parent.contentView() {
            parent.invalidateCursorRectsForView(&v);
        }
    }
}


impl LointainApplication {
    extern_methods! {
        #[unsafe(method(sharedApplication))]
        fn shared_application() -> Retained<Self>;
    }
}

// ---- Keyboard, switcher & modifier ledger ------------------------------------------------------

/// Creates the shared application as a [`LointainApplication`]. Call before anything else
/// touches `NSApp` (before Rune starts).
/// A ⌘Q key-down, handed to [`crate::quit_key`] before any window (Chromium's page or the menu)
/// sees it. True when it was taken.
fn switcher_page_key(event: &NSEvent) -> bool {
    use objc2_app_kit::{NSEventModifierFlags as M, NSEventType as T};
    let kind = event.r#type();
    if kind == T::KeyUp {
        let code = event.keyCode();
        let is_page = crate::is_page_window(event.windowNumber());
        let drop_it = SWITCHER_KEYUP_GUARD.with(|g| {
            let mut guard = g.get();
            let suppress = guard.take_up(code, is_page);
            g.set(guard);
            suppress
        });
        if drop_it {
            return true;
        }
        if crate::switcher_active() && is_page && crate::is_switcher_key_code(code) {
            return true;
        }
        return false;
    }
    if kind != T::KeyDown {
        return false;
    }
    let win_num = event.windowNumber();
    let active = crate::switcher_active();
    let code = event.keyCode();
    if !crate::is_page_window(win_num) {
        // When the switcher overlay holds focus and consumes Tab/Return/Escape/arrows on KeyDown,
        // record the keyCode so if focus switches to a page before KeyUp arrives, that KeyUp is
        // never leaked into the newly focused page.
        if active && crate::is_switcher_key_code(code) {
            SWITCHER_KEYUP_GUARD.with(|g| {
                let mut guard = g.get();
                guard.record_down(code);
                g.set(guard);
            });
        }
        return false;
    }
    let f = event.modifierFlags();
    let ctrl = f.contains(M::Control);
    let shift = f.contains(M::Shift);
    let cmd_or_alt = f.contains(M::Command) || f.contains(M::Option);
    let ctrl_tab_bound = if !active && code == crate::MAC_VK_TAB && ctrl && !cmd_or_alt {
        let mods = if shift { 4 | 2 } else { 4 };
        matches!(crate::shortcut_for(0x09, mods).as_deref(), Some("tab.next" | "tab.prev"))
    } else {
        false
    };
    let action = crate::classify_switcher_key_down(active, code, ctrl, shift, cmd_or_alt, ctrl_tab_bound);
    let record_consumed = || {
        SWITCHER_KEYUP_GUARD.with(|g| {
            let mut guard = g.get();
            guard.record_down(code);
            g.set(guard);
        });
    };
    match action {
        crate::SwitcherKeyAction::Pass => false,
        crate::SwitcherKeyAction::StartAndStep { reverse } => {
            record_consumed();
            crate::set_switcher_active(true);
            crate::emit_switcher_step(reverse);
            true
        }
        crate::SwitcherKeyAction::Step { reverse } => {
            record_consumed();
            crate::emit_switcher_step(reverse);
            true
        }
        crate::SwitcherKeyAction::Commit => {
            record_consumed();
            crate::set_switcher_active(false);
            crate::emit_switcher_commit();
            true
        }
        crate::SwitcherKeyAction::Cancel => {
            record_consumed();
            crate::set_switcher_active(false);
            crate::emit_switcher_cancel();
            true
        }
    }
}

fn send_synthetic_flags(target: &NSWindow, syn: crate::SyntheticFlags, timestamp: f64) {
    use objc2_app_kit::NSEventModifierFlags as M;
    let mut flags = M::empty();
    if syn.ctrl {
        flags |= M::Control;
    }
    if syn.shift {
        flags |= M::Shift;
    }
    let empty = objc2_foundation::NSString::from_str("");
    let cloned = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        objc2_app_kit::NSEventType::FlagsChanged,
        NSPoint::new(0.0, 0.0),
        flags,
        timestamp,
        target.windowNumber(),
        None,
        &empty,
        &empty,
        false,
        syn.key_code,
    );
    if let Some(ev) = cloned {
        target.sendEvent(&ev);
    }
}

fn current_event_timestamp() -> f64 {
    MainThreadMarker::new()
        .and_then(|mtm| NSApp(mtm).currentEvent())
        .map(|e| e.timestamp())
        .unwrap_or(0.0)
}

/// Applies the per-page `Control`/`Shift` ledger to an incoming `FlagsChanged` event, delivering
/// balanced synthetic keyups to originating page windows and returning `true` when the raw event
/// must be suppressed to avoid leaking an orphan keyup into a page window.
fn handle_modifier_flags_changed(event: &NSEvent) -> bool {
    use objc2_app_kit::NSEventModifierFlags as M;
    let win_num = event.windowNumber();
    let is_page = crate::is_page_window(win_num);
    let f = event.modifierFlags();
    let decision = with_modifier_ledger(|m| {
        m.on_flags_changed(
            win_num,
            is_page,
            event.keyCode(),
            f.contains(M::Control),
            f.contains(M::Shift),
        )
    });
    let ts = event.timestamp();
    for syn in decision.synthesize {
        if let Some(target) = crate::page_window_by_number(syn.target_window) {
            send_synthetic_flags(&target, syn, ts);
        }
    }
    decision.suppress_incoming
}

/// Flushes any held `Control`/`Shift` modifiers directly onto `ns` before hiding it.
pub(crate) fn flush_page_modifiers_on_window(ns: &NSWindow) {
    let items = with_modifier_ledger(|m| m.flush_window(ns.windowNumber()));
    if items.is_empty() {
        return;
    }
    let ts = current_event_timestamp();
    for syn in items {
        send_synthetic_flags(ns, syn, ts);
    }
}

/// Flushes any held `Control`/`Shift` modifiers on page windows other than `keep_window`.
pub(crate) fn flush_other_page_modifiers(keep_window: Option<isize>) {
    let items = with_modifier_ledger(|m| m.flush_other_windows(keep_window));
    if items.is_empty() {
        return;
    }
    let ts = current_event_timestamp();
    for syn in items {
        if let Some(target) = crate::page_window_by_number(syn.target_window) {
            send_synthetic_flags(&target, syn, ts);
        }
    }
}

/// Flushes all held `Control`/`Shift` modifiers and clears consumed switcher keyups when the
/// macOS application resigns active (e.g. user switches to Finder while holding Control/Shift).
fn on_app_resign_active() {
    file_drag_guard::disarm_file_drag();
    tell_command(|h| h.flags(false, false));
    SWITCHER_KEYUP_GUARD.with(|g| g.set(crate::SwitcherKeyupGuard::new()));
    let items = with_modifier_ledger(|m| m.flush_all());
    if items.is_empty() {
        return;
    }
    let ts = current_event_timestamp();
    for syn in items {
        if let Some(target) = crate::page_window_by_number(syn.target_window) {
            send_synthetic_flags(&target, syn, ts);
        }
    }
}

define_class!(
    /// Observes `NSApplicationWillResignActiveNotification` / `NSApplicationDidResignActiveNotification`
    /// so any modifier keys held on a Chromium page are balanced immediately when another macOS app
    /// takes focus (preventing stuck modifiers if the user releases Control/Shift in another app).
    #[unsafe(super(objc2_foundation::NSObject))]
    #[name = "LointainAppLifecycleObserver"]
    struct AppLifecycleObserver;

    impl AppLifecycleObserver {
        #[unsafe(method(applicationWillResignActive:))]
        fn application_will_resign_active(&self, _note: *mut AnyObject) {
            on_app_resign_active();
        }

        #[unsafe(method(applicationDidResignActive:))]
        fn application_did_resign_active(&self, _note: *mut AnyObject) {
            on_app_resign_active();
        }
    }
);

fn listen_for_app_resign_active(app: &NSApplication) {
    use std::sync::OnceLock;
    struct Keep(Retained<AppLifecycleObserver>);
    unsafe impl Send for Keep {}
    unsafe impl Sync for Keep {}
    static OBSERVER: OnceLock<Keep> = OnceLock::new();
    let mut installed = false;
    let obs = OBSERVER.get_or_init(|| {
        installed = true;
        Keep(unsafe { msg_send![<AppLifecycleObserver as objc2::AllocAnyThread>::alloc(), init] })
    });
    if !installed {
        return;
    }
    unsafe {
        let nc = objc2_foundation::NSNotificationCenter::defaultCenter();
        let obs_obj: &AnyObject = &*(Retained::as_ptr(&obs.0) as *const AnyObject);
        let app_obj: &AnyObject = &*(app as *const NSApplication as *const AnyObject);
        nc.addObserver_selector_name_object(
            obs_obj,
            objc2::sel!(applicationWillResignActive:),
            Some(objc2_app_kit::NSApplicationWillResignActiveNotification),
            Some(app_obj),
        );
        nc.addObserver_selector_name_object(
            obs_obj,
            objc2::sel!(applicationDidResignActive:),
            Some(objc2_app_kit::NSApplicationDidResignActiveNotification),
            Some(app_obj),
        );
    }
}

define_class!(
    /// Observes display, backing-scale, geometry, fullscreen, occlusion, and active-Space
    /// notifications on the parent browser window so visible Chromium child windows resync
    /// immediately when moving between monitors or Spaces.
    #[unsafe(super(objc2_foundation::NSObject))]
    #[name = "LointainParentDisplayObserver"]
    struct ParentDisplayObserver;

    impl ParentDisplayObserver {
        #[unsafe(method(windowDidChangeScreen:))]
        fn window_did_change_screen(&self, _note: *mut AnyObject) {
            dispatch_display_trigger("windowDidChangeScreen:", crate::display_sync::DisplayTrigger::ScreenChanged);
        }

        #[unsafe(method(windowDidChangeBackingProperties:))]
        fn window_did_change_backing_properties(&self, _note: *mut AnyObject) {
            dispatch_display_trigger(
                "windowDidChangeBackingProperties:",
                crate::display_sync::DisplayTrigger::BackingPropertiesChanged,
            );
        }

        #[unsafe(method(windowDidMove:))]
        fn window_did_move(&self, _note: *mut AnyObject) {
            dispatch_display_trigger("windowDidMove:", crate::display_sync::DisplayTrigger::MovedOrResized);
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, _note: *mut AnyObject) {
            dispatch_display_trigger("windowDidResize:", crate::display_sync::DisplayTrigger::MovedOrResized);
        }

        #[unsafe(method(windowWillEnterFullScreen:))]
        fn window_will_enter_full_screen(&self, _note: *mut AnyObject) {
            dispatch_display_trigger(
                "windowWillEnterFullScreen:",
                crate::display_sync::DisplayTrigger::WillEnterFullScreen,
            );
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn window_did_enter_full_screen(&self, _note: *mut AnyObject) {
            dispatch_display_trigger(
                "windowDidEnterFullScreen:",
                crate::display_sync::DisplayTrigger::DidEnterFullScreen,
            );
        }

        #[unsafe(method(windowWillExitFullScreen:))]
        fn window_will_exit_full_screen(&self, _note: *mut AnyObject) {
            dispatch_display_trigger(
                "windowWillExitFullScreen:",
                crate::display_sync::DisplayTrigger::WillExitFullScreen,
            );
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_did_exit_full_screen(&self, _note: *mut AnyObject) {
            dispatch_display_trigger(
                "windowDidExitFullScreen:",
                crate::display_sync::DisplayTrigger::DidExitFullScreen,
            );
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn window_did_change_occlusion_state(&self, _note: *mut AnyObject) {
            dispatch_display_trigger(
                "windowDidChangeOcclusionState:",
                crate::display_sync::DisplayTrigger::OcclusionChanged,
            );
        }

        #[unsafe(method(activeSpaceDidChange:))]
        fn active_space_did_change(&self, _note: *mut AnyObject) {
            dispatch_display_trigger(
                "activeSpaceDidChange:",
                crate::display_sync::DisplayTrigger::ActiveSpaceChanged,
            );
        }
    }
);

fn dispatch_display_trigger(hook: &str, trigger: crate::display_sync::DisplayTrigger) {
    if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::on_parent_display_trigger(trigger);
    })) {
        log_hook_panic(hook, payload);
    }
}

/// Registers display, Space, backing-scale, fullscreen, geometry, and occlusion observers for
/// `parent`. Idempotent for the same window number.
pub fn observe_parent_display(parent: &NSWindow) {
    use std::sync::OnceLock;
    struct Keep(Retained<ParentDisplayObserver>);
    unsafe impl Send for Keep {}
    unsafe impl Sync for Keep {}
    static OBSERVER: OnceLock<Keep> = OnceLock::new();
    thread_local! {
        static OBSERVED_PARENT: Cell<Option<isize>> = const { Cell::new(None) };
        static SPACE_OBSERVED: Cell<bool> = const { Cell::new(false) };
    }
    let num = parent.windowNumber();
    if OBSERVED_PARENT.with(|o| o.get()) == Some(num) {
        return;
    }
    let obs = OBSERVER.get_or_init(|| {
        Keep(unsafe { msg_send![<ParentDisplayObserver as objc2::AllocAnyThread>::alloc(), init] })
    });
    let obs_obj: &AnyObject = unsafe { &*(Retained::as_ptr(&obs.0) as *const AnyObject) };
    let parent_obj: &AnyObject = unsafe { &*(parent as *const NSWindow as *const AnyObject) };
    unsafe {
        let nc = objc2_foundation::NSNotificationCenter::defaultCenter();
        if OBSERVED_PARENT.with(|o| o.get().is_some()) {
            nc.removeObserver(obs_obj);
        }
        let notes: [(objc2::runtime::Sel, &objc2_foundation::NSNotificationName); 9] = [
            (objc2::sel!(windowDidChangeScreen:), objc2_app_kit::NSWindowDidChangeScreenNotification),
            (
                objc2::sel!(windowDidChangeBackingProperties:),
                objc2_app_kit::NSWindowDidChangeBackingPropertiesNotification,
            ),
            (objc2::sel!(windowDidMove:), objc2_app_kit::NSWindowDidMoveNotification),
            (objc2::sel!(windowDidResize:), objc2_app_kit::NSWindowDidResizeNotification),
            (
                objc2::sel!(windowWillEnterFullScreen:),
                objc2_app_kit::NSWindowWillEnterFullScreenNotification,
            ),
            (
                objc2::sel!(windowDidEnterFullScreen:),
                objc2_app_kit::NSWindowDidEnterFullScreenNotification,
            ),
            (
                objc2::sel!(windowWillExitFullScreen:),
                objc2_app_kit::NSWindowWillExitFullScreenNotification,
            ),
            (
                objc2::sel!(windowDidExitFullScreen:),
                objc2_app_kit::NSWindowDidExitFullScreenNotification,
            ),
            (
                objc2::sel!(windowDidChangeOcclusionState:),
                objc2_app_kit::NSWindowDidChangeOcclusionStateNotification,
            ),
        ];
        for (sel, name) in notes {
            nc.addObserver_selector_name_object(obs_obj, sel, Some(name), Some(parent_obj));
        }
        if !SPACE_OBSERVED.with(|s| s.replace(true)) {
            let ws_nc = objc2_app_kit::NSWorkspace::sharedWorkspace().notificationCenter();
            ws_nc.addObserver_selector_name_object(
                obs_obj,
                objc2::sel!(activeSpaceDidChange:),
                Some(objc2_app_kit::NSWorkspaceActiveSpaceDidChangeNotification),
                None,
            );
        }
    }
    OBSERVED_PARENT.with(|o| o.set(Some(num)));
}

/// Clears modifier and virtual-fullscreen tracking when a page window is closing.
pub(crate) fn drop_page_modifiers_for_window(window_number: isize) {
    with_modifier_ledger(|m| m.drop_window(window_number));
    VIRTUAL_FS.with(|s| {
        s.borrow_mut().remove(&window_number);
    });
}

fn quit_key(event: &NSEvent) -> bool {
    use objc2_app_kit::{NSEventModifierFlags as M, NSEventType as T};
    if event.r#type() != T::KeyDown {
        return false;
    }
    // The key's letter as typed without modifiers (the layout's Q, as the menu matches it).
    let Some(chars) = event.charactersIgnoringModifiers() else { return false };
    if !chars.to_string().eq_ignore_ascii_case("q") {
        return false;
    }
    let f = event.modifierFlags();
    let mods = [(M::Shift, 2), (M::Control, 4), (M::Option, 8), (M::Command, 128)].iter().filter(|(m, _)| f.contains(*m)).map(|(_, b)| b).sum();
    crate::quit_key('Q' as i32, mods)
}

/// Lointain reads a tab's keys before Chromium does: a key press aimed at a page whose chord
/// keys.toml binds runs that binding here and never reaches Chromium (but for the page-first
/// commands, which wait for the page: `page_first_key`). CEF runs Chrome's runtime,
/// whose own shortcut table claims some chords before the page's key handler (`on_pre_key_event`)
/// sees them (⌥⌘←/→, Chrome's "select the previous/next tab", did nothing in a page), so the
/// browser and Chromium no longer compete for a key. Everything else goes on to Chromium as
/// before, and `on_pre_key_event` still matches what this cannot read (a character keys.toml
/// cannot name, such as ⌘& on AZERTY, by Chromium's key code). Popups, link previews and the
/// extension popup are not tab pages and keep their own handling there; the Ctrl+Tab switcher has
/// already had its turn (`switcher_page_key`). True when it ran a binding.
fn page_shortcut_key(event: &NSEvent) -> bool {
    if event.r#type() != objc2_app_kit::NSEventType::KeyDown || crate::switcher_active() {
        return false;
    }
    let Some((code, mods)) = chord_of(event) else { return false };
    if !crate::is_page_window(event.windowNumber()) {
        return false;
    }
    if crate::shortcut_for(code, mods).is_some_and(|id| crate::page_first(&id)) {
        return page_first_key(event);
    }
    if !crate::page_shortcut(code, mods, event.isARepeat()) {
        return false;
    }
    // Its release would reach the page alone, a keyup with no keydown: drop it too.
    SWITCHER_KEYUP_GUARD.with(|g| {
        let mut guard = g.get();
        guard.record_down(event.keyCode());
        g.set(guard);
    });
    true
}

/// The keys.toml chord of a key event, as (Windows key code, Lointain's modifier bits).
fn chord_of(event: &NSEvent) -> Option<(i32, u32)> {
    use objc2_app_kit::NSEventModifierFlags as M;
    let f = event.modifierFlags();
    let flags = [(M::Shift, 2), (M::Control, 4), (M::Option, 8), (M::Command, 128)].iter().filter(|(m, _)| f.contains(*m)).map(|(_, b)| b).sum();
    let chars = event.charactersIgnoringModifiers().map(|s| s.to_string()).unwrap_or_default();
    lointain_core::keys::Chord::from_mac(event.keyCode(), &chars, flags).map(|c| (c.key.vk(), c.flags()))
}

/// Hands a page-first key straight to the page's view, as AppKit would, but past Chromium's own
/// shortcut table: Chrome keeps some chords from every page (⇧⌘W, ⌥⌘→), and a command given one
/// of those must still reach the page first. False when no view of the page has the keys. The view
/// refuses a key equivalent while its window is not key (a background run): it gets a key press.
fn page_first_key(event: &NSEvent) -> bool {
    let view = MainThreadMarker::new()
        .and_then(|m| event.window(m))
        .and_then(|w| w.firstResponder())
        .and_then(|r| r.downcast::<objc2_app_kit::NSView>().ok());
    let Some(view) = view else { return false };
    if !view.performKeyEquivalent(event) {
        view.keyDown(event);
    }
    true
}

/// The key press behind the native event CEF hands back with a key the page left unused.
pub(crate) fn key_press(os_event: *mut u8) -> Option<crate::KeyPress> {
    // SAFETY: CEF passes the NSEvent it was given, alive for the length of the callback.
    let event = unsafe { os_event.cast::<NSEvent>().as_ref() }?;
    if event.r#type() != objc2_app_kit::NSEventType::KeyDown {
        return None;
    }
    let now = objc2_foundation::NSProcessInfo::processInfo().systemUptime();
    Some(crate::KeyPress { chord: chord_of(event), repeat: event.isARepeat(), pressed: event.timestamp(), now })
}

/// If a tab is in HTML5 fullscreen and plain Escape lands on a non-page window (e.g. the parent
/// browser window somehow regained focus), exit HTML5 fullscreen on that tab instead of dropping
/// the key or letting AppKit act on the parent window.
fn fullscreen_escape_key(event: &NSEvent) -> bool {
    use objc2_app_kit::{NSEventModifierFlags as M, NSEventType as T};
    const MAC_VK_ESCAPE: u16 = 53;
    if event.r#type() != T::KeyDown || event.keyCode() != MAC_VK_ESCAPE {
        return false;
    }
    let f = event.modifierFlags();
    if f.intersects(M::Command | M::Control | M::Option) {
        return false;
    }
    if crate::fullscreen_tab().is_none() || crate::is_page_window(event.windowNumber()) {
        return false;
    }
    crate::exit_html_fullscreen();
    true
}

pub fn install_application() {
    let _ = LointainApplication::shared_application();
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApp(mtm);
    let is_ours = app.isKindOfClass(LointainApplication::class());
    assert!(is_ours, "NSApp was created before Lointain could install its class");
    listen_for_urls();
    listen_for_app_resign_active(&app);
    if let Err(e) = file_drag_guard::install() {
        panic!("failed to install file_drag_guard: {e}");
    }
}

// ---- Floating overlays, app lifecycle & scroll routing -----------------------------------------

fn event_screen_point(event: &NSEvent) -> NSPoint {
    match window_numbered(event.windowNumber()) {
        Some(w) => w.convertPointToScreen(event.locationInWindow()),
        None => NSEvent::mouseLocation(),
    }
}

fn screen_to_parent_top_left(parent: &NSWindow, at: NSPoint) -> Option<(f64, f64)> {
    let content = parent.contentView()?;
    let in_win = parent.convertPointFromScreen(at);
    let local = content.convertPoint_fromView(in_win, None);
    let ch = content.frame().size.height;
    let y = if content.isFlipped() { local.y } else { ch - local.y };
    Some((local.x, y))
}

/// Current pointer position in the main browser window's top-left content coordinates, if any.
pub(crate) fn pointer_in_parent_top_left() -> Option<[f32; 2]> {
    let parent = crate::parent_window()?;
    let (x, y) = screen_to_parent_top_left(&parent, NSEvent::mouseLocation())?;
    Some([x as f32, y as f32])
}

fn nav_history_ns_window() -> Option<Retained<NSWindow>> {
    let num = crate::nav_history_window_number()?;
    let w = window_numbered(num)?;
    w.isVisible().then_some(w)
}

fn pointer_over_nav_history_window(at: NSPoint) -> bool {
    let Some(w) = nav_history_ns_window() else { return false };
    let f = w.frame();
    crate::pointer::inside((at.x, at.y), [f.origin.x, f.origin.y, f.size.width, f.size.height])
}

/// Routes `MouseMoved` into the floating Back/Forward history popover above CEF when CEF is key,
/// and synthesizes `mouseExited:` when the pointer leaves it so the 190ms leave grace fires cleanly.
fn update_nav_history_pointer(event: &NSEvent) -> bool {
    thread_local! {
        static OVER_NAV_HISTORY: Cell<bool> = const { Cell::new(false) };
    }
    let Some(win) = nav_history_ns_window() else {
        OVER_NAV_HISTORY.with(|o| o.set(false));
        return false;
    };
    let at = event_screen_point(event);
    let f = win.frame();
    let inside = crate::pointer::inside((at.x, at.y), [f.origin.x, f.origin.y, f.size.width, f.size.height]);
    let was = OVER_NAV_HISTORY.with(|o| o.replace(inside));
    if inside {
        if OVER_PAGE.with(|o| o.get())
            && let Some(parent) = crate::parent_window()
        {
            page_left_screen(&parent);
        }
        if event.windowNumber() != win.windowNumber() {
            forward_move_only(event, &win, at);
            return true;
        }
    } else if was
        && let Some(v) = win.contentView()
    {
        v.mouseExited(event);
    }
    false
}

fn peek_ns_window() -> Option<Retained<NSWindow>> {
    let num = crate::peek_window_number()?;
    let w = window_numbered(num)?;
    w.isVisible().then_some(w)
}

fn pointer_over_peek_window(at: NSPoint) -> bool {
    let Some(w) = peek_ns_window() else { return false };
    let f = w.frame();
    crate::pointer::inside((at.x, at.y), [f.origin.x, f.origin.y, f.size.width, f.size.height])
}

fn notify_peek_exited(event: &NSEvent) {
    if let Some(w) = peek_ns_window()
        && let Some(v) = w.contentView()
    {
        v.mouseExited(event);
    }
}

fn emit_peek_transition(prev: crate::pointer::PeekRegion, next: crate::pointer::PeekRegion, event: &NSEvent) {
    if prev == crate::pointer::PeekRegion::Card && next != crate::pointer::PeekRegion::Card {
        notify_peek_exited(event);
    }
    let (leave, enter) = crate::pointer::peek_transition(prev, next);
    if let Some(sig) = leave {
        crate::emit_peek(sig);
    }
    if let Some(sig) = enter {
        crate::emit_peek(sig);
    }
}

/// Observes `MouseMoved` while the sidebar is hidden (`PEEK_ZONE` active):
/// - Triggers native 7pt outer-edge hover even while a CEF child `NSWindow` is key.
/// - Routes hover moves into the floating `peek_window` above CEF (never letting CEF underneath
///   steal hover/cursor while the pointer is over the peeking sidebar).
/// - Emits `Event::Peek` ONLY on region transitions (zero work during normal page motion).
/// Returns `true` when this move was forwarded to `peek_window` and must not reach CEF/parent.
fn update_peek_pointer(event: &NSEvent) -> bool {
    let Some(zone) = crate::peek_zone() else { return false };
    if crate::pages_ignore_mouse() {
        return false;
    }
    let Some(parent) = crate::parent_window() else { return false };
    let at = event_screen_point(event);
    let Some(local) = screen_to_parent_top_left(&parent, at) else { return false };
    let buttons_down = NSEvent::pressedMouseButtons() != 0;
    let next = crate::pointer::peek_hit(local, &zone, buttons_down);
    let prev = crate::set_peek_region(next);
    if prev != next {
        emit_peek_transition(prev, next, event);
    }
    if next == crate::pointer::PeekRegion::Card
        && let Some(peek_win) = peek_ns_window()
    {
        // Pointer is over the floating peek sidebar above CEF: ensure the page underneath drops
        // its hover/cursor override and route the move into `peek_window` when CEF is key.
        if OVER_PAGE.with(|o| o.get()) {
            page_left_screen(&parent);
        }
        if event.windowNumber() != peek_win.windowNumber() {
            forward_move_only(event, &peek_win, at);
            return true;
        }
    }
    false
}

/// Rebuilds and sends `MouseMoved` to `target` without applying CEF's cached page cursor.
fn forward_move_only(event: &NSEvent, target: &NSWindow, at: NSPoint) {
    let local = target.convertPointFromScreen(at);
    let moved = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        objc2_app_kit::NSEventType::MouseMoved,
        local,
        event.modifierFlags(),
        event.timestamp(),
        target.windowNumber(),
        None,
        0,
        0,
        0.0,
    );
    if let Some(m) = moved {
        target.sendEvent(&m);
    }
}

/// Suppresses any pending edge reveal if the user drags across the window with a mouse button held.
fn peek_mouse_dragged() {
    let Some(zone) = crate::peek_zone() else { return };
    if zone.card.is_none() && crate::peek_region() == crate::pointer::PeekRegion::Edge {
        crate::set_peek_region(crate::pointer::PeekRegion::Outside);
        crate::emit_peek(crate::PeekSignal::Cancel);
    }
}

/// Reliable leave detection when the pointer exits the browser window or peek panel directly off
/// the screen edge (where no subsequent `MouseMoved` lands inside `parent`).
fn peek_mouse_exited(event: &NSEvent) {
    let Some(zone) = crate::peek_zone() else { return };
    if crate::pages_ignore_mouse() {
        return;
    }
    let prev = crate::peek_region();
    if prev == crate::pointer::PeekRegion::Outside {
        return;
    }
    let Some(parent) = crate::parent_window() else { return };
    let at = NSEvent::mouseLocation();
    let next = match screen_to_parent_top_left(&parent, at) {
        Some(local) => crate::pointer::peek_hit(local, &zone, NSEvent::pressedMouseButtons() != 0),
        None => crate::pointer::PeekRegion::Outside,
    };
    if next != prev {
        crate::set_peek_region(next);
        emit_peek_transition(prev, next, event);
    }
}

/// Immediately dismisses peek (or cancels a pending edge reveal) when clicking anywhere outside
/// the peek card, outer edge trigger, title-strip sidebar toggle, or overlay menus/toasts —
/// including clicks on an already-focused CEF page window.
fn peek_mouse_down(event: &NSEvent) {
    let Some(zone) = crate::peek_zone() else { return };
    let win_num = event.windowNumber();
    if crate::peek_window_number() == Some(win_num) || crate::is_excluded_window(win_num) {
        return;
    }
    let Some(parent) = crate::parent_window() else { return };
    let at = event_screen_point(event);
    let inside_peek_area = screen_to_parent_top_left(&parent, at)
        .is_some_and(|local| crate::pointer::peek_hit(local, &zone, false) != crate::pointer::PeekRegion::Outside);
    if !inside_peek_area {
        if crate::peek_region() != crate::pointer::PeekRegion::Outside {
            let prev = crate::set_peek_region(crate::pointer::PeekRegion::Outside);
            if prev == crate::pointer::PeekRegion::Card {
                notify_peek_exited(event);
            }
        }
        crate::emit_peek(crate::PeekSignal::OutsidePress);
    }
}

/// Whether macOS is currently in a dark appearance (`DarkAqua` / `VibrantDark`).
pub fn system_dark() -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let appearance = NSApp(mtm).effectiveAppearance();
    appearance.name().to_string().contains("Dark")
}

/// Prints every app window (debugging aid, `LOINTAIN_DEBUG=1`).
pub fn dump_windows(tag: &str) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    for w in NSApp(mtm).windows().iter() {
        let f = w.frame();
        let parent = w.parentWindow().map(|p| p.windowNumber());
        if let Some(cv) = w.contentView() {
            let c = cv.frame();
            let sub = cv.subviews();
            let first = sub.firstObject().map(|v| v.frame());
            eprintln!(
                "[win {tag}] #{} content=({:.0},{:.0} {:.0}x{:.0}) first_subview={:?}",
                w.windowNumber(), c.origin.x, c.origin.y, c.size.width, c.size.height,
                first.map(|f| (f.origin.x.round(), f.origin.y.round(), f.size.width.round(), f.size.height.round()))
            );
        }
        eprintln!(
            "[win {tag}] #{} order={} title={:?} vis={} alpha={:.2} frame=({:.0},{:.0} {:.0}x{:.0}) parent={:?} kids={}",
            w.windowNumber(),
            w.orderedIndex(),
            w.title().to_string(),
            w.isVisible(),
            w.alphaValue(),
            f.origin.x, f.origin.y, f.size.width, f.size.height,
            parent,
            w.childWindows().map(|c| c.count()).unwrap_or(0)
        );
    }
}

/// Whether Lointain is the frontmost app.
pub fn app_active() -> bool {
    MainThreadMarker::new().is_some_and(|m| NSApp(m).isActive())
}

/// Makes this process unable to become the active app: no Dock icon, no menu bar, never key.
/// For the trace check, which runs Chromium beside people and agents using the Mac.
pub fn stay_in_background() {
    use objc2_app_kit::NSApplicationActivationPolicy as Policy;
    if let Some(m) = MainThreadMarker::new()
        && NSApp(m).activationPolicy() != Policy::Prohibited
    {
        NSApp(m).setActivationPolicy(Policy::Prohibited);
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowLevelForKey(key: i32) -> i32;
}

/// A window level under the desktop picture's: a window there is drawn, sized and placed as
/// usual, yet the wallpaper covers it on every display. macOS 26 draws the wallpaper one level
/// below `kCGDesktopWindowLevel` (measured), so this leaves some room.
fn under_desktop_level() -> isize {
    const DESKTOP_WINDOW_LEVEL_KEY: i32 = 2; // kCGDesktopWindowLevelKey
    unsafe { CGWindowLevelForKey(DESKTOP_WINDOW_LEVEL_KEY) as isize - 10 }
}

/// Puts every window this process makes (Rune's, Chromium's, AppKit's own) under the desktop
/// picture from the moment it exists, and keeps it there. Behind every other window is not
/// enough: it shows wherever no other window covers it (a second display's bare desktop), and
/// Rune orders its window to the front as it opens. Background runs only, before any window.
pub fn keep_windows_under_desktop() {
    use objc2::ClassType;
    use objc2::runtime::{Imp, Sel};
    use objc2::sel;
    type Init = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, NSRect, usize, usize, Bool) -> *mut AnyObject;
    type SetLevel = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, isize);
    static INIT: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();
    static SET_LEVEL: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();
    if INIT.get().is_some() {
        return;
    }
    let cls = NSWindow::class();
    let (init_sel, level_sel) = (sel!(initWithContentRect:styleMask:backing:defer:), sel!(setLevel:));
    let (Some(init), Some(level)) = (cls.instance_method(init_sel), cls.instance_method(level_sel)) else {
        eprintln!("background: no NSWindow methods to hook; windows may show");
        return;
    };
    unsafe extern "C-unwind" fn set_level(this: *mut AnyObject, cmd: Sel, _asked: isize) {
        if let Some(imp) = SET_LEVEL.get() {
            let f: SetLevel = unsafe { std::mem::transmute(*imp) };
            unsafe { f(this, cmd, under_desktop_level()) };
        }
    }
    unsafe extern "C-unwind" fn init_under(this: *mut AnyObject, cmd: Sel, rect: NSRect, style: usize, backing: usize, defer: Bool) -> *mut AnyObject {
        let Some(imp) = INIT.get() else { return std::ptr::null_mut() };
        let f: Init = unsafe { std::mem::transmute(*imp) };
        let made = unsafe { f(this, cmd, rect, style, backing, defer) };
        if !made.is_null() {
            unsafe { set_level(made, sel!(setLevel:), 0) };
        }
        made
    }
    // The originals first: the hooks read them.
    let _ = INIT.set(init.implementation());
    let _ = SET_LEVEL.set(level.implementation());
    unsafe {
        level.set_implementation(std::mem::transmute::<SetLevel, Imp>(set_level));
        init.set_implementation(std::mem::transmute::<Init, Imp>(init_under));
    }
}

/// A window of this process that is on screen above the desktop picture, if any: a background
/// run must have none.
pub fn window_over_desktop() -> Option<String> {
    let app = NSApp(MainThreadMarker::new()?);
    let under = under_desktop_level();
    app.windows().iter().find(|w| w.isVisible() && w.level() > under).map(|w| format!("#{} {:?} level {}", w.windowNumber(), w.title().to_string(), w.level()))
}

/// Keeps macOS from napping this process (App Nap): an app that is not active and whose windows
/// are all covered gets its timers and network slowed to a crawl after a few seconds, which
/// stalls a background check's steps and its pages. For the whole process; background runs only.
pub fn no_app_nap() {
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
    let token = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
        &NSString::from_str("Lointain live check running in the background"),
    );
    std::mem::forget(token);
}

/// The perf bench's policy: no Dock icon and never the active app, yet its windows can show
/// (behind everyone's, see [`order_back`]) and draw.
pub fn bench_policy() {
    if let Some(m) = MainThreadMarker::new() {
        NSApp(m).setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Accessory);
    }
}

/// Brings Lointain to the front (test runs only).
pub fn activate() {
    if let Some(m) = MainThreadMarker::new() {
        #[allow(deprecated)]
        NSApp(m).activateIgnoringOtherApps(true);
    }
}

/// `LOINTAIN_CURSOR_TRACE=1`: logs every `[NSCursor set]` (which cursor, whether the pointer is
/// over the page, and who called it) to stderr, to find what fights the page's cursor. A run of
/// identical calls prints once, with its count when the next different one comes.
pub mod cursor_trace {
    use std::cell::RefCell;
    use std::sync::OnceLock;
    use std::time::Instant;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2::{ClassType, MainThreadMarker, sel};
    use objc2_app_kit::{NSApp, NSCursor};
    use objc2_foundation::NSThread;

    static ORIGINAL: OnceLock<Imp> = OnceLock::new();

    thread_local! {
        static LAST: RefCell<(String, u32, Option<Instant>)> = const { RefCell::new((String::new(), 0, None)) };
        static START: Instant = Instant::now();
    }

    fn name(cursor: *const AnyObject) -> &'static str {
        if Retained::as_ptr(&NSCursor::arrowCursor()).cast::<AnyObject>() == cursor {
            "arrow"
        } else if Retained::as_ptr(&NSCursor::pointingHandCursor()).cast::<AnyObject>() == cursor {
            "hand"
        } else if Retained::as_ptr(&NSCursor::IBeamCursor()).cast::<AnyObject>() == cursor {
            "ibeam"
        } else {
            "other"
        }
    }

    unsafe extern "C-unwind" fn traced_set(this: *mut AnyObject, cmd: Sel) {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let cursor = name(this);
            let over = super::OVER_PAGE.with(|o| o.get());
            let stack = NSThread::callStackSymbols();
            let frames: Vec<String> = stack
                .iter()
                .skip(1)
                .take(9)
                .map(|s| {
                    // "3   AppKit   0x00000001 -[NSWindow foo] + 12": keep the module and the symbol.
                    let s = s.to_string();
                    let parts: Vec<&str> = s.split_whitespace().collect();
                    let module = parts.get(1).copied().unwrap_or("");
                    let sym = parts.iter().skip(3).copied().collect::<Vec<_>>().join(" ");
                    let sym = sym.split(" + ").next().unwrap_or("").to_string();
                    format!("{module}:{sym}")
                })
                .collect();
            // The event AppKit is handling: which window it was aimed at, and where in it.
            let ev = match MainThreadMarker::new().and_then(|mtm| NSApp(mtm).currentEvent()) {
                None => "no event".to_string(),
                Some(e) => {
                    let kind = e.r#type().0;
                    let win = e.windowNumber();
                    let at = e.locationInWindow();
                    let who = if crate::pages_on_screen().iter().any(|p| p.windowNumber() == win) { "page" } else { "other" };
                    format!("ev={kind} win={who} at=({:.0},{:.0})", at.x, at.y)
                }
            };
            let key = format!("{cursor} over_page={over} {ev} <- {}", frames.join(" < "));
            let now = Instant::now();
            LAST.with(|l| {
                let mut l = l.borrow_mut();
                if l.0 == key {
                    l.1 += 1;
                } else {
                    if l.1 > 1 {
                        eprintln!("cursor:   (x{} until {:.3}s)", l.1, l.2.map_or(0.0, |t| START.with(|s| (t - *s).as_secs_f64())));
                    }
                    let t = START.with(|s| (now - *s).as_secs_f64());
                    eprintln!("cursor: {t:.3}s {key}");
                    *l = (key, 1, None);
                }
                l.2 = Some(now);
            });
        })) {
            super::log_hook_panic("NSCursor.set", payload);
        }
        if let Some(imp) = ORIGINAL.get() {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) = unsafe { std::mem::transmute(*imp) };
            unsafe { f(this, cmd) };
        }
    }

    /// Installs the trace when `LOINTAIN_CURSOR_TRACE` is set. Main thread, once.
    pub fn install() {
        if std::env::var_os("LOINTAIN_CURSOR_TRACE").is_none() || ORIGINAL.get().is_some() {
            return;
        }
        let cls = NSCursor::class();
        let Some(m) = cls.instance_method(sel!(set)) else { return };
        START.with(|_| ());
        let imp: Imp = unsafe { std::mem::transmute(traced_set as unsafe extern "C-unwind" fn(*mut AnyObject, Sel)) };
        let old = unsafe { m.set_implementation(imp) };
        let _ = ORIGINAL.set(old);
        eprintln!("cursor: trace on");
    }
}

// ---- File drag pasteboard guard ----------------------------------------------------------------

/// Source-side AppKit pasteboard guard for Rune `drag_out` file drags.
///
/// Rune's macOS `drag_out` writes `NSPasteboardTypeString` (the absolute local filesystem path)
/// and `NSPasteboardTypeURL` (`file://...`) alongside `NSPasteboardTypeFileURL` on every file
/// `NSPasteboardItem`. When a downloaded file is dragged onto a web page dropzone, Chromium reads
/// `NSPasteboardTypeString` and exposes the user's absolute local path (including username) via
/// `dataTransfer.getData('text/plain')`.
///
/// Swizzling `-[NSView beginDraggingSessionWithItems:event:source:]` applies a strict file-only
/// allowlist (`NSPasteboardTypeFileURL` only, never relying on path string equality — which broke
/// on Unicode filenames like `résumé-été.bin` because `NSURL` decomposes NFC to NFD) *before*
/// AppKit populates the dragging pasteboard. AppKit still bridges `NSPasteboardTypeFileURL` to
/// `NSFilenamesPboardType` for Finder and Chromium's `Files` drop handling, while the drag
/// snapshot (`imageComponentsProvider`) and exact `draggingFrame` stay intact.
///
/// Fail-closed guarantees (with no wall-clock fallback window):
/// - `file_drag::attach` arms a synchronous per-event token cleared unconditionally when
///   `-[LointainApplication sendEvent:]` completes (and on app deactivation).
/// - If an armed download drag arrives with an unexpected `NSDraggingSource` class (e.g. Rune
///   renamed or replaced `RuneDragOutSource`), the guard refuses the drag session cleanly instead
///   of failing open.
/// - If any `RuneDragOutSource` drag carries an unexpected pasteboard writer class (not
///   `NSPasteboardItem`), malformed `items`, or (when armed for a download file drag) lacks a
///   valid `file://` `NSPasteboardTypeFileURL`, the guard refuses the drag session cleanly instead
///   of forwarding unsanitized writers to AppKit.
/// - Non-Rune, unarmed drags (such as Chromium web drags) pass through untouched.
pub(crate) mod file_drag_guard;

/// `LOINTAIN_SWIPE_TRACE=1`: logs where each scroll event goes (the sidebar swipe's live check).
fn swipe_trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("LOINTAIN_SWIPE_TRACE").is_some())
}

/// Tells the browser window where the pointer is, when it rests over the browser UI (not a page,
/// the peek or the history popover). Rune forgets the pointer when its window stops being key
/// (a page took the keys: a click on a tab, a tab closed, a Space switched), and winit tells it
/// again only on the next real move, so without this the row under a still pointer would lose its
/// highlight and its × until the mouse moved.
///
/// Scrolling is no longer the reason: Rune looks the pointer up by itself when a scroll starts.
/// So run 4 of `scripts/check-live-focus.sh`, which only swipes, can pass with this gone: it does
/// not show that hover still works.
pub(super) fn pointer_back_to(parent: &NSWindow) {
    use objc2_app_kit::{NSEventModifierFlags as M, NSEventType as T};
    let at = NSEvent::mouseLocation();
    let f = parent.frame();
    if !crate::pointer::inside((at.x, at.y), [f.origin.x, f.origin.y, f.size.width, f.size.height])
        || page_at(at).is_some()
        || pointer_over_peek_window(at)
        || pointer_over_nav_history_window(at)
    {
        return;
    }
    let Some(view) = parent.contentView() else { return };
    let p = parent.convertPointFromScreen(at);
    let e = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        T::MouseMoved, p, M::empty(), 0.0, parent.windowNumber(), None, 0, 0, 0.0,
    );
    if let Some(e) = e {
        view.mouseMoved(&e);
    }
}

/// Fingers' touchdowns on the trackpad to scroll (`crate::finger_touchdowns`).
pub static TOUCHDOWNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Counts each scroll whose own phase begins (fingers resting or starting to move): never the
/// coasting after a lift, which comes with a momentum phase instead.
fn note_scroll(event: &NSEvent) {
    use objc2_app_kit::NSEventPhase as P;
    if event.phase().intersects(P::MayBegin | P::Began) {
        TOUCHDOWNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Forwards a `ScrollWheel` event aimed at the full-window command-bar/Find overlay to the
/// Chromium page underneath whenever the pointer is outside the floating bar card, so the page
/// keeps scrolling smoothly while the bar stays open.
fn forward_overlay_scroll(event: &NSEvent) -> bool {
    use crate::pointer::{BarScrollLatch, ScrollPhase};
    use objc2_app_kit::NSEventPhase as P;
    thread_local! {
        static LATCH: Cell<BarScrollLatch> = const { Cell::new(BarScrollLatch::new()) };
    }
    let Some(bar_win) = crate::bar_overlay_window() else {
        LATCH.with(|l| l.set(BarScrollLatch::new()));
        return false;
    };
    if event.windowNumber() != bar_win {
        return false;
    }
    let Some(card) = crate::bar_card_rect() else {
        LATCH.with(|l| l.set(BarScrollLatch::new()));
        return false;
    };
    let Some(parent) = crate::parent_window() else { return false };
    let at = event_screen_point(event);
    let Some(local) = screen_to_parent_top_left(&parent, at) else { return false };
    let phase = event.phase();
    let momentum = event.momentumPhase();
    let scroll_phase = if phase.is_empty() && momentum.is_empty() {
        ScrollPhase::Discrete
    } else if phase.intersects(P::MayBegin | P::Began) {
        ScrollPhase::Began
    } else if momentum.intersects(P::Ended | P::Cancelled) || phase.intersects(P::Cancelled) {
        ScrollPhase::Ended
    } else {
        ScrollPhase::Active
    };
    let page = page_at(at);
    let forward = LATCH.with(|l| {
        let mut state = l.get();
        let yes = state.should_forward(local, card, page.is_some(), scroll_phase);
        l.set(state);
        yes
    });
    if !forward {
        return false;
    }
    if let Some(page) = page {
        forward_scroll(event, &page, at);
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::AnyThread;

    /// Chromium sends these to `NSApp` and does not check first: one the class lacks is an
    /// unrecognized selector, and AppKit ends the process (Cancel on "Leave site?" did, 2026-12-20).
    #[test]
    fn the_app_class_answers_every_selector_chromium_sends_to_nsapp() {
        let cls = LointainApplication::class();
        for name in ["cancelTerminate:", "isHandlingSendEvent", "setHandlingSendEvent:", "sendEvent:", "reportException:"] {
            let sel = objc2::runtime::Sel::register(&std::ffi::CString::new(name).unwrap());
            assert!(cls.instance_method(sel).is_some(), "LointainApplication does not answer {name}");
        }
    }

    /// Exercises the remaining `alloc/init` `msg_send!` calls and typed AppKit/Foundation helpers
    /// under debug `objc2` type-encoding verification.
    #[test]
    fn custom_objc_classes_and_helpers_pass_encoding_checks() {
        let handler: Retained<UrlHandler> = unsafe { msg_send![<UrlHandler as objc2::AllocAnyThread>::alloc(), init] };
        assert!(handler.isKindOfClass(UrlHandler::class()));

        let observer: Retained<AppLifecycleObserver> =
            unsafe { msg_send![<AppLifecycleObserver as objc2::AllocAnyThread>::alloc(), init] };
        assert!(observer.isKindOfClass(AppLifecycleObserver::class()));

        let display_observer: Retained<ParentDisplayObserver> =
            unsafe { msg_send![<ParentDisplayObserver as objc2::AllocAnyThread>::alloc(), init] };
        assert!(display_observer.isKindOfClass(ParentDisplayObserver::class()));
        for name in [
            "windowDidChangeScreen:",
            "windowDidChangeBackingProperties:",
            "windowDidMove:",
            "windowDidResize:",
            "windowWillEnterFullScreen:",
            "windowDidEnterFullScreen:",
            "windowWillExitFullScreen:",
            "windowDidExitFullScreen:",
            "windowDidChangeOcclusionState:",
            "activeSpaceDidChange:",
        ] {
            let sel = objc2::runtime::Sel::register(&std::ffi::CString::new(name).unwrap());
            assert!(
                ParentDisplayObserver::class().instance_method(sel).is_some(),
                "ParentDisplayObserver does not answer {name}"
            );
            // Invoke each selector with a null notification to confirm panic-safe dispatch when
            // no parent window is attached.
            let _: *mut AnyObject = unsafe { msg_send![&*display_observer, performSelector: sel, withObject: std::ptr::null::<AnyObject>()] };
        }

        let name = objc2_foundation::NSString::from_str("LointainTestNotification");
        let note = unsafe { NSNotification::notificationWithName_object(&name, Some(&*handler)) };
        assert_eq!(note.name().to_string(), "LointainTestNotification");

        let stack = objc2_foundation::NSThread::callStackSymbols();
        assert!(stack.count() > 0);
    }

    /// Verifies that a Rust panic inside a swizzled Objective-C hook is contained via
    /// `catch_unwind` and falls back to the original IMP rather than unwinding across AppKit.
    #[test]
    fn swizzled_hook_contains_rust_panic_and_falls_back_to_original_imp() {
        use std::sync::OnceLock;
        use std::sync::atomic::{AtomicBool, Ordering};
        use objc2::runtime::{Imp, Sel};
        use objc2::sel;

        static ORIG_IMP: OnceLock<Imp> = OnceLock::new();
        static ORIG_CALLED: AtomicBool = AtomicBool::new(false);

        define_class!(
            #[unsafe(super(objc2_foundation::NSObject))]
            #[name = "LointainPanicBoundaryTarget"]
            struct PanicBoundaryTarget;

            impl PanicBoundaryTarget {
                #[unsafe(method(probeHook))]
                fn probe_hook(&self) -> Bool {
                    ORIG_CALLED.store(true, Ordering::SeqCst);
                    Bool::YES
                }
            }
        );

        unsafe extern "C-unwind" fn panicking_swizzle(this: *mut AnyObject, cmd: Sel) -> Bool {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Bool {
                panic!("simulated panic in swizzled ObjC hook");
            }));
            match result {
                Ok(val) => val,
                Err(payload) => {
                    log_hook_panic("LointainPanicBoundaryTarget.probeHook", payload);
                    ORIG_IMP.get().is_some_and(|imp| {
                        let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool = unsafe { std::mem::transmute(*imp) };
                        unsafe { f(this, cmd) }.as_bool()
                    }).into()
                }
            }
        }

        let cls = PanicBoundaryTarget::class();
        let original = replace(cls, sel!(probeHook), panicking_swizzle).expect("probeHook method");
        let _ = ORIG_IMP.set(original);

        let obj: Retained<PanicBoundaryTarget> =
            unsafe { msg_send![<PanicBoundaryTarget as objc2::AllocAnyThread>::alloc(), init] };
        let res: Bool = unsafe { msg_send![&*obj, probeHook] };
        assert!(res.as_bool(), "swizzled hook must fall back to original IMP after catching panic");
        assert!(ORIG_CALLED.load(Ordering::SeqCst), "original IMP must have been called on panic fallback");
    }

    #[test]
    fn page_cursor_apply_allows_reentrant_mutation_during_set() {
        thread_local! {
            static SET_CALLS: Cell<usize> = const { Cell::new(0) };
        }

        define_class!(
            #[unsafe(super(NSCursor))]
            #[name = "LointainTestReentrantCursor"]
            struct ReentrantCursor;

            impl ReentrantCursor {
                #[unsafe(method(set))]
                fn set_cursor(&self) {
                    let n = SET_CALLS.with(|c| {
                        let next = c.get() + 1;
                        c.set(next);
                        next
                    });
                    if n == 1 {
                        // Re-entrantly clear and replace `PAGE_CURSOR` while `[cursor set]` is on
                        // the stack. Holding `PAGE_CURSOR.borrow()` across `cursor.set()`
                        // would panic here with `BorrowMutError`.
                        let _ = PAGE_CURSOR.with(|c| c.borrow_mut().take());
                        let replacement: Retained<ReentrantCursor> =
                            unsafe { msg_send![<ReentrantCursor as objc2::AllocAnyThread>::alloc(), init] };
                        page_cursor(Retained::as_ptr(&replacement) as *mut AnyObject);
                    }
                }
            }
        );

        SET_CALLS.with(|c| c.set(0));
        OVER_PAGE.with(|o| o.set(true));
        let cursor: Retained<ReentrantCursor> =
            unsafe { msg_send![<ReentrantCursor as objc2::AllocAnyThread>::alloc(), init] };
        let _ = PAGE_CURSOR.with(|c| c.borrow_mut().replace(Retained::into_super(cursor)));

        force_apply_page_cursor();
        assert!(SET_CALLS.with(|c| c.get()) >= 1, "expected -[ReentrantCursor set] to run");

        // Also test `apply_page_cursor()` directly with a fresh re-entrant cursor.
        SET_CALLS.with(|c| c.set(0));
        let cursor2: Retained<ReentrantCursor> =
            unsafe { msg_send![<ReentrantCursor as objc2::AllocAnyThread>::alloc(), init] };
        page_cursor(Retained::as_ptr(&cursor2) as *mut AnyObject);
        assert!(SET_CALLS.with(|c| c.get()) >= 1, "expected apply_page_cursor to invoke set without panic");

        // Clean up thread-local state.
        OVER_PAGE.with(|o| o.set(false));
        let _ = PAGE_CURSOR.with(|c| c.borrow_mut().take());
    }

    #[derive(Default)]
    struct TestFsWindowIvars {
        // Mirrors `NSWindow.delegate` (weak/assign, unretained raw pointer).
        delegate: Cell<*mut AnyObject>,
    }

    define_class!(
        #[unsafe(super(objc2_foundation::NSObject))]
        #[ivars = TestFsWindowIvars]
        struct TestFsWindow;

        impl TestFsWindow {
            #[unsafe(method(delegate))]
            fn delegate(&self) -> *mut AnyObject {
                self.ivars().delegate.get()
            }
        }
    );

    struct FsTestLog {
        will_enter: Cell<usize>,
        did_enter: Cell<usize>,
        will_exit: Cell<usize>,
        did_exit: Cell<usize>,
        deallocated: Cell<bool>,
        clear_on_will: bool,
        owner: std::cell::RefCell<Option<Retained<TestFsDelegate>>>,
    }

    impl FsTestLog {
        fn new(clear_on_will: bool) -> std::rc::Rc<Self> {
            std::rc::Rc::new(Self {
                will_enter: Cell::new(0),
                did_enter: Cell::new(0),
                will_exit: Cell::new(0),
                did_exit: Cell::new(0),
                deallocated: Cell::new(false),
                clear_on_will,
                owner: std::cell::RefCell::new(None),
            })
        }
    }

    struct TestFsDelegateIvars {
        window: Retained<TestFsWindow>,
        log: std::rc::Rc<FsTestLog>,
    }

    impl Drop for TestFsDelegateIvars {
        fn drop(&mut self) {
            self.log.deallocated.set(true);
        }
    }

    define_class!(
        #[unsafe(super(objc2_foundation::NSObject))]
        #[ivars = TestFsDelegateIvars]
        struct TestFsDelegate;

        impl TestFsDelegate {
            #[unsafe(method(windowWillEnterFullScreen:))]
            fn window_will_enter(&self, _note: &AnyObject) {
                self.ivars().log.will_enter.set(self.ivars().log.will_enter.get() + 1);
                if self.ivars().log.clear_on_will {
                    self.ivars().window.ivars().delegate.set(std::ptr::null_mut());
                    // Drop the owner's sole strong reference while inside `Will`; the caller's
                    // `Retained` must keep `self` alive until `Will` returns, then deallocate it
                    // before the `Did` phase.
                    let _ = self.ivars().log.owner.borrow_mut().take();
                }
            }

            #[unsafe(method(windowDidEnterFullScreen:))]
            fn window_did_enter(&self, _note: &AnyObject) {
                self.ivars().log.did_enter.set(self.ivars().log.did_enter.get() + 1);
            }

            #[unsafe(method(windowWillExitFullScreen:))]
            fn window_will_exit(&self, _note: &AnyObject) {
                self.ivars().log.will_exit.set(self.ivars().log.will_exit.get() + 1);
                if self.ivars().log.clear_on_will {
                    self.ivars().window.ivars().delegate.set(std::ptr::null_mut());
                    let _ = self.ivars().log.owner.borrow_mut().take();
                }
            }

            #[unsafe(method(windowDidExitFullScreen:))]
            fn window_did_exit(&self, _note: &AnyObject) {
                self.ivars().log.did_exit.set(self.ivars().log.did_exit.get() + 1);
            }
        }
    );

    fn make_fs_test_pair(clear_on_will: bool) -> (Retained<TestFsWindow>, std::rc::Rc<FsTestLog>) {
        let win: Retained<TestFsWindow> = {
            let this = TestFsWindow::alloc().set_ivars(TestFsWindowIvars::default());
            unsafe { msg_send![super(this), init] }
        };
        let log = FsTestLog::new(clear_on_will);
        let delegate: Retained<TestFsDelegate> = {
            let this = TestFsDelegate::alloc().set_ivars(TestFsDelegateIvars {
                window: win.clone(),
                log: log.clone(),
            });
            unsafe { msg_send![super(this), init] }
        };
        win.ivars().delegate.set(Retained::as_ptr(&delegate) as *mut AnyObject);
        *log.owner.borrow_mut() = Some(delegate);
        (win, log)
    }

    #[test]
    fn deliver_fs_notes_skips_did_when_will_clears_and_deallocates_delegate() {
        for entering in [true, false] {
            objc2::rc::autoreleasepool(|_| {
                let (win, log) = make_fs_test_pair(true);
                let win_obj: &AnyObject = unsafe { &*(Retained::as_ptr(&win) as *const AnyObject) };
                deliver_fs_notes_for_window(win_obj, entering);

                assert!(log.deallocated.get(), "delegate should have been deallocated after Will (entering={entering})");
                if entering {
                    assert_eq!(log.will_enter.get(), 1);
                    assert_eq!(log.did_enter.get(), 0);
                } else {
                    assert_eq!(log.will_exit.get(), 1);
                    assert_eq!(log.did_exit.get(), 0);
                }
            });
        }
    }

    #[test]
    fn deliver_fs_notes_delivers_both_will_and_did_when_delegate_stays_alive() {
        for entering in [true, false] {
            objc2::rc::autoreleasepool(|_| {
                let (win, log) = make_fs_test_pair(false);
                let win_obj: &AnyObject = unsafe { &*(Retained::as_ptr(&win) as *const AnyObject) };
                deliver_fs_notes_for_window(win_obj, entering);

                assert!(!log.deallocated.get());
                if entering {
                    assert_eq!(log.will_enter.get(), 1);
                    assert_eq!(log.did_enter.get(), 1);
                } else {
                    assert_eq!(log.will_exit.get(), 1);
                    assert_eq!(log.did_exit.get(), 1);
                }
                win.ivars().delegate.set(std::ptr::null_mut());
                let _ = log.owner.borrow_mut().take();
                assert!(log.deallocated.get());
            });
        }
    }
}
