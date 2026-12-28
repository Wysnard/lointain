//! "Try it": the component with a control for each thing it can be, and the code that makes it as it
//! is now.

use lointain_ui::bar;
use lointain_ui::behaviour::{Hit, Item, List, ListKeys, MENUS, Popup};
use lointain_ui::button::{Button, IconButton, Size, Variant};
use lointain_ui::card::{Card, ControlRow, EmptyState};
use lointain_ui::code::{CodeBlock, Lang};
use lointain_ui::color_picker::{ColorPicker, Picked, Swatch};
use lointain_ui::dropdown::{Choice, Dropdown};
use lointain_ui::field::{Field, TextArea};
use lointain_ui::dialog::Dialog;
use lointain_ui::folder_row::{self, FolderRow, PEEK_ICON};
use lointain_ui::horizontal_list::{Fit, HorizontalList, ListScroll};
use lointain_ui::inputs::{Checkbox, Segmented, Switch};
use lointain_ui::labels::{Badge, Dot, Message};
use lointain_ui::menu::{self, Menu, MenuItem};
use lointain_ui::notice::Notice;
use lointain_ui::pin_tile::PinTile;
use lointain_ui::popover::Popover;
use lointain_ui::result_row::ResultRow;
use lointain_ui::sidebar;
use lointain_ui::space_dot::{self, SPACE_SIDE, SpaceDot};
use lointain_ui::tab_row::TabRow;
use lointain_ui::window_buttons::WindowButtons;
use lointain_ui::{Look, color, icons};
use rune::{Cursor, El, KeyEvent, TextEdit, Tx, col, icon, row, text};

use crate::{Docs, pages};
use crate::live_bar::{self, LiveBar};
use crate::live_pill::{self, LivePill};
use crate::live_side::{self, LiveSide};
use crate::live_wizard::{self, LiveWizard};
use crate::parts::{self, Width};

pub const NAME: &str = "play";

/// The live component, the code that makes it, and its controls.
pub struct Shown {
    live: El,
    code: String,
    choices: Vec<El>,
    switches: Vec<El>,
}

pub type View = fn(&Docs, &Look) -> Shown;
pub type Live = fn(&Docs, &Look, Width) -> El;

#[derive(Default)]
pub struct Play {
    /// The page's own choice when not picked: `None`.
    variant: Option<Variant>,
    size: Size,
    danger: bool,
    disabled: bool,
    icon: bool,
    keys: bool,
    small: bool,
    open: bool,
    pub on: bool,
    stretch: bool,
    icons: bool,
    many: bool,
    pub side: &'static str,
    browser: String,
    typed: TextEdit,
    pub colour: Picked,
    pub kept: String,
    error: bool,
    /// The right-click menu's keys, while it is open.
    context: Option<ListKeys>,
    pub presses: u32,
    /// The lines of its code that the last change wrote.
    pub lit: Vec<usize>,
    pub bar: LiveBar,
    pub side_bar: LiveSide,
    pub pill: LivePill,
    pub wizard: LiveWizard,
    pub list: ListScroll,
}

/// A call chain, a line for each call that is on.
fn chain(first: String, calls: &[(bool, &str)]) -> String {
    calls.iter().filter(|c| c.0).fold(first, |code, (_, call)| format!("{code}\n    {call}"))
}

// ---- Controls -----------------------------------------------------------------------------------

fn named(l: &Look, name: &str, control: El) -> El {
    let words = text(name.to_string()).font(l.font(13.0, 450.0)).color(l.muted_foreground).w(76.0).shrink_by(0.0);
    row().gap(12.0).h(34.0).center_y().child(words).child(control)
}

/// Changes the preview, and lights the lines of its code that are new.
fn change(s: &mut Docs, f: impl FnOnce(&mut Play)) {
    let code = |s: &Docs| pages::ALL[s.page].play.map_or(String::new(), |shown| shown(s, &s.look()).code);
    let before = code(s);
    f(&mut s.play);
    s.play.lit = new_lines(&before, &code(s));
}

/// The lines of `after` that `before` does not have, counted from 1.
fn new_lines(before: &str, after: &str) -> Vec<usize> {
    (1..).zip(after.lines()).filter(|(_, line)| !before.lines().any(|b| b == *line)).map(|(n, _)| n).collect()
}

fn flip(l: &Look, name: &'static str, on: bool, f: fn(&mut Play)) -> El {
    let control = Switch::new(l, name).on(on).press(move |s: &mut Docs, _: &mut Tx| change(s, f));
    named(l, name, control.key(format!("play-{}", name.to_lowercase())))
}

fn variant(l: &Look, now: Variant) -> El {
    let now = match now {
        Variant::Primary => "primary",
        Variant::Secondary => "secondary",
        Variant::Quiet => "quiet",
    };
    let options = [("primary", "Primary"), ("secondary", "Secondary"), ("quiet", "Quiet")];
    named(l, "Variant", Segmented::new(l, "play-variant").options(options).current(now).pick(|s: &mut Docs, v, _| {
        let now = match v {
            "primary" => Variant::Primary,
            "quiet" => Variant::Quiet,
            _ => Variant::Secondary,
        };
        change(s, |p| p.variant = Some(now));
    }))
}

/// `live`, and how many times it was pressed.
fn counted(l: &Look, live: El, presses: u32) -> El {
    let said = match presses {
        0 => "Press it".to_string(),
        1 => "Pressed once".to_string(),
        n => format!("Pressed {n} times"),
    };
    row().gap(16.0).center_y().child(live).child(text(said).key("play-said").role("status").font(l.font(13.0, 400.0)).color(l.muted_foreground))
}

fn press(s: &mut Docs, _: &mut Tx) {
    s.play.presses += 1;
}

// ---- One for each page --------------------------------------------------------------------------

pub fn button(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let now = p.variant.unwrap_or(Variant::Primary);
    let (words, glyph, glyph_code) = if p.danger { ("Delete", &icons::TRASH, ".icon(&icons::TRASH)") } else { ("Copy link", &icons::COPY, ".icon(&icons::COPY)") };
    let mut b = Button::new(l, words).size(p.size).variant(now).disabled(p.disabled);
    if p.danger {
        b = b.danger();
    }
    if p.icon {
        b = b.icon(glyph);
    }
    if p.keys {
        b = b.keys("⇧⌘C");
    }
    Shown {
        live: counted(l, b.press(press).key("play-live"), p.presses),
        code: chain(format!("Button::new(l, {words:?})"), &[
            (p.size == Size::Small, ".small()"),
            (p.size == Size::Large, ".large()"),
            (now == Variant::Primary, ".primary()"),
            (now == Variant::Quiet, ".quiet()"),
            (p.danger, ".danger()"),
            (p.icon, glyph_code),
            (p.keys, ".keys(\"⇧⌘C\")"),
            (p.disabled, ".disabled(true)"),
            (true, ".press(run)"),
        ]),
        choices: vec![sizes(l, p.size), variant(l, now)],
        switches: vec![
            flip(l, "Destructive", p.danger, |p| p.danger = !p.danger),
            flip(l, "Icon", p.icon, |p| p.icon = !p.icon),
            flip(l, "Disabled", p.disabled, |p| p.disabled = !p.disabled),
            flip(l, "Shortcut", p.keys, |p| p.keys = !p.keys),
        ],
    }
}

