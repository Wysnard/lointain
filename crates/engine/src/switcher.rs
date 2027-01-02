/// Decision for a macOS `KeyDown` directed at a normal tab page window with respect to the
/// lightweight `Ctrl+Tab` MRU switcher. Intercepting at `NSApplication::sendEvent:` keeps
/// Chromium's `RenderWidgetHostImpl::PreHandleKeyboardEvent` from setting
/// `suppress_events_until_keydown_`, which would otherwise drop the subsequent `Control`/`Shift`
/// `FlagsChanged` keyup events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SwitcherKeyAction {
    Pass,
    StartAndStep { reverse: bool },
    Step { reverse: bool },
    Commit,
    Cancel,
}

/// macOS virtual key codes used by the switcher and modifier ledger.
pub(crate) const MAC_VK_RETURN: u16 = 36;
pub(crate) const MAC_VK_TAB: u16 = 48;
pub(crate) const MAC_VK_ESCAPE: u16 = 53;
pub(crate) const MAC_VK_SHIFT: u16 = 56;
pub(crate) const MAC_VK_CONTROL: u16 = 59;
pub(crate) const MAC_VK_RIGHT_SHIFT: u16 = 60;
pub(crate) const MAC_VK_RIGHT_CONTROL: u16 = 62;
pub(crate) const MAC_VK_LEFT: u16 = 123;
pub(crate) const MAC_VK_RIGHT: u16 = 124;
pub(crate) const MAC_VK_DOWN: u16 = 125;
pub(crate) const MAC_VK_UP: u16 = 126;

pub(crate) fn is_switcher_key_code(code: u16) -> bool {
    matches!(
        code,
        MAC_VK_TAB
            | MAC_VK_ESCAPE
            | MAC_VK_RETURN
            | MAC_VK_LEFT
            | MAC_VK_RIGHT
            | MAC_VK_UP
            | MAC_VK_DOWN
    )
}

/// Which page `NSWindow` currently believes a modifier key (`Control` or `Shift`) is held down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HeldMod {
    pub window: isize,
    pub key_code: u16,
}

/// Synthetic `NSEventType::FlagsChanged` event to send directly to an originating page window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SyntheticFlags {
    pub target_window: isize,
    pub key_code: u16,
    pub ctrl: bool,
    pub shift: bool,
}

/// Decision produced by [`ModifierLedger::on_flags_changed`] for one incoming AppKit
/// `FlagsChanged` event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FlagsDecision {
    pub synthesize: Vec<SyntheticFlags>,
    pub suppress_incoming: bool,
}

/// Pure per-page ledger tracking which Chromium page window currently believes `Control` or
/// `Shift` is pressed.
///
/// Guarantees that across `Ctrl+Tab` / `Ctrl+Shift+Tab` (releasing Control before Shift or Shift
/// before Control, pressing Shift while the overlay holds focus, committing with Return then
/// releasing Control, canceling with Escape, switching tabs/split panes, or the macOS app
/// resigning active):
/// 1. Every page that received a modifier keydown receives a matching keyup (never stuck).
/// 2. No page ever receives an orphan modifier keyup for a modifier it never saw pressed.
/// 3. Synthesized `FlagsChanged` events never invent a modifier flag that is `false` on the real
///    incoming OS event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModifierLedger {
    pub ctrl: Option<HeldMod>,
    pub shift: Option<HeldMod>,
}

impl ModifierLedger {
    pub(crate) const fn new() -> Self {
        Self { ctrl: None, shift: None }
    }

    fn has_ctrl(&self, window: isize) -> bool {
        self.ctrl.is_some_and(|h| h.window == window)
    }

    fn has_shift(&self, window: isize) -> bool {
        self.shift.is_some_and(|h| h.window == window)
    }

