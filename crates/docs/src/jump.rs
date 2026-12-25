//! Quick-jump sidebar filter for the component docs.
//! Cut hint: delete `crates/docs/src/jump.rs`, remove `mod jump;` and `filter` from `lib.rs`,
//! and remove the `jump::` calls in `page.rs`.

use lointain_ui::field::Field;
use lointain_ui::{Look, icons};
use rune::{El, Key, TextEdit};

use crate::Docs;
use crate::pages::{self, Page};

/// True when `page` matches every whitespace-separated term in `query` (case-insensitive)
/// across its title, group, slug, or lead description.
pub fn matches(page: &Page, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let hay = format!("{} {} {} {}", page.title, page.group, page.slug, page.lead).to_lowercase();
    q.split_whitespace().all(|term| hay.contains(&term.to_lowercase()))
}

/// The first matching page index for `query`, preferring exact title/slug prefix matches.
pub fn first_match(query: &str) -> Option<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    pages::ALL
        .iter()
        .enumerate()
        .find(|(_, p)| p.title.to_lowercase().starts_with(&q) || p.slug.starts_with(&q))
        .or_else(|| pages::ALL.iter().enumerate().find(|(_, p)| matches(p, &q)))
        .map(|(i, _)| i)
}

/// Compact search field placed at the top of the component sidebar. Pressing Return jumps straight
/// to the top match via client-side navigation and clears the filter.
pub fn input(s: &Docs, l: &Look) -> El {
    Field::new(l, "nav-filter", "Filter components", &s.filter)
        .placeholder("Filter…")
        .small()
        .icon(&icons::SEARCH)
        .on_key(|s: &mut Docs, ev, _| {
            if ev.key == Key::Escape && !s.filter.text.is_empty() {
                s.filter = TextEdit::new("");
                return true;
            }
            false
        })
        .on_enter(|s: &mut Docs, tx| {
            if let Some(i) = first_match(&s.filter.text) {
                s.navigate(i, tx);
            }
        })
        .edit(|s: &mut Docs| &mut s.filter)
        .w_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_matches_prefix_group_and_lead_and_prefers_prefix() {
        assert!(pages::ALL.iter().all(|p| matches(p, "")));
        let drop = first_match("drop").expect("dropdown matches");
        assert_eq!(pages::ALL[drop].slug, "dropdown");
        let btn = first_match("button").expect("button matches");
        assert_eq!(pages::ALL[btn].slug, "button");
        // "tab" appears in earlier pages' leads (e.g. Menu), so prefix preference must pick Tab row.
        let tab = first_match("tab").expect("tab row matches");
        assert_eq!(pages::ALL[tab].slug, "tab-row");
        let found = first_match("foundations").expect("group matches");
        assert_eq!(pages::ALL[found].group, "Foundations");
        assert_eq!(first_match("zzzz-no-match"), None);
    }
}