pub fn icon_button(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let now = p.variant.unwrap_or(Variant::Quiet);
    let (glyph, first) = if p.danger { (&icons::TRASH, "IconButton::new(l, &icons::TRASH, \"Delete\")") } else { (&icons::RELOAD, "IconButton::new(l, &icons::RELOAD, \"Reload\")") };
    let mut b = IconButton::new(l, glyph, if p.danger { "Delete" } else { "Reload" }).variant(now).open(p.open).disabled(p.disabled);
    if p.small {
        b = b.small();
    }
    if p.danger {
        b = b.danger();
    }
    Shown {
        live: counted(l, b.press(press).key("play-live"), p.presses),
        code: chain(first.into(), &[
            (p.small, ".small()"),
            (now == Variant::Primary, ".variant(Variant::Primary)"),
            (now == Variant::Secondary, ".secondary()"),
            (p.danger, ".danger()"),
            (p.open, ".open(true)"),
            (p.disabled, ".disabled(true)"),
            (true, ".press(run)"),
        ]),
        choices: vec![variant(l, now)],
        switches: vec![
            flip(l, "Small", p.small, |p| p.small = !p.small),
            flip(l, "Open", p.open, |p| p.open = !p.open),
            flip(l, "Destructive", p.danger, |p| p.danger = !p.danger),
            flip(l, "Disabled", p.disabled, |p| p.disabled = !p.disabled),
        ],
    }
}

pub fn window_buttons(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    Shown {
        live: counted(l, WindowButtons::new(l, press, press).small(p.small).view().key("play-live"), p.presses),
        code: chain("WindowButtons::new(l, close, leave)".into(), &[(p.small, ".small(true)"), (true, ".view()")]),
        choices: vec![],
        switches: vec![flip(l, "Small", p.small, |p| p.small = !p.small)],
    }
}

pub fn switch(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let live = Switch::new(l, "Swipe between Spaces").on(p.on).disabled(p.disabled).press(|s: &mut Docs, _| s.play.on = !s.play.on);
    let said = text(if p.on { "On" } else { "Off" }).key("play-said").role("status").font(l.font(13.0, 400.0)).color(l.muted_foreground);
    Shown {
        live: row().gap(16.0).center_y().child(live.key("play-live")).child(said),
        code: chain("Switch::new(l, \"Swipe between Spaces\")".into(), &[(p.on, ".on(true)"), (p.disabled, ".disabled(true)"), (true, ".press(flip)")]),
        choices: vec![],
        switches: vec![flip(l, "Disabled", p.disabled, |p| p.disabled = !p.disabled)],
    }
}

