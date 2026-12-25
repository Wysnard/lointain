//! What the page is built from besides the shared components: headings, words with code in them, a
//! block of code, and a table.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use lointain_ui::button::Button;
use lointain_ui::{Look, mix_oklab};
use rune::{Color, El, Span, TextStyle, Tx, col, el, rich, row, text};

use crate::{Docs, source};

/// Widths at which the page changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Width {
    Phone,
    /// The list of components goes above the page.
    Narrow,
    /// It has a column of its own.
    Wide,
    /// So do the page's sections.
    Full,
}

impl Width {
    pub fn of(w: f32) -> Width {
        if w < 640.0 {
            Width::Phone
        } else if w < 900.0 {
            Width::Narrow
        } else if w < 1180.0 {
            Width::Wide
        } else {
            Width::Full
        }
    }
}

pub fn heading(l: &Look, id: &str, words: &str, level: u32) -> El {
    let (size, lh, top) = match level {
        1 => (36.0, 42.0, 0.0),
        2 => (24.0, 31.0, 64.0),
        _ => (17.0, 24.0, 40.0),
    };
    let e = text(words.to_string()).font(l.font(size, 600.0).lh(lh).tracking(-0.018 * size)).color(l.ink).wrap().selectable(true).mt(top);
    e.key(id.to_string()).role("heading").level(level)
}

/// Words, with what is between backticks as code.
pub fn prose(l: &Look, words: &str, size: f32, ink: Color) -> El {
    let (mut plain, mut spans) = (String::new(), Vec::new());
    for (i, part) in words.split('`').enumerate() {
        let start = plain.len();
        plain.push_str(part);
        if i % 2 == 1 {
            spans.push(Span::new(start, plain.len()).mono().size(size - 1.5).bg(l.wash(0.07), 3.0));
        }
    }
    rich(plain, spans).font(l.font(size, 400.0).lh((size * 1.6).round())).color(ink).wrap().selectable(true)
}

fn painted(l: &Look, code: &str) -> Vec<Span> {
    let pull = |c: Color| mix_oklab(c, l.ink, if l.dark { 0.15 } else { 0.35 });
    let (string, name, number) = (pull(l.query_tone().ink), pull(l.command_tone().ink), pull(l.danger_tone().ink));
    let bytes = code.as_bytes();
    let (mut spans, mut i) = (Vec::new(), 0);
    while i < bytes.len() {
        let start = i;
        let word = |i: &mut usize| while *i < bytes.len() && (bytes[*i].is_ascii_alphanumeric() || matches!(bytes[*i], b'_' | b'.') && bytes[start].is_ascii_digit() || bytes[*i] == b'_') { *i += 1 };
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                i = (i + 1).min(bytes.len());
                spans.push(Span::new(start, i).color(string));
            }
            b if b.is_ascii_digit() => {
                word(&mut i);
                spans.push(Span::new(start, i).color(number));
            }
            b if b.is_ascii_alphabetic() => {
                word(&mut i);
                if b.is_ascii_uppercase() || matches!(&code[start..i], "true" | "false" | "let") {
                    spans.push(Span::new(start, i).color(name));
                }
            }
            _ => i += 1,
        }
    }
    spans
}

fn painted_cached(l: &Look, code: &str) -> Vec<Span> {
    static CACHE: OnceLock<Mutex<HashMap<(bool, String), Vec<Span>>>> = OnceLock::new();
    let mut map = CACHE.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap();
    let key = (l.dark, code.to_string());
    if let Some(spans) = map.get(&key) {
        return spans.clone();
    }
    let spans = painted(l, code);
    map.insert(key, spans.clone());
    spans
}
/// How much of a long example shows before "Show all".
const SHORT: usize = 5;

fn rule(l: &Look) -> El {
    el().w_full().h(1.0).fill(l.wash(0.10)).a11y_hidden()
}

/// A thin outline around an example, and nothing behind it: the page's own colour is inside too.
pub fn frame(l: &Look, name: &str, parts: Vec<El>) -> El {
    let mut f = col().key(format!("{name}-frame")).w_full().min_w(0.0).radius(12.0).clip_rounded(12.0).border(1.0, l.wash(0.12));
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            f = f.child(rule(l));
        }
        f = f.child(part);
    }
    f
}

/// The component in the middle, with room around it.
pub fn stage(w: Width, live: El, min_h: f32) -> El {
    let pad = if w == Width::Phone { 16.0 } else { 32.0 };
    row().w_full().min_h(min_h).px(pad).py(28.0).center().child(live)
}

