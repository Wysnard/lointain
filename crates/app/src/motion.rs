//! How things move, in one place. What a person asks for is there at once; what changes place or
//! comes by itself slides, solid, from where it belongs; what is under the hand follows it. A fade
//! is for light and colour only. So nothing fades by default (`still`, called by every window's
//! view): Rune left alone fades every element in and out, 0.3 s.

use rune::{Anim, Curve, Cx, Easing, El, Edge, Effect, Reveal, Spring, SpringPair, Transition, Vec2};

/// Anything that travels: quick, and it stops where it lands.
pub(crate) const MOVE: Spring = Spring::new(0.2, 0.0);

/// What crosses a whole sidebar's width. A spring as quick as [`MOVE`] goes 50 points a frame there,
/// a jump to the eye, then creeps: this sets off at once, goes half as fast and lands on time.
/// The same curve as [`travel`]'s from rest.
pub(crate) const FAR: f32 = 0.24;
pub(crate) fn far() -> Curve {
    Curve::tween(FAR, Easing::cubic(1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 1.0))
}

/// Where what goes from `from` to `to` in `dur` seconds is, `at` of the way through its time (0 to
/// 1), and how fast (a second). `speed` is what it had when it set off, so what turns back on its
/// way slows down first; from rest it sets off at an even pace, so that the first frame shows it.
pub(crate) fn travel(from: f32, to: f32, speed: f32, dur: f32, at: f32) -> (f32, f32) {
    let way = to - from;
    let (s, m) = (at, if speed * way <= 0.0 && speed != 0.0 { speed * dur } else { (speed * dur).abs().max(way.abs()) * way.signum() });
    let x = from + m * (s - 2.0 * s * s + s * s * s) + way * (3.0 * s * s - 2.0 * s * s * s);
    let v = (m * (1.0 - 4.0 * s + 3.0 * s * s) + way * (6.0 * s - 6.0 * s * s)) / dur;
    (x.clamp(0.0, 1.0), v)
}

/// How long a window stays up for what slides out of it on [`MOVE`], in seconds.
pub(crate) const LEAVES: f64 = 0.22;

/// Nothing in this window fades in or out unless it says so. On every run of its view.
pub(crate) fn still<S>(cx: &mut Cx<S>) {
    cx.default_transition(Transition::none());
}

/// It comes from `(x, y)` points away and goes back there, solid: Rune ends every exit with a fade,
/// held here to the last hundredth, out of sight.
pub(crate) fn slide(x: f32, y: f32) -> Transition {
    Transition::offset(x, y).fade_last(0.01).springs(SpringPair::new(MOVE, MOVE))
}

/// Its place closes and what is left of it is cut at the seam.
pub(crate) fn cut() -> Transition {
    Transition::identity().hold_layout().fade_last(0.01).springs(SpringPair::new(MOVE, MOVE))
}

/// It slides up from behind what is under it, and back down there.
pub(crate) fn up_from_behind() -> Transition {
    let behind = from_behind(Edge::Bottom);
    Transition { insertion: behind, removal: Effect { opacity_window: (0.0, 0.01), ..behind }, ..cut() }
}

/// Everything in `root` answers the pointer at once: Rune left alone takes 0.1 s to light a row.
pub(crate) fn hover_at_once(root: El) -> El {
    root.hover_motion_within(Anim::INSTANT, Anim::INSTANT)
}

/// It slides out from behind what is on its `edge`, by its own size, and is never drawn over it.
pub(crate) fn from_behind(edge: Edge) -> Effect {
    let (y, far) = if edge == Edge::Top { (-1.0, Edge::Bottom) } else { (1.0, Edge::Top) };
    // The side a `Reveal` names is the one that shows first: here the far one, which comes out first.
    Effect { offset_fraction: Vec2 { x: 0.0, y }, reveal: Some(Reveal { edge: far, feather: 0.0 }), ..Effect::IDENTITY }
}

#[cfg(test)]
mod tests {
    /// A new window that forgets `still`, or a fade written by hand, would bring back the look
    /// this file is here to end.
    #[test]
    fn nothing_fades_unless_this_file_says_so() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let (mut dirs, mut views, mut wrong) = (vec![src], 0, vec![]);
        while let Some(dir) = dirs.pop() {
            for path in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                if path.ends_with("motion.rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                if text.contains("Transition::opacity()") {
                    wrong.push(format!("{}: a fade", path.display()));
                }
                for (at, _) in text.match_indices("_view(s: &State, cx: &mut Cx<State>) -> El {").chain(text.match_indices("_view(s: &State, cx: &mut rune::Cx<State>) -> El {")) {
                    views += 1;
                    if !text[at..].lines().nth(1).is_some_and(|l| l.contains("motion::still(cx)")) {
                        wrong.push(format!("{}: a window's view without `motion::still`", path.display()));
                    }
                }
            }
        }
        assert!(views >= 9, "the windows' views are found: {views}");
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
