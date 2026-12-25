//! The examples. Each is drawn on the page as the live component, and its body is the code shown
//! beside it, so the two cannot disagree. Its doc comment is the text on the page: a heading, then
//! what to know. Names starting `do_` and `dont_` are the pairs in "When to use it".

use lointain_ui::button::{Button, IconButton};
use lointain_ui::{Look, icons};
use rune::{El, Tx, row};

use crate::Docs;

pub struct Example {
    pub name: &'static str,
    /// Its doc comment, a line each.
    doc: &'static [&'static str],
    pub draw: fn(&Look) -> El,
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
fn save(_: &mut Docs, _: &mut Tx) {}
fn cancel(_: &mut Docs, _: &mut Tx) {}
fn delete(_: &mut Docs, _: &mut Tx) {}
fn open(_: &mut Docs, _: &mut Tx) {}

macro_rules! examples {
    ($($(#[doc = $doc:literal])+ fn $name:ident($l:ident) $body:block)*) => {
        $($(#[doc = $doc])+ fn $name($l: &Look) -> El $body)*
        pub const ALL: &[Example] = &[$(Example { name: stringify!($name), doc: &[$($doc),+], draw: $name }),*];
    };
}

// ---- Button -------------------------------------------------------------------------------------

examples! {
    /// Strength
    /// How much the button asks to be pressed. Secondary is the default.
    fn button_strength(l) {
        row().gap(8.0)
            .child(Button::new(l, "Primary").primary().press(save))
            .child(Button::new(l, "Secondary").press(save))
            .child(Button::new(l, "Quiet").quiet().press(save))
    }

    /// Size
    /// Medium is the default, for dialogs, cards and pages. Small goes in rows, toolbars and small
    /// popovers. Large is for the welcome's one step forward or back.
    fn button_size(l) {
        row().gap(8.0).center_y()
            .child(Button::new(l, "Small").small().press(save))
            .child(Button::new(l, "Medium").press(save))
            .child(Button::new(l, "Large").large().press(save))
    }

    /// Destructive
    /// Solid red is the last step, where pressing it destroys something. The softer reds lead there.
    fn button_destructive(l) {
        row().gap(8.0)
            .child(Button::new(l, "Delete permanently").primary().danger().press(delete))
            .child(Button::new(l, "Reset…").danger().press(delete))
            .child(Button::new(l, "Remove").quiet().danger().press(delete))
    }

    /// With an icon
    /// Before the words for what it does, after them for where it leads.
    fn button_icon(l) {
        row().gap(8.0)
            .child(Button::new(l, "Reload").icon(&icons::RELOAD).press(open))
            .child(Button::new(l, "Site access").trailing_icon(&icons::CHEVRON_RIGHT).press(open))
    }

    /// With a shortcut
    /// The keys that do the same. Selected is for a button in a list that the arrow keys move along.
    fn button_shortcut(l) {
        row().gap(8.0)
            .child(Button::new(l, "Copy link").icon(&icons::COPY).keys("⇧⌘C").press(open))
            .child(Button::new(l, "Split").icon(&icons::SPLIT).keys("⌥⌘T").selected(true).press(open))
    }

    /// Disabled
    /// Faded, and out of reach of the pointer and the keyboard.
    fn button_disabled(l) {
        row().gap(8.0)
            .child(Button::new(l, "Save").primary().disabled(true).press(save))
            .child(Button::new(l, "Cancel").disabled(true).press(cancel))
    }

    /// One primary
    fn do_one_primary(l) {
        row().gap(8.0)
            .child(Button::new(l, "Cancel").press(cancel))
            .child(Button::new(l, "Let go").primary().press(save))
    }

    /// Two primaries
    fn dont_two_primaries(l) {
        row().gap(8.0)
            .child(Button::new(l, "Cancel").primary().press(cancel))
            .child(Button::new(l, "Let go").primary().press(save))
    }

    /// Says what happens
    fn do_say_what_happens(l) {
        row().gap(8.0)
            .child(Button::new(l, "Cancel").press(cancel))
            .child(Button::new(l, "Clear history").primary().danger().press(delete))
    }

    /// Says yes
    fn dont_say_ok(l) {
        row().gap(8.0)
            .child(Button::new(l, "No").press(cancel))
            .child(Button::new(l, "Yes").primary().press(delete))
    }

    /// Quiet
    /// The default: nothing behind the icon until it is pointed at.
    fn icon_button_quiet(l) {
        row().gap(4.0)
            .child(IconButton::new(l, &icons::BACK, "Back").press(open))
            .child(IconButton::new(l, &icons::RELOAD, "Reload").press(open))
            .child(IconButton::new(l, &icons::SETTINGS, "Settings").press(open))
    }

    /// Size
    /// Small is for inside a field, a chip or a row being renamed.
    fn icon_button_size(l) {
        row().gap(8.0).center_y()
            .child(IconButton::new(l, &icons::CHECK, "Save name").small().secondary().press(save))
            .child(IconButton::new(l, &icons::CHECK, "Save name").secondary().press(save))
    }

    /// State
    /// At rest, with what it opens open, and disabled.
    fn icon_button_state(l) {
        row().gap(8.0)
            .child(IconButton::new(l, &icons::SEARCH, "Find in page").press(open))
            .child(IconButton::new(l, &icons::SEARCH, "Find in page").open(true).press(open))
            .child(IconButton::new(l, &icons::SEARCH, "Find in page").disabled(true).press(open))
    }
}
