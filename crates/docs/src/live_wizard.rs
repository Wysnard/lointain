//! The wizard to use, on its own page: `lointain_ui::wizard` over a made-up trip to plan. One of its
//! steps has something to do first, as the agent's step has in the browser's welcome
//! (`crates/app/src/welcome`), which is where the rules of its Return key come from.

use lointain_ui::button::Button;
use lointain_ui::card::{self, ControlRow, EmptyState};
use lointain_ui::inputs::{Segmented, Switch};
use lointain_ui::wizard::{self, Fit, Move, Wizard};
use lointain_ui::{Edges, Look, color, mix_oklab};
use rune::{Color, El, Key, KeyEvent, Tx, col, el, row, spacer, text};

use crate::Docs;
use crate::parts::Width;

/// With room, as the browser's welcome mostly is, and with little of it.
const HEIGHT: f32 = 680.0;
const SHORT: f32 = 460.0;
const NARROW: f32 = 400.0;
const STEPS: [&str; 3] = ["Where to", "Your calendar", "Ready"];
const NIGHTS: [(&str, &str); 3] = [("2", "2"), ("4", "4"), ("7", "7")];
const PLACES: [(&str, &str); 3] = [("lakes", "Lakes"), ("coast", "Coast"), ("city", "City")];

/// What the page's buttons show.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Show {
    First,
    Asks,
    Last,
    Short,
    Narrow,
}

pub const SHOWS: [(Show, &str); 5] = [(Show::First, "First step"), (Show::Asks, "Something to do first"), (Show::Last, "Last step"), (Show::Short, "Short window"), (Show::Narrow, "Narrow window")];

pub struct LiveWizard {
    at: usize,
    place: &'static str,
    nights: &'static str,
    train: bool,
    connected: bool,
    /// How it ended.
    over: Option<Move>,
    shown: Option<Show>,
    /// The window it is in: `Short`, `Narrow`, or any other for one with room.
    window: Show,
    /// How wide it was drawn.
    room: Option<f32>,
}

impl Default for LiveWizard {
    fn default() -> LiveWizard {
        LiveWizard { at: 0, place: "lakes", nights: "4", train: true, connected: false, over: None, shown: Some(Show::First), window: Show::First, room: None }
    }
}

impl LiveWizard {
    pub fn show(&mut self, what: Show) {
        let at = match what {
            Show::First | Show::Short | Show::Narrow => 0,
            Show::Asks => 1,
            Show::Last => 2,
        };
        *self = LiveWizard { at, shown: Some(what), window: what, room: self.room, ..LiveWizard::default() };
    }

    pub fn shown(&self) -> Option<Show> {
        self.shown
    }

    #[cfg(test)]
    pub fn place(&self) -> &'static str {
        self.place
    }

    #[cfg(test)]
    pub fn connected(&self) -> bool {
        self.connected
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
    wizard::keep_focus(what, "trip", "trip-window", tx);
    tx.instant();
}

fn connect(s: &mut Docs, tx: &mut Tx) {
    s.play.wizard.connect();
    focus(tx);
    tx.instant();
}

fn on_key(s: &mut Docs, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let v = &s.play.wizard;
    if wizard::is_taken(ev, "trip", &["trip-connect"], tx) {
        return false;
    }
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
    let fact = |name: &str, what: &str| ControlRow::new(l, name).control(text(what.to_string()).font(l.font(14.0, 450.0)).color(l.foreground));
    let rows = match v.at {
        0 => vec![
            ControlRow::new(l, "Place").control(Segmented::new(l, "trip-place").options(PLACES).current(v.place).pick(|s: &mut Docs, id, _| s.play.wizard.place = id)),
            ControlRow::new(l, "Nights").control(Segmented::new(l, "trip-nights").options(NIGHTS).current(v.nights).pick(|s: &mut Docs, n, _| s.play.wizard.nights = n)),
            ControlRow::new(l, "Go by train").note("Slower, and you see more").control(Switch::new(l, "Go by train").on(v.train).press(|s: &mut Docs, _| s.play.wizard.train = !s.play.wizard.train).key("trip-train")),
        ],
        1 if v.connected => vec![fact("Calendar", "Connected")],
        1 => vec![ControlRow::new(l, "Calendar").note("Not connected yet").control(Button::new(l, "Connect").primary().press(connect).key("trip-connect"))],
        _ => vec![fact("Place", place), fact("Nights", v.nights), fact("Travel", if v.train { "By train" } else { "By car" }), fact("Calendar", if v.connected { "Connected" } else { "Not connected" })],
    };
    // Another step's rows are other rows.
    let rows = col().key(format!("trip-rows-{}", v.at)).w_full().gap(fit.pick(16.0, 12.0, 10.0)).children(card::divided(l, rows));
    col().w_full().children(wizard::intro(fit, wizard::title(l, fit, title).key("trip-title"), wizard::lead(l, fit, lead))).child(rows)
}