    /// Processes an incoming `FlagsChanged` event directed at `target_window`.
    pub(crate) fn on_flags_changed(
        &mut self,
        target_window: isize,
        target_is_page: bool,
        key_code: u16,
        ctrl_flag: bool,
        shift_flag: bool,
    ) -> FlagsDecision {
        let mut synthesize = Vec::new();
        match key_code {
            MAC_VK_CONTROL | MAC_VK_RIGHT_CONTROL => {
                // Reconcile Shift first if the real OS event says Shift is no longer held.
                if !shift_flag && let Some(held) = self.shift.take() {
                    synthesize.push(SyntheticFlags {
                        target_window: held.window,
                        key_code: held.key_code,
                        ctrl: ctrl_flag && self.has_ctrl(held.window),
                        shift: false,
                    });
                }
                if ctrl_flag {
                    if target_is_page {
                        if let Some(prev) = self.ctrl.replace(HeldMod { window: target_window, key_code })
                            && prev.window != target_window
                        {
                            synthesize.push(SyntheticFlags {
                                target_window: prev.window,
                                key_code: prev.key_code,
                                ctrl: false,
                                shift: shift_flag && self.has_shift(prev.window),
                            });
                        }
                    }
                    FlagsDecision { synthesize, suppress_incoming: false }
                } else {
                    let prev = self.ctrl.take();
                    match prev {
                        Some(held) if target_is_page && held.window == target_window => {
                            // If Shift is physically held (e.g. pressed on the overlay) while this
                            // page never saw Shift keydown, synthesize with shift=false and suppress
                            // the raw event. Never invent shift=true when shift_flag is false.
                            let effective_shift = shift_flag && self.has_shift(target_window);
                            if shift_flag != effective_shift {
                                synthesize.push(SyntheticFlags {
                                    target_window,
                                    key_code: held.key_code,
                                    ctrl: false,
                                    shift: effective_shift,
                                });
                                FlagsDecision { synthesize, suppress_incoming: true }
                            } else {
                                FlagsDecision { synthesize, suppress_incoming: false }
                            }
                        }
                        Some(held) => {
                            synthesize.push(SyntheticFlags {
                                target_window: held.window,
                                key_code: held.key_code,
                                ctrl: false,
                                shift: shift_flag && self.has_shift(held.window),
                            });
                            FlagsDecision { synthesize, suppress_incoming: target_is_page }
                        }
                        None => FlagsDecision { synthesize, suppress_incoming: target_is_page },
                    }
                }
            }
            MAC_VK_SHIFT | MAC_VK_RIGHT_SHIFT => {
                // Reconcile Control first if the real OS event says Control is no longer held.
                if !ctrl_flag && let Some(held) = self.ctrl.take() {
                    synthesize.push(SyntheticFlags {
                        target_window: held.window,
                        key_code: held.key_code,
                        ctrl: false,
                        shift: shift_flag && self.has_shift(held.window),
                    });
                }
                if shift_flag {
                    if target_is_page {
                        if let Some(prev) = self.shift.replace(HeldMod { window: target_window, key_code })
                            && prev.window != target_window
                        {
                            synthesize.push(SyntheticFlags {
                                target_window: prev.window,
                                key_code: prev.key_code,
                                ctrl: ctrl_flag && self.has_ctrl(prev.window),
                                shift: false,
                            });
                        }
                    }
                    FlagsDecision { synthesize, suppress_incoming: false }
                } else {
                    let prev = self.shift.take();
                    match prev {
                        Some(held) if target_is_page && held.window == target_window => {
                            let effective_ctrl = ctrl_flag && self.has_ctrl(target_window);
                            if ctrl_flag != effective_ctrl {
                                synthesize.push(SyntheticFlags {
                                    target_window,
                                    key_code: held.key_code,
                                    ctrl: effective_ctrl,
                                    shift: false,
                                });
                                FlagsDecision { synthesize, suppress_incoming: true }
                            } else {
                                FlagsDecision { synthesize, suppress_incoming: false }
                            }
                        }
                        Some(held) => {
                            synthesize.push(SyntheticFlags {
                                target_window: held.window,
                                key_code: held.key_code,
                                ctrl: ctrl_flag && self.has_ctrl(held.window),
                                shift: false,
                            });
                            FlagsDecision { synthesize, suppress_incoming: target_is_page }
                        }
                        None => FlagsDecision { synthesize, suppress_incoming: target_is_page },
                    }
                }
            }
            _ => {
                // Another modifier changed (e.g. Command/Option/CapsLock): if Control or Shift was
                // cleared without its own FlagsChanged, release the owner cleanly without inventing
                // any flag absent on this event.
                if !shift_flag && let Some(held) = self.shift.take() {
                    synthesize.push(SyntheticFlags {
                        target_window: held.window,
                        key_code: held.key_code,
                        ctrl: ctrl_flag && self.has_ctrl(held.window),
                        shift: false,
                    });
                }
                if !ctrl_flag && let Some(held) = self.ctrl.take() {
                    synthesize.push(SyntheticFlags {
                        target_window: held.window,
                        key_code: held.key_code,
                        ctrl: false,
                        shift: shift_flag && self.has_shift(held.window),
                    });
                }
                FlagsDecision { synthesize, suppress_incoming: false }
            }
        }
    }

