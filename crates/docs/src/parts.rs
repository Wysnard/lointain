//! What the page is built from besides the shared components: headings, words with code in them,
//! an example with its code, and a table.

use lointain_ui::{Look, horizon};
use lointain_ui::code::CodeBlock;
use rune::{Color, El, Span, TextStyle, col, el, rich, row, text};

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
        1 => (42.0, 48.0, 0.0),
        2 => (24.0, 31.0, 44.0),
        _ => (17.0, 24.0, 40.0),
    };
    // The horizon's serif, in the one title of the page.
    let font = if level == 1 { horizon::title(size) } else { l.font(size, 600.0).tracking(-0.018 * size) };
    let e = text(words.to_string()).font(font.lh(lh)).color(l.foreground).wrap().selectable(true).mt(top);
    e.key(id.to_string()).role("heading").level(level)
}

/// Words, with what is between backticks as code.
pub fn prose(l: &Look, words: &str, size: f32, ink: Color) -> El {
    let (mut plain, mut spans) = (String::new(), Vec::new());
    for (i, part) in words.split('`').enumerate() {
        let start = plain.len();
        plain.push_str(part);
        if i % 2 == 1 {
            spans.push(Span::new(start, plain.len()).mono().size(size - 1.5).color(l.foreground).bg(l.foreground.alpha(0.08), 3.0));
        }
    }
    rich(plain, spans).font(l.font(size, 400.0).lh((size * 1.6).round())).color(ink).wrap().selectable(true)
}

/// How much of a long example shows before "Show all".
const SHORT: usize = 5;

fn rule(l: &Look) -> El {
    el().w_full().h(1.0).fill(l.foreground.alpha(0.13)).a11y_hidden()
}

/// A thin outline around an example, and nothing behind it: the page's own colour is inside too.
pub fn frame(l: &Look, name: &str, parts: Vec<El>) -> El {
    let mut f = col().key(format!("{name}-frame")).w_full().min_w(0.0).radius(12.0).clip_rounded(12.0).border(1.0, l.foreground.alpha(if l.dark { 0.19 } else { 0.14 }));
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

/// Long examples show their start until asked for all. The HTML shows all.
pub fn code(s: &Docs, l: &Look, name: &'static str, code: String) -> El {
    listing(s, l, name, code, None)
}

/// Set source on a darker ground. In Try it, keep every line visible as changes light up.
pub fn listing(s: &Docs, l: &Look, name: &'static str, code: String, lit: Option<&[usize]>) -> El {
    let mut block = CodeBlock::new(l, name, code).bare(true);
    if !crate::web::is_static_export() {
        block = block.copy(s.copied == Some(name), move |s: &mut Docs, done| s.copied = done.then_some(name));
    }
    block = match lit {
        Some(lines) => block.lit(lines),
        None if !crate::web::is_static_export() => block.fold(SHORT, s.code.contains(name), move |s: &mut Docs, _| s.unfold(name)),
        None => block,
    };
    block.view().fill(l.scrim.alpha(if l.dark { 0.26 } else { 0.04 }))
}

/// The live component with the code that makes it, in one frame.
pub fn example(s: &Docs, l: &Look, w: Width, name: &'static str, label: &str, live: El, source: String) -> El {
    frame(l, name, vec![stage(w, live, 136.0), code(s, l, name, source)]).role("group").label(label.to_string())
}

/// What a component can be told, a row each.
pub fn options(l: &Look, w: Width, name: &str, rows: &[source::Opt]) -> El {
    let small = l.font(13.5, 400.0).lh(21.0);
    let line = |key: String, [name, choices, default, about]: [El; 4]| {
        let r = if w == Width::Phone {
            let kinds = row().gap(6.0).child(choices).child(text("· default").font(small).color(l.muted_foreground)).child(default);
            col().gap(3.0).child(name).child(about.w_full()).child(kinds)
        } else {
            let fixed = |e: El, w: f32| e.w(w).shrink_by(0.0);
            row().gap(16.0).items_start().child(fixed(name, 108.0)).child(fixed(choices, 150.0)).child(fixed(default, 82.0)).child(about.w(0.0).grow(1.0).min_w(0.0))
        };
        col().key(key).role("row").w_full().child(r.w_full().py(10.0)).child(rule(l))
    };
    let mut t = col().key(format!("{name}-table")).role("table").label("Options").w_full().mt(12.0);
    if w != Width::Phone {
        t = t.child(line("options-head".into(), ["Option", "Choices", "Default", "What it does"].map(|h| text(h).font(l.font(13.5, 600.0).lh(21.0)).color(l.foreground).role("columnheader"))));
    }
    for o in rows {
        let cell = |t: &str| text(t.to_string()).font(small).color(l.muted_foreground).wrap().role("cell");
        let name = text(o.name).font(TextStyle::new(13.0, 400.0).lh(21.0).mono()).color(l.foreground).role("rowheader");
        t = t.child(line(format!("option-{}", o.name), [name, cell(&o.choices), cell(&o.default), prose(l, &o.about, 13.5, l.foreground).role("cell")]));
    }
    t
}

/// The functions a component is put together from, a row each.
pub fn pieces(l: &Look, w: Width, name: &str, rows: &[(String, String)]) -> El {
    let mut table = col().key(format!("{name}-table")).w_full().mt(16.0);
    for (name, about) in rows {
        let name = text(name.clone()).key(format!("piece-{name}")).font(TextStyle::new(13.0, 500.0).mono()).color(l.foreground).selectable(true);
        let about = prose(l, about, 14.0, l.foreground);
        let r = if w == Width::Phone { col().gap(6.0).child(name).child(about) } else { row().w_full().gap(20.0).items_start().child(name.w(210.0).shrink_by(0.0)).child(about.w(0.0).grow(1.0).min_w(0.0)) };
        table = table.child(rule(l)).child(r.py(12.0));
    }
    table.child(rule(l))
}
