//! The wizard: a few steps to go through in order, one page at a time, over a foot that never moves.

use rune::{Cursor, El, Icon, Key, KeyEvent, ScrollSpec, Tx, col, el, row, spacer, text};

use crate::button::Button;
use crate::{Edges, Look};

static ARROW_LEFT: Icon = Icon::svg(
    "wizard-arrow-left",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M19 12H5.5M10.5 7L5.5 12l5 5"/></svg>"##,
);
static ARROW_RIGHT: Icon = Icon::svg(
    "wizard-arrow-right",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h13.5M13.5 7l5 5-5 5"/></svg>"##,
);

/// "Skip", and the empty room across from it that keeps the steps in the middle.
const SKIP_W: f32 = 92.0;
/// "Back", and its room on the first step, where there is no back.
const BACK_W: f32 = 100.0;
const NEXT_W: f32 = 166.0;
const HEADER_H: f32 = 42.0;
/// The room around the sheet, and around the picture in it.
const EDGE: f32 = 8.0;
const PICTURE_EDGE: f32 = 12.0;
/// How wide a step's page gets.
const PAGE_W: f32 = 450.0;

// ---- What there is room for ---------------------------------------------------------------------

/// What there is room for, worked out once from the size of the wizard. A step reads it to set its
/// own rows closer together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    w: f32,
    /// The picture's side is narrow, and so is the page's.
    pub narrow: bool,
    /// No room for a picture at all.
    pub single: bool,
    /// The step takes what height there is and scrolls.
    pub short: bool,
    /// Every point of height counts.
    pub tiny: bool,
    /// The picture's share of the width.
    share: f32,
    side: f32,
    foot_h: f32,
    page_h: Option<f32>,
    /// How tall the panel the picture is in is.
    pub panel_h: f32,
    /// The largest 5:4 picture that lies well in the panel. Nothing when there is no panel.
    pub figure: (f32, f32),
}

impl Fit {
    /// For a wizard `w` by `h`. `tall` when one of the steps holds a lot: the room every step
    /// shares is then taller, so the foot stays in one place across them.
    pub fn new(w: f32, h: f32, tall: bool) -> Fit {
        let single = w < 700.0;
        let narrow = (700.0..=860.0).contains(&w);
        let short = h <= if tall { 720.0 } else { 650.0 };
        let (share, side, of_panel) = if single {
            (0.0, (w * 0.05).clamp(16.0, 32.0), 0.0)
        } else if narrow {
            (0.40, 17.0, 0.94)
        } else if w <= 1080.0 {
            (0.46, (w * 0.03).max(20.0), 0.86)
        } else {
            (0.51, (w * 0.05).clamp(30.0, 95.0), 0.86)
        };
        let foot_h = if short { 62.0 } else { 82.0 };
        let sheet_w = (w - EDGE * 2.0).max(0.0);
        let sheet_h = (h - HEADER_H - EDGE).max(0.0);
        let page: f32 = if tall { 580.0 } else { 490.0 };
        let panel_w = (sheet_w * share - PICTURE_EDGE).max(0.0);
        let panel_h = (sheet_h - PICTURE_EDGE * 2.0).max(0.0);
        let figure_w = (panel_w * of_panel).min((panel_h - 24.0).max(0.0) * 1.25);
        Fit {
            w,
            narrow,
            single,
            short,
            tiny: h <= 550.0,
            share,
            side,
            foot_h,
            page_h: (!short).then(|| page.min((sheet_h - foot_h).max(260.0))),
            panel_h,
            figure: (figure_w, figure_w * 0.8),
        }
    }

    /// One of three lengths: with room, `short`, or `tiny`.
    pub fn pick(&self, roomy: f32, short: f32, tiny: f32) -> f32 {
        if self.tiny {
            tiny
        } else if self.short {
            short
        } else {
            roomy
        }
    }
}

// ---- What a press or a key asks for -------------------------------------------------------------

