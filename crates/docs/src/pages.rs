//! Every page, and what is written by hand on it: when to use the component, and a pair of examples
//! to follow and to avoid. The rest is read from the code.

use lointain_ui::Look;
use rune::El;

use crate::parts::Width;
use crate::{Docs, foundations, play};

pub struct Page {
    /// Its address: `/<slug>.html`.
    pub slug: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub lead: &'static str,
    /// The example at the top, and the code under Usage.
    pub plain: &'static str,
    /// The line that brings the component in.
    pub import: &'static str,
    /// The component in `crates/ui`, whose options the page lists.
    pub item: &'static str,
    /// A second one that hands out the parts which go in it, such as `BarParts`. The page lists its
    /// options and its parts too.
    pub filled_by: &'static str,
    /// The examples whose names start with this are its own.
    pub prefix: &'static str,
    pub when: &'static [&'static str],
    /// An example to follow and one to avoid, and why.
    pub pairs: &'static [[(&'static str, &'static str); 2]],
    pub play: Option<play::View>,
    /// The component to use, at the top of the page in place of `plain`: one with a life of its
    /// own, which a picture and a few switches would not show. Every page of "Full examples" has one.
    pub live: Option<play::Live>,
    /// The functions it is put together from: all there is when `item` is empty.
    pub pieces: &'static [&'static str],
    /// What a page about no component shows in place of examples and options.
    pub sections: Option<fn(&Docs, &Look, Width) -> Vec<Section>>,
}

/// A part of such a page: its address, its heading, and what is under it.
pub type Section = (&'static str, &'static str, El);

const NONE: Page = Page {
    slug: "",
    title: "",
    group: "",
    lead: "",
    plain: "",
    import: "",
    item: "",
    filled_by: "",
    prefix: "-",
    when: &[],
    pairs: &[],
    play: None,
    live: None,
    pieces: &[],
    sections: None,
};

