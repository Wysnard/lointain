//! The wizard: a few steps to go through in order, one page at a time, over a foot that never moves.

use rune::{Cursor, El, Icon, ScrollSpec, Tx, col, el, row, spacer, text};

use crate::behaviour::wizard::onward;
pub use crate::behaviour::wizard::{Move, move_for_key};
use crate::button::{Button, Size};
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
    /// "Back" and "Continue", which gives way before they touch.
    foot: (f32, f32),
    /// Their arrows. With little room the words stay and these go.
    arrows: bool,
    /// How tall the panel the picture is in is.
    pub panel_h: f32,
    /// The largest 5:4 picture that lies well in the panel. Nothing when there is no panel.
    pub figure: (f32, f32),
}

impl Fit {
    /// For a wizard that is really `w` by `h`, in points: a window's own size, or for a part of one
    /// what `on_layout` says. `tall` when one of the steps holds a lot: the room every step shares
    /// is then taller, so the foot stays in one place across them. It needs a width of about 250.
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
        let foot_w = (sheet_w * (1.0 - share) - side * 2.0).min(PAGE_W) - 10.0;
        let arrows = foot_w >= 240.0;
        let back_w = if arrows { BACK_W } else { 72.0 };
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
            foot: (back_w, (foot_w - back_w - 8.0).clamp(0.0, NEXT_W)),
            arrows,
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

/// The two, one after the other, with their room before what the step holds. Give them to the step's
/// own column with `children`: in one of their own, every step's title would be a new thing to Rune,
/// and fade in on each change of step.
pub fn intro(fit: Fit, title: El, lead: El) -> [El; 2] {
    let under = el().w_full().pt(fit.pick(13.0, 8.0, 8.0)).pb(fit.pick(29.0, 15.0, 10.0)).child(lead);
    [title, under]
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
    behind: Option<El>,
}

impl<'a> Wizard<'a> {
    /// A wizard through `steps`, their names, on the one at `at`. `key` names its pieces on the page:
    /// `key-next`, `key-back`, `key-skip`, `key-step-0`, `key-article` for the step's page, `key-root`
    /// for all of it.
    pub fn new(l: &'a Look, key: impl Into<String>, fit: Fit, steps: impl IntoIterator<Item = impl Into<String>>, at: usize) -> Self {
        let steps: Vec<String> = steps.into_iter().map(Into::into).collect();
        debug_assert!(at < steps.len(), "step {at} of {}", steps.len());
        let at = at.min(steps.len().saturating_sub(1));
        Wizard { l, buttons: l, key: key.into(), fit, steps, at, next: "Continue".into(), skip: None, step_first: false, window: false, body: None, picture: None, behind: None }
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

    /// What lies behind all of it and lets every press through, such as a tint over a window of glass.
    pub fn behind(mut self, ground: Option<El>) -> Self {
        self.behind = ground;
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

    /// Finishes it. `f` hears the presses. The keys are the caller's to hear: its `on_key` gives them
    /// to [`move_for_key`]. After a move the button pressed may be gone (there is no Back on the first
    /// step), so a caller whose keys need the focus puts it back.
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
        // No column of its own around these: what the caller puts on this one (its fill, the way it
        // closes) is then the wizard's, whole.
        col().key(self.part("root")).w_full().h_full().children(self.behind.take()).child(self.header(f)).child(under)
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.key)
    }

    fn header<S: 'static>(&self, f: impl Fn(&mut S, Move, &mut Tx) + Clone + 'static) -> El {
        // On the narrowest, the names and Skip have the row to themselves.
        let (l, wide, tight) = (self.l, self.fit.w > 550.0, self.fit.w < 340.0);
        let mut steps = row().key(self.part("stepper")).gap(if tight { 2.0 } else { 10.0 }).center_y();
        for (i, name) in self.steps.iter().enumerate() {
            if i > 0 && wide {
                steps = steps.child(el().w(26.0).h(1.0).fill(l.line));
            }
            let (on, go) = (i == self.at, f.clone());
            // Not `rune_headless::Tabs`: its arrow keys pick as they move, and here Left and Right
            // belong to the step on screen. The names are pressed, or reached with Tab.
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
            Some(words) => {
                let skip = Button::new(self.buttons, words.clone()).small().quiet().press(move |s: &mut S, tx: &mut Tx| f(s, Move::Skip, tx)).key(self.part("skip"));
                if tight { skip } else { skip.w(SKIP_W) }
            }
            None => el().w(if wide { SKIP_W } else { EDGE }),
        };
        // It also clears macOS's window buttons.
        let across = el().w(if wide { SKIP_W } else if tight { 0.0 } else { EDGE });
        let header = row().key(self.part("header")).w_full().h(HEADER_H).px(if tight { EDGE } else { 18.0 }).center_y();
        let header = if self.window { header.window_drag() } else { header };
        header.child(across).child(spacer()).child(steps).child(spacer()).child(skip)
    }

    fn foot<S: 'static>(&self, f: impl Fn(&mut S, Move, &mut Tx) + Clone + 'static) -> El {
        let (at, go, on) = (self.at, f.clone(), onward(self.at, self.steps.len()));
        let (back_w, next_w) = self.fit.foot;
        let back = if at > 0 {
            let back = Button::new(self.buttons, "Back").large();
            let back = if self.fit.arrows { back.icon(&ARROW_LEFT) } else { back };
            back.press(move |s: &mut S, tx: &mut Tx| f(s, Move::To(at - 1), tx)).key(self.part("back")).w(back_w)
        } else {
            el().key(self.part("back-placeholder")).w(back_w).h(Size::Large.height())
        };
        let next = Button::new(self.buttons, self.next.clone()).large().primary_if(!self.step_first);
        let next = if self.fit.arrows { next.trailing_icon(&ARROW_RIGHT) } else { next };
        let next = next.press(move |s: &mut S, tx: &mut Tx| go(s, on, tx)).key(self.part("next")).w(next_w);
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

    /// The welcome fills a window with no title bar: without this it could not be moved.
    #[test]
    fn its_top_moves_the_window_it_fills() {
        let t = lointain_core::theme::Theme::default_theme();
        let l = Look::new(&t, lointain_core::theme::DEFAULT_SPACE_COLOR);
        let top = |window: bool| Wizard::new(&l, "w", Fit::new(800.0, 600.0, false), ["A", "B"], 0).window(window).header(|_: &mut (), _, _| {}).window_drag_mode();
        assert!(top(true) == row().window_drag().window_drag_mode() && top(false) == row().window_drag_mode());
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
