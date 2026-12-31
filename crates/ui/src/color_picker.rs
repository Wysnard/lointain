//! The colour picker: any colour at all, by eye or by its code, and the round swatches that offer a
//! few good ones beside it.

use crate::Text;
use std::rc::Rc;
use std::sync::OnceLock;

use rune::{Color, Cursor, DragHandler, El, Key, KeyEvent, Phase, Pixels, TextEdit, Transition, Tx, col, el, row, text};
use lointain_core::theme::DEFAULT_SPACE_COLOR;
use rune_headless::{Slider, SliderChangePhase};

use crate::button::Button;
use crate::field::Field;
use crate::{Look, color};

/// How light and how strong (OKLCH) every colour of the slider is, so that they all look as bright
/// as each other. sRGB has them all: at this lightness its weakest hue, a blue, goes to 0.122.
const LIGHTNESS: f32 = 0.76;
const STRENGTH: f32 = 0.115;
/// Weaker than this, a colour is a grey and has no hue. Air's Stone, the softest that has one, is 0.016.
const GREY: f32 = 0.01;
/// Where the handle is for a grey, until there has been a hue: on blue, the palette's first.
const FIRST_HUE: f32 = 257.0;
/// How far an arrow key goes, in degrees. Page Up and Page Down go ten times as far.
const STEP: f32 = 3.0;

const SLIDER_H: f32 = 26.0;
const TRACK_H: f32 = 8.0;
const HANDLE_W: f32 = 8.0;
const HANDLE_H: f32 = 22.0;
/// The bare space on each side of the handle.
const GAP: f32 = 4.0;
/// How wide the handle is to the pointer.
const GRIP: f32 = 14.0;

// ---- What is picked -----------------------------------------------------------------------------

/// What the pointer has to do with a picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pointer {
    Away,
    /// It has hold of the slider.
    Holds,
    /// It still does, but its drag was forgotten: Rune has yet to end it.
    Forgotten,
}

/// The colour in a picker, as it is being chosen: the caller keeps one for each picker.
#[derive(Clone, Debug)]
pub struct Picked {
    /// What is in the text field, which may not be a colour yet.
    pub typed: TextEdit,
    /// Says under the picker that what was typed is no colour.
    pub error: bool,
    hue: f32,
    hex: String,
    pointer: Pointer,
    /// The colour, the hue and what was typed when a drag first moved the handle.
    before: Option<(String, f32, TextEdit)>,
}

impl Default for Picked {
    fn default() -> Self {
        Picked::new(DEFAULT_SPACE_COLOR)
    }
}

impl Picked {
    /// Starts at `hex` (`#rgb` or `#rrggbb`), or at grey when it is no colour.
    pub fn new(hex: &str) -> Self {
        let mut p = Picked { typed: TextEdit::new(""), error: false, hue: FIRST_HUE, hex: String::new(), pointer: Pointer::Away, before: None };
        if !p.set(hex) {
            p.set(DEFAULT_SPACE_COLOR);
        }
        p
    }

    /// The colour, as `#RRGGBB`: just as it was given or typed, until the slider moves. What is
    /// typed counts from the moment it is a colour.
    pub fn hex(&self) -> &str {
        &self.hex
    }

