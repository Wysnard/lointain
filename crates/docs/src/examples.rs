//! The examples. Each is drawn on the page as the live component, and its body is the code shown
//! beside it, so the two cannot disagree. Its doc comment is the text on the page: a heading, then
//! what to know. A page shows the ones its prefix starts (`pages.rs`); `do_…` and `dont_…` are the
//! pairs in "When to use it".

use lointain_core::agent_pill::Phase;
use lointain_ui::agent_pill::{self, AgentCard, AgentPill};
use lointain_ui::behaviour::{Hit, Item, List, ListKeys, MENUS, Popup, is_chord};
use lointain_ui::bar::{BarParts, CommandBar, ScopeLead};
use lointain_ui::button::{Button, IconButton};
use lointain_ui::card::{self, Card, ControlRow, EmptyState};
use lointain_ui::code::{CodeBlock, Lang};
use lointain_ui::color_picker::{ColorPicker, Swatch};
use lointain_ui::dropdown::{Choice, Dropdown};
use lointain_ui::dialog::Dialog;
use lointain_ui::field::{Field, TextArea};
use lointain_ui::folder_row::{self, FolderRow, PEEK_ICON};
use lointain_ui::horizontal_list::{Fit, HorizontalList};
use lointain_ui::inputs::{Checkbox, Segmented, Switch};
use lointain_ui::labels::{Badge, Dot, Message};
use lointain_ui::menu::{self, Menu, MenuItem};
use lointain_ui::notice::Notice;
use lointain_ui::pin_tile::PinTile;
use lointain_ui::popover::Popover;
use lointain_ui::result_row::ResultRow;
use lointain_ui::sidebar::{self, Sidebar};
use lointain_ui::space_dot::SpaceDot;
use lointain_ui::tab_row::{self, TabRow};
use lointain_ui::window_buttons::WindowButtons;
use lointain_ui::wizard::{self, Move, Wizard};
use lointain_ui::{Edges, Look, bar, color, icons};
use rune::{El, Key, KeyEvent, TextEdit, Tx, col, el, icon, row, spacer, text};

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

    /// Window buttons
    fn plain_window_buttons(l, _) {
        WindowButtons::new(l, open, open).view()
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

    /// Dropdown
    fn plain_dropdown(l, s) {
        Dropdown::new(l, "plain-space", "Space")
            .options([("personal", "Personal"), ("work", "Work"), ("trips", "Italy trip")])
            .current(&s.space)
            .open(&s.menu)
            .pick(|s: &mut State| &mut s.menu, |s: &mut State, space, _| s.space = space.into())
    }

    /// Text field
    fn plain_field(l, s) {
        Field::new(l, "plain-name", "Space name", &s.first)
            .placeholder("Italy trip")
            .edit(|s: &mut State| &mut s.first)
            .w(240.0)
    }

    /// Text area
    fn plain_text_area(l, s) {
        TextArea::new(l, "plain-note", "Your words", &s.note)
            .placeholder("What happened?")
            .edit(|s: &mut State| &mut s.note)
            .w(300.0)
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

    /// Size
    /// Small is what macOS had before version 26.
    fn window_buttons_size(l, _) {
        row().gap(32.0).center_y()
            .child(WindowButtons::new(l, open, open).view())
            .child(WindowButtons::new(l, open, open).small(true).view())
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
            .child(text("Swipe between Spaces").font(l.fixed(13.5, 500.0)).color(l.foreground).grow(1.0))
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
            .child(text("Show downloads in the sidebar").font(l.fixed(13.5, 500.0)).color(l.foreground))
            .child(Switch::new(l, "Show downloads in the sidebar").on(s.pdfs).press(|s: &mut State, _| s.pdfs = !s.pdfs))
    }

    /// Named for what is off
    fn dont_name_a_negative(l, s) {
        row().gap(16.0).center_y()
            .child(text("Don’t hide downloads").font(l.fixed(13.5, 500.0)).color(l.foreground))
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

    /// With icons
    /// For options whose icons everyone knows, where there is little room. Each still has its word, which
    /// shows when it is pointed at.
    fn segmented_icons(l, s) {
        Segmented::new(l, "mode")
            .options([("light", "Light"), ("dark", "Dark"), ("system", "System")])
            .icons([&icons::SUN, &icons::MOON, &icons::MONITOR])
            .current(s.light)
            .pick(|s: &mut State, mode, _| s.light = mode)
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

    /// Dots and notes
    /// A `Choice` can carry a dot of colour, and a quiet word at the end of its row.
    fn dropdown_choices(l, s) {
        Dropdown::new(l, "browser", "Import from")
            .options([
                Choice::new("safari", "Safari").dot(color("#0A84FF")).note("Ready"),
                Choice::new("chrome", "Chrome").dot(color("#34A853")).note("Ready"),
                Choice::new("firefox", "Firefox").dot(color("#FF7139")).note("Not found"),
            ])
            .current(&s.browser)
            .open(&s.menu)
            .pick(|s: &mut State| &mut s.menu, |s: &mut State, browser, _| s.browser = browser.into())
    }

    /// Nothing picked
    /// Until something is picked, it says what to choose.
    fn dropdown_placeholder(l, s) {
        Dropdown::new(l, "none", "Space")
            .options([("personal", "Personal"), ("work", "Work")])
            .placeholder("Choose a Space")
            .open(&s.menu)
            .pick(|s: &mut State| &mut s.menu, |_: &mut State, _, _| {})
    }

    /// Size
    /// The same sizes as a button, so the two line up in a row.
    fn dropdown_size(l, s) {
        row().gap(8.0).center_y()
            .child(Dropdown::new(l, "small", "Space").options([("work", "Work")]).current("work").small().open(&s.menu)
                .pick(|s: &mut State| &mut s.menu, |_: &mut State, _, _| {}))
            .child(Dropdown::new(l, "medium", "Space").options([("work", "Work")]).current("work").open(&s.menu)
                .pick(|s: &mut State| &mut s.menu, |_: &mut State, _, _| {}))
            .child(Button::new(l, "Import").primary().press(save))
    }

    /// Disabled
    /// It can't be opened or focused.
    fn dropdown_disabled(l, s) {
        Dropdown::new(l, "off", "Space")
            .options([("work", "Work")])
            .current("work")
            .disabled(true)
            .open(&s.menu)
            .pick(|s: &mut State| &mut s.menu, |_: &mut State, _, _| {})
    }

    /// A list that grows
    fn do_a_list_that_grows(l, s) {
        Dropdown::new(l, "space", "Space")
            .options([("personal", "Personal"), ("work", "Work"), ("home", "Home"), ("reading", "Reading"), ("trips", "Italy trip")])
            .current(&s.space)
            .open(&s.menu)
            .pick(|s: &mut State| &mut s.menu, |s: &mut State, space, _| s.space = space.into())
    }

    /// Two options hidden
    fn dont_hide_two_options(l, s) {
        Dropdown::new(l, "side", "Sidebar")
            .options([("left", "Left"), ("right", "Right")])
            .current(s.side)
            .open(&s.menu)
            .pick(|s: &mut State| &mut s.menu, |s: &mut State, side, _| s.side = if side == "left" { "left" } else { "right" })
    }

    /// With a button
    /// Return does the same as the button beside it. The two have the same height.
    fn field_button(l, s) {
        row().gap(8.0).center_y()
            .child(Field::new(l, "name", "Space name", &s.name)
                .placeholder("Italy trip")
                .on_enter(save)
                .edit(|s: &mut State| &mut s.name)
                .w(220.0))
            .child(Button::new(l, "Add").press(save))
    }

    /// Search
    /// An icon says what the field is for. A small icon button after the text clears it.
    fn field_search(l, s) {
        let field = Field::new(l, "find", "Search history", &s.find)
            .placeholder("Search history")
            .icon(&icons::SEARCH)
            .edit(|s: &mut State| &mut s.find)
            .w(260.0);
        if s.find.text.is_empty() {
            return field;
        }
        field.child(IconButton::new(l, &icons::CLOSE, "Clear search").small().press(|s: &mut State, _| s.find = TextEdit::new("")))
    }

    /// Something is wrong
    /// The outline turns red. Always say what is wrong in words too.
    fn field_error(l, s) {
        col().gap(6.0)
            .child(Field::new(l, "hex", "Colour", &s.hex).mono(true).error(s.hex.text.len() != 7).edit(|s: &mut State| &mut s.hex).w(160.0))
            .child(text("Use six letters or digits, like #A1B2C3").font(l.fixed(12.0, 450.0)).color(l.muted_foreground))
    }

    /// Size
    /// Medium is the default. Use small in toolbars.
    fn field_size(l, s) {
        row().gap(8.0).center_y()
            .child(Field::new(l, "name-small", "Name", &s.city).placeholder("Small").small().edit(|s: &mut State| &mut s.city).w(150.0))
            .child(Field::new(l, "name-medium", "Name", &s.street).placeholder("Medium").edit(|s: &mut State| &mut s.street).w(150.0))
    }

    /// Disabled
    /// It can't be typed in or focused.
    fn field_disabled(l, s) {
        Field::new(l, "name-off", "Space name", &s.fixed)
            .placeholder("Italy trip")
            .disabled(true)
            .edit(|s: &mut State| &mut s.fixed)
            .w(240.0)
    }

    /// Starting height
    /// Three lines is the default. Give it more when people usually write a paragraph.
    fn text_area_lines(l, s) {
        TextArea::new(l, "note-tall", "Notes", &s.tall_note)
            .placeholder("Add your notes")
            .lines(5)
            .edit(|s: &mut State| &mut s.tall_note)
            .w(300.0)
    }

    /// Something is wrong
    /// The outline turns red. Always say what is wrong in words too.
    fn text_area_error(l, s) {
        col().gap(6.0)
            .child(TextArea::new(l, "note-err", "Your words", &s.bad_note).placeholder("What happened?").error(s.bad_note.text.trim().is_empty()).edit(|s: &mut State| &mut s.bad_note).w(300.0))
            .child(text("Write a few words first.").font(l.fixed(12.0, 450.0)).color(l.muted_foreground))
    }

    /// Disabled
    /// It can't be typed in or focused.
    fn text_area_disabled(l, s) {
        TextArea::new(l, "note-off", "Your words", &s.fixed_note)
            .placeholder("What happened?")
            .disabled(true)
            .edit(|s: &mut State| &mut s.fixed_note)
            .w(300.0)
    }

    /// A label that stays
    fn do_label_the_field(l, s) {
        col().gap(6.0)
            .child(text("Home page").font(l.fixed(13.0, 550.0)).color(l.foreground))
            .child(Field::new(l, "home", "Home page", &s.home).placeholder("https://example.com").edit(|s: &mut State| &mut s.home).w(220.0))
    }

    /// Only a placeholder
    fn dont_only_a_placeholder(l, s) {
        Field::new(l, "home-bare", "Home page", &s.bare).placeholder("Home page").edit(|s: &mut State| &mut s.bare).w(220.0)
    }

    /// Checkbox
    fn plain_checkbox(l, s) {
        Checkbox::new(l, "Hiking routes").on(s.pdfs).press(|s: &mut State, _| s.pdfs = !s.pdfs)
    }

    /// In a list
    /// Draw only the box with `face`, and let a press anywhere on the row tick it.
    fn checkbox_list(l, s) {
        let line = |name: &'static str, on: bool| {
            row().gap(12.0).h(34.0).center_y()
                .role("checkbox").checked(on).label(name).focusable(true).press_on_return()
                .child(Checkbox::new(l, name).on(on).face())
                .child(text(name).font(l.fixed(13.5, 500.0)).color(l.foreground))
        };
        col()
            .child(line("Hiking routes", s.swipe).on_press(|s: &mut State| s.swipe = !s.swipe))
            .child(line("Hotels", s.pdfs).on_press(|s: &mut State| s.pdfs = !s.pdfs))
    }

    /// Disabled
    /// Say beside it why it can't be changed.
    fn checkbox_disabled(l, _) {
        row().gap(16.0)
            .child(Checkbox::new(l, "Off").disabled(true).press(save))
            .child(Checkbox::new(l, "On").on(true).disabled(true).press(save))
    }

    /// Colour picker
    fn plain_color_picker(l, s) {
        ColorPicker::new(l, "tint", "Colour", &s.tint).edit(|s: &mut State| &mut s.tint)
    }

    /// Try, then apply
    /// With `apply`, the colour is only tried until the button or Return keeps it. Here the dot is
    /// what is kept.
    fn color_picker_apply(l, s) {
        row().gap(24.0).center_y().flex_wrap()
            .child(ColorPicker::new(l, "tried", "Colour", &s.tried)
                .apply("Apply", |s: &mut State, hex, _| s.kept = hex.into())
                .edit(|s: &mut State| &mut s.tried))
            .child(row().gap(8.0).center_y()
                .child(Dot::new(l, color(&s.kept)).size(12.0).view())
                .child(text("Italy trip").font(l.fixed(13.5, 500.0)).color(l.foreground)))
    }

    /// Under swatches
    /// The few good colours come first, and the last swatch opens the picker for any other. While it
    /// is open, a press on a swatch is a place to start from.
    fn color_picker_swatches(l, s) {
        let few = [("Blue", "#8FB3E6"), ("Pink", "#E7A3B1"), ("Green", "#8CCB9B"), ("Sand", "#E2C27F"), ("Lilac", "#B9A3E3")];
        let own = few.iter().all(|c| c.1 != s.any.hex());
        let all = few.iter().fold(row().role("radiogroup").label("Colour").justify_between(), |r, &(name, hex)| {
            r.child(Swatch::new(l, name, color(hex)).on(s.any.hex() == hex).press(move |s: &mut State, _| _ = s.any.set(hex)))
        });
        let any = Swatch::new(l, "Any colour", color(s.any.hex())).any(true).on(own).open(s.any_open);
        let all = col().w(230.0).gap(10.0).child(all.child(any.press(|s: &mut State, _| s.any_open = !s.any_open)));
        if s.any_open { all.child(ColorPicker::new(l, "any", "Colour", &s.any).edit(|s: &mut State| &mut s.any)) } else { all }
    }

    /// Disabled
    /// It shows its colour, and can't be changed or focused.
    fn color_picker_disabled(l, s) {
        ColorPicker::new(l, "fixed-tint", "Colour", &s.fixed_tint).disabled(true).edit(|s: &mut State| &mut s.fixed_tint)
    }

    /// Swatch
    fn plain_swatch(l, s) {
        Swatch::new(l, "Blue", color("#8FB3E6")).on(s.swipe).press(|s: &mut State, _| s.swipe = !s.swipe)
    }

    /// In a row
    /// The one picked has a ring, a shade deeper than its colour.
    fn swatch_row(l, s) {
        let few = [("Grey", "#C8C8C8"), ("Blue", "#8FB3E6"), ("Pink", "#E7A3B1"), ("Green", "#8CCB9B")];
        few.iter().enumerate().fold(row().role("radiogroup").label("Colour").gap(8.0), |r, (i, &(name, hex))| {
            r.child(Swatch::new(l, name, color(hex)).on(s.pick == i).press(move |s: &mut State, _| s.pick = i))
        })
    }

    /// Large
    /// For a page with room for it, such as Settings.
    fn swatch_large(l, s) {
        let few = [("Grey", "#C8C8C8"), ("Blue", "#8FB3E6"), ("Pink", "#E7A3B1"), ("Green", "#8CCB9B")];
        few.iter().enumerate().fold(row().role("radiogroup").label("Colour").gap(8.0), |r, (i, &(name, hex))| {
            r.child(Swatch::new(l, name, color(hex)).large(true).on(s.pick == i).press(move |s: &mut State, _| s.pick = i))
        })
    }

    /// With its name
    /// For people who asked for labels on icons, or colours that are hard to tell apart.
    fn swatch_named(l, s) {
        let few = [("Grey", "#C8C8C8"), ("Blue", "#8FB3E6"), ("Pink", "#E7A3B1"), ("Green", "#8CCB9B")];
        few.iter().enumerate().fold(row().role("radiogroup").label("Colour").gap(6.0).flex_wrap(), |r, (i, &(name, hex))| {
            r.child(Swatch::new(l, name, color(hex)).named(true).on(s.pick == i).press(move |s: &mut State, _| s.pick = i))
        })
    }

    /// Any colour
    /// At rest, with its picker open, and picked: only then does it show its colour.
    fn swatch_any(l, _) {
        row().gap(8.0)
            .child(Swatch::new(l, "Any colour", color("#F2A65A")).any(true).press(open))
            .child(Swatch::new(l, "Any colour", color("#F2A65A")).any(true).open(true).press(open))
            .child(Swatch::new(l, "Any colour", color("#F2A65A")).any(true).on(true).press(open))
    }

    /// Menu
    fn plain_menu(l, _) {
        menu::card(l, vec![
            MenuItem::new(l, "Reload").icon(&icons::RELOAD).keys("⌘R").press(open),
            MenuItem::new(l, "Copy link").icon(&icons::LINK).keys("⇧⌘C").press(open),
            menu::line(l),
            MenuItem::new(l, "Close tab").icon(&icons::CLOSE).keys("⌘W").press(open),
        ], None).label("This tab").w(230.0)
    }

    /// Groups
    /// A line parts two groups. A heading names one, when the rows alone don't say what they are.
    fn menu_groups(l, _) {
        menu::card(l, vec![
            menu::heading(l, "SORT"),
            MenuItem::new(l, "Most recent").checked(true).press(open),
            MenuItem::new(l, "Most visited").press(open),
            menu::line(l),
            menu::heading(l, "GROUP"),
            MenuItem::new(l, "By date").checked(true).press(open),
            MenuItem::new(l, "By website").press(open),
        ], None).label("Filters").w(200.0)
    }

    /// Leads on
    /// An arrow says the row opens more rows instead of doing something.
    fn menu_submenu(l, _) {
        menu::card(l, vec![
            MenuItem::new(l, "Move to Space").icon(&icons::MOVE_SPACE).submenu(true).press(open),
            MenuItem::new(l, "Split with").icon(&icons::SPLIT).submenu(true).press(open),
        ], None).label("This tab").w(210.0)
    }

    /// Destructive and disabled
    /// A destructive row turns red only when it is pointed at. A row that can't be used now stays,
    /// faded, so the others keep their places.
    fn menu_states(l, _) {
        menu::card(l, vec![
            MenuItem::new(l, "Move to Space").icon(&icons::MOVE_SPACE).disabled(true).press(open),
            MenuItem::new(l, "Remove from history").icon(&icons::TRASH).danger(true).press(delete),
        ], None).label("This page").w(220.0)
    }

    /// Right-click menu
    fn plain_right_click_menu(l, s) {
        let page = Button::new(l, "Right-click me")
            .press(|s: &mut State, _| s.tools = Some(ListKeys::default()))
            .on_secondary_press(|s: &mut State, _, _| s.tools = Some(ListKeys::default()))
            .key("tools");
        let Some(keys) = &s.tools else { return page };
        let close = |s: &mut State, _: &mut Tx| s.tools = None;
        // The same lines for the keys and for the rows.
        let list = || List::menu(["Open page", "Copy link", "Remove"].map(|words| Item { words, ..Item::default() }));
        let on_key = move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            let Some(keys) = &mut s.tools else { return false };
            // With ⌘, ⌥ or ⌃ held it is a shortcut of the window, but for Escape.
            if is_chord(ev) && ev.key != Key::Escape {
                return false;
            }
            match keys.press(ev, tx.clock(), &list()) {
                // What was picked would run here.
                Hit::Pick(_) | Hit::Close => s.tools = None,
                Hit::Nothing => return false,
                _ => {}
            }
            true
        };
        let menu = Menu::new(l, "tools-menu", "Its options", list(), keys, |s: &mut State, _| s.tools.as_mut())
            .item(|r| r.icon(&icons::GLOBE), close)
            .item(|r| r.icon(&icons::LINK), close)
            .line()
            .item(|r| r.icon(&icons::TRASH).danger(true), close)
            .view(on_key, close);
        page.portal(MENUS, Popup::under("tools").place(menu.w(200.0)))
    }

    /// The lit row
    /// The keys or the mouse are on it, whichever moved last. `Menu` lights it by itself, on the
    /// same rows a menu that hangs from a button has.
    fn right_click_menu_lit(l, _) {
        col().w(220.0).child(menu::card(l, vec![
            MenuItem::new(l, "Open page").icon(&icons::GLOBE).face(),
            MenuItem::new(l, "Copy link").icon(&icons::LINK).lit(true).face(),
        ], None))
    }

    /// Dialog
    fn plain_dialog(l, _) {
        Dialog::new(l, "plain", "Let go of Italy trip?")
            .words("Its 12 kept links stay on the shelf for 30 days.")
            .actions([
                Button::new(l, "Cancel").press(cancel),
                Button::new(l, "Let go").primary().press(save),
            ])
            .width(320.0)
            .card()
    }

    /// Over the page
    /// `over` fades the page behind it. A press on the page is the same as Cancel.
    fn dialog_over(l, _) {
        let ask = Dialog::new(l, "over", "Remove 3 pages?")
            .words("Kept links stay in their Spaces.")
            .width(260.0)
            .compact(true)
            .scope("over-scrim")
            .actions([Button::new(l, "Cancel").small().press(cancel), Button::new(l, "Remove").small().primary().danger().press(delete)]);
        row().w_full().max_w(460.0).h(240.0).radius(10.0).clip_rounded(10.0).border(1.0, l.border).child(ask.over(cancel))
    }

    /// Destructive
    /// An icon and a badge say what it is about. The tile and the answer are red.
    fn dialog_danger(l, _) {
        Dialog::new(l, "delete", "Delete Kyoto permanently?")
            .icon(&icons::TRASH)
            .danger(true)
            .tag(Badge::new(l, "Kyoto").dot(color("#E7A3B1")).large(true).view())
            .words("2 kept links and 1 tab are deleted. This can’t be undone.")
            .width(340.0)
            .actions([Button::new(l, "Cancel").press(cancel), Button::new(l, "Delete permanently").primary().danger().press(delete)])
            .card()
    }

    /// With a field
    /// Anything can stand between the title and the buttons.
    fn dialog_field(l, s) {
        Dialog::new(l, "new-space", "New Space")
            .body(Field::new(l, "dialog-name", "Space name", &s.bare).placeholder("Space name").edit(|s: &mut State| &mut s.bare).w_full())
            .width(300.0)
            .actions([Button::new(l, "Cancel").press(cancel), Button::new(l, "Create").primary().press(save)])
            .card()
    }

    /// Asks in the title
    fn do_ask_in_the_title(l, _) {
        Dialog::new(l, "good", "Clear history?")
            .words("7 pages from today are removed.")
            .compact(true)
            .width(236.0)
            .actions([Button::new(l, "Cancel").small().press(cancel), Button::new(l, "Clear").small().primary().danger().press(delete)])
            .card()
    }

    /// Asks if you are sure
    fn dont_ask_are_you_sure(l, _) {
        Dialog::new(l, "bad", "Are you sure?")
            .words("This action can’t be undone.")
            .compact(true)
            .width(236.0)
            .actions([Button::new(l, "No").small().press(cancel), Button::new(l, "Yes").small().primary().press(delete)])
            .card()
    }

    /// Notice
    fn plain_notice(l, _) {
        Notice::new(l, "Moved to Work")
            .icon(&icons::MOVE_SPACE, "Moved")
            .action("Undo", open)
            .dismiss(cancel)
            .view(None)
    }

    /// Only words
    /// With nothing to do about it, a dot takes the icon's place.
    fn notice_words(l, _) {
        Notice::new(l, "Link copied").dismiss(cancel).view(None)
    }

    /// Something went wrong
    /// A red sign, and the way to put it right.
    fn notice_error(l, _) {
        Notice::new(l, "config.toml: line 14 has a mistake").error(true).action("Open", open).dismiss(cancel).view(None)
    }

    /// Message
    fn plain_message(l, _) {
        Message::new(l, "Private visits aren’t saved.").icon(&icons::MASK).view().max_w(420.0)
    }

    /// Something is wrong
    /// Red, with a warning sign. A screen reader says it as soon as it shows.
    fn message_error(l, _) {
        Message::new(l, "The address needs {} where the words go.").error(true).view().max_w(420.0)
    }

    /// With a way out
    /// Put the buttons that settle it beside the words.
    fn message_action(l, _) {
        Message::new(l, "⌘K is already used by Search.")
            .error(true)
            .action(row().gap(6.0)
                .child(Button::new(l, "Replace").small().press(save))
                .child(Button::new(l, "Cancel").small().quiet().press(cancel)))
            .view()
            .max_w(460.0)
    }

    /// Says what to do
    fn do_say_what_to_do(l, _) {
        Message::new(l, "No bookmarks found in Safari.").action(Button::new(l, "Choose file…").small().press(open)).view()
    }

    /// Only says error
    fn dont_only_say_error(l, _) {
        Message::new(l, "Error: import failed.").error(true).view()
    }

    /// Badge
    fn plain_badge(l, _) {
        Badge::new(l, "Off in private").view()
    }

    /// Strong
    /// Tinted with the Space's colour, for the one to notice.
    fn badge_strong(l, _) {
        row().gap(8.0)
            .child(Badge::new(l, "Unpacked").view())
            .child(Badge::new(l, "Needs access").strong(true).view())
    }

    /// With a dot
    /// The dot is a Space's colour. Large stands on its own, as at the top of a dialog.
    fn badge_dot(l, _) {
        row().gap(8.0).center_y()
            .child(Badge::new(l, "Work").dot(color("#E7A3B1")).view())
            .child(Badge::new(l, "Italy trip").dot(color("#8CCB9B")).large(true).view())
    }

    /// Card
    fn plain_card(l, s) {
        Card::new(l)
            .title("Startup")
            .child(ControlRow::new(l, "Swipe between Spaces")
                .control(Switch::new(l, "Swipe between Spaces").on(s.swipe).press(|s: &mut State, _| s.swipe = !s.swipe)))
            .view()
            .max_w(420.0)
    }

    /// A list
    /// `rows` go from edge to edge, with a line between each two. They bring their own padding.
    fn card_rows(l, _) {
        let line = |(name, hue): (&str, &str)| {
            row().w_full().px(14.0).py(11.0).gap(10.0).center_y()
                .child(Dot::new(l, color(hue)).view())
                .child(text(name.to_string()).font(l.body()).color(l.foreground))
        };
        Card::new(l).rows([("Personal", "#8FB3E6"), ("Work", "#E7A3B1"), ("Italy trip", "#8CCB9B")].map(line)).view().max_w(420.0)
    }

    /// Title beside a button
    /// The `action` is about all the card holds. `stacked` puts it under the words, where there is no
    /// room beside the title.
    fn card_heading(l, _) {
        Card::new(l)
            .title("Updates")
            .action(Button::new(l, "Check for updates").press(open))
            .child(text("Checks automatically for new releases.").font(l.small()).color(l.muted_foreground).wrap())
            .view()
            .max_w(420.0)
    }

    /// A card in a card
    /// The inner one is `inset`: the page shows again inside the card.
    fn card_inset(l, _) {
        let line = |name: &str| row().w_full().px(14.0).py(10.0).child(text(name.to_string()).font(l.body()).color(l.foreground));
        Card::new(l)
            .padding(16.0)
            .gap(12.0)
            .title("Mods")
            .child(Card::new(l).inset(true).rows(["Tidy tabs", "Word count"].map(line)).view())
            .view()
            .max_w(420.0)
    }

    /// Something is wrong
    /// Red, when what it should hold could not be had. Say why, and offer another way.
    fn card_error(l, _) {
        Card::new(l)
            .error(true)
            .gap(10.0)
            .child(text("This file holds no bookmarks.").font(l.body()).color(l.foreground).wrap())
            .child(row().child(Button::new(l, "Choose another file…").press(open)))
            .view()
            .max_w(420.0)
    }

    /// One card, one subject
    fn do_one_card_one_subject(l, _) {
        let line = |name: &str| ControlRow::new(l, name).control(Button::new(l, "Change").small().press(open));
        Card::new(l).title("Downloads").padding(14.0).gap(10.0).children(card::divided(l, ["Folder", "Ask each time"].map(line))).view()
    }

    /// A card for each row
    fn dont_card_each_row(l, _) {
        let line = |name: &str| ControlRow::new(l, name).control(Button::new(l, "Change").small().press(open));
        col().w_full().gap(8.0).children(["Folder", "Ask each time"].map(|name| Card::new(l).padding(14.0).child(line(name)).view()))
    }

    /// Control row
    fn plain_control_row(l, s) {
        ControlRow::new(l, "Swipe between Spaces")
            .note("Two fingers sideways on the sidebar.")
            .control(Switch::new(l, "Swipe between Spaces").on(s.swipe).press(|s: &mut State, _| s.swipe = !s.swipe))
            .max_w(420.0)
    }

    /// Only a name
    /// Most rows need no more. The name is lighter, with no note to stand out from.
    fn control_row_name(l, s) {
        ControlRow::new(l, "Sidebar side")
            .control(Segmented::new(l, "row-side").options([("left", "Left"), ("right", "Right")]).current(s.side).pick(|s: &mut State, side, _| s.side = side))
            .max_w(420.0)
    }

    /// Stacked
    /// In a narrow window the control goes under the words. Stretch it to the full width.
    fn control_row_stacked(l, s) {
        ControlRow::new(l, "Transparency")
            .note("How much of the desktop shows through.")
            .stacked(true)
            .control(Segmented::new(l, "row-glass")
                .options([("none", "None"), ("medium", "Medium"), ("high", "High")])
                .current(s.glass)
                .stretch(true)
                .pick(|s: &mut State, glass, _| s.glass = glass))
            .max_w(280.0)
    }

    /// Divider
    fn plain_divider(l, _) {
        card::hairline(l).max_w(420.0)
    }

    /// Between rows
    /// `divided` puts one between each two, and none at the ends.
    fn divider_rows(l, _) {
        let line = |name: &str| text(name.to_string()).font(l.body()).color(l.foreground);
        col().w_full().max_w(420.0).gap(12.0).children(card::divided(l, ["Personal", "Work", "Italy trip"].map(line)))
    }

    /// Empty state
    fn plain_empty_state(l, _) {
        EmptyState::new(l, "No browsing history yet.")
            .icon(&icons::HISTORY)
            .words("Pages you visit outside private browsing appear here.")
            .view()
    }

    /// A search found nothing
    /// With the ways out: clearing the search, or looking somewhere else.
    fn empty_state_search(l, _) {
        EmptyState::new(l, "No settings match “cookies”")
            .icon(&icons::SEARCH)
            .words("Passwords, cookies and site permissions live in Chromium settings.")
            .actions([Button::new(l, "Clear search").press(open), Button::new(l, "Open Chromium settings").press(open)])
            .view()
    }

    /// Compact
    /// Smaller, for a sidebar.
    fn empty_state_compact(l, _) {
        EmptyState::new(l, "No downloads yet")
            .icon(&icons::DOWNLOAD)
            .words("Files you download appear here.")
            .compact(true)
            .view()
            .w(232.0)
    }

    /// Code block
    fn plain_code_block(l, s) {
        let code = "let tab = tabs.open(\"lointain.app\");\ntab.keep(); // for good";
        let copied = s.copied == Some("plain");
        CodeBlock::new(l, "plain", code)
            .copy(copied, |s: &mut State, ok| s.copied = ok.then_some("plain"))
            .view()
    }

    /// Title
    /// The file it is from, or what to do with it. The Copy button moves up beside it.
    fn code_block_title(l, s) {
        let code = "[tabs]\nsleep_after = 30 # minutes\nrestore = true";
        let copied = s.copied == Some("settings");
        CodeBlock::new(l, "settings", code)
            .lang(Lang::Toml)
            .title("config.toml")
            .copy(copied, |s: &mut State, ok| s.copied = ok.then_some("settings"))
            .view()
    }

    /// Language
    /// Rust is the default. Settings are TOML and commands are shell. Anything else is `Plain`, in
    /// one colour.
    fn code_block_language(l, _) {
        let block = |key, lang, code| CodeBlock::new(l, key, code).lang(lang).view();
        col().w_full().gap(12.0)
            .child(block("rust", Lang::Rust, "let wait = Some(1.5); // seconds"))
            .child(block("toml", Lang::Toml, "wait = 1.5 # seconds"))
            .child(block("shell", Lang::Shell, "open \"lointain.app\" # in a new tab"))
            .child(block("plain-words", Lang::Plain, "wait 1.5 seconds"))
    }

    /// Lit lines
    /// For the line the words are about. Lines are counted from 1.
    fn code_block_lit(l, _) {
        let code = "let tab = tabs.open(url);\ntab.keep();\ntabs.save();";
        CodeBlock::new(l, "keep", code)
            .lit(&[2])
            .view()
    }

    /// Line numbers
    /// Only when the words around it speak of a line. They are not copied, and not selected.
    fn code_block_numbers(l, _) {
        let code = "for tab in tabs.asleep() {\n    tab.wake();\n}";
        CodeBlock::new(l, "wake", code)
            .numbers(true)
            .view()
    }

    /// Folded
    /// The first lines of something long, and a button for the rest. Copy takes all of it either
    /// way.
    fn code_block_fold(l, s) {
        let code = "open();\nwait();\nread();\nkeep();\nsave();\nclose();";
        CodeBlock::new(l, "long", code)
            .fold(3, s.long, |s: &mut State, _| s.long = !s.long)
            .view()
    }

    /// Inside something else
    /// A card or a frame has an outline already, so the block leaves out its own.
    fn code_block_bare(l, _) {
        let words = card::heading(l, "Add this to your settings");
        let code = CodeBlock::new(l, "inside", "[font]\nfamily = \"Inter\"");
        Card::new(l)
            .rows([words.px(18.0).py(12.0), code.lang(Lang::Toml).bare(true).view()])
            .view()
    }

    /// Light one line
    fn do_light_one_line(l, _) {
        CodeBlock::new(l, "one", "let a = open(url);\na.keep();\nsave();").lit(&[2]).view()
    }

    /// Light them all
    fn dont_light_them_all(l, _) {
        CodeBlock::new(l, "all", "let a = open(url);\na.keep();\nsave();").lit(&[1, 2, 3]).view()
    }

    /// Popover
    fn plain_popover(l, _) {
        let zoom = row().padding(8.0).gap(2.0).center_y()
            .child(IconButton::new(l, &icons::MINUS, "Zoom out").press(open))
            .child(row().w(52.0).center().child(text("125%").font(l.fixed(13.0, 550.0)).color(l.foreground)))
            .child(IconButton::new(l, &icons::PLUS, "Zoom in").press(open))
            .child(Button::new(l, "Reset").small().press(open));
        Popover::new(l, "Page zoom").body(zoom).view()
    }

    /// With facts and controls
    /// Its body is any layout. A line sets its parts apart.
    fn popover_parts(l, s) {
        let site = text("example.com").font(l.strong()).color(l.foreground);
        let sound = ControlRow::new(l, "Sound").control(Switch::new(l, "Sound").on(s.pdfs).press(|s: &mut State, _| s.pdfs = !s.pdfs));
        Popover::new(l, "Site information")
            .body(col().w_full().padding(14.0).gap(12.0).children(card::divided(l, [site, sound])))
            .view()
            .w(232.0)
    }

    /// Dot
    fn plain_dot(l, _) {
        Dot::new(l, color("#8CCB9B")).view()
    }

    /// Size
    /// 8 points beside a name. Larger where it stands alone, as in the sidebar’s foot.
    fn dot_size(l, _) {
        row().gap(14.0).center_y()
            .child(Dot::new(l, color("#8FB3E6")).view())
            .child(Dot::new(l, color("#E7A3B1")).size(10.0).view())
            .child(Dot::new(l, color("#E2C27F")).size(12.0).view())
    }

    /// Key cap
    fn plain_key_cap(l, _) {
        row().gap(8.0).child(bar::key_cap(l, "⌘T")).child(bar::key_cap(l, "esc"))
    }

    /// With what it does
    /// The command bar's foot is a line of these.
    fn key_cap_hint(l, _) {
        row().gap(20.0).flex_wrap()
            .child(bar::hint(l, "↑↓", "Move"))
            .child(bar::hint(l, "⌥↵", "Ask your agent"))
    }

    /// Return
    /// In red, when Return destroys something.
    fn key_cap_return(l, _) {
        row().gap(8.0).child(bar::return_cap(l, false, None)).child(bar::return_cap(l, true, None))
    }

    /// Sidebar
    fn plain_sidebar(l, _) {
        let tab = |title: &str, on: bool| {
            let row = TabRow::new(l).active(on);
            let icon = tab_row::page_icon(l, &icons::GLOBE, l.space, 16.0);
            tab_row::cell(row.view([row.title(icon, title)]), false, false)
        };
        let list = sidebar::list()
            .child(sidebar::new_tab(l, "⌘T"))
            .child(col().w_full().child(tab("Rust async book", true)).child(tab("Tide", false)));
        let space = sidebar::space_pane()
            .child(sidebar::space_title(l, l.space).child(sidebar::space_name(l, "Personal")))
            .child(list);
        let address = sidebar::address(l, false, false)
            .child(sidebar::address_icon(l, &icons::LOCK))
            .child(sidebar::address_words(l, "rust-lang.github.io", true));
        Sidebar::new(l)
            .address(address)
            .space(space)
            .foot(sidebar::foot().child(SpaceDot::new(l, l.space).current(true).view()))
            .view()
            .h(300.0)
            // The window's own colour, which the sidebar is drawn on.
            .fill(l.sidebar).pt(10.0).radius(10.0)
    }

    /// The address
    /// The lock of a page leads to what its site may do. With no page, it says what to do here.
    fn sidebar_address(l, _) {
        let page = sidebar::address(l, true, false)
            .child(sidebar::site_button(l, sidebar::address_icon(l, &icons::LOCK), false))
            .child(sidebar::address_words(l, "rust-lang.github.io", true));
        let none = sidebar::address(l, false, false)
            .child(sidebar::address_icon(l, &icons::SEARCH))
            .child(sidebar::address_words(l, "Search or type a URL", false));
        // On the window's own colour, as the sidebar is.
        col().w(252.0).padding(10.0).gap(8.0).radius(10.0).fill(l.sidebar).child(page).child(none)
    }

    /// Folder
    fn plain_folder(l, _) {
        let folder = FolderRow::new(l).colour(Some(color("#8CCB9B")));
        folder.view([folder.name("Recipes"), folder.peek([], 3)]).w(232.0)
    }

    /// Open and closed
    /// Open, its tabs hang from its icon by a line in its colour. Closed, it shows the icons of the first pages it holds.
    fn folder_open(l, _) {
        let folder = FolderRow::new(l).colour(Some(color("#8CCB9B")));
        let open = folder.open(true);
        let tab = |title: &str| {
            let row = TabRow::new(l);
            let icon = tab_row::page_icon(l, &icons::GLOBE, l.space, 16.0);
            tab_row::cell(row.view([row.title(icon, title)]), false, true)
        };
        let pages = ["Trains", "Huts", "Weather"].map(|site| folder_row::page_letter(l, site, l.space, PEEK_ICON));
        col().w(248.0)
            .child(open.view([open.name("Recipes")]))
            .child(open.tabs(vec![tab("Mushroom risotto"), tab("Focaccia, slowly")]))
            .child(folder.view([folder.name("Trips"), folder.peek(pages, 2)]))
    }

    /// Pointed at, and empty
    /// The button to its menu shows. An empty one says what it is for.
    fn folder_empty(l, _) {
        let folder = FolderRow::new(l).open(true).pointed(true);
        col().w(248.0)
            .child(folder.view([folder.name("Italy"), folder.more()]))
            .child(folder.empty())
    }

    /// Space dot
    fn plain_space_dot(l, _) {
        SpaceDot::new(l, color("#8FB8E8")).current(true).view()
    }

    /// The Spaces
    /// The one on screen is full, in a ring. A small dot on another says that something there
    /// waits for an answer.
    fn space_dot_states(l, _) {
        let (blue, green, pink) = (color("#8FB8E8"), color("#8CCB9B"), color("#E8A0BF"));
        sidebar::foot().w(248.0).gap(4.0)
            .child(SpaceDot::new(l, blue).current(true).view())
            .child(SpaceDot::new(l, green).view())
            .child(SpaceDot::new(l, pink).asks(true).view())
    }

    /// Horizontal list
    fn plain_horizontal_list(l, s) {
        let dots = (0..10).map(|i| SpaceDot::new(l, color(l.t.space_color(i))).view().key(format!("dot-{i}")));
        let fit = Fit::with_arrows(10, 160.0, 28.0, 0.0);
        HorizontalList::new(l, "dots", "dots", fit, &s.dots)
            .items(dots)
            .on_move(move |s: &mut State, what, tx| s.dots.go(fit, what, false, tx))
    }

    /// Buttons, with room between them
    /// `Fit` takes the width there is, an item’s width and the gap. The arrows only take room when there is more to see.
    fn horizontal_list_buttons(l, s) {
        let marks = [&icons::GLOBE, &icons::LOCK, &icons::TRASH, &icons::COPY, &icons::SEARCH, &icons::SETTINGS, &icons::PALETTE, &icons::PLUS];
        let fit = Fit::with_arrows(marks.len(), 200.0, 28.0, 4.0);
        HorizontalList::new(l, "marks", "tools", fit, &s.marks)
            .items(marks.iter().enumerate().map(|(i, m)| IconButton::new(l, m, format!("Tool {}", i + 1)).press(open).key(format!("mark-{i}"))))
            .on_move(move |s: &mut State, what, tx| s.marks.go(fit, what, false, tx))
    }

    /// Everything fits
    /// No arrows, and the wheel goes on to the page.
    fn horizontal_list_fits(l, s) {
        let dots = (0..4).map(|i| SpaceDot::new(l, color(l.t.space_color(i))).view().key(format!("few-{i}")));
        let fit = Fit::with_arrows(4, 160.0, 28.0, 4.0);
        HorizontalList::new(l, "few", "dots", fit, &s.few)
            .items(dots)
            .on_move(move |s: &mut State, what, tx| s.few.go(fit, what, false, tx))
    }

    /// Known at a glance
    fn do_known_at_a_glance(l, s) {
        let dots = (0..8).map(|i| SpaceDot::new(l, color(l.t.space_color(i))).view().key(format!("known-{i}")));
        let fit = Fit::with_arrows(8, 160.0, 28.0, 0.0);
        HorizontalList::new(l, "known", "dots", fit, &s.known)
            .items(dots)
            .on_move(move |s: &mut State, what, tx| s.known.go(fit, what, false, tx))
    }

    /// A choice hidden
    fn dont_hide_a_choice(l, s) {
        let names = ["Left", "Right", "Hidden"];
        let fit = Fit::with_arrows(3, 200.0, 72.0, 4.0).tall(28.0);
        HorizontalList::new(l, "sides", "sides", fit, &s.sides)
            .items(names.map(|n| Button::new(l, n).small().press(open).w(72.0).key(format!("side-{n}"))))
            .on_move(move |s: &mut State, what, tx| s.sides.go(fit, what, false, tx))
    }

    /// Tab row
    fn plain_tab_row(l, _) {
        let row = TabRow::new(l).active(true);
        let icon = icon(&icons::GLOBE, 16.0).color(l.muted_foreground);
        row.view([row.title(icon, "Rust async book"), row.close()]).w(232.0)
    }

    /// States
    /// At rest, on screen, and with its menu open. The state is said once, and every part follows it.
    fn tab_row_states(l, _) {
        let line = |title: &str, row: TabRow| {
            let icon = icon(&icons::GLOBE, 16.0).color(l.muted_foreground);
            row.view([row.title(icon, title)])
        };
        col().w(232.0).gap(3.0)
            .child(line("At rest", TabRow::new(l)))
            .child(line("On screen", TabRow::new(l).active(true)))
            .child(line("Menu open", TabRow::new(l).chosen(true)))
    }

    /// Kept
    /// Its page closes with a line, not a cross: the row stays. Once the page has gone to another address, an arrow by that line goes back.
    fn tab_row_kept(l, _) {
        let line = |title: &str, row: TabRow| {
            let icon = icon(&icons::GLOBE, 16.0).color(l.muted_foreground);
            row.view([row.title(icon, title), row.mark(), row.close()])
        };
        let kept = TabRow::new(l).kept(true).pointed(true);
        col().w(232.0).gap(3.0)
            .child(line("Hacker News", kept))
            .child(line("Ask HN", kept.away(true)))
    }

    /// While ⌘ is held
    /// The key that goes to the tab, where the close button was.
    fn tab_row_number(l, _) {
        let row = TabRow::new(l).active(true);
        let icon = icon(&icons::GLOBE, 16.0).color(l.muted_foreground);
        row.view([row.title(icon, "Rust async book"), row.number("⌘3")]).w(232.0)
    }

    /// Asleep
    /// Its page let go of its memory. The title and the icon fade; it wakes when it is pressed.
    fn tab_row_asleep(l, _) {
        let row = TabRow::new(l).asleep(true);
        let icon = icon(&icons::GLOBE, 16.0).color(l.muted_foreground);
        row.view([row.title(icon, "Night drive playlist")]).w(232.0)
    }

    /// Tile
    fn plain_tile(l, _) {
        let tile = PinTile::new(l);
        let glyph = icon(&icons::GLOBE, 20.0).color(l.muted_foreground);
        tile.view([tile.icon(glyph)]).w(72.0)
    }

    /// States
    /// At rest, on screen, with its menu open, and with no page running.
    fn tile_states(l, _) {
        let rest = PinTile::new(l);
        let states = [rest, rest.active(true), rest.chosen(true), rest.asleep(true)];
        row().gap(8.0).children(states.map(|tile| {
            let glyph = icon(&icons::GLOBE, 20.0).color(l.muted_foreground);
            tile.view([tile.icon(glyph)]).w(60.0)
        }))
    }

    /// While ⌘ is held
    /// The key that goes to the tab, in the corner.
    fn tile_number(l, _) {
        let tile = PinTile::new(l);
        let glyph = icon(&icons::GLOBE, 20.0).color(l.muted_foreground);
        tile.view([tile.icon(glyph), tile.number("⌘1")]).w(72.0)
    }

    /// Result row
    fn plain_result_row(l, _) {
        let row = ResultRow::new(l, "Rust async book").selected(true);
        let globe = icon(&icons::GLOBE, 16.0).color(l.muted_foreground);
        row.view([row.lead(globe), row.words("rust-lang.github.io"), row.action("Switch", None)]).max_w(560.0)
    }

    /// At rest
    /// Its number is the key that runs it: ⌘3 runs the third row. What Return does waits until the
    /// row is selected: each part knows when it shows.
    fn result_row_rest(l, _) {
        let row = ResultRow::new(l, "Rust async book").number(Some(3));
        let globe = icon(&icons::GLOBE, 16.0).color(l.muted_foreground);
        row.view([row.lead(globe), row.words("rust-lang.github.io"), row.digit(), row.action("Switch", None)]).max_w(560.0)
    }

    /// Two lines
    /// The detail goes under the title. The rows of a scope look like this.
    fn result_row_two_lines(l, _) {
        let row = ResultRow::new(l, "Let go of Italy trip").two_lines(true).selected(true);
        let shelf = icon(&icons::ARCHIVE, 16.0).color(l.muted_foreground);
        row.view([row.lead(shelf), row.words("Its tabs wait on the shelf"), row.action("Let go", None)]).max_w(560.0)
    }

    /// A setting
    /// Its `value` is what it is set to now. Unlike a note, it stays when the row is selected.
    fn result_row_value(l, _) {
        let line = |row: ResultRow, words: &str, value: &str| {
            let dial = icon(&icons::SETTINGS, 16.0).color(l.muted_foreground);
            row.view([row.lead(dial), row.words(words), row.value(Some(value)), row.digit(), row.action("Choose", None)])
        };
        col().gap(2.0).w_full().max_w(560.0)
            .child(line(ResultRow::new(l, "Sleep tabs after").two_lines(true).selected(true), "How long a tab stays out of view", "2 h"))
            .child(line(ResultRow::new(l, "Light or dark").two_lines(true).number(Some(2)), "For Lointain and websites", "System"))
    }

    /// What is set now
    /// Return has nothing to change, so the row says so instead.
    fn result_row_current(l, _) {
        let line = |row: ResultRow| {
            let palette = icon(&icons::PALETTE, 16.0).color(l.muted_foreground);
            row.view([row.lead(palette), row.words(""), row.now(), row.action("Apply", None)])
        };
        col().gap(2.0).w_full().max_w(560.0)
            .child(line(ResultRow::new(l, "Medium transparency").current(true)))
            .child(line(ResultRow::new(l, "High transparency").selected(true)))
    }

    /// While ⌘ is held
    /// The selected row says what ⌘↵ does, and the numbers of the others light up.
    fn result_row_held(l, _) {
        let line = |row: ResultRow| {
            let glass = icon(&icons::SEARCH, 16.0).color(l.muted_foreground);
            row.view([row.lead(glass), row.words(""), row.digit(), row.action("New tab", Some("⌘↵"))])
        };
        col().gap(2.0).w_full().max_w(560.0)
            .child(line(ResultRow::new(l, "rust async").selected(true)))
            .child(line(ResultRow::new(l, "rust async book").number(Some(2)).lit(true)))
    }

    /// Something of its own
    /// Anything can go in, wherever it belongs: here a button at the very end.
    fn result_row_button(l, _) {
        let row = ResultRow::new(l, "Italy trip").two_lines(true).selected(true);
        let shelf = icon(&icons::ARCHIVE, 16.0).color(l.muted_foreground);
        let bin = IconButton::new(l, &icons::TRASH, "Delete Italy trip permanently").danger().press(delete);
        row.view([row.lead(shelf), row.words("4 tabs"), row.action("Restore", None), Some(bin)]).max_w(560.0)
    }

    /// Destructive
    /// The whole row turns red once it is selected.
    fn result_row_danger(l, _) {
        let row = ResultRow::new(l, "Delete this Space").selected(true).danger(true);
        let bin = icon(&icons::TRASH, 16.0).color(l.danger_tone().ink);
        row.view([row.lead(bin), row.words(""), row.action("Run command", None)]).max_w(560.0)
    }

    /// Command bar
    fn plain_command_bar(l, s) {
        let parts = BarParts::new(l);
        let field = parts.field(&s.query, "Search", "Search, open a tab, or run a command")
            .key("query")
            .on_edit(|s: &mut State| &mut s.query);
        let head = bar::head()
            .child(bar::beside(l, "lead", parts.lead(&icons::SEARCH)))
            .child(bar::field_slot(l, field, None))
            .child(bar::beside(l, "count", bar::count(l, "2 results")));
        let row = |row: ResultRow, detail, glyph, verb| {
            let mark = icon(glyph, 16.0).color(l.muted_foreground);
            row.view([row.lead(mark), row.words(detail), row.digit(), row.action(verb, None)])
        };
        let search = ResultRow::new(l, "rust").selected(true);
        let tab = ResultRow::new(l, "Rust async book").number(Some(2));
        let list = parts.list()
            .child(row(search, "Search DuckDuckGo", &icons::SEARCH, "Search"))
            .child(parts.divider())
            .child(parts.heading("Tabs and kept links"))
            .child(row(tab, "Personal", &icons::GLOBE, "Switch"));
        let foot = bar::foot(l)
            .child(bar::hint(l, "↑↓", "Move"))
            .child(bar::hint(l, "↵", "Search"))
            .child(spacer())
            .child(bar::hint(l, "esc", "Close"));
        CommandBar::new(l).head(head).list(list).foot(foot).view()
    }

    /// What the keys do
    /// The bar only draws. You keep the text and the selected row, and say what each key does: here
    /// the arrows move, Return and a press open, and Escape starts again. Name the selected row to
    /// screen readers with `active_descendant`, and scroll to it when it moves.
    fn command_bar_keys(l, s) {
        const PAGES: [&str; 3] = ["Hacker News", "Rust async book", "Tide"];
        let parts = BarParts::new(l);
        let field = parts.field(&s.page_name, "Pages", "Up, down, then Return")
            .key("pages")
            .active_descendant(format!("page-{}", s.pick))
            .on_edit(|s: &mut State| &mut s.page_name)
            .on_input_key(|s: &mut State, key: &KeyEvent, tx: &mut Tx| {
                match key.key {
                    Key::Down => s.pick = (s.pick + 1) % PAGES.len(),
                    Key::Up => s.pick = (s.pick + PAGES.len() - 1) % PAGES.len(),
                    Key::Enter => s.opened = Some(s.pick),
                    Key::Escape => (s.pick, s.opened) = (0, None),
                    _ => return false,
                }
                tx.scroll_into_view(format!("page-{}", s.pick));
                true
            });
        let mut head = bar::head()
            .child(bar::beside(l, "lead", parts.lead(&icons::SEARCH)))
            .child(bar::field_slot(l, field, None));
        if let Some(i) = s.opened {
            head = head.child(bar::beside(l, "count", bar::count(l, format!("Opened {}", PAGES[i]))));
        }
        let rows = PAGES.iter().enumerate().map(|(i, title)| {
            let row = ResultRow::new(l, *title).selected(i == s.pick);
            let globe = icon(&icons::GLOBE, 16.0).color(l.muted_foreground);
            row.view([row.lead(globe), row.words(""), row.action("Open", None)])
                .key(format!("page-{i}"))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    (s.pick, s.opened) = (i, Some(i));
                    tx.focus("pages", false);
                })
        });
        CommandBar::new(l).head(head).list(parts.list().children(rows)).view()
    }

    /// Groups
    /// The best match stands alone at the top. The rest are in groups, each with its heading and a
    /// line over it.
    fn command_bar_groups(l, _) {
        let parts = BarParts::new(l);
        let row = |row: ResultRow, detail, glyph, keys| {
            let mark = icon(glyph, 16.0).color(l.muted_foreground);
            row.view([row.lead(mark), row.words(detail), row.keys(keys), row.digit(), row.action("Search", None)])
        };
        let search = ResultRow::new(l, "zoom").selected(true);
        let page = ResultRow::new(l, "Zoom Earth").number(Some(2));
        let zoom_in = ResultRow::new(l, "Zoom in").number(Some(3));
        let zoom_out = ResultRow::new(l, "Zoom out").number(Some(4));
        let list = parts.list()
            .child(row(search, "Search DuckDuckGo", &icons::SEARCH, ""))
            .child(parts.divider())
            .child(parts.heading("History"))
            .child(row(page, "zoom.earth", &icons::HISTORY, ""))
            .child(parts.divider())
            .child(parts.heading("Commands"))
            .child(row(zoom_in, "", &icons::ZOOM_IN, "⌘+"))
            .child(row(zoom_out, "", &icons::ZOOM_OUT, "⌘-"));
        CommandBar::new(l).list(list).view()
    }

    /// Before anything is typed
    /// What to do with the tab on screen, then where the person was.
    fn command_bar_here(l, _) {
        let parts = BarParts::new(l);
        let todo = |words: &str, glyph| Button::new(l, words).icon(glyph).press(open);
        let recent = |row: ResultRow, site| {
            let globe = icon(&icons::GLOBE, 16.0).color(l.muted_foreground);
            row.view([row.lead(globe), row.words(site), row.digit(), row.action("Switch", None)])
        };
        let list = parts.list()
            .child(parts.heading("This tab"))
            .child(bar::here([
                todo("Keep", &icons::BOOKMARK),
                todo("Split", &icons::SPLIT),
                todo("Copy link", &icons::LINK),
            ]))
            .child(parts.divider())
            .child(parts.heading("Recent"))
            .child(recent(ResultRow::new(l, "Hacker News").selected(true), "news.ycombinator.com"))
            .child(recent(ResultRow::new(l, "Tide").number(Some(2)), "en.wikipedia.org"));
        CommandBar::new(l).list(list).view()
    }

    /// In a scope
    /// Right narrows the bar to one thing: a Space, a command, a site to search. The chip says
    /// which, the rows have two lines, and Escape goes back.
    fn command_bar_scope(l, s) {
        let parts = BarParts::new(l).scoped(true);
        let hint = "Find a page";
        let field = parts.field(&s.filter_space, hint, hint)
            .key("filter-space")
            .on_edit(|s: &mut State| &mut s.filter_space);
        let head = bar::head()
            .child(bar::beside(l, "scope", parts.chip(ScopeLead::Dot(l.space), "Italy trip")))
            .child(bar::field_slot(l, field, None))
            .child(bar::beside(l, "back", IconButton::new(l, &icons::BACKSPACE, "Back").press(open)));
        let row = |row: ResultRow, detail, glyph| {
            let row = row.two_lines(true);
            let mark = icon(glyph, 16.0).color(l.muted_foreground);
            row.view([row.lead(mark), row.words(detail), row.action("Switch", None)])
        };
        let list = parts.list()
            .child(row(ResultRow::new(l, "Switch to Italy trip").selected(true), "2 open tabs", &icons::CHEVRON_RIGHT))
            .child(row(ResultRow::new(l, "Rename"), "Give it another name", &icons::PENCIL));
        CommandBar::new(l).head(head).list(list).view()
    }

    /// When it destroys something
    /// The only colour in the bar. The icon, the chip, the caret and the row are all red, and the
    /// way out is the next row.
    fn command_bar_danger(l, s) {
        let parts = BarParts::new(l).scoped(true).danger(true);
        let field = parts.field(&s.confirm, "Confirm", "Return resets")
            .key("confirm")
            .on_edit(|s: &mut State| &mut s.confirm);
        let head = bar::head()
            .child(bar::beside(l, "scope", parts.chip(ScopeLead::Command(&icons::TRASH), "Reset settings")))
            .child(bar::field_slot(l, field, None));
        let reset = ResultRow::new(l, "Reset all settings to defaults").two_lines(true).selected(true).danger(true);
        let bin = icon(&icons::TRASH, 17.0).color(l.danger_tone().ink);
        let cancel = ResultRow::new(l, "Cancel").two_lines(true);
        let back = icon(&icons::BACK, 16.0).color(l.muted_foreground);
        let list = parts.list()
            .child(reset.view([reset.lead(bin), reset.words("Your extensions stay"), reset.action("Reset", None)]))
            .child(cancel.view([cancel.lead(back), cancel.words("Keep your current settings")]));
        CommandBar::new(l).head(head).list(list).view()
    }

    /// For your agent
    /// A line under the rows hands the words to the person’s own agent, and shows them when they are
    /// long enough to be a request (`agent_task::reads_as_task`). While ⌥ is held the rows
    /// fade and the line has the selection, so it is clear what Return does.
    fn command_bar_agent(l, _) {
        let mark = |glyph| icon(glyph, 16.0).color(l.muted_foreground);
        let row = ResultRow::new(l, "Tre Cime huts");
        let list = BarParts::new(l).list().opacity(0.45).child(row.view([row.lead(mark(&icons::GLOBE)), row.words("")]));
        let words = Some("find a hut near Tre Cime");
        let (spark, lit) = (mark(&icons::SPARK), true);
        let line = bar::agent_line(l, spark, "Ask your agent", words, "⌥↵", lit);
        CommandBar::new(l)
            .list(list)
            .agent(bar::agent_strip(l, vec![line]))
            .foot(bar::foot(l).child(bar::hint(l, "⌥↵", "Ask your agent")))
            .view()
    }

    // ---- Agent pill -----------------------------------------------------------------------------

    /// Agent pill
    fn plain_agent_pill(l, _) {
        let mark = agent_pill::spark(l, 17.0);
        AgentPill::new(l, mark, "“Comparing three huts”")
            .time(Some("1 min"))
            .keys("⌥↵")
            .width(440.0)
            .view()
    }

    /// With a question
    /// It opens by itself, without the keyboard, and waits for as long as it takes. The two answers
    /// look alike.
    fn agent_pill_question(l, _) {
        let card = AgentCard::new(l, Phase::Asks(1), 440.0);
        let mark = agent_pill::spark(l, 18.0);
        let smaller = agent_pill::shrink(l, cancel);
        let answer = |words, glyph| {
            let lead = icon(glyph, 14.0).color(l.muted_foreground);
            card.choice(words, "", lead, false).label(words)
        };
        let yes = answer("Book it", &icons::CHECK).on_press(save);
        let no = answer("Not now", &icons::CLOSE).on_press(cancel);
        let (said, about) = ("“Book Larch Hut for €148?”", "“One night for two, with dinner.”");
        let asks = card.asks(said, about);
        let asked = "Find a hut near the lakes for two";
        let inside = col()
            .w_full()
            .max_w(440.0)
            .child(card.head(mark, asked, Some("1 min"), [smaller]))
            .child(card.view(300.0, [asks], vec![yes, no], None).max_w_full());
        agent_pill::lifted(l, agent_pill::shell(l, inside), true)
    }

    /// With an answer
    /// A sentence first, then the rest of it. It stays until it is closed, and one press makes it
    /// a single line again.
    fn agent_pill_answer(l, _) {
        let card = AgentCard::new(l, Phase::Answered, 440.0);
        let mark = agent_pill::spark(l, 18.0);
        let smaller = agent_pill::shrink(l, cancel);
        let close = agent_pill::close(l, cancel);
        let sentence = card.sentence("Larch Hut is booked for two.");
        let rest = "- €148 with dinner, paid when you arrive\n- Check in before 18:00";
        let answer = card.answer(sentence, Some(rest));
        let copy = card.copy(save);
        let asked = "Find a hut near the lakes for two";
        let inside = col()
            .w_full()
            .max_w(440.0)
            .child(card.head(mark, asked, None, [copy, smaller, close]))
            .child(card.view(300.0, [answer], vec![], None).max_w_full());
        agent_pill::lifted(l, agent_pill::shell(l, inside), true)
    }

    /// With the keys
    /// The current step and a field for more instructions.
    fn agent_pill_card(l, s) {
        let card = AgentCard::new(l, Phase::Works, 440.0).typing(true);
        let mark = agent_pill::spark(l, 18.0);
        let smaller = agent_pill::shrink(l, cancel);
        let field = card.field(&s.task, card.prompt())
            .key("task")
            .on_edit(|s: &mut State| &mut s.task);
        let now = card.sentence("“Comparing three huts”");
        let asked = "Find a hut near the lakes for two";
        let say = Some(card.say(field, &s.task, save, cancel));
        let inside = col()
            .w_full()
            .max_w(440.0)
            .child(card.head(mark, asked, Some("1 min"), [smaller]))
            .child(card.view(300.0, [now], vec![], say).max_w_full());
        agent_pill::lifted(l, agent_pill::shell(l, inside), true)
    }

    /// With a question made small
    /// It stands out until it is answered.
    fn agent_pill_waits(l, _) {
        let mark = agent_pill::spark(l, 17.0);
        AgentPill::new(l, mark, "Needs you").keys("⌥↵").waits(true).view()
    }

    /// With several agents
    /// The pill is about one of them, and a press shows the next.
    fn agent_pill_several(l, _) {
        let mark = agent_pill::spark(l, 17.0);
        let next = agent_pill::more(l, 2, open);
        AgentPill::new(l, mark, "“Comparing three huts”")
            .time(Some("1 min"))
            .buttons([next])
            .width(440.0)
            .view()
    }

    // ---- Wizard ---------------------------------------------------------------------------------

    /// Wizard
    fn plain_wizard(l, s) {
        // How big it really is, which `on_layout` says. No step holds a lot: `false`.
        let fit = wizard::Fit::new(s.wizard_w.get(), 360.0, false);
        let (title, about) = match s.step {
            0 => ("Welcome", "Two things to choose, and you are in."),
            1 => ("Make it yours", "Choose how you search. You can change it later."),
            _ => ("Ready", "That was all."),
        };
        let start = wizard::intro(fit, wizard::title(l, fit, title), wizard::lead(l, fit, about));
        let row = (s.step == 1).then(|| {
            let engines = Segmented::new(l, "wizard-search")
                .options([("duck", "Duck"), ("google", "Google")])
                .current(s.engine)
                .pick(|s: &mut State, engine, _| s.engine = engine);
            ControlRow::new(l, "Search").control(engines)
        });
        let steps = Wizard::new(l, "plain-wizard", fit, ["Welcome", "Search", "Ready"], s.step)
            .body(col().w_full().children(start).children(row))
            .on_move(|s: &mut State, what, _| match what {
                Move::To(step) => s.step = step,
                // Done, or left early: close it here. This one starts again.
                Move::Finish | Move::Skip => s.step = 0,
                Move::Stay => {}
            });
        // It lies on the frame of its window.
        col()
            .w_full()
            .h(360.0)
            .radius(12.0)
            .fill(l.sidebar)
            .on_layout(|s: &mut State, r: [f32; 4]| s.wizard_w.set(r[2]))
            .child(steps)
    }

    /// With a picture
    /// It shows what the step does, and follows what is picked. `Fit::figure` is the size that lies
    /// well beside the page. Below 600 points of width there is none, so nothing in it is needed.
    fn wizard_picture(l, s) {
        let fit = wizard::Fit::new(s.wizard_w.get(), 420.0, false);
        let (w, h) = fit.figure;
        let line = |of: f32| el().w(w * of).h(6.0).radius(3.0).fill(l.selected);
        let lines = [0.2, 0.16, 0.18].map(line);
        let side = col().w(w * 0.3).h_full().padding(10.0).gap(8.0).children(lines);
        let page = el().w(0.0).grow(1.0).h_full().radius(7.0).fill(l.background);
        let parts = if s.side == "left" { [side, page] } else { [page, side] };
        let window = row().size(w, h).padding(6.0).radius(11.0).fill(l.sidebar);
        let window = window.edge(l.border_float).shade(l.shadow_dialog).children(parts);

        let (title, about) = match s.side_step {
            0 => ("Pick a side", "Your tabs can be on the left or on the right."),
            _ => ("Ready", "You can change it in Settings."),
        };
        let start = wizard::intro(fit, wizard::title(l, fit, title), wizard::lead(l, fit, about));
        let choice = Segmented::new(l, "wizard-side")
            .options([("left", "Left"), ("right", "Right")])
            .current(s.side)
            .pick(|s: &mut State, side, _| s.side = side);
        let row = ControlRow::new(l, "Sidebar").control(choice);
        let steps = Wizard::new(l, "picture-wizard", fit, ["Sidebar", "Ready"], s.side_step)
            .body(col().w_full().children(start).child(row))
            .picture([window.a11y_hidden()])
            .on_move(|s: &mut State, what, _| match what {
                Move::To(step) => s.side_step = step,
                _ => s.side_step = 0,
            });
        col().w_full().h(420.0).radius(12.0).fill(l.sidebar).child(steps)
    }

    /// With its keys
    /// They are the caller’s to hear, with `on_key_preview`, on something that has the focus: give it
    /// that as the wizard opens, with `tx.focus`, and `keep_focus` sees to it after a move. A button
    /// reached with Tab keeps its own Return (`is_taken`), and Space goes to a name. Otherwise Return
    /// belongs to the step while it has something to do, here with `step_first`, and a held one goes
    /// nowhere. Press in it, then ⌥→, ⌥← and Return.
    fn wizard_keys(l, s) {
        const STEPS: [&str; 3] = ["Start", "Agent", "Ready"];
        fn go(s: &mut State, what: Move, tx: &mut Tx) {
            match what {
                Move::To(step) => s.keys_step = step,
                Move::Finish | Move::Skip => (s.keys_step, s.keys_done) = (0, false),
                Move::Stay => {}
            }
            wizard::keep_focus(what, "keys-wizard", "keys-window", tx);
        }
        fn set_up(s: &mut State, tx: &mut Tx) {
            s.keys_done = true;
            tx.focus("keys-window", false);
        }
        fn asks(s: &State) -> bool {
            s.keys_step == 1 && !s.keys_done
        }
        fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
            if wizard::is_taken(ev, "keys-wizard", &["keys-set-up"], tx) {
                return false;
            }
            let Some(what) = wizard::move_for_key(ev, s.keys_step, STEPS.len()) else {
                return false;
            };
            match ev.key {
                Key::Enter if tx.key_repeat() => {}
                Key::Enter if asks(s) => set_up(s, tx),
                _ => go(s, what, tx),
            }
            true
        }
        let fit = wizard::Fit::new(s.wizard_w.get(), 360.0, false);
        let (title, about) = match s.keys_step {
            0 => ("Welcome", "Three steps, and none of them has to be done now."),
            1 if asks(s) => ("Set up your agent", "It runs on your Mac."),
            1 => ("Your agent is ready", "Ask it from the command bar."),
            _ => ("Ready", "That was all."),
        };
        let start = wizard::intro(fit, wizard::title(l, fit, title), wizard::lead(l, fit, about));
        let row = asks(s).then(|| {
            let button = Button::new(l, "Set up…").primary().press(set_up).key("keys-set-up");
            ControlRow::new(l, "Claude Code").note("Not on this Mac yet").control(button)
        });
        let steps = Wizard::new(l, "keys-wizard", fit, STEPS, s.keys_step)
            .body(col().w_full().children(start).children(row))
            .next(if asks(s) { "Set up later" } else { "Continue" })
            .step_first(asks(s))
            .skip("Skip setup")
            .on_move(go);
        col()
            .key("keys-window")
            .w_full()
            .h(360.0)
            .radius(12.0)
            .fill(l.sidebar)
            .focusable(true)
            .role("group")
            .label("Setting up")
            .on_key_preview(on_key)
            .child(steps)
    }
}
