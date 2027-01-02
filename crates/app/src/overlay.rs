//! The windows Lointain draws over live Chromium pages, one [`Overlay`] each: made on first use, put
//! in place, kept in front of the page, and closed again after a while unused.
//!
//! [`OverlayRegistry`] holds every window and what it was last told. Its steps act only on a change:
//! a frame that changes nothing makes no call. A window gets its number from macOS a moment after it
//! is first shown, so a step that finds none asks to be called again.

use std::time::{Duration, Instant};

use lointain_engine::seam::Host;

/// How soon to look again for a new window's number.
pub const WINDOW_READY_RETRY: Duration = Duration::from_millis(8);
/// The same once [`MAX_WINDOW_READY_RETRIES`] looks found none.
pub const WINDOW_READY_SLOW_RETRY: Duration = Duration::from_millis(250);
pub const MAX_WINDOW_READY_RETRIES: u8 = 64;
/// The first look after a window is made.
pub const WINDOW_OPEN_WAKE: Duration = Duration::from_millis(16);

/// One window over the page, all sharing the browser's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Overlay {
    /// The command bar, Find, the confirmations, the switcher and the menus: the only one that
    /// takes the keys as it opens.
    Bar,
    Drag,
    Hover,
    Status,
    Toast,
    Peek,
    Preview,
    /// External links' own window, beside the browser window and not over it.
    Quick,
    NavHistory,
    Agent,
    Report,
}

impl Overlay {
    pub const ALL: [Overlay; 11] = [
        Overlay::Bar,
        Overlay::Drag,
        Overlay::Hover,
        Overlay::Status,
        Overlay::Toast,
        Overlay::Peek,
        Overlay::Preview,
        Overlay::Quick,
        Overlay::NavHistory,
        Overlay::Agent,
        Overlay::Report,
    ];

    /// The order `poll` places the child overlays in, after `Drag`, which it places first. What is
    /// shown on the same frame stacks in this order, and what stays over another is raised in it.
    /// `Bar` is last: after a page switch or a display change it goes back over everything once.
    pub const PLACE_ORDER: [Overlay; 9] = [
        Overlay::Preview,
        Overlay::Peek,
        Overlay::NavHistory,
        Overlay::Hover,
        Overlay::Status,
        Overlay::Agent,
        Overlay::Report,
        Overlay::Toast,
        Overlay::Bar,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    /// Over the pages, as a child of the browser window.
    pub const fn is_child(self) -> bool {
        !matches!(self, Overlay::Quick)
    }

    /// Laid over the whole browser window.
    pub const fn is_full_window(self) -> bool {
        matches!(self, Overlay::Bar | Overlay::Drag | Overlay::Hover | Overlay::Status)
    }

    /// Whether it goes back in front when `raised` is put there. macOS keeps the window raised last
    /// in front; these are the exceptions.
    pub const fn stays_over(self, raised: Overlay) -> bool {
        match self {
            Overlay::Bar => !matches!(raised, Overlay::Bar | Overlay::Quick),
            Overlay::Hover | Overlay::Toast => matches!(raised, Overlay::Peek),
            _ => false,
        }
    }

    /// Whether macOS window appearance follows the main theme (`true`: Bar, Peek) rather than the
    /// surrounding chrome appearance (`false`: notices, popovers, and cards, including Private Night).
    pub const fn uses_main_scheme(self) -> bool {
        matches!(self, Overlay::Bar | Overlay::Peek)
    }

    /// Its Rune window key.
    pub const fn key(self) -> &'static str {
        match self {
            Overlay::Bar => "command-bar",
            Overlay::Drag => "drag-overlay",
            Overlay::Hover => "hover-preview",
            Overlay::Status => "link-status",
            Overlay::Toast => "toast-overlay",
            Overlay::Peek => "sidebar-peek",
            Overlay::Preview => "link-preview",
            Overlay::Quick => "quick-preview",
            Overlay::NavHistory => "nav-history",
            Overlay::Agent => "agent-pill",
            Overlay::Report => "report-card",
        }
    }
}

// ---- What the steps need from the outside, so they run in tests without AppKit -----------------

/// A native window.
pub trait OverlayHandle {
    fn window_number(&self) -> Option<u32>;
    /// Puts it at `rect`, or takes it away. False while its native window is still being made.
    fn place(&self, rect: Option<[f64; 4]>, raise: bool) -> bool;
    /// Shows or hides a window that stands by itself.
    fn show_standalone(&self, visible: bool);
    fn close(&self);
}

impl OverlayHandle for rune::WindowHandle {
    fn window_number(&self) -> Option<u32> {
        rune::WindowHandle::window_number(self)
    }

    fn place(&self, rect: Option<[f64; 4]>, raise: bool) -> bool {
        place(self, rect, raise)
    }

    fn show_standalone(&self, visible: bool) {
        if visible { self.show() } else { self.hide() }
    }

    fn close(&self) {
        rune::WindowHandle::close(self);
    }
}

/// The app around the windows.
pub trait OverlayPlacer<H> {
    /// Whether this session has overlay windows, and one can be made now.
    fn can_open(&self) -> bool;
    /// The browser window from corner to corner. Asked only when a full-window overlay is up.
    fn window_bounds(&self) -> [f64; 4];
    fn open_window(&mut self, o: Overlay) -> Option<H>;
    fn host(&mut self, call: Host);
    fn wake_after(&mut self, delay: Duration);
    fn wake_at(&mut self, clock: f64);
}

/// Where a panel should be.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PanelPresentation {
    /// In points from the browser window's top left, or `None` when it should go.
    pub rect: Option<[f64; 4]>,
    /// Seconds it stays at its last place once `rect` goes, for its way out.
    pub exit_secs: Option<f64>,
    /// Seconds its shadow is taken again after it moved.
    pub shadow_secs: Option<f64>,
    /// The same until a time on Rune's clock, for what moves inside it.
    pub shadow_until: Option<f64>,
}

impl PanelPresentation {
    pub const fn plain(rect: Option<[f64; 4]>) -> Self {
        Self { rect, exit_secs: None, shadow_secs: None, shadow_until: None }
    }
}

/// Whether a click-through overlay should be seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hud {
    Away,
    /// Not seen yet, and its window is made: what it shows must not wait for one.
    Ready,
    Shown,
}

