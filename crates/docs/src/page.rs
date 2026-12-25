//! The page: Button, then Icon button.

use lointain_ui::{Look, inputs};
use rune::{Cx, El, Tx, col, el, row, spacer, text};

use crate::examples::{self, Example};
use crate::parts::{self, Width, heading, prose};
use crate::{Docs, play, source};

// ---- Written by hand ----------------------------------------------------------------------------

const WHEN: &[&str] = &[
    "Use a button for something that happens: saving, closing, deleting, opening a dialog.",
    "Use an icon button when space is short and the icon is familiar, such as close or reload.",
    "To pick one of a few options that stay visible, use a segmented control. To turn something on or off, use a switch.",
];

/// An example to follow and one to avoid, and why.
const PAIRS: &[[(&str, &str); 2]] = &[
    [
        ("do_one_primary", "Give a dialog one primary button: what the person most likely came to do."),
        ("dont_two_primaries", "Two primaries: neither stands out, and the safe choice is harder to see."),
    ],
    [
        ("do_say_what_happens", "Say what will happen, so the button makes sense without the question above it."),
        ("dont_say_ok", "Yes or OK, which mean nothing alone, or a plain button when something is destroyed."),
    ],
];

/// The list of sections: the key each one's heading has, its words, and whether it is inside one.
fn sections() -> Vec<(&'static str, &'static str, bool)> {
    let of = |prefix: &'static str| examples::ALL.iter().filter(move |e| e.name.starts_with(prefix)).map(|e| (e.name, e.title(), true));
    let mut all = vec![("when", "When to use it", false), ("examples", "Examples", false)];
    all.extend(of("button_"));
    all.extend([("options", "Options", false), ("icon-button", "Icon button", false)]);
    all.extend(of("icon_button_"));
    all.push(("icon-options", "Options", true));
    all
}

// ---- The page -----------------------------------------------------------------------------------

pub fn view(s: &Docs, cx: &mut Cx<Docs>) -> El {
    let w = cx.layout_with("page", |r| Width::of(r[2])).unwrap_or(Width::Wide);
    let l = &s.look();
    let gutter = if w == Width::Phone { 16.0 } else { 24.0 };
    let framed = |e: El| e.w_full().max_w(1040.0).px(gutter);
    let mut body = row().items_start().gap(80.0).pt(if w == Width::Phone { 32.0 } else { 48.0 }).pb(96.0);
    body = body.child(article(s, l, w).w(0.0).grow(1.0).min_w(0.0).max_w(720.0));
    if w == Width::Wide {
        body = body.child(contents(l));
    }
    col().key("page").w_full().fill(l.surface).items_center().child(top(s, l, framed)).child(framed(body))
}

fn top(s: &Docs, l: &Look, framed: impl Fn(El) -> El) -> El {
    let looks = [("air", "Air".to_string()), ("night", "Private Night".to_string())];
    let pick = |s: &mut Docs, v: &'static str, _: &mut Tx| s.night = v == "night";
    let name = row().gap(6.0).center_y().child(text("Lointain").font(l.font(14.0, 600.0)).color(l.ink)).child(text("components").font(l.font(14.0, 400.0)).color(l.muted));
    let bar = framed(row().h(56.0).center_y().child(name).child(spacer()).child(inputs::segmented(l, l.t.radius.control, "look", &looks, if s.night { "night" } else { "air" }, false, false, pick)));
    col().key("top").role("banner").w_full().items_center().fill(l.surface).child(bar).child(el().w_full().h(1.0).fill(l.wash(0.09)).a11y_hidden())
}

fn contents(l: &Look) -> El {
    let mut nav = col().key("contents").role("navigation").label("On this page").w(180.0).shrink_by(0.0);
    for (id, words, inside) in sections() {
        let link = row().href(format!("#{id}")).h(28.0).pl(if inside { 14.0 } else { 0.0 }).center_y().hover_group();
        nav = nav.child(link.child(text(words).font(l.font(13.5, 400.0)).color(l.muted).group_color(l.ink)));
    }
    nav
}

