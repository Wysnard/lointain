//! The macOS side: an `NSApplication` subclass Chromium accepts, a main-queue pump, and the
//! child-window plumbing that keeps each tab's window glued to the page slot.
#![allow(unsafe_code)]

use std::cell::Cell;
use std::ffi::c_void;

use cef::application_mac::{CefAppProtocol, CrAppControlProtocol, CrAppProtocol};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{ClassType, DefinedClass, MainThreadMarker, define_class, extern_methods, msg_send};
use objc2_app_kit::{NSApp, NSApplication, NSColor, NSEvent, NSView, NSWindow, NSWindowOrderingMode};
use objc2_foundation::{NSPoint, NSRect, NSSize};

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
    if urls.is_null() {
        return;
    }
    let urls = unsafe { &*urls };
    for url in urls.iter() {
        if let Some(s) = url.absoluteString() {
            crate::opened_url(s.to_string());
        }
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
    let delegate: *const objc2::runtime::AnyObject = unsafe { msg_send![app, delegate] };
    if delegate.is_null() {
        return;
    }
    unsafe {
        let cls = object_getClass(delegate);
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
            }
            let was = self.ivars().handling_send_event.get();
            if !was.as_bool() {
                self.ivars().handling_send_event.set(Bool::YES);
            }
            let _: () = unsafe { msg_send![super(self), sendEvent: event] };
            if !was.as_bool() {
                self.ivars().handling_send_event.set(Bool::NO);
            }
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
}

/// Pointer moves the browser window received while the pointer was over the page (dropped).
pub static MOVES_DROPPED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The pointer moved. The page is a child window over the browser window, and AppKit hands
/// the browser window moves (and applies its cursor rects) as if the page were not there: Rune
/// then hit-tests and redraws for a pointer that is on the page, and its cursor fights the
/// page's (the hand over a link flickers back to an arrow, or stays a hand off a link). So while
/// the pointer is over the page, the browser window's cursor rects are off, it is told the
/// pointer left, and moves aimed at it are dropped. True when this move is dropped.
fn pointer_moved(event: &NSEvent) -> bool {
    if crate::pages_ignore_mouse() {
        return false;
    }
    // Where this move happened (not where the pointer is by now), in screen points.
    let at = match window_numbered(event.windowNumber()) {
        Some(w) => w.convertPointToScreen(event.locationInWindow()),
        None => NSEvent::mouseLocation(),
    };
    // With a split, the page under the pointer (off both, either one: the step says "not over").
    let Some(page) = page_at(at).or_else(|| crate::pages_on_screen().into_iter().next()) else {
        return false;
    };
    let f = page.frame();
    let Some(parent) = page.parentWindow() else { return false };
    let was = OVER_PAGE.with(|o| o.get());
    let step = crate::pointer::step(was, (at.x, at.y), [f.origin.x, f.origin.y, f.size.width, f.size.height], event.windowNumber() == parent.windowNumber());
    OVER_PAGE.with(|o| o.set(step.over));
    if let Some(over) = step.crossed {
        crate::pointer_over_page(over);
        let view = parent.contentView();
        unsafe {
            if over {
                parent.disableCursorRects();
            } else {
                parent.enableCursorRects();
            }
            if let Some(v) = &view {
                if over {
                    let _: () = msg_send![&**v, mouseExited: event];
                } else {
                    parent.invalidateCursorRectsForView(v);
                    let _: () = msg_send![&**v, mouseEntered: event];
                }
            }
        }
    }
    if step.drop {
        MOVES_DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // AppKit aims moves at the key window: while the browser UI is key the page would get
        // none, and show no hover. Hand it the move, in its own window's coordinates.
        if !page.isKeyWindow() {
            forward_move(event, &page, at);
        }
    }
    step.drop
}

thread_local! {
    /// The cursor the shown page last asked for (an `NSCursor`, retained).
    static PAGE_CURSOR: std::cell::RefCell<Option<Retained<AnyObject>>> = const { std::cell::RefCell::new(None) };
}

/// The page asked for `cursor` (an `NSCursor*`, from CEF's `on_cursor_change`). Chromium sets it
/// only while the page's window is key; while the browser UI is key (the person clicked the
/// sidebar) and the pointer is over the page, the app sets it, so a link still shows the hand.
pub fn page_cursor(cursor: *mut AnyObject) {
    let Some(cursor) = (unsafe { Retained::retain(cursor) }) else { return };
    PAGE_CURSOR.with(|c| *c.borrow_mut() = Some(cursor));
    apply_page_cursor();
}

fn apply_page_cursor() {
    if LEGACY_POINTER.with(|l| *l) || crate::pages_ignore_mouse() || !OVER_PAGE.with(|o| o.get()) {
        return;
    }
    if page_at(NSEvent::mouseLocation()).is_some_and(|p| p.isKeyWindow()) {
        return;
    }
    PAGE_CURSOR.with(|c| {
        if let Some(cursor) = &*c.borrow() {
            let _: () = unsafe { msg_send![&**cursor, set] };
        }
    });
}

