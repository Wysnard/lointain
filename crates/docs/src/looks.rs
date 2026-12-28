//! The HTML of a page in all its looks. Rune writes a page out in the one look it is drawn in, each
//! colour a value of its own. So a page is drawn in every look, and this puts the colours of the
//! others beside the first's: its words and places are the same, and `<html class="dark">` or
//! `class="night"` changes only the colours.

use std::collections::{BTreeMap, HashMap};

/// Where a rule holds: `""` everywhere, or its `@media …`.
type Level = String;
type Colours = BTreeMap<(usize, &'static str), String>;

/// What differs from one look to another.
const PAINTED: [(&str, &str); 3] = [("background", "none"), ("color", "inherit"), ("box-shadow", "none")];

const STYLE: &str = "<style data-rune-static>";

struct Page<'a> {
    levels: Vec<Level>,
    /// What a class paints, at each level.
    classes: HashMap<&'a str, Colours>,
    /// Every opening tag of the drawn page, and where it starts.
    tags: Vec<(usize, &'a str)>,
}

fn painted(level: usize, rule: &str, into: &mut Colours) {
    for (name, value) in rule.split(';').filter_map(|d| d.split_once(':')) {
        if let Some((name, _)) = PAINTED.iter().find(|p| p.0 == name.trim()) {
            into.insert((level, name), value.trim().to_string());
        }
    }
}

fn read(html: &str) -> Page<'_> {
    let css = html.split_once(STYLE).and_then(|(_, r)| r.split_once("</style>")).expect("the page has its styles").0;
    let (mut levels, mut level, mut classes) = (vec![String::new()], 0, HashMap::<&str, Colours>::new());
    let mut rest = css;
    while let Some(end) = rest.find(['{', '}']) {
        let (words, opens) = (rest[..end].trim(), rest[end..].starts_with('{'));
        rest = &rest[end + 1..];
        if !opens {
            level = 0;
        } else if words.starts_with('@') {
            level = levels.iter().position(|l| l == words).unwrap_or_else(|| {
                levels.push(words.to_string());
                levels.len() - 1
            });
        } else {
            let (rule, after) = rest.split_once('}').expect("a rule ends");
            if let Some(class) = words.strip_prefix('.') {
                painted(level, rule, classes.entry(class).or_default());
            }
            rest = after;
        }
    }
    let start = html.find("<div data-rune-static").expect("the page is drawn");
    let end = html[start..].find("<button id=\"dj-trigger\"").map_or(html.len(), |i| start + i);
    let (mut tags, mut at) = (Vec::new(), start);
    while let Some(open) = html[at..end].find('<') {
        at += open;
        let (mut quoted, tag) = (false, &html[at..end]);
        let close = tag.find(|c| {
            quoted ^= c == '"';
            c == '>' && !quoted
        });
        let tag = &tag[..=close.expect("a tag ends")];
        if tag[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            tags.push((at, tag));
        }
        at += tag.len();
    }
    Page { levels, classes, tags }
}

fn attribute<'a>(tag: &'a str, name: &str) -> &'a str {
    tag.split_once(&format!(" {name}=\"")).and_then(|(_, r)| r.split_once('"')).map_or("", |(v, _)| v)
}

fn name_of(tag: &str) -> &str {
    tag[1..].split([' ', '>', '/']).next().unwrap_or_default()
}

/// What `tag` is painted with: by its classes, then by its own style.
fn colours(page: &Page, tag: &str) -> Colours {
    let mut all = Colours::new();
    for class in attribute(tag, "class").split(' ') {
        all.extend(page.classes.get(class).into_iter().flatten().map(|(k, v)| (*k, v.clone())));
    }
    painted(0, attribute(tag, "style"), &mut all);
    all
}

/// The tags of `there` that are those of `here`, in the same order. One that only `there` has is left
/// out: the outline a key gets in the dark alone comes with the live page.
fn same<'a>(html: &str, here: &Page, other: &str, there: &Page<'a>) -> Option<Vec<(usize, &'a str)>> {
    if here.tags.iter().map(|t| name_of(t.1)).eq(there.tags.iter().map(|t| name_of(t.1))) {
        return Some(there.tags.clone());
    }
    let says = |html: &str, (at, tag): (usize, &str)| {
        let words = &html[at + tag.len()..];
        (name_of(tag).to_string(), words[..words.find('<').unwrap_or(words.len())].to_string())
    };
    let mut left = there.tags.iter();
    here.tags.iter().map(|t| { let own = says(html, *t); left.find(|t| says(other, **t) == own).copied() }).collect()
}