    /// Flushes any modifiers held on any page window (e.g. when macOS resigns active).
    pub(crate) fn flush_all(&mut self) -> Vec<SyntheticFlags> {
        self.flush_other_windows(None)
    }

    /// Flushes any modifiers currently held on `window` (called immediately before hiding a page
    /// window so Chromium delivers balanced keyups while the page is still visible and awake).
    pub(crate) fn flush_window(&mut self, window: isize) -> Vec<SyntheticFlags> {
        let mut out = Vec::new();
        if self.shift.is_some_and(|h| h.window == window) {
            let held = self.shift.take().unwrap();
            out.push(SyntheticFlags {
                target_window: window,
                key_code: held.key_code,
                ctrl: self.has_ctrl(window),
                shift: false,
            });
        }
        if self.ctrl.is_some_and(|h| h.window == window) {
            let held = self.ctrl.take().unwrap();
            out.push(SyntheticFlags {
                target_window: window,
                key_code: held.key_code,
                ctrl: false,
                shift: self.has_shift(window),
            });
        }
        out
    }

    /// Flushes any modifiers held on any page window OTHER than `keep_window` (e.g. when focus
    /// moves directly to another split pane).
    pub(crate) fn flush_other_windows(&mut self, keep_window: Option<isize>) -> Vec<SyntheticFlags> {
        let mut windows = Vec::new();
        if let Some(h) = self.shift
            && Some(h.window) != keep_window
        {
            windows.push(h.window);
        }
        if let Some(h) = self.ctrl
            && Some(h.window) != keep_window
            && !windows.contains(&h.window)
        {
            windows.push(h.window);
        }
        let mut out = Vec::new();
        for w in windows {
            out.extend(self.flush_window(w));
        }
        out
    }

    /// Drops tracking for a closing window without sending synthetic events to a dead window.
    pub(crate) fn drop_window(&mut self, window: isize) {
        if self.ctrl.is_some_and(|h| h.window == window) {
            self.ctrl = None;
        }
        if self.shift.is_some_and(|h| h.window == window) {
            self.shift = None;
        }
    }
}

/// Compact 128-bit set of macOS virtual key codes whose `KeyDown` was consumed by the switcher
/// so their matching `KeyUp` never leaks an orphan `keyup` into any Chromium page window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SwitcherKeyupGuard(u128);

impl SwitcherKeyupGuard {
    pub(crate) const fn new() -> Self {
        Self(0)
    }

    pub(crate) fn record_down(&mut self, key_code: u16) {
        if key_code < 128 {
            self.0 |= 1u128 << key_code;
        }
    }

    /// Consumes a tracked `KeyUp`. Returns `true` iff `key_code` was recorded and `target_is_page`
    /// (meaning the `KeyUp` must be dropped before reaching the page).
    pub(crate) fn take_up(&mut self, key_code: u16, target_is_page: bool) -> bool {
        if key_code >= 128 {
            return false;
        }
        let bit = 1u128 << key_code;
        if (self.0 & bit) != 0 {
            self.0 &= !bit;
            target_is_page
        } else {
            false
        }
    }
}

/// The modifiers held as a key goes down.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct KeyMods {
    pub(crate) ctrl: bool,
    pub(crate) shift: bool,
    pub(crate) cmd_or_alt: bool,
}

pub(crate) fn classify_switcher_key_down(active: bool, key_code: u16, mods: KeyMods, ctrl_tab_bound: bool) -> SwitcherKeyAction {
    let KeyMods { ctrl, shift, cmd_or_alt } = mods;
    if cmd_or_alt {
        return SwitcherKeyAction::Pass;
    }
    if active {
        return match key_code {
            MAC_VK_ESCAPE => SwitcherKeyAction::Cancel,
            MAC_VK_RETURN => SwitcherKeyAction::Commit,
            MAC_VK_LEFT | MAC_VK_UP => SwitcherKeyAction::Step { reverse: true },
            MAC_VK_RIGHT | MAC_VK_DOWN => SwitcherKeyAction::Step { reverse: false },
            MAC_VK_TAB => SwitcherKeyAction::Step { reverse: shift },
            _ => SwitcherKeyAction::Pass,
        };
    }
    if key_code == MAC_VK_TAB && ctrl && ctrl_tab_bound {
        return SwitcherKeyAction::StartAndStep { reverse: shift };
    }
    SwitcherKeyAction::Pass
}

