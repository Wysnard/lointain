//! The wizard to use, on its own page: `lointain_ui::wizard` over a made-up trip to plan. One of its
//! steps has something to do first, as the agent's step has in the browser's welcome
//! (`crates/app/src/welcome`), which is where the rules of its Return key come from.

use lointain_ui::button::Button;
use lointain_ui::card::{self, ControlRow, EmptyState};
use lointain_ui::inputs::{Segmented, Switch};
use lointain_ui::wizard::{self, Fit, Move, Wizard};
use lointain_ui::{Edges, Look};
use rune::{El, Key, KeyEvent, Tx, col, el, text};

use crate::Docs;
use crate::parts::Width;

const HEIGHT: f32 = 540.0;
const STEPS: [&str; 3] = ["Where to", "Your calendar", "Ready"];
const PLACES: [(&str, &str); 3] = [("lakes", "Lakes"), ("coast", "Coast"), ("city", "City")];

/// What the page's buttons show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    First,
    Asks,
    Last,
}

pub const SHOWS: [(Show, &str); 3] = [(Show::First, "First step"), (Show::Asks, "Something to do first"), (Show::Last, "Last step")];

pub struct LiveWizard {
    at: usize,
    place: &'static str,
    train: bool,
    connected: bool,
    /// How it ended.
    over: Option<Move>,
    shown: Option<Show>,
    /// How wide it was drawn.
    room: Option<f32>,
}

impl Default for LiveWizard {
    fn default() -> LiveWizard {
        LiveWizard { at: 0, place: "lakes", train: true, connected: false, over: None, shown: Some(Show::First), room: None }
    }
}

impl LiveWizard {
    pub fn show(&mut self, what: Show) {
        let at = match what {
            Show::First => 0,
            Show::Asks => 1,
            Show::Last => 2,
        };
        *self = LiveWizard { at, shown: Some(what), room: self.room, ..LiveWizard::default() };
    }

    pub fn shown(&self) -> Option<Show> {
        self.shown
    }

    /// The step on screen has something to do before going on.
    fn asks(&self) -> bool {
        self.at == 1 && !self.connected
    }

    fn go(&mut self, what: Move) {
        self.shown = None;
        match what {
            Move::To(step) => self.at = step,
            Move::Stay => {}
            Move::Finish | Move::Skip => self.over = Some(what),
        }
    }

    fn connect(&mut self) {
        (self.connected, self.shown) = (true, None);
    }
}

/// Gives the wizard the keys.
pub fn focus(tx: &mut Tx) {
    tx.focus("trip-window", false);
}

fn go(s: &mut Docs, what: Move, tx: &mut Tx) {
    s.play.wizard.go(what);
    // The button pressed may be gone: Back on the first step, all of them at the end.
    focus(tx);
    tx.instant();
}

fn connect(s: &mut Docs, tx: &mut Tx) {
    s.play.wizard.connect();
    focus(tx);
    tx.instant();
}

fn on_key(s: &mut Docs, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let v = &s.play.wizard;
    let Some(what) = wizard::move_for_key(ev, v.at, STEPS.len()).filter(|_| v.over.is_none()) else { return false };
    // Return is the primary button's, and that is the step's own while it has something to do. A
    // held one goes nowhere.
    match ev.key {
        Key::Enter if tx.key_repeat() => {}
        Key::Enter if v.asks() => connect(s, tx),
        _ => go(s, what, tx),
    }
    true
}

fn page(v: &LiveWizard, l: &Look, fit: Fit) -> El {
    let (title, lead) = match v.at {
        0 => ("Where are you going?", "Pick a kind of place. You can change your mind later."),
        1 if v.connected => ("Your calendar is ready", "The days of your trip will show in it."),
        1 => ("Add your calendar", "The days of your trip can show in it."),
        _ => ("Ready to go", "Here’s your trip."),
    };
    let place = PLACES.iter().find(|p| p.0 == v.place).map_or("", |p| p.1);
    let fact = |name: &str, what: &str| ControlRow::new(l, name).control(text(what.to_string()).font(l.font(14.0, 450.0)).color(l.ink));
    let rows = match v.at {
        0 => vec![
            ControlRow::new(l, "Place").control(Segmented::new(l, "trip-place").options(PLACES).current(v.place).pick(|s: &mut Docs, id, _| s.play.wizard.place = id)),
            ControlRow::new(l, "Go by train").control(Switch::new(l, "Go by train").on(v.train).press(|s: &mut Docs, _| s.play.wizard.train = !s.play.wizard.train).key("trip-train")),
        ],
        1 if v.connected => vec![fact("Calendar", "Connected")],
        1 => vec![ControlRow::new(l, "Calendar").note("Not connected yet").control(Button::new(l, "Connect").primary().press(connect).key("trip-connect"))],
        _ => vec![fact("Place", place), fact("Travel", if v.train { "By train" } else { "By car" }), fact("Calendar", if v.connected { "Connected" } else { "Not connected" })],
    };
    // Another step's rows are other rows.
    let rows = col().key(format!("trip-rows-{}", v.at)).w_full().gap(12.0).children(card::divided(l, rows));
    col().w_full().children(wizard::intro(fit, wizard::title(l, fit, title).key("trip-title"), wizard::lead(l, fit, lead))).child(rows)
}

/// A small page about the trip, with a line more for each step.
fn picture(v: &LiveWizard, l: &Look, fit: Fit) -> El {
    let (w, h) = fit.figure;
    let line = |of: f32| el().w(w * of).h(7.0).radius(3.5).fill(l.wash(0.10));
    let lines = [0.72, 0.60, 0.66, 0.48, 0.56].into_iter().take(v.at + 3).map(line);
    let name = PLACES.iter().find(|p| p.0 == v.place).map_or("", |p| p.1);
    col().size(w, h).padding(w * 0.08).gap(10.0).radius(11.0).fill(l.page).shade(l.shadow_dialog).a11y_hidden().child(text(name).font(l.font(17.0, 600.0)).color(l.ink)).children(lines)
}

pub fn view(v: &LiveWizard, l: &Look, w: Width) -> El {
    // Until it is laid out: the least there is at this width.
    let room = v.room.unwrap_or(match w {
        Width::Phone => 288.0,
        Width::Narrow | Width::Wide => 590.0,
        Width::Full => 700.0,
    });
    let fit = Fit::new(room, HEIGHT, false);
    let inside = match v.over {
        Some(how) => {
            let (title, words) = if how == Move::Finish { ("Have a good trip", "The wizard is done.") } else { ("Skipped", "Nothing was asked of you.") };
            let again = Button::new(l, "Start again").press(|s: &mut Docs, tx: &mut Tx| {
                s.play.wizard.show(Show::First);
                focus(tx);
                tx.instant();
            });
            col().w_full().h_full().center().child(EmptyState::new(l, title).words(words).actions([again.key("trip-again")]).view())
        }
        None => Wizard::new(l, "trip", fit, STEPS, v.at)
            .body(page(v, l, fit))
            .picture([picture(v, l, fit)])
            .next(match v.at {
                2 => "Start the trip",
                _ if v.asks() => "Do it later",
                _ => "Continue",
            })
            .step_first(v.asks())
            .skip("Skip")
            .on_move(go),
    };
    col().key("trip-window").w_full().h(HEIGHT).fill(l.frame).focusable(true).role("group").label("A trip to plan").on_key(on_key).on_layout(|s: &mut Docs, r: [f32; 4]| s.play.wizard.room = Some(r[2])).child(inside)
}