pub fn segmented(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let few = [("low", "Low"), ("high", "High")];
    let all = [("none", "None"), ("low", "Low"), ("medium", "Medium"), ("high", "High")];
    let options = if p.many { &all[..] } else { &few[..] };
    let now = if options.iter().any(|o| o.0 == p.side) { p.side } else { "low" };
    let glyphs: &[(&'static rune::Icon, &str)] = if p.many {
        &[(&icons::GLASS_NONE, "GLASS_NONE"), (&icons::GLASS_LOW, "GLASS_LOW"), (&icons::GLASS_MEDIUM, "GLASS_MEDIUM"), (&icons::GLASS_HIGH, "GLASS_HIGH")]
    } else {
        &[(&icons::GLASS_LOW, "GLASS_LOW"), (&icons::GLASS_HIGH, "GLASS_HIGH")]
    };
    let glyphs = if p.icons { glyphs } else { &[] };
    let live = Segmented::new(l, "play-live").options(options.iter().copied()).icons(glyphs.iter().map(|g| g.0)).current(now).stretch(p.stretch).disabled(p.disabled).pick(|s: &mut Docs, v, _| s.play.side = v);
    let listed = options.iter().map(|(v, w)| format!("({v:?}, {w:?})")).collect::<Vec<_>>().join(", ");
    let shown = format!(".icons([{}])", glyphs.iter().map(|g| format!("&icons::{}", g.1)).collect::<Vec<_>>().join(", "));
    let (listed, current) = (format!(".options([{listed}])"), format!(".current({now:?})"));
    Shown {
        live: if p.stretch { row().w_full().max_w(300.0).child(live) } else { live },
        code: chain("Segmented::new(l, \"glass\")".into(), &[(true, &listed), (p.icons, &shown), (true, &current), (p.stretch, ".stretch(true)"), (p.disabled, ".disabled(true)"), (true, ".pick(set)")]),
        choices: vec![],
        switches: vec![
            flip(l, "4 options", p.many, |p| p.many = !p.many),
            flip(l, "Icons", p.icons, |p| p.icons = !p.icons),
            flip(l, "Stretched", p.stretch, |p| p.stretch = !p.stretch),
            flip(l, "Disabled", p.disabled, |p| p.disabled = !p.disabled),
        ],
    }
}

/// Small, Medium or Large.
fn sizes(l: &Look, now: Size) -> El {
    let word = match now {
        Size::Small => "small",
        Size::Medium => "medium",
        Size::Large => "large",
    };
    named(l, "Size", Segmented::new(l, "play-size").options([("small", "Small"), ("medium", "Medium"), ("large", "Large")]).current(word).pick(|s: &mut Docs, v, _| {
        let now = match v {
            "small" => Size::Small,
            "large" => Size::Large,
            _ => Size::Medium,
        };
        change(s, |p| p.size = now);
    }))
}

/// The call that sets a size other than the usual one.
fn size_call(size: Size) -> (bool, &'static str) {
    (size != Size::Medium, if size == Size::Small { ".small()" } else { ".size(Size::Large)" })
}

pub fn dropdown(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let all = [("safari", "Safari", "#0A84FF"), ("chrome", "Chrome", "#34A853"), ("firefox", "Firefox", "#FF7139"), ("arc", "Arc", "#FF536A"), ("brave", "Brave", "#FB542B"), ("edge", "Edge", "#0C8CE9")];
    let options = all.map(|(v, w, c)| if p.icon { Choice::new(v, w).dot(color(c)) } else { Choice::new(v, w) });
    let live = Dropdown::new(l, "play-live", "Browser")
        .options(options)
        .current(&p.browser)
        .size(p.size)
        .disabled(p.disabled)
        .open(&s.menu)
        .pick(|s: &mut Docs| &mut s.menu, |s: &mut Docs, v, _| s.play.browser = v.into());
    let current = format!(".current({:?})", p.browser);
    Shown {
        live,
        code: chain("Dropdown::new(l, \"browser\", \"Browser\")".into(), &[
            (true, ".options(browsers)"),
            (!p.browser.is_empty(), &current),
            size_call(p.size),
            (p.disabled, ".disabled(true)"),
            (true, ".open(&s.menu)"),
            (true, ".pick(|s| &mut s.menu, set)"),
        ]),
        choices: vec![sizes(l, p.size)],
        switches: vec![flip(l, "Dots", p.icon, |p| p.icon = !p.icon), flip(l, "Disabled", p.disabled, |p| p.disabled = !p.disabled)],
    }
}

pub fn field(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let mut f = Field::new(l, "play-live", "Search", &p.typed).placeholder("Type here").size(p.size).error(p.error).disabled(p.disabled);
    if p.icon {
        f = f.icon(&icons::SEARCH);
    }
    Shown {
        live: f.edit(|s: &mut Docs| &mut s.play.typed).w(240.0),
        code: chain("Field::new(l, \"search\", \"Search\", &s.search)".into(), &[
            (true, ".placeholder(\"Type here\")"),
            size_call(p.size),
            (p.icon, ".icon(&icons::SEARCH)"),
            (p.error, ".error(true)"),
            (p.disabled, ".disabled(true)"),
            (true, ".edit(|s| &mut s.search)"),
        ]),
        choices: vec![sizes(l, p.size)],
        switches: vec![
            flip(l, "Icon", p.icon, |p| p.icon = !p.icon),
            flip(l, "Error", p.error, |p| p.error = !p.error),
            flip(l, "Disabled", p.disabled, |p| p.disabled = !p.disabled),
        ],
    }
}

pub fn text_area(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let lines = if p.many { 5 } else { 3 };
    let a = TextArea::new(l, "play-live", "Your words", &p.typed)
        .placeholder("What happened?")
        .lines(lines)
        .error(p.error)
        .disabled(p.disabled);
    Shown {
        live: a.edit(|s: &mut Docs| &mut s.play.typed).w(300.0),
        code: chain("TextArea::new(l, \"note\", \"Your words\", &s.note)".into(), &[
            (true, ".placeholder(\"What happened?\")"),
            (p.many, ".lines(5)"),
            (p.error, ".error(true)"),
            (p.disabled, ".disabled(true)"),
            (true, ".edit(|s| &mut s.note)"),
        ]),
        choices: vec![],
        switches: vec![
            flip(l, "5 lines", p.many, |p| p.many = !p.many),
            flip(l, "Error", p.error, |p| p.error = !p.error),
            flip(l, "Disabled", p.disabled, |p| p.disabled = !p.disabled),
        ],
    }
}

pub fn color_picker(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let mut c = ColorPicker::new(l, "play-live", "Colour", &p.colour).width(if p.stretch { 290.0 } else { 230.0 }).disabled(p.disabled);
    if !p.keys {
        c = c.apply("Apply", |s: &mut Docs, hex, _| s.play.kept = hex.into());
    }
    let live = c.on_escape(|s: &mut Docs, _| s.play.colour = Picked::default()).edit(|s: &mut Docs| &mut s.play.colour);
    let said = match (p.keys, p.kept.as_str()) {
        (true, _) => format!("Now {}", p.colour.hex()),
        (_, "") => "Nothing applied".into(),
        (_, hex) => format!("Applied {hex}"),
    };
    let said = text(said).key("play-said").role("status").font(l.font(13.0, 400.0)).color(l.muted_foreground);
    Shown {
        live: col().gap(12.0).child(live).child(said),
        code: chain("ColorPicker::new(l, \"colour\", \"Colour\", &s.colour)".into(), &[
            (p.stretch, ".width(290.0)"),
            (p.disabled, ".disabled(true)"),
            (!p.keys, ".apply(\"Apply\", keep)"),
            (true, ".on_escape(start_again)"),
            (true, ".edit(|s| &mut s.colour)"),
        ]),
        choices: vec![],
        switches: vec![
            flip(l, "Apply", !p.keys, |p| p.keys = !p.keys),
            flip(l, "Wider", p.stretch, |p| p.stretch = !p.stretch),
            flip(l, "Disabled", p.disabled, |p| p.disabled = !p.disabled),
        ],
    }
}

pub fn swatch(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let few = [("blue", "Blue", "#8FB3E6"), ("pink", "Pink", "#E7A3B1"), ("green", "Green", "#8CCB9B")];
    let now = few.iter().any(|c| c.0 == p.side) || p.side == "any";
    let now = if now { p.side } else { "blue" };
    let one = |key: &'static str, b: Swatch| b.large(p.many).named(p.keys).on(now == key).press(move |s: &mut Docs, _| s.play.side = key).key(format!("play-live-{key}"));
    let mut live = few.iter().fold(row().role("radiogroup").label("Colour").gap(8.0).flex_wrap(), |r, &(key, name, hex)| r.child(one(key, Swatch::new(l, name, color(hex)))));
    if !p.icon {
        live = live.child(one("any", Swatch::new(l, "Any colour", color("#F2A65A")).any(true).open(p.open)));
    }
    let picked = few.iter().find(|c| c.0 == now).map_or("Any colour", |c| c.1);
    let any = picked == "Any colour";
    let mut switches = vec![flip(l, "Any", !p.icon, |p| {
        p.icon = !p.icon;
        p.side = "blue";
    }), flip(l, "Large", p.many, |p| p.many = !p.many), flip(l, "Named", p.keys, |p| p.keys = !p.keys)];
    if !p.icon {
        switches.push(flip(l, "Open", p.open, |p| p.open = !p.open));
    }
    Shown {
        live,
        code: chain(format!("Swatch::new(l, {picked:?}, colour)"), &[(p.many, ".large(true)"), (p.keys, ".named(true)"), (any, ".any(true)"), (any && p.open, ".open(true)"), (true, ".on(true)"), (true, ".press(pick)")]),
        choices: vec![],
        switches,
    }
}

pub fn checkbox(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let live = Checkbox::new(l, "Hiking routes").on(p.on).disabled(p.disabled).press(|s: &mut Docs, _| s.play.on = !s.play.on);
    let words = text("Hiking routes").font(l.font(13.5, 500.0)).color(l.foreground);
    Shown {
        live: row().gap(12.0).center_y().child(live.key("play-live")).child(words),
        code: chain("Checkbox::new(l, \"Hiking routes\")".into(), &[(p.on, ".on(true)"), (p.disabled, ".disabled(true)"), (true, ".press(tick)")]),
        choices: vec![],
        switches: vec![flip(l, "Disabled", p.disabled, |p| p.disabled = !p.disabled)],
    }
}

pub fn menu(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let (words, glyph, code) = if p.danger { ("Delete", &icons::TRASH, ".icon(&icons::TRASH)") } else { ("Keep", &icons::BOOKMARK, ".icon(&icons::BOOKMARK)") };
    let item = MenuItem::new(l, words).icon(glyph).keys(if p.keys { "⌘D" } else { "" }).checked(p.on).submenu(p.many).danger(p.danger).disabled(p.disabled);
    let rest = MenuItem::new(l, "Copy link").icon(&icons::LINK).press(press);
    let card = menu::card(l, vec![rest, item.press(press).key("play-live")], None).label("A tab").w(220.0);
    Shown {
        live: counted(l, card, p.presses),
        code: chain(format!("MenuItem::new(l, {words:?})"), &[
            (true, code),
            (p.keys, ".keys(\"⌘D\")"),
            (p.on, ".checked(true)"),
            (p.many, ".submenu(true)"),
            (p.danger, ".danger(true)"),
            (p.disabled, ".disabled(true)"),
            (true, ".press(run)"),
        ]),
        choices: vec![],
        switches: vec![
            flip(l, "Shortcut", p.keys, |p| p.keys = !p.keys),
            flip(l, "Checked", p.on, |p| p.on = !p.on),
            flip(l, "Leads on", p.many, |p| p.many = !p.many),
            flip(l, "Destructive", p.danger, |p| p.danger = !p.danger),
            flip(l, "Disabled", p.disabled, |p| p.disabled = !p.disabled),
        ],
    }
}

/// Two rows for a card to hold.
fn two_rows(s: &Docs, l: &Look) -> [El; 2] {
    [
        ControlRow::new(l, "Show the sidebar").control(Switch::new(l, "Show the sidebar").on(!s.play.on).press(|s: &mut Docs, _| s.play.on = !s.play.on).key("play-live")),
        ControlRow::new(l, "Setup").control(Button::new(l, "Run again").small().press(press)),
    ]
}

pub fn card(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let mut c = Card::new(l).inset(p.small).error(p.error);
    if !p.icon {
        c = c.title("Startup");
    }
    let c = if p.open { c.rows(two_rows(s, l).map(|r| r.px(14.0).py(10.0))) } else { c.children(two_rows(s, l)) };
    Shown {
        live: row().w_full().max_w(380.0).child(c.view()),
        code: chain("Card::new(l)".into(), &[
            (!p.icon, ".title(\"Startup\")"),
            (p.small, ".inset(true)"),
            (p.error, ".error(true)"),
            (p.open, ".rows([sidebar, setup])"),
            (!p.open, ".children([sidebar, setup])"),
            (true, ".view()"),
        ]),
        choices: vec![],
        switches: vec![
            // A list has its title above the card, not in it.
            flip(l, "Title", !p.icon, |p| {
                p.icon = !p.icon;
                p.open = false;
            }),
            flip(l, "List", p.open, |p| {
                p.open = !p.open;
                p.icon = p.open;
            }),
            flip(l, "Inset", p.small, |p| p.small = !p.small),
            flip(l, "Error", p.error, |p| p.error = !p.error),
        ],
    }
}

pub fn control_row(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let mut r = ControlRow::new(l, "Swipe between Spaces").stacked(p.stretch);
    if !p.icon {
        r = r.note("Two fingers sideways on the sidebar.");
    }
    let switch = Switch::new(l, "Swipe between Spaces").on(p.on).press(|s: &mut Docs, _| s.play.on = !s.play.on).key("play-live");
    Shown {
        live: row().w_full().max_w(400.0).child(r.control(switch)),
        code: chain("ControlRow::new(l, \"Swipe between Spaces\")".into(), &[
            (!p.icon, ".note(\"Two fingers sideways on the sidebar.\")"),
            (p.stretch, ".stacked(true)"),
            (true, ".control(switch)"),
        ]),
        choices: vec![],
        switches: vec![flip(l, "Note", !p.icon, |p| p.icon = !p.icon), flip(l, "Stacked", p.stretch, |p| p.stretch = !p.stretch)],
    }
}

pub fn empty_state(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let mut e = EmptyState::new(l, "No pages found").compact(p.small);
    if !p.icon {
        e = e.icon(&icons::SEARCH);
    }
    if p.many {
        e = e.words("Try another word, or look at every day.");
    }
    if !p.keys {
        e = e.actions([Button::new(l, "Clear search").press(press).key("play-live")]);
    }
    Shown {
        live: e.view(),
        code: chain("EmptyState::new(l, \"No pages found\")".into(), &[
            (!p.icon, ".icon(&icons::SEARCH)"),
            (p.many, ".words(\"Try another word, or look at every day.\")"),
            (p.small, ".compact(true)"),
            (!p.keys, ".actions([clear])"),
            (true, ".view()"),
        ]),
        choices: vec![],
        switches: vec![
            flip(l, "Icon", !p.icon, |p| p.icon = !p.icon),
            flip(l, "Words", p.many, |p| p.many = !p.many),
            flip(l, "Button", !p.keys, |p| p.keys = !p.keys),
            flip(l, "Compact", p.small, |p| p.small = !p.small),
        ],
    }
}

/// What the code block of the page shows, in each language: its name, its lines, the one to light.
pub const RUST: &str = "/// Opens a page in a tab of its own.\npub fn open(&mut self, url: &str) -> TabId {\n    let id = self.next_id();\n    self.tabs.push(Tab::new(id, url));\n    self.active = Some(id); // the one on screen\n    id\n}";
const TOML: &str = "# How long a tab waits before it sleeps.\n[tabs]\nsleep_after = 30 # minutes\nrestore = true\n\n[search]\nname = \"DuckDuckGo\"\nurl = \"https://duckduckgo.com/?q={}\"\n\n[font]\nfamily = \"Inter\"";
const SHELL: &str = "# The docs, built and opened here.\nscripts/docs.sh --web\ncd target/docs-web/site\npython3 -m http.server 8000 &\nopen \"http://localhost:8000\"";
const LIVE: &str = "play-live";

pub fn code_block(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let (now, lang, name, code, line) = match p.side {
        "toml" => ("toml", Lang::Toml, "config.toml", TOML, 3),
        "shell" => ("shell", Lang::Shell, "Terminal", SHELL, 2),
        _ => ("rust", Lang::Rust, "tabs.rs", RUST, 4),
    };
    let mut b = CodeBlock::new(l, LIVE, code).lang(lang).numbers(p.many);
    if !p.icon {
        b = b.title(name);
    }
    if !p.on {
        b = b.lit(&[line]);
    }
    if p.small {
        b = b.fold(3, s.code.contains(LIVE), |s: &mut Docs, _| s.unfold(LIVE));
    }
    if !p.keys {
        b = b.copy(s.copied == Some(LIVE), |s: &mut Docs, done| s.copied = done.then_some(LIVE));
    }
    let (lang_call, title, lit) = (format!(".lang(Lang::{lang:?})"), format!(".title({name:?})"), format!(".lit(&[{line}])"));
    let languages = Segmented::new(l, "play-language").options([("rust", "Rust"), ("toml", "TOML"), ("shell", "Shell")]).current(now).pick(|s: &mut Docs, v, _| change(s, |p| p.side = v));
    Shown {
        live: b.view(),
        code: chain("CodeBlock::new(l, \"open\", code)".into(), &[
            (lang != Lang::Rust, &lang_call),
            (!p.icon, &title),
            (p.many, ".numbers(true)"),
            (!p.on, &lit),
            (p.small, ".fold(3, s.open, |s: &mut State, _| s.open = !s.open)"),
            (!p.keys, ".copy(s.copied, |s: &mut State, done| s.copied = done)"),
            (true, ".view()"),
        ]),
        choices: vec![named(l, "Language", languages)],
        switches: vec![
            flip(l, "Title", !p.icon, |p| p.icon = !p.icon),
            flip(l, "Numbers", p.many, |p| p.many = !p.many),
            flip(l, "Lit line", !p.on, |p| p.on = !p.on),
            flip(l, "Folded", p.small, |p| p.small = !p.small),
            flip(l, "Copy button", !p.keys, |p| p.keys = !p.keys),
        ],
    }
}

pub fn popover(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let percent = 100 + p.presses.min(20) * 10;
    let body = row().padding(8.0).gap(2.0).center_y()
        .child(IconButton::new(l, &icons::MINUS, "Zoom out").disabled(percent == 100).press(|s: &mut Docs, _| s.play.presses = s.play.presses.min(20).saturating_sub(1)).key("play-less"))
        .child(row().w(52.0).center().child(text(format!("{percent}%")).key("play-said").role("status").font(l.font(13.0, 550.0)).color(l.foreground)))
        .child(IconButton::new(l, &icons::PLUS, "Zoom in").disabled(percent == 300).press(press).key("play-live"));
    Shown {
        live: Popover::new(l, "Page zoom").body(body).view(),
        code: chain("Popover::new(l, \"Page zoom\")".into(), &[(true, ".body(zoom_buttons)"), (true, ".view()")]),
        choices: vec![],
        switches: vec![],
    }
}

pub fn dot(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let size = if p.many { 12.0 } else { 8.0 };
    let name = text("Italy trip").font(l.font(13.0, 500.0)).color(l.foreground);
    Shown {
        live: row().gap(8.0).center_y().child(Dot::new(l, color("#8CCB9B")).size(size).view().key("play-live")).child(name),
        code: chain("Dot::new(l, green)".into(), &[(p.many, ".size(12.0)"), (true, ".view()")]),
        choices: vec![],
        switches: vec![flip(l, "Large", p.many, |p| p.many = !p.many)],
    }
}

pub fn dialog(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let (title, words, answer, glyph, code) = if p.danger {
        ("Delete Italy trip?", "12 kept links are deleted. This can’t be undone.", "Delete", &icons::TRASH, ".icon(&icons::TRASH)")
    } else {
        ("Let go of Italy trip?", "Its 12 kept links stay on the shelf for 30 days.", "Let go", &icons::ARCHIVE, ".icon(&icons::ARCHIVE)")
    };
    let primary = Button::new(l, answer).primary();
    let primary = if p.danger { primary.danger() } else { primary }.press(press);
    let mut d = Dialog::new(l, "play", title).words(words).danger(p.danger).compact(p.small).width(320.0).actions([Button::new(l, "Cancel").press(press), primary]);
    if p.icon {
        d = d.icon(glyph);
    }
    if p.on {
        d = d.tag(Badge::new(l, "Italy trip").dot(color("#8CCB9B")).large(true).view());
    }
    let words = format!(".words({words:?})");
    Shown {
        live: d.card(),
        code: chain(format!("Dialog::new(l, \"ask\", {title:?})"), &[
            (true, &words),
            (p.icon, code),
            (p.on, ".tag(Badge::new(l, \"Italy trip\").dot(green).large(true).view())"),
            (p.danger, ".danger(true)"),
            (p.small, ".compact(true)"),
            (true, ".actions([cancel, answer])"),
            (true, ".over(close)"),
        ]),
        choices: vec![],
        switches: vec![
            flip(l, "Icon", p.icon, |p| p.icon = !p.icon),
            flip(l, "Badge", p.on, |p| p.on = !p.on),
            flip(l, "Destructive", p.danger, |p| p.danger = !p.danger),
            flip(l, "Compact", p.small, |p| p.small = !p.small),
        ],
    }
}

pub fn notice(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let words = if p.error { "config.toml: line 14 has a mistake" } else { "Moved to Work" };
    let mut n = Notice::new(l, words).error(p.error).width(420.0);
    if p.icon {
        n = n.icon(&icons::MOVE_SPACE, "Moved");
    }
    if p.keys {
        n = n.action(if p.error { "Open" } else { "Undo" }, press);
    }
    Shown {
        live: n.dismiss(press).view(None),
        code: chain(format!("Notice::new(l, {words:?})"), &[
            (p.icon, ".icon(&icons::MOVE_SPACE, \"Moved\")"),
            (p.error, ".error(true)"),
            (p.keys, if p.error { ".action(\"Open\", open)" } else { ".action(\"Undo\", undo)" }),
            (true, ".dismiss(close)"),
            (true, ".view(None)"),
        ]),
        choices: vec![],
        switches: vec![
            flip(l, "Icon", p.icon, |p| p.icon = !p.icon),
            flip(l, "Action", p.keys, |p| p.keys = !p.keys),
            flip(l, "Error", p.error, |p| p.error = !p.error),
        ],
    }
}

pub fn message(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let words = if p.error { "⌘K is already used by Search." } else { "Imported folders go into a normal Space." };
    let mut m = Message::new(l, words).error(p.error);
    if p.icon {
        m = m.icon(&icons::MASK);
    }
    if p.keys {
        m = m.action(Button::new(l, "Replace").small().press(press));
    }
    Shown {
        live: row().w_full().max_w(440.0).child(m.view()),
        code: chain(format!("Message::new(l, {words:?})"), &[
            (p.icon, ".icon(&icons::MASK)"),
            (p.error, ".error(true)"),
            (p.keys, ".action(replace_button)"),
            (true, ".view()"),
        ]),
        choices: vec![],
        switches: vec![
            flip(l, "Error", p.error, |p| p.error = !p.error),
            flip(l, "Icon", p.icon, |p| p.icon = !p.icon),
            flip(l, "Button", p.keys, |p| p.keys = !p.keys),
        ],
    }
}

pub fn badge(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let mut b = Badge::new(l, "Italy trip").strong(p.on).large(p.many);
    if p.icon {
        b = b.dot(color("#8CCB9B"));
    }
    Shown {
        live: b.view(),
        code: chain("Badge::new(l, \"Italy trip\")".into(), &[(p.icon, ".dot(green)"), (p.on, ".strong(true)"), (p.many, ".large(true)"), (true, ".view()")]),
        choices: vec![],
        switches: vec![
            flip(l, "Dot", p.icon, |p| p.icon = !p.icon),
            flip(l, "Strong", p.on, |p| p.on = !p.on),
            flip(l, "Large", p.many, |p| p.many = !p.many),
        ],
    }
}

pub fn divider(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let words = |w: &str| text(w.to_string()).font(l.font(13.5, 450.0)).color(l.foreground).py(10.0);
    let names: &[&str] = if p.many { &["Personal", "Italy trip", "Reading"] } else { &["Personal", "Italy trip"] };
    let list: Vec<String> = names.iter().map(|n| format!("words({n:?})")).collect();
    Shown {
        live: col().w(240.0).children(lointain_ui::card::divided(l, names.iter().map(|n| words(n)))).key("play-live"),
        code: format!("col().children(card::divided(l, [{}]))", list.join(", ")),
        choices: vec![],
        switches: vec![flip(l, "Three", p.many, |p| p.many = !p.many)],
    }
}

pub fn key_cap(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let keys = if p.keys { "⇧⌘K" } else { "⌘T" };
    let (live, code) = match (p.icon, p.on) {
        (true, _) => (bar::return_cap(l, p.danger, None), format!("bar::return_cap(l, {}, None)", if p.danger { "danger" } else { "false" })),
        (false, true) => (bar::hint(l, keys, "New tab"), format!("bar::hint(l, {keys:?}, \"New tab\")")),
        (false, false) => (bar::key_cap(l, keys), format!("bar::key_cap(l, {keys:?})")),
    };
    let mut switches = vec![flip(l, "Return", p.icon, |p| p.icon = !p.icon)];
    // Only what the one on show can be told.
    if p.icon {
        switches.push(flip(l, "Destructive", p.danger, |p| p.danger = !p.danger));
    } else {
        switches.push(flip(l, "Three keys", p.keys, |p| p.keys = !p.keys));
        switches.push(flip(l, "Its word", p.on, |p| p.on = !p.on));
    }
    Shown { live: live.key("play-live"), code, choices: vec![], switches }
}

pub fn tab_row(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    // On screen to begin with. A tab on screen is never asleep.
    let (on, asleep) = (!p.on && !p.disabled, p.disabled);
    let line = TabRow::new(l).active(on).asleep(asleep).kept(p.icon);
    let glyph = icon(&icons::GLOBE, 16.0).color(sidebar::icon_ink(l));
    let end = if p.keys { line.number("⌘3") } else { line.close().map(|b| b.label("Close tab")) };
    let state = chain("let row = TabRow::new(l)".into(), &[(on, ".active(true)"), (asleep, ".asleep(true)"), (p.icon, ".kept(true)")]);
    let last = if p.keys { "row.number(\"⌘3\")" } else { "row.close()" };
    Shown {
        live: line.view([line.title(glyph, "Rust async book"), end]).key("play-live").w(248.0),
        code: format!("{state};\nrow.view([\n    row.title(icon, \"Rust async book\"),\n    {last},\n])"),
        choices: vec![],
        switches: vec![
            flip(l, "On screen", on, |p| (p.on, p.disabled) = (!p.on && !p.disabled, false)),
            flip(l, "Asleep", asleep, |p| p.disabled = !p.disabled),
            flip(l, "Kept", p.icon, |p| p.icon = !p.icon),
            flip(l, "⌘ held", p.keys, |p| p.keys = !p.keys),
        ],
    }
}

pub fn folder(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let own = p.icon.then(|| color("#8CCB9B"));
    let line = FolderRow::new(l).colour(own).open(p.open).pointed(p.on);
    let peek = line.peek(["Trains", "Huts", "Weather"].map(|site| folder_row::page_letter(l, site, l.space, PEEK_ICON)), 2);
    let header = line.view([line.name("Trips"), line.more(), peek]);
    let header = header.key("play-live").role("button").label("Trips").expanded(p.open).focusable(true).press_on_return().cursor(Cursor::Pointer).on_press(|s: &mut Docs, _: &mut Tx| s.play.open = !s.play.open);
    let under = p.open.then(|| {
        let tab = |title: &str| {
            let row = TabRow::new(l);
            lointain_ui::tab_row::cell(row.view([row.title(icon(&icons::GLOBE, 16.0).color(sidebar::icon_ink(l)), title)]), false, true)
        };
        line.tabs(vec![tab("Trains"), tab("Huts")])
    });
    let state = chain("let folder = FolderRow::new(l)".into(), &[(p.icon, ".colour(Some(green))"), (p.open, ".open(true)"), (p.on, ".pointed(true)")]);
    let tabs = if p.open { "\nfolder.tabs(rows)" } else { "" };
    Shown {
        live: col().w(248.0).child(header).children(under),
        code: format!("{state};\nfolder.view([\n    folder.name(\"Trips\"),\n    folder.more(),\n    folder.peek(icons, 2),\n]){tabs}"),
        choices: vec![],
        switches: vec![
            flip(l, "Open", p.open, |p| p.open = !p.open),
            flip(l, "Own colour", p.icon, |p| p.icon = !p.icon),
            flip(l, "Pointed at", p.on, |p| p.on = !p.on),
        ],
    }
}

pub fn tile(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let (on, asleep) = (!p.on && !p.disabled, p.disabled);
    let tile = PinTile::new(l).active(on).asleep(asleep).pointed(p.open);
    let glyph = tile.icon(icon(&icons::GLOBE, 20.0).color(sidebar::icon_ink(l)));
    let state = chain("let tile = PinTile::new(l)".into(), &[(on, ".active(true)"), (asleep, ".asleep(true)"), (p.open, ".pointed(true)")]);
    Shown {
        live: tile.view([glyph, p.keys.then(|| tile.number("⌘1")).flatten(), tile.close().map(|b| b.label("Close tab"))]).key("play-live").w(72.0),
        code: format!("{state};\ntile.view([tile.icon(icon){}, tile.close()])", if p.keys { ", tile.number(\"⌘1\")" } else { "" }),
        choices: vec![],
        switches: vec![
            flip(l, "On screen", on, |p| (p.on, p.disabled) = (!p.on && !p.disabled, false)),
            flip(l, "Asleep", asleep, |p| p.disabled = !p.disabled),
            flip(l, "Pointed at", p.open, |p| p.open = !p.open),
            flip(l, "⌘ held", p.keys, |p| p.keys = !p.keys),
        ],
    }
}

pub fn space_dot(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let current = !p.on;
    let dot = SpaceDot::new(l, color("#8FB8E8")).current(current).over(p.open).asks(p.many);
    Shown {
        live: dot.view().key("play-live"),
        code: chain("SpaceDot::new(l, blue)".into(), &[(current, ".current(true)"), (p.open, ".over(true)"), (p.many, ".asks(true)"), (true, ".view()")]),
        choices: vec![],
        switches: vec![
            flip(l, "On screen", current, |p| p.on = !p.on),
            flip(l, "A tab over it", p.open, |p| p.open = !p.open),
            flip(l, "Asks something", p.many, |p| p.many = !p.many),
        ],
    }
}

/// What the preview's right-click menu says.
fn context_lines(p: &Play) -> List<'static> {
    List::menu([("Open page", false), ("Copy link", p.disabled), ("Remove", false)].map(|(words, disabled)| Item { words, disabled, submenu: false }))
}