/// The same pointer move, rebuilt for `page` (at `at`, screen points) and sent to it.
fn forward_move(event: &NSEvent, page: &NSWindow, at: NSPoint) {
    let local = page.convertPointFromScreen(at);
    let moved: Option<Retained<NSEvent>> = unsafe {
        msg_send![NSEvent::class(), mouseEventWithType: objc2_app_kit::NSEventType::MouseMoved,
            location: local,
            modifierFlags: event.modifierFlags(),
            timestamp: event.timestamp(),
            windowNumber: page.windowNumber(),
            context: std::ptr::null_mut::<AnyObject>(),
            eventNumber: 0isize,
            clickCount: 0isize,
            pressure: 0.0f32]
    };
    if let Some(m) = moved {
        page.sendEvent(&m);
    }
    apply_page_cursor();
}

/// An enter, exit or cursor update aimed at the browser window while the pointer is over the
/// page: true when it is dropped (see [`crate::pointer::drop_crossing`]).
fn crossing_over_page(event: &NSEvent) -> bool {
    if crate::pages_ignore_mouse() {
        return false;
    }
    let at = NSEvent::mouseLocation();
    let Some(page) = page_at(at) else { return false };
    let Some(parent) = page.parentWindow() else { return false };
    let f = page.frame();
    crate::pointer::drop_crossing((at.x, at.y), [f.origin.x, f.origin.y, f.size.width, f.size.height], event.windowNumber() == parent.windowNumber())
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
    thread_local! {
        /// The class `isMainWindow` was replaced on, and its own implementation.
        static DONE: Cell<Option<(&'static AnyClass, Imp)>> = const { Cell::new(None) };
    }
    if std::env::var("LOINTAIN_POINTER").is_ok_and(|v| v == "legacy") || DONE.with(|d| d.get()).is_some() {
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
        let own = DONE.with(|d| d.get()).is_some_and(|(_, imp)| {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool = unsafe { std::mem::transmute(imp) };
            unsafe { f(this, cmd) }.as_bool()
        });
        let w: &NSWindow = unsafe { &*(this as *const NSWindow) };
        Bool::new(own || w.parentWindow().is_some_and(|p| p.isMainWindow()))
    }
    /// A page (a child window) never becomes main itself: the browser window stays main, so its
    /// close, minimise and zoom buttons keep their colour while the page has the keys.
    unsafe extern "C-unwind" fn can_become_main(this: *mut AnyObject, cmd: Sel) -> Bool {
        let w: &NSWindow = unsafe { &*(this as *const NSWindow) };
        if w.parentWindow().is_some() {
            return Bool::NO;
        }
        CAN_MAIN.with(|c| c.get()).is_some_and(|imp| {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool = unsafe { std::mem::transmute(imp) };
            unsafe { f(this, cmd) }.as_bool()
        }).into()
    }
    thread_local! {
        static CAN_MAIN: Cell<Option<Imp>> = const { Cell::new(None) };
    }
    let Some(original) = replace(cls, sel!(isMainWindow), is_main as unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool) else { return };
    DONE.with(|d| d.set(Some((cls, original))));
    CAN_MAIN.with(|c| c.set(replace(cls, sel!(canBecomeMainWindow), can_become_main as unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool)));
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

/// No page is on screen any more (the last tab closed, an empty space): if the pointer was
/// over the page, the browser window gets its cursor rects back, or its cursors stay off.
pub fn page_left_screen(parent: &NSWindow) {
    if OVER_PAGE.with(|o| o.replace(false)) {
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

/// Creates the shared application as a [`LointainApplication`]. Call before anything else
/// touches `NSApp` (before Rune starts).
/// A ⌘Q key-down, handed to [`crate::quit_key`] before any window (Chromium's page or the menu)
/// sees it. True when it was taken.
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

pub fn install_application() {
    let _ = LointainApplication::shared_application();
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApp(mtm);
    let is_ours: bool = unsafe { msg_send![&*app, isKindOfClass: LointainApplication::class()] };
    assert!(is_ours, "NSApp was created before Lointain could install its class");
    listen_for_urls();
}

// libdispatch: run work on the main queue, now or after a delay.
#[repr(C)]
struct DispatchQueue {
    _p: [u8; 0],
}
unsafe extern "C" {
    static _dispatch_main_q: DispatchQueue;
    fn dispatch_async_f(queue: *const DispatchQueue, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_after_f(when: u64, queue: *const DispatchQueue, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_time(when: u64, delta: i64) -> u64;
}

/// Runs `work` on the main thread after `delay_ms` (0 = as soon as the run loop turns).
pub fn on_main_after(delay_ms: i64, work: extern "C" fn(*mut c_void)) {
    unsafe {
        let q = &raw const _dispatch_main_q;
        if delay_ms <= 0 {
            dispatch_async_f(q, std::ptr::null_mut(), work);
        } else {
            dispatch_after_f(dispatch_time(0, delay_ms * 1_000_000), q, std::ptr::null_mut(), work);
        }
    }
}

/// The main Rune window: the first visible window that is not one of ours.
pub fn main_window(exclude: &[*const NSWindow]) -> Option<Retained<NSWindow>> {
    let mtm = MainThreadMarker::new()?;
    let app = NSApp(mtm);
    let windows = app.windows();
    let mut best = None;
    // The browser window is titled "Lointain"; panels (the command bar) and page windows never are.
    for w in windows.iter() {
        if w.title().to_string() == "Lointain" && !exclude.contains(&Retained::as_ptr(&w)) {
            return Some(w);
        }
    }
    for w in windows.iter() {
        let p = Retained::as_ptr(&w);
        let panel: bool = unsafe { msg_send![&*w, isKindOfClass: objc2::class!(NSPanel)] };
        if exclude.contains(&p) || w.parentWindow().is_some() || panel {
            continue;
        }
        if w.isVisible() {
            return Some(w);
        }
        best.get_or_insert(w);
    }
    best
}

/// The `NSWindow` holding a CEF window handle (an `NSView` on macOS).
pub fn window_of_view(view: *mut c_void) -> Option<Retained<NSWindow>> {
    if view.is_null() {
        return None;
    }
    let view: &NSView = unsafe { &*(view as *const NSView) };
    view.window()
}

/// Makes `child` a borderless, rounded child of `parent` that moves with it.
pub fn adopt(parent: &NSWindow, child: &NSWindow, radius: f64) {
    unsafe {
        child.setOpaque(false);
        child.setBackgroundColor(Some(&NSColor::clearColor()));
        child.setHasShadow(false);
        child.setMovable(false);
        child.setMovableByWindowBackground(false);
        if let Some(view) = child.contentView() {
            view.setWantsLayer(true);
            if let Some(layer) = view.layer() {
                let _: () = msg_send![&*layer, setCornerRadius: radius];
                let _: () = msg_send![&*layer, setMasksToBounds: true];
            }
        }
        // Keep the child out of Mission Control, the Window menu and window cycling.
        let _: () = msg_send![child, setExcludedFromWindowsMenu: true];
        parent.addChildWindow_ordered(child, NSWindowOrderingMode::Above);
    }
    page_follows_main(child);
}

/// Gives a child window the system's drop shadow (popups float; pages sit flat in their card).
pub fn set_shadow(child: &NSWindow, on: bool) {
    child.setHasShadow(on);
}

pub fn set_radius(child: &NSWindow, radius: f64) {
    unsafe {
        if let Some(view) = child.contentView()
            && let Some(layer) = view.layer()
        {
            let _: () = msg_send![&*layer, setCornerRadius: radius];
        }
    }
}

/// Places `child` over `rect` (points, top-left origin, relative to `parent`'s content area).
/// Where `rect` (points, top-left origin, in `parent`'s content view) is on screen, in the
/// top-left-origin screen coordinates CEF's `Window::set_bounds` takes.
///
/// Rune's content view is flipped (y grows downward), so `rect` goes in as is; a view that is
/// not flipped gets y measured from the bottom. Getting this wrong went unnoticed while the
/// page's top and bottom margins were equal (sidebar shown), and put the page 30 pt too high
/// once the sidebar collapsed.
pub fn screen_rect(parent: &NSWindow, rect: [f64; 4]) -> Option<[f64; 4]> {
    let [x, y, w, h] = rect;
    let content = parent.contentView()?;
    let ch = content.frame().size.height;
    let ly = if content.isFlipped() { y } else { ch - y - h };
    let local = NSRect::new(NSPoint::new(x, ly), NSSize::new(w.max(1.0), h.max(1.0)));
    let in_window = content.convertRect_toView(local, None);
    let s = parent.convertRectToScreen(in_window);
    let mtm = MainThreadMarker::new()?;
    let primary_h = objc2_app_kit::NSScreen::screens(mtm).firstObject()?.frame().size.height;
    Some([s.origin.x, primary_h - s.origin.y - s.size.height, s.size.width, s.size.height])
}

/// Shows or hides a tab window. Hiding orders it out (which also detaches it from the browser
/// window, so [`adopt`] puts it back when it is shown): macOS then reports it occluded and
/// Chromium treats the page as hidden, so a tab you left stops drawing frames, reports
/// `document.hidden`, and holds its permission prompts until you come back.
pub fn set_visible(child: &NSWindow, visible: bool) {
    child.setAlphaValue(if visible { 1.0 } else { 0.0 });
    child.setIgnoresMouseEvents(!visible);
    if !visible {
        if let Some(parent) = child.parentWindow() {
            parent.removeChildWindow(child);
        }
        child.orderOut(None);
    }
    // Chromium's own prompts (permission asks, the download bubble) are child windows of the
    // tab's window: they go with it, so a prompt never floats over another tab or space.
    if let Some(kids) = child.childWindows() {
        for k in kids.iter() {
            set_visible(&k, visible);
        }
    }
}

pub fn set_alpha(child: &NSWindow, a: f64) {
    child.setAlphaValue(a);
}

/// Makes a page window (and any child windows hung on it) ignore mouse events (`true`), or take
/// them again (`false`). Used while a tab is dragged from the sidebar so AppKit hit-testing
/// (`windowNumberAtPoint:`) sees the browser window underneath instead of Chromium's child window.
pub fn set_ignores_mouse(child: &NSWindow, ignore: bool) {
    child.setIgnoresMouseEvents(ignore);
    if let Some(kids) = child.childWindows() {
        for k in kids.iter() {
            set_ignores_mouse(&k, ignore);
        }
    }
}

pub fn focus(window: &NSWindow) {
    window.makeKeyWindow();
}

pub fn is_key(window: &NSWindow) -> bool {
    window.isKeyWindow()
}

pub fn close(window: &NSWindow) {
    if let Some(parent) = window.parentWindow() {
        parent.removeChildWindow(window);
    }
}

pub fn ptr(w: &NSWindow) -> *const NSWindow {
    w as *const NSWindow
}

#[allow(dead_code)]
fn _unused(_: &AnyObject) {}

/// The `NSWindow` with this window number, if it is ours.
pub fn window_numbered(number: isize) -> Option<Retained<NSWindow>> {
    let mtm = MainThreadMarker::new()?;
    NSApp(mtm).windowWithWindowNumber(number)
}

/// Lays `overlay` over `parent`'s whole content area, above every page window, and gives it
/// the keyboard. With `visible` false, detaches it again.
pub fn overlay(parent: &NSWindow, overlay: &NSWindow, visible: bool) {
    if let Some(p) = overlay.parentWindow() {
        p.removeChildWindow(overlay);
    }
    if !visible {
        overlay.orderOut(None);
        return;
    }
    if let Some(content) = parent.contentView() {
        let r = content.convertRect_toView(content.bounds(), None);
        overlay.setFrame_display(parent.convertRectToScreen(r), false);
    }
    overlay.setAlphaValue(1.0);
    unsafe { parent.addChildWindow_ordered(overlay, NSWindowOrderingMode::Above) };
    overlay.makeKeyAndOrderFront(None);
}

/// Lays a click-through drag overlay above every page window without taking keyboard focus, so a
/// dragged tab card can float freely out of the sidebar over live web pages while the browser
/// window keeps tracking the pointer drag.
pub fn drag_overlay(parent: &NSWindow, overlay: &NSWindow, visible: bool) {
    if let Some(p) = overlay.parentWindow() {
        p.removeChildWindow(overlay);
    }
    if !visible {
        overlay.orderOut(None);
        return;
    }
    if let Some(content) = parent.contentView() {
        let r = content.convertRect_toView(content.bounds(), None);
        overlay.setFrame_display(parent.convertRectToScreen(r), false);
    }
    overlay.setHasShadow(false);
    overlay.setIgnoresMouseEvents(true);
    overlay.setAlphaValue(1.0);
    unsafe {
        let _: () = msg_send![overlay, setExcludedFromWindowsMenu: true];
        parent.addChildWindow_ordered(overlay, NSWindowOrderingMode::Above);
    }
}

/// Places a non-activating toast overlay panel tightly at `rect` (points, top-left origin in
/// `parent`'s content area) above every page window, without stealing keyboard focus. The panel
/// uses native rounded corner clipping + system shadow (`MacWindowOptions::corner_radius` +
/// `shadow(true)`), so its frame matches the pill's exact bounds and clicks/scrolls anywhere
/// outside the pill go straight to Chromium. `setBecomesKeyOnlyIfNeeded: true` ensures clicking
/// `×` or an action button never makes the toast panel key.
pub fn toast_overlay(parent: &NSWindow, overlay: &NSWindow, rect: Option<[f64; 4]>) {
    let Some([x, y, w, h]) = rect else {
        if let Some(p) = overlay.parentWindow() {
            p.removeChildWindow(overlay);
        }
        overlay.orderOut(None);
        return;
    };
    if let Some(content) = parent.contentView() {
        let ch = content.frame().size.height;
        let ly = if content.isFlipped() { y } else { ch - y - h };
        let local = NSRect::new(NSPoint::new(x, ly), NSSize::new(w.max(1.0), h.max(1.0)));
        let in_window = content.convertRect_toView(local, None);
        let screen = parent.convertRectToScreen(in_window);
        overlay.setFrame_display(screen, true);
    }
    overlay.setHasShadow(true);
    overlay.setIgnoresMouseEvents(false);
    overlay.setAlphaValue(1.0);
    unsafe {
        let _: () = msg_send![overlay, setExcludedFromWindowsMenu: true];
        let responds: bool = msg_send![overlay, respondsToSelector: objc2::sel!(setBecomesKeyOnlyIfNeeded:)];
        if responds {
            let _: () = msg_send![overlay, setBecomesKeyOnlyIfNeeded: true];
        }
        // Re-attach on every call so showing/adopting a newly switched page window never buries
        // the toast panel beneath the page.
        if let Some(p) = overlay.parentWindow() {
            p.removeChildWindow(overlay);
        }
        parent.addChildWindow_ordered(overlay, NSWindowOrderingMode::Above);
    }
    overlay.orderFront(None);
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
            "[win {tag}] #{} title={:?} vis={} alpha={:.2} frame=({:.0},{:.0} {:.0}x{:.0}) parent={:?} kids={}",
            w.windowNumber(),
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

/// Shows `w` behind every other window, without making it key or the app active.
pub fn order_back(w: &NSWindow) {
    w.setAlphaValue(1.0);
    w.setIgnoresMouseEvents(true);
    w.orderWindow_relativeTo(NSWindowOrderingMode::Below, 0);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateScrollWheelEvent2(source: *const c_void, units: u32, wheel_count: u32, wheel1: i32, wheel2: i32, wheel3: i32) -> *mut c_void;
    fn CGEventSetLocation(event: *mut c_void, at: NSPoint);
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    fn CFRelease(cf: *const c_void);
    fn CGEventCreateMouseEvent(source: *const c_void, kind: u32, at: NSPoint, button: u32) -> *mut c_void;
    fn CGEventPost(tap: u32, event: *mut c_void);
}

/// Queues a pointer move for the browser window (`page`'s parent) at `at` (points from `page`'s
/// content top-left), as AppKit hands it one while the pointer is over the page: the path the
/// cursor fix guards. Live perf checks only (`LOINTAIN_PERF_PARENT_MOVES=1`).
pub fn post_parent_move(page: &NSWindow, at: (f64, f64)) {
    use objc2_app_kit::{NSEventModifierFlags as M, NSEventType as T};
    let (Some(mtm), Some(parent)) = (MainThreadMarker::new(), page.parentWindow()) else { return };
    let f = page.frame();
    let screen = NSPoint::new(f.origin.x + at.0, f.origin.y + f.size.height - at.1);
    let p = parent.convertPointFromScreen(screen);
    let e = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        T::MouseMoved, p, M::empty(), 0.0, parent.windowNumber(), None, 0, 0, 0.0,
    );
    if let Some(e) = e {
        NSApp(mtm).postEvent_atStart(&e, false);
    }
}

/// Moves the real pointer to `at` (points from `w`'s content top-left) through the window server,
/// which routes the move to whatever window is under it, as a hand on the trackpad does. Moves
/// the person's cursor: live perf checks only (`LOINTAIN_PERF_REAL_POINTER=1`).
pub fn post_real_move(w: &NSWindow, at: (f64, f64)) {
    let Some(ph) = primary_height() else { return };
    let f = w.frame();
    let p = NSPoint::new(f.origin.x + at.0, ph - (f.origin.y + f.size.height - at.1));
    unsafe {
        // kCGEventMouseMoved, kCGHIDEventTap.
        let e = CGEventCreateMouseEvent(std::ptr::null(), 5, p, 0);
        if !e.is_null() {
            CGEventPost(0, e);
            CFRelease(e);
        }
    }
}

/// Core Graphics' event, only ever passed through by pointer.
#[repr(C)]
pub struct CGEvent {
    _p: [u8; 0],
}
unsafe impl objc2::encode::RefEncode for CGEvent {
    const ENCODING_REF: objc2::encode::Encoding = objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("__CGEvent", &[]));
}

/// Scrolls the view under `at` (points from `w`'s content top-left) by `dy` points, as a
/// trackpad does: a precise, continuous wheel event with a gesture phase, handed to the page's
/// view through AppKit's event path. `phase`: 1 began, 2 changed, 4 ended (NSEventPhase).
/// Test and bench runs only.
pub fn post_scroll(w: &NSWindow, at: (f64, f64), dy: i32, phase: i64) {
    let Some(view) = w.contentView() else { return };
    let h = view.frame().size.height;
    // A windowless event's location is its screen point; the view reads it as a window point,
    // so the event is placed where its window point is the one wanted.
    let in_window = NSPoint::new(at.0, h - at.1);
    let Some(ph) = primary_height() else { return };
    unsafe {
        let cg = CGEventCreateScrollWheelEvent2(std::ptr::null(), 0, 1, dy, 0, 0);
        if cg.is_null() {
            return;
        }
        CGEventSetLocation(cg, NSPoint::new(in_window.x, ph - in_window.y));
        // kCGScrollWheelEventIsContinuous, kCGScrollWheelEventScrollPhase.
        CGEventSetIntegerValueField(cg, 88, 1);
        CGEventSetIntegerValueField(cg, 99, phase);
        let ev: Option<Retained<NSEvent>> = msg_send![objc2::class!(NSEvent), eventWithCGEvent: cg as *const CGEvent];
        CFRelease(cg);
        let Some(ev) = ev else { return };
        let target = view.hitTest(in_window).unwrap_or(view);
        let _: () = msg_send![&*target, scrollWheel: &*ev];
    }
}

/// Moves the pointer over the view under `at` as far as the page knows (a mouse-moved event to
/// the view, the real cursor stays put). Test and bench runs only.
pub fn post_move(w: &NSWindow, at: (f64, f64)) {
    use objc2_app_kit::{NSEventModifierFlags as M, NSEventType as T};
    let Some(view) = w.contentView() else { return };
    let p = NSPoint::new(at.0, view.frame().size.height - at.1);
    let e = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        T::MouseMoved, p, M::empty(), 0.0, w.windowNumber(), None, 0, 0, 0.0,
    );
    if let Some(e) = e {
        let target = view.hitTest(p).unwrap_or(view);
        unsafe {
            let _: () = msg_send![&*target, mouseMoved: &*e];
        }
    }
}

/// How late the main thread runs a 2 ms timer: the time any work on it (the browser UI's
/// drawing, Lointain's frame, Chromium's browser work) holds back input and Chromium.
pub mod stalls {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    pub struct Stalls {
        pub ticks: u64,
        /// Ticks that ran 8 ms or more late (half a 60 Hz frame).
        pub over_8ms: u64,
        /// Ticks that ran 16 ms or more late (a whole frame).
        pub over_16ms: u64,
        pub max_ms: f64,
        pub stalled_ms: f64,
        due: Option<Instant>,
    }

    pub static STALLS: Mutex<Stalls> = Mutex::new(Stalls { ticks: 0, over_8ms: 0, over_16ms: 0, max_ms: 0.0, stalled_ms: 0.0, due: None });
    const PERIOD: Duration = Duration::from_millis(2);

    extern "C" fn tick(_: *mut std::ffi::c_void) {
        let now = Instant::now();
        {
            let mut s = STALLS.lock().unwrap();
            if let Some(due) = s.due {
                let late = now.saturating_duration_since(due).as_secs_f64() * 1000.0;
                s.ticks += 1;
                if late >= 8.0 {
                    s.over_8ms += 1;
                    s.stalled_ms += late;
                }
                if late >= 16.0 {
                    s.over_16ms += 1;
                }
                s.max_ms = s.max_ms.max(late);
            }
            s.due = Some(now + PERIOD);
        }
        super::on_main_after(2, tick);
    }

    /// Starts the probe (once).
    pub fn start() {
        static ON: std::sync::Once = std::sync::Once::new();
        ON.call_once(|| super::on_main_after(2, tick));
    }

    pub fn reset() {
        let mut s = STALLS.lock().unwrap();
        let due = s.due;
        *s = Stalls { ticks: 0, over_8ms: 0, over_16ms: 0, max_ms: 0.0, stalled_ms: 0.0, due };
    }

    pub fn line() -> String {
        let s = STALLS.lock().unwrap();
        format!("main_ticks={} main_late8={} main_late16={} main_max_ms={:.1} main_stalled_ms={:.0}", s.ticks, s.over_8ms, s.over_16ms, s.max_ms, s.stalled_ms)
    }
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: *const c_void;
    fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_source_handled: u8) -> i32;
}

/// Turns the main run loop for up to `seconds` (main-queue work, timers, Chromium's pumps), for
/// a caller that has no UI loop of its own.
pub fn run_loop_for(seconds: f64) {
    unsafe {
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, seconds, 0);
    }
}

/// Brings Lointain to the front (test runs only).
pub fn activate() {
    if let Some(m) = MainThreadMarker::new() {
        #[allow(deprecated)]
        NSApp(m).activateIgnoringOtherApps(true);
    }
}

/// `child`'s frame as a top-left rect in `parent`'s content view: the inverse of
/// [`screen_rect`], read back from AppKit, so a check can compare it with what was asked.
pub fn rect_in_parent(parent: &NSWindow, child: &NSWindow) -> Option<[f64; 4]> {
    let content = parent.contentView()?;
    let in_window = parent.convertRectFromScreen(child.frame());
    let r = content.convertRect_fromView(in_window, None);
    let y = if content.isFlipped() { r.origin.y } else { content.frame().size.height - r.origin.y - r.size.height };
    Some([r.origin.x, y, r.size.width, r.size.height])
}

fn primary_height() -> Option<f64> {
    let mtm = MainThreadMarker::new()?;
    Some(objc2_app_kit::NSScreen::screens(mtm).firstObject()?.frame().size.height)
}

/// A window's frame as a top-left rect in screen points (the primary screen's top-left is 0,0).
pub fn frame_top_left(w: &NSWindow) -> Option<[f64; 4]> {
    let f = w.frame();
    let ph = primary_height()?;
    Some([f.origin.x, ph - f.origin.y - f.size.height, f.size.width, f.size.height])
}

pub fn set_frame_top_left(w: &NSWindow, [x, y, width, height]: [f64; 4]) {
    let Some(ph) = primary_height() else { return };
    w.setFrame_display(NSRect::new(NSPoint::new(x, ph - y - height), NSSize::new(width, height)), true);
}

/// Every screen's visible area (no menu bar, no Dock), top-left rects in screen points.
pub fn screen_areas() -> Vec<[f64; 4]> {
    let (Some(mtm), Some(ph)) = (MainThreadMarker::new(), primary_height()) else { return vec![] };
    objc2_app_kit::NSScreen::screens(mtm)
        .iter()
        .map(|s| {
            let f = s.visibleFrame();
            [f.origin.x, ph - f.origin.y - f.size.height, f.size.width, f.size.height]
        })
        .collect()
}

/// Whether the window fills its screen in its own Space (full screen) or is minimised: then its
/// frame is not a place to come back to.
pub fn is_full_screen_or_minimized(w: &NSWindow) -> bool {
    w.isMiniaturized() || w.styleMask().contains(objc2_app_kit::NSWindowStyleMask::FullScreen)
}

/// Orders out `parent`'s child windows whose title contains `needle` (Chrome's download bubble,
/// "Recent Download History"). True when it hid one.
pub fn hide_children_titled(parent: &NSWindow, needle: &str) -> bool {
    let mut hid = false;
    if let Some(kids) = parent.childWindows() {
        for k in kids.iter() {
            if k.isVisible() && k.title().to_string().contains(needle) {
                // The bubble must never keep the keys: give them back to the window it hung on.
                if k.isKeyWindow() {
                    parent.makeKeyWindow();
                }
                k.setAlphaValue(0.0);
                k.setIgnoresMouseEvents(true);
                parent.removeChildWindow(&k);
                k.orderOut(None);
                hid = true;
            }
        }
    }
    hid
}

/// Core Graphics' colour, only ever passed through by pointer.
#[repr(C)]
pub struct CGColor {
    _p: [u8; 0],
}
unsafe impl objc2::encode::RefEncode for CGColor {
    const ENCODING_REF: objc2::encode::Encoding = objc2::encode::Encoding::Pointer(&objc2::encode::Encoding::Struct("CGColor", &[]));
}

/// Draws a hairline around a rounded child window's content (the popup panel's edge, from the
/// theme), inside its corners. `rgba` is straight sRGB 0..1; width 0 removes it.
pub fn set_edge(child: &NSWindow, width: f64, rgba: [f64; 4]) {
    unsafe {
        let Some(view) = child.contentView() else { return };
        view.setWantsLayer(true);
        let Some(layer) = view.layer() else { return };
        let c = NSColor::colorWithSRGBRed_green_blue_alpha(rgba[0], rgba[1], rgba[2], rgba[3]);
        let cg: *const CGColor = msg_send![&*c, CGColor];
        let _: () = msg_send![&*layer, setBorderWidth: width];
        let _: () = msg_send![&*layer, setBorderColor: cg];
    }
}

/// Fades a window in over `seconds` (the popup panel opening).
pub fn fade_in(w: &NSWindow, seconds: f64) {
    w.setAlphaValue(0.0);
    unsafe {
        let ctx: *mut AnyObject = msg_send![objc2::class!(NSAnimationContext), currentContext];
        let _: () = msg_send![objc2::class!(NSAnimationContext), beginGrouping];
        let _: () = msg_send![ctx, setDuration: seconds];
        let animator: *mut AnyObject = msg_send![w, animator];
        let _: () = msg_send![animator, setAlphaValue: 1.0f64];
        let _: () = msg_send![objc2::class!(NSAnimationContext), endGrouping];
    }
}

/// Sends a key press (down and up) to `w` through AppKit, as the keyboard would: it goes through
/// the app's key equivalents, then the window, then Chromium. Test runs only. `flags` are
/// Chromium's modifier bits (shift 2, ctrl 4, alt 8, cmd 128); `code` is the macOS key code.
pub fn post_key(w: &NSWindow, code: u16, ch: char, flags: u32) {
    use objc2_app_kit::{NSEventModifierFlags as M, NSEventType as T};
    let Some(mtm) = MainThreadMarker::new() else { return };
    let mut m = M::empty();
    if flags & 2 != 0 {
        m |= M::Shift;
    }
    if flags & 4 != 0 {
        m |= M::Control;
    }
    if flags & 8 != 0 {
        m |= M::Option;
    }
    if flags & 128 != 0 {
        m |= M::Command;
    }
    let s = objc2_foundation::NSString::from_str(&ch.to_string());
    let app = NSApp(mtm);
    for ty in [T::KeyDown, T::KeyUp] {
        let e = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            ty, NSPoint::new(0.0, 0.0), m, 0.0, w.windowNumber(), None, &s, &s, false, code,
        );
        let Some(e) = e else { continue };
        // What the app class takes before any window, as with a real key (⌘Q).
        if quit_key(&e) {
            continue;
        }
        // A key equivalent (⌘ chords) goes to the window's views first, as AppKit does with a
        // real one; anything they leave goes to the window, which hands it to Chromium's view.
        if ty == T::KeyDown && m.contains(M::Command) && w.performKeyEquivalent(&e) {
            continue;
        }
        let _ = &app;
        w.sendEvent(&e);
    }
}

/// Sends a left click (down and up) at `p` (points from `w`'s bottom-left) through AppKit.
/// Test runs only.
pub fn post_click(w: &NSWindow, p: NSPoint) {
    use objc2_app_kit::{NSEventModifierFlags as M, NSEventType as T};
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApp(mtm);
    // Queued, as a real click arrives: the app dispatches it (and sees it first), and a view that
    // tracks the mouse after the press finds the release waiting in the queue.
    for ty in [T::LeftMouseDown, T::LeftMouseUp] {
        let e = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            ty, p, M::empty(), 0.0, w.windowNumber(), None, 0, 1, 1.0,
        );
        if let Some(e) = e {
            app.postEvent_atStart(&e, false);
        }
    }
}

