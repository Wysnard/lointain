//! The component at the top of its page, with a control for each thing it can be, and the code that
//! makes it as it is now.

use lointain_ui::button::{Button, IconButton, Size, Strength};
use lointain_ui::inputs::{Segmented, Switch};
use lointain_ui::{Look, icons};
use rune::{El, Tx, col, row, text};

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
    strength: Option<Strength>,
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

fn strength(l: &Look, now: Strength) -> El {
    let now = match now {
        Strength::Primary => "primary",
        Strength::Secondary => "secondary",
        Strength::Quiet => "quiet",
    };
    let options = [("primary", "Primary"), ("secondary", "Secondary"), ("quiet", "Quiet")];
    named(l, "Strength", Segmented::new(l, "play-strength").options(options).current(now).pick(|s: &mut Docs, v, _| {
        s.play.strength = Some(match v {
            "primary" => Strength::Primary,
            "quiet" => Strength::Quiet,
            _ => Strength::Secondary,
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
    let now = p.strength.unwrap_or(Strength::Primary);
    let (words, glyph, glyph_code) = if p.danger { ("Delete", &icons::TRASH, ".icon(&icons::TRASH)") } else { ("Copy link", &icons::COPY, ".icon(&icons::COPY)") };
    let mut b = Button::new(l, words).size(p.size).strength(now).disabled(p.disabled);
    if p.danger {
        b = b.danger();
    }
    if p.icon {
        b = b.icon(glyph);
    }
    if p.keys {
        b = b.keys("⇧⌘C");
    }
    let size = match p.size {
        Size::Small => "small",
        Size::Medium => "medium",
        Size::Large => "large",
    };
    let sizes = Segmented::new(l, "play-size").options([("small", "Small"), ("medium", "Medium"), ("large", "Large")]).current(size).pick(|s: &mut Docs, v, _| {
        s.play.size = match v {
            "small" => Size::Small,
            "large" => Size::Large,
            _ => Size::Medium,
        }
    });
    Shown {
        live: counted(l, b.press(press).key("play-live"), p.presses),
        code: chain(format!("Button::new(l, {words:?})"), &[
            (p.size == Size::Small, ".small()"),
            (p.size == Size::Large, ".large()"),
            (now == Strength::Primary, ".primary()"),
            (now == Strength::Quiet, ".quiet()"),
            (p.danger, ".danger()"),
            (p.icon, glyph_code),
            (p.keys, ".keys(\"⇧⌘C\")"),
            (p.disabled, ".disabled(true)"),
            (true, ".press(run)"),
        ]),
        choices: vec![named(l, "Size", sizes), strength(l, now)],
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
    let now = p.strength.unwrap_or(Strength::Quiet);
    let (glyph, first) = if p.danger { (&icons::TRASH, "IconButton::new(l, &icons::TRASH, \"Delete\")") } else { (&icons::RELOAD, "IconButton::new(l, &icons::RELOAD, \"Reload\")") };
    let mut b = IconButton::new(l, glyph, if p.danger { "Delete" } else { "Reload" }).strength(now).open(p.open).disabled(p.disabled);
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
            (now == Strength::Primary, ".strength(Strength::Primary)"),
            (now == Strength::Secondary, ".secondary()"),
            (p.danger, ".danger()"),
            (p.open, ".open(true)"),
            (p.disabled, ".disabled(true)"),
            (true, ".press(run)"),
        ]),
        choices: vec![strength(l, now)],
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

/// The example at the top of a page, over its controls.
pub fn view(s: &Docs, l: &Look, w: Width, page: &crate::pages::Page) -> El {
    let Shown { live, code, choices, switches } = (page.play)(s, l);
    let live = row().w_full().min_h(64.0).center_y().child(live);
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
    let controls = controls.child(pairs).key("play-controls").role("group").label("Change it");
    col().w_full().gap(8.0).child(parts::example(s, l, NAME, page.title, live, code)).child(controls)
}
