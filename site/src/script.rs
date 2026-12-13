//! The hero's script as a pure function of time: when the mock command bar opens, how much of
//! each query is typed, which row is selected and when one is chosen. `poll` samples it and
//! retargets the springs only when the beat changes, so frames are drawn only while a spring
//! moves or a letter lands.

/// What the bar types, in order, then again from the first.
pub const QUERIES: [&str; 3] = ["zoom", "gnu", "work"];

/// Opens this long after a query's turn starts.
const OPEN_AT: f64 = 0.5;
/// The first letter lands here.
const TYPE_AT: f64 = 0.9;
/// Seconds per letter.
const LETTER: f64 = 0.11;
/// Web search leads all three queries. Step down once to the history, tab or Space result.
const DOWN: f64 = 0.7;
const CHOOSE: f64 = 1.9;
const CLOSE: f64 = 2.3;
const END: f64 = 3.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beat {
    /// Which query of `QUERIES`.
    pub query: usize,
    pub open: bool,
    /// Letters of the query typed so far (chars, not bytes).
    pub typed: usize,
    /// The selected result row.
    pub sel: usize,
    /// Enter was pressed on `sel`: the page shows what it opened.
    pub chosen: bool,
}

impl Beat {
    /// What reduced motion and the static export show: the first query typed, its top row picked.
    pub fn rest() -> Beat {
        Beat { query: 0, open: true, typed: QUERIES[0].chars().count(), sel: 0, chosen: false }
    }
    pub fn text(&self) -> String {
        QUERIES[self.query].chars().take(self.typed).collect()
    }
}

fn letters(q: usize) -> usize {
    QUERIES[q].chars().count()
}

/// How long query `q`'s turn lasts.
pub fn turn(q: usize) -> f64 {
    TYPE_AT + letters(q) as f64 * LETTER + END
}

/// The whole loop's length.
pub fn cycle() -> f64 {
    (0..QUERIES.len()).map(turn).sum()
}

/// Which turn `t` falls in, and the time inside it. `t` below zero is the start.
fn locate(t: f64) -> (usize, f64) {
    let mut local = t.max(0.0) % cycle();
    for q in 0..QUERIES.len() {
        if local < turn(q) {
            return (q, local);
        }
        local -= turn(q);
    }
    (0, 0.0)
}

/// The beat at `t` seconds since the script started.
pub fn beat(t: f64) -> Beat {
    let (query, local) = locate(t);
    let n = letters(query);
    let typed_end = TYPE_AT + n as f64 * LETTER;
    let typed = if local < TYPE_AT { 0 } else { (((local - TYPE_AT) / LETTER).floor() as usize + 1).min(n) };
    let after = local - typed_end;
    let sel = usize::from(after >= DOWN);
    Beat {
        query,
        open: local >= OPEN_AT && after < CLOSE,
        typed,
        sel,
        chosen: (CHOOSE..CLOSE).contains(&after),
    }
}

/// When the beat next changes after `t`: the next letter, key or turn.
pub fn next_change(t: f64) -> f64 {
    let (query, local) = locate(t);
    let start = t.max(0.0) - local;
    let n = letters(query);
    let typed_end = TYPE_AT + n as f64 * LETTER;
    let mut marks = vec![OPEN_AT];
    marks.extend((0..n).map(|i| TYPE_AT + i as f64 * LETTER));
    marks.extend([DOWN, CHOOSE, CLOSE].into_iter().map(|m| typed_end + m));
    // Past the last mark, the next change is the next turn.
    let next = marks.into_iter().find(|&m| m > local + 1e-9).unwrap_or(turn(query));
    start + next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_opens_types_picks_and_closes_in_order() {
        let at = |t| beat(t);
        assert!(!at(0.0).open, "closed at the start");
        assert!(at(0.6).open && at(0.6).typed == 0);
        assert_eq!(at(0.9 + 0.11 * 4.0).text(), "zoom");
        let typed_end = 0.9 + 4.0 * 0.11;
        assert_eq!(at(typed_end + 0.8).sel, 1, "arrow down");
        assert_eq!(at(typed_end + 1.4).sel, 1, "stay on Zoom Earth");
        assert!(at(typed_end + 2.0).chosen);
        assert!(!at(typed_end + 2.4).open, "closes after Enter");
        assert_eq!(at(turn(0) + 0.01).query, 1, "then the next query");
        assert_eq!(at(turn(0) + turn(1) + 0.01).query, 2, "turns of different lengths add up");
        assert_eq!(at(turn(0) + turn(1) - 0.01).query, 1);
        assert_eq!(at(cycle() + 0.01).query, 0, "and round again");
    }

    #[test]
    fn a_space_name_is_picked_one_row_down() {
        let work = QUERIES.iter().position(|q| *q == "work").unwrap();
        let start: f64 = (0..work).map(turn).sum();
        let typed_end = start + TYPE_AT + letters(work) as f64 * LETTER;
        assert_eq!(beat(typed_end + 0.1).sel, 0, "search is the top row");
        assert_eq!(beat(typed_end + 1.4).sel, 1, "no arrow up");
        let chosen = beat(typed_end + 2.0);
        assert!(chosen.chosen && chosen.sel == 1, "Enter on the Space row: {chosen:?}");
    }

    #[test]
    fn typed_never_passes_the_query_and_sel_stays_on_a_row() {
        let mut t = 0.0;
        while t < 2.0 * cycle() {
            let b = beat(t);
            assert!(b.typed <= QUERIES[b.query].chars().count(), "{t}: {b:?}");
            assert!(b.sel <= 1);
            assert!(!b.chosen || b.open, "{t}: chosen only while open");
            t += 0.013;
        }
    }

    #[test]
    fn next_change_is_ahead_and_nothing_changes_before_it() {
        let mut t = 0.0;
        while t < cycle() {
            let next = next_change(t);
            assert!(next > t, "{t} -> {next}");
            assert!(next - t <= END, "a wait is never longer than a turn's tail");
            let b = beat(t);
            // Halfway to the next mark nothing has changed.
            assert_eq!(beat(t + (next - t) * 0.5), b, "{t} -> {next}");
            // And the mark is not late: just before it, nothing has changed yet either.
            assert_eq!(beat(next - 1e-6), b, "{t}: slept through a change before {next}");
            t = next + 1e-6;
        }
    }

    #[test]
    fn rest_is_the_first_query_typed_and_open() {
        let r = Beat::rest();
        assert!(r.open && !r.chosen && r.sel == 0);
        assert_eq!(r.text(), QUERIES[0]);
    }
}
