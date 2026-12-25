//! "Try it": the component with a control for each thing it can be, and the code that makes it as it
//! is now.

use lointain_ui::button::{Button, IconButton, Size, Variant};
use lointain_ui::dropdown::{Choice, Dropdown};
use lointain_ui::field::Field;
use lointain_ui::inputs::{Segmented, Switch};
use lointain_ui::{Look, color, icons};
use rune::{El, TextEdit, Tx, col, row, text};

use crate::Docs;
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
    on: bool,
    stretch: bool,
    many: bool,
    side: &'static str,
    browser: String,
    typed: TextEdit,
    error: bool,
    pub presses: u32,
}

/// A call chain, a line for each call that is on.
fn chain(first: String, calls: &[(bool, &str)]) -> String {
    calls.iter().filter(|c| c.0).fold(first, |code, (_, call)| format!("{code}\n    {call}"))
}

// ---- Controls -----------------------------------------------------------------------------------

fn named(l: &Look, name: &str, control: El) -> El {
    let words = text(name.to_string()).font(l.font(13.0, 450.0)).color(l.muted).w(76.0).shrink_by(0.0);
    row().gap(12.0).h(34.0).center_y().child(words).child(control)
}

fn flip(l: &Look, name: &'static str, on: bool, f: fn(&mut Play)) -> El {
    let control = Switch::new(l, name).on(on).press(move |s: &mut Docs, _: &mut Tx| f(&mut s.play));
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
        s.play.variant = Some(match v {
            "primary" => Variant::Primary,
            "quiet" => Variant::Quiet,
            _ => Variant::Secondary,
        })
    }))
}

/// `live`, and how many times it was pressed.
fn counted(l: &Look, live: El, presses: u32) -> El {
    let said = match presses {
        0 => "Press it".to_string(),
        1 => "Pressed once".to_string(),
        n => format!("Pressed {n} times"),
    };
    row().gap(16.0).center_y().child(live).child(text(said).key("play-said").role("status").font(l.font(13.0, 400.0)).color(l.muted))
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

pub fn switch(s: &Docs, l: &Look) -> Shown {
    let p = &s.play;
    let live = Switch::new(l, "Swipe between Spaces").on(p.on).disabled(p.disabled).press(|s: &mut Docs, _| s.play.on = !s.play.on);
    let said = text(if p.on { "On" } else { "Off" }).key("play-said").role("status").font(l.font(13.0, 400.0)).color(l.muted);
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
    let live = Segmented::new(l, "play-live").options(options.iter().copied()).current(now).stretch(p.stretch).disabled(p.disabled).pick(|s: &mut Docs, v, _| s.play.side = v);
    let listed = options.iter().map(|(v, w)| format!("({v:?}, {w:?})")).collect::<Vec<_>>().join(", ");
    let (listed, current) = (format!(".options([{listed}])"), format!(".current({now:?})"));
    Shown {
        live: if p.stretch { row().w_full().max_w(300.0).child(live) } else { live },
        code: chain("Segmented::new(l, \"glass\")".into(), &[(true, &listed), (true, &current), (p.stretch, ".stretch(true)"), (p.disabled, ".disabled(true)"), (true, ".pick(set)")]),
        choices: vec![],
        switches: vec![
            flip(l, "4 options", p.many, |p| p.many = !p.many),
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
        s.play.size = match v {
            "small" => Size::Small,
            "large" => Size::Large,
            _ => Size::Medium,
        }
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

/// The component, its controls and its code, in one frame.
pub fn view(s: &Docs, l: &Look, w: Width, page: &crate::pages::Page) -> El {
    let Shown { live, code, choices, switches } = (page.play)(s, l);
    let mut controls = if w == Width::Phone { col().gap(4.0) } else { row().gap(40.0).items_start() };
    if !choices.is_empty() {
        controls = controls.child(choices.into_iter().fold(col().gap(4.0), |c, e| c.child(e)));
    }
    let mut pairs = col().gap(4.0);
    let mut left = switches.into_iter();
    while let Some(a) = left.next() {
        let mut both = row().gap(24.0).child(a);
        if let Some(b) = left.next() {
            both = both.child(b);
        }
        pairs = pairs.child(both);
    }
    let controls = controls.child(pairs).key("play-controls").role("group").label("Change it").w_full().px(18.0).py(14.0);
    parts::frame(l, NAME, vec![parts::stage(w, live, 150.0), controls, parts::code(s, l, NAME, code)]).role("group").label("Try it")
}
