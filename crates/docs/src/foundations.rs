//! The pages about no component: colour, type, shape and icons. Every value is read from the theme
//! or measured on what is drawn, so they say what the browser does.

use lointain_core::theme::{self, Theme};
use lointain_ui::button::Size;
use lointain_ui::wcag::{blend, wcag_contrast};
use lointain_ui::{Look, color, icons as set, menu, notice};
use rune::{Color, Cursor, El, TextStyle, Tx, col, el, icon, row, text};

use crate::Docs;
use crate::pages::Section;
use crate::parts::Width;

fn theme_of(s: &Docs) -> &'static Theme {
    crate::theme_for(s.night)
}

fn small(l: &Look, words: impl Into<String>) -> El {
    text(words.into()).font(l.font(12.5, 400.0).lh(18.0)).color(l.muted).wrap().selectable(true)
}

fn name(l: &Look, words: impl Into<String>) -> El {
    text(words.into()).font(l.font(14.0, 550.0)).color(l.ink).selectable(true)
}

/// Cards side by side, as many as fit.
fn grid(w: Width, cards: Vec<El>) -> El {
    let across = match w {
        Width::Phone => 2,
        Width::Narrow => 3,
        _ => 4,
    };
    let mut rows = col().w_full().gap(24.0).mt(18.0);
    let mut left = cards.into_iter().peekable();
    let mut row_idx = 0usize;
    while left.peek().is_some() {
        let mut r = row().key(format!("grid-r-{row_idx}")).w_full().gap(16.0).items_start();
        for col_idx in 0..across {
            r = r.child(left.next().unwrap_or_else(|| el().key(format!("grid-pad-{row_idx}-{col_idx}"))).w(0.0).grow(1.0).min_w(0.0));
        }
        rows = rows.child(r);
        row_idx += 1;
    }
    rows
}

/// A line of a list: what it is, a sample, and what is known about it.
fn line(l: &Look, key: String, body: El) -> El {
    col().key(key).w_full().child(body.py(14.0)).child(el().w_full().h(1.0).fill(l.wash(0.10)).a11y_hidden())
}

// ---- Colour -------------------------------------------------------------------------------------

fn swatch(l: &Look, key: &str, title: &str, fill: Color, about: String) -> El {
    col().key(format!("colour-{key}")).gap(3.0)
        .child(el().w_full().h(64.0).radius(10.0).fill(fill).border(1.0, l.wash(0.14)).mb(6.0))
        .child(name(l, title))
        .child(small(l, about))
}

pub fn colour(s: &Docs, l: &Look, w: Width) -> Vec<Section> {
    let t = theme_of(s);
    let on = |ink: Color| format!("{:.1} on the page", wcag_contrast(blend(ink, l.page), l.page));
    let what = |name: &str| match name {
        "frame" => "The window around the page, before the Space tints it.".into(),
        "surface" => "Dialogs and cards, before the Space gives its hint of colour.".into(),
        "ink" => format!("Words. {}.", on(l.ink)),
        "muted" => format!("Quieter words. {}.", on(l.muted)),
        "line" => "Hairlines between things.".into(),
        "accent" => "The one main action.".into(),
        "page" => "The sheet a page is on, before the Space gives its hint of colour. A website’s stays as it is.".into(),
        "scrim" => "Over the page while a dialog is open.".into(),
        "query" => "Searching the web, in the command bar.".into(),
        "command" => "Running a command.".into(),
        "danger" => "Destroying something. Its words are a deeper red.".into(),
        _ => String::new(),
    };
    let roles = t.colors.named().into_iter().map(|(n, hex)| swatch(l, n, n, color(hex), format!("{hex}\n{}", what(n)))).collect();
    let spaces = t.spaces.iter().zip(theme::SPACE_NAMES).map(|(hex, n)| swatch(l, &format!("space-{n}"), n, color(hex), hex.clone())).collect();
    vec![("roles", "What each colour is for", grid(w, roles)), ("spaces", "The Spaces’ colours", grid(w, spaces))]
}

// ---- Type ---------------------------------------------------------------------------------------