/// `html`, with the colours of `others` for when `<html>` has their class.
pub fn merge(slug: &str, html: &str, others: &[(&str, String)]) -> String {
    let own = read(html);
    let others: Vec<(&str, Page)> = others.iter().map(|(class, other)| {
        let mut page = read(other);
        assert!(own.levels == page.levels, "the {slug} page changes at other widths in the look `{class}`");
        page.tags = same(html, &own, other, &page).unwrap_or_else(|| panic!("the {slug} page is made of other elements in the look `{class}`: draw the same ones in every look, or its HTML can't change colour"));
        (*class, page)
    }).collect();
    // What an element is painted with in every other look, and the class that says so.
    let mut kinds: HashMap<Vec<Colours>, usize> = HashMap::new();
    let mut css = String::new();
    let (mut out, mut from) = (String::with_capacity(html.len() * 5 / 4), 0);
    for (i, (at, tag)) in own.tags.iter().enumerate() {
        let here = colours(&own, tag);
        let there: Vec<Colours> = others.iter().map(|(_, page)| {
            let mut all = colours(page, page.tags[i].1);
            if all != here {
                // What only this look paints has to go in the other.
                for (name, nothing) in PAINTED {
                    if here.keys().any(|k| k.1 == name) {
                        all.entry((0, name)).or_insert_with(|| nothing.into());
                    }
                }
            }
            all
        }).collect();
        if there.iter().all(|c| *c == here) {
            continue;
        }
        let next = kinds.len();
        let kind = *kinds.entry(there.clone()).or_insert(next);
        if kind == next {
            for ((class, _), painted) in others.iter().zip(&there) {
                for (n, level) in own.levels.iter().enumerate() {
                    let rule: String = painted.iter().filter(|(k, _)| k.0 == n).map(|((_, name), value)| format!("{name}:{value}!important;")).collect();
                    if !rule.is_empty() {
                        let rule = format!("html.{class} .k{kind}{{{rule}}}");
                        css += &if level.is_empty() { rule } else { format!("{level}{{{rule}}}") };
                    }
                }
            }
        }
        out += &html[from..*at];
        from = at + tag.len();
        // After the first class: `still_icons` and the page's rules read the last.
        out += &match tag.split_once(" class=\"") {
            Some((before, after)) => format!("{before} class=\"k{kind} {after}"),
            None => format!("<{} class=\"k{kind}\"{}", name_of(tag), &tag[1 + name_of(tag).len()..]),
        };
    }
    out += &html[from..];
    let end = out.find(STYLE).and_then(|i| out[i..].find("</style>").map(|e| i + e)).expect("the page has its styles");
    out.insert_str(end, &css);
    out
}

#[cfg(test)]
mod tests {
    use super::merge;

    fn page(css: &str, body: &str) -> String {
        format!("<style data-rune-static>{css}</style><div data-rune-static class=\"a0\">{body}</div>")
    }

    #[test]
    fn only_the_colours_of_the_other_look_are_added() {
        let light = page(".a0{height:1px;background:#fff}.a1{color:#111}@media (min-width:9px){.c0{color:#222}}", "<p class=\"a1 c0\">a &gt; b</p><i style=\"color:#333;top:0\">x</i><b class=\"a1\">y</b>");
        // Here two elements share a class that are apart in the light, and one has a shadow less.
        let dark = page(".a0{height:1px;background:#000}.a1{color:#eee}.a2{color:#111}@media (min-width:9px){.c0{color:#ddd}}", "<p class=\"a1 c0\">a &gt; b</p><i style=\"color:#ccc;top:0\">x</i><b class=\"a2\">y</b>");
        let both = merge("test", &light, &[("dark", dark)]);
        assert!(both.contains("html.dark .k0{background:#000!important;}html.dark .k1{color:#eee!important;}@media (min-width:9px){html.dark .k1{color:#ddd!important;}}html.dark .k2{color:#ccc!important;}</style>"), "{both}");
        assert!(both.contains("<div data-rune-static class=\"k0 a0\"><p class=\"k1 a1 c0\">a &gt; b</p><i class=\"k2\" style=\"color:#333;top:0\">x</i><b class=\"a1\">y</b>"), "{both}");
        assert_eq!(merge("test", &light, &[("dark", light.clone())]), light, "nothing to add");
    }

    #[test]
    fn a_colour_only_the_first_look_has_goes_in_the_other() {
        let light = page(".a0{color:#111}.a1{box-shadow:0 1px #000}", "<p class=\"a1\"></p>");
        let dark = page(".a0{color:#111}.a1{background:#222}", "<p class=\"a1\"></p>");
        assert!(merge("test", &light, &[("dark", dark)]).contains("html.dark .k0{background:#222!important;box-shadow:none!important;}"));
    }

    #[test]
    fn what_only_the_other_look_draws_is_left_out() {
        let light = page(".a1{color:#111}", "<i>New tab</i><p class=\"a1\">T</p>");
        let dark = page(".a1{color:#eee}.a2{background:#222}", "<i>New tab</i><b class=\"a2\"><p class=\"a1\">T</p></b>");
        let both = merge("test", &light, &[("dark", dark)]);
        assert!(both.contains("html.dark .k0{color:#eee!important;}</style>") && both.ends_with("<i>New tab</i><p class=\"k0 a1\">T</p></div>"), "{both}");
    }

    #[test]
    #[should_panic(expected = "made of other elements")]
    fn a_look_with_other_elements_is_refused() {
        merge("test", &page("", "<p></p>"), &[("dark", page("", "<b></b>"))]);
    }
}