impl Hud {
    pub const fn when(shown: bool) -> Self {
        if shown { Hud::Shown } else { Hud::Away }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelStep {
    /// Its place changed: what is laid out from the window's corner is drawn again.
    pub rect_changed: bool,
    /// Its window's number, while it is up over the page.
    pub window: Option<u32>,
}

// ---- The registry -------------------------------------------------------------------------------

#[derive(Debug)]
struct Slot<H> {
    window: Option<H>,
    /// `Host::ExcludeFromParent` was sent for `window`.
    excluded: bool,
    /// Up in front of the page windows. A page switch clears it, and the next step raises it again.
    attached: bool,
    /// A `Drag`, `Hover` or `Status` that should be seen, also where a run has no windows.
    shown: bool,
    /// Where it was last put.
    rect: Option<[f64; 4]>,
    /// Shown before it had a number, or never placed: taking it away must still hide it.
    pending_show: bool,
    ready_retries: u8,
    /// When its way out ends, on Rune's clock.
    exit_until: Option<f64>,
    /// Since when it is unused, on Rune's clock.
    idle_since: Option<f64>,
    open_started: Option<Instant>,
}

impl<H> Default for Slot<H> {
    fn default() -> Self {
        Self {
            window: None,
            excluded: false,
            attached: false,
            shown: false,
            rect: None,
            pending_show: false,
            ready_retries: 0,
            exit_until: None,
            idle_since: None,
            open_started: None,
        }
    }
}

/// Every overlay's window and what it was last told.
#[derive(Debug)]
pub struct OverlayRegistry<H = rune::WindowHandle> {
    slots: [Slot<H>; Overlay::ALL.len()],
    /// A dialog was open as the displays changed, which can take its keys: the bar asks once more.
    refocus_bar: bool,
    /// Whose shadow is taken again on every frame, and until when.
    shadows: Vec<(Overlay, f64)>,
}

impl<H> Default for OverlayRegistry<H> {
    fn default() -> Self {
        Self { slots: std::array::from_fn(|_| Slot::default()), refocus_bar: false, shadows: Vec::new() }
    }
}

impl<H: OverlayHandle> OverlayRegistry<H> {
    fn slot(&self, o: Overlay) -> &Slot<H> {
        &self.slots[o.index()]
    }

    fn slot_mut(&mut self, o: Overlay) -> &mut Slot<H> {
        &mut self.slots[o.index()]
    }

    pub fn window(&self, o: Overlay) -> Option<&H> {
        self.slot(o).window.as_ref()
    }

    pub fn window_number(&self, o: Overlay) -> Option<u32> {
        self.window(o).and_then(H::window_number)
    }

    pub fn has_window(&self, o: Overlay) -> bool {
        self.slot(o).window.is_some()
    }

    pub fn windows(&self) -> impl Iterator<Item = (Overlay, &H)> {
        Overlay::ALL.into_iter().filter_map(|o| self.window(o).map(|w| (o, w)))
    }

    pub fn is_attached(&self, o: Overlay) -> bool {
        self.slot(o).attached
    }

    pub fn is_shown(&self, o: Overlay) -> bool {
        self.slot(o).shown
    }

    pub fn rect(&self, o: Overlay) -> Option<[f64; 4]> {
        self.slot(o).rect
    }

    /// For tests, which have no windows: as if it had been placed.
    #[cfg(test)]
    pub fn seed(&mut self, o: Overlay, rect: Option<[f64; 4]>) {
        let shown = o.is_full_window() && rect.is_some();
        *self.slot_mut(o) = Slot { rect, attached: rect.is_some(), shown, ..Slot::default() };
    }

    #[cfg(test)]
    pub fn asks_for_the_bars_keys(&self) -> bool {
        self.refocus_bar
    }

    /// Up, or on its way.
    fn is_up(&self, o: Overlay) -> bool {
        let slot = self.slot(o);
        slot.shown || slot.rect.is_some() || slot.pending_show
    }

    /// Makes `o`'s window if it has none. False when this session cannot.
    pub fn ensure_window(&mut self, o: Overlay, placer: &mut impl OverlayPlacer<H>) -> bool {
        if !placer.can_open() {
            return false;
        }
        if self.has_window(o) {
            self.slot_mut(o).idle_since = None;
            return true;
        }
        let window = placer.open_window(o);
        *self.slot_mut(o) = Slot { window, open_started: Some(Instant::now()), ..Slot::default() };
        placer.wake_after(WINDOW_OPEN_WAKE);
        self.has_window(o)
    }

    /// Takes the windows `main` made, and once each window has a number keeps it out of the page's
    /// window group. `opened` is told how long a window took to get its number.
    pub fn attach_windows(
        &mut self,
        mut take: impl FnMut(Overlay) -> Option<H>,
        mut opened: impl FnMut(Duration),
        mut host: impl FnMut(Host),
    ) {
        for o in Overlay::ALL {
            let slot = self.slot_mut(o);
            let taken = if slot.window.is_none() { take(o) } else { None };
            let was_made_by_main = taken.is_some();
            if was_made_by_main {
                *slot = Slot { window: taken, ..Slot::default() };
            }
            let Some(n) = slot.window.as_ref().and_then(H::window_number) else { continue };
            if let Some(started) = slot.open_started.take() {
                opened(started.elapsed());
            }
            // A bar made on its first press is kept out as it is first placed.
            if (o != Overlay::Bar || was_made_by_main) && !std::mem::replace(&mut slot.excluded, true) {
                host(Host::ExcludeFromParent(n));
                // The bar takes the keys at any press.
                if o.is_child() && o != Overlay::Bar {
                    host(Host::DressOverlay(n));
                }
            }
        }
    }

    /// Asks for another look at a window that has no number yet: soon at first, then slowly.
    fn look_again(&mut self, o: Overlay, placer: &mut impl OverlayPlacer<H>) {
        let retries = &mut self.slot_mut(o).ready_retries;
        *retries = retries.saturating_add(1);
        if *retries == MAX_WINDOW_READY_RETRIES + 1 {
            eprintln!("lointain: overlay {o:?} still has no window number");
        }
        placer.wake_after(if *retries <= MAX_WINDOW_READY_RETRIES { WINDOW_READY_RETRY } else { WINDOW_READY_SLOW_RETRY });
    }

    /// Puts back what stays over `raised`. The bar is raised at once, over the whole window as it is
    /// now, without asking for its keys. The hover card and the toast are only marked: `poll` places
    /// them after the peek, over what was shown in between.
    fn restack_over(&mut self, raised: Overlay, placer: &impl OverlayPlacer<H>) {
        for o in Overlay::PLACE_ORDER.into_iter().filter(|o| o.stays_over(raised)) {
            let slot = self.slot_mut(o);
            if o != Overlay::Bar {
                slot.attached = false;
            } else if slot.rect.is_some()
                && slot.attached
                && let Some(w) = &slot.window
            {
                let whole = placer.window_bounds();
                slot.attached = w.place(Some(whole), true);
                if slot.attached {
                    slot.rect = Some(whole);
                }
            }
        }
    }

    /// The bar's window up or away. It asks for the keys as it opens, on `refocus`, and once after a
    /// display change under a dialog; not when it only goes back on top, which a page switch in the
    /// background does too.
    pub fn sync_bar(&mut self, want: bool, refocus: bool, placer: &mut impl OverlayPlacer<H>) {
        const BAR: Overlay = Overlay::Bar;
        if !want {
            self.refocus_bar = false;
            if self.is_up(BAR) {
                let slot = self.slot_mut(BAR);
                (slot.rect, slot.attached, slot.pending_show, slot.ready_retries) = (None, false, false, 0);
                if let Some(w) = &slot.window {
                    w.place(None, false);
                    if let Some(n) = w.window_number() {
                        placer.host(Host::Overlay(n, false));
                    }
                }
            }
            return;
        }
        if !self.has_window(BAR) && !self.ensure_window(BAR, placer) {
            return;
        }
        let whole = placer.window_bounds();
        let asked = refocus || self.refocus_bar;
        let slot = self.slot_mut(BAR);
        let Some(w) = &slot.window else { return };
        let Some(n) = w.window_number() else {
            if !std::mem::replace(&mut slot.pending_show, true) {
                w.place(Some(whole), true);
            }
            return self.look_again(BAR, placer);
        };
        slot.ready_retries = 0;
        if !std::mem::replace(&mut slot.excluded, true) {
            placer.host(Host::ExcludeFromParent(n));
        }
        let keys = slot.rect.is_none() || asked;
        let raise = keys || !slot.attached;
        if !raise && slot.rect == Some(whole) {
            return;
        }
        if !w.place(Some(whole), raise) {
            slot.attached = false;
            slot.pending_show |= raise;
            return;
        }
        slot.rect = Some(whole);
        if raise {
            (slot.attached, slot.pending_show) = (true, false);
            self.refocus_bar = false;
        }
        if keys {
            placer.host(Host::Overlay(n, true));
        }
    }

    /// A click-through overlay (`Drag`, `Hover`, `Status`) over the whole window, or away.
    pub fn step_hud(&mut self, o: Overlay, hud: Hud, placer: &mut impl OverlayPlacer<H>) {
        debug_assert!(matches!(o, Overlay::Drag | Overlay::Hover | Overlay::Status), "{o:?}");
        if hud != Hud::Away {
            self.ensure_window(o, placer);
        }
        let visible = hud == Hud::Shown;
        let slot = self.slot_mut(o);
        let was_shown = std::mem::replace(&mut slot.shown, visible);
        let Some(w) = &slot.window else { return };
        if !visible {
            if was_shown {
                w.place(None, false);
                (slot.attached, slot.rect, slot.ready_retries) = (false, None, 0);
            }
            return;
        }
        let whole = placer.window_bounds();
        let raise = !was_shown || !slot.attached;
        if !raise && slot.rect == Some(whole) {
            return;
        }
        slot.attached = w.place(Some(whole), raise);
        if slot.attached {
            (slot.rect, slot.ready_retries) = (Some(whole), 0);
            if raise {
                self.restack_over(o, placer);
            }
        } else if w.window_number().is_none() {
            self.look_again(o, placer);
        }
    }

    /// A panel where `pres` says.
    pub fn step_panel(&mut self, o: Overlay, pres: PanelPresentation, clock: f64, placer: &mut impl OverlayPlacer<H>) -> PanelStep {
        debug_assert!(o.is_child() && !o.is_full_window(), "{o:?}");
        let slot = self.slot_mut(o);
        let was = slot.rect;
        let want = match (pres.exit_secs, was) {
            (Some(secs), Some(last)) if pres.rect.is_none() => {
                let until = *slot.exit_until.get_or_insert(clock + secs);
                (clock < until).then(|| {
                    placer.wake_after(Duration::from_millis(((until - clock) * 1000.0).ceil().max(16.0) as u64));
                    last
                })
            }
            _ => pres.rect,
        };
        if pres.rect.is_some() || want.is_none() {
            slot.exit_until = None;
        }
        if want.is_some() {
            self.ensure_window(o, placer);
        }
        let slot = self.slot_mut(o);
        let raise = want.is_some() && !slot.attached;
        let changed = want != was || raise;
        let leaving = slot.exit_until.is_some();
        let cancelled = want.is_none() && slot.pending_show;
        if slot.window.is_some()
            && let Some(until) = (pres.shadow_secs.filter(|_| changed || leaving).map(|s| clock + s))
                .into_iter()
                .chain(pres.shadow_until)
                .reduce(f64::max)
        {
            self.schedule_shadow(o, until);
        }
        let slot = self.slot_mut(o);
        if !(changed || cancelled) || (slot.window.is_none() && raise) {
            return PanelStep { rect_changed: false, window: self.window_number(o).filter(|_| self.is_attached(o)) };
        }
        let placed = slot.window.as_ref().is_some_and(|w| w.place(want, raise));
        let number = slot.window.as_ref().and_then(H::window_number);
        slot.attached = want.is_some() && placed;
        if placed || want.is_none() {
            slot.rect = want;
        }
        slot.pending_show = want.is_some() && !placed && number.is_none();
        let rect_changed = slot.rect != was;
        let window = number.filter(|_| slot.attached);
        if slot.pending_show {
            self.look_again(o, placer);
        } else {
            slot.ready_retries = 0;
        }
        match o {
            Overlay::Peek => placer.host(Host::PeekWindow(window)),
            Overlay::NavHistory => placer.host(Host::NavHistoryWindow(window)),
            _ => {}
        }
        // The toast and the hover card go back over the peek when it only moved, too.
        if self.is_attached(o) && (raise || o == Overlay::Peek) {
            self.restack_over(o, placer);
        }
        PanelStep { rect_changed, window }
    }

    /// Takes the link preview away at once, also after a page switch or before it had a number.
    pub fn hide_preview(&mut self) {
        let was_up = self.is_up(Overlay::Preview);
        let slot = self.slot_mut(Overlay::Preview);
        (slot.rect, slot.attached, slot.pending_show, slot.ready_retries) = (None, false, false, 0);
        if was_up && let Some(w) = &slot.window {
            w.place(None, false);
        }
    }

    /// The external links' window at `frame` on the screen, or away. Its number, once it has one.
    pub fn step_quick(&mut self, frame: Option<[f64; 4]>, placer: &mut impl OverlayPlacer<H>) -> Option<u32> {
        let Some(frame) = frame else {
            self.hide_quick(|call| placer.host(call));
            return None;
        };
        self.ensure_window(Overlay::Quick, placer);
        let slot = self.slot_mut(Overlay::Quick);
        let w = slot.window.as_ref()?;
        let number = w.window_number();
        if slot.rect == Some(frame) {
            return number;
        }
        if !slot.pending_show || number.is_some() {
            w.show_standalone(true);
        }
        slot.pending_show = number.is_none();
        if let Some(n) = number {
            (slot.rect, slot.ready_retries) = (Some(frame), 0);
            placer.host(Host::QuickWindow(n, Some(frame)));
        } else {
            self.look_again(Overlay::Quick, placer);
        }
        number
    }

    pub fn hide_quick(&mut self, mut host: impl FnMut(Host)) {
        let was_up = self.is_up(Overlay::Quick);
        let slot = self.slot_mut(Overlay::Quick);
        (slot.rect, slot.pending_show, slot.ready_retries) = (None, false, 0);
        if was_up && let Some(w) = &slot.window {
            if let Some(n) = w.window_number() {
                host(Host::QuickWindow(n, None));
            }
            w.show_standalone(false);
        }
    }

    /// The window of `o` if it may take the keys now: it is up, and the bar is neither up nor
    /// wanted.
    pub fn keys_window(&self, o: Overlay, bar_wanted: bool) -> Option<u32> {
        self.window_number(o).filter(|_| !bar_wanted && self.is_attached(o) && self.rect(Overlay::Bar).is_none())
    }

    /// Closes the windows unused for `after` seconds, which gives their memory back.
    pub fn reclaim_idle(&mut self, in_use: impl Fn(Overlay) -> bool, clock: f64, after: f64, placer: &mut impl OverlayPlacer<H>) {
        if !placer.can_open() {
            return;
        }
        let mut next = f64::INFINITY;
        for o in Overlay::ALL {
            let used = self.is_up(o) || in_use(o);
            let slot = self.slot_mut(o);
            if used || slot.window.is_none() {
                slot.idle_since = None;
                continue;
            }
            let due = *slot.idle_since.get_or_insert(clock) + after;
            if clock < due {
                next = next.min(due);
            } else if let Some(w) = std::mem::take(slot).window {
                w.close();
                self.shadows.retain(|w| w.0 != o);
            }
        }
        if next.is_finite() {
            placer.wake_at(next);
        }
    }

    /// A page window was put in front: every child overlay goes back over it on its next step.
    pub fn mark_all_child_unattached(&mut self) {
        for o in Overlay::ALL.into_iter().filter(|o| o.is_child()) {
            self.slot_mut(o).attached = false;
        }
    }

    /// The same after a display change, which can take the keys from a dialog: `refocus_bar` asks
    /// for them once more.
    pub fn mark_display_resync(&mut self, refocus_bar: bool) {
        self.mark_all_child_unattached();
        self.refocus_bar |= refocus_bar;
    }

    fn schedule_shadow(&mut self, o: Overlay, until: f64) {
        self.shadows.retain(|w| w.0 != o);
        self.shadows.push((o, until));
    }

    /// Calls `take_again` for each window whose shadow changes. True while any is left.
    pub fn step_shadows(&mut self, clock: f64, later: f64, mut take_again: impl FnMut(u32)) -> bool {
        for (o, _) in &self.shadows {
            if let Some(n) = self.window_number(*o) {
                take_again(n);
            }
        }
        self.shadows.retain(|w| clock < w.1 + later);
        !self.shadows.is_empty()
    }
}

/// Places an overlay window at `rect` (points from the browser window's top left) over every page,
/// or takes it away. It never takes the keys. One that is up only moves, unless `raise` puts it back
/// over a page that was just shown. False while its native window is still being made: ask again.
pub fn place(w: &rune::WindowHandle, rect: Option<[f64; 4]>, raise: bool) -> bool {
    if w.window_number().is_none() {
        // Made hidden, it gets its native window the first time it is shown, wherever macOS puts it:
        // nothing of it is seen until it has been put in its own place (the first ⌘T jumped there).
        if rect.is_some() {
            w.set_opacity(0.0, None);
        }
        w.set_visible(rect.is_some());
        return false;
    }
    let placed = w.place_in_parent(rect.map(|r| r.map(|v| v as f32)));
    if placed && raise && rect.is_some() {
        w.raise();
    }
    if placed && rect.is_some() && w.opacity() < 1.0 {
        w.set_opacity(1.0, None);
    }
    placed
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;

    use super::*;

    const WHOLE: [f64; 4] = [0.0, 0.0, 1320.0, 860.0];
    const FULL_SCREEN: [f64; 4] = [0.0, 0.0, 2560.0, 1080.0];
    const R: [f64; 4] = [100.0, 120.0, 320.0, 140.0];
    const R2: [f64; 4] = [140.0, 160.0, 320.0, 140.0];

    /// What reached macOS, the engine or Rune, in order.
    #[derive(Clone, Debug, PartialEq)]
    enum Call {
        Open(Overlay),
        Place(Overlay, Option<[f64; 4]>, bool),
        Show(Overlay, bool),
        Close(Overlay),
        Told(Host),
        Wake(Duration),
        WakeAt(f64),
    }
    use Call::*;

    #[derive(Clone, Debug)]
    struct Window {
        o: Overlay,
        number: Rc<Cell<Option<u32>>>,
        fails: Rc<Cell<bool>>,
        calls: Rc<RefCell<Vec<Call>>>,
    }

    impl OverlayHandle for Window {
        fn window_number(&self) -> Option<u32> {
            self.number.get()
        }

        fn place(&self, rect: Option<[f64; 4]>, raise: bool) -> bool {
            self.calls.borrow_mut().push(Place(self.o, rect, raise));
            self.number.get().is_some() && !self.fails.get()
        }

        fn show_standalone(&self, visible: bool) {
            self.calls.borrow_mut().push(Show(self.o, visible));
        }

        fn close(&self) {
            self.calls.borrow_mut().push(Close(self.o));
        }
    }

    struct App {
        can_open: bool,
        /// A new window has its number at once.
        numbered: bool,
        bounds: [f64; 4],
        asked_bounds: Cell<usize>,
        calls: Rc<RefCell<Vec<Call>>>,
        windows: HashMap<Overlay, Window>,
        /// How many windows said how long they took to come.
        timed: usize,
    }

    /// The number `o`'s window gets.
    fn n(o: Overlay) -> u32 {
        100 + o.index() as u32
    }

    impl App {
        fn make(&mut self, o: Overlay, numbered: bool) -> Window {
            let w = Window { o, number: Rc::new(Cell::new(numbered.then(|| n(o)))), fails: Rc::default(), calls: self.calls.clone() };
            self.windows.insert(o, w.clone());
            w
        }
    }

    impl OverlayPlacer<Window> for App {
        fn can_open(&self) -> bool {
            self.can_open
        }

        fn window_bounds(&self) -> [f64; 4] {
            self.asked_bounds.set(self.asked_bounds.get() + 1);
            self.bounds
        }

        fn open_window(&mut self, o: Overlay) -> Option<Window> {
            self.calls.borrow_mut().push(Open(o));
            Some(self.make(o, self.numbered))
        }

        fn host(&mut self, call: Host) {
            self.calls.borrow_mut().push(Told(call));
        }

        fn wake_after(&mut self, delay: Duration) {
            self.calls.borrow_mut().push(Wake(delay));
        }

        fn wake_at(&mut self, clock: f64) {
            self.calls.borrow_mut().push(WakeAt(clock));
        }
    }

    /// The registry and the app around it. Each step returns the calls it made.
    struct Run {
        reg: OverlayRegistry<Window>,
        app: App,
    }

    impl Run {
        /// Windows that have their number as they open.
        fn new() -> Self {
            Self {
                reg: OverlayRegistry::default(),
                app: App {
                    can_open: true,
                    numbered: true,
                    bounds: WHOLE,
                    asked_bounds: Cell::new(0),
                    calls: Rc::default(),
                    windows: HashMap::new(),
                    timed: 0,
                },
            }
        }

        /// Windows that wait for theirs, until [`Run::bind`].
        fn slow() -> Self {
            let mut run = Self::new();
            run.app.numbered = false;
            run
        }

        fn bind(&self, o: Overlay) {
            self.app.windows[&o].number.set(Some(n(o)));
        }

        fn fail(&self, o: Overlay, fails: bool) {
            self.app.windows[&o].fails.set(fails);
        }

        fn calls(&self) -> Vec<Call> {
            self.app.calls.take()
        }

        fn bar(&mut self, want: bool, refocus: bool) -> Vec<Call> {
            self.reg.sync_bar(want, refocus, &mut self.app);
            self.calls()
        }

        fn hud(&mut self, o: Overlay, visible: bool) -> Vec<Call> {
            self.reg.step_hud(o, Hud::when(visible), &mut self.app);
            self.calls()
        }

        fn step(&mut self, o: Overlay, pres: PanelPresentation, clock: f64) -> (PanelStep, Vec<Call>) {
            let step = self.reg.step_panel(o, pres, clock, &mut self.app);
            (step, self.calls())
        }

        fn panel(&mut self, o: Overlay, rect: Option<[f64; 4]>) -> Vec<Call> {
            self.step(o, PanelPresentation::plain(rect), 1.0).1
        }

        fn quick(&mut self, frame: Option<[f64; 4]>) -> (Option<u32>, Vec<Call>) {
            let number = self.reg.step_quick(frame, &mut self.app);
            (number, self.calls())
        }

        fn idle(&mut self, in_use: &[Overlay], clock: f64) -> Vec<Call> {
            self.reg.reclaim_idle(|o| in_use.contains(&o), clock, 60.0, &mut self.app);
            self.calls()
        }

        fn attach(&mut self, mut made_by_main: Option<Window>) -> Vec<Call> {
            let calls = self.app.calls.clone();
            self.reg.attach_windows(
                |o| made_by_main.take_if(|w| w.o == o),
                |_| self.app.timed += 1,
                |call| calls.borrow_mut().push(Told(call)),
            );
            self.calls()
        }
    }

    fn up(o: Overlay, rect: [f64; 4]) -> Call {
        Place(o, Some(rect), true)
    }

    fn away(o: Overlay) -> Call {
        Place(o, None, false)
    }

    fn keys() -> Call {
        Told(Host::Overlay(n(Overlay::Bar), true))
    }

    fn bar_gone() -> Vec<Call> {
        vec![away(Overlay::Bar), Told(Host::Overlay(n(Overlay::Bar), false))]
    }

    // ---- The bar ------------------------------------------------------------------------------

    /// ⌘T pressed again and again: each press puts the window up or takes it away at once, and
    /// nothing is left to happen later.
    #[test]
    fn the_bar_follows_every_press_at_once() {
        let mut run = Run::new();
        assert_eq!(
            run.bar(true, false),
            [Open(Overlay::Bar), Wake(WINDOW_OPEN_WAKE), Told(Host::ExcludeFromParent(n(Overlay::Bar))), up(Overlay::Bar, WHOLE), keys()]
        );
        for _ in 0..50 {
            assert_eq!(run.bar(false, false), bar_gone());
            let asked = run.app.asked_bounds.get();
            assert_eq!(run.bar(false, false), [], "taken away once");
            assert_eq!(run.app.asked_bounds.get(), asked, "a hidden bar asks nothing");
            assert_eq!(run.bar(true, false), [up(Overlay::Bar, WHOLE), keys()]);
            assert_eq!(run.bar(true, false), [], "put up once");
        }
        assert_eq!(run.bar(true, true), [up(Overlay::Bar, WHOLE), keys()], "the keys again");
    }

    #[test]
    fn an_open_bar_follows_the_window_into_full_screen() {
        let mut run = Run::new();
        run.bar(true, false);
        run.app.bounds = FULL_SCREEN;
        assert_eq!(run.bar(true, false), [Place(Overlay::Bar, Some(FULL_SCREEN), false)], "it only moves");
        assert_eq!(run.bar(true, false), []);
        run.bar(false, false);
        run.app.bounds = WHOLE;
        assert_eq!(run.bar(false, false), [], "closed, it is placed when it next opens");
    }

    #[test]
    fn a_bar_closed_and_opened_while_its_window_is_made_still_comes_up() {
        let mut run = Run::slow();
        assert_eq!(
            run.bar(true, false),
            [Open(Overlay::Bar), Wake(WINDOW_OPEN_WAKE), up(Overlay::Bar, WHOLE), Wake(WINDOW_READY_RETRY)]
        );
        assert_eq!(run.bar(true, false), [Wake(WINDOW_READY_RETRY)], "asked once");
        assert_eq!(run.idle(&[], 1000.0), [], "on its way, it is in use");
        assert_eq!(run.bar(false, false), [away(Overlay::Bar)], "closed, it must not come up later");
        assert_eq!(run.bar(true, false), [up(Overlay::Bar, WHOLE), Wake(WINDOW_READY_RETRY)]);
        run.bind(Overlay::Bar);
        assert_eq!(
            run.bar(true, false),
            [Told(Host::ExcludeFromParent(n(Overlay::Bar))), up(Overlay::Bar, WHOLE), keys()]
        );
    }

    #[test]
    fn a_bar_that_macos_does_not_place_is_tried_again_and_still_taken_away() {
        let mut run = Run::new();
        run.bar(true, false);
        run.fail(Overlay::Bar, true);
        run.panel(Overlay::Peek, Some(R));
        assert!(!run.reg.is_attached(Overlay::Bar));
        run.fail(Overlay::Bar, false);
        assert_eq!(run.bar(true, false), [up(Overlay::Bar, WHOLE)], "back on top, without asking for the keys");

        // Never placed at all: closing it still hides it.
        let mut run = Run::slow();
        run.bar(true, false);
        run.bind(Overlay::Bar);
        run.fail(Overlay::Bar, true);
        let tried = run.bar(true, false);
        assert!(!tried.contains(&keys()) && !tried.iter().any(|c| matches!(c, Wake(_))), "{tried:?}");
        assert_eq!(run.bar(false, false), bar_gone());
        // Nor the next time it opens.
        run.bar(true, false);
        assert_eq!(run.bar(false, false), bar_gone());
    }

    /// A page switch in the background, or a display change, must not take another app's keys. Under
    /// a dialog in the front app, a display change can have taken Lointain's: it asks once.
    #[test]
    fn the_bar_goes_back_on_top_without_the_keys_unless_a_dialog_lost_them() {
        let mut run = Run::new();
        run.bar(true, false);
        run.reg.mark_all_child_unattached();
        assert_eq!(run.bar(true, false), [up(Overlay::Bar, WHOLE)], "a page switch");
        run.reg.mark_display_resync(false);
        assert_eq!(run.bar(true, false), [up(Overlay::Bar, WHOLE)], "a display change");
        run.reg.mark_display_resync(true);
        assert_eq!(run.bar(true, false), [up(Overlay::Bar, WHOLE), keys()], "a display change under a dialog");
        run.reg.mark_all_child_unattached();
        assert_eq!(run.bar(true, false), [up(Overlay::Bar, WHOLE)], "asked once");
        run.reg.mark_display_resync(true);
        run.bar(false, false);
        assert!(!run.reg.refocus_bar, "closed, it asks for nothing");
    }

    // ---- What goes in front of what -----------------------------------------------------------

    const PANELS: [Overlay; 5] = [Overlay::Preview, Overlay::NavHistory, Overlay::Agent, Overlay::Report, Overlay::Toast];

    fn raised(calls: &[Call]) -> Vec<Overlay> {
        calls.iter().filter_map(|c| if let Place(o, _, true) = c { Some(*o) } else { None }).collect()
    }

    /// Places everything that is up, as `poll` does.
    fn frame(run: &mut Run, panels: &[Overlay], huds: &[Overlay], bar: bool) -> Vec<Call> {
        let mut calls = vec![];
        for o in std::iter::once(Overlay::Drag).chain(Overlay::PLACE_ORDER) {
            calls.extend(match o {
                Overlay::Bar => run.bar(bar, false),
                _ if o.is_full_window() => run.hud(o, huds.contains(&o)),
                _ => run.panel(o, panels.contains(&o).then_some(R)),
            });
        }
        calls
    }

    #[test]
    fn what_is_shown_last_is_in_front_but_under_the_bar() {
        let mut run = Run::new();
        for o in PANELS {
            assert_eq!(raised(&run.panel(o, Some(R))), [o], "nothing else is raised");
        }
        assert_eq!(raised(&run.hud(Overlay::Hover, true)), [Overlay::Hover]);
        run.bar(true, false);
        for o in PANELS {
            run.panel(o, None);
            let calls = run.panel(o, Some(R));
            assert_eq!(raised(&calls), [o, Overlay::Bar]);
            assert!(!calls.contains(&keys()), "{o:?}: the bar only moves up");
        }
        for o in [Overlay::Status, Overlay::Drag] {
            assert_eq!(run.hud(o, true).iter().filter(|c| matches!(c, Place(..))).count(), 2, "{o:?}, then the bar");
        }
        assert_eq!(run.panel(Overlay::Agent, Some(R2)), [Place(Overlay::Agent, Some(R2), false)], "one that only moves raises nothing");

        // A raise on the frame of a resize: the bar has the new size at once, and nothing to do after.
        run.hud(Overlay::Status, false);
        run.app.bounds = FULL_SCREEN;
        assert_eq!(run.hud(Overlay::Status, true), [up(Overlay::Status, FULL_SCREEN), up(Overlay::Bar, FULL_SCREEN)]);
        assert_eq!(run.bar(true, false), []);
    }

    /// Each time the peek is placed, also when it only moves, the toast and the hover card go back
    /// over it on their own step, over what was shown in between.
    #[test]
    fn the_toast_and_the_hover_card_stay_over_the_peek() {
        let mut run = Run::new();
        run.hud(Overlay::Hover, true);
        run.panel(Overlay::Toast, Some(R));
        for peek in [R, R2] {
            run.panel(Overlay::Peek, Some(peek));
            assert_eq!(run.hud(Overlay::Hover, true), [up(Overlay::Hover, WHOLE)]);
            assert_eq!(run.panel(Overlay::Toast, Some(R)), [up(Overlay::Toast, R)]);
        }
    }

    #[test]
    fn a_page_switch_raises_each_window_once_and_the_bar_last() {
        let mut run = Run::new();
        let panels = [&PANELS[..], &[Overlay::Peek]].concat();
        let huds = [Overlay::Drag, Overlay::Hover, Overlay::Status];
        frame(&mut run, &panels, &huds, true);
        run.reg.mark_all_child_unattached();
        let calls = frame(&mut run, &panels, &huds, true);
        // From behind to in front: every child of the browser window.
        use Overlay as O;
        let order = [O::Drag, O::Preview, O::Peek, O::NavHistory, O::Hover, O::Status, O::Agent, O::Report, O::Toast, O::Bar];
        assert_eq!(raised(&calls), order);
        assert!(!calls.contains(&keys()));
        assert_eq!(frame(&mut run, &panels, &huds, true), [], "a frame that changes nothing makes no call");
    }

    /// The peek rises on the frame that also opens the Back list and the agent's card, with a notice
    /// and a hover card already up: the notice ends in front of all, the card over the hover card.
    #[test]
    fn what_opens_on_one_frame_with_the_peek_ends_in_order() {
        let mut run = Run::new();
        frame(&mut run, &[Overlay::Toast], &[Overlay::Hover], false);
        let panels = [Overlay::Toast, Overlay::Peek, Overlay::NavHistory, Overlay::Agent];
        let calls = frame(&mut run, &panels, &[Overlay::Hover], false);
        assert_eq!(raised(&calls), [Overlay::Peek, Overlay::NavHistory, Overlay::Hover, Overlay::Agent, Overlay::Toast]);
    }

    // ---- A window's life ----------------------------------------------------------------------

    #[test]
    fn a_new_window_is_kept_out_of_the_pages_group_once() {
        let out = |o| Told(Host::ExcludeFromParent(n(o)));
        let dress = |o| Told(Host::DressOverlay(n(o)));
        let mut run = Run::slow();
        for o in [Overlay::Bar, Overlay::Toast, Overlay::Quick] {
            run.reg.ensure_window(o, &mut run.app);
        }
        run.calls();
        let drag = run.app.make(Overlay::Drag, true);
        assert_eq!(run.attach(Some(drag)), [out(Overlay::Drag), dress(Overlay::Drag)], "the others have no number yet");
        for o in [Overlay::Bar, Overlay::Toast, Overlay::Quick] {
            run.bind(o);
        }
        assert_eq!(run.attach(None), [out(Overlay::Toast), dress(Overlay::Toast), out(Overlay::Quick)], "Quick is no child; the bar waits to be placed");
        assert_eq!(run.attach(None), []);
        assert_eq!(run.app.timed, 3, "each window made on first use, once");
        assert_eq!(run.bar(true, false)[0], out(Overlay::Bar));

        // Closed and made again, it is a new window.
        run.idle(&[Overlay::Bar], 0.0);
        run.idle(&[Overlay::Bar], 60.0);
        run.app.numbered = true;
        run.panel(Overlay::Toast, Some(R));
        assert_eq!(run.attach(None), [out(Overlay::Toast), dress(Overlay::Toast)]);

        // A bar `main` made is kept out as it is taken.
        let mut run = Run::new();
        let bar = run.app.make(Overlay::Bar, true);
        assert_eq!(run.attach(Some(bar)), [out(Overlay::Bar)]);
        assert_eq!(run.bar(true, false), [up(Overlay::Bar, WHOLE), keys()]);
    }

    #[test]
    fn a_hud_is_made_early_follows_the_window_and_costs_nothing_hidden() {
        let o = Overlay::Drag;
        let mut run = Run::slow();
        assert_eq!(run.hud(o, false), []);
        run.reg.step_hud(o, Hud::Ready, &mut run.app);
        assert_eq!(run.calls(), [Open(o), Wake(WINDOW_OPEN_WAKE)], "made, and not shown");
        assert_eq!(run.hud(o, false), []);
        assert_eq!(run.app.asked_bounds.get(), 0);

        assert_eq!(run.hud(o, true), [up(o, WHOLE), Wake(WINDOW_READY_RETRY)]);
        assert!(run.reg.is_shown(o) && !run.reg.is_attached(o));
        run.bind(o);
        assert_eq!(run.hud(o, true), [up(o, WHOLE)]);
        assert!(run.reg.is_attached(o));
        assert_eq!(run.hud(o, true), []);
        run.app.bounds = FULL_SCREEN;
        assert_eq!(run.hud(o, true), [Place(o, Some(FULL_SCREEN), false)], "a resize only moves it");
        assert_eq!(run.hud(o, false), [away(o)]);
        assert_eq!(run.hud(o, false), []);

        // Hidden before it had a number.
        let mut run = Run::slow();
        run.hud(o, true);
        assert_eq!(run.hud(o, false), [away(o)]);

        // A run without windows: it is shown, and nothing is called.
        let mut run = Run::new();
        run.app.can_open = false;
        assert_eq!(run.hud(o, true), []);
        assert!(run.reg.is_shown(o) && !run.reg.is_attached(o));
    }

    #[test]
    fn a_panel_opens_moves_goes_and_says_when_its_place_changed() {
        let o = Overlay::Agent;
        let plain = PanelPresentation::plain;
        let mut run = Run::slow();
        assert_eq!(run.panel(o, None), []);
        let (step, calls) = run.step(o, plain(Some(R)), 1.0);
        assert_eq!(step, PanelStep::default());
        assert_eq!(calls, [Open(o), Wake(WINDOW_OPEN_WAKE), up(o, R), Wake(WINDOW_READY_RETRY)]);
        assert_eq!(run.panel(o, None), [away(o)], "closed while it is made, it must not come up later");
        assert_eq!(run.panel(o, None), []);

        run.bind(o);
        let here = |rect_changed| PanelStep { rect_changed, window: Some(n(o)) };
        assert_eq!(run.step(o, plain(Some(R)), 1.0), (here(true), vec![up(o, R)]));
        assert_eq!(run.step(o, plain(Some(R)), 1.0), (here(false), vec![]));
        assert_eq!(run.step(o, plain(Some(R2)), 1.0), (here(true), vec![Place(o, Some(R2), false)]));
        run.reg.mark_all_child_unattached();
        assert_eq!(run.reg.rect(o), Some(R2), "a page switch leaves its place");
        assert_eq!(run.step(o, plain(Some(R2)), 1.0), (here(false), vec![up(o, R2)]));
        assert_eq!(run.step(o, plain(None), 1.0), (PanelStep { rect_changed: true, window: None }, vec![away(o)]));

        let mut run = Run::new();
        run.app.can_open = false;
        let all = PanelPresentation { rect: Some(R), exit_secs: Some(0.2), shadow_secs: Some(0.2), shadow_until: Some(9.0) };
        assert_eq!(run.step(Overlay::Toast, all, 1.0), (PanelStep::default(), vec![]), "a run without windows");
        assert!(!run.reg.step_shadows(1.0, 0.1, |_| {}));
    }

    #[test]
    fn a_link_preview_goes_at_once_also_after_a_page_switch_or_before_it_came() {
        let o = Overlay::Preview;
        let mut run = Run::new();
        run.panel(o, Some(R));
        run.reg.mark_all_child_unattached();
        run.reg.hide_preview();
        assert_eq!(run.calls(), [away(o)]);
        assert_eq!(run.reg.rect(o), None);
        run.reg.hide_preview();
        assert_eq!(run.calls(), [], "once");

        let mut run = Run::slow();
        run.panel(o, Some(R));
        run.reg.hide_preview();
        assert_eq!(run.calls(), [away(o)]);
    }

    #[test]
    fn a_notice_stays_for_its_way_out() {
        let o = Overlay::Toast;
        let toast = |rect| PanelPresentation { rect, exit_secs: Some(0.25), shadow_secs: None, shadow_until: None };
        let wake = |ms| Wake(Duration::from_millis(ms));
        let mut run = Run::new();
        run.step(o, toast(Some(R)), 10.0);
        assert_eq!(run.step(o, toast(None), 10.0).1, [wake(250)]);
        assert_eq!(run.step(o, toast(None), 10.125).1, [wake(125)]);
        assert_eq!(run.step(o, toast(Some(R)), 10.2).1, [], "another one comes in its place");
        assert_eq!(run.step(o, toast(None), 20.0).1, [wake(250)], "and has its whole way out");
        run.reg.mark_all_child_unattached();
        assert_eq!(run.step(o, toast(None), 20.125).1, [wake(125), up(o, R)], "over the page switched to");
        assert_eq!(run.step(o, toast(None), 20.25), (PanelStep { rect_changed: true, window: None }, vec![away(o)]));

        // Reduce Motion, turned on on its way out.
        run.step(o, toast(Some(R)), 30.0);
        run.step(o, toast(None), 30.0);
        assert_eq!(run.step(o, PanelPresentation::plain(None), 30.1).1, [away(o)]);

        // One never seen has no way out.
        let mut run = Run::slow();
        run.step(o, toast(Some(R)), 1.0);
        assert_eq!(run.step(o, toast(None), 1.0).1, [away(o)]);
    }

    #[test]
    fn a_shadow_follows_what_moves_and_a_little_longer() {
        let mut run = Run::new();
        let agent = |shadow_until| PanelPresentation { rect: Some(R), exit_secs: None, shadow_secs: Some(0.25), shadow_until };
        let shadows = |run: &mut Run, clock| {
            let mut seen = vec![];
            (run.reg.step_shadows(clock, 0.125, |n| seen.push(n)), seen)
        };
        assert_eq!(shadows(&mut run, 0.0), (false, vec![]));
        run.step(Overlay::Agent, agent(None), 1.0);
        run.step(Overlay::Toast, agent(None), 1.25);
        assert_eq!(shadows(&mut run, 1.25), (true, vec![n(Overlay::Agent), n(Overlay::Toast)]));
        assert_eq!(shadows(&mut run, 1.375), (true, vec![n(Overlay::Agent), n(Overlay::Toast)]), "the agent's last");
        assert_eq!(shadows(&mut run, 1.625), (false, vec![n(Overlay::Toast)]));

        run.step(Overlay::Agent, agent(None), 2.0);
        assert_eq!(shadows(&mut run, 2.0), (false, vec![]), "at rest, none");
        run.reg.mark_all_child_unattached();
        run.step(Overlay::Agent, agent(Some(4.0)), 3.0);
        assert!(shadows(&mut run, 3.9).0, "the later of the two ends");
    }

    #[test]
    fn a_window_unused_for_a_minute_closes() {
        let [hover, toast, peek, nav] = [Overlay::Hover, Overlay::Toast, Overlay::Peek, Overlay::NavHistory];
        let mut run = Run::new();
        for o in [hover, toast, nav] {
            run.reg.ensure_window(o, &mut run.app);
        }
        run.panel(peek, Some(R));
        assert_eq!(run.idle(&[toast, nav], 10.0), [WakeAt(70.0)]);
        assert_eq!(run.idle(&[toast], 25.0), [WakeAt(70.0)], "the first to close");
        assert_eq!(run.idle(&[toast], 70.0), [Close(hover), WakeAt(85.0)]);
        assert!(!run.reg.has_window(hover) && run.reg.has_window(peek), "one on screen stays");
        run.reg.ensure_window(nav, &mut run.app);
        assert_eq!(run.calls(), [], "asked for again, it is the same window");
        assert_eq!(run.idle(&[toast], 80.0), [WakeAt(140.0)], "and its minute starts again");
        assert_eq!(run.idle(&[toast, nav], 139.0), []);
        assert_eq!(run.idle(&[toast], 140.0), [WakeAt(200.0)]);

        run.app.can_open = false;
        assert_eq!(run.idle(&[], 1000.0), []);
    }

    #[test]
    fn a_window_without_a_number_is_looked_for_fast_then_slowly() {
        let looks = |calls: Vec<Call>, every| calls.iter().filter(|c| **c == Wake(every)).count();
        for o in [Overlay::Status, Overlay::Peek] {
            let mut run = Run::slow();
            let show = |run: &mut Run| if o.is_full_window() { run.hud(o, true) } else { run.panel(o, Some(R)) };
            let hide = |run: &mut Run| if o.is_full_window() { run.hud(o, false) } else { run.panel(o, None) };
            let mut calls = vec![];
            for _ in 0..MAX_WINDOW_READY_RETRIES as usize + 5 {
                calls.extend(show(&mut run));
            }
            assert_eq!(looks(calls.clone(), WINDOW_READY_RETRY), MAX_WINDOW_READY_RETRIES as usize, "{o:?}");
            assert_eq!(looks(calls, WINDOW_READY_SLOW_RETRY), 5, "{o:?}");
            hide(&mut run);
            assert_eq!(looks(show(&mut run), WINDOW_READY_RETRY), 1, "{o:?}: shown again, fast again");
            run.bind(o);
            show(&mut run);
            assert!(run.reg.is_attached(o), "{o:?}: a late number is still taken");

            // One macOS numbered and does not place is not looked for.
            hide(&mut run);
            run.fail(o, true);
            assert!(!show(&mut run).iter().any(|c| matches!(c, Wake(_))), "{o:?}");
            assert!(!run.reg.is_attached(o));
        }
    }

    // ---- The keys, the pointer and the external links' window ----------------------------------

    #[test]
    fn a_card_may_take_the_keys_only_while_it_is_up_and_the_bar_is_not() {
        let mut run = Run::new();
        for o in [Overlay::Agent, Overlay::Report] {
            assert_eq!(run.reg.keys_window(o, false), None);
            run.panel(o, Some(R));
            assert_eq!(run.reg.keys_window(o, false), Some(n(o)));
            assert_eq!(run.reg.keys_window(o, true), None, "{o:?}: the bar is on its way");
            run.bar(true, false);
            assert_eq!(run.reg.keys_window(o, false), None, "{o:?}");
            run.bar(false, false);
            run.reg.mark_all_child_unattached();
            assert_eq!(run.reg.keys_window(o, false), None, "{o:?}: behind the page switched to");
            run.panel(o, Some(R));
            assert_eq!(run.reg.keys_window(o, false), Some(n(o)));
        }
    }

    /// The engine sends the pointer to these two, so it is told whenever one comes or goes.
    #[test]
    fn the_engine_knows_the_peeks_and_the_history_lists_window() {
        let mut run = Run::new();
        for (o, told) in [(Overlay::Peek, Host::PeekWindow as fn(Option<u32>) -> Host), (Overlay::NavHistory, Host::NavHistoryWindow)] {
            assert_eq!(run.panel(o, Some(R)).last(), Some(&Told(told(Some(n(o))))));
            assert_eq!(run.panel(o, None), [away(o), Told(told(None))]);
            assert_eq!(run.panel(o, None), []);
        }
    }

    #[test]
    fn the_external_links_window_stands_by_itself() {
        let o = Overlay::Quick;
        let at = |frame| Told(Host::QuickWindow(n(o), frame));
        let mut run = Run::slow();
        assert_eq!(run.quick(None), (None, vec![]));
        assert_eq!(run.quick(Some(R)), (None, vec![Open(o), Wake(WINDOW_OPEN_WAKE), Show(o, true), Wake(WINDOW_READY_RETRY)]));
        assert_eq!(run.quick(Some(R)), (None, vec![Wake(WINDOW_READY_RETRY)]), "shown once");
        assert_eq!(run.quick(None), (None, vec![Show(o, false)]), "closed before it had a number");
        run.quick(Some(R));
        run.bind(o);
        assert_eq!(run.quick(Some(R)), (Some(n(o)), vec![Show(o, true), at(Some(R))]));
        assert_eq!(run.quick(Some(R)), (Some(n(o)), vec![]));
        assert_eq!(run.quick(Some(R2)), (Some(n(o)), vec![Show(o, true), at(Some(R2))]));

        run.app.numbered = true;
        run.reg.mark_all_child_unattached();
        assert!(!frame(&mut run, &[Overlay::Toast], &[], true).iter().any(|c| matches!(c, Place(Overlay::Quick, ..) | Show(..))));
        assert_eq!(run.quick(Some(R2)).1, [], "what happens over the browser window leaves it as it is");

        let calls = run.app.calls.clone();
        for _ in 0..2 {
            run.reg.hide_quick(|call| calls.borrow_mut().push(Told(call)));
        }
        assert_eq!(run.calls(), [at(None), Show(o, false)], "once");
        assert_eq!(run.reg.rect(o), None);
    }
}
