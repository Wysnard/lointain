//! The colour picker: any colour at all, by eye or by its code, and the round swatches that offer a
//! few good ones beside it.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::OnceLock;

use rune::{Color, Cursor, El, Key, KeyEvent, Pixels, TextEdit, Transition, Tx, col, el, row, text};
use rune_headless::{ColorPickerLabel, Hsv};

use crate::button::{Button, danger_ink};
use crate::field::Field;
use crate::{Look, color, mix_oklab};

const SQUARE_H: f32 = 112.0;
const SQUARE_THUMB: f32 = 13.0;
const HUE_H: f32 = 18.0;
const HUE_THUMB: f32 = 15.0;
/// The hue a grey starts from, so that the square is not red for no reason.
const FIRST_HUE: f32 = 217.0;

// ---- What is picked -----------------------------------------------------------------------------

/// What the pointer has to do with a picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pointer {
    Away,
    /// It has hold of the square or the strip.
    Holds,
    /// It still does, but its drag was forgotten: Rune has yet to end it.
    Forgotten,
}

/// The colour in a picker, as it is being chosen: the caller keeps one for each picker.
#[derive(Clone, Debug)]
pub struct Picked {
    /// Hue, `0.0..=360.0`. A grey has none, so it leaves this where it was.
    pub h: f32,
    /// Saturation, `0.0..=1.0`.
    pub s: f32,
    /// Brightness, `0.0..=1.0`.
    pub v: f32,
    /// What is in the text field, which may not be a colour yet.
    pub typed: TextEdit,
    /// Says under the picker that what was typed is no colour.
    pub error: bool,
    hex: String,
    pointer: Pointer,
}

impl Default for Picked {
    fn default() -> Self {
        Picked::new("#C8C8C8")
    }
}

impl Picked {
    /// Starts at `hex` (`#rgb` or `#rrggbb`), or at grey when it is no colour.
    pub fn new(hex: &str) -> Self {
        let mut p = Picked { h: FIRST_HUE, s: 0.0, v: 0.0, typed: TextEdit::new(""), error: false, hex: String::new(), pointer: Pointer::Away };
        if !p.set(hex) {
            p.set("#C8C8C8");
        }
        p
    }

    /// The colour, as `#RRGGBB`. What is typed counts from the moment it is a colour.
    pub fn hex(&self) -> &str {
        &self.hex
    }

    /// Goes to `hex`, in the text field too. False, and nothing changes, when it is no colour.
    pub fn set(&mut self, hex: &str) -> bool {
        let took = self.take(hex);
        if took {
            self.typed = TextEdit::new(&self.hex);
        }
        took
    }

    /// Follows the text field, once what is in it is a colour.
    pub fn follow_typed(&mut self) {
        let raw = self.typed.text.clone();
        self.take(&raw);
    }

    /// Goes to the colour at `h`, `s` and `v`, in the text field too.
    pub fn set_hsv(&mut self, h: f32, s: f32, v: f32) {
        (self.h, self.s, self.v) = (h.clamp(0.0, 360.0), s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
        let [r, g, b] = hsv_to_rgb(self.h, self.s, self.v);
        self.hex = format!("#{r:02X}{g:02X}{b:02X}");
        self.typed = TextEdit::new(&self.hex);
        self.error = false;
    }

    /// Forgets the drag under way, for a picker that is closed in the middle of one. True when
    /// there was one: `on_hold` will not hear its end.
    pub fn let_go(&mut self) -> bool {
        let held = self.pointer == Pointer::Holds;
        if held {
            self.pointer = Pointer::Forgotten;
        }
        held
    }

    fn take(&mut self, raw: &str) -> bool {
        let Some(hex) = read_hex(raw) else { return false };
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).expect("read_hex gives six digits");
        (self.h, self.s, self.v) = rgb_to_hsv([byte(1), byte(3), byte(5)], self.h);
        self.hex = hex;
        self.error = false;
        true
    }