pub fn right_click_menu(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let mut live = Button::new(l, "Right-click me").press(|s: &mut Docs, _| s.play.context = Some(ListKeys::default())).on_secondary_press(|s: &mut Docs, _, _| s.play.context = Some(ListKeys::default())).key("play-live");
    if let Some(keys) = &p.context {
        let ran = |s: &mut Docs, _: &mut Tx| (s.play.context, s.play.presses) = (None, s.play.presses + 1);
        let on_key = move |s: &mut Docs, ev: &KeyEvent, tx: &mut Tx| {
            let list = context_lines(&s.play);
            let Some(keys) = &mut s.play.context else { return false };
            match keys.press(ev, tx.clock(), &list) {
                Hit::Pick(_) => ran(s, tx),
                Hit::Close => s.play.context = None,
                _ => {}
            }
            true
        };
        let glyphs = [&icons::GLOBE, &icons::LINK, &icons::TRASH];
        let mut menu = Menu::new(l, "play-menu", "Its options", context_lines(p), keys, |s: &mut Docs, _| s.play.context.as_mut());
        for (i, glyph) in glyphs.into_iter().enumerate() {
            let last = i == 2;
            menu = if last { menu.line() } else { menu };
            menu = menu.item(move |r| r.icon(glyph).danger(last), ran);
        }
        let menu = menu.view(on_key, |s: &mut Docs, _| s.play.context = None).w(200.0);
        live = live.portal(MENUS, Popup::under("play-live").place(menu));
    }
    Shown {
        live: counted(l, live, p.presses),
        code: chain(format!("let list = List::menu([\n    Item {{ words: \"Open page\", ..Item::default() }},\n    Item {{ words: \"Copy link\", {}..Item::default() }},\n    Item {{ words: \"Remove\", ..Item::default() }},\n]);\nMenu::new(l, \"options\", \"Its options\", list, keys, |s, _| s.keys.as_mut())", if p.disabled { "disabled: true, " } else { "" }), &[
            (true, ".item(|r| r.icon(&icons::GLOBE), open)"),
            (true, ".item(|r| r.icon(&icons::LINK), copy)"),
            (true, ".line()"),
            (true, ".item(|r| r.icon(&icons::TRASH).danger(true), remove)"),
            (true, ".view(on_key, close)"),
        ]),
        choices: vec![],
        switches: vec![flip(l, "Row disabled", p.disabled, |p| p.disabled = !p.disabled)],
    }
}

