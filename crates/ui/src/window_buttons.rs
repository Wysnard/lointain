//! The window's own three buttons, drawn by the app where macOS shows none: in full screen. They
//! copy macOS's, in place, size and colour, so a hand that knows them finds them.

use rune::{Color, El, Icon, Tx, col, icon, row};

use crate::{Look, color};

/// Where macOS has them in Lointain's window: the first one's corner, from the window's.
pub const AT: (f32, f32) = (16.0, 13.0);

// macOS's own colours, not the theme's: they mean close and full screen in every app.
const RED: &str = "#FF5F57";
const GREEN: &str = "#28C840";

static CLOSE: Icon = Icon::svg(
    "window-close",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"><path d="M4.4 4.4l5.2 5.2M9.6 4.4l-5.2 5.2"/></svg>"##,
);
/// Two corners that point at each other: back to a window.
static LEAVE: Icon = Icon::svg(
    "window-leave-full-screen",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14" fill="currentColor"><path d="M6.5 6.5H2.9L6.5 2.9zM7.5 7.5h3.6L7.5 11.1z"/></svg>"##,
);

/// Close, minimize and full screen for a window that is in full screen. Minimize is grey: macOS
/// has none there.
pub struct WindowButtons<'a, S: 'static> {
    l: &'a Look,
    small: bool,
    close: fn(&mut S, &mut Tx),
    leave: fn(&mut S, &mut Tx),
}

impl<'a, S: 'static> WindowButtons<'a, S> {
    /// The three buttons: `close` closes the window, `leave` takes it out of full screen.
    pub fn new(l: &'a Look, close: fn(&mut S, &mut Tx), leave: fn(&mut S, &mut Tx)) -> Self {
        WindowButtons { l, small: false, close, leave }
    }

    /// The size they had before macOS 26.
    pub fn small(mut self, small: bool) -> Self {
        self.small = small;
        self
    }

    /// The buttons. The caller places them, at `AT` in a window.
    pub fn view(self) -> El {
        let l = self.l;
        let (side, gap) = if self.small { (12.0, 8.0) } else { (14.0, 9.0) };
        let button = |key: &'static str, name: &'static str| {
            col().key(key).size(side, side).center().radius(side / 2.0).shrink_by(0.0).role("button").label(name).focusable(false)
        };
        // Pointing at one shows the sign of both, as macOS does.
        let lit = |key, name, fill: &str, glyph: &'static Icon, press: fn(&mut S, &mut Tx)| {
            button(key, name)
                .fill(color(fill))
                .press_brightness(0.8)
                .on_press(press)
                .child(icon(glyph, side).color(Color::BLACK.alpha(0.55)).group_opacity(0.0, 1.0))
        };
        row()
            .gap(gap)
            // Anywhere over the three, the grey one and the gaps too.
            .hit()
            .hover_group_pointer()
            .child(lit("window-close", "Close window", RED, &CLOSE, self.close))
            .child(button("window-minimize", "Minimize window").disabled(true).fill(l.wash(if l.dark { 0.22 } else { 0.16 })))
            .child(lit("window-leave-full-screen", "Exit full screen", GREEN, &LEAVE, self.leave))
    }
}