    /// Whether what is typed is a colour, and says so under the picker when it is not.
    fn check(&mut self) -> bool {
        let good = read_hex(&self.typed.text).is_some();
        if good {
            self.follow_typed();
        }
        self.error = !good;
        good
    }

    /// Goes where the square or the strip says. A forgotten drag says no more, though Rune still
    /// ends it, with the colour under the pointer or the one it began at.
    fn follow(&mut self, to: Hsv) {
        if self.pointer != Pointer::Forgotten {
            self.set_hsv(to.h, to.s, to.v);
        }
    }

    /// The pointer took hold, or let go. False for the end of a forgotten drag.
    fn hold(&mut self, held: bool) -> bool {
        let was = std::mem::replace(&mut self.pointer, if held { Pointer::Holds } else { Pointer::Away });
        held || was == Pointer::Holds
    }
}

/// `#rgb`, `#rrggbb`, and both without the `#`, as `#RRGGBB`. Nothing for anything else.
pub fn read_hex(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let digits = raw.strip_prefix('#').unwrap_or(raw);
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match digits.len() {
        3 => Some(format!("#{}", digits.chars().flat_map(|c| [c, c]).collect::<String>().to_ascii_uppercase())),
        6 => Some(format!("#{}", digits.to_ascii_uppercase())),
        _ => None,
    }
}

/// Hue, saturation and brightness. A grey has no hue: it gets `prior`.
fn rgb_to_hsv(rgb: [u8; 3], prior: f32) -> (f32, f32, f32) {
    let [r, g, b] = rgb.map(|c| f64::from(c) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0.0 {
        return (prior.clamp(0.0, 360.0), 0.0, max as f32);
    } else if max == r {
        (g - b) / d
    } else if max == g {
        2.0 + (b - r) / d
    } else {
        4.0 + (r - g) / d
    };
    (((360.0 + 60.0 * h) % 360.0) as f32, (d / max) as f32, max as f32)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let [h, s, v] = [h, s, v].map(f64::from);
    [5.0, 3.0, 1.0].map(|n| {
        let k = (n + h / 60.0) % 6.0;
        (255.0 * v * (1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0))).round().clamp(0.0, 255.0) as u8
    })
}

fn opaque([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}

/// Every saturation and brightness of `hue`. The last one drawn is kept, to the quarter of a
/// degree, so a drag in the square makes no picture.
fn square_pixels(hue: f32) -> Pixels {
    const N: u32 = 64;
    thread_local! {
        static LAST: RefCell<Option<(u16, Pixels)>> = const { RefCell::new(None) };
    }
    let key = (hue * 4.0).round() as u16;
    LAST.with_borrow_mut(|last| match last {
        Some((k, px)) if *k == key => px.clone(),
        _ => {
            let at = |i: u32| i as f32 / (N - 1) as f32;
            let rgba = (0..N).flat_map(|y| (0..N).flat_map(move |x| opaque(hsv_to_rgb(hue, at(x), 1.0 - at(y))))).collect();
            let px = Pixels::from_rgba(N, N, rgba);
            *last = Some((key, px.clone()));
            px
        }
    })
}

fn hue_pixels() -> &'static Pixels {
    static HUES: OnceLock<Pixels> = OnceLock::new();
    HUES.get_or_init(|| Pixels::from_rgba(360, 1, (0..360).flat_map(|x| opaque(hsv_to_rgb(x as f32 / 359.0 * 360.0, 1.0, 1.0))).collect()))
}

// ---- The picker ---------------------------------------------------------------------------------

type Run<S> = Rc<dyn Fn(&mut S, &mut Tx)>;
type Hold<S> = Rc<dyn Fn(&mut S, bool)>;
type Apply<S> = Rc<dyn Fn(&mut S, &str, &mut Tx)>;

