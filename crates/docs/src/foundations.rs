//! The pages about no component: colour, type, shape and icons. Every value is read from the theme
//! or measured on what is drawn, so they say what the browser does.

use lointain_core::derive::{Colors, Mode, Shadows, hex};
use lointain_core::theme::{self, Theme};
use lointain_ui::button::Size;
use lointain_ui::wcag::{blend, wcag_contrast};
use lointain_ui::{Look, Text, color, mix_oklab, paint, icons as set, menu, notice};
use rune::{Color, Cursor, El, TextStyle, Tx, col, el, icon, row, text};

use crate::Docs;
use crate::pages::Section;
use crate::parts::Width;

fn theme_of(s: &Docs) -> &'static Theme {
    crate::theme_for(s.mode())
}

fn small(l: &Look, words: impl Into<String>) -> El {
    text(words.into()).font(l.fixed(12.5, 400.0).lh(18.0)).color(l.muted_foreground).wrap().selectable(true)
}

fn name(l: &Look, words: impl Into<String>) -> El {
    text(words.into()).font(l.fixed(14.0, 550.0)).color(l.foreground).selectable(true)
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
    col().key(key).w_full().child(body.py(14.0)).child(el().w_full().h(1.0).fill(l.secondary).a11y_hidden())
}

// ---- Horizon ------------------------------------------------------------------------------------

pub fn horizon(s: &Docs, l: &Look, w: Width) -> Vec<Section> {
    use lointain_ui::horizon::{self, PLACES};
    let part = |key: &str, shown: El, n: &str, about: &str| {
        let shown = row().w_full().h(150.0).center().radius(10.0).fill(l.muted).mb(8.0).child(shown);
        col().key(format!("part-{key}")).gap(3.0).child(shown).child(name(l, n)).child(small(l, about))
    };
    // The far landscape stays on the website and in the welcome, so here it is only its two ends.
    let blue = color(&theme_of(s).spaces[0]);
    let hill = |x: f32, y: f32, d: f32, near: f32| el().absolute(x, y).size(d, d).radius(d * 0.5).fill(mix_oklab(mix_oklab(l.sky, blue, 0.55), l.on_light, near));
    let far = el().size(150.0, 96.0).radius(8.0).clip_rounded(8.0).gradient(l.sky, l.sky_low).a11y_hidden()
        .child(hill(62.0, 40.0, 150.0, 0.0))
        .child(hill(-70.0, 52.0, 190.0, 0.22))
        .child(hill(30.0, 74.0, 260.0, 0.50));
    let parts = [
        part("ring", horizon::mark(l.foreground, 64.0), "The ring", "The earth meeting the sky. It is the app’s icon."),
        part("serif", text("Lointain").font(horizon::title(38.0)).color(l.foreground), "The serif", "Georgia, in the first title of a page and in the name."),
        part("landscape", far, "The landscape", "Land far away under a wide sky, mostly painted. This is only a sketch of one."),
    ];
    let mut shown = if w == Width::Phone { col().gap(24.0) } else { row().gap(16.0).items_start() }.w_full().mt(18.0);
    for p in parts {
        shown = shown.child(if w == Width::Phone { p.w_full() } else { p.w(0.0).grow(1.0).min_w(0.0) });
    }

    let mut places = col().w_full().mt(10.0);
    for p in &PLACES {
        let wears = [(p.ring, "ring"), (p.serif, "serif"), (p.landscape, "landscape")].into_iter().filter(|x| x.0).map(|x| x.1).collect::<Vec<_>>().join(", ");
        let wears = if wears.is_empty() { "none of it".to_string() } else { wears };
        let who = col().gap(2.0).min_w(0.0).child(name(l, p.name)).child(small(l, p.about));
        let what = col().gap(2.0).child(name(l, p.volume)).child(small(l, wears));
        let body = if w == Width::Phone { col().gap(8.0).child(who).child(what) } else { row().w_full().gap(24.0).items_start().child(who.w(0.0).grow(1.0)).child(what.w(170.0).shrink_by(0.0)) };
        places = places.child(line(l, format!("place-{}", p.name), body));
    }

    let mut lands = col().w_full().mt(10.0);
    for (land, about) in [
        ("The lake at dawn", "The website’s first picture, and Welcome’s first step."),
        ("The mountains at noon", "The calmest one: beside a colour that is being picked, and in the page a demo opens."),
        ("The coast in the evening", "Where the agent is set up."),
        ("The lake at night", "The last step, private browsing on the website, and Welcome’s only one on a dark Mac."),
        ("The meadow in the mist", "The empty tab, faded into the page. The one that is a photograph."),
    ] {
        lands = lands.child(line(l, format!("land-{land}"), col().gap(2.0).child(name(l, land)).child(small(l, about))));
    }

    let mut names = col().w_full().mt(10.0);
    for size in [28.0, 18.0, 14.0] {
        names = names.child(line(l, format!("name-{size}"), row().w_full().gap(24.0).center_y().child(horizon::wordmark(l, size)).child(el().grow(1.0)).child(small(l, format!("horizon::wordmark · {size} pt")))));
    }
    vec![("parts-of-it", "Its three parts", shown), ("places", "How loud each place is", places), ("lands", "Which landscape goes where", lands), ("name", "The name", names)]
}

