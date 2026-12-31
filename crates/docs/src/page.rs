//! How a page is laid out: the list of components, the page itself, and its sections.

use lointain_core::config::Appearance;
use lointain_core::derive::Mode;
use lointain_core::theme::{SPACE_NAMES, SPACE_ORDER};
use lointain_ui::behaviour::{MENUS, Popup};
use lointain_ui::button::IconButton;
use lointain_ui::color_picker::{ColorPicker, Swatch};
use lointain_ui::inputs::{Segmented, Switch};
use lointain_ui::popover::Popover;
use lointain_ui::{Edges, Look, color, horizon, icons};
use rune::{Current, Cx, El, Tx, col, el, row, spacer, text};

use crate::examples::{self, Example};
use crate::pages::{self, Page};
use crate::parts::{self, Width, heading, prose};
use crate::{Docs, jump, play, source, web};

/// The board of the paths a person takes through the app (`scripts/board.py`).
const BOARD: &str = "https://lointain-board.pages.dev/";

/// Height of the top navigation bar (56px bar + 1px bottom rule).
pub(crate) const TOP_HEIGHT: f32 = 57.0;

/// Computes the document-space anchor rectangle for the Theme popover so it always opens cleanly
/// 4px below the 57px header hairline at `scroll_y`, and shifts left of `#contents` on `Full`
/// viewports so "On this page" stays visible while the popover is open.
pub(crate) fn theme_anchor_rect(button_rect: [f32; 4], scroll_y: f32, full_width: bool) -> [f32; 4] {
    let bottom = (button_rect[1] + button_rect[3]).max(TOP_HEIGHT);
    // On Full viewports (`>= 1180px`), `#contents` sits 24px from the right edge (150px wide),
    // overlapping the Theme button's right edge by ~44px. Shift the anchor left so the 260px
    // popover clears `#contents` completely.
    let x = if full_width { (button_rect[0] - 48.0).max(16.0) } else { button_rect[0] };
    [x, scroll_y.max(0.0) + bottom - button_rect[3], button_rect[2], button_rect[3]]
}

/// How wide and high the button for the colour and the modes beside it are.
const LOOKS: (f32, f32) = (134.0, 30.0);

/// The room between the page's sheet and its words.
const SHEET: f32 = 28.0;

/// The examples that are `page`'s own.
fn own(page: &Page) -> impl Iterator<Item = &'static Example> {
    let prefix = page.prefix;
    examples::ALL.iter().filter(move |e| e.name.starts_with(prefix))
}

pub fn view(s: &Docs, cx: &mut Cx<Docs>) -> El {
    let w = cx.layout_with("page", |r| Width::of(r[2])).unwrap_or(Width::Full);
    s.still.set(cx.system_reduced_motion());
    if s.wizard_w == s.wizard_guess {
        // Until they are laid out: the least there is at this width.
        s.wizard_guess.set(match w {
            Width::Phone => 256.0,
            Width::Narrow | Width::Wide => 520.0,
            Width::Full => 640.0,
        });
        s.wizard_w.set(s.wizard_guess.get());
    }
    s.system_dark.set(cx.system_dark());
    let l = &s.look();
    cx.help_look(rune::HelpLook::system(l.dark).font(l.fixed(12.0, 500.0)));
    let page = &pages::ALL[s.page];
    let gutter = if w == Width::Phone { 16.0 } else { 24.0 };
    let framed = |e: El| e.w_full().px(gutter);
    let words = article(s, l, w, page);
    // As in the browser's window: the frame takes the colour, and the page is a sheet on it.
    let words = words.fill(l.background);
    let body = if w == Width::Phone || w == Width::Narrow {
        // From one side of the window to the other.
        col().w_full().gap(20.0).pt(20.0).child(components(s, l, true).px(gutter - 10.0)).child(words.w_full().px(gutter).pt(SHEET).pb(96.0))
    } else {
        let beside = |e: El| e.pt(SHEET);
        let mut b = row().items_start().gap(56.0 - SHEET).pt(20.0).pb(48.0).child(beside(components(s, l, false)))
            .child(words.w(0.0).grow(1.0).min_w(0.0).px(SHEET).pt(SHEET).pb(64.0).radius(14.0).shade(l.shadow_page).edge(l.border_page));
        if w == Width::Full {
            b = b.child(beside(contents(s, l, w, page)));
        }
        framed(b)
    };
    let theme_rect = cx.layout("theme");
    col().key("page").overlay_target(MENUS).w_full().fill(l.sidebar).items_center().child(top(s, l, w, theme_rect, framed)).child(body)
}