fn shown(s: &Docs, l: &Look, e: &'static Example) -> El {
    col().w_full()
        .child(heading(l, e.name, e.title(), 3))
        .child(prose(l, &e.about(), 15.0, l.muted).mt(4.0))
        .child(parts::example(s, l, e.name, e.title(), (e.draw)(l), source::code(e.name)))
}

fn article(s: &Docs, l: &Look, w: Width) -> El {
    let options = |item: &str| source::options(item).into_iter().map(|o| [o.name.to_string(), o.takes, o.about]).collect();
    let choices = |item: &str| source::choices(item).into_iter().map(|(name, about)| [name.to_string(), String::new(), about]).collect::<Vec<_>>();
    let head = ["Option", "Takes", "What it does"];
    let of = |prefix: &'static str| examples::ALL.iter().filter(move |e| e.name.starts_with(prefix));

    let mut a = col().key("main").role("main")
        .child(heading(l, "button", "Button", 1))
        .child(prose(l, "Runs an action when it is pressed.", 18.0, l.muted).mt(6.0).mb(12.0))
        .child(play::view(s, l, w))
        .child(heading(l, "when", "When to use it", 2));
    let mut list = col().key("when-list").role("list").w_full().gap(8.0).mt(12.0);
    for words in WHEN {
        list = list.child(row().role("listitem").w_full().gap(12.0).items_start()
            .child(el().size(5.0, 5.0).radius(2.5).fill(l.muted).mt(10.0).shrink_by(0.0))
            .child(prose(l, words, 15.5, l.ink).w(0.0).grow(1.0).min_w(0.0)));
    }
    a = a.child(list);
    for (i, pair) in PAIRS.iter().enumerate() {
        let mut both = if w == Width::Phone { col().gap(28.0) } else { row().gap(40.0).items_start() };
        for (name, why) in pair {
            let good = name.starts_with("do_");
            let tone = if good { l.query_tone().ink } else { l.danger_tone().ink };
            let side = col().key(format!("{name}-pair")).role("figure").label(if good { "Do" } else { "Don’t" }).gap(18.0)
                .child((examples::named(name).draw)(l))
                .child(col().w_full().gap(8.0).child(el().w_full().h(2.0).fill(tone).a11y_hidden())
                    .child(text(if good { "Do" } else { "Don’t" }).font(l.font(14.0, 600.0)).color(tone))
                    .child(prose(l, why, 14.5, l.ink).w_full()));
            both = both.child(if w == Width::Phone { side.w_full() } else { side.w(0.0).grow(1.0).min_w(0.0) });
        }
        a = a.child(both.key(format!("pair-{i}")).w_full().mt(32.0));
    }
    a = a.child(heading(l, "examples", "Examples", 2));
    for e in of("button_") {
        a = a.child(shown(s, l, e));
    }
    a = a.child(heading(l, "options", "Options", 2))
        .child(prose(l, "Start with `new`, add what you need, and finish with `press`.", 15.5, l.ink).mt(8.0))
        .child(parts::table(l, "button-options", w, head, options("Button")))
        .child(heading(l, "strengths", "Strengths", 3))
        .child(parts::table(l, "strength-choices", w, ["Strength", "", "For"], choices("Strength")))
        .child(heading(l, "sizes", "Sizes", 3))
        .child(parts::table(l, "size-choices", w, ["Size", "", "For"], choices("Size")))
        .child(heading(l, "icon-button", "Icon button", 2))
        .child(prose(l, "A button that is only an icon, for an action people know at a glance.", 17.0, l.muted).mt(6.0));
    for e in of("icon_button_") {
        a = a.child(shown(s, l, e));
    }
    a.child(heading(l, "icon-options", "Options", 3)).child(parts::table(l, "icon-button-options", w, head, options("IconButton")))
}
