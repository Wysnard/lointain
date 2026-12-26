use objc2::runtime::NSObjectProtocol;
use objc2_app_kit::{NSAnimatablePropertyContainer, NSAnimationContext, NSPanel};
use objc2_core_graphics::CGEvent;
use objc2_quartz_core::CACornerMask;

use super::*;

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
        let panel = w.isKindOfClass(NSPanel::class());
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
                layer.setCornerRadius(radius);
                let all_corners = CACornerMask::LayerMinXMinYCorner
                    | CACornerMask::LayerMaxXMinYCorner
                    | CACornerMask::LayerMinXMaxYCorner
                    | CACornerMask::LayerMaxXMaxYCorner;
                layer.setMaskedCorners(all_corners);
                layer.setMasksToBounds(true);
            }
        }
        // Keep the child out of Mission Control, the Window menu and window cycling.
        child.setExcludedFromWindowsMenu(true);
        keep_out_of_full_screen(child);
        parent.addChildWindow_ordered(child, NSWindowOrderingMode::Above);
    }
    page_follows_main(child);
    keep_page_out_of_full_screen(child);
}

/// Detaches `child` from whatever parent window currently owns it without destroying it.
pub fn detach_child(child: &NSWindow) {
    if let Some(p) = child.parentWindow() {
        p.removeChildWindow(child);
    }
}

/// Makes `child` a borderless child of `parent` with only its bottom corners rounded (for a live
/// preview viewport sitting flush beneath a rounded floating panel's header).
pub fn adopt_bottom_rounded(parent: &NSWindow, child: &NSWindow, radius: f64) {
    unsafe {
        if let Some(p) = child.parentWindow() {
            p.removeChildWindow(child);
        }
        child.setOpaque(false);
        child.setBackgroundColor(Some(&NSColor::clearColor()));
        child.setHasShadow(false);
        child.setMovable(false);
        child.setMovableByWindowBackground(false);
        if let Some(view) = child.contentView() {
            view.setWantsLayer(true);
            if let Some(layer) = view.layer() {
                layer.setCornerRadius(radius);
                // CACornerMask: kCALayerMinXMinYCorner (1) | kCALayerMaxXMinYCorner (2) are the
                // visual bottom corners in AppKit's non-flipped layer coordinate space.
                let mask = if view.isFlipped() {
                    CACornerMask::LayerMinXMaxYCorner | CACornerMask::LayerMaxXMaxYCorner
                } else {
                    CACornerMask::LayerMinXMinYCorner | CACornerMask::LayerMaxXMinYCorner
                };
                layer.setMaskedCorners(mask);
                layer.setMasksToBounds(true);
            }
        }
        child.setExcludedFromWindowsMenu(true);
        parent.addChildWindow_ordered(child, NSWindowOrderingMode::Above);
    }
    page_follows_main(child);
}

/// Current hardware keyboard/mouse modifiers at the moment of a CEF link callback.
pub fn current_modifiers() -> lointain_core::link_preview::ClickModifiers {
    use objc2_app_kit::NSEventModifierFlags as M;
    let flags = NSEvent::modifierFlags_class();
    let buttons = NSEvent::pressedMouseButtons();
    lointain_core::link_preview::ClickModifiers {
        shift: flags.contains(M::Shift),
        cmd: flags.contains(M::Command),
        alt: flags.contains(M::Option),
        ctrl: flags.contains(M::Control),
        middle: (buttons & (1 << 2)) != 0,
    }
}

/// Gives a child window the system's drop shadow (popups float; pages sit flat in their card).
pub fn set_shadow(child: &NSWindow, on: bool) {
    child.setHasShadow(on);
}