fn top(s: &Docs, l: &Look, w: Width, theme_rect: Option<[f32; 4]>, framed: impl Fn(El) -> El) -> El {
    let wordmark = row()
        .key("wordmark")
        .href(format!("{}.html", pages::ALL[0].slug))
        .label("Lointain components")
        .h(44.0)
        .focusable(true)
        .press_on_return()
        .on_press(|s: &mut Docs, tx: &mut Tx| {
            if web::scroll_y() > 0.0 {
                web::scroll_top_smooth();
            } else {
                s.navigate(0, tx);
            }
        })
        .center_y()
        .child(horizon::wordmark(l, if w == Width::Phone { 14.0 } else { 18.0 }));
    let name = row().gap(10.0).center_y().child(wordmark);
    // A phone has room for one word less.
    let name = if w == Width::Phone { name } else { name.child(text("components").font(l.fixed(14.0, 400.0)).color(l.muted_foreground)) };
    let paths = row().href(BOARD).h(44.0).px(if w == Width::Phone { 6.0 } else { 12.0 }).mr(4.0).center_y().hover_group().child(text("User paths").font(l.fixed(13.0, 400.0)).color(l.muted_foreground).group_color(l.foreground));
    let bar = framed(row().h(56.0).center_y().child(name).child(spacer()).child(paths).child(looks(s, l, w, theme_rect)));
    col().key("top").role("banner").w_full().items_center().child(bar).child(el().w_full().h(1.0).fill(l.selected).a11y_hidden())
}

/// The colour of the page, and whether it is light or dark. A browser that gets only the HTML can't
/// change them: it has their room, so nothing moves when the live page comes.
fn looks(s: &Docs, l: &Look, w: Width, theme_rect: Option<[f32; 4]>) -> El {
    let both = row().key("looks").gap(8.0).center_y().shrink_by(0.0);
    if web::is_static_export() {
        return both.size(LOOKS.0, LOOKS.1).a11y_hidden();
    }
    // Private Night is always dark.
    let mode = Segmented::new(l, "scheme")
        .options([(Appearance::Light, "Light"), (Appearance::Dark, "Dark"), (Appearance::System, "System")].map(|(v, word)| (v.id(), word)))
        .icons([&icons::SUN, &icons::MOON, &icons::MONITOR])
        .current(s.scheme.id())
        .disabled(s.night)
        .pick(|s: &mut Docs, v, tx| {
            s.scheme = [Appearance::Light, Appearance::Dark].into_iter().find(|a| a.id() == v).unwrap_or(Appearance::System);
            tx.instant();
        });
    both.child(theme(s, l, w, theme_rect)).child(row().role("group").label("Mode").child(mode))
}