/// A square for how strong and how bright, a strip for the hue, and the colour's code to read or
/// to type. The caller keeps a [`Picked`], which has the colour at every moment.
pub struct ColorPicker<'a, S> {
    l: &'a Look,
    key: String,
    label: String,
    picked: &'a Picked,
    width: f32,
    disabled: bool,
    apply: Option<(String, Apply<S>)>,
    escape: Option<Run<S>>,
    hold: Option<Hold<S>>,
}

impl<'a, S: 'static> ColorPicker<'a, S> {
    /// A picker showing `picked`. `key` names it on the page: its square is `key-field`, its strip
    /// `key-hue` and its text field `key-hex-input`. `label` is the text field's name for a screen reader.
    pub fn new(l: &'a Look, key: impl Into<String>, label: impl Into<String>, picked: &'a Picked) -> Self {
        ColorPicker { l, key: key.into(), label: label.into(), picked, width: 230.0, disabled: false, apply: None, escape: None, hold: None }
    }

    /// How wide it is.
    pub fn width(mut self, points: f32) -> Self {
        self.width = points;
        self
    }

    /// Faded, and can't be changed.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Adds a button with these words, for a colour that is only tried until it is pressed. It
    /// runs with the colour as `#RRGGBB`, and so does Return in the text field. When what was typed
    /// is no colour, the picker says so and nothing runs.
    pub fn apply(mut self, words: impl Into<String>, f: impl Fn(&mut S, &str, &mut Tx) + 'static) -> Self {
        self.apply = Some((words.into(), Rc::new(f)));
        self
    }

    /// Runs when Escape is pressed anywhere in it.
    pub fn on_escape(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.escape = Some(Rc::new(f));
        self
    }

    /// Runs with `true` when the pointer takes hold of the square or the strip, and with `false`
    /// when it lets go: for a window with something under the pointer that must not see the drag.
    pub fn on_hold(mut self, f: impl Fn(&mut S, bool) + 'static) -> Self {
        self.hold = Some(Rc::new(f));
        self
    }

    /// The picker. `f` says where the caller keeps what is picked.
    pub fn edit(self, f: impl for<'b> Fn(&'b mut S) -> &'b mut Picked + Copy + 'static) -> El {
        let ColorPicker { l, key, label, picked: p, width, disabled, apply, escape, hold } = self;
        let edge = if l.dark { Color::WHITE.alpha(0.14) } else { Color::BLACK.alpha(0.08) };
        let shown = color(&p.hex);
        let faded = |e: El| if disabled { e.opacity(0.45) } else { e };

        // What the square and the strip share. Each has its own, as a drag gives it the focus.
        let wiring = |part: &str| {
            let own = format!("{key}-{part}");
            let hold = hold.clone();
            rune_headless::ColorPicker::new(Hsv { h: p.h, s: p.s, v: p.v })
                .disabled(disabled)
                // The thumb stays inside the strip, so its middle goes from half of it to half of it.
                .track_inset(HUE_THUMB * 0.5)
                .plane_steps(0.01, 0.05)
                .hue_steps(1.0, 15.0)
                .labels(|part| (part == ColorPickerLabel::Square).then(|| "Saturation and brightness. Use arrow keys.".into()))
                .on_change(move |s: &mut S, to, tx| {
                    f(s).follow(to);
                    tx.instant();
                })
                .on_hold(move |s: &mut S, held, tx| {
                    if held {
                        tx.focus(own.clone(), false);
                    }
                    if f(s).hold(held)
                        && let Some(hold) = &hold
                    {
                        hold(s, held);
                    }
                })
        };
        let face = |part: &str, cursor: Cursor| {
            let e = el().key(format!("{key}-{part}")).w_full();
            if disabled { e } else { e.cursor(cursor) }
        };
        let escapes = |e: El| match escape.clone() {
            Some(run) if !disabled => e.chain_on_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
                let out = ev.key == Key::Escape;
                if out {
                    run(s, tx);
                }
                out
            }),
            _ => e,
        };
        let thumb = |part: &str, size: f32, fill: Color| {
            el().key(format!("{key}-{part}-thumb")).inert().instant_changes().size(size, size).radius(size * 0.5).fill(fill).border(2.0, Color::WHITE)
        };

        let square = face("field", Cursor::Crosshair)
            .h(SQUARE_H)
            .radius(7.0)
            .child(el().w_full().h_full().radius(7.0).pixels(&square_pixels(p.h)).border(1.0, edge))
            .child(
                thumb("field", SQUARE_THUMB, shown)
                    .shadow(0.0, 3.0, Color::BLACK.alpha(0.50))
                    .absolute(p.s * width - SQUARE_THUMB * 0.5, (1.0 - p.v) * SQUARE_H - SQUARE_THUMB * 0.5),
            );

        let [r, g, b] = hsv_to_rgb(p.h, 1.0, 1.0);
        let hue = face("hue", Cursor::Pointer)
            .h(HUE_H)
            .child(el().w_full().h(10.0).radius(5.0).pixels(hue_pixels()).border(1.0, edge).absolute(0.0, 4.0))
            .child(
                thumb("hue", HUE_THUMB, color(&format!("#{r:02X}{g:02X}{b:02X}")))
                    .shadow(1.0, 4.0, Color::BLACK.alpha(0.38))
                    .absolute(p.h / 360.0 * (width - HUE_THUMB).max(0.0), (HUE_H - HUE_THUMB) * 0.5),
            );
        let (square, hue) = (escapes(wiring("field").wire_plane(square)), escapes(wiring("hue").wire_hue(hue)));

        let sample = el().key(format!("{key}-sample")).size(28.0, 28.0).radius(7.0).fill(shown).border(1.0, edge).shrink_by(0.0);
        let (words, run) = apply.map_or((None, None), |(words, run)| (Some(words), Some(run)));
        let done = move |s: &mut S, tx: &mut Tx| {
            let picked = f(s);
            let good = picked.check();
            let hex = picked.hex.clone();
            if good && let Some(run) = &run {
                run(s, &hex, tx);
            }
            tx.animated();
        };
        let typed = Field::new(l, format!("{key}-hex-input"), label, &p.typed)
            .placeholder("#A1B2C3")
            .small()
            .mono(true)
            .error(p.error)
            .disabled(disabled)
            .on_change(move |s: &mut S, _| f(s).follow_typed())
            .on_enter(done.clone())
            .on_key(move |s: &mut S, ev, tx| ev.key == Key::Escape && escape.as_ref().map(|run| run(s, tx)).is_some())
            .edit(move |s: &mut S| &mut f(s).typed)
            .grow(1.0);
        let mut form = row().key(format!("{key}-form")).w_full().gap(6.0).center_y().child(faded(sample)).child(typed);
        if let Some(words) = words {
            form = form.child(Button::new(l, words).small().primary().disabled(disabled).press(done).key(format!("{key}-apply")));
        }

        let all = col()
            .key(format!("{key}-picker"))
            .w(width)
            .gap(9.0)
            .transition(Transition::none())
            .instant_entrances()
            .child(faded(square))
            .child(faded(hue))
            .child(form);
        if !p.error {
            return all;
        }
        let wrong = text("Enter 3 or 6 hex digits.").key(format!("{key}-error")).role("alert");
        all.child(wrong.font(l.font(11.0, 500.0)).color(danger_ink(l)).px(2.0))
    }
}