pub fn result_row(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let (words, detail, verb, glyph, code) = if p.danger {
        ("Delete this Space", "Its tabs go with it", "Run command", &icons::TRASH, "icon(&icons::TRASH, 16.0).color(l.danger_tone().ink)")
    } else {
        ("Rust async book", "rust-lang.github.io", "Switch", &icons::GLOBE, "icon(&icons::GLOBE, 16.0).color(bar::icon_ink(l))")
    };
    // Off by default here, on by default in a bar: Return needs a row to run.
    let selected = !p.on;
    let ink = if p.danger { l.danger_tone().ink } else { bar::icon_ink(l) };
    let r = ResultRow::new(l, words).selected(selected).danger(p.danger).two_lines(p.many).number(Some(3));
    let keys = if p.keys { "⇧⌘K" } else { "" };
    let live = r.view([r.lead(icon(glyph, 16.0).color(ink)), r.words(detail), r.keys(keys), r.digit(), r.action(verb, None)]);
    let state = chain(format!("let row = ResultRow::new(l, {words:?})"), &[(selected, ".selected(true)"), (p.danger, ".danger(true)"), (p.many, ".two_lines(true)"), (true, ".number(Some(3))")]);
    let keys = if p.keys { "\n    row.keys(\"⇧⌘K\")," } else { "" };
    Shown {
        live: live.on_press(press).key("play-live").max_w(560.0),
        code: format!("{state};\nrow.view([\n    row.lead({code}),\n    row.words({detail:?}),{keys}\n    row.digit(),\n    row.action({verb:?}, None),\n])"),
        choices: vec![],
        switches: vec![
            flip(l, "Selected", selected, |p| p.on = !p.on),
            flip(l, "Destructive", p.danger, |p| p.danger = !p.danger),
            flip(l, "Two lines", p.many, |p| p.many = !p.many),
            flip(l, "Shortcut", p.keys, |p| p.keys = !p.keys),
        ],
    }
}

