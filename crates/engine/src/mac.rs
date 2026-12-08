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
    }
);

/// Makes Lointain the receiver of "open this link" events. Call again after anything else
/// (Chromium's or the UI toolkit's start-up) may have installed its own handler.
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
    unsafe {
        objc2_foundation::NSAppleEventManager::sharedAppleEventManager().setEventHandler_andSelector_forEventClass_andEventID(
            &h.0,
            objc2::sel!(handleGetURL:withReplyEvent:),
            GURL,
            GURL,
        );
    }
}

#[derive(Default)]
pub struct LointainApplicationIvars {
    handling_send_event: Cell<Bool>,
}

define_class!(
    /// `NSApplication` with the protocols Chromium checks for. winit (inside Rune) uses whatever
    /// class `sharedApplication` already returns and swizzles `sendEvent:` on it, so creating this
    /// first is all it takes for both to share one app and one run loop.
    #[unsafe(super(NSApplication))]
    #[ivars = LointainApplicationIvars]
    pub struct LointainApplication;

    impl LointainApplication {
        #[unsafe(method(sendEvent:))]
        unsafe fn send_event(&self, event: &NSEvent) {
            {
                use objc2_app_kit::NSEventType as T;
                if matches!(event.r#type(), T::LeftMouseDown | T::RightMouseDown | T::OtherMouseDown) {
                    crate::mouse_down_in(event.windowNumber());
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

impl LointainApplication {
    extern_methods! {
        #[unsafe(method(sharedApplication))]
        fn shared_application() -> Retained<Self>;
    }
}

/// Creates the shared application as a [`LointainApplication`]. Call before anything else
/// touches `NSApp` (before Rune starts).
pub fn install_application() {
    let _ = LointainApplication::shared_application();
    let mtm = MainThreadMarker::new().expect("main thread");
    let app = NSApp(mtm);
    let is_ours: bool = unsafe { msg_send![&*app, isKindOfClass: LointainApplication::class()] };
    assert!(is_ours, "NSApp was created before Lointain could install its class");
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
    if let Some(m) = MainThreadMarker::new() {
        NSApp(m).setActivationPolicy(objc2_app_kit::NSApplicationActivationPolicy::Prohibited);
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
