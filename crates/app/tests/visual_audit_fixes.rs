//! Headless regression tests for the five fixes from the visual audit of build 730095b
//! (`target/audit/visual-audit.html`), each at the compact 720×480 window and a standard one:
//! 1. With Downloads open, the tab list shows whole rows only (the active one in view) and a
//!    hairline over its top while rows hide above (`toast-light-error`).
//! 2. Split Settings shows "Medium" in full in the transparency control (`settings-split`).
//! 3. History in a private Space says the list is regular browsing's, that private visits are
//!    not saved, and the Clear history dialog says the same (`history-private`).
//! 4. Search suggestions sit under one heading naming their provider; the provider stays on the
//!    typed query's row only (`bar-suggest`).
//! 5. The active Space's dot carries a selection ring, held off the dot by a gap and inside the
//!    28pt button the keyboard focus ring goes around (`spaces-overflow-10`, private too).

use lointain::state::State;
use lointain::{INITIAL, SCENES, spec};
use rune::{App, ElementInfo, Env, Runtime};

const COMPACT: (f32, f32) = (720.0, 480.0);
const STANDARD: (f32, f32) = (1320.0, 860.0);

fn run_scene(name: &str, size: (f32, f32)) -> Runtime<State> {
    let mut s = State::demo();
    let (_, setup) = SCENES.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("unknown scene {name}"));
    setup(&mut s);
    INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.set_system_reduced_motion(true);
    let mut t = 0.0;
    for _ in 0..30 {
        rt.frame(t);
        t += 1.0 / 30.0;
    }
    rt
}

fn find<'a>(els: &'a [ElementInfo], key: &str) -> Option<&'a ElementInfo> {
    els.iter().find(|e| e.key.as_deref() == Some(key) && !e.exiting)
}

fn texts(els: &[ElementInfo]) -> Vec<String> {
    els.iter().filter(|e| !e.exiting).filter_map(|e| e.text.clone()).collect()
}

#[test]
fn downloads_open_leaves_whole_tab_rows_with_the_active_one_in_view() {
    for size in [COMPACT, STANDARD] {
        let rt = run_scene("toast-light-error", size);
        let els = rt.elements();
        let list = find(&els, "tab-list").expect("tab list").rect;
        let active = rt.state.b.current().active.expect("active tab");
        let cell = find(&els, &format!("tab-cell-{}", active.0)).expect("active row").rect;
        // The cell's 1pt padding may sit on the edge; the row card itself is wholly inside.
        assert!(
            cell[1] >= list[1] - 1.5 && cell[1] + cell[3] <= list[1] + list[3] + 1.5,
            "{size:?}: active row {cell:?} not wholly inside the tab list {list:?}"
        );
        // No title is cut by the list's edges: each one inside it is wholly inside.
        for e in els.iter().filter(|e| !e.exiting && e.text.is_some() && e.path.starts_with(&find(&els, "tab-list").unwrap().path)) {
            let r = e.rect;
            let overlaps = r[1] < list[1] + list[3] - 0.5 && r[1] + r[3] > list[1] + 0.5;
            if overlaps {
                assert!(
                    r[1] >= list[1] - 0.5 && r[1] + r[3] <= list[1] + list[3] + 0.5,
                    "{size:?}: {:?} is sliced by the tab list's edge ({r:?} in {list:?})",
                    e.text
                );
            }
        }
        let cue = find(&els, "tab-list-more-above").is_some();
        let overflowing = rt.state.tab_list_hidden_above;
        assert_eq!(cue, overflowing, "{size:?}: the overflow cue shows exactly while rows hide above");
        if size == COMPACT {
            assert!(cue, "720×480: rows above the active tab are hidden, so the cue shows");
        }
    }
}

#[test]
fn whole_rows_height_snaps_to_rows_and_keeps_at_least_one() {
    use lointain::view::whole_rows_height;
    // Everything fits: no snapping.
    assert_eq!(whole_rows_height(34.0, 2, 200.0), None);
    assert_eq!(whole_rows_height(34.0, 3, 0.0), None, "not measured yet");
    // 5 rows of 36pt pitch (+5pt lead) in 100pt: two whole rows.
    assert_eq!(whole_rows_height(34.0, 5, 100.0), Some(5.0 + 2.0 * 36.0));
    // Room for less than one row still shows the active one.
    assert_eq!(whole_rows_height(34.0, 5, 20.0), Some(5.0 + 36.0));
}