// ---- Swatch -------------------------------------------------------------------------------------

/// One colour to pick from a row of a few: round, with a ring when it is the one picked.
pub struct Swatch<'a> {
    l: &'a Look,
    label: String,
    colour: Color,
    on: bool,
    any: bool,
    open: bool,
    large: bool,
    named: bool,
}

impl<'a> Swatch<'a> {
    /// A swatch of `colour`. `label` is the colour's name, for a screen reader. The caller puts
    /// them in a row with the role `radiogroup`.
    pub fn new(l: &'a Look, label: impl Into<String>, colour: Color) -> Self {
        Swatch { l, label: label.into(), colour, on: false, any: false, open: false, large: false, named: false }
    }

    /// Whether it is the one picked.
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// Stands for any other colour, with a # in it, and leads to a colour picker. It shows its
    /// colour only while it is the one picked.
    pub fn any(mut self, any: bool) -> Self {
        self.any = any;
        self
    }

    /// Whether the colour picker it leads to is showing.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Bigger, for a page with room, such as Settings.
    pub fn large(mut self, large: bool) -> Self {
        self.large = large;
        self
    }

    /// Shows its name beside a smaller colour, for people who would rather read than guess. It has
    /// one size.
    pub fn named(mut self, named: bool) -> Self {
        self.named = named;
        self
    }

