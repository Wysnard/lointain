//! The wizard: a few steps to go through in order, one page at a time, over a foot that never moves.

use crate::Text;
use rune::{Cursor, El, Icon, ScrollSpec, Tx, col, el, row, spacer, text};

use crate::behaviour::wizard::onward;
pub use crate::behaviour::wizard::{Move, is_taken, keep_focus, move_for_key};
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
    /// what `on_layout` says. It needs a width of about 250. `tall` when one of the steps holds a lot:
    /// the room every step shares is then taller, so the foot stays in one place across them. Its
    /// `narrow`, `single`, `short` and `tiny` say what gave way, for a step that lays itself out by
    /// them. `pick` gives one of three lengths by the same.
    pub fn new(w: f32, h: f32, tall: bool) -> Fit {
        let single = w < 600.0;
        let narrow = (600.0..=860.0).contains(&w);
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

    /// How large a step's title is.
    pub fn title_size(&self) -> f32 {
        if self.short { 30.0 } else { (self.w * 0.031).clamp(33.0, 48.0) }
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
    let size = fit.title_size();
    text(words.into()).font(l.fixed(size, 520.0).tracking(-0.045 * size).lh(size * 1.09)).color(l.foreground).wrap()
}

/// A sentence or two under the title: what the step is for.
pub fn lead(l: &Look, fit: Fit, words: impl Into<String>) -> El {
    let role = if fit.short { Text::Body } else { Text::Title };
    let size = l.points(role);
    text(words.into()).font(l.font(role, 420.0).tracking(-0.01 * size).lh(size * 1.55)).color(l.muted_foreground).wrap().w_full()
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
    name: Option<El>,
    step_first: bool,
    waits: bool,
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
        Wizard { l, buttons: l, key: key.into(), fit, steps, at, next: "Continue".into(), skip: None, name: None, step_first: false, waits: false, window: false, body: None, picture: None, behind: None }
    }

    /// The page of the step on screen. It scrolls when it is too tall.
    pub fn body(mut self, page: El) -> Self {
        self.body = Some(page);
        self
    }

    /// What is drawn beside the page, on a panel of sky. The last lies in the middle. Any before it lie
    /// behind and place themselves, with `pin` or `absolute`.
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

    /// What the button that goes on says, in two or three short words: on the last step, what happens
    /// then.
    pub fn next(mut self, words: impl Into<String>) -> Self {
        self.next = words.into();
        self
    }

    /// A button at the top that leaves without the rest.
    pub fn skip(mut self, words: impl Into<String>) -> Self {
        self.skip = Some(words.into());
        self
    }

    /// Whose it is, small, at the top left past a window's own buttons, on every step. Left out when
    /// the top is narrow.
    pub fn name(mut self, name: El) -> Self {
        self.name = Some(name);
        self
    }

    /// The step has a primary button of its own, so going on is the plain one.
    pub fn step_first(mut self, first: bool) -> Self {
        self.step_first = first;
        self
    }

    /// The step asks something that has to be answered first: the button that goes on is faded. The
    /// caller holds back the keys and the names at the top, which lead there too.
    pub fn waits(mut self, waits: bool) -> Self {
        self.waits = waits;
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

    /// Finishes it. `f` hears the presses. The keys are the caller's to hear, with `on_key_preview`:
    /// those not [`is_taken`] go to [`move_for_key`]. After a move the button pressed may be gone (there
    /// is no Back on the first step): [`keep_focus`] sees to that.
    pub fn on_move<S: 'static>(mut self, f: impl Fn(&mut S, Move, &mut Tx) + Clone + 'static) -> El {
        let fit = self.fit;
        let body = self.body.take().unwrap_or_else(el);
        let name = self.name.take();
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
        let mut sheet = row().key(self.part("card")).w_full().grow(1.0).min_h(0.0).radius(12.0).fill(l.background).shade(l.shadow_page).clip_rounded(12.0).child(left);
        if let Some(layers) = picture {
            let panel = col().key(self.part("picture")).w_full().h_full().radius(9.0).clip_rounded(9.0).gradient(l.sky, l.sky_low).center().children(layers);
            sheet = sheet.child(col().w(0.0).min_w(0.0).grow(share * 100.0).h_full().pt(PICTURE_EDGE).pr(PICTURE_EDGE).pb(PICTURE_EDGE).child(panel));
        }
        let under = col().w_full().grow(1.0).min_h(0.0).px(EDGE).pb(EDGE).child(sheet);
        // No column of its own around these: what the caller puts on this one (its fill, the way it
        // closes) is then the wizard's, whole.
        col().key(self.part("root")).w_full().h_full().children(self.behind.take()).child(self.header(name, f)).child(under)
    }

    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.key)
    }

    fn header<S: 'static>(&self, name: Option<El>, f: impl Fn(&mut S, Move, &mut Tx) + Clone + 'static) -> El {
        let skip_w = self.l.tall(SKIP_W);
        let (l, wide, tight) = (self.l, self.fit.w > 550.0, self.fit.w < 340.0);
        let mut steps = row().key(self.part("stepper")).role("tablist").gap(if tight { 2.0 } else { 10.0 }).center_y();
        let all = self.names_fit(wide);
        for (i, name) in self.steps.iter().enumerate() {
            let (on, go) = (i == self.at, f.clone());
            if !on && !all {
                continue;
            }
            if i > 0 && wide && all {
                steps = steps.child(el().w(26.0).h(1.0).fill(l.border));
            }
            let blocked = self.waits && i > self.at;
            // Not `rune_headless::Tabs`: its arrow keys pick as they move, and here Left and Right
            // belong to the step on screen. The names are pressed, or reached with Tab.
            let mut tab = row()
                .key(self.part(&format!("step-{i}")))
                .h(l.tall(28.0))
                .px(6.0)
                .center_y()
                .radius(7.0)
                .role("tab")
                .focusable(!blocked)
                .aria_disabled(blocked)
                .focus_selected(on)
                .label(name.clone())
                .child(text(name.clone()).font(l.font(Text::Detail, if on { 620.0 } else { 450.0 })).color(if on { l.foreground } else { l.muted_foreground }));
            if blocked {
                tab = tab.opacity(0.45);
            } else {
                tab = tab
                    .hover_fill(l.accent)
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut S, tx: &mut Tx| go(s, Move::To(i), tx));
            }
            steps = steps.child(tab);
        }
        if !all {
            steps = steps.child(text(format!("{} of {}", self.at + 1, self.steps.len())).key(self.part("place")).font(l.font(Text::Detail, 450.0)).color(l.muted_foreground));
        }
        let skip = match &self.skip {
            Some(words) => {
                let skip = Button::new(self.buttons, words.clone()).small().quiet().press(move |s: &mut S, tx: &mut Tx| f(s, Move::Skip, tx)).key(self.part("skip"));
                if wide { skip.w(skip_w) } else { skip }
            }
            None => el().w(if wide { skip_w } else { 0.0 }),
        };
        // It also clears macOS's window buttons.
        let across = el().w(if wide { skip_w } else { 0.0 });
        let header = row().key(self.part("header")).w_full().h(l.tall(HEADER_H)).px(if wide { 18.0 } else { EDGE }).center_y();
        let header = if self.window { header.window_drag() } else { header };
        let name = name.filter(|_| wide).map(|name| row().key(self.part("name")).absolute(skip_w, 0.0).h(l.tall(HEADER_H)).center_y().inert().child(name));
        header.children(name).child(across).child(spacer()).child(steps).child(spacer()).child(skip)
    }

    /// Whether every name has its room at the top, by the length of the words: when not, only the one
    /// on screen shows, with its place among them.
    fn names_fit(&self, wide: bool) -> bool {
        let skip_w = self.buttons.tall(SKIP_W);
        // The guesses are for 13 pt.
        let grown = self.buttons.points(Text::Detail) / 13.0;
        let words = |words: &str, per: f32| words.chars().count() as f32 * per * grown;
        let between = if wide { 46.0 } else if self.fit.w < 340.0 { 2.0 } else { 10.0 };
        let names: f32 = self.steps.iter().map(|name| words(name, 6.6) + 12.0).sum::<f32>() + between * self.steps.len().saturating_sub(1) as f32;
        let ends = if wide { (skip_w + 18.0) * 2.0 } else { self.skip.as_ref().map_or(0.0, |s| words(s, 7.0) + 20.0) + EDGE * 2.0 };
        names + ends <= self.fit.w
    }

    fn foot<S: 'static>(&self, f: impl Fn(&mut S, Move, &mut Tx) + Clone + 'static) -> El {
        let (at, go, on) = (self.at, f.clone(), onward(self.at, self.steps.len()));
        let (back_w, next_w) = self.fit.foot;
        let (back_w, next_w) = (self.buttons.tall(back_w), next_w * self.buttons.t.font.scale);
        let back = if at > 0 {
            let back = Button::new(self.buttons, "Back").large();
            let back = if self.fit.arrows { back.icon(&ARROW_LEFT) } else { back };
            back.press(move |s: &mut S, tx: &mut Tx| f(s, Move::To(at - 1), tx)).key(self.part("back")).w(back_w)
        } else {
            el().key(self.part("back-placeholder")).w(back_w).h(self.buttons.tall(Size::Large.height()))
        };
        let next = Button::new(self.buttons, self.next.clone()).large().primary_if(!self.step_first).disabled(self.waits);
        let next = if self.fit.arrows { next.trailing_icon(&ARROW_RIGHT) } else { next };
        let next = next.press(move |s: &mut S, tx: &mut Tx| go(s, on, tx)).key(self.part("next")).w(next_w);
        col()
            .key(self.part("footer"))
            .w_full()
            .max_w(PAGE_W)
            .h(self.fit.foot_h)
            .child(el().w_full().h(1.0).fill(self.l.border))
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
        let top = |window: bool| Wizard::new(&l, "w", Fit::new(800.0, 600.0, false), ["A", "B"], 0).window(window).header(None, |_: &mut (), _, _| {}).window_drag_mode();
        assert!(top(true) == row().window_drag().window_drag_mode() && top(false) == row().window_drag_mode());
    }

    #[test]
    fn the_names_give_way_to_the_one_on_screen() {
        let t = lointain_core::theme::Theme::default_theme();
        let l = Look::new(&t, lointain_core::theme::DEFAULT_SPACE_COLOR);
        let fit = |w: f32, names: &[&str]| Wizard::new(&l, "w", Fit::new(w, 600.0, false), names.iter().copied(), 0).skip("Skip setup").names_fit(w > 550.0);
        let four = ["Welcome", "Make it yours", "Your agent", "Start browsing"];
        assert!(fit(720.0, &four), "the welcome's smallest window shows them all");
        assert!(!fit(400.0, &four) && fit(254.0, &["Start", "Agent", "Ready"]));
    }

    #[test]
    fn the_picture_gives_way_first() {
        assert!(Fit::new(590.0, 800.0, false).single && !Fit::new(600.0, 800.0, false).single);
        assert_eq!(Fit::new(590.0, 800.0, false).figure, (0.0, 0.0));
        for (w, h) in [(600.0, 400.0), (720.0, 480.0), (1000.0, 700.0), (1320.0, 860.0), (2400.0, 700.0)] {
            let fit = Fit::new(w, h, true);
            assert!(fit.figure.1 <= fit.panel_h && fit.figure.0 <= (w - 16.0) * fit.share, "{w}x{h}: {fit:?}");
        }
    }
}