/// Hides Chrome's download bubble wherever it hangs (a child window titled "… Download …").
pub fn hide_download_bubbles() -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let mut hid = false;
    for w in NSApp(mtm).windows().iter() {
        hid |= hide_children_titled(&w, "Download");
        // Chrome's download-start animation: a small untitled child that flies to where its
        // toolbar button would be. Chrome animates its alpha, so it is ordered out, not faded.
        if let Some(kids) = w.childWindows() {
            for k in kids.iter() {
                let f = k.frame();
                if k.isVisible() && k.title().to_string().is_empty() && f.size.width <= 96.0 && f.size.height <= 96.0 {
                    w.removeChildWindow(&k);
                    k.orderOut(None);
                    hid = true;
                }
            }
        }
    }
    hid
}

/// `LOINTAIN_CURSOR_TRACE=1`: logs every `[NSCursor set]` (which cursor, whether the pointer is
/// over the page, and who called it) to stderr, to find what fights the page's cursor. A run of
/// identical calls prints once, with its count when the next different one comes.
pub mod cursor_trace {
    use std::cell::RefCell;
    use std::time::Instant;

    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::sel;
    use objc2_foundation::{NSArray, NSString};

    thread_local! {
        static ORIGINAL: std::cell::Cell<Option<Imp>> = const { std::cell::Cell::new(None) };
        static LAST: RefCell<(String, u32, Option<Instant>)> = const { RefCell::new((String::new(), 0, None)) };
        static START: Instant = Instant::now();
    }