/// What the person asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// To this step, from the steps at the top, Back, Continue or the keys. It can be the one on
    /// screen.
    To(usize),
    /// Continue, on the last step.
    Finish,
    /// Leave without the rest.
    Skip,
}

/// Where Continue leads from step `at` of `total`.
fn onward(at: usize, total: usize) -> Move {
    if at + 1 < total { Move::To(at + 1) } else { Move::Finish }
}

/// What a key means on step `at` of `total`: ⌘ or ⌥ with Left and Right goes back and on, and stays
/// where it is at the ends. Return is Continue. Any other key is the step's own.
pub fn move_for_key(ev: &KeyEvent, at: usize, total: usize) -> Option<Move> {
    let m = ev.mods;
    match ev.key {
        Key::Left if (m.cmd || m.alt) && !m.ctrl && !m.shift => Some(Move::To(at.saturating_sub(1))),
        Key::Right if (m.cmd || m.alt) && !m.ctrl && !m.shift => Some(Move::To((at + 1).min(total.saturating_sub(1)))),
        Key::Enter if !m.cmd && !m.alt && !m.ctrl => Some(onward(at, total)),
        _ => None,
    }
}

// ---- What a step's page starts with -------------------------------------------------------------

/// The step's title.
pub fn title(l: &Look, fit: Fit, words: impl Into<String>) -> El {
    let size = if fit.short { 30.0 } else { (fit.w * 0.031).clamp(33.0, 48.0) };
    text(words.into()).font(l.font(size, 520.0).tracking(-0.045 * size).lh(size * 1.09)).color(l.ink).wrap()
}

/// A sentence or two under the title: what the step is for.
pub fn lead(l: &Look, fit: Fit, words: impl Into<String>) -> El {
    let size = if fit.short { 14.0 } else { 16.0 };
    text(words.into()).font(l.font(size, 420.0).tracking(-0.01 * size).lh(size * 1.55)).color(l.muted).wrap().w_full()
}

/// The two together, with their room before what the step holds.
pub fn intro(fit: Fit, title: El, lead: El) -> El {
    let under = el().w_full().pt(fit.pick(13.0, 8.0, 8.0)).pb(fit.pick(29.0, 15.0, 10.0)).child(lead);
    col().w_full().child(title).child(under)
}

// ---- The wizard ---------------------------------------------------------------------------------

/// A few steps to go through in order: their names at the top, the page of the one on screen with a
/// picture beside it, and Back and Continue in a foot that stays where it is. It lies on the frame
/// of its window (`Look::frame`), which the caller draws, and fills the room it is given.
pub struct Wizard<'a> {
    l: &'a Look,
    buttons: &'a Look,
    key: String,
    fit: Fit,
    steps: Vec<String>,
    at: usize,
    next: String,
    skip: Option<String>,
    step_first: bool,
    window: bool,
    body: Option<El>,
    picture: Option<Vec<El>>,
}

impl<'a> Wizard<'a> {
    /// A wizard through `steps`, their names, on the one at `at`. `key` names its pieces on the page:
    /// `key-next`, `key-back`, `key-skip`, `key-step-0`, `key-article` for the step's page.
    pub fn new(l: &'a Look, key: impl Into<String>, fit: Fit, steps: impl IntoIterator<Item = impl Into<String>>, at: usize) -> Self {
        let steps = steps.into_iter().map(Into::into).collect();
        Wizard { l, buttons: l, key: key.into(), fit, steps, at, next: "Continue".into(), skip: None, step_first: false, window: false, body: None, picture: None }
    }

    /// The page of the step on screen. It scrolls when it is too tall.
    pub fn body(mut self, page: El) -> Self {
        self.body = Some(page);
        self
    }

    /// What is drawn beside the page, from the back to the front, in the middle of a panel of sky.
    /// `Fit::figure` is the size of one that lies well there. Left out when there is no room.
    pub fn picture(mut self, layers: impl IntoIterator<Item = El>) -> Self {
        self.picture = Some(layers.into_iter().collect());
        self
    }