/// The preview's list: many or few, close together or with room between them.
fn list_fit(p: &Play) -> Fit {
    let gap = if p.stretch { 8.0 } else { 0.0 };
    Fit::with_arrows(if p.small { 4 } else { 14 }, 208.0, SPACE_SIDE, gap)
}

pub fn horizontal_list(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let fit = list_fit(p);
    let picked = p.presses as usize;
    let dots = (0..fit.total).map(|i| {
        let c = l.t.space_color(i);
        let c = color(c);
        let on = i == picked;
        SpaceDot::new(l, c).current(on).view().hover_fill(space_dot::space_hover(l)).key(format!("play-dot-{i}")).role("button").label(format!("Dot {}", i + 1)).checked(on).focusable(true).press_on_return().cursor(Cursor::Pointer).on_press(move |s: &mut Docs, _: &mut Tx| s.play.presses = i as u32)
    });
    let live = HorizontalList::new(l, "play-list", "dots", fit, &p.list).items(dots).here(Some(picked), space_dot::ring_ink(l, color(l.t.space_color(picked)))).on_move(|s: &mut Docs, what, tx| {
        let fit = list_fit(&s.play);
        s.play.list.go(fit, what, false, tx)
    });
    let r = p.list.range(fit);
    let said = if fit.overflows() { format!("{} to {} of {}", r.start + 1, r.end, fit.total) } else { "All in view".into() };
    let said = text(said).key("play-said").role("status").font(l.font(13.0, 400.0)).color(l.muted_foreground);
    let line = if p.stretch { "let fit = Fit::with_arrows(dots.len(), 208.0, 28.0, 8.0);" } else { "let fit = Fit::with_arrows(dots.len(), 208.0, 28.0, 0.0);" };
    Shown {
        live: col().items_center().gap(14.0).child(live).child(said),
        code: chain(format!("{line}\nHorizontalList::new(l, \"dots\", \"dots\", fit, &s.dots)"), &[
            (true, ".items(dots)"),
            (true, ".here(Some(s.picked), ink)"),
            (true, ".on_move(move |s, what, tx| s.dots.go(fit, what, false, tx))"),
        ]),
        choices: vec![],
        switches: vec![flip(l, "Few", p.small, |p| p.small = !p.small), flip(l, "Apart", p.stretch, |p| p.stretch = !p.stretch)],
    }
}