pub const ALL: &[Page] = &[
    Page {
        slug: "command-bar",
        title: "Command bar",
        group: "Full examples",
        lead: "One place to type, for pages, tabs, searches and commands. It grows with a long task.",
        plain: "plain_command_bar",
        import: "use lointain_ui::bar::{self, BarParts, CommandBar};\nuse lointain_ui::result_row::ResultRow;",
        item: "CommandBar",
        filled_by: "BarParts",
        prefix: "command_bar_",
        when: &[
            "Use it where a person knows what they want and can type a few letters of it. To look around, a list or a menu is better.",
            "Select the first row as soon as there is one, so typing and Return is all it takes.",
            "Say what the keys do in the foot, for the row that is selected, and nothing else.",
            "Escape always leads out: one scope back, then closed.",
            "While ⌘ or ⌥ is held, say what Return does then: give the `action` of the selected row its verb and what is held, make the numbers `lit`, or light the agent’s line and fade the list. The field hears the keys go down with `on_physical_input`.",
        ],
        live: Some(play::command_bar),
        pieces: &[
            "head", "beside", "field_slot", "count", "place_badge", "scroller", "here", "empty", "marker", "agent_strip", "agent_line", "foot", "hint",
        ],
        ..NONE
    },
    Page {
        slug: "sidebar",
        title: "Sidebar",
        group: "Full examples",
        lead: "Every open page of a Space, and the way to the other Spaces.",
        plain: "plain_sidebar",
        import: "use lointain_ui::sidebar::{self, Sidebar};\nuse lointain_ui::space_dot::SpaceDot;\nuse lointain_ui::tab_row::{self, TabRow};",
        item: "Sidebar",
        prefix: "sidebar_",
        when: &[
            "Use it for what stays open for hours and is gone back to by name. To find something once, the command bar is quicker.",
            "From the top: what is always there, then what is kept, then what is only open now. New tab stands between the last two.",
            "One list, one scroll. A part with a scroll of its own hides rows nobody knows are there.",
            "Light one row only: the page on screen. While the sidebar has the keys, the row they are on gets a frame, which nothing else wears.",
            "Show a row’s buttons when it is pointed at, in room that is always there, so the titles never move.",
        ],
        live: Some(play::sidebar),
        pieces: &[
            "toolbar", "address", "address_icon", "address_words", "site_button", "space_pane", "space_title", "space_name", "spaces_count", "name_box", "sidebar::list", "rule", "new_tab",
            "chord", "foot", "foot_open", "keys_foot", "key_hint",
        ],
        ..NONE
    },
    Page {
        slug: "agent-pill",
        title: "Agent pill",
        group: "Full examples",
        lead: "How your agent is doing, in one line that opens into a card when it needs you.",
        plain: "plain_agent_pill",
        import: "use lointain_ui::agent_pill::{self, AgentCard, AgentPill};",
        item: "AgentPill",
        filled_by: "AgentCard",
        prefix: "agent_pill_",
        when: &[
            "Use it for work that goes on while the person does something else. For something that just happened, use a notice.",
            "Open it only for a question, an answer or a failure. Progress changes the words, never the shape.",
            "Say everything about an agent here, and nothing in its folder.",
            "While it works, a light goes over its words (`shines`). It stops for a question and at the end, and never starts when the Mac reduces motion.",
            "Put the agent’s own words in quotes. Lointain’s words have none.",
            "One that grows takes `face` instead of `view`, and keeps one `shell` around whatever is inside, on the spring `GROW`. So it grows from the line, and shrinks back to it.",
            "Opened, it stays open while the person works beside it, with the keyboard or without. Only they make it small.",
            "Opening it by itself never takes the keyboard. When the person opens it, the caret is in its field.",
            "While the agent works, the empty field shows Stop. Typing replaces it with Send. Return chooses a highlighted row first.",
            "Let it be dragged by its line and by its head, and keep it whole over the page.",
            "Draw both answers to a question alike, so nothing says which one to press.",
            "A question that was made small reads “Needs you” until it is answered.",
            "There is one pill in a Space. With several agents, show the one that needs the person most, and count the others.",
        ],
        live: Some(play::agent_pill),
        pieces: &[
            "agent_pill::shell", "agent_pill::lifted", "agent_pill::spark", "agent_pill::more", "agent_pill::shrink", "agent_pill::close", "agent_pill::small",
        ],
        ..NONE
    },
    Page {
        slug: "wizard",
        title: "Wizard",
        group: "Full examples",
        lead: "A few steps to go through in order, one page at a time.",
        plain: "plain_wizard",
        import: "use lointain_ui::wizard::{self, Fit, Move, Wizard};",
        item: "Wizard",
        prefix: "wizard_",
        when: &[
            "Use it for what is done once, in order, such as setting up. For what is changed again and again, use a page of cards and control rows.",
            "Two to five steps with short names, each about one thing. Names that do not fit give way to the one on screen and its place, such as 2 of 4. Every step can be gone back to with Back, and from its name while the names fit.",
            "Let every step be left as it is: Continue always works, and `skip` leaves at once.",
            "Back and Continue never move. When one step holds a lot, make the `Fit` tall for all of them.",
            "Give a page one primary button. When the step has something to do first, say so with `step_first`, and let the button that goes on say that it can wait.",
            "On the last step, sum up what was chosen, and name what happens next on the button.",
            "Make the `Fit` from the width and the height it is really drawn at: a window’s own, or what `on_layout` says. Inside a step, `Fit::pick` gives closer rows when there is less room.",
            "Give it its keys, in `on_key_preview`: what `is_taken` leaves goes to `move_for_key`. ⌘ or ⌥ with Left and Right goes back and on, and Return is the primary button. When that is the step’s own, take Return before you ask.",
            "The picture shows what the step does. Nothing in it is needed: a small window leaves it out.",
        ],
        live: Some(play::wizard),
        pieces: &["Wizard::new", "Wizard::on_move", "Fit::new", "wizard::title", "wizard::lead", "intro", "move_for_key", "is_taken", "wizard::keep_focus"],
        ..NONE
    },
    Page {
        slug: "button",
        title: "Button",
        group: "Actions",
        lead: "Runs an action when it is pressed.",
        plain: "plain_button",
        import: "use lointain_ui::button::Button;",
        item: "Button",
        prefix: "button_",
        when: &[
            "Use a button for something that happens: saving, closing, deleting, opening a dialog.",
            "When space is short and the icon is familiar, use an icon button.",
            "To pick one of a few options that stay visible, use a segmented control. To turn something on or off, use a switch.",
        ],
        pairs: &[
            [
                ("do_one_primary", "Give a dialog one primary button: what the person most likely came to do."),
                ("dont_two_primaries", "Two primaries: neither stands out, and the safe choice is harder to see."),
            ],
            [
                ("do_say_what_happens", "Say what will happen, so the button makes sense without the question above it."),
                ("dont_say_ok", "Yes or OK, which mean nothing alone, or a plain button when something is destroyed."),
            ],
        ],
        play: Some(play::button),
        ..NONE
    },
    Page {
        slug: "icon-button",
        title: "Icon button",
        group: "Actions",
        lead: "A button that is only an icon, for an action people know at a glance.",
        plain: "plain_icon_button",
        import: "use lointain_ui::button::IconButton;\nuse lointain_ui::icons;",
        item: "IconButton",
        prefix: "icon_button_",
        when: &[
            "Use an icon button in toolbars, rows and fields, for actions such as close, back or reload.",
            "Always give it a name: a screen reader says it.",
            "When the icon could mean two things, use a button with words.",
        ],
        pairs: &[],
        play: Some(play::icon_button),
        ..NONE
    },
    Page {
        slug: "window-buttons",
        title: "Window buttons",
        group: "Actions",
        lead: "Close, minimize and full screen, for a window macOS shows no buttons on.",
        plain: "plain_window_buttons",
        import: "use lointain_ui::window_buttons::WindowButtons;",
        item: "WindowButtons",
        prefix: "window_buttons_",
        when: &[
            "Use them in full screen only. In a window, macOS draws its own.",
            "Put them where macOS has them, so nothing moves on the way in or out.",
            "Their colours are macOS’s, not the theme’s: they mean the same in every app.",
        ],
        play: Some(play::window_buttons),
        ..NONE
    },
    Page {
        slug: "switch",
        title: "Switch",
        group: "Inputs",
        lead: "Turns one thing on or off, at once.",
        plain: "plain_switch",
        import: "use lointain_ui::inputs::Switch;",
        item: "Switch",
        prefix: "switch_",
        when: &[
            "Use a switch for a setting that takes effect as soon as it is flipped, with nothing to save.",
            "To choose between two named things, such as Left and Right, use a segmented control.",
            "For an action that happens once, use a button.",
        ],
        pairs: &[[
            ("do_name_what_is_on", "Name what is there when it is on."),
            ("dont_name_a_negative", "A negative name: on means not hidden, which takes a second to work out."),
        ]],
        play: Some(play::switch),
        ..NONE
    },
    Page {
        slug: "checkbox",
        title: "Checkbox",
        group: "Inputs",
        lead: "Picks any number of things from a list.",
        plain: "plain_checkbox",
        import: "use lointain_ui::inputs::Checkbox;",
        item: "Checkbox",
        prefix: "checkbox_",
        when: &[
            "Use checkboxes to pick some things from a list, and act on them with a button afterwards.",
            "For a setting that takes effect at once, use a switch.",
            "To pick exactly one of a few, use a segmented control.",
        ],
        play: Some(play::checkbox),
        ..NONE
    },
    Page {
        slug: "segmented-control",
        title: "Segmented control",
        group: "Inputs",
        lead: "Picks one of a few options, with all of them in view.",
        plain: "plain_segmented",
        import: "use lointain_ui::inputs::Segmented;",
        item: "Segmented",
        prefix: "segmented_",
        when: &[
            "Use a segmented control for two to five options with short names, when seeing them all helps to choose.",
            "For more options, or long names, use a dropdown.",
            "To turn something on or off, use a switch.",
        ],
        pairs: &[[
            ("do_a_few_short_options", "A few options, a word or two each."),
            ("dont_say_on_and_off", "On and Off as options: that is a switch."),
        ]],
        play: Some(play::segmented),
        ..NONE
    },
    Page {
        slug: "dropdown",
        title: "Dropdown",
        group: "Inputs",
        lead: "Picks one option from a list that opens when it is pressed.",
        plain: "plain_dropdown",
        import: "use lointain_ui::behaviour::MENUS;\nuse lointain_ui::dropdown::{Dropdown, OpenMenu};",
        item: "Dropdown",
        prefix: "dropdown_",
        when: &[
            "Use a dropdown for more than five options, for long names, or for a list that can grow, such as Spaces.",
            "For two to five short options, use a segmented control: nothing is hidden.",
            "Down and Up open it. In it they stop at the ends, where a menu goes round, Home and End go there, and a letter goes to the option that starts with it. Return and Space pick, Escape and Tab close it and pick nothing.",
            "Keep one `OpenMenu` for the whole window, so opening one dropdown closes the other. Give the window's root `.overlay_target(MENUS)`, where the menu floats.",
        ],
        pairs: &[[
            ("do_a_list_that_grows", "A list that can grow, with the picked option in view."),
            ("dont_hide_two_options", "Two short options: the other one is hidden for no reason."),
        ]],
        play: Some(play::dropdown),
        ..NONE
    },
    Page {
        slug: "text-field",
        title: "Text field",
        group: "Inputs",
        lead: "A line of text to type into.",
        plain: "plain_field",
        import: "use lointain_ui::field::Field;",
        item: "Field",
        prefix: "field_",
        when: &[
            "Use a text field for something only the person knows: a name, an address, words to search for.",
            "For more than one line, use a text area. When the answer is one of a known list, use a dropdown or a segmented control.",
            "Put a label above or before the field. The placeholder goes away as soon as someone types.",
        ],
        pairs: &[[
            ("do_label_the_field", "A label that stays, and an example of what to type."),
            ("dont_only_a_placeholder", "Only a placeholder: once something is typed, nothing says what the field is for."),
        ]],
        play: Some(play::field),
        ..NONE
    },
    Page {
        slug: "text-area",
        title: "Text area",
        group: "Inputs",
        lead: "A few lines of text to type into, which grow and scroll.",
        plain: "plain_text_area",
        import: "use lointain_ui::field::TextArea;",
        item: "TextArea",
        prefix: "text_area_",
        when: &[
            "Use a text area for words that run to more than one line, such as a note or feedback.",
            "For a single line such as a name, an address or a search, use a text field.",
            "It starts at the lines you ask for, grows with what is typed to twice that, and scrolls after. Return starts a new line.",
        ],
        play: Some(play::text_area),
        ..NONE
    },
    Page {
        slug: "color-picker",
        title: "Colour picker",
        group: "Inputs",
        lead: "Picks any colour, by eye or by its code.",
        plain: "plain_color_picker",
        import: "use lointain_ui::color_picker::{ColorPicker, Picked};",
        item: "ColorPicker",
        prefix: "color_picker_",
        when: &[
            "Use it for a colour that is the person’s own to choose, such as a Space’s. Offer a few good ones first, as swatches: most people want one of those.",
            "Show what the colour does while it is being picked, on the thing it is for. Keep it when Apply is pressed, and go back on Escape.",
            "The slider answers one question: which colour? All its colours are as light and as strong as each other. A softer or a deeper one is typed, and kept just as typed until the slider moves.",
            "A grey has no hue: the handle turns grey and stays on the last hue there was, or on blue. Moving it gives the colour that hue.",
            "Keep one `Picked` for each picker, and read the colour with `hex`.",
            "The arrow keys move the slider by 3 degrees, Page Up and Page Down by 30, Home and End to its ends.",
        ],
        play: Some(play::color_picker),
        ..NONE
    },
    Page {
        slug: "swatch",
        title: "Swatch",
        group: "Inputs",
        lead: "One colour to pick, from a row of a few.",
        plain: "plain_swatch",
        import: "use lointain_ui::color_picker::Swatch;",
        item: "Swatch",
        prefix: "swatch_",
        when: &[
            "Use swatches when a few colours are known to look good. Seven in a row is about the most.",
            "Give each one its colour’s name: a screen reader says it.",
            "To let a person pick any colour, end the row with an `any` swatch that opens a colour picker.",
            "To only show a colour, use a dot.",
        ],
        play: Some(play::swatch),
        ..NONE
    },
    Page {
        slug: "card",
        title: "Card",
        group: "Layout",
        lead: "A sheet that holds what belongs together.",
        plain: "plain_card",
        import: "use lointain_ui::card::{self, Card};",
        item: "Card",
        prefix: "card_",
        when: &[
            "Use a card for a few settings or facts about one thing, with that thing as its title.",
            "Leave out the card when the page is about one thing only: a heading and lines between the rows are enough.",
            "One card inside another is the most: make the inner one `inset`.",
            "A card lies in the page. What floats over it is a popover, a menu or a dialog.",
        ],
        pairs: &[[
            ("do_one_card_one_subject", "One card for the subject, with a line between its rows."),
            ("dont_card_each_row", "A card around every row: nothing says that they belong together."),
        ]],
        play: Some(play::card),
        ..NONE
    },
    Page {
        slug: "control-row",
        title: "Control row",
        group: "Layout",
        lead: "What a control is for, with the control at the end of the line.",
        plain: "plain_control_row",
        import: "use lointain_ui::card::ControlRow;",
        item: "ControlRow",
        prefix: "control_row_",
        when: &[
            "Use it for each thing a person can set: a switch, a segmented control, a dropdown or a button at its end.",
            "Add a note only when the name leaves a question open.",
            "Put rows about one subject in a card, with a divider between them.",
        ],
        play: Some(play::control_row),
        ..NONE
    },
    Page {
        slug: "divider",
        title: "Divider",
        group: "Layout",
        lead: "A quiet line between two things.",
        plain: "plain_divider",
        import: "use lointain_ui::card;",
        prefix: "divider_",
        when: &[
            "Use it between rows of one card, or two parts of one page. Room alone is often enough.",
            "Never put one before the first thing or after the last: `divided` sees to that.",
            "A menu, the command bar and the sidebar have lines of their own: `menu::line`, `bar::divider` and `sidebar::rule`.",
        ],
        pieces: &["hairline", "divided"],
        play: Some(play::divider),
        ..NONE
    },
    Page {
        slug: "empty-state",
        title: "Empty state",
        group: "Layout",
        lead: "What stands where a list would be, when there is nothing to list.",
        plain: "plain_empty_state",
        import: "use lointain_ui::card::EmptyState;",
        item: "EmptyState",
        prefix: "empty_state_",
        when: &[
            "Use it when a whole list or page is empty. Inside a card, a quiet sentence is enough.",
            "Before there is anything, say what will show here. When a search found nothing, offer to clear it.",
            "When the list could not be read, that is an error: use a message.",
        ],
        play: Some(play::empty_state),
        ..NONE
    },
    Page {
        slug: "code-block",
        title: "Code block",
        group: "Layout",
        lead: "A few lines of code to read, and to copy.",
        plain: "plain_code_block",
        import: "use lointain_ui::code::{CodeBlock, Lang};",
        item: "CodeBlock",
        prefix: "code_block_",
        when: &[
            "Use it for code that stands on its own: an example, a command to run, a piece of a settings file.",
            "For one word of code inside a sentence, keep it in the sentence. For text a person types, use a text field.",
            "Give it a `copy` when it is there to be used. Leave it out when it is only there to be read.",
            "Number the lines only when the words around it speak of one. To point at a line, light it.",
            "Fold what is longer than a screen’s worth of reading, and let the first lines say what it is.",
        ],
        pairs: &[[
            ("do_light_one_line", "One line is lit: the one the words are about."),
            ("dont_light_them_all", "Every line is lit, so none of them is."),
        ]],
        play: Some(play::code_block),
        ..NONE
    },
    Page {
        slug: "popover",
        title: "Popover",
        group: "Menus and dialogs",
        lead: "A small panel beside what opened it, to look at or change a few things.",
        plain: "plain_popover",
        import: "use lointain_ui::popover::{self, Popover};",
        item: "Popover",
        prefix: "popover_",
        when: &[
            "Use a popover for a few controls or facts about one thing in view, such as the page’s zoom.",
            "It asks nothing: a press elsewhere or Escape closes it. A question that has to be answered is a dialog.",
            "For a list of things to do, use a menu.",
            "A list inside that scrolls needs the same corners: `.clip_rounded(popover::RADIUS)`.",
        ],
        play: Some(play::popover),
        ..NONE
    },
    Page {
        slug: "menu",
        title: "Menu",
        group: "Menus and dialogs",
        lead: "A short list of things to do, which opens where it was asked for.",
        plain: "plain_menu",
        import: "use lointain_ui::menu::{self, MenuItem};",
        item: "MenuItem",
        prefix: "menu_",
        when: &[
            "Use a menu for what can be done to one thing: a tab, a folder, a link.",
            "Start with what people do most. Put what destroys something last, after a line.",
            "To pick a value rather than do something, use a dropdown: it is made of the same rows.",
        ],
        play: Some(play::menu),
        ..NONE
    },
    Page {
        slug: "right-click-menu",
        title: "Right-click menu",
        group: "Menus and dialogs",
        lead: "What can be done to one thing, over it, with the keys while it is open.",
        plain: "plain_right_click_menu",
        import: "use lointain_ui::behaviour::{Hit, Item, List, ListKeys, MENUS, Popup, is_chord};\nuse lointain_ui::menu::Menu;",
        item: "Menu",
        prefix: "right_click_menu_",
        when: &[
            "Use it for a menu that is asked for with a right click, over a tab, a page or a row.",
            "It takes the colour of the active Space by itself. A dropdown, which sits on a white card, stays white.",
            "Everything in it must be possible another way too: nobody has to find a right click.",
            "Keep one `ListKeys` for as long as it is open. `ListKeys::press` says what a key means, and the caller runs it.",
            "Up, Down, Tab and Shift Tab go round it, Home and End go to its ends. A letter goes to the row that starts with it, the same letter again to the next one, and letters close together are one word.",
            "Return and Space pick the lit row. Right goes into a row’s own menu, Left and Escape go back out.",
        ],
        play: Some(play::right_click_menu),
        ..NONE
    },
    Page {
        slug: "dialog",
        title: "Dialog",
        group: "Menus and dialogs",
        lead: "Asks a question that has to be answered first.",
        plain: "plain_dialog",
        import: "use lointain_ui::dialog::Dialog;",
        item: "Dialog",
        prefix: "dialog_",
        when: &[
            "Use a dialog before something that can’t be undone, or when an answer is needed to go on.",
            "When it can be undone, do it at once and offer Undo in a notice.",
            "Ask in the title, say what will happen under it, and name the answer on the button.",
        ],
        pairs: &[[
            ("do_ask_in_the_title", "The title asks, and the button says the same verb."),
            ("dont_ask_are_you_sure", "“Are you sure?” says nothing about what will happen."),
        ]],
        play: Some(play::dialog),
        ..NONE
    },
    Page {
        slug: "notice",
        title: "Notice",
        group: "Menus and dialogs",
        lead: "Says what just happened, offers to take it back, and goes away by itself.",
        plain: "plain_notice",
        import: "use lointain_ui::notice::Notice;",
        item: "Notice",
        prefix: "notice_",
        when: &[
            "Use a notice after something the person did, when they may not see its result or may want it back.",
            "Keep it to a few words and one action. It is gone in a few seconds, so nothing in it can be needed later.",
            "For something that stays wrong until it is fixed, use a message where the problem is.",
        ],
        play: Some(play::notice),
        ..NONE
    },
    Page {
        slug: "message",
        title: "Message",
        group: "Labels",
        lead: "A sentence in the page, right where it matters.",
        plain: "plain_message",
        import: "use lointain_ui::labels::Message;",
        item: "Message",
        prefix: "message_",
        when: &[
            "Use a message for something to know before going on, or a problem that stays until it is fixed.",
            "Say what is wrong and what to do about it.",
            "For something that just happened and needs no answer, use a notice.",
        ],
        pairs: &[[
            ("do_say_what_to_do", "Says what is wrong, with the way out beside it."),
            ("dont_only_say_error", "Says that something failed, but not what, or what to do."),
        ]],
        play: Some(play::message),
        ..NONE
    },
    Page {
        slug: "badge",
        title: "Badge",
        group: "Labels",
        lead: "A word or a number beside a name.",
        plain: "plain_badge",
        import: "use lointain_ui::labels::Badge;",
        item: "Badge",
        prefix: "badge_",
        when: &[
            "Use a badge for a count, a state, or the Space something belongs to.",
            "One or two words. A sentence is a message.",
            "Leave most of them quiet: a strong one only stands out when it is alone.",
        ],
        play: Some(play::badge),
        ..NONE
    },
    Page {
        slug: "dot",
        title: "Dot",
        group: "Labels",
        lead: "A Space’s colour, beside its name or in its place.",
        plain: "plain_dot",
        import: "use lointain_ui::labels::Dot;",
        item: "Dot",
        prefix: "dot_",
        when: &[
            "Use a dot to say which Space something belongs to. It has no other meaning.",
            "Where there is room, put the name beside it: not everyone tells two colours apart.",
            "In a badge or a dropdown, use its own `dot` option.",
        ],
        play: Some(play::dot),
        ..NONE
    },
    Page {
        slug: "key-cap",
        title: "Key cap",
        group: "Labels",
        lead: "A key to press, drawn as a key.",
        plain: "plain_key_cap",
        import: "use lointain_ui::bar;",
        prefix: "key_cap_",
        when: &[
            "Use a key cap where the keys are the point: the command bar’s foot, a list of shortcuts.",
            "Inside a button or a menu row, use its own `keys` option instead: plain text, so it does not compete with the words.",
        ],
        play: Some(play::key_cap),
        pieces: &["key_cap", "return_cap", "hint", "key_hint", "row_number"],
        ..NONE
    },
    Page {
        slug: "tab-row",
        title: "Tab row",
        group: "Tabs and lists",
        lead: "One page in the sidebar’s list.",
        plain: "plain_tab_row",
        import: "use lointain_ui::tab_row::TabRow;",
        item: "TabRow",
        prefix: "tab_row_",
        when: &[
            "Use it for anything that sits in the sidebar’s list: a tab, a kept link, a finished download.",
            "The row on screen is lifted. Only one is.",
            "Say how the page stands once, on the row. Its parts follow, and none can disagree with another.",
        ],
        play: Some(play::tab_row),
        pieces: &["tab_row::cell", "tab_row::pair", "page_icon", "keys_on"],
        ..NONE
    },
    Page {
        slug: "folder",
        title: "Folder",
        group: "Tabs and lists",
        lead: "Pages that belong together, under one name.",
        plain: "plain_folder",
        import: "use lointain_ui::folder_row::FolderRow;",
        item: "FolderRow",
        prefix: "folder_",
        when: &[
            "Use it for what is one errand: a trip, a recipe, a task given to an agent.",
            "Closed, it still says what it holds: the icons of its first pages, then how many more.",
        ],
        play: Some(play::folder),
        pieces: &["page_letter"],
        ..NONE
    },
    Page {
        slug: "tile",
        title: "Tile",
        group: "Tabs and lists",
        lead: "A page that is always there, as an icon only.",
        plain: "plain_tile",
        import: "use lointain_ui::pin_tile::PinTile;",
        item: "PinTile",
        prefix: "tile_",
        when: &["Use tiles for a handful of pages people know by their icon. With more than eight, a list is quicker to read."],
        play: Some(play::tile),
        pieces: &["pins", "pin_cell", "pin_tile::pair"],
        ..NONE
    },
    Page {
        slug: "space-dot",
        title: "Space dot",
        group: "Tabs and lists",
        lead: "A Space, known by its colour.",
        plain: "plain_space_dot",
        import: "use lointain_ui::space_dot::SpaceDot;",
        item: "SpaceDot",
        prefix: "space_dot_",
        when: &[
            "Use it where the Spaces stand side by side, in a horizontal list. Beside a Space’s name, a plain dot is enough.",
            "Give its button the Space’s name: a colour says nothing to a screen reader.",
        ],
        play: Some(play::space_dot),
        ..NONE
    },
    Page {
        slug: "horizontal-list",
        title: "Horizontal list",
        group: "Tabs and lists",
        lead: "One line of small things, with arrows and a swipe to reach those that don’t fit.",
        plain: "plain_horizontal_list",
        import: "use lointain_ui::horizontal_list::{Fit, HorizontalList, ListScroll};",
        item: "HorizontalList",
        prefix: "horizontal_list_",
        when: &[
            "Use it for things of one size that people know at a glance, in a place one line high: the dots of the Spaces, the icons of the extensions.",
            "An arrow shows the next full set. A swipe slides the row under the fingers, which then rests on whole things, never on a cut one. Past an end it gives a little and springs back.",
            "It is for looking around. Give another way to go straight to one, such as a list with names or the command bar.",
            "Let Left, Right, Home and End walk the items: `item_for_key` says which one is next, `reveal` brings it into view, and `keep_focus` holds the keys on the list when their item is swiped away.",
            "Keep one `ListScroll` for each list, call its `rest` in the app’s `poll` so a swipe settles, and `reveal` an item when something else selects it.",
            "Everything fits: no arrows, nothing to scroll. It is then a plain row.",
        ],
        pairs: &[[
            ("do_known_at_a_glance", "Marks people know by their colour or shape, any number of them."),
            ("dont_hide_a_choice", "A few named options, with one of them hidden. A segmented control shows them all."),
        ]],
        play: Some(play::horizontal_list),
        pieces: &["arrow", "window"],
        ..NONE
    },
    Page {
        slug: "result-row",
        title: "Result row",
        group: "Tabs and lists",
        lead: "One thing the command bar found, and what Return does with it.",
        plain: "plain_result_row",
        import: "use lointain_ui::result_row::ResultRow;",
        item: "ResultRow",
        prefix: "result_row_",
        when: &[
            "Use it for a list that is moved through with the arrow keys and answered with Return.",
            "Only the selected row says what Return does. Give it every part all the same: each knows when it shows.",
        ],
        play: Some(play::result_row),
        ..NONE
    },
    Page {
        slug: "horizon",
        title: "Horizon",
        group: "Foundations",
        lead: "What says “this is Lointain”: a ring, a serif and a far landscape. Each place has its volume.",
        when: &[
            "Find the place in the list first. It may use what its row has, and nothing more.",
            "A new place starts quiet: the ring by its name, the serif in its first title.",
            "One title in the serif on a page. The board has no page title, so each path’s name takes it. Labels, buttons and words to read stay in Inter.",
            "Draw the ring with `horizon::mark`, in the colour of the words beside it. It never takes a Space’s colour.",
        ],
        sections: Some(foundations::horizon),
        pieces: &["horizon::mark", "horizon::wordmark"],
        ..NONE
    },
    Page {
        slug: "colour",
        title: "Colour",
        group: "Foundations",
        lead: "Near-black on white. Colour comes from the Space, and from nothing else.",
        when: &[
            "Take a colour from `Look` by what it is for, never as a hex value: the two looks then both work.",
            "Red is for what destroys something. It is not for getting attention.",
            "Words need a contrast of at least 4.5 on what is behind them. The numbers above are measured.",
        ],
        sections: Some(foundations::colour),
        ..NONE
    },
    Page {
        slug: "type",
        title: "Type",
        group: "Foundations",
        lead: "One family in a few sizes, and a serif for a page’s first title. Weight does more than size.",
        when: &["Use one of the named styles. When none fits, `Look::font` takes a size and a weight.", "Write labels as sentences: a capital for the first word only."],
        sections: Some(foundations::kind),
        ..NONE
    },
    Page {
        slug: "shape",
        title: "Shape",
        group: "Foundations",
        lead: "Corners, sizes and shadows, from the smallest control to the whole page.",
        when: &["The further something floats over the page, the rounder its corners and the wider its shadow.", "Controls in one row have one height."],
        sections: Some(foundations::shape),
        ..NONE
    },
    Page {
        slug: "icons",
        title: "Icons",
        group: "Foundations",
        lead: "One set, drawn with one line. Press an icon to copy its name.",
        when: &["Use an icon people know, or put words beside it.", "One icon means one thing everywhere: the box is always Let go, the bin always Delete."],
        sections: Some(foundations::icons),
        ..NONE
    },
];

