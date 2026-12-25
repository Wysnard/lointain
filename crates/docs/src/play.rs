//! The button at the top of the page, with a control for each thing it can be.

use lointain_ui::button::{Button, Size, Strength};
use lointain_ui::{Look, icons, inputs};
use rune::{El, Tx, col, row, text};

use crate::Docs;
use crate::parts::{self, Width};

pub const NAME: &str = "play";

#[derive(Default)]
pub struct Play {
    size: Size,
    /// Primary unless chosen: the first thing on the page is the one people know.
    strength: Option<Strength>,
    danger: bool,
    icon: bool,
    keys: bool,
    disabled: bool,
    pub presses: u32,
}

impl Play {
    fn strength(&self) -> Strength {
        self.strength.unwrap_or(Strength::Primary)
    }

    fn words(&self) -> &'static str {
        if self.danger { "Delete" } else { "Copy link" }
    }

    /// The code that makes the button as it is now.
    pub fn code(&self) -> String {
        let mut c = format!("Button::new(l, {:?})", self.words());
        let mut add = |on: bool, call: &str| {
            if on {
                c.push_str("\n    ");
                c.push_str(call);
            }
        };
        add(self.size == Size::Small, ".small()");
        add(self.size == Size::Large, ".large()");
        add(self.strength() == Strength::Primary, ".primary()");
        add(self.strength() == Strength::Quiet, ".quiet()");
        add(self.danger, ".danger()");
        add(self.icon, if self.danger { ".icon(&icons::TRASH)" } else { ".icon(&icons::COPY)" });
        add(self.keys, ".keys(\"⇧⌘C\")");
        add(self.disabled, ".disabled(true)");
        add(true, ".press(run)");
        c
    }
}

fn button(p: &Play, l: &Look) -> El {
    let mut b = Button::new(l, p.words()).size(p.size).strength(p.strength()).disabled(p.disabled);
    if p.danger {
        b = b.danger();
    }
    if p.icon {
        b = b.icon(if p.danger { &icons::TRASH } else { &icons::COPY });
    }
    if p.keys {
        b = b.keys("⇧⌘C");
    }
    b.press(|s: &mut Docs, _: &mut Tx| s.play.presses += 1).key("play-button")
}

pub fn view(s: &Docs, l: &Look, w: Width) -> El {
    let p = &s.play;
    let said = match p.presses {
        0 => "Press it".to_string(),
        1 => "Pressed once".to_string(),
        n => format!("Pressed {n} times"),
    };
    let live = row().min_h(64.0).gap(16.0).center_y().child(button(p, l)).child(text(said).key("play-said").role("status").font(l.font(13.0, 400.0)).color(l.muted));

    let small = l.font(13.0, 450.0);
    let line = |name: &str, control: El| row().gap(12.0).h(34.0).center_y().child(text(name.to_string()).font(small).color(l.muted).w(76.0).shrink_by(0.0)).child(control);
    let r = l.t.radius.control;
    let size = [("small", "Small"), ("medium", "Medium"), ("large", "Large")].map(|(v, n)| (v, n.to_string()));
    let strength = [("primary", "Primary"), ("secondary", "Secondary"), ("quiet", "Quiet")].map(|(v, n)| (v, n.to_string()));
    let size_now = [Size::Small, Size::Medium, Size::Large].iter().position(|&x| x == p.size).unwrap_or(1);
    let strength_now = [Strength::Primary, Strength::Secondary, Strength::Quiet].iter().position(|&x| x == p.strength()).unwrap_or(0);
    let pick_size = |s: &mut Docs, v: &'static str, _: &mut Tx| {
        s.play.size = match v {
            "small" => Size::Small,
            "large" => Size::Large,
            _ => Size::Medium,
        }
    };
    let pick_strength = |s: &mut Docs, v: &'static str, _: &mut Tx| {
        s.play.strength = Some(match v {
            "quiet" => Strength::Quiet,
            "secondary" => Strength::Secondary,
            _ => Strength::Primary,
        })
    };
    let choices = col().gap(4.0)
        .child(line("Size", inputs::segmented(l, r, "play-size", &size, size[size_now].0, false, false, pick_size)))
        .child(line("Strength", inputs::segmented(l, r, "play-strength", &strength, strength[strength_now].0, false, false, pick_strength)));
    let switch = |name: &'static str, on: bool, flip: fn(&mut Play)| line(name, inputs::toggle_switch(l, format!("play-{}", name.to_lowercase()), name, on, move |s: &mut Docs, _: &mut Tx| flip(&mut s.play)));
    let a = col().gap(4.0).child(switch("Destructive", p.danger, |p| p.danger = !p.danger)).child(switch("Disabled", p.disabled, |p| p.disabled = !p.disabled));
    let b = col().gap(4.0).child(switch("Icon", p.icon, |p| p.icon = !p.icon)).child(switch("Shortcut", p.keys, |p| p.keys = !p.keys));
    let switches = row().gap(24.0).child(a).child(b);
    let controls = if w == Width::Phone { col().gap(4.0) } else { row().gap(40.0) };
    let controls = controls.key("play-controls").role("group").label("Change the button").child(choices).child(switches);

    col().w_full().gap(8.0).child(parts::example(s, l, NAME, "Button", live, p.code())).child(controls)
}