/// The button for the colour, and its menu: the same swatches and picker as a Space's menu in
/// the browser. Here nothing is only tried, so the picker has no Apply.
fn theme(s: &Docs, l: &Look, w: Width, theme_rect: Option<[f32; 4]>) -> El {
    let palette = &crate::theme_for(Mode::Light).spaces;
    let at = palette.iter().position(|hex| hex.eq_ignore_ascii_case(s.colour.hex()));
    let name = at.map_or("Custom", |i| SPACE_NAMES[i]);
    let name = if s.night { "Private" } else { name };
    let button = IconButton::new(l, &icons::PALETTE, format!("Theme, {name}")).secondary().open(s.theme_open);
    let button = button.press(|s: &mut Docs, _| {
        s.theme_open = !s.theme_open;
        s.theme_scroll_y = if s.theme_open { web::scroll_y() } else { 0.0 };
    }).key("theme").expanded(s.theme_open);
    if !s.theme_open {
        return button.help(format!("Theme: {name}"));
    }
    let press = |swatch: Swatch, key: &str, f: fn(&mut Docs, &str), hex: String| {
        swatch
            .press(move |s: &mut Docs, tx| {
                f(s, &hex);
                tx.instant();
            })
            .key(format!("theme-{key}"))
    };
    let swatches = SPACE_ORDER.iter().map(|&i| {
        let on = !s.night && at == Some(i);
        press(Swatch::new(l, SPACE_NAMES[i], color(&palette[i])).on(on), SPACE_NAMES[i], |s, hex| (s.night, _) = (false, s.colour.set(hex)), palette[i].clone())
    });
    let picks = s.any_colour && !s.night;
    let any = Swatch::new(l, "Any other colour", color(s.colour.hex())).any(true).on(!s.night && at.is_none()).open(picks);
    let any = press(any, "any", |s, _| (s.any_colour, s.night) = (!s.any_colour || s.night, false), String::new());
    let line = |words: &str, end: El| row().w_full().center_y().child(text(words.to_string()).font(l.fixed(12.5, 450.0)).color(l.foreground).grow(1.0)).child(end);
    let shown = if s.night { "Its own" } else if at.is_some() { name } else { s.colour.hex() };
    let shown = text(shown.to_string()).font(l.fixed(11.5, 450.0)).color(l.muted_foreground);
    let mut body = col().w(260.0).padding(14.0).gap(10.0)
        .child(line("Colour", shown))
        .child(row().role("radiogroup").label("Colour").w_full().justify_between().children(swatches.chain([any]).collect::<Vec<_>>()));
    if picks {
        body = body.child(ColorPicker::new(l, "theme-colour", "Colour", &s.colour).width(232.0).edit(|s: &mut Docs| &mut s.colour));
    }
    let private = Switch::new(l, "Private Night")
        .on(s.night)
        .press(|s: &mut Docs, tx| {
            s.night = !s.night;
            tx.instant();
        })
        .key("theme-private");
    let body = body.child(el().w_full().h(1.0).fill(l.border).a11y_hidden()).child(line("Private Night", private));
    let mut popup = Popup::under("theme");
    if let Some(r) = theme_rect {
        // Always anchor cleanly 4px below the 57px header hairline (both at scrollY == 0 and when
        // scrolled) and clear of `#contents` on Full viewports.
        popup = popup.from_rect(theme_anchor_rect(r, s.theme_scroll_y, w == Width::Full));
    }
    popup.mount(button, Popover::new(l, "Theme").body(body).view(), |s: &mut Docs, _| {
        s.theme_open = false;
        s.theme_scroll_y = 0.0;
    })
}

/// Every component, under what it is. In a line of links where there is no room for a column.
fn components(s: &Docs, l: &Look, inline: bool) -> El {
    let enter_target = if s.filter.text.trim().is_empty() { None } else { jump::first_match(&s.filter.text) };
    let link = |i: usize, p: &Page| {
        let here = i == s.page;
        let will_open = enter_target == Some(i);
        let words = text(p.title).font(l.fixed(13.5, if here || will_open { 600.0 } else { 400.0 })).color(if here || will_open { l.foreground } else { l.muted_foreground }).group_color(l.foreground);
        let mut e = row().key(format!("nav-{}", p.slug)).h(32.0).px(10.0).center_y().radius(8.0).hover_group().child(words);
        if will_open {
            e = e.child(spacer()).child(text("↵").font(l.fixed(11.5, 500.0)).color(l.muted_foreground));
            e = e.fill(l.secondary).border(1.0, l.border);
        } else if here {
            e = e.fill(l.query_tone().fill);
        } else {
            e = e.hover_fill(l.accent);
        }
        let e = if here { e.current(Current::Page) } else { e };
        // Keep a real `<a href>` for static HTML, Cmd-click, right-click and screen readers, while
        // `on_press` switches pages client-side in-app with zero reload in live WebGPU and native modes.
        e.href(format!("{}.html", p.slug)).label(p.title).focusable(true).press_on_return().on_press(move |s: &mut Docs, tx: &mut Tx| s.navigate(i, tx))
    };
    let nav = |e: El| e.key("components").role("navigation").label("Components");
    if inline {
        return nav(pages::in_menu().fold(row().w_full().scroll_x().gap(4.0), |r, (i, p)| r.child(link(i, p).shrink_by(0.0))));
    }
    let mut list = col().w(168.0).shrink_by(0.0).gap(2.0).ml(-10.0);
    // Reserve the exact 38px height (28px small Field + 10px pb) in static HTML so links do not
    // jump 40px downward when the live WebGPU runtime mounts over the static export.
    if web::is_static_export() {
        list = list.child(el().key("nav-filter-slot").h(38.0).w_full().a11y_hidden());
    } else {
        list = list.child(row().px(10.0).pb(10.0).w_full().child(jump::input(s, l)));
    }
    let mut group = "";
    let mut shown = 0usize;
    for (i, p) in pages::in_menu() {
        if !jump::matches(p, &s.filter.text) {
            continue;
        }
        shown += 1;
        if p.group != group {
            list = list.child(text(p.group).font(l.fixed(13.5, 650.0)).color(l.foreground).px(10.0).pt(if group.is_empty() { 8.0 } else { 28.0 }).pb(6.0));
            group = p.group;
        }
        list = list.child(link(i, p));
    }
    if shown == 0 {
        list = list.child(text("No matching components").font(l.fixed(13.0, 400.0)).color(l.muted_foreground).px(10.0).pt(8.0));
    }
    nav(list)
}

