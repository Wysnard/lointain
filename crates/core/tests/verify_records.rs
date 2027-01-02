//! The planted defects in `verify/edits` against today's code. Here, and not beside the code,
//! because every file of a ledger row's `covers` makes that row stale when it changes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A planted defect whose text has moved on proves nothing, and `100x verify` says so only when
/// someone next runs that list: so each one names one place in a file its rows cover. Those rows
/// build through `verify/cargo-test.sh`, which never counts a defect that does not compile as
/// caught.
#[test]
fn every_planted_defect_still_names_one_place() {
    // In a `100x verify mutate` copy one of the files holds a defect on purpose.
    if std::env::var("CARGO_MANIFEST_DIR").is_ok_and(|dir| dir.contains("verify-mutate-")) {
        return;
    }
    // Lists that are not named after their row.
    const ROWS_OF: [(&str, &[&str]); 6] = [
        ("cmd-t-bar-overlay", &["cmd-t-bar-overlay-and-battle-invariants"]),
        ("import-merge", &["duplicate-and-import"]),
        ("pointer", &["pointer-owner", "split-pointer-pick"]),
        ("pump", &["pump-liveness", "pump-transitions"]),
        ("seam-sweep-sample", &["seam-sweep"]),
        ("ui-idle", &["ui-idle-no-work"]),
    ];
    // Wrong already when this check came in, in lists then being changed elsewhere: delete each
    // line with its repair.
    const KNOWN: [&str; 3] = ["agent-card-stays 13:", "agent-words-kept 11:", "agent-spawn: its command"];
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ledger = std::fs::read_to_string(root.join("verify/ledger.tsv")).unwrap();
    let rows: HashMap<&str, Vec<&str>> = ledger.lines().skip(1).map(|l| l.split('\t').collect::<Vec<_>>()).map(|r| (r[0], r)).collect();
    let mut lists: Vec<PathBuf> = std::fs::read_dir(root.join("verify/edits")).unwrap().map(|e| e.unwrap().path()).collect();
    lists.sort();
    let mut wrong = Vec::new();
    for list in &lists {
        let name = list.file_stem().unwrap().to_str().unwrap();
        let own = [name];
        let named = ROWS_OF.iter().find(|(l, _)| *l == name).map_or(&own[..], |(_, rows)| rows);
        let of: Vec<&Vec<&str>> = named.iter().filter_map(|id| rows.get(id)).collect();
        if of.len() != named.len() {
            wrong.push(format!("{name}: no ledger row of that name"));
            continue;
        }
        for row in &of {
            if row[5].replace("verify/cargo-test.sh", "").contains("cargo ") {
                wrong.push(format!("{name}: its command runs cargo past verify/cargo-test.sh (row {})", row[0]));
            }
        }
        let edits: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(list).unwrap()).unwrap();
        for (i, edit) in edits.iter().enumerate() {
            let (file, find) = (edit["file"].as_str().unwrap(), edit["find"].as_str().unwrap());
            let places = std::fs::read_to_string(root.join(file)).map_or(0, |text| text.matches(find).count());
            let covered = of.iter().any(|row| row[3].split(',').any(|c| file == c || file.starts_with(&format!("{c}/"))));
            if places != 1 || !covered {
                wrong.push(format!("{name} {}: {places} places in {file}{}: {find:?}", i + 1, if covered { "" } else { ", which its row does not cover" }));
            }
        }
    }
    wrong.retain(|w| !KNOWN.iter().any(|k| w.starts_with(k)));
    assert!(wrong.is_empty(), "planted defects in verify/edits that prove nothing (re-aim each, or drop it where the code is gone):\n{}", wrong.join("\n"));
}