/// Whether ⌘ alone is down, told once per change: the app numbers its tabs while it is.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandHold(bool);

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl CommandHold {
    pub(crate) const NONE: CommandHold = CommandHold(false);

    /// The modifiers down now. Leaving the app counts as none: it hears of no release after that.
    pub(crate) fn flags(&mut self, cmd: bool, others: bool) -> Option<bool> {
        let now = cmd && !others;
        (std::mem::replace(&mut self.0, now) != now).then_some(now)
    }
}

#[cfg(test)]
mod command_hold_tests {
    use super::*;

    #[test]
    fn command_alone_is_told_once() {
        let mut h = CommandHold::default();
        assert_eq!(h.flags(false, true), None, "other modifiers alone say nothing");
        assert_eq!(h.flags(true, false), Some(true));
        assert_eq!(h.flags(true, false), None, "the other ⌘ key");
        assert_eq!(h.flags(true, true), Some(false), "⇧ joins it");
        assert_eq!(h.flags(false, false), None);
    }

    #[test]
    fn switcher_key_down_classification_intercepts_before_cef_suppresses_keyup() {
        let none = KeyMods::default();
        let ctrl = KeyMods { ctrl: true, ..none };
        let ctrl_shift = KeyMods { shift: true, ..ctrl };
        let ctrl_cmd = KeyMods { cmd_or_alt: true, ..ctrl };
        assert_eq!(classify_switcher_key_down(false, MAC_VK_TAB, ctrl, true), SwitcherKeyAction::StartAndStep { reverse: false });
        assert_eq!(classify_switcher_key_down(false, MAC_VK_TAB, ctrl_shift, true), SwitcherKeyAction::StartAndStep { reverse: true });
        assert_eq!(classify_switcher_key_down(false, MAC_VK_TAB, ctrl, false), SwitcherKeyAction::Pass);
        assert_eq!(classify_switcher_key_down(false, MAC_VK_TAB, none, true), SwitcherKeyAction::Pass);
        assert_eq!(classify_switcher_key_down(true, MAC_VK_TAB, ctrl_shift, false), SwitcherKeyAction::Step { reverse: true });
        assert_eq!(classify_switcher_key_down(true, MAC_VK_ESCAPE, ctrl, false), SwitcherKeyAction::Cancel);
        assert_eq!(classify_switcher_key_down(true, MAC_VK_RETURN, ctrl, false), SwitcherKeyAction::Commit);
        assert_eq!(classify_switcher_key_down(true, MAC_VK_LEFT, ctrl, false), SwitcherKeyAction::Step { reverse: true });
        assert_eq!(classify_switcher_key_down(true, MAC_VK_RIGHT, ctrl, false), SwitcherKeyAction::Step { reverse: false });
        assert_eq!(classify_switcher_key_down(true, MAC_VK_TAB, ctrl_cmd, true), SwitcherKeyAction::Pass);
    }

    #[test]
    fn modifier_ledger_balances_ctrl_and_shift_across_all_switcher_and_focus_sequences() {
        const P1: isize = 101;
        const P2: isize = 102;
        const OVERLAY: isize = 200;

        // T5: Ctrl+Shift+Tab on P1, release Ctrl BEFORE Shift, switch to P2, then release Shift.
        let mut m = ModifierLedger::default();
        assert_eq!(m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false), FlagsDecision { synthesize: vec![], suppress_incoming: false });
        assert_eq!(m.on_flags_changed(P1, true, MAC_VK_SHIFT, true, true), FlagsDecision { synthesize: vec![], suppress_incoming: false });
        assert_eq!(m.on_flags_changed(P1, true, MAC_VK_CONTROL, false, true), FlagsDecision { synthesize: vec![], suppress_incoming: false });
        assert_eq!(m.flush_window(P1), vec![SyntheticFlags { target_window: P1, key_code: MAC_VK_SHIFT, ctrl: false, shift: false }]);
        assert_eq!(m.on_flags_changed(P2, true, MAC_VK_SHIFT, false, false), FlagsDecision { synthesize: vec![], suppress_incoming: true });
        assert_eq!(m, ModifierLedger::default());