    /// Where the slider's handle is, `0.0..=360.0` (OKLCH). A grey has no hue, so it leaves the handle
    /// where it was.
    pub fn hue(&self) -> f32 {
        self.hue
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

    /// Goes to the slider's colour at `hue`, in the text field too.
    pub fn set_hue(&mut self, hue: f32) {
        self.hue = hue.clamp(0.0, 360.0);
        // Rune's code ends with how opaque it is.
        self.hex = at_hue(self.hue).hex()[..7].to_ascii_uppercase();
        self.typed = TextEdit::new(&self.hex);
        self.error = false;
    }

    /// Forgets the drag under way, for a picker that is closed in the middle of one. True when
    /// there was one: `on_hold` will not hear its end.
    pub fn let_go(&mut self) -> bool {
        self.before = None;
        let held = self.pointer == Pointer::Holds;
        if held {
            self.pointer = Pointer::Forgotten;
        }
        held
    }

    fn take(&mut self, raw: &str) -> bool {
        let Some(hex) = read_hex(raw) else { return false };
        self.hue = hue_of(&hex).unwrap_or(self.hue);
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

    /// Goes where the slider says. A forgotten drag says no more, though Rune still ends it.
    fn follow(&mut self, hue: f32, phase: SliderChangePhase) {
        if self.pointer == Pointer::Forgotten {
            return;
        }
        if phase == SliderChangePhase::Live && self.before.is_none() {
            self.before = Some((self.hex.clone(), self.hue, self.typed.clone()));
        }
        self.set_hue(hue);
    }

    /// Goes back to where a cancelled drag began: to the very colour, not to its hue.
    fn go_back(&mut self) {
        if let Some((hex, hue, typed)) = self.before.take() {
            (self.hex, self.hue, self.typed) = (hex, hue, typed);
        }
    }

    /// The pointer took hold, or let go. False for the end of a forgotten drag.
    fn hold(&mut self, held: bool) -> bool {
        let was = std::mem::replace(&mut self.pointer, if held { Pointer::Holds } else { Pointer::Away });
        if !held {
            self.before = None;
        }
        held || was == Pointer::Holds
    }

    /// The colour in words, for a screen reader.
    fn said(&self) -> String {
        if hue_of(&self.hex).is_none() {
            return "Grey, no hue".into();
        }
        let hue = self.hue.round();
        let name = HUES.iter().rev().find(|(from, _)| hue >= *from).map_or("Pink", |h| h.1);
        format!("{name}, {hue}°")
    }
}

/// The hues' names, each from its first degree.
const HUES: [(f32, &str); 10] =
    [(0.0, "Pink"), (20.0, "Red"), (45.0, "Orange"), (75.0, "Yellow"), (115.0, "Green"), (170.0, "Teal"), (215.0, "Light blue"), (240.0, "Blue"), (285.0, "Purple"), (325.0, "Pink")];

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

/// The slider's colour at `hue`.
fn at_hue(hue: f32) -> Color {
    rune::oklch_mapped(LIGHTNESS, STRENGTH, hue)
}

/// The hue of `#RRGGBB`. A grey has none.
fn hue_of(hex: &str) -> Option<f32> {
    let [_, a, b, _] = color(hex).to_oklab();
    (a.hypot(b) >= GREY).then(|| b.atan2(a).to_degrees().rem_euclid(360.0))
}

fn hue_pixels() -> &'static Pixels {
    static HUES: OnceLock<Pixels> = OnceLock::new();
    HUES.get_or_init(|| {
        let bytes = |x: u32| {
            let hex = at_hue(x as f32).hex();
            let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).expect("a colour's code has six digits");
            [byte(1), byte(3), byte(5), 255]
        };
        Pixels::from_rgba(361, 1, (0..=360).flat_map(bytes).collect())
    })
}

// ---- The picker ---------------------------------------------------------------------------------

type Run<S> = Rc<dyn Fn(&mut S, &mut Tx)>;
type Hold<S> = Rc<dyn Fn(&mut S, bool)>;
type Apply<S> = Rc<dyn Fn(&mut S, &str, &mut Tx)>;