/// The command bar to type in, and a button for each thing it can be in the middle of.
pub fn command_bar(s: &Docs, l: &Look, w: Width) -> El {
    let now = s.play.bar.shown();
    let shows = live_bar::SHOWS.into_iter().fold(row().w_full().flex_wrap().gap(8.0).justify_center(), |r, (show, words)| {
        let b = Button::new(l, words).size(if matches!(w, Width::Phone | Width::Narrow) { Size::Large } else { Size::Small }).variant(if Some(show) == now { Variant::Secondary } else { Variant::Quiet });
        let b = b.press(move |s: &mut Docs, tx: &mut Tx| {
            s.play.bar.show(show);
            tx.instant();
            tx.focus("live-bar", false);
        });
        r.child(b.key(format!("show-{show:?}").to_lowercase()).checked(Some(show) == now))
    });
    let shows = shows.px(18.0).py(12.0).key("live-shows").role("group").label("Show it");
    let live = parts::frame(l, "live", vec![parts::stage(w, live_bar::view(&s.play.bar, l, w), 0.0), shows]).role("group").label("A command bar to type in");
    let limits = "In the browser the page shows through the card, blurred; here the card is solid. ⌘1 to ⌘9 belong to the browser you read this in. Tab walks the rows; Escape on an empty bar leaves it. Emoji and Chinese, Japanese or Korean text draw as boxes.";
    col().w_full().gap(12.0).child(live).child(parts::prose(l, limits, 14.0, l.muted_foreground))
}