        // Split view variant: P1 not hidden when Shift releases on P2.
        let mut m = ModifierLedger::default();
        m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false);
        m.on_flags_changed(P1, true, MAC_VK_SHIFT, true, true);
        m.on_flags_changed(P1, true, MAC_VK_CONTROL, false, true);
        assert_eq!(
            m.on_flags_changed(P2, true, MAC_VK_SHIFT, false, false),
            FlagsDecision {
                synthesize: vec![SyntheticFlags { target_window: P1, key_code: MAC_VK_SHIFT, ctrl: false, shift: false }],
                suppress_incoming: true,
            }
        );

        // T6: Ctrl on P2 -> Shift on overlay -> Ctrl released on overlay -> Shift released on P2.
        let mut m = ModifierLedger::default();
        m.on_flags_changed(P2, true, MAC_VK_CONTROL, true, false);
        m.on_flags_changed(OVERLAY, false, MAC_VK_SHIFT, true, true);
        assert_eq!(
            m.on_flags_changed(OVERLAY, false, MAC_VK_CONTROL, false, true),
            FlagsDecision {
                synthesize: vec![SyntheticFlags { target_window: P2, key_code: MAC_VK_CONTROL, ctrl: false, shift: false }],
                suppress_incoming: false,
            }
        );
        assert_eq!(m.on_flags_changed(P2, true, MAC_VK_SHIFT, false, false), FlagsDecision { synthesize: vec![], suppress_incoming: true });

        // T7 & Cancel & KeyUp guard & T14 resign-active + stale reconciliation.
        let mut m = ModifierLedger::default();
        m.on_flags_changed(P2, true, MAC_VK_CONTROL, true, false);
        assert_eq!(m.flush_window(P2), vec![SyntheticFlags { target_window: P2, key_code: MAC_VK_CONTROL, ctrl: false, shift: false }]);
        assert_eq!(m.on_flags_changed(P1, true, MAC_VK_CONTROL, false, false), FlagsDecision { synthesize: vec![], suppress_incoming: true });

        let mut guard = SwitcherKeyupGuard::default();
        guard.record_down(MAC_VK_TAB);
        guard.record_down(MAC_VK_RETURN);
        assert!(guard.take_up(MAC_VK_TAB, true));
        assert!(guard.take_up(MAC_VK_RETURN, true));
        assert!(!guard.take_up(MAC_VK_TAB, true));

        let mut m = ModifierLedger::default();
        m.on_flags_changed(P1, true, MAC_VK_CONTROL, true, false);
        assert_eq!(m.flush_all(), vec![SyntheticFlags { target_window: P1, key_code: MAC_VK_CONTROL, ctrl: false, shift: false }]);
        assert_eq!(m, ModifierLedger::default());

        // Never-invent-flags property.
        for &(ctrl_owner, shift_owner) in &[(None, None), (Some(P1), None), (None, Some(P1)), (Some(P1), Some(P1)), (Some(P1), Some(P2))] {
            for &(target, is_page) in &[(P1, true), (P2, true), (OVERLAY, false)] {
                for &vk in &[MAC_VK_CONTROL, MAC_VK_RIGHT_CONTROL, MAC_VK_SHIFT, MAC_VK_RIGHT_SHIFT, 55] {
                    for &cf in &[false, true] {
                        for &sf in &[false, true] {
                            let mut ledger = ModifierLedger {
                                ctrl: ctrl_owner.map(|window| HeldMod { window, key_code: MAC_VK_CONTROL }),
                                shift: shift_owner.map(|window| HeldMod { window, key_code: MAC_VK_SHIFT }),
                            };
                            let dec = ledger.on_flags_changed(target, is_page, vk, cf, sf);
                            for syn in &dec.synthesize {
                                if !cf {
                                    assert!(!syn.ctrl, "must never invent ctrl=true: {syn:?}");
                                }
                                if !sf {
                                    assert!(!syn.shift, "must never invent shift=true: {syn:?}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