/// The place, as a picture on a card: `w` by `h`, in the colours of the Spaces.
fn postcard(v: &LiveWizard, l: &Look, w: f32, h: f32) -> El {
    let [blue, green, sand, stone] = [0, 2, 3, 5].map(|hue| color(l.t.space_color(hue)));
    let round = |x: f32, y: f32, r: f32, c: Color| el().absolute(w * x - r * w, h * y - r * w).size(r * w * 2.0, r * w * 2.0).radius(r * w).fill(c);
    let from = |y: f32, c: Color| el().absolute(0.0, h * y).size(w, h * (1.0 - y)).fill(c);
    let block = |x: f32, y: f32, wide: f32, c: Color| el().absolute(w * x, h * y).size(w * wide, h * (1.0 - y)).radius(3.0).fill(c);
    let far = |c: Color| mix_oklab(c, l.background, 0.45);
    let scene = match v.place {
        "lakes" => vec![round(0.74, 0.26, 0.07, sand), round(0.72, 1.12, 0.42, far(green)), round(0.2, 1.06, 0.36, green), from(0.74, blue)],
        "coast" => vec![round(0.3, 0.52, 0.11, sand), from(0.52, blue), round(0.86, 1.3, 0.48, sand), round(0.9, 1.44, 0.48, far(sand))],
        _ => vec![
            round(0.8, 0.24, 0.07, sand),
            block(0.06, 0.5, 0.16, far(stone)), block(0.34, 0.3, 0.14, far(stone)), block(0.66, 0.44, 0.18, far(stone)),
            block(0.18, 0.4, 0.18, stone), block(0.5, 0.54, 0.2, stone), block(0.8, 0.6, 0.16, stone), from(0.92, green),
        ],
    };
    el().size(w, h).radius(7.0).clip_rounded(7.0).gradient(mix_oklab(blue, l.background, 0.65), mix_oklab(sand, l.background, 0.7)).children(scene)
}

/// What the step on screen does, drawn: the place, its days in a calendar, the trip put together.
fn picture(v: &LiveWizard, l: &Look, fit: Fit) -> El {
    let (w, h) = fit.figure;
    let (pad, nights) = (10.0, v.nights.parse::<u32>().unwrap_or(0));
    let (w_in, h_in) = (w - pad * 2.0, h - pad * 2.0);
    let name = PLACES.iter().find(|p| p.0 == v.place).map_or("", |p| p.1);
    let bold = |words: &str| text(words.to_string()).font(l.font(14.0, 620.0)).color(l.foreground);
    let quiet = |words: String| text(words).font(l.font(12.0, 450.0)).color(l.muted_foreground);
    let inside = match v.at {
        0 => col().gap(8.0).child(postcard(v, l, w_in, h_in - 26.0)).child(row().w_full().h(18.0).center_y().child(bold(name)).child(spacer()).child(quiet(format!("{nights} nights")))),
        1 => {
            // Connected, the days are in it. Before, they are only marked.
            let (across, down) = (w_in / 7.0, (h_in - 26.0) / 5.0);
            let day = |d: u32| {
                let trip = (10..10 + nights).contains(&d);
                let (fill, ink) = if trip && v.connected { (l.foreground, l.background) } else if trip { (l.accent, l.foreground) } else { (l.background, l.muted_foreground) };
                let side = across.min(down) - 3.0;
                row().w(across).h(down).center().child(row().size(side, side).center().radius(side / 2.0).fill(fill).child(text(d.to_string()).font(l.font(11.0, if trip { 620.0 } else { 450.0 })).color(ink)))
            };
            let week = |n: u32| row().children((n * 7 + 1..=n * 7 + 7).filter(|d| *d <= 31).map(day).collect::<Vec<_>>());
            col().gap(8.0).child(bold("July")).child(col().children((0..5).map(week).collect::<Vec<_>>()))
        }
        _ => {
            let by = if v.train { "By train" } else { "By car" };
            let days = if v.connected { "In your calendar" } else { "Not in your calendar" };
            let facts = col().gap(3.0).child(bold(name)).child(quiet(format!("{nights} nights from 10 July"))).child(quiet(format!("{by}. {days}.")));
            col().gap(10.0).child(postcard(v, l, w_in, h_in - 64.0)).child(facts)
        }
    };
    col().key("trip-drawn").size(w, h).padding(pad).radius(11.0).fill(l.background).edge(l.border_float).shade(l.shadow_dialog).a11y_hidden().child(inside)
}

pub fn view(v: &LiveWizard, l: &Look, w: Width) -> El {
    // Until it is laid out: the least there is at this width.
    let room = v.room.unwrap_or(match w {
        Width::Phone => 288.0,
        Width::Narrow | Width::Wide => 590.0,
        Width::Full => 700.0,
    });
    let narrow = v.window == Show::Narrow;
    let room = if narrow { room.min(NARROW) } else { room };
    let height = if v.window == Show::Short { SHORT } else { HEIGHT };
    let fit = Fit::new(room, height, false);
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
    let window = col().key("trip-window").w_full().h(height).fill(l.sidebar).focusable(true).role("group").label("A trip to plan").on_key_preview(on_key).on_layout(|s: &mut Docs, r: [f32; 4]| s.play.wizard.room = Some(r[2])).child(inside);
    let window = if narrow { window.max_w(NARROW) } else { window };
    row().w_full().justify_center().child(window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_wizard_state_transitions_and_asks_gating() {
        let mut w = LiveWizard::default();
        assert_eq!(w.at, 0);
        assert_eq!(w.shown(), Some(Show::First));
        assert!(!w.asks());
        assert!(w.over.is_none());

        // Step 1 asks until connected.
        w.show(Show::Asks);
        assert_eq!(w.at, 1);
        assert_eq!(w.shown(), Some(Show::Asks));
        assert!(w.asks());
        assert!(!w.connected());

        w.connect();
        assert!(w.connected());
        assert!(!w.asks());
        assert_eq!(w.shown(), None);

        // Moving with Stay/To/Finish/Skip updates `at`, `over`, and clears `shown`.
        w.show(Show::Last);
        assert_eq!(w.at, 2);
        w.go(Move::Stay);
        assert_eq!(w.at, 2);
        assert_eq!(w.shown(), None);
        w.go(Move::To(1));
        assert_eq!(w.at, 1);
        w.go(Move::Finish);
        assert_eq!(w.over, Some(Move::Finish));

        w.show(Show::Narrow);
        assert_eq!(w.at, 0);
        assert_eq!(w.window, Show::Narrow);
        w.go(Move::Skip);
        assert_eq!(w.over, Some(Move::Skip));
    }
}