pub fn set_radius(child: &NSWindow, radius: f64) {
    if let Some(view) = child.contentView()
        && let Some(layer) = view.layer()
    {
        layer.setCornerRadius(radius);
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
/// Whether a page window can be seen: ordered in, and not faded out by [`set_visible`].
pub fn on_screen(w: &NSWindow) -> bool {
    w.isVisible() && w.alphaValue() > 0.0
}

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
    // A page taking the keys from the browser window: Rune forgets the pointer then.
    if let Some(parent) = window.parentWindow() {
        super::pointer_back_to(&parent);
    }
}

/// The window with the keys, if one of ours has them.
pub fn key_window() -> Option<Retained<NSWindow>> {
    NSApp(MainThreadMarker::new()?).keyWindow()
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
    overlay.setIgnoresMouseEvents(false);
    overlay.setAlphaValue(1.0);
    unsafe { parent.addChildWindow_ordered(overlay, NSWindowOrderingMode::Above) };
    overlay.makeKeyAndOrderFront(None);
}

/// Whether the command-bar overlay window is currently visible, opaque, accepting mouse events,
/// and attached as a child of `parent` (detects a late async `Panel::hide` clobbering a reopen).
pub fn overlay_visible(parent: &NSWindow, overlay: &NSWindow) -> bool {
    overlay.isVisible()
        && overlay.alphaValue() > 0.0
        && !overlay.ignoresMouseEvents()
        && overlay.parentWindow().is_some_and(|p| p.windowNumber() == parent.windowNumber())
}

/// Hosts Chromium's confirmation for the hidden extension manager page `w` (see
/// `Host::ManagerConsent`): with `on`, lays `w` over `parent`'s content above every page window,
/// at alpha 0 and click-through, and makes it key, so Chromium parents its dialog to it and
/// centres it over Lointain; the dialog is a child window of its own, fully opaque. Without,
/// detaches it, orders it out back off screen and gives the keys back to `parent`.
pub fn consent_host(parent: &NSWindow, w: &NSWindow, on: bool) {
    if let Some(p) = w.parentWindow() {
        p.removeChildWindow(w);
    }
    if on {
        if let Some(content) = parent.contentView() {
            let r = content.convertRect_toView(content.bounds(), None);
            w.setFrame_display(parent.convertRectToScreen(r), false);
        }
        w.setAlphaValue(0.0);
        w.setIgnoresMouseEvents(true);
        unsafe { parent.addChildWindow_ordered(w, NSWindowOrderingMode::Above) };
        w.makeKeyAndOrderFront(None);
        return;
    }
    w.orderOut(None);
    set_frame_top_left(w, [-30000.0, 0.0, 1280.0, 800.0]);
    if w.isKeyWindow() || parent.isVisible() {
        parent.makeKeyWindow();
    }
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
    overlay.disableCursorRects();
    overlay.setAlphaValue(1.0);
    overlay.setExcludedFromWindowsMenu(true);
    unsafe {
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
    overlay.setExcludedFromWindowsMenu(true);
    if let Some(panel) = overlay.downcast_ref::<NSPanel>() {
        panel.setBecomesKeyOnlyIfNeeded(true);
    }
    unsafe {
        // Re-attach on every call so showing/adopting a newly switched page window never buries
        // the toast panel beneath the page.
        if let Some(p) = overlay.parentWindow() {
            p.removeChildWindow(overlay);
        }
        parent.addChildWindow_ordered(overlay, NSWindowOrderingMode::Above);
    }
    overlay.orderFront(None);
}

/// Places the agent's window at `rect` as [`toast_overlay`] does a notice's. One that is up already
/// and is not to be raised only moves: taking it out and putting it back on every step of a drag
/// would flicker, and end the drag.
pub fn agent_overlay(parent: &NSWindow, overlay: &NSWindow, rect: Option<[f64; 4]>, raise: bool) {
    let up = overlay.isVisible() && overlay.parentWindow().is_some_and(|p| p.windowNumber() == parent.windowNumber());
    let Some([x, y, w, h]) = rect.filter(|_| up && !raise) else { return toast_overlay(parent, overlay, rect) };
    if let Some(content) = parent.contentView() {
        let ch = content.frame().size.height;
        let ly = if content.isFlipped() { y } else { ch - y - h };
        let local = NSRect::new(NSPoint::new(x, ly), NSSize::new(w.max(1.0), h.max(1.0)));
        overlay.setFrame_display(parent.convertRectToScreen(content.convertRect_toView(local, None)), true);
    }
}

/// Places the non-activating interactive sidebar peek panel tightly at `rect` (points, top-left
/// origin in `parent`'s content area) above every CEF page window without stealing keyboard focus.
/// Detaches and orders out when `rect` is `None`.
pub fn peek_overlay(parent: &NSWindow, overlay: &NSWindow, rect: Option<[f64; 4]>) {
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
    overlay.setExcludedFromWindowsMenu(true);
    if let Some(panel) = overlay.downcast_ref::<NSPanel>() {
        panel.setBecomesKeyOnlyIfNeeded(true);
    }
    unsafe {
        if let Some(p) = overlay.parentWindow() {
            p.removeChildWindow(overlay);
        }
        parent.addChildWindow_ordered(overlay, NSWindowOrderingMode::Above);
    }
    overlay.orderFront(None);
}

/// Places the non-activating interactive Back/Forward history popover tightly at `rect` (points,
/// top-left origin in `parent`'s content area) above every CEF page window without stealing focus.
/// Detaches and orders out when `rect` is `None`.
pub fn nav_history_overlay(parent: &NSWindow, overlay: &NSWindow, rect: Option<[f64; 4]>) {
    peek_overlay(parent, overlay, rect);
}

/// Places the in-app Link Preview Rune overlay window over `rect` (points, top-left origin in
/// `parent`'s content area) above every normal CEF page window. Detaches and orders out when
/// `rect` is `None`.
pub fn preview_overlay(parent: &NSWindow, overlay: &NSWindow, rect: Option<[f64; 4]>) {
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
    overlay.setHasShadow(false);
    overlay.setIgnoresMouseEvents(false);
    overlay.setAlphaValue(1.0);
    overlay.setExcludedFromWindowsMenu(true);
    unsafe {
        if let Some(p) = overlay.parentWindow() {
            p.removeChildWindow(overlay);
        }
        parent.addChildWindow_ordered(overlay, NSWindowOrderingMode::Above);
    }
    overlay.orderFront(None);
}

/// Shows (or hides) the standalone lightweight browser window for external macOS HTTP(S) URLs.
/// Unlike overlays, it is a top-level window (never attached as a child of the main browser window).
pub fn quick_window(window: &NSWindow, rect: Option<[f64; 4]>) {
    let Some([x, y, w, h]) = rect else {
        window.orderOut(None);
        return;
    };
    if let Some(p) = window.parentWindow() {
        p.removeChildWindow(window);
    }
    if let Some(mtm) = MainThreadMarker::new()
        && let Some(primary) = objc2_app_kit::NSScreen::screens(mtm).firstObject()
    {
        let primary_h = primary.frame().size.height;
        let frame = NSRect::new(NSPoint::new(x, primary_h - y - h), NSSize::new(w.max(320.0), h.max(240.0)));
        window.setFrame_display(frame, true);
    }
    window.setHasShadow(true);
    window.setIgnoresMouseEvents(false);
    window.setAlphaValue(1.0);
    window.makeKeyAndOrderFront(None);
}

/// Brings a specific Rune window to the front and gives it keyboard focus.
pub fn focus_window(window: &NSWindow) {
    window.makeKeyAndOrderFront(None);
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
    fn CGEventCreateCopy(event: *const c_void) -> *mut c_void;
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

/// Presses the real pointer at `from`, takes it to `to` in half a second and lets go (points from
/// `w`'s content top-left), through the window server as [`post_real_move`]: the hand on a window
/// that moves under it. With both the same, a click. Moves the person's cursor.
pub fn post_real_drag(w: &NSWindow, from: (f64, f64), to: (f64, f64)) {
    let Some(ph) = primary_height() else { return };
    let f = w.frame();
    let at = move |p: (f64, f64)| NSPoint::new(f.origin.x + p.0, ph - (f.origin.y + f.size.height - p.1));
    let (from, to) = (at(from), at(to));
    std::thread::spawn(move || {
        let post = |kind: u32, p: NSPoint| {
            // SAFETY: a CoreGraphics event made, posted at the HID tap and released here.
            unsafe {
                let e = CGEventCreateMouseEvent(std::ptr::null(), kind, p, 0);
                if !e.is_null() {
                    CGEventPost(0, e);
                    CFRelease(e);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(16));
        };
        // kCGEventMouseMoved, LeftMouseDown, LeftMouseDragged, LeftMouseUp.
        post(5, from);
        post(1, from);
        if (from.x, from.y) != (to.x, to.y) {
            for i in 1..=30 {
                let part = f64::from(i) / 30.0;
                post(6, NSPoint::new(from.x + (to.x - from.x) * part, from.y + (to.y - from.y) * part));
            }
        }
        post(2, to);
    });
}

/// Rebuilds a `ScrollWheel` event for `page` (at `at`, screen points) and delivers it to the
/// view under the pointer, preserving native trackpad phase, momentum, and precise deltas.
pub(super) fn forward_scroll(event: &NSEvent, page: &NSWindow, at: NSPoint) {
    let Some(view) = page.contentView() else { return };
    let local = page.convertPointFromScreen(at);
    let target = view.hitTest(local).unwrap_or(view);
    if let Some(cg) = event.CGEvent()
        && let Some(ph) = primary_height()
    {
        unsafe {
            let copy = CGEventCreateCopy((&*cg as *const CGEvent).cast());
            if !copy.is_null() {
                CGEventSetLocation(copy, NSPoint::new(local.x, ph - local.y));
                let ev = NSEvent::eventWithCGEvent(&*(copy as *const CGEvent));
                CFRelease(copy);
                if let Some(ev) = ev {
                    target.scrollWheel(&ev);
                    return;
                }
            }
        }
    }
    target.scrollWheel(event);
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
        let ev = NSEvent::eventWithCGEvent(&*(cg as *const CGEvent));
        CFRelease(cg);
        let Some(ev) = ev else { return };
        let target = view.hitTest(in_window).unwrap_or(view);
        target.scrollWheel(&ev);
    }
}

/// A sideways trackpad scroll of `dx` points over `w` at `at` (points from its content top-left),
/// as macOS sends a two-finger swipe: `phase` is the fingers' (1 began, 2 changed, 4 ended, 0
/// none) and `momentum` the system's coasting after the lift (1 began, 2 changed, 3 ended, 0
/// none). Handed to the view under `at`, as [`post_scroll`]. Test runs only.
pub fn post_hscroll(w: &NSWindow, at: (f64, f64), dx: i32, phase: i64, momentum: i64) {
    let Some(view) = w.contentView() else { return };
    let h = view.frame().size.height;
    let in_window = NSPoint::new(at.0, h - at.1);
    let Some(ph) = primary_height() else { return };
    unsafe {
        let cg = CGEventCreateScrollWheelEvent2(std::ptr::null(), 0, 2, 0, dx, 0);
        if cg.is_null() {
            return;
        }
        CGEventSetLocation(cg, NSPoint::new(in_window.x, ph - in_window.y));
        // kCGScrollWheelEventIsContinuous, kCGScrollWheelEventScrollPhase, kCGScrollWheelEventMomentumPhase.
        CGEventSetIntegerValueField(cg, 88, 1);
        CGEventSetIntegerValueField(cg, 99, phase);
        CGEventSetIntegerValueField(cg, 123, momentum);
        let ev = NSEvent::eventWithCGEvent(&*(cg as *const CGEvent));
        CFRelease(cg);
        let Some(ev) = ev else { return };
        // What the app's sendEvent: notes of every scroll on its way in.
        super::note_scroll(&ev);
        let target = view.hitTest(in_window).unwrap_or(view);
        target.scrollWheel(&ev);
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
        target.mouseMoved(&e);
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

/// The full usable display frame of the screen holding `w`, as a top-left rect in screen points.
/// Subtracts the camera-housing safe-area inset on notched MacBooks so the bottom of a windowed
/// HTML5 fullscreen video is never pushed off-screen when AppKit constrains `y` below the notch.
pub fn screen_frame_top_left(w: &NSWindow) -> Option<[f64; 4]> {
    let mtm = MainThreadMarker::new()?;
    let screen = w.screen().or_else(|| objc2_app_kit::NSScreen::mainScreen(mtm))?;
    let f = screen.frame();
    let ph = primary_height()?;
    let top_inset: f64 = if screen.respondsToSelector(objc2::sel!(safeAreaInsets)) {
        screen.safeAreaInsets().top.max(0.0)
    } else {
        0.0
    };
    let y = ph - f.origin.y - f.size.height + top_inset;
    let h = (f.size.height - top_inset).max(1.0);
    Some([f.origin.x, y, f.size.width, h])
}

/// Hides or restores the macOS menu bar and Dock for borderless HTML5 fullscreen when the parent
/// browser window is windowed (never called while the parent is already in native macOS Full
/// Screen, where clearing `NSApplicationPresentationFullScreen` would raise an AppKit exception).
pub fn set_fullscreen_chrome_hidden(hidden: bool) {
    use objc2_app_kit::NSApplicationPresentationOptions as P;
    thread_local! {
        static SAVED_OPTIONS: Cell<Option<P>> = const { Cell::new(None) };
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApp(mtm);
    if hidden {
        let cur = app.presentationOptions();
        if cur.contains(P::FullScreen) {
            return;
        }
        SAVED_OPTIONS.with(|s| {
            if s.get().is_none() {
                s.set(Some(cur));
            }
        });
        app.setPresentationOptions(cur | P::AutoHideMenuBar | P::AutoHideDock);
    } else if let Some(prev) = SAVED_OPTIONS.with(|s| s.take()) {
        if !app.presentationOptions().contains(P::FullScreen) {
            app.setPresentationOptions(prev);
        }
    }
}

pub fn set_frame_top_left(w: &NSWindow, [x, y, width, height]: [f64; 4]) {
    let Some(ph) = primary_height() else { return };
    w.setFrame_display(NSRect::new(NSPoint::new(x, ph - y - height), NSSize::new(width, height)), true);
}

/// Updates `w`'s AppKit frame to `want` (top-left screen points) whenever its actual frame drifted
/// by more than half a point from `want`.
pub fn sync_frame_top_left(w: &NSWindow, want: [f64; 4]) {
    let drifted = frame_top_left(w).is_none_or(|actual| crate::display_sync::frame_drifted(actual, want));
    if drifted {
        set_frame_top_left(w, want);
    }
}

/// Ensures a visible page child window is attached to `parent`, opaque, and visible on `parent`'s
/// current monitor/Space. When `child` is already attached, visible, and opaque, this leaves its
/// z-order untouched so overlays above it (command bar, Link Preview, drag, consent) are never
/// buried. Returns `true` when `child` had to be re-attached or re-ordered.
pub fn ensure_child_above(parent: &NSWindow, child: &NSWindow, radius: f64) -> bool {
    let attached = child.parentWindow().is_some_and(|p| p.windowNumber() == parent.windowNumber());
    if attached && child.isVisible() && child.alphaValue() >= 0.99 {
        return false;
    }
    if !attached {
        adopt(parent, child, radius);
    }
    child.setAlphaValue(1.0);
    unsafe {
        parent.addChildWindow_ordered(child, NSWindowOrderingMode::Above);
    }
    child.orderWindow_relativeTo(NSWindowOrderingMode::Above, parent.windowNumber());
    true
}

/// Nudges a windowed Chromium `CefNSWindow` through AppKit's real notification path (not CEF's
/// windowless OSR APIs): posts `NSWindowDidChangeScreenNotification` only when `screen` is true
/// (real display/scale/fullscreen transitions) and `NSWindowDidChangeOcclusionStateNotification`
/// when `occlusion` is true, then marks its view hierarchy dirty for display.
pub fn refresh_page_window(w: &NSWindow, screen: bool, occlusion: bool) {
    let w_obj: &AnyObject = unsafe { &*(w as *const NSWindow as *const AnyObject) };
    let nc = objc2_foundation::NSNotificationCenter::defaultCenter();
    unsafe {
        if screen {
            nc.postNotificationName_object(
                objc2_app_kit::NSWindowDidChangeScreenNotification,
                Some(w_obj),
            );
        }
        if occlusion {
            nc.postNotificationName_object(
                objc2_app_kit::NSWindowDidChangeOcclusionStateNotification,
                Some(w_obj),
            );
        }
    }
    if let Some(view) = w.contentView() {
        view.setNeedsDisplay(true);
        for sub in view.subviews().iter() {
            sub.setNeedsDisplay(true);
        }
    }
    w.displayIfNeeded();
}

/// Captures the parent browser window's current display ID, top-left screen frame, backing scale,
/// fullscreen state, and occlusion state for [`crate::display_sync::DisplaySyncState`].
pub fn parent_snapshot(parent: &NSWindow) -> crate::display_sync::ParentSnapshot {
    let screen_id = parent
        .screen()
        .and_then(|screen| {
            let desc = screen.deviceDescription();
            let key = objc2_foundation::NSString::from_str("NSScreenNumber");
            let val = desc.objectForKey(&key)?;
            val.downcast::<objc2_foundation::NSNumber>().ok().map(|n| n.unsignedIntValue())
        })
        .unwrap_or(0);
    let frame = frame_top_left(parent)
        .map(|[x, y, w, h]| [x.round() as i32, y.round() as i32, w.round() as i32, h.round() as i32])
        .unwrap_or([0, 0, 0, 0]);
    let scale_milli = (parent.backingScaleFactor() * 1000.0).round().clamp(500.0, 8000.0) as u32;
    let full_screen = is_full_screen(parent);
    let occluded = !parent.occlusionState().contains(objc2_app_kit::NSWindowOcclusionState::Visible);
    let on_active_space = parent.isOnActiveSpace();
    crate::display_sync::ParentSnapshot {
        screen_id,
        frame,
        scale_milli,
        full_screen,
        occluded,
        on_active_space,
    }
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

/// Whether `w` is full screen, in a Space of its own.
pub fn is_full_screen(w: &NSWindow) -> bool {
    w.styleMask().contains(objc2_app_kit::NSWindowStyleMask::FullScreen)
}

/// Whether each of the three standard top-left traffic light buttons (Close, Minimize, Zoom)
/// exists, is not hidden, and has a non-empty frame.
pub fn traffic_lights_visible(w: &NSWindow) -> [bool; 3] {
    use objc2_app_kit::NSWindowButton as B;
    [B::CloseButton, B::MiniaturizeButton, B::ZoomButton].map(|btn| {
        w.standardWindowButton(btn).is_some_and(|v| {
            let f = v.frame();
            !v.isHidden() && f.size.width > 0.0 && f.size.height > 0.0
        })
    })
}

/// Keeps `w` from ever getting a full-screen Space of its own: it may only show inside one that
/// is already there (auxiliary). Chromium marks a resizable window full-screen capable, and
/// macOS opens such a window, shown while the app is full screen, in a new full-screen Space.
/// The hidden anchor window then left an empty black Space in front of the person. Chromium
/// leaves an auxiliary window's behaviour alone (`SetNSWindowCanFullscreen`), so this holds.
pub fn keep_out_of_full_screen(w: &NSWindow) {
    use objc2_app_kit::NSWindowCollectionBehavior as B;
    let b = w.collectionBehavior();
    let want = (b - B::FullScreenPrimary) | B::FullScreenAuxiliary;
    if b != want {
        w.setCollectionBehavior(want);
    }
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

/// Draws a hairline around a rounded child window's content (the popup panel's edge, from the
/// theme), inside its corners. `rgba` is straight sRGB 0..1; width 0 removes it.
pub fn set_edge(child: &NSWindow, width: f64, rgba: [f64; 4]) {
    let Some(view) = child.contentView() else { return };
    view.setWantsLayer(true);
    let Some(layer) = view.layer() else { return };
    let c = NSColor::colorWithSRGBRed_green_blue_alpha(rgba[0], rgba[1], rgba[2], rgba[3]);
    let cg = c.CGColor();
    layer.setBorderWidth(width);
    layer.setBorderColor(Some(&cg));
}

/// Fades a window in over `seconds` (the popup panel opening).
pub fn fade_in(w: &NSWindow, seconds: f64) {
    w.setAlphaValue(0.0);
    NSAnimationContext::beginGrouping();
    NSAnimationContext::currentContext().setDuration(seconds);
    w.animator().setAlphaValue(1.0);
    NSAnimationContext::endGrouping();
}

/// Sends a key press (down and up) to `w` through AppKit, as the keyboard would: it goes through
/// the app's key equivalents, then the window, then Chromium. Test runs only. `flags` are
/// Chromium's modifier bits (shift 2, ctrl 4, alt 8, cmd 128); `code` is the macOS key code.
pub fn post_key(w: &NSWindow, code: u16, ch: char, flags: u32, repeats: u32) {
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
    // With ⌃ held, macOS reports a letter as its control character (⌃D is U+0004).
    let typed = if m.contains(M::Control) && ch.is_ascii_alphabetic() { (ch as u8 & 0x1F) as char } else { ch };
    let typed = objc2_foundation::NSString::from_str(&typed.to_string());
    let now = objc2_foundation::NSProcessInfo::processInfo().systemUptime();
    let app = NSApp(mtm);
    let downs = (0..=repeats).map(|n| (T::KeyDown, n > 0));
    for (ty, repeat) in downs.chain([(T::KeyUp, false)]) {
        let e = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            ty, NSPoint::new(0.0, 0.0), m, now, w.windowNumber(), None, &typed, &s, repeat, code,
        );
        let Some(e) = e else { continue };
        // What the app class takes before any window, as with a real key (⌘Q).
        if quit_key(&e) || switcher_page_key(&e) || page_shortcut_key(&e) {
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

/// Sends a change of modifiers to the app class for `w`, then a key press with them. Test runs only.
pub fn post_modifiers(w: &NSWindow, flags: u32, letter: Option<(u16, char)>) {
    use objc2_app_kit::{NSEventModifierFlags as M, NSEventType as T};
    let Some(mtm) = MainThreadMarker::new() else { return };
    let mut m = M::empty();
    for (bit, flag) in [(2, M::Shift), (4, M::Control), (8, M::Option), (128, M::Command)] {
        if flags & bit != 0 {
            m |= flag;
        }
    }
    let now = objc2_foundation::NSProcessInfo::processInfo().systemUptime();
    // 55 is the left ⌘ key.
    for (ty, code, ch) in [(T::FlagsChanged, 55, None)].into_iter().chain(letter.map(|(code, ch)| (T::KeyDown, code, Some(ch)))) {
        let s = objc2_foundation::NSString::from_str(&ch.map(String::from).unwrap_or_default());
        let e = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            ty, NSPoint::new(0.0, 0.0), m, now, w.windowNumber(), None, &s, &s, false, code,
        );
        if let Some(e) = e {
            NSApp(mtm).sendEvent(&e);
        }
    }
}

/// Sends mouse input to the browser window `w` at `from` and, for a drag, on to `to` (window
/// points from the top-left), queued as a real hand's input arrives (live break checks only).
/// `button` 0 is a left click, 1 a right click, 2 a left press dragged to `to`; `cmd`/`shift`
/// hold those modifiers; `clicks` is the click count (2 for a double click).
pub fn post_ui_mouse(w: &NSWindow, from: (f64, f64), to: (f64, f64), button: u8, cmd: bool, shift: bool, clicks: isize) {
    use objc2_app_kit::{NSEventModifierFlags as M, NSEventType as T};
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(view) = w.contentView() else { return };
    let h = view.frame().size.height;
    let pt = |a: (f64, f64)| NSPoint::new(a.0, h - a.1);
    let mut m = M::empty();
    if cmd {
        m |= M::Command;
    }
    if shift {
        m |= M::Shift;
    }
    let mut evs: Vec<(T, NSPoint)> = vec![(T::MouseMoved, pt(from))];
    match button {
        1 => evs.extend([(T::RightMouseDown, pt(from)), (T::RightMouseUp, pt(from))]),
        2 => {
            evs.push((T::LeftMouseDown, pt(from)));
            for i in 1..=12 {
                let f = i as f64 / 12.0;
                evs.push((T::LeftMouseDragged, pt((from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f))));
            }
            evs.push((T::LeftMouseUp, pt(to)));
        }
        _ => {
            for c in 1..=clicks.max(1) {
                let _ = c;
                evs.extend([(T::LeftMouseDown, pt(from)), (T::LeftMouseUp, pt(from))]);
            }
        }
    }
    let _ = mtm;
    let mut n = 0isize;
    let mut queued = Vec::new();
    // Real timestamps, a frame apart, as the ticks below post them.
    let t0 = objc2_foundation::NSProcessInfo::processInfo().systemUptime();
    let mut i = 0.0;
    for (ty, p) in evs {
        if matches!(ty, T::LeftMouseDown) {
            n += 1;
        }
        let cc = if matches!(ty, T::MouseMoved | T::LeftMouseDragged) { 0 } else { n.clamp(1, clicks.max(1)) };
        let e = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            ty, p, m, t0 + i * 0.016, w.windowNumber(), None, 0, cc, if matches!(ty, T::MouseMoved) { 0.0 } else { 1.0 },
        );
        i += 1.0;
        queued.extend(e);
    }
    // One event a frame (16 ms), as a hand's input arrives: the UI sees the press, each move of
    // a drag and the release on frames of their own, so its drag threshold and hover both run.
    UI_EVENTS.with(|q| q.borrow_mut().extend(queued));
    on_main_after(0, ui_event_tick);
}

thread_local! {
    static UI_EVENTS: std::cell::RefCell<std::collections::VecDeque<Retained<NSEvent>>> = Default::default();
}

extern "C" fn ui_event_tick(_: *mut c_void) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    if let Some(e) = UI_EVENTS.with(|q| q.borrow_mut().pop_front()) {
        NSApp(mtm).postEvent_atStart(&e, false);
        if UI_EVENTS.with(|q| !q.borrow().is_empty()) {
            on_main_after(16, ui_event_tick);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_cg_event_matches_objc_encoding_on_scroll_event() {
        unsafe {
            let raw = CGEventCreateScrollWheelEvent2(std::ptr::null(), 0, 1, -10, 0, 0);
            assert!(!raw.is_null(), "CGEventCreateScrollWheelEvent2 returned null");
            let ev = NSEvent::eventWithCGEvent(&*(raw as *const CGEvent));
            CFRelease(raw);
            let ev = ev.expect("NSEvent::eventWithCGEvent: returned nil");
            let extracted = ev.CGEvent().expect("-[NSEvent CGEvent] must return Some(CGEvent)");
            let copy = CGEventCreateCopy((&*extracted as *const CGEvent).cast());
            assert!(!copy.is_null(), "CGEventCreateCopy on extracted CGEventRef must succeed");
            CFRelease(copy);
        }
    }

    #[test]
    fn layer_color_and_animation_context_typed_objc_calls_succeed() {
        let layer = objc2_quartz_core::CALayer::layer();
        layer.setCornerRadius(8.0);
        let all = CACornerMask::LayerMinXMinYCorner
            | CACornerMask::LayerMaxXMinYCorner
            | CACornerMask::LayerMinXMaxYCorner
            | CACornerMask::LayerMaxXMaxYCorner;
        layer.setMaskedCorners(all);
        layer.setMasksToBounds(true);
        let c = NSColor::colorWithSRGBRed_green_blue_alpha(0.5, 0.5, 0.5, 1.0);
        let cg = c.CGColor();
        layer.setBorderWidth(1.0);
        layer.setBorderColor(Some(&cg));

        NSAnimationContext::beginGrouping();
        NSAnimationContext::currentContext().setDuration(0.15);
        NSAnimationContext::endGrouping();
    }
}