    /// What the button that goes on says: on the last step, what happens then.
    pub fn next(mut self, words: impl Into<String>) -> Self {
        self.next = words.into();
        self
    }

    /// A button at the top that leaves without the rest.
    pub fn skip(mut self, words: impl Into<String>) -> Self {
        self.skip = Some(words.into());
        self
    }

    /// The step has a primary button of its own, so going on is the plain one.
    pub fn step_first(mut self, first: bool) -> Self {
        self.step_first = first;
        self
    }

    /// The look its own buttons keep, when the step tries out a colour on the rest.
    pub fn buttons_in(mut self, look: &'a Look) -> Self {
        self.buttons = look;
        self
    }

    /// It fills a whole window, which is moved by the wizard's top.
    pub fn window(mut self, window: bool) -> Self {
        self.window = window;
        self
    }

    /// Finishes it. `f` hears where the person wants to go: see [`move_for_key`] for the keys.
    pub fn on_move<S: 'static>(mut self, f: impl Fn(&mut S, Move, &mut Tx) + Clone + 'static) -> El {
        let fit = self.fit;
        let body = self.body.take().unwrap_or_else(el);
        let picture = self.picture.take().filter(|_| !fit.single);

        let article = col().key(self.part("article")).w_full().max_w(PAGE_W).px(5.0).py(fit.pick(12.0, 15.0, 10.0)).scroll(ScrollSpec::default()).child(body);
        // One height for every step, so the foot is in the same place on all of them.
        let article = match fit.page_h {
            Some(h) => article.h(h),
            None => article.grow(1.0).min_h(0.0),
        };
        let share = if picture.is_some() { fit.share } else { 0.0 };
        let mut left = col().key(self.part("left")).w(0.0).min_w(0.0).grow((1.0 - share) * 100.0).h_full().px(fit.side).items_center();
        if !fit.short {
            left = left.child(spacer());
        }
        left = left.child(article).child(self.foot(f.clone()));
        if !fit.short {
            left = left.child(spacer());
        }

        let l = self.l;
        let mut sheet = row().key(self.part("card")).w_full().grow(1.0).min_h(0.0).radius(12.0).fill(l.page).shade(l.shadow_page).clip_rounded(12.0).child(left);
        if let Some(layers) = picture {
            let panel = col().key(self.part("picture")).w_full().h_full().radius(9.0).clip_rounded(9.0).gradient(l.sky, l.sky_low).center().children(layers);
            sheet = sheet.child(col().w(0.0).min_w(0.0).grow(share * 100.0).h_full().pt(PICTURE_EDGE).pr(PICTURE_EDGE).pb(PICTURE_EDGE).child(panel));
        }
        let under = col().w_full().grow(1.0).min_h(0.0).px(EDGE).pb(EDGE).child(sheet);
        col().key(self.key.clone()).w_full().h_full().child(self.header(f)).child(under)
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.key)
    }

    fn header<S: 'static>(&self, f: impl Fn(&mut S, Move, &mut Tx) + Clone + 'static) -> El {
        let (l, wide) = (self.l, self.fit.w > 550.0);
        let mut steps = row().key(self.part("stepper")).gap(10.0).center_y();
        for (i, name) in self.steps.iter().enumerate() {
            if i > 0 && wide {
                steps = steps.child(el().w(26.0).h(1.0).fill(l.line));
            }
            let (on, go) = (i == self.at, f.clone());
            steps = steps.child(
                row()
                    .key(self.part(&format!("step-{i}")))
                    .h(28.0)
                    .px(6.0)
                    .center_y()
                    .radius(7.0)
                    .hover_fill(l.wash(0.05))
                    .cursor(Cursor::Pointer)
                    .role("tab")
                    .focusable(true)
                    .focus_selected(on)
                    .label(name.clone())
                    .on_press(move |s: &mut S, tx: &mut Tx| go(s, Move::To(i), tx))
                    .child(text(name.clone()).font(l.font(12.0, if on { 620.0 } else { 450.0 })).color(if on { l.ink } else { l.muted })),
            );
        }
        let skip = match &self.skip {
            Some(words) => Button::new(self.buttons, words.clone()).small().quiet().press(move |s: &mut S, tx: &mut Tx| f(s, Move::Skip, tx)).key(self.part("skip")).w(SKIP_W),
            None => el().w(if wide { SKIP_W } else { EDGE }),
        };
        // It also clears macOS's window buttons.
        let across = el().w(if wide { SKIP_W } else { EDGE });
        let header = row().key(self.part("header")).w_full().h(HEADER_H).px(18.0).center_y();
        let header = if self.window { header.window_drag() } else { header };
        header.child(across).child(spacer()).child(steps).child(spacer()).child(skip)
    }

    fn foot<S: 'static>(&self, f: impl Fn(&mut S, Move, &mut Tx) + Clone + 'static) -> El {
        let (at, go, on) = (self.at, f.clone(), onward(self.at, self.steps.len()));
        let back = if at > 0 {
            Button::new(self.buttons, "Back").large().icon(&ARROW_LEFT).press(move |s: &mut S, tx: &mut Tx| f(s, Move::To(at - 1), tx)).key(self.part("back")).w(BACK_W)
        } else {
            el().w(BACK_W)
        };
        let next = Button::new(self.buttons, self.next.clone()).large().primary_if(!self.step_first).trailing_icon(&ARROW_RIGHT);
        let next = next.press(move |s: &mut S, tx: &mut Tx| go(s, on, tx)).key(self.part("next")).w(NEXT_W);
        col()
            .key(self.part("footer"))
            .w_full()
            .max_w(PAGE_W)
            .h(self.fit.foot_h)
            .child(el().w_full().h(1.0).fill(self.l.line))
            .child(row().w_full().grow(1.0).px(5.0).center_y().child(back).child(spacer()).child(next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    #[test]
    fn the_keys_go_back_and_on_and_stay_at_the_ends() {
        let press = |key: Key, mods: Mods, at| move_for_key(&KeyEvent { key, mods }, at, 3);
        let (none, cmd, alt) = (Mods::default(), Mods { cmd: true, ..Mods::default() }, Mods { alt: true, ..Mods::default() });
        for m in [cmd, alt] {
            assert_eq!([0, 1, 2].map(|at| press(Key::Left, m, at)), [0, 0, 1].map(|i| Some(Move::To(i))));
            assert_eq!([0, 1, 2].map(|at| press(Key::Right, m, at)), [1, 2, 2].map(|i| Some(Move::To(i))));
            assert_eq!(press(Key::Enter, m, 0), None, "a chord is not Continue");
        }
        assert_eq!([0, 1, 2].map(|at| press(Key::Enter, none, at)), [Some(Move::To(1)), Some(Move::To(2)), Some(Move::Finish)]);
        assert_eq!((press(Key::Left, none, 1), press(Key::Down, none, 1)), (None, None), "the step's own");
        assert_eq!(press(Key::Left, Mods { shift: true, ..cmd }, 1), None);
    }

    #[test]
    fn the_picture_gives_way_first() {
        assert!(Fit::new(690.0, 800.0, false).single && !Fit::new(700.0, 800.0, false).single);
        assert_eq!(Fit::new(690.0, 800.0, false).figure, (0.0, 0.0));
        for (w, h) in [(720.0, 480.0), (1000.0, 700.0), (1320.0, 860.0), (2400.0, 700.0)] {
            let fit = Fit::new(w, h, true);
            assert!(fit.figure.1 <= fit.panel_h && fit.figure.0 <= (w - 16.0) * fit.share, "{w}x{h}: {fit:?}");
        }
    }
}
