//! What the page reads from the code it documents. Parsed once on first use and cached for the
//! life of the process so rendering a frame never re-scans source files.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const BUTTON: &str = include_str!("../../ui/src/button.rs");
const INPUTS: &str = include_str!("../../ui/src/inputs.rs");
const FIELD: &str = include_str!("../../ui/src/field.rs");
const DROPDOWN: &str = include_str!("../../ui/src/dropdown.rs");
const COLOR_PICKER: &str = include_str!("../../ui/src/color_picker.rs");
const MENU: &str = include_str!("../../ui/src/menu.rs");
const DIALOG: &str = include_str!("../../ui/src/dialog.rs");
const NOTICE: &str = include_str!("../../ui/src/notice.rs");
const LABELS: &str = include_str!("../../ui/src/labels.rs");
const CARD: &str = include_str!("../../ui/src/card.rs");
const CODE: &str = include_str!("../../ui/src/code.rs");
const POPOVER: &str = include_str!("../../ui/src/popover.rs");
const BAR: &str = include_str!("../../ui/src/bar.rs");
const SIDEBAR: &str = include_str!("../../ui/src/sidebar.rs");
const RESULT_ROW: &str = include_str!("../../ui/src/result_row.rs");
const TAB_ROW: &str = include_str!("../../ui/src/tab_row.rs");
const FOLDER_ROW: &str = include_str!("../../ui/src/folder_row.rs");
const PIN_TILE: &str = include_str!("../../ui/src/pin_tile.rs");
const SPACE_DOT: &str = include_str!("../../ui/src/space_dot.rs");
const WINDOW_BUTTONS: &str = include_str!("../../ui/src/window_buttons.rs");
const AGENT_PILL: &str = include_str!("../../ui/src/agent_pill.rs");
const HORIZON: &str = include_str!("../../ui/src/horizon.rs");
const HORIZONTAL_LIST: &str = include_str!("../../ui/src/horizontal_list.rs");
const WIZARD: &str = include_str!("../../ui/src/wizard.rs");
const WIZARD_KEYS: &str = include_str!("../../ui/src/behaviour/wizard.rs");
const EXAMPLES: &str = include_str!("examples.rs");

/// One thing a component can be told, as a row of its table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opt {
    pub name: &'static str,
    /// What it can be, in words.
    pub choices: String,
    /// What it is when nothing is said.
    pub default: String,
    /// What it does, and the shorter ways to say it.
    pub about: String,
}

/// A public method as it is written.
struct Method {
    name: &'static str,
    signature: &'static str,
    body: &'static str,
    doc: String,
}

/// What follows `opening`, up to the brace that closes it.
fn block(src: &'static str, opening: &str) -> &'static str {
    let start = src.find(opening).unwrap_or_else(|| panic!("no `{opening}` in the source")) + opening.len();
    let mut depth = 1;
    for (i, c) in src[start..].char_indices() {
        depth += match c {
            '{' => 1,
            '}' => -1,
            _ => 0,
        };
        if depth == 0 {
            return &src[start..start + i];
        }
    }
    panic!("`{opening}` never closes")
}

/// `` [`Button::press`] `` as `` `press` ``: a link says nothing on this page.
fn plain(doc: &str) -> String {
    doc.replace("[`Button::", "`").replace("[`", "`").replace("`]", "`")
}

/// The file a component is in.
fn file(item: &str) -> &'static str {
    let opening = format!("pub struct {item}<");
    [BUTTON, INPUTS, FIELD, DROPDOWN, COLOR_PICKER, MENU, DIALOG, NOTICE, LABELS, CARD, CODE, POPOVER, BAR, RESULT_ROW, SIDEBAR, TAB_ROW, FOLDER_ROW, PIN_TILE, SPACE_DOT, WINDOW_BUTTONS, AGENT_PILL, HORIZONTAL_LIST, WIZARD].into_iter().find(|f| f.contains(&opening)).unwrap_or_else(|| panic!("no component {item}"))
}

fn methods(item: &str) -> Vec<Method> {
    let file = file(item);
    // A component that holds what to run says so: `impl<'a, S: 'static> Field<'a, S> {`.
    let head = file.lines().find(|l| l.starts_with("impl<'a") && l.contains(&format!(" {item}<'a"))).expect("a component has methods");
    let src = block(file, head);
    let (mut all, mut doc, mut at) = (Vec::new(), String::new(), 0);
    for line in src.lines() {
        if let Some(d) = line.strip_prefix("    /// ") {
            doc = if doc.is_empty() { d.into() } else { format!("{doc} {d}") };
        } else if let Some(signature) = line.strip_prefix("    pub fn ") {
            let name = &signature[..signature.find(['(', '<']).expect("a method takes arguments")];
            all.push(Method { name, signature, body: block(&src[at..], " {\n"), doc: plain(&std::mem::take(&mut doc)) });
        } else {
            doc.clear();
        }
        at += line.len() + 1;
    }
    all
}

