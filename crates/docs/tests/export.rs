//! The web pages as `scripts/docs.sh` writes them, before their first deploy. The HTML leaves out
//! some icons, and `quiet_icons` (`src/lib.rs`) names them: a page drawn with more or fewer stops
//! the export, and with it the deploy of the docs.

#[test]
fn every_page_is_written_as_html() {
    let out = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("docs-html");
    let _ = std::fs::remove_dir_all(&out);
    let run = std::process::Command::new(env!("CARGO_BIN_EXE_lointain-docs"))
        .arg("--html-all")
        .arg(&out)
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/index.html"))
        .output()
        .expect("the docs run");
    let said = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{}", said.lines().filter(|l| l.contains("quiet_icons") || l.contains("panicked")).collect::<Vec<_>>().join("\n"));

    // The titles' serif is a list of families, not one name with commas in it.
    let html = std::fs::read_to_string(out.join("horizon.html")).expect("the page is written");
    assert!(html.contains(r#"font-family:"Georgia","Gelasio",serif"#) && !html.contains("\"Georgia, "), "the titles are in the serif");

    // An icon left out is a square with nothing in it.
    for page in ["agent-pill", "folder", "result-row", "right-click-menu", "sidebar", "tab-row", "tile", "wizard"] {
        let html = std::fs::read_to_string(out.join(format!("{page}.html"))).expect("the page is written");
        let empty = html.split("<div class=\"").skip(1).filter_map(|d| d.split_once("\"></div>")).filter(|(class, _)| {
            let own = class.rsplit(' ').next().unwrap_or_default();
            let rule = html.split_once(&format!(".{own}{{")).and_then(|(_, r)| r.split_once('}')).map(|(r, _)| r.split(';').collect::<Vec<_>>());
            matches!(rule.as_deref(), Some(["flex-shrink:0", w, h]) if w.strip_prefix("width:") == h.strip_prefix("height:"))
        });
        assert_eq!(empty.count(), 0, "icons left out of the {page} page: name them in `quiet_icons`, or by their label in `inject_static_icons`");
    }
}
