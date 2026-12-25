//! Every page, and what is written by hand on it: when to use the component, and a pair of examples
//! to follow and to avoid. The rest is read from the code.

use crate::play;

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
    /// The examples whose names start with this are its own.
    pub prefix: &'static str,
    pub when: &'static [&'static str],
    /// An example to follow and one to avoid, and why.
    pub pairs: &'static [[(&'static str, &'static str); 2]],
    pub play: play::View,
}

pub const ALL: &[Page] = &[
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
        play: play::button,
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
        play: play::icon_button,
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
        play: play::switch,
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
        play: play::segmented,
    },
    Page {
        slug: "dropdown",
        title: "Dropdown",
        group: "Inputs",
        lead: "Picks one option from a list that opens when it is pressed.",
        plain: "plain_dropdown",
        import: "use lointain_ui::dropdown::{Dropdown, OpenMenu, MENUS};",
        item: "Dropdown",
        prefix: "dropdown_",
        when: &[
            "Use a dropdown for more than five options, for long names, or for a list that can grow, such as Spaces.",
            "For two to five short options, use a segmented control: nothing is hidden.",
            "Keep one `OpenMenu` for the whole window, so opening one dropdown closes the other. Give the window's root `.overlay_target(MENUS)`, where the menu floats.",
        ],
        pairs: &[[
            ("do_a_list_that_grows", "A list that can grow, with the picked option in view."),
            ("dont_hide_two_options", "Two short options: the other one is hidden for no reason."),
        ]],
        play: play::dropdown,
    },
    Page {
        slug: "text-field",
        title: "Text field",
        group: "Inputs",
        lead: "One line of text to type into.",
        plain: "plain_field",
        import: "use lointain_ui::field::Field;",
        item: "Field",
        prefix: "field_",
        when: &[
            "Use a text field for something only the person knows: a name, an address, words to search for.",
            "When the answer is one of a known list, use a dropdown or a segmented control.",
            "Put a label above or before the field. The placeholder goes away as soon as someone types.",
        ],
        pairs: &[[
            ("do_label_the_field", "A label that stays, and an example of what to type."),
            ("dont_only_a_placeholder", "Only a placeholder: once something is typed, nothing says what the field is for."),
        ]],
        play: play::field,
    },
];

/// The page at an address such as `/switch.html` or `/switch`; the first one for any other.
pub fn at(path: &str) -> usize {
    let slug = path.rsplit('/').next().unwrap_or("").trim_end_matches(".html");
    ALL.iter().position(|p| p.slug == slug).unwrap_or(0)
}
