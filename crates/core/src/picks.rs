//! What the bar learned: the pages a person picked for what they typed, and how much that counts
//! now. The picks are browsing data: the history database keeps them (`history_store.rs` in the
//! app), with the page they lead to, and they go when it does.

use std::collections::HashMap;

/// A page picked in the bar, once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pick {
    /// What was typed, as [`typed`] keeps it.
    pub typed: String,
    /// The page, by its [`crate::session::page_key`].
    pub page: String,
    /// When (unix seconds).
    pub at: u64,
}

/// Picks of one page for one text beyond the newest this many add nothing.
pub const SAME_MAX: usize = 5;
/// A pick older than this counts for next to nothing (a 64th), and is deleted.
pub const KEPT_SECS: u64 = 180 * 86_400;
/// No more of what was typed is kept than this many letters.
const TYPED_MAX: usize = 32;
/// A pick loses half its weight in this many seconds.
const HALF_LIFE: f64 = 30.0 * 86_400.0;
/// What a page picked for this again and again gains, beside `commands::HABIT_POINTS` for each
/// doubling of its visits.
const POINTS: f64 = 500.0;

/// `query` as it is learned: without its capitals and extra spaces, and only its beginning.
pub fn typed(query: &str) -> String {
    let words = query.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    words.chars().take(TYPED_MAX).collect()
}

/// Whether `query` is what [`typed`] keeps, or one is the beginning of the other: 1 for the
/// same, less the less of the longer they share. A letter more or less costs little.
fn alike(query: &str, typed: &str) -> Option<f64> {
    if !(typed.starts_with(query) || query.starts_with(typed)) {
        return None;
    }
    let (a, b) = (query.chars().count() as f64, typed.chars().count() as f64);
    Some((a.min(b) / a.max(b)).sqrt())
}

/// The pages picked for `query` or for a beginning they share, each with the points it gains at
/// `now`. One pick is little (it may be a slip); three or more lately are a habit.
pub fn learned<'a>(query: &str, picks: &'a [Pick], now: u64) -> HashMap<&'a str, i64> {
    let query = typed(query);
    let mut weight: HashMap<&str, f64> = HashMap::new();
    if query.is_empty() {
        return HashMap::new();
    }
    for p in picks {
        if let Some(alike) = alike(&query, &p.typed) {
            *weight.entry(&p.page).or_default() += alike * (-(now.abs_diff(p.at) as f64) / HALF_LIFE).exp2();
        }
    }
    weight.into_iter().map(|(page, w)| (page, points(w))).filter(|(_, p)| *p > 0).collect()
}

fn points(weight: f64) -> i64 {
    let w = weight.powi(3);
    (POINTS * w / (w + 12.0)) as i64
}

/// Adds a pick to `picks`, the newest last, which keeps [`SAME_MAX`] of a page for one text.
pub fn add(picks: &mut Vec<Pick>, pick: Pick) {
    let same = |p: &Pick| p.typed == pick.typed && p.page == pick.page;
    if picks.iter().filter(|p| same(p)).count() >= SAME_MAX
        && let Some(oldest) = picks.iter().position(same)
    {
        picks.remove(oldest);
    }
    picks.push(pick);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_797_000_000;
    const DAY: u64 = 86_400;

    fn picks(typed: &str, days: &[u64]) -> Vec<Pick> {
        days.iter().rev().map(|d| Pick { typed: typed.into(), page: "https://a.example".into(), at: NOW - d * DAY }).collect()
    }

    fn gain(query: &str, picks: &[Pick]) -> i64 {
        learned(query, picks, NOW).get("https://a.example").copied().unwrap_or(0)
    }

    #[test]
    fn one_pick_is_little_a_habit_is_much_and_both_fade() {
        let once = gain("git", &picks("git", &[0]));
        let habit = gain("git", &picks("git", &[0, 1, 2, 3]));
        assert!(once > 0 && habit > 5 * once, "{once}, {habit}");
        assert!(gain("git", &picks("git", &[60, 61, 62, 63])) < once * 2);
        assert_eq!(gain("git", &picks("git", &[180, 181, 182, 183, 184])), 0);
    }

    /// The more of it is shared, the more a beginning counts; another text counts for nothing.
    #[test]
    fn a_shared_beginning_counts_by_how_much_is_shared() {
        let p = picks("github", &[0, 1, 2, 3]);
        let gains: Vec<_> = ["GitHub ", "githu", "gith", "github issues", "g"].iter().map(|q| gain(q, &p)).collect();
        assert!(gains.is_sorted_by(|a, b| a > b) && gains[3] > 0, "{gains:?}");
        for q in ["", "hub", "gitlab", "issues github"] {
            assert_eq!(gain(q, &p), 0, "{q}");
        }
    }

    #[test]
    fn little_is_kept() {
        assert_eq!(typed("  Hello   World "), "hello world");
        assert_eq!(typed(&"é".repeat(99)).chars().count(), TYPED_MAX);
        let mut p = picks("a", &[5, 6, 7, 8, 9]);
        let again = Pick { at: NOW, ..p[0].clone() };
        add(&mut p, again);
        assert_eq!((p.len(), p[0].at, p[4].at), (SAME_MAX, NOW - 8 * DAY, NOW));
        let other = Pick { typed: "b".into(), ..p[0].clone() };
        add(&mut p, other);
        assert_eq!(p.len(), SAME_MAX + 1);
    }
}