/// The sections of this page.
fn contents(s: &Docs, l: &Look, w: Width, page: &Page) -> El {
    let mut all = Vec::new();
    if let Some(sections) = page.sections {
        all.extend(sections(s, l, w).into_iter().map(|(id, words, _)| (id, words, false)));
    } else {
        all.extend([("usage", "Usage", false), ("examples", "Examples", false)]);
        all.extend(own(page).map(|e| (e.name, e.title(), true)));
        all.extend(page.play.map(|_| ("try", "Try it", false)));
    }
    all.push(("when", "When to use it", false));
    if page.sections.is_none() {
        all.extend((!page.item.is_empty()).then_some(("options", "Options", false)));
        all.extend((!parts_of(page).is_empty()).then_some(("parts", "Its parts", false)));
        all.extend((!page.pieces.is_empty()).then_some(("pieces", pieces_heading(page).0, false)));
    }
    let mut nav = col().key("contents").role("navigation").label("On this page").w(150.0).shrink_by(0.0)
        .child(text("On this page").font(l.fixed(13.5, 650.0)).color(l.foreground).pb(8.0));
    for (id, words, inside) in all {
        let link = row().href(format!("#{id}")).h(28.0).pl(if inside { 14.0 } else { 0.0 }).center_y().hover_group();
        let (weight, ink) = if inside { (400.0, l.muted_foreground) } else { (500.0, l.foreground) };
        nav = nav.child(link.child(text(words).font(l.fixed(13.0, weight)).color(ink).group_color(l.query_tone().ink)));
    }
    nav
}

fn pair(s: &Docs, l: &Look, w: Width, pair: &[(&str, &str); 2]) -> El {
    let mut both = if w == Width::Phone { col().gap(28.0) } else { row().gap(40.0).items_start() };
    for (name, why) in pair {
        let good = name.starts_with("do_");
        let (word, tone) = if good { ("Do", l.query_tone().ink) } else { ("Don’t", l.danger_tone().ink) };
        let side = col().key(format!("{name}-pair")).role("figure").label(word).gap(14.0)
            .child(parts::frame(l, name, vec![parts::stage(Width::Phone, (examples::named(name).draw)(l, s), 104.0)]))
            .child(col().w_full().gap(8.0).child(el().w_full().h(2.0).fill(tone).a11y_hidden())
                .child(text(word).font(l.fixed(14.0, 600.0)).color(tone))
                .child(prose(l, why, 14.5, l.foreground).w_full()));
        both = both.child(if w == Width::Phone { side.w_full() } else { side.w(0.0).grow(1.0).min_w(0.0) });
    }
    both.w_full().mt(32.0)
}