/// The sidebar to use, and a button for each thing it can be in the middle of.
pub fn sidebar(s: &Docs, l: &Look, w: Width) -> El {
    let v = &s.play.side_bar;
    let shows = live_side::SHOWS.into_iter().fold(row().w_full().flex_wrap().gap(8.0).justify_center(), |r, (show, words)| {
        let on = v.shown() == Some(show);
        let b = Button::new(l, words).size(if matches!(w, Width::Phone | Width::Narrow) { Size::Large } else { Size::Small }).variant(if on { Variant::Secondary } else { Variant::Quiet });
        let b = b.press(move |s: &mut Docs, tx: &mut Tx| {
            s.play.side_bar.show(show);
            s.wear();
            tx.instant();
            live_side::focus(&s.play.side_bar, tx);
        });
        r.child(b.key(format!("show-{show:?}").to_lowercase()).checked(on))
    });
    let shows = shows.px(18.0).py(12.0).key("live-shows").role("group").label("Show it");
    let live = parts::frame(l, "live", vec![parts::stage(w, live_side::view(v, l, w), 0.0), shows]).role("group").label("A sidebar to use");
    let limits = "Press a tab, close it, fold the folder, change Space with the dots. After a press in it, the arrows walk the rows, K keeps one and Escape leaves them. The wheel or a finger moves this page and not the list, so the end of a long list needs the arrows. The pages are made up. Dragging, menus and split tabs are only in the browser.";
    col().w_full().gap(12.0).child(live).child(parts::prose(l, limits, 14.0, l.muted_foreground))
}

/// The agent's pill to use, a button for its agent's next step, and one for each thing it can be at.
pub fn agent_pill(s: &Docs, l: &Look, w: Width) -> El {
    let v = &s.play.pill;
    let size = if matches!(w, Width::Phone | Width::Narrow) { Size::Large } else { Size::Small };
    let next = Button::new(l, if v.is_over() && !v.waits() { if v.has_another() { "Next agent" } else { "Start again" } } else { "Next step" }).size(size).disabled(v.waits()).press(|s: &mut Docs, tx: &mut Tx| {
        s.play.pill.next();
        tx.animated();
    });
    let said = if v.waits() { "It waits for you" } else if v.is_over() { "Your agent is done" } else { "Your agent is at work" };
    let turn = row().w_full().gap(12.0).center().child(next.key("pill-next").shrink_by(0.0)).child(text(said).key("pill-turn").font(l.font(13.0, 400.0)).color(l.muted_foreground));
    let shows = live_pill::SHOWS.into_iter().fold(row().w_full().flex_wrap().gap(8.0).justify_center(), |r, (show, words)| {
        let on = v.shown() == Some(show);
        let b = Button::new(l, words).size(size).variant(if on { Variant::Secondary } else { Variant::Quiet }).press(move |s: &mut Docs, tx: &mut Tx| {
            s.play.pill.show(show);
            tx.animated();
            if s.play.pill.typing() {
                live_pill::focus(&s.play.pill, tx);
            }
        });
        r.child(b.key(format!("show-{show:?}").to_lowercase()).checked(on))
    });
    let shows = shows.key("live-shows").role("group").label("Show it");
    let live = parts::frame(l, "live", vec![parts::stage(w, live_pill::view(v, l, w, !s.still.get()), 0.0), col().w_full().px(18.0).py(14.0).gap(12.0).child(turn).child(shows)]).role("group").label("An agent’s pill to use");
    let limits = "Answer its question, or press the line to open its card and type. A press on the page beside it leaves the card open. After a press in the window, ⌥↵ opens the card and goes between it and the page; on the card the arrows choose, Return runs and Escape makes it small. ⌘1 to ⌘9 may belong to the browser you read this in. In the browser it can be dragged anywhere over the page, the agent moves on by itself, wears its own mark instead of the spark, and a new question takes no press for a second and a half, so nobody answers what they have not read.";
    col().w_full().gap(12.0).child(live).child(parts::prose(l, limits, 14.0, l.muted_foreground))
}

/// The wizard to use, and a button for each thing it can be at.
pub fn wizard(s: &Docs, l: &Look, w: Width) -> El {
    let v = &s.play.wizard;
    let shows = live_wizard::SHOWS.into_iter().filter(|(show, _)| w != Width::Phone || *show != live_wizard::Show::Narrow).fold(row().w_full().flex_wrap().gap(8.0).justify_center(), |r, (show, words)| {
        let on = v.shown() == Some(show);
        let b = Button::new(l, words).size(if matches!(w, Width::Phone | Width::Narrow) { Size::Large } else { Size::Small }).variant(if on { Variant::Secondary } else { Variant::Quiet });
        let b = b.press(move |s: &mut Docs, tx: &mut Tx| {
            s.play.wizard.show(show);
            tx.instant();
            live_wizard::focus(tx);
        });
        r.child(b.key(format!("show-{show:?}").to_lowercase()).checked(on))
    });
    let shows = shows.px(18.0).py(12.0).key("live-shows").role("group").label("Show it");
    let live = parts::frame(l, "live", vec![live_wizard::view(v, l, w), shows]).role("group").label("A wizard to use");
    let limits = "Press in it, then go on with Return or ⌥→, and back with ⌥←. A button reached with Tab keeps its own Return, and Space goes to a step’s name. The trip is made up, and nothing is connected. The picture needs room beside the page, so in a narrow window there is none.";
    col().w_full().gap(12.0).child(live).child(parts::prose(l, limits, 14.0, l.muted_foreground))
}

/// The component, its controls and its code, in one frame.
pub fn view(s: &Docs, l: &Look, w: Width, shown: View) -> El {
    let Shown { live, code, choices, switches } = shown(s, l);
    let still = choices.is_empty() && switches.is_empty();
    let mut controls = if w == Width::Phone { col().gap(4.0) } else { row().gap(40.0).items_start() };
    if !choices.is_empty() {
        controls = controls.child(choices.into_iter().fold(col().gap(4.0), |c, e| c.child(e)));
    }
    let mut pairs = col().gap(4.0);
    let mut left = switches.into_iter();
    while let Some(a) = left.next() {
        let mut both = row().gap(4.0).flex_wrap().child(a.mr(20.0));
        if let Some(b) = left.next() {
            both = both.child(b);
        }
        pairs = pairs.child(both);
    }
    let controls = controls.child(pairs).key("play-controls").role("group").label("Change it").w_full().px(18.0).py(14.0);
    let mut inside = vec![parts::stage(w, live, 150.0)];
    if !still {
        inside.push(controls);
    }
    // Never folded: the line that changed is always in sight.
    inside.push(parts::listing(s, l, NAME, code, Some(&s.play.lit)));
    parts::frame(l, NAME, inside).role("group").label("Try it")
}
