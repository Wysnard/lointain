//! The Settings tab's layout.

use crate::common::*;

#[test]
fn split_settings_shows_every_transparency_label_in_full() {
    for size in [COMPACT, STANDARD] {
        let rt = settled_scene("settings-split", size);
        let els = rt.elements();
        for (val, label) in [("none", "None"), ("low", "Low"), ("medium", "Medium"), ("high", "High")] {
            let seg = maybe_el(&els, &format!("settings-glass-{val}")).unwrap_or_else(|| panic!("{size:?}: segment {val}"));
            let t = els
                .iter()
                .find(|e| !e.exiting && e.path.starts_with(&seg.path) && e.text.as_deref() == Some(label))
                .unwrap_or_else(|| panic!("{size:?}: {label} text"));
            assert!(!t.text_cut, "{size:?}: {label} is truncated");
        }
    }
}
