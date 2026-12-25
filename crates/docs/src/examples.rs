//! The examples. Each is drawn on the page as the live component, and its body is the code shown
//! beside it, so the two cannot disagree. Its doc comment is the text on the page: a heading, then
//! what to know. A page shows the ones its prefix starts (`pages.rs`); `do_…` and `dont_…` are the
//! pairs in "When to use it".

use lointain_ui::button::{Button, IconButton};
use lointain_ui::inputs::{Segmented, Switch};
use lointain_ui::{Look, icons};
use rune::{El, Tx, col, row, text};

use crate::Docs as State;

pub struct Example {
    pub name: &'static str,
    /// Its doc comment, a line each.
    doc: &'static [&'static str],
    pub draw: fn(&Look, &State) -> El,
}

impl Example {
    pub fn title(&self) -> &'static str {
        self.doc[0].trim()
    }

    pub fn about(&self) -> String {
        self.doc[1..].iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ")
    }
}

pub fn named(name: &str) -> &'static Example {
    ALL.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("no example {name}"))
}

// What the examples' buttons do here: nothing.
fn save(_: &mut State, _: &mut Tx) {}
fn cancel(_: &mut State, _: &mut Tx) {}
fn delete(_: &mut State, _: &mut Tx) {}
fn open(_: &mut State, _: &mut Tx) {}