// ---- Colour -------------------------------------------------------------------------------------

fn swatch(l: &Look, key: &str, title: &str, fill: Color, about: String) -> El {
    col().key(format!("colour-{key}")).gap(3.0)
        .child(el().w_full().h(64.0).radius(10.0).fill(fill).border(1.0, l.border).mb(6.0))
        .child(name(l, title))
        .child(small(l, about))
}

pub fn colour(s: &Docs, l: &Look, w: Width) -> Vec<Section> {
    let t = theme_of(s);
    let picked = lointain_core::derive::read(s.colour.hex());
    let colors = if s.night { t.colors.clone() } else { t.palette(picked).colors };
    let on = |ink: Color| format!("{:.1} on the page", wcag_contrast(blend(ink, l.background), l.background));
    let what = |name: &str| match name {
        "foreground" | "muted_foreground" | "quiet" => format!("{} {}.", Colors::about(name), on(paint(**colors.named().iter().find_map(|(n, c)| (*n == name).then_some(c)).unwrap()))),
        _ => Colors::about(name).into(),
    };
    // Private Night is always dark. Air in the light says what it is in the dark too.
    let dark = crate::theme_for(Mode::Dark).palette(picked).colors;
    let values = |here: &str, dark: &str| if s.mode() != Mode::Light || here == dark { here.to_string() } else { format!("{here}, dark {dark}") };
    let roles = colors.named().into_iter().zip(dark.named()).map(|((n, c), (_, dark))| swatch(l, n, n, paint(*c), format!("{}\n{}", values(&hex(*c), &hex(*dark)), what(n)))).collect();
    // Private browsing is not one of them: they are the same in every look.
    let spaces = crate::theme_for(Mode::Light).spaces.iter().zip(theme::SPACE_NAMES).map(|(hex, n)| swatch(l, &format!("space-{n}"), n, color(hex), hex.clone())).collect();
    vec![("roles", "What each colour is for", grid(w, roles)), ("spaces", "The Spaces’ colours", grid(w, spaces))]
}

// ---- Type ---------------------------------------------------------------------------------------