/// Uncached computation of `last` (used to populate the cache and verify cache equivalence).
pub fn parse_last(item: &str) -> &'static str {
    methods(item).iter().rev().find(|m| m.signature.ends_with("-> El {")).expect("a component is drawn").name
}

/// The method that ends the chain and gives the element.
pub fn last(item: &'static str) -> &'static str {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    let mut map = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap();
    *map.entry(item).or_insert_with(|| parse_last(item))
}

/// Uncached computation of `options` (used to populate the cache and verify cache equivalence).
pub fn parse_options(item: &str) -> Vec<Opt> {
    let all = methods(item);
    let new = all.iter().find(|m| m.name == "new").expect("a component starts with `new`").body;
    let mut short: Vec<(&str, &str)> = Vec::new();
    let mut rows: Vec<Opt> = Vec::new();
    for m in all.iter().filter(|m| m.name != "new" && m.signature.contains("-> Self") && (!m.signature.contains("FnOnce") || m.signature.contains("FnOnce(MenuItem"))) {
        let calls = m.body.split("self.").nth(1).and_then(|c| c.split_once('(')).map(|c| c.0).and_then(|c| all.iter().find(|o| o.name == c));
        if let Some(of) = calls {
            // `primary_if` says `primary`, which says `variant`.
            let of = short.iter().find(|s| s.0 == of.name).map_or(of.name, |s| s.1);
            short.push((m.name, of));
            continue;
        }
        let kind = ["Variant", "Size", "Glass", "Lang"].into_iter().find(|k| m.signature.contains(&format!(": {k})")));
        let (choices, default) = if let Some(kind) = kind {
            let start = new.split(&format!("{kind}::")).nth(1).unwrap_or("");
            (self::choices(kind).join(", "), start.split([',', ' ']).next().unwrap_or("").to_string())
        } else {
            let (choices, default) = [("look: &'a Look", ("a look", "the page’s")), ("Option<Color>", ("a colour", "none")), ("ToString", ("text", "none")), ("fn(El)", ("the blur to put there", "none")), ("FnOnce(MenuItem", ("the rest of its look, what to run", "none")), ("line(mut self)", ("nothing to choose", "none")), ("lines: usize", ("lines, what to run", "none")), ("copied: bool", ("on, what to run", "none")), ("lines: &[usize]", ("lines", "none")), ("Fn(", ("what to run", "none")), ("OpenMenu", ("the open menu", "none")), ("Item = &'static Icon", ("an icon for each", "none")), ("Icon", ("an icon", "none")), ("Colors", ("colours", "the look's")), ("buttons: impl", ("buttons", "none")), ("Item = El", ("elements", "none")), (": El)", ("an element", "none")), ("Option<El>", ("an element", "none")), ("[usize]", ("places", "none")), ("Option<usize>", ("an item’s place", "none")), ("isize", ("-1 or 1", "none")), ("usize", ("a digit", "none")), ("&'a str", ("text", "none")), ("Color)", ("a colour", "none")), ("f32", ("points", "none")), ("IntoIterator<", ("a list", "none")), ("AsRef<", ("a value", "none")), ("Into<", ("text", "none"))]
                .into_iter()
                .find(|(ty, _)| m.signature.contains(ty))
                .map_or(("on, off", "off"), |x| x.1);
            let default = if default == "off" && new.contains(&format!(" {}: true", m.name)) { "on" } else { default };
            // Words the component starts with, such as "Choose…".
            let words = new.split(&format!(" {}: \"", m.name)).nth(1).and_then(|w| w.split('"').next());
            // Or a number: `width: 398.0`.
            let number = new.split(&format!(" {}: ", m.name)).nth(1).and_then(|w| w.split(&[',', ' '][..]).next()).filter(|w| w.parse::<f32>().is_ok()).map(|w| w.trim_end_matches(".0"));
            (choices.into(), words.map(|w| format!("“{w}”")).or(number.map(String::from)).unwrap_or(default.into()))
        };
        rows.push(Opt { name: m.name, choices, default, about: m.doc.clone() });
    }
    for row in &mut rows {
        let ways: Vec<String> = short.iter().filter(|s| s.1 == row.name).map(|s| format!("`{}`", s.0)).collect();
        if !ways.is_empty() {
            row.about = format!("{} Shorter: {}.", row.about, ways.join(", "));
        }
    }
    rows
}

/// Everything `item` can be told. A method that only calls another one, such as `primary`, is a
/// shorter way to say it and is named in the other's row.
pub fn options(item: &'static str) -> &'static [Opt] {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static [Opt]>>> = OnceLock::new();
    let mut map = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap();
    map.entry(item).or_insert_with(|| Box::leak(parse_options(item).into_boxed_slice()))
}

/// The parts of `item` that go in its `view`, in the order of the code. None for one whose `view` is
/// given nothing.
pub fn fills(item: &'static str) -> Vec<String> {
    let all = methods(item);
    if !all.iter().any(|m| m.name == "view" && m.signature.contains("parts: ")) {
        return Vec::new();
    }
    all.into_iter().filter(|m| m.signature.contains("&self") && m.signature.ends_with("-> Option<El> {")).map(|m| m.name.to_string()).collect()
}

/// The parts `item` hands out, each with what it is: a method that gives an element and leaves the
/// component for the next. `view`, which puts them together, is not one.
pub fn parts(item: &'static str) -> Vec<(String, String)> {
    if item.is_empty() {
        return Vec::new();
    }
    methods(item).into_iter().filter(|m| m.signature.contains("&self") && (m.signature.ends_with("-> El {") || m.signature.ends_with("-> Option<El> {")) && !["view", "face"].contains(&m.name)).map(|m| (m.name.to_string(), m.doc)).collect()
}

/// What `item` says of its state, for the caller that gives a part something to do.
pub fn tells(item: &'static str) -> Vec<(String, String)> {
    if item.is_empty() {
        return Vec::new();
    }
    methods(item).into_iter().filter(|m| m.signature.contains("&self") && (m.signature.ends_with("-> Mark {") || m.signature.ends_with("-> bool {"))).map(|m| (m.name.to_string(), m.doc)).collect()
}

/// The choices of an enum.
fn choices(item: &str) -> Vec<&'static str> {
    let opening = format!("pub enum {item} {{");
    let src = [BAR, CODE].into_iter().find(|f| f.contains(&opening)).unwrap_or(BUTTON);
    block(src, &opening).lines().map(str::trim).filter(|l| !l.starts_with(['/', '#'])).filter_map(|l| l.strip_suffix(',')).collect()
}

/// Uncached computation of `code` (used to populate the cache and verify cache equivalence).
pub fn parse_code(name: &str) -> String {
    let start = EXAMPLES.find(&format!("fn {name}(l, ")).unwrap_or_else(|| panic!("no example {name}"));
    let body = block(&EXAMPLES[start..], " {");
    body.lines().map(|l| l.strip_prefix("        ").unwrap_or(l)).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// The code of an example: the body of its function.
pub fn code(name: &'static str) -> &'static str {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    let mut map = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap();
    map.entry(name).or_insert_with(|| Box::leak(parse_code(name).into_boxed_str()))
}

/// Uncached computation of `pieces` (used to populate the cache and verify cache equivalence).
pub fn parse_pieces(names: &[&str]) -> Vec<(String, String)> {
    let find = |name: &str| {
        // What a type starts and ends with, which its table of options leaves out.
        if let Some((of, method)) = name.split_once("::").filter(|(of, _)| of.starts_with(char::is_uppercase)) {
            let at = [format!("\nimpl {of} {{"), format!("\nimpl<'a> {of}<'a> {{")].iter().find_map(|head| WIZARD.find(head.as_str())).unwrap_or_else(|| panic!("no type {of}"));
            let end = at + ["(", "<"].iter().filter_map(|after| WIZARD[at..].find(&format!("\n    pub fn {method}{after}"))).min().unwrap_or_else(|| panic!("no {name}"));
            let mut doc: Vec<&str> = WIZARD[..end].lines().rev().map_while(|l| l.strip_prefix("    /// ")).collect();
            doc.reverse();
            return (name.to_string(), plain(&doc.join(" ")));
        }
        // At the start of a line: a method of the same name is inside an `impl`.
        // Two files may have a function of the same name: `sidebar::list` says which.
        let all = [("bar", BAR), ("sidebar", SIDEBAR), ("tab_row", TAB_ROW), ("folder_row", FOLDER_ROW), ("pin_tile", PIN_TILE), ("space_dot", SPACE_DOT), ("card", CARD), ("agent_pill", AGENT_PILL), ("horizontal_list", HORIZONTAL_LIST), ("horizon", HORIZON), ("wizard", WIZARD), ("wizard", WIZARD_KEYS)];
        let (of, name) = name.split_once("::").map_or((None, name), |(file, name)| (Some(file), name));
        // One that holds what to run says so: `pub fn more<S: 'static>(`.
        let at = |src: &str| ["(", "<"].iter().find_map(|after| src.find(&format!("\npub fn {name}{after}")));
        let src = all.into_iter().filter(|f| of.is_none_or(|of| of == f.0)).find_map(|f| Some((f.0, f.1, at(f.1)?)));
        let (file, src, at) = src.unwrap_or_else(|| panic!("no function {name}"));
        let mut doc: Vec<&str> = src[..at].lines().rev().map_while(|l| l.strip_prefix("/// ")).collect();
        doc.reverse();
        (format!("{file}::{name}"), plain(&doc.join(" ")))
    };
    names.iter().map(|n| find(n)).collect()
}

/// The functions a row is put together from, each with what it does: for a component that is a
/// few pieces rather than one builder.
pub fn pieces(names: &'static [&'static str]) -> &'static [(String, String)] {
    static CACHE: OnceLock<Mutex<HashMap<usize, &'static [(String, String)]>>> = OnceLock::new();
    let key = names.as_ptr() as usize;
    let mut map = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap();
    map.entry(key).or_insert_with(|| Box::leak(parse_pieces(names).into_boxed_slice()))
}