macro_rules! examples {
    ($($(#[doc = $doc:literal])+ fn $name:ident($l:ident, $s:pat) $body:block)*) => {
        $($(#[doc = $doc])+ fn $name($l: &Look, $s: &State) -> El $body)*
        pub const ALL: &[Example] = &[$(Example { name: stringify!($name), doc: &[$($doc),+], draw: $name }),*];
    };
}

// ---- Button -------------------------------------------------------------------------------------

examples! {
    /// Button
    fn plain_button(l, _) {
        Button::new(l, "Save").primary().press(save)
    }

    /// Icon button
    fn plain_icon_button(l, _) {
        IconButton::new(l, &icons::RELOAD, "Reload").press(open)
    }

    /// Switch
    fn plain_switch(l, s) {
        Switch::new(l, "Swipe between Spaces").on(s.swipe).press(|s: &mut State, _| s.swipe = !s.swipe)
    }

    /// Segmented control
    fn plain_segmented(l, s) {
        Segmented::new(l, "sides")
            .options([("left", "Left"), ("right", "Right")])
            .current(s.side)
            .pick(|s: &mut State, side, _| s.side = side)
    }

    /// Primary
    /// What the person most likely came to do. Use one in a dialog or card.
    fn button_primary(l, _) {
        Button::new(l, "Save").primary().press(save)
    }

    /// Secondary
    /// Any other action. This is the default.
    fn button_secondary(l, _) {
        Button::new(l, "Cancel").press(cancel)
    }

    /// Quiet
    /// An action that should stay out of the way. It has no fill until you point at it.
    fn button_quiet(l, _) {
        Button::new(l, "Skip setup").quiet().press(open)
    }

    /// Size
    /// Medium is the default. Use small in rows and toolbars, and large for the main step of a
    /// page of its own, such as the welcome.
    fn button_size(l, _) {
        row().gap(8.0).center_y()
            .child(Button::new(l, "Small").small().press(save))
            .child(Button::new(l, "Medium").press(save))
            .child(Button::new(l, "Large").large().press(save))
    }

    /// Destructive
    /// Red is for actions that destroy something. Use solid red for the last step, and the softer
    /// ones for what leads there.
    fn button_destructive(l, _) {
        row().gap(8.0)
            .child(Button::new(l, "Delete permanently").primary().danger().press(delete))
            .child(Button::new(l, "Reset…").danger().press(delete))
            .child(Button::new(l, "Remove").quiet().danger().press(delete))
    }

    /// With an icon
    /// Put it before the words to show what the button does, or after them to show where it leads.
    fn button_icon(l, _) {
        row().gap(8.0)
            .child(Button::new(l, "Reload").icon(&icons::RELOAD).press(open))
            .child(Button::new(l, "Site access").trailing_icon(&icons::CHEVRON_RIGHT).press(open))
    }

    /// With a shortcut
    /// Shows the keys that do the same thing. The second one is selected with the arrow keys.
    fn button_shortcut(l, _) {
        row().gap(8.0)
            .child(Button::new(l, "Copy link").icon(&icons::COPY).keys("⇧⌘C").press(open))
            .child(Button::new(l, "Split").icon(&icons::SPLIT).keys("⌥⌘T").selected(true).press(open))
    }

    /// Disabled
    /// It can't be pressed or focused.
    fn button_disabled(l, _) {
        row().gap(8.0)
            .child(Button::new(l, "Save").primary().disabled(true).press(save))
            .child(Button::new(l, "Cancel").disabled(true).press(cancel))
    }

    /// One primary
    fn do_one_primary(l, _) {
        row().gap(8.0)
            .child(Button::new(l, "Cancel").press(cancel))
            .child(Button::new(l, "Let go").primary().press(save))
    }

    /// Two primaries
    fn dont_two_primaries(l, _) {
        row().gap(8.0)
            .child(Button::new(l, "Cancel").primary().press(cancel))
            .child(Button::new(l, "Let go").primary().press(save))
    }

    /// Says what happens
    fn do_say_what_happens(l, _) {
        row().gap(8.0)
            .child(Button::new(l, "Cancel").press(cancel))
            .child(Button::new(l, "Clear history").primary().danger().press(delete))
    }

    /// Says yes
    fn dont_say_ok(l, _) {
        row().gap(8.0)
            .child(Button::new(l, "No").press(cancel))
            .child(Button::new(l, "Yes").primary().press(delete))
    }

    /// Quiet
    /// The default. It has no fill until you point at it.
    fn icon_button_quiet(l, _) {
        row().gap(4.0)
            .child(IconButton::new(l, &icons::BACK, "Back").press(open))
            .child(IconButton::new(l, &icons::RELOAD, "Reload").press(open))
            .child(IconButton::new(l, &icons::SETTINGS, "Settings").press(open))
    }

    /// Size
    /// Small is for inside a field, a chip or a row being renamed.
    fn icon_button_size(l, _) {
        row().gap(8.0).center_y()
            .child(IconButton::new(l, &icons::CHECK, "Save name").small().secondary().press(save))
            .child(IconButton::new(l, &icons::CHECK, "Save name").secondary().press(save))
    }

    /// State
    /// At rest, open and disabled. Open is for a button whose panel is showing.
    fn icon_button_state(l, _) {
        row().gap(8.0)
            .child(IconButton::new(l, &icons::SEARCH, "Find in page").press(open))
            .child(IconButton::new(l, &icons::SEARCH, "Find in page").open(true).press(open))
            .child(IconButton::new(l, &icons::SEARCH, "Find in page").disabled(true).press(open))
    }

    /// On and off
    /// It changes at once, and stays where it was put.
    fn switch_state(l, s) {
        row().gap(16.0)
            .child(Switch::new(l, "Swipe between Spaces").on(s.swipe).press(|s: &mut State, _| s.swipe = !s.swipe))
            .child(Switch::new(l, "Open PDFs in Lointain").on(s.pdfs).press(|s: &mut State, _| s.pdfs = !s.pdfs))
    }

    /// With its words
    /// The switch goes at the end of the row, after the words that say what is on.
    fn switch_row(l, s) {
        row().w_full().max_w(420.0).gap(16.0).center_y()
            .child(text("Swipe between Spaces").font(l.font(13.5, 500.0)).color(l.ink).grow(1.0))
            .child(Switch::new(l, "Swipe between Spaces").on(s.swipe).press(|s: &mut State, _| s.swipe = !s.swipe))
    }

    /// Disabled
    /// Use it when something else decides the setting, and say what beside it.
    fn switch_disabled(l, _) {
        row().gap(16.0)
            .child(Switch::new(l, "Off").disabled(true).press(save))
            .child(Switch::new(l, "On").on(true).disabled(true).press(save))
    }

    /// Named for what is on
    fn do_name_what_is_on(l, s) {
        row().gap(16.0).center_y()
            .child(text("Show downloads in the sidebar").font(l.font(13.5, 500.0)).color(l.ink))
            .child(Switch::new(l, "Show downloads in the sidebar").on(s.pdfs).press(|s: &mut State, _| s.pdfs = !s.pdfs))
    }

    /// Named for what is off
    fn dont_name_a_negative(l, s) {
        row().gap(16.0).center_y()
            .child(text("Don’t hide downloads").font(l.font(13.5, 500.0)).color(l.ink))
            .child(Switch::new(l, "Don't hide downloads").on(s.pdfs).press(|s: &mut State, _| s.pdfs = !s.pdfs))
    }

    /// Picking one
    /// Give each option a value for the code and a word to show.
    fn segmented_pick(l, s) {
        Segmented::new(l, "side")
            .options([("left", "Left"), ("right", "Right")])
            .current(s.side)
            .pick(|s: &mut State, side, _| s.side = side)
    }

    /// Stretched
    /// Fills the width of a narrow column.
    fn segmented_stretch(l, s) {
        col().w_full().max_w(260.0).child(
            Segmented::new(l, "glass")
                .options([("none", "None"), ("low", "Low"), ("medium", "Medium"), ("high", "High")])
                .current(s.glass)
                .stretch(true)
                .pick(|s: &mut State, glass, _| s.glass = glass),
        )
    }

    /// Disabled
    /// No option looks picked while it is disabled.
    fn segmented_disabled(l, s) {
        Segmented::new(l, "side-off")
            .options([("left", "Left"), ("right", "Right")])
            .current(s.side)
            .disabled(true)
            .pick(|s: &mut State, side, _| s.side = side)
    }

    /// A few short options
    fn do_a_few_short_options(l, s) {
        Segmented::new(l, "keep")
            .options([("7", "7 days"), ("30", "30 days"), ("0", "Always")])
            .current(s.keep)
            .pick(|s: &mut State, keep, _| s.keep = keep)
    }

    /// On and off as options
    fn dont_say_on_and_off(l, s) {
        Segmented::new(l, "swipe")
            .options([("on", "On"), ("off", "Off")])
            .current(if s.swipe { "on" } else { "off" })
            .pick(|s: &mut State, v, _| s.swipe = v == "on")
    }
}