/// Every page with its place in `ALL`, in the order of the side menu: Foundations first. `ALL`
/// itself starts with the page the docs open on.
pub fn in_menu() -> impl Iterator<Item = (usize, &'static Page)> {
    let part = |first: bool| ALL.iter().enumerate().filter(move |(_, p)| (p.group == "Foundations") == first);
    part(true).chain(part(false))
}

/// The slug part of a path or full URL, with any query or fragment stripped.
pub fn slug_from_url(url: &str) -> &str {
    let without_frag = url.split('#').next().unwrap_or(url);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    let path = without_query.strip_prefix("http://").or_else(|| without_query.strip_prefix("https://")).and_then(|rest| rest.find('/').map(|i| &rest[i..])).unwrap_or(without_query);
    path.trim_end_matches('/').rsplit('/').next().unwrap_or("").trim_end_matches(".html")
}

/// The page at an address such as `/switch.html`, `/switch`, or `https://host/switch.html#try`;
/// the first one for any other.
pub fn at(path: &str) -> usize {
    let slug = slug_from_url(path);
    ALL.iter().position(|p| p.slug == slug).unwrap_or(0)
}

/// The page title shown in the browser tab and window bar.
pub fn title_for(page: usize) -> String {
    let title = ALL.get(page).unwrap_or(&ALL[0]).title;
    format!("{title} · Lointain components")
}