/// A slider for the hue, and the colour's code to read or to type. The slider answers one question,
/// "which colour?": all its colours are as light and as strong as each other, and a softer one, or
/// a grey, is typed. Nothing but moving the slider changes a colour that was typed. The caller keeps a [`Picked`], which has the colour at every moment.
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
    /// A picker showing `picked`. `key` names it on the page: its slider is `key-hue` and its text field `key-hex-input`. `label` is the text field's name for a screen reader.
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

    /// Runs with `true` when the pointer takes hold of the slider, and with `false`
    /// when it lets go: for a window with something under the pointer that must not see the drag.
    pub fn on_hold(mut self, f: impl Fn(&mut S, bool) + 'static) -> Self {
        self.hold = Some(Rc::new(f));
        self
    }

    /// The picker. `f` says where the caller keeps what is picked.
    pub fn edit(self, f: impl for<'b> Fn(&'b mut S) -> &'b mut Picked + Copy + 'static) -> El {
        let ColorPicker { l, key, label, picked: p, width, disabled, apply, escape, hold } = self;
        let shown = color(&p.hex);
        let faded = |e: El| if disabled { e.opacity(0.45) } else { e };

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
        // The handle is thinner than the grip a press takes hold of. Its middle goes from half a
        // grip inside one end to half a grip inside the other.
        let middle = GRIP * 0.5 + p.hue / 360.0 * (width - GRIP).max(0.0);
        // The track parts around it. A piece shows its own stretch of the one rainbow, and none is
        // left at an end too short to be more than a speck.
        let piece = |from: f32, to: f32, end: f32| {
            let to = if to - from < TRACK_H { from } else { to };
            let hues = el().size((width - GRIP).max(0.0), TRACK_H).pixels(hue_pixels()).absolute(GRIP * 0.5 - from, 0.0);
            let e = el().size((to - from).max(0.0), TRACK_H).radius(TRACK_H * 0.5).clip_rounded(TRACK_H * 0.5).instant_changes();
            e.fill(at_hue(end)).child(hues).absolute(from, (SLIDER_H - TRACK_H) * 0.5)
        };
        let gap = HANDLE_W * 0.5 + GAP;
        let grey = hue_of(&p.hex).is_none();
        let ring = if grey { l.muted_foreground } else { l.deeper(shown) };
        let handle = el()
            .key(format!("{key}-hue-thumb"))
            .inert()
            .instant_changes()
            .size(HANDLE_W, HANDLE_H)
            .radius(HANDLE_W * 0.5)
            .fill(shown)
            .border(1.5, ring)
            .absolute(middle - HANDLE_W * 0.5, (SLIDER_H - HANDLE_H) * 0.5);
        let mut slider = el()
            .w_full()
            .h(SLIDER_H)
            .child(piece(0.0, middle - gap, 0.0))
            .child(piece(middle + gap, width, 360.0))
            .child(handle);
        if !disabled {
            slider = slider.cursor(Cursor::Pointer);
        }
        let own = format!("{key}-hue");
        let slider = Slider::new(own.clone(), p.hue)
            .range(0.0..=360.0)
            .keyboard_step(STEP)
            .knob_size(GRIP)
            // A grey is at no hue, so a press anywhere is a move, on the handle too.
            .mixed(grey)
            .label("Hue")
            .value_text(p.said())
            .disabled(disabled)
            .content(slider)
            .on_change_phase_tx(move |s: &mut S, hue, phase, tx| {
                f(s).follow(hue, phase);
                tx.instant();
            })
            .on_cancel_tx(move |s: &mut S, tx| {
                f(s).go_back();
                tx.instant();
            })
            .build();
        let slider = if disabled {
            slider
        } else {
            slider.chain_on_drag_handler(DragHandler::from_erased(move |s, d, tx| {
                let s = s.downcast::<S>();
                let held = match d.phase {
                    Phase::Down => true,
                    Phase::Move => return,
                    Phase::Up => false,
                };
                if held {
                    tx.focus(own.clone(), false);
                }
                if f(s).hold(held)
                    && let Some(hold) = &hold
                {
                    hold(s, held);
                }
            }))
        };
        let slider = escapes(slider);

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
            .on_key(move |s: &mut S, ev, tx| !disabled && ev.key == Key::Escape && escape.as_ref().map(|run| run(s, tx)).is_some())
            .edit(move |s: &mut S| &mut f(s).typed)
            .grow(1.0);
        let mut form = row().key(format!("{key}-form")).w_full().gap(6.0).center_y().child(typed);
        if let Some(words) = words {
            form = form.child(Button::new(l, words).small().primary().disabled(disabled).press(done).key(format!("{key}-apply")));
        }

        let all = col()
            .key(format!("{key}-picker"))
            .w(width)
            .gap(9.0)
            .transition(Transition::none())
            .instant_entrances()
            .child(faded(slider))
            .child(form);
        if !p.error {
            return all;
        }
        let wrong = text("Enter 3 or 6 hex digits.").key(format!("{key}-error")).role("alert");
        all.child(wrong.font(l.font(Text::Note, 500.0)).color(l.danger_ink).px(2.0))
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
        let (fill, edge) = (if empty { l.selected } else { colour }, l.border);
        // How wide the colour, the ring around it and the ring's line are, and the size of the #.
        let (dot_w, ring_w, line, sign) = match (named, large) {
            (true, _) => (14.0, 30.0, 1.5, 10.0),
            (_, true) => (28.0, 36.0, 2.0, 15.0),
            _ => (18.0, 25.0, 1.5, 11.5),
        };
        let mut dot = row().size(dot_w, dot_w).radius(dot_w * 0.5).center().fill(fill).border(1.0, edge);
        if any {
            let ink = if empty {
                l.foreground
            } else if l.on_light.contrast(colour) >= l.on_dark.contrast(colour) {
                l.on_light
            } else {
                l.on_dark
            };
            dot = dot.child(text("#").font(l.fixed(sign, 580.0)).color(ink));
        }
        // A shade deeper than the colour. A grey's own would be too faint to see.
        let lab = colour.to_oklab();
        let ring = if lab[1].hypot(lab[2]) < 0.01 { l.foreground } else { l.deeper(colour) };
        let mut b = row()
            .h(ring_w)
            .shrink_by(0.0)
            .center()
            .radius(ring_w * 0.5)
            .cursor(Cursor::Pointer)
            .hover_fill(l.accent)
            .child(dot);
        b = if named {
            let words = text(label.clone()).font(l.font(Text::Detail, if on { 650.0 } else { 500.0 })).color(l.foreground);
            let b = b.pl(6.0).pr(10.0).gap(6.0).child(words);
            if on { b.fill(l.tint_lit(colour)).border(line, ring) } else { b.fill(l.muted).border(1.0, l.border) }
        } else {
            b.w(ring_w).border(line, if on { ring } else { Color::TRANSPARENT })
        };
        if open {
            b = b.expanded(true);
            if !on {
                b = b.fill(l.secondary);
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
    fn every_colour_of_the_slider_is_as_light_and_as_strong_as_the_next() {
        for hue in 0..=360 {
            let mut p = Picked::default();
            p.set_hue(hue as f32);
            assert_eq!(read_hex(p.hex()).as_deref(), Some(p.hex()), "{hue}°: a code that can be typed");
            let [l, a, b, _] = color(p.hex()).to_oklab();
            assert!((l - LIGHTNESS).abs() < 0.004 && (a.hypot(b) - STRENGTH).abs() < 0.004, "{hue}°: {} is {l} light, {} strong", p.hex(), a.hypot(b));
            let read = hue_of(p.hex()).expect("a hue");
            let off = (read - hue as f32).rem_euclid(360.0);
            assert!(off.min(360.0 - off) < 2.0, "{hue}° reads back as {read}°");
        }
    }

    #[test]
    fn a_grey_leaves_the_handle_where_it_was_and_starts_it_on_blue() {
        assert_eq!(Picked::new("#808080").hue(), FIRST_HUE);
        for grey in [DEFAULT_SPACE_COLOR, "#FFFFFF", "#000000", "#fff", "#000", "808080"] {
            let mut p = Picked::new("#E7A3B1");
            let hue = p.hue();
            assert!(p.set(grey), "{grey}");
            assert_eq!((p.hue(), p.said().as_str()), (hue, "Grey, no hue"), "{grey}");
        }
        // Stone is soft, but it has a hue.
        assert!((Picked::new("#B8B3A8").hue() - 86.0).abs() < 2.0);
    }

    #[test]
    fn a_screen_reader_hears_the_colours_name() {
        for (hex, said) in [("#8FB3E6", "Blue, 257°"), ("#E7A3B1", "Pink, 6°"), ("#8CCB9B", "Green, 151°"), ("#FF0000", "Red, 29°"), ("#B9A3E3", "Purple, 300°")] {
            assert_eq!(Picked::new(hex).said(), said, "{hex}");
        }
    }

    #[test]
    fn hex_is_read_short_long_and_without_its_sign() {
        assert_eq!(read_hex(" #a1b ").as_deref(), Some("#AA11BB"));
        assert_eq!(read_hex("f2a65a").as_deref(), Some("#F2A65A"));
        for bad in ["", "#", "#12", "#1234", "#12345", "#1234567", "#GGGGGG", "blue", "##123", "ééé"] {
            assert_eq!(read_hex(bad), None, "{bad:?}");
        }
        assert_eq!(Picked::new("blue").hex(), DEFAULT_SPACE_COLOR);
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

    /// The picker at `#1B2A4A`, a dark blue the slider does not have, with the pointer down at `x`
    /// of the slider: `0.0` to `1.0`.
    fn dragging(x: f32) -> (Runtime<Shown>, f32, f32) {
        let mut rt = Runtime::new(Shown { open: true, picked: Picked::new(DARK), holds: vec![] }, view, (400.0, 300.0), Env::new(false, 1.0));
        rt.frame(0.1);
        assert_eq!(rt.state.picked.hex(), DARK, "to show it changes nothing");
        let [left, y, w, h] = rt.presented("p-hue").unwrap().0;
        let (x, y) = (left + w * x, y + h / 2.0);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.frame(0.1);
        assert_eq!(rt.state.holds, [true]);
        (rt, x, y)
    }

    const DARK: &str = "#1B2A4A";

    #[test]
    fn a_press_on_the_handle_keeps_a_typed_colour_until_the_handle_moves() {
        let mut p = Picked::new(DARK);
        let (mut rt, x, y) = dragging(p.hue() / 360.0);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!((rt.state.picked.hex(), &rt.state.holds[..]), (DARK, &[true, false][..]));
        rt.pointer_down(x, y);
        rt.pointer_move(x + 20.0, y);
        rt.pointer_up(x + 20.0, y);
        rt.frame(0.1);
        p.set_hue(rt.state.picked.hue());
        assert_ne!(rt.state.picked.hex(), DARK);
        assert_eq!(rt.state.picked.hex(), p.hex(), "moved, it is a colour of the slider");
    }

    #[test]
    fn a_press_on_a_greys_handle_gives_it_that_hue() {
        let mut rt = Runtime::new(Shown { open: true, picked: Picked::default(), holds: vec![] }, view, (400.0, 300.0), Env::new(false, 1.0));
        rt.frame(0.1);
        let [x, y, w, h] = rt.presented("p-hue-thumb").unwrap().0;
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        rt.pointer_down(x + w / 2.0, y + h / 2.0);
        rt.frame(0.1);
        assert!((hue_of(rt.state.picked.hex()).expect("a hue") - FIRST_HUE).abs() < 3.0);
        rt.cancel_pointer();
        rt.frame(0.1);
        assert_eq!(rt.state.picked.hex(), DEFAULT_SPACE_COLOR, "cancelled, it is grey again");
    }

    #[test]
    fn a_cancelled_drag_goes_back_and_a_forgotten_one_stays_forgotten() {
        let (mut rt, ..) = dragging(0.2);
        assert_ne!(rt.state.picked.hex(), DARK, "it goes to the pointer");
        rt.cancel_pointer();
        rt.frame(0.1);
        assert_eq!((rt.state.picked.hex(), &rt.state.holds[..]), (DARK, &[true, false][..]), "cancelled, to the very colour");

        // Closed in the middle of it, and on another colour by the time Rune ends the drag.
        let (mut rt, x, y) = dragging(0.2);
        rt.update(|s, _| {
            assert!(s.picked.let_go() && !s.picked.let_go());
            s.picked.set("#112233");
            s.open = false;
        });
        rt.frame(0.1);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_eq!((rt.state.picked.hex(), &rt.state.holds[..]), ("#112233", &[true][..]), "its end is not heard");
        rt.update(|s, _| s.open = true);
        rt.frame(0.1);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.frame(0.1);
        rt.pointer_up(x, y);
        rt.frame(0.1);
        assert_ne!(rt.state.picked.hex(), "#112233", "the next one is");
    }

    #[test]
    fn swatch_hash_ink_meets_wcag_aa_across_air_palette_and_rgb_cube() {
        let air = lointain_core::theme::Theme::default_theme();
        let mut dark_theme = air.clone();
        dark_theme.mode = lointain_core::derive::Mode::Dark;
        let light = Look::new(&air, air.space_color(0));
        let dark = Look::new(&dark_theme, dark_theme.space_color(0));
        fn render_swatch(s: &(Look, Color), _cx: &mut Cx<(Look, Color)>) -> El {
            Swatch::new(&s.0, "Custom", s.1).on(true).any(true).press(|_: &mut (Look, Color), _| {})
        }
        for l in [light, dark] {
            // Every Air Space swatch colour + a dense sample of the RGB cube.
            let mut colours: Vec<Color> = air.spaces.iter().map(|h| crate::color(h)).collect();
            for r in (0..=255).step_by(51) {
                for g in (0..=255).step_by(51) {
                    for b in (0..=255).step_by(51) {
                        colours.push(Color::srgb_u8(r, g, b));
                    }
                }
            }
            for colour in colours {
                let c_light = l.on_light.contrast(colour);
                let c_dark = l.on_dark.contrast(colour);
                let best = c_light.max(c_dark);
                assert!(best >= 4.5, "best of on_light/on_dark against {colour:?} must meet WCAG AA >= 4.5 (got {best:.3})");
            }
            // Worst-case mid-luminance magenta rgb(200, 65, 175) must also meet >= 4.5:1.
            let worst = Color::srgb_u8(200, 65, 175);
            let worst_best = l.on_light.contrast(worst).max(l.on_dark.contrast(worst));
            assert!(worst_best >= 4.5, "worst-case rgb(200, 65, 175) contrast must be >= 4.5 (got {worst_best:.3})");
            // Also verify rendered Swatch picks the higher-contrast ink for a medium-light colour (lum ~0.30).
            let mid = Color::srgb_u8(140, 155, 165);
            assert!(mid.luminance() > 0.179 && mid.luminance() < 0.45);
            assert!(l.on_light.contrast(mid) > l.on_dark.contrast(mid));
            let expected_ink = l.on_light;
            let mut rt = Runtime::new((l, mid), render_swatch, (120.0, 60.0), Env::new(false, 1.0));
            rt.frame(0.0);
            let hash_el = rt.elements().into_iter().find(|e| e.text.as_deref() == Some("#")).expect("# text");
            assert_eq!(hash_el.text_color, Some(expected_ink), "medium-light custom swatch must use dark ink on_light");
        }
    }
}
