//! What the page reads from the code it documents.

const BUTTON: &str = include_str!("../../ui/src/button.rs");
const INPUTS: &str = include_str!("../../ui/src/inputs.rs");
const EXAMPLES: &str = include_str!("examples.rs");

/// One public method of a component.
pub struct Opt {
    pub name: &'static str,
    /// What it takes, in words.
    pub takes: String,
    pub about: String,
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
    if INPUTS.contains(&format!("pub struct {item}<")) { INPUTS } else { BUTTON }
}

/// Every public method of `item`, in order, with its doc comment.
pub fn options(item: &str) -> Vec<Opt> {
    let (mut all, mut doc) = (Vec::new(), String::new());
    for line in block(file(item), &format!("impl<'a> {item}<'a> {{")).lines() {
        if let Some(d) = line.strip_prefix("    /// ") {
            if !doc.is_empty() {
                doc.push(' ');
            }
            doc.push_str(d);
        } else if let Some(sig) = line.strip_prefix("    pub fn ") {
            let (name, rest) = sig.split_at(sig.find(['(', '<']).expect("a method takes arguments"));
            all.push(Opt { name, takes: takes(rest), about: plain(&std::mem::take(&mut doc)) });
        } else if !line.trim_start().starts_with("//") {
            doc.clear();
        }
    }
    all
}

/// A method's arguments after `self`, said plainly.
fn takes(sig: &str) -> String {
    let mut words = Vec::new();
    for (ty, said) in [("&'a Look", "the look"), ("&'static Icon", "an icon"), ("IntoIterator<", "the options"), ("label: impl Into<String>", "text"), ("words: impl Into<String>", "text"), ("keys: impl Into<String>", "text"), ("key: impl Into<String>", "a key"), ("AsRef<str>", "a value"), (": bool", "true or false"), (": Size", "Size"), (": Strength", "Strength"), ("Fn(", "what to run")] {
        if sig.contains(ty) {
            words.push(said);
        }
    }
    words.join(", ")
}

/// Every choice of an enum with its doc comment.
pub fn choices(item: &str) -> Vec<(&'static str, String)> {
    let (mut all, mut doc) = (Vec::new(), String::new());
    for line in block(BUTTON, &format!("pub enum {item} {{")).lines().map(str::trim) {
        if let Some(d) = line.strip_prefix("/// ") {
            doc = if doc.is_empty() { d.into() } else { format!("{doc} {d}") };
        } else if let Some(name) = line.strip_suffix(',').filter(|_| !line.starts_with('#')) {
            all.push((name, plain(&std::mem::take(&mut doc))));
        }
    }
    all
}

/// The code of an example: the body of its function.
pub fn code(name: &str) -> String {
    let start = EXAMPLES.find(&format!("fn {name}(l, ")).unwrap_or_else(|| panic!("no example {name}"));
    let body = block(&EXAMPLES[start..], " {");
    body.lines().map(|l| l.strip_prefix("        ").unwrap_or(l)).collect::<Vec<_>>().join("\n").trim().to_string()
}
