//! The board (`design/journeys.toml`): the paths a person takes stay in step with the scenes.
//! A new scene must be placed on it, and a step must still draw what it rings. `scripts/board.py`
//! stops on the same mistakes, but only runs once a change is in `main`.

use std::collections::{BTreeMap, BTreeSet};

use lointain::SCENES;
use serde::Deserialize;

use crate::common::*;

#[derive(Deserialize)]
struct Board {
    journey: Vec<Journey>,
    scenes_without_a_step: Rest,
}

#[derive(Deserialize)]
struct Journey {
    name: String,
    row: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    name: String,
    from: Option<String>,
    step: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    name: String,
    scene: String,
    mark: Option<String>,
}

#[derive(Deserialize)]
struct Rest {
    no_path: Vec<String>,
    looks_of: BTreeMap<String, Vec<String>>,
}

fn board() -> Board {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../design/journeys.toml");
    toml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap_or_else(|e| panic!("design/journeys.toml: {e}"))
}

fn steps(b: &Board) -> impl Iterator<Item = &Step> {
    b.journey.iter().flat_map(|j| &j.row).flat_map(|r| &r.step)
}

/// What is wrong between the board and the scenes there are, a line each.
fn problems(b: &Board, scenes: &[&str]) -> Vec<String> {
    let mut wrong = Vec::new();
    let on_board: BTreeSet<&str> = steps(b).map(|s| s.scene.as_str()).collect();
    let rest = &b.scenes_without_a_step;
    let mut listed: BTreeSet<&str> = BTreeSet::new();
    for name in rest.no_path.iter().chain(rest.looks_of.values().flatten()) {
        if on_board.contains(name.as_str()) {
            wrong.push(format!("{name}: is a step, so take it out of [scenes_without_a_step]"));
        } else if !listed.insert(name) {
            wrong.push(format!("{name}: is listed twice in [scenes_without_a_step]"));
        }
    }
    for step in rest.looks_of.keys().filter(|s| !on_board.contains(s.as_str())) {
        wrong.push(format!("{step}: has looks listed under it but is no step any more; place them again"));
    }
    for name in on_board.iter().chain(&listed).filter(|n| !scenes.contains(n)) {
        wrong.push(format!("{name}: is on the board but not in SCENES; was the step renamed or removed?"));
    }
    for name in scenes.iter().filter(|n| !on_board.contains(*n) && !listed.contains(*n)) {
        wrong.push(format!("{name}: is a new scene; add the step it shows, or list it under the step it is another look of"));
    }
    for j in &b.journey {
        let mut earlier: BTreeSet<&str> = BTreeSet::new();
        for r in &j.row {
            if let Some(from) = r.from.as_deref().filter(|f| !earlier.contains(f)) {
                wrong.push(format!("{} / {}: leaves from \"{from}\", which is no earlier step", j.name, r.name));
            }
            earlier.extend(r.step.iter().map(|s| s.name.as_str()));
        }
    }
    wrong
}

fn names() -> Vec<&'static str> {
    SCENES.iter().map(|(n, _)| *n).collect()
}

#[test]
fn every_scene_is_a_step_or_says_why_not() {
    let wrong = problems(&board(), &names());
    assert!(wrong.is_empty(), "the paths a person takes (design/journeys.toml) are out of step with SCENES:\n  {}", wrong.join("\n  "));
}

#[test]
fn a_new_a_renamed_and_a_removed_scene_are_noticed() {
    let b = board();
    let with = |change: fn(&mut Vec<&'static str>)| {
        let mut all = names();
        change(&mut all);
        problems(&b, &all)
    };
    let added = with(|s| s.push("brand-new"));
    assert!(added.len() == 1 && added[0].starts_with("brand-new: is a new scene"), "{added:?}");
    let removed = with(|s| s.retain(|n| *n != "shelf"));
    assert!(removed.len() == 1 && removed[0].starts_with("shelf: is on the board but not in SCENES"), "{removed:?}");
    let renamed = with(|s| s.iter_mut().filter(|n| **n == "shelf").for_each(|n| *n = "drawer"));
    assert_eq!(renamed.len(), 2, "{renamed:?}");
}

/// A step's ring is drawn in its scene, at the size and the moment (one second in, before a
/// notice leaves) that the board draws it.
#[test]
fn every_step_draws_what_it_rings() {
    let b = board();
    let mut marks: BTreeMap<&str, Vec<&Step>> = BTreeMap::new();
    for s in steps(&b).filter(|s| s.mark.is_some()) {
        marks.entry(&s.scene).or_default().push(s);
    }
    let marks: Vec<_> = marks.into_iter().collect();
    let missing: Vec<String> = std::thread::scope(|scope| {
        let runs: Vec<_> = marks
            .chunks(marks.len().div_ceil(4))
            .map(|part| {
                scope.spawn(move || {
                    let mut missing = Vec::new();
                    for (scene, steps) in part {
                        let mut rt = run_scene(scene, STANDARD, |_| {});
                        for _ in 0..10 {
                            rt.frame(0.1);
                        }
                        for s in steps {
                            let mark = s.mark.as_deref().unwrap();
                            if !has_key(&rt, mark) {
                                missing.push(format!("{}: the scene {scene} does not draw {mark}", s.name));
                            }
                        }
                    }
                    missing
                })
            })
            .collect();
        runs.into_iter().flat_map(|r| r.join().unwrap()).collect()
    });
    assert!(missing.is_empty(), "steps in design/journeys.toml ring something that is gone; did the step change?\n  {}", missing.join("\n  "));
}