fn article(s: &Docs, l: &Look, w: Width, page: &'static Page) -> El {
    let lead = if web::is_static_export() && page.slug == "icons" {
        "One set, drawn with one line."
    } else {
        page.lead
    };
    let mut a = col().key(format!("{}-page", page.slug)).role("main")
        .child(heading(l, page.slug, page.title, 1))
        .child(prose(l, lead, 18.0, l.muted_foreground).mt(6.0).mb(24.0));
    if let Some(sections) = page.sections {
        for (id, title, body) in sections(s, l, w) {
            a = a.child(heading(l, id, title, 2)).child(body);
        }
        return when(s, l, w, page, a);
    }
    let plain = examples::named(page.plain);
    let usage = format!("{}\n\n{}", page.import, source::code(page.plain));
    let still = || parts::stage(w, (plain.draw)(l, s), 152.0);
    let code = parts::code(s, l, "usage", usage);
    // With the live one at the top, the plain one is beside the code that makes it.
    let (first, usage) = match page.live {
        Some(live) => (live(s, l, w), vec![still(), code]),
        None => (parts::frame(l, page.plain, vec![still()]), vec![code]),
    };
    a = a.child(first)
        .child(heading(l, "usage", "Usage", 2))
        .child(parts::frame(l, "usage-code", usage).mt(16.0))
        .child(heading(l, "examples", "Examples", 2));
    for (i, e) in own(page).enumerate() {
        a = a.child(col().key(format!("{}-section", e.name)).w_full()
            .child(heading(l, e.name, e.title(), 3).mt(if i == 0 { 20.0 } else { 44.0 }))
            .child(prose(l, &e.about(), 15.0, l.muted_foreground).mt(4.0).mb(16.0))
            .child(parts::example(s, l, w, e.name, e.title(), (e.draw)(l, s), source::code(e.name).to_string())));
    }
    if let Some(shown) = page.play {
        a = a.child(heading(l, "try", "Try it", 2))
            .child(prose(l, "Change it, and the code follows.", 15.5, l.muted_foreground).mt(6.0).mb(16.0))
            .child(play::view(s, l, w, shown));
    }
    a = when(s, l, w, page, a);
    if !page.item.is_empty() {
        a = a.child(heading(l, "options", "Options", 2))
            .child(prose(l, &format!("Start with `new`, add any of these, and finish with `{}`.", source::last(page.item)), 15.5, l.muted_foreground).mt(6.0))
            .child(parts::options(l, w, "options", source::options(page.item)));
    }
    let own = source::parts(parts_of(page));
    if !own.is_empty() {
        let one = |words: &str| prose(l, words, 15.5, l.muted_foreground).mt(6.0);
        a = a.child(heading(l, "parts", "Its parts", 2));
        a = if page.filled_by.is_empty() {
            let names: Vec<String> = source::fills(page.item).iter().map(|name| format!("`{name}`")).collect();
            let fills = match names.split_last() {
                Some((last, first)) => format!(" Give `view` any of {} and {last}, in your order: each knows when it shows.", first.join(", ")),
                None => String::new(),
            };
            a.child(one(&format!("Each reads the options above, so they always agree.{fills}")))
        } else {
            a.child(one(&format!("They come from a `{}`, which is told once how things stand. Each part reads it, so they always agree.", page.filled_by)))
                .child(parts::options(l, w, "parts-options", source::options(page.filled_by)))
        };
        a = a.child(parts::pieces(l, w, "parts", &own));
        let tells = source::tells(parts_of(page));
        if !tells.is_empty() {
            a = a.child(one("What it says of itself, for what a press on a part does:").mt(20.0)).child(parts::pieces(l, w, "tells", &tells));
        }
    }
    if page.pieces.is_empty() {
        return a;
    }
    let (title, words) = pieces_heading(page);
    a.child(heading(l, "pieces", title, 2))
        .child(prose(l, words, 15.5, l.muted_foreground).mt(6.0))
        .child(parts::pieces(l, w, "pieces", source::pieces(page.pieces)))
}

/// What the functions of `page` are called: a component with parts of its own has them beside it.
fn pieces_heading(page: &Page) -> (&'static str, &'static str) {
    if parts_of(page).is_empty() {
        ("Its pieces", "It is put together from these. Leave out what you do not need.")
    } else {
        ("Around it", "Functions that go with it. None of them reads its options.")
    }
}

/// The type that hands out the parts of `page`'s component, if one does.
fn parts_of(page: &Page) -> &'static str {
    match (page.filled_by, page.item) {
        ("", item) if item.is_empty() || source::parts(item).is_empty() => "",
        ("", item) => item,
        (other, _) => other,
    }
}

/// Adds when to use it, and the pairs to follow and to avoid.
fn when(s: &Docs, l: &Look, w: Width, page: &'static Page, a: El) -> El {
    let mut list = col().key("when-list").role("list").w_full().gap(8.0).mt(12.0);
    for words in page.when {
        list = list.child(row().role("listitem").w_full().gap(12.0).items_start()
            .child(el().size(5.0, 5.0).radius(2.5).fill(l.muted_foreground).mt(10.0).shrink_by(0.0))
            .child(prose(l, words, 15.5, l.foreground).w(0.0).grow(1.0).min_w(0.0)));
    }
    page.pairs.iter().fold(a.child(heading(l, "when", "When to use it", 2)).child(list), |a, p| a.child(pair(s, l, w, p)))
}