#[test]
fn split_settings_shows_every_transparency_label_in_full() {
    for size in [COMPACT, STANDARD] {
        let rt = run_scene("settings-split", size);
        let els = rt.elements();
        for (val, label) in [("none", "None"), ("low", "Low"), ("medium", "Medium"), ("high", "High")] {
            let seg = find(&els, &format!("settings-glass-{val}")).unwrap_or_else(|| panic!("{size:?}: segment {val}"));
            let t = els
                .iter()
                .find(|e| !e.exiting && e.path.starts_with(&seg.path) && e.text.as_deref() == Some(label))
                .unwrap_or_else(|| panic!("{size:?}: {label} text"));
            assert!(!t.text_cut, "{size:?}: {label} is truncated");
        }
    }
}

#[test]
fn private_history_names_its_scope_and_the_dialog_does_too() {
    for size in [COMPACT, STANDARD] {
        let mut rt = run_scene("history-private", size);
        let all = texts(&rt.elements());
        assert!(all.iter().any(|t| t == "History from regular browsing"), "{size:?}: heading");
        assert!(all.iter().any(|t| t == "Private visits aren’t saved."), "{size:?}: subline");
        assert!(!all.iter().any(|t| t.contains("Private tabs stay out of your history")), "{size:?}: old copy gone");

        rt.update(|s, _| {
            s.history_ui.modal = Some(lointain::history::HistoryModal::ClearHistory {
                range: lointain_core::history::ClearRange::ALL[0],
                range_open: false,
            });
        });
        rt.frame(2.0);
        rt.frame(2.5);
        let summary = find(&rt.elements(), "history-clear-summary").and_then(|e| e.text.clone()).expect("summary");
        assert!(summary.contains("of regular browsing history"), "{size:?}: {summary}");
        assert!(summary.contains("Private visits aren’t saved."), "{size:?}: {summary}");
    }
}

#[test]
fn suggestions_name_their_provider_once() {
    for size in [COMPACT, STANDARD] {
        let rt = run_scene("bar-suggest", size);
        let all = texts(&rt.elements());
        assert_eq!(all.iter().filter(|t| *t == "Search DuckDuckGo").count(), 1, "{size:?}: provider only on the query row: {all:?}");
        assert!(all.iter().any(|t| t == "DUCKDUCKGO SUGGESTIONS"), "{size:?}: group heading names the provider");
        for q in ["rust async trait", "rust async await", "rust async runtime", "rust async book"] {
            assert!(all.iter().any(|t| t == q), "{size:?}: suggestion {q} still shown");
        }
        // The suggestions still search: their rows are Search rows aimed at the provider.
        let rows = rt.state.results();
        assert!(rows.iter().filter(|r| r.kind == lointain_core::commands::Kind::Search).count() >= 5);
    }
}

#[test]
fn active_space_dot_wears_a_separated_selection_ring() {
    for scene in ["spaces-overflow-10", "spaces-overflow-private"] {
        for size in [COMPACT, STANDARD] {
            let rt = run_scene(scene, size);
            let els = rt.elements();
            let active = rt.state.b.active_space;
            let ring = find(&els, &format!("space-ring-{}", active.0)).unwrap_or_else(|| panic!("{scene} {size:?}: ring"));
            let button = find(&els, &format!("space-{}", active.0)).expect("dot button");
            assert!((button.rect[2] - 28.0).abs() < 0.5 && (button.rect[3] - 28.0).abs() < 0.5, "button keeps its 28pt size");
            // Inside the button (the focus ring goes around the button), with room to spare.
            assert!(ring.rect[0] >= button.rect[0] + 1.0 && ring.rect[0] + ring.rect[2] <= button.rect[0] + button.rect[2] - 1.0);
            if !rt.state.b.in_private() {
                let dot = find(&els, &format!("space-dot-{}", active.0)).expect("dot");
                assert!(dot.path.starts_with(&ring.path), "the dot sits in its ring");
                assert!(ring.rect[2] - dot.rect[2] >= 6.0, "a visible gap between ring and dot");
            }
            // Only the active Space wears one.
            let rings = els.iter().filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("space-ring-"))).count();
            assert_eq!(rings, 1, "{scene} {size:?}");
        }
    }
}