pub fn kind(_: &Docs, l: &Look, w: Width) -> Vec<Section> {
    let mut sizes = col().w_full().mt(10.0);
    for size in Text::ALL.into_iter().rev() {
        let about = match size {
            Text::Heading => "The title of a page",
            Text::Field => "What is typed in the command bar",
            Text::Title => "The title of a card, a dialog or a pane",
            Text::Body => "The title of a row, a tab, a sentence to read",
            Text::Detail => "A button, a line of a menu, what stands beside a title",
            Text::Note => "A count, keys, a note under a setting: the smallest there is",
        };
        let facts = small(l, format!("Text::{size:?} · {} pt", l.points(size)));
        let sample = text(about).font(l.font(size, 450.0)).color(l.foreground).wrap().min_w(0.0);
        let body = if w == Width::Phone { col().gap(6.0).child(sample).child(facts) } else { row().w_full().gap(24.0).center_y().child(sample.w(0.0).grow(1.0)).child(facts.w(190.0).shrink_by(0.0)) };
        sizes = sizes.child(line(l, format!("size-{size:?}"), body));
    }
    sizes = sizes.child(small(l, "These are at the Default of Settings, Look, Text size: Large is 15% more and Largest 30%, and rows grow with their words (`Look::tall`). `Look::font` takes one of the six and no number.").mt(12.0));
    let styles: [(&str, TextStyle, f32, f32, &str); 6] = [
        ("title", lointain_ui::horizon::title(28.0), 28.0, 400.0, "A page’s first title."),
        ("big", l.big(), l.points(Text::Field), 500.0, "What is typed in the command bar."),
        ("strong", l.strong(), l.points(Text::Body), 600.0, "The one that is on, or the name of a group."),
        ("body", l.body(), l.points(Text::Body), 450.0, "Everything else."),
        ("small", l.small(), l.points(Text::Note), 500.0, "What stands under or beside the main words."),
        ("label", l.label(), l.points(Text::Note), 650.0, "THE WORD OVER A GROUP."),
    ];
    let mut list = col().w_full().mt(10.0);
    for (n, style, size, weight, about) in styles {
        let facts = small(l, if n == "title" { "horizon::title · Georgia, any size".to_string() } else { format!("Look::{n} · {size} pt · {weight}") });
        let sample = text(about).font(style).color(l.foreground).wrap().min_w(0.0);
        let body = if w == Width::Phone { col().gap(6.0).child(sample).child(facts) } else { row().w_full().gap(24.0).center_y().child(sample.w(0.0).grow(1.0)).child(facts.w(190.0).shrink_by(0.0)) };
        list = list.child(line(l, format!("type-{n}"), body));
    }
    let mut weights = col().w_full().mt(10.0);
    for (weight, about) in [(400.0, "A detail"), (450.0, "Reading"), (550.0, "A button"), (600.0, "The one that is on")] {
        weights = weights.child(line(l, format!("weight-{weight}"), row().w_full().gap(24.0).center_y()
            .child(text(about).font(l.fixed(18.0, weight)).color(l.foreground).grow(1.0))
            .child(small(l, format!("{weight}")).w(60.0).shrink_by(0.0))));
    }
    vec![("sizes", "The six sizes", sizes), ("styles", "Styles", list), ("weights", "Weights", weights)]
}

// ---- Shape --------------------------------------------------------------------------------------

pub fn shape(s: &Docs, l: &Look, w: Width) -> Vec<Section> {
    let t = theme_of(s);
    let corner = |n: &str, r: f32, about: &str| {
        col().key(format!("corner-{n}")).gap(3.0)
            .child(el().w_full().h(64.0).radius(r).fill(l.muted).border(1.0, l.border).mb(6.0))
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
        let mark = el().size(6.0, h).radius(3.0).fill(l.muted_foreground).shrink_by(0.0);
        heights = heights.child(line(l, format!("height-{h}"), row().w_full().gap(18.0).center_y()
            .child(row().w(12.0).child(mark))
            .child(col().w(0.0).grow(1.0).min_w(0.0).gap(2.0).child(name(l, n)).child(small(l, about)))
            .child(small(l, format!("{h} pt")).shrink_by(0.0))));
    }
    let lifted = |key: &str, n: &str, about: &str, shade: Option<(f32, f32, Color)>| {
        use lointain_ui::Edges;
        col().key(format!("lift-{key}")).gap(3.0)
            .child(el().w_full().h(64.0).radius(12.0).fill(l.card).border(1.0, l.border).shade(shade).mb(20.0))
            .child(name(l, n))
            .child(small(l, about.to_string()))
    };
    let shades = [
        ("page", l.shadow_page), ("bar", l.shadow_bar), ("active_tab", l.shadow_tab), ("control", l.shadow_control), ("chip", l.shadow_chip),
        ("near", l.shadow_near), ("lifted", l.shadow_lifted), ("float", l.shadow_float), ("dialog", l.shadow_dialog),
    ];
    let shadows = shades.into_iter().map(|(n, shade)| lifted(n, n, Shadows::about(n), shade)).collect();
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
            .border(1.0, l.border)
            .hover_fill(l.accent)
            .on_press(move |_: &mut Docs, tx: &mut Tx| tx.copy_then(format!("icons::{n}"), move |s: &mut Docs, done, _| s.copied = done.is_ok().then_some(n)))
            .child(icon(glyph, 20.0).color(l.foreground))
            .child(text(words).font(l.fixed(11.5, 450.0)).color(l.muted_foreground).truncate().max_w(130.0))
    });
    vec![("all", "Every icon", grid(w, cards.collect()))]
}