/// Code with its Copy button. More than a few lines show their start, until asked for all.
pub fn code(s: &Docs, l: &Look, name: &'static str, code: String) -> El {
    let static_export = crate::web::is_static_export();
    let lines = code.lines().count();
    let (long, all) = (lines > SHORT + 1, static_export || s.code.contains(name));
    let shown = if long && !all { code.lines().take(SHORT).collect::<Vec<_>>().join("\n") } else { code.clone() };
    let font = TextStyle::new(13.0, 400.0).lh(22.0).mono();
    let words = rich(shown.clone(), painted_cached(l, &shown)).font(font).color(l.ink).selectable(true);
    let mut top = row().w_full().min_w(0.0).gap(12.0).items_start()
        .child(row().key(format!("{name}-scroll")).grow(1.0).w(0.0).min_w(0.0).scroll_x().child(words));
    if !static_export {
        let copy = Button::new(l, if s.copied == Some(name) { "Copied" } else { "Copy" }).small().quiet().press(move |_: &mut Docs, tx: &mut Tx| {
            tx.copy_then(code.clone(), move |s: &mut Docs, done, _| s.copied = done.is_ok().then_some(name));
        });
        top = top.child(copy.key(format!("{name}-copy")).mt(-4.0).mr(-6.0));
    }
    let mut block = col().w_full().min_w(0.0).px(18.0).py(16.0).gap(8.0).items_start().child(top);
    if long && !static_export {
        let more = Button::new(l, if all { "Show less".to_string() } else { format!("Show all {lines} lines") }).small().quiet().press(move |s: &mut Docs, _: &mut Tx| {
            if !s.code.remove(name) {
                s.code.insert(name);
            }
        });
        block = block.child(more.key(format!("{name}-more")).ml(-10.0));
    }
    block
}

/// The live component with the code that makes it, in one frame.
pub fn example(s: &Docs, l: &Look, w: Width, name: &'static str, label: &str, live: El, source: String) -> El {
    frame(l, name, vec![stage(w, live, 136.0), code(s, l, name, source)]).role("group").label(label.to_string())
}

/// What a component can be told, a row each.
pub fn options(l: &Look, w: Width, rows: &[source::Opt]) -> El {
    let small = l.font(13.5, 400.0).lh(21.0);
    let line = |key: String, [name, choices, default, about]: [El; 4]| {
        let r = if w == Width::Phone {
            let kinds = row().gap(6.0).child(choices).child(text("· default").font(small).color(l.muted)).child(default);
            col().gap(3.0).child(name).child(about.w_full()).child(kinds)
        } else {
            let fixed = |e: El, w: f32| e.w(w).shrink_by(0.0);
            row().gap(16.0).items_start().child(fixed(name, 108.0)).child(fixed(choices, 150.0)).child(fixed(default, 82.0)).child(about.w(0.0).grow(1.0).min_w(0.0))
        };
        col().key(key).role("row").w_full().child(r.w_full().py(10.0)).child(rule(l))
    };
    let mut t = col().key("options-table").role("table").label("Options").w_full().mt(12.0);
    if w != Width::Phone {
        t = t.child(line("options-head".into(), ["Option", "Choices", "Default", "What it does"].map(|h| text(h).font(small).color(l.muted).role("columnheader"))));
    }
    for o in rows {
        let cell = |t: &str| text(t.to_string()).font(small).color(l.muted).wrap().role("cell");
        let name = text(o.name).font(TextStyle::new(13.0, 400.0).lh(21.0).mono()).color(l.ink).role("rowheader");
        t = t.child(line(format!("option-{}", o.name), [name, cell(&o.choices), cell(&o.default), prose(l, &o.about, 13.5, l.ink).role("cell")]));
    }
    t
}

/// The functions a component is put together from, a row each.
pub fn pieces(l: &Look, w: Width, rows: &[(String, String)]) -> El {
    let mut table = col().key("pieces-table").w_full().mt(16.0);
    for (name, about) in rows {
        let name = text(name.clone()).key(format!("piece-{name}")).font(TextStyle::new(13.0, 500.0).mono()).color(l.ink).selectable(true);
        let about = prose(l, about, 14.0, l.ink);
        let r = if w == Width::Phone { col().gap(6.0).child(name).child(about) } else { row().w_full().gap(20.0).items_start().child(name.w(210.0).shrink_by(0.0)).child(about.w(0.0).grow(1.0).min_w(0.0)) };
        table = table.child(rule(l)).child(r.py(12.0));
    }
    table.child(rule(l))
}