    /// The swatch, which runs `f` when it is picked: a click, Return or Space.
    pub fn press<S: 'static>(self, f: impl Fn(&mut S, &mut Tx) + 'static) -> El {
        let Swatch { l, label, colour, on, any, open, large, named } = self;
        let empty = any && !on;
        let fill = match (empty, l.dark) {
            (false, _) => colour,
            (true, true) => l.wash(if l.deep { 0.07 } else { 0.10 }),
            (true, false) => l.on_surface(color("#F4F4F3")),
        };
        let edge = match (empty, l.dark) {
            (true, _) => l.ink.alpha(0.12),
            (false, true) => Color::WHITE.alpha(0.16),
            (false, false) => Color::BLACK.alpha(0.08),
        };
        // How wide the colour, the ring around it and the ring's line are, and the size of the #.
        let (dot_w, ring_w, line, sign) = match (named, large) {
            (true, _) => (14.0, 30.0, 1.5, 10.0),
            (_, true) => (28.0, 36.0, 2.0, 15.0),
            _ => (18.0, 25.0, 1.5, 11.5),
        };
        let mut dot = row().size(dot_w, dot_w).radius(dot_w * 0.5).center().fill(fill).border(1.0, edge);
        if any {
            let ink = match (empty, colour.luminance() > 0.45) {
                (true, _) => if l.deep { l.quiet } else { l.muted },
                (false, true) => color("#121016"),
                (false, false) => Color::WHITE,
            };
            dot = dot.child(text("#").font(l.font(sign, 580.0)).color(ink));
        }
        // A shade deeper than the colour. A grey's own would be too faint to see.
        let lab = colour.to_oklab();
        let ring = match (lab[1].hypot(lab[2]) < 0.01, l.dark) {
            (false, _) => mix_oklab(colour, l.ink, 0.48),
            (true, true) => l.ink.alpha(0.85),
            (true, false) => color("#404047"),
        };
        let mut b = row()
            .h(ring_w)
            .shrink_by(0.0)
            .center()
            .radius(ring_w * 0.5)
            .cursor(Cursor::Pointer)
            .hover_fill(l.wash(0.06))
            .child(dot);
        b = if named {
            let words = text(label.clone()).font(l.font(12.0, if on { 650.0 } else { 500.0 })).color(l.ink);
            let b = b.pl(6.0).pr(10.0).gap(6.0).child(words);
            if on { b.fill(colour.alpha(0.24)).border(line, ring) } else { b.fill(l.wash(0.04)).border(1.0, l.ink.alpha(0.10)) }
        } else {
            b.w(ring_w).border(line, if on { ring } else { ring.alpha(0.0) })
        };
        if open {
            b = b.expanded(true);
            if !on {
                b = b.fill(l.wash(0.08));
            }
        }
        rune_headless::RadioItem::new("", label).checked(on).visual(b).on_select_tx(f).build()
    }
}