    fn name(cursor: *const AnyObject) -> &'static str {
        let Some(cls) = AnyClass::get(c"NSCursor") else { return "?" };
        let is = |s: Sel| -> bool {
            let c: *const AnyObject = unsafe { msg_send![cls, performSelector: s] };
            c == cursor
        };
        if is(sel!(arrowCursor)) {
            "arrow"
        } else if is(sel!(pointingHandCursor)) {
            "hand"
        } else if is(sel!(IBeamCursor)) {
            "ibeam"
        } else {
            "other"
        }
    }

    unsafe extern "C-unwind" fn traced_set(this: *mut AnyObject, cmd: Sel) {
        let cursor = name(this);
        let over = super::OVER_PAGE.with(|o| o.get());
        let stack: Retained<NSArray<NSString>> = unsafe { msg_send![AnyClass::get(c"NSThread").unwrap(), callStackSymbols] };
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
        let ev = {
            let app: *const AnyObject = unsafe { msg_send![AnyClass::get(c"NSApplication").unwrap(), sharedApplication] };
            let e: *const AnyObject = unsafe { msg_send![app, currentEvent] };
            if e.is_null() {
                "no event".to_string()
            } else {
                let kind: usize = unsafe { msg_send![e, type] };
                let win: isize = unsafe { msg_send![e, windowNumber] };
                let at: objc2_foundation::NSPoint = unsafe { msg_send![e, locationInWindow] };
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
        if let Some(imp) = ORIGINAL.with(|o| o.get()) {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) = unsafe { std::mem::transmute(imp) };
            unsafe { f(this, cmd) };
        }
    }

    /// Installs the trace when `LOINTAIN_CURSOR_TRACE` is set. Main thread, once.
    pub fn install() {
        if std::env::var_os("LOINTAIN_CURSOR_TRACE").is_none() || ORIGINAL.with(|o| o.get()).is_some() {
            return;
        }
        let Some(cls) = AnyClass::get(c"NSCursor") else { return };
        let Some(m) = cls.instance_method(sel!(set)) else { return };
        START.with(|_| ());
        let imp: Imp = unsafe { std::mem::transmute(traced_set as unsafe extern "C-unwind" fn(*mut AnyObject, Sel)) };
        let old = unsafe { m.set_implementation(imp) };
        ORIGINAL.with(|o| o.set(Some(old)));
        eprintln!("cursor: trace on");
    }
}