pub fn kind(_: &Docs, l: &Look, w: Width) -> Vec<Section> {
    let styles: [(&str, TextStyle, f32, f32, &str); 5] = [
        ("big", l.big(), l.size + 5.0, 500.0, "What is typed in the command bar."),
        ("strong", l.strong(), l.size, 600.0, "The one that is on, or the name of a group."),
        ("body", l.body(), l.size, 450.0, "Everything else."),
        ("small", l.small(), l.size - 1.5, 500.0, "What stands under or beside the main words."),
        ("label", l.label(), l.size - 2.5, 650.0, "THE WORD OVER A GROUP."),
    ];
    let mut list = col().w_full().mt(10.0);
    for (n, style, size, weight, about) in styles {
        let facts = small(l, format!("Look::{n} · {size} pt · {weight}"));
        let sample = text(about).font(style).color(l.ink).wrap().min_w(0.0);
        let body = if w == Width::Phone { col().gap(6.0).child(sample).child(facts) } else { row().w_full().gap(24.0).center_y().child(sample.w(0.0).grow(1.0)).child(facts.w(190.0).shrink_by(0.0)) };
        list = list.child(line(l, format!("type-{n}"), body));
    }
    let mut weights = col().w_full().mt(10.0);
    for (weight, about) in [(400.0, "A detail"), (450.0, "Reading"), (550.0, "A button"), (600.0, "The one that is on")] {
        weights = weights.child(line(l, format!("weight-{weight}"), row().w_full().gap(24.0).center_y()
            .child(text(about).font(l.font(18.0, weight)).color(l.ink).grow(1.0))
            .child(small(l, format!("{weight}")).w(60.0).shrink_by(0.0))));
    }
    vec![("styles", "Styles", list), ("weights", "Weights", weights)]
}

// ---- Shape --------------------------------------------------------------------------------------

pub fn shape(s: &Docs, l: &Look, w: Width) -> Vec<Section> {
    let t = theme_of(s);
    let corner = |n: &str, r: f32, about: &str| {
        col().key(format!("corner-{n}")).gap(3.0)
            .child(el().w_full().h(64.0).radius(r).fill(l.wash(0.05)).border(1.0, l.wash(0.22)).mb(6.0))
            .child(name(l, format!("{r} pt")))
            .child(small(l, about.to_string()))
    };
    let corners = vec![
        corner("control", t.radius.control, "Buttons, fields and rows. [radius] control"),
        corner("page", t.radius.page, "The page’s sheet. [radius] page"),
        corner("menu", menu::RADIUS, "Menus."),
        corner("notice", notice::RADIUS, "Notices."),
        corner("bar", t.radius.bar, "The command bar. [radius] bar"),
    ];
    let mut heights = col().w_full().mt(10.0);
    for (n, h, about) in [
        ("Small", Size::Small.height(), "Toolbars, and rows of a list"),
        ("Medium", Size::Medium.height(), "Dialogs, cards and pages"),
        ("Large", Size::Large.height(), "The main step of a page of its own"),
        ("A row in a menu", menu::ROW_H, "And in a dropdown"),
        ("A tab", t.layout.row_height, "[layout] row_height"),
    ] {
        let mark = el().size(6.0, h).radius(3.0).fill(l.ink.alpha(0.55)).shrink_by(0.0);
        heights = heights.child(line(l, format!("height-{h}"), row().w_full().gap(18.0).center_y()
            .child(row().w(12.0).child(mark))
            .child(col().w(0.0).grow(1.0).min_w(0.0).gap(2.0).child(name(l, n)).child(small(l, about)))
            .child(small(l, format!("{h} pt")).shrink_by(0.0))));
    }
    let c = menu::colors(l, false);
    let lifted = |key: &str, n: &str, about: &str, shade: Option<(f32, f32, Color)>| {
        use lointain_ui::Edges;
        col().key(format!("lift-{key}")).gap(3.0)
            .child(el().w_full().h(64.0).radius(12.0).fill(l.surface).border(1.0, l.wash(0.10)).shade(shade).mb(20.0))
            .child(name(l, n))
            .child(small(l, about.to_string()))
    };
    let shadows = vec![
        lifted("tab", "The tab on screen", "Just off the frame.", l.shadow_tab),
        lifted("page", "The page", "A sheet on the window.", l.shadow_page),
        lifted("menu", "A menu", "Over the page.", Some(c.far)),
        lifted("bar", "The command bar", "Over everything.", l.shadow_bar),
    ];
    vec![("corners", "Corners", grid(w, corners)), ("heights", "Heights", heights), ("shadows", "Shadows", grid(w, shadows))]
}

// ---- Icons --------------------------------------------------------------------------------------

pub fn icons(s: &Docs, l: &Look, w: Width) -> Vec<Section> {
    let cards = set::ALL.iter().map(|&(n, glyph)| {
        let copied = s.copied == Some(n);
        let words = if copied { "Copied".to_string() } else { n.to_lowercase().replace('_', " ") };
        col()
            .key(format!("icon-{n}"))
            .role("button")
            .label(format!("Copy icons::{n}"))
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .h(92.0)
            .gap(10.0)
            .center()
            .radius(10.0)
            .border(1.0, l.wash(0.12))
            .hover_fill(l.wash(0.05))
            .on_press(move |_: &mut Docs, tx: &mut Tx| tx.copy_then(format!("icons::{n}"), move |s: &mut Docs, done, _| s.copied = done.is_ok().then_some(n)))
            .child(icon(glyph, 20.0).color(l.ink))
            .child(text(words).font(l.font(11.5, 450.0)).color(l.muted).truncate().max_w(130.0))
    });
    vec![("all", "Every icon", grid(w, cards.collect()))]
}