// ---- Tests --------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime};

    #[test]
    fn a_colour_reads_the_same_after_the_square_and_the_strip() {
        // Every 5th value of each channel: 140,608 colours.
        for i in 0..52u32.pow(3) {
            let rgb = [i % 52, i / 52 % 52, i / 52 / 52].map(|c| (c * 5) as u8);
            let (h, s, v) = rgb_to_hsv(rgb, 0.0);
            assert_eq!(hsv_to_rgb(h, s, v), rgb);
        }
    }

    #[test]
    fn a_grey_keeps_the_hue_it_came_from() {
        for grey in ["#C8C8C8", "#FFFFFF", "#000000", "#fff", "#000", "808080"] {
            let mut p = Picked::new("#3FA9F5");
            let h = p.h;
            assert!(p.set(grey), "{grey}");
            assert_eq!((p.h, p.s), (h, 0.0), "{grey}");
        }
    }

    #[test]
    fn hex_is_read_short_long_and_without_its_sign() {
        assert_eq!(read_hex(" #a1b ").as_deref(), Some("#AA11BB"));
        assert_eq!(read_hex("f2a65a").as_deref(), Some("#F2A65A"));
        for bad in ["", "#", "#12", "#1234", "#12345", "#1234567", "#GGGGGG", "blue", "##123", "ééé"] {
            assert_eq!(read_hex(bad), None, "{bad:?}");
        }
        assert_eq!(Picked::new("blue").hex(), "#C8C8C8");
    }

    struct Shown {
        open: bool,
        picked: Picked,
        holds: Vec<bool>,
    }

    fn view(s: &Shown, _: &mut Cx<Shown>) -> El {
        let t = lointain_core::theme::Theme::default_theme();
        let l = Look::new(&t, t.space_color(0));
        let picker = ColorPicker::new(&l, "p", "Colour", &s.picked).on_hold(|s: &mut Shown, held| s.holds.push(held));
        let all = col().size(400.0, 300.0);
        if s.open { all.child(picker.edit(|s: &mut Shown| &mut s.picked)) } else { all }
    }

    /// The picker at `#3FA9F5`, with the pointer down in the middle of `part`.
    fn dragging(part: &str) -> (Runtime<Shown>, f32, f32) {
        let mut rt = Runtime::new(Shown { open: true, picked: Picked::new("#3FA9F5"), holds: vec![] }, view, (400.0, 300.0), Env::new(false, 1.0));
        rt.frame(0.1);
        let [x, y, w, h] = rt.presented(part).unwrap().0;
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.frame(0.1);
        assert_ne!(rt.state.picked.hex(), "#3FA9F5", "{part}: it goes to the pointer");
        assert_eq!(rt.state.holds, [true], "{part}");
        (rt, x, y)
    }

    #[test]
    fn a_cancelled_drag_goes_back_and_a_forgotten_one_stays_forgotten() {
        for part in ["p-field", "p-hue"] {
            let (mut rt, ..) = dragging(part);
            rt.cancel_pointer();
            rt.frame(0.1);
            assert_eq!((rt.state.picked.hex(), &rt.state.holds[..]), ("#3FA9F5", &[true, false][..]), "{part}: cancelled");

            // Closed in the middle of it, and on another colour by the time Rune ends the drag.
            let (mut rt, x, y) = dragging(part);
            rt.update(|s, _| {
                assert!(s.picked.let_go() && !s.picked.let_go());
                s.picked.set("#112233");
                s.open = false;
            });
            rt.frame(0.1);
            rt.pointer_up(x, y);
            rt.frame(0.1);
            assert_eq!((rt.state.picked.hex(), &rt.state.holds[..]), ("#112233", &[true][..]), "{part}: its end is not heard");
            rt.update(|s, _| s.open = true);
            rt.frame(0.1);
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            rt.frame(0.1);
            rt.pointer_up(x, y);
            rt.frame(0.1);
            assert_ne!(rt.state.picked.hex(), "#112233", "{part}: the next one is");
        }
    }
}
