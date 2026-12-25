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
            "For more options, or long names, use a menu.",
            "To turn something on or off, use a switch.",
        ],
        pairs: &[[
            ("do_a_few_short_options", "A few options, a word or two each."),
            ("dont_say_on_and_off", "On and Off as options: that is a switch."),
        ]],
        play: play::segmented,
    },
];

/// The page at an address such as `/switch.html` or `/switch`; the first one for any other.
pub fn at(path: &str) -> usize {
    let slug = path.rsplit('/').next().unwrap_or("").trim_end_matches(".html");
    ALL.iter().position(|p| p.slug == slug).unwrap_or(0)
}
