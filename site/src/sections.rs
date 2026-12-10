//! The top bar, the three Air feature sections and the footer.

use lointain_core::commands::Action;
use lointain_core::config::TRANSPARENCY;
use rune::{Cursor, El, TextStyle, col, el, row, spacer, text};

use crate::State;
use crate::look::{Bp, Look, MEASURE};
use crate::ui::{button_sm, hairline, link, tag};

pub const SOURCE: &str = "https://github.com/Wysnard/lointain";

/// The palette's swatch names, matching Air's six space colours.
const SWATCHES: [&str; 6] = ["Blue", "Pink", "Green", "Sand", "Lilac", "Stone"];

/// A tiny monochrome brand mark suggesting Lointain's sidebar + page card.
fn brand_mark(look: &Look) -> El {
    row().key("brand-mark").size(20.0, 16.0).radius(4.5).fill(look.ink).padding(2.5).gap(2.0).a11y_hidden()
        .child(el().w(4.0).h_full().radius(1.5).fill(look.surface.alpha(0.35)))
        .child(el().grow(1.0).h_full().radius(2.0).fill(look.surface))
}

pub fn topbar(look: &Look, bp: Bp) -> El {
    let nav_gap = if bp.phone() { 2.0 } else { 8.0 };
    let brand_h = if bp.stack() { 44.0 } else { 36.0 };
    row().key("top").role("banner").w_full().h(68.0).center_y().justify_between().gap(8.0)
        .child(row().key("brand").href("/").h(brand_h).gap(9.0).center_y()
            .child(brand_mark(look))
            .child(text("Lointain").font(TextStyle::new(15.0, 600.0).tracking(-0.2)).color(look.ink)))
        .child(row().key("nav").role("navigation").label("Site").gap(nav_gap).center_y()
            .child(link("nav-features", "Features", "#features", look, bp))
            .child(link("nav-source", "Source", SOURCE, look, bp))
            .child(button_sm("nav-get", "Preview", "#download", look, bp)))
}

/// Soft grey showcase card with a large soft shadow, shared by all three features.
fn showcase_card(key: &str, inner: El, look: &Look, bp: Bp) -> El {
    col().key(key.to_owned()).w_full().min_w(0.0)
        .padding(if bp.phone() { 16.0 } else { 24.0 })
        .radius(if bp.phone() { 16.0 } else { 22.0 })
        .fill(look.card)
        .border(1.0, look.wash(0.05))
        .shadow(20.0, 60.0, look.soft_shadow(0.07))
        .child(inner)
}

/// One feature: a soft tag, a heading that states the point, a paragraph and a soft grey card.
fn feature(key: &str, n: &str, h: &str, p: &str, picture: El, look: &Look, bp: Bp) -> El {
    let words = col().key(format!("{key}-text")).items_start().min_w(0.0)
        .child(tag(&format!("{key}-n"), n, look))
        .child(text(h.to_owned()).key(format!("{key}-h")).role("heading").level(2)
            .font(bp.h2()).color(look.ink).wrap().selectable(true).mt(14.0))
        .child(text(p.to_owned()).key(format!("{key}-p"))
            .font(look.body()).color(look.muted).wrap().selectable(true).max_w(MEASURE).mt(12.0));
    let card = showcase_card(&format!("{key}-card"), picture, look, bp);
    let words = if bp.stack() { words.w_full() } else { words.w(0.0).grow(1.0) };
    let card = if bp.stack() { card.w_full() } else { card.w(0.0).grow(1.12) };
    let body = if bp.stack() { col().gap(24.0) } else { row().gap(52.0).center_y() };
    col().key(key).role("region").label(h.to_owned()).w_full()
        .child(hairline(&format!("{key}-rule"), look))
        .child(body.key(format!("{key}-body")).w_full().py(if bp.phone() { 44.0 } else { 68.0 })
            .child(words)
            .child(card))
}

/// The keys that open the bar, presented as tactile white rows inside the soft grey card.
fn keys(look: &Look) -> El {
    let chip = |key: &str, k: &str, what: &str| {
        row().key(key.to_owned()).w_full().px(14.0).py(12.0).gap(14.0).center_y()
            .radius(12.0).fill(look.surface)
            .shadow(1.0, 4.0, look.tab_shadow)
            .child(el().h(28.0).min_w(54.0).px(10.0).radius(7.0).fill(look.card).border(1.0, look.line).center()
                .child(text(k.to_owned()).font(TextStyle::new(12.5, 500.0)).color(look.ink)))
            .child(text(what.to_owned()).font(look.small()).color(look.muted).wrap().min_w(0.0).grow(1.0))
    };
    col().key("keys").role("figure").label("Command bar shortcuts").w_full().gap(10.0)
        .child(chip("key-t", "⌘ T", "New tab: the bar opens empty"))
        .child(chip("key-l", "⌘ L", "Edit the address: the bar opens on it"))
        .child(chip("key-enter", "⌘ ↵", "In the bar: open the choice in a new tab"))
}

/// The budgets every commit is held to (`crates/app/tests/perf_gate.rs`), as white metric rows.
fn budgets(look: &Look) -> El {
    let budget = |key: &str, limit: &str, what: &str| {
        row().key(key.to_owned()).w_full().px(14.0).py(12.0).gap(14.0).center_y()
            .radius(12.0).fill(look.surface)
            .shadow(1.0, 4.0, look.tab_shadow)
            .child(el().h(30.0).min_w(80.0).px(10.0).radius(8.0).fill(look.card).center()
                .child(text(limit.to_owned()).font(TextStyle::new(13.5, 600.0)).color(look.ink)))
            .child(text(what.to_owned()).font(look.small()).color(look.muted).wrap().min_w(0.0).grow(1.0))
    };
    col().key("budgets").role("figure").label("Frame budgets").w_full().gap(10.0)
        .child(budget("budget-idle", "0", "Redraws and calls to Chromium while you only read"))
        .child(budget("budget-poll", "< 0.5 ms", "The interface's share of a frame, on average"))
        .child(budget("budget-redraw", "< 3 ms", "Redrawing the whole interface with 200 tabs open"))
}

/// Air's appearance controls: per-space colour swatches and four transparency levels.
fn appearance(s: &State, look: &Look) -> El {
    let glass_alpha = TRANSPARENCY.get(s.glass_idx).map(|(_, g)| *g).unwrap_or(0.45);
    let glass_name = TRANSPARENCY.get(s.glass_idx).map(|(n, _)| *n).unwrap_or("medium");
    let tint = look.frame_for(s.space_idx);

    // Mini window swatch showing pastel frame translucency vs solid white page.
    let preview = row().key("appear-preview").w_full().h(92.0).radius(12.0).clip_rounded(12.0)
        .fill(look.space((s.space_idx + 2) % look.t.spaces.len()).alpha(0.32))
        .border(1.0, look.wash(0.06))
        .child(
            row().key("appear-frame").w_full().h_full().padding(8.0).gap(8.0)
                .fill(tint.alpha(1.0 - glass_alpha * 0.55))
                .child(col().key("appear-side").w(82.0).h_full().gap(6.0).pt(4.0)
                    .child(row().gap(4.0)
                        .child(el().size(6.0, 6.0).radius(3.0).fill(look.wash(0.2)))
                        .child(el().size(6.0, 6.0).radius(3.0).fill(look.wash(0.2)))
                        .child(el().size(6.0, 6.0).radius(3.0).fill(look.wash(0.2))))
                    .child(row().w_full().h(20.0).px(6.0).center_y().radius(5.0).fill(look.surface)
                        .shadow(1.0, 3.0, look.tab_shadow)
                        .child(el().size(6.0, 6.0).radius(3.0).fill(look.space(s.space_idx)))
                        .child(el().ml(5.0).grow(1.0).h(5.0).radius(2.5).fill(look.wash(0.16))))
                    .child(row().w_full().h(16.0).px(6.0).center_y()
                        .child(el().grow(1.0).h(4.5).radius(2.25).fill(look.wash(0.10)))))
                .child(col().key("appear-page").grow(1.0).min_w(0.0).h_full().padding(12.0).gap(5.0)
                    .radius(8.0).fill(look.page)
                    .shadow(1.0, 5.0, look.page_shadow)
                    .child(text("Page stays solid").font(TextStyle::new(12.5, 500.0)).color(look.ink))
                    .child(text(format!("{} · {} glass", SWATCHES[s.space_idx % SWATCHES.len()], glass_name))
                        .font(TextStyle::new(12.0, 400.0)).color(look.muted).truncate())),
        );

    // Six space colour swatches + custom #hex indicator.
    let mut swatches = row().key("appear-swatches").w_full().flex_wrap().gap(8.0).center_y();
    for (i, name) in SWATCHES.iter().enumerate() {
        let on = i == s.space_idx;
        let dot = el().size(22.0, 22.0).radius(11.0).fill(look.space(i)).border(1.0, look.wash(0.10));
        swatches = swatches.child(
            row().key(format!("swatch-{i}")).size(30.0, 30.0).radius(15.0).center()
                .cursor(Cursor::Pointer).hover(look.wash(0.06))
                .border(1.5, if on { look.ink } else { look.ink.alpha(0.0) })
                .label(format!("Space colour {name}"))
                .on_press(move |s: &mut State| s.select_space(i))
                .child(dot),
        );
    }
    swatches = swatches.child(
        row().key("swatch-hex").h(26.0).px(10.0).radius(13.0).fill(look.card).border(1.0, look.line).center()
            .child(text("#hex").font(TextStyle::new(12.0, 500.0)).color(look.muted)),
    );

    // Four transparency levels: none, low, medium, high.
    let mut levels = row().key("appear-levels").w_full().padding(3.0).gap(3.0)
        .radius(10.0).fill(look.card);
    for (i, (name, _)) in TRANSPARENCY.iter().enumerate() {
        let on = i == s.glass_idx;
        let label = capitalize(name);
        let pill = row().key(format!("glass-{name}")).w(0.0).grow(1.0).h(32.0).radius(7.5).center()
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State| s.select_glass(i))
            .child(text(label).font(TextStyle::new(12.5, if on { 500.0 } else { 400.0 }))
                .color(if on { look.ink } else { look.muted }));
        levels = levels.child(if on {
            pill.fill(look.surface).shadow(1.0, 3.0, look.tab_shadow)
        } else {
            pill.hover(look.wash(0.05))
        });
    }

    let panel = col().key("appear-panel").w_full().padding(14.0).gap(12.0)
        .radius(14.0).fill(look.surface)
        .shadow(1.0, 4.0, look.tab_shadow)
        .child(row().w_full().center_y()
            .child(text("Space colour").font(TextStyle::new(12.5, 500.0)).color(look.muted))
            .child(spacer())
            .child(text(SWATCHES[s.space_idx % SWATCHES.len()]).font(TextStyle::new(12.5, 500.0)).color(look.ink)))
        .child(swatches)
        .child(el().w_full().h(1.0).fill(look.wash(0.07)))
        .child(text("Transparency").font(TextStyle::new(12.5, 500.0)).color(look.muted))
        .child(levels);

    col().key("appearance-fig").role("figure").label("Space colour and transparency").w_full().gap(12.0)
        .child(preview)
        .child(panel)
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

pub fn features(s: &State, look: &Look, bp: Bp) -> El {
    let commands = Action::ALL.len();
    col().key("features").role("region").label("Features").w_full()
        .child(feature("bar", "01 · One bar",
            "Everything in the browser is a ⌘T away.",
            &format!("Press ⌘T and type a few letters. The bar ranks your open tabs, your history, a search and {commands} commands as you go, and Enter takes you there. Every command can have a key, and every key is a line in keys.toml."),
            keys(look), look, bp))
        .child(feature("fast", "02 · Fast",
            "Smooth is a test, not a hope.",
            "Every change to Lointain runs against limits on how much of a frame the interface may take, so scrolling and video stay smooth. A change that makes pages less smooth doesn't go in.",
            budgets(look), look, bp))
        .child(feature("appearance", "03 · Colour & glass",
            "One light look, tinted by each space.",
            "Themes are gone. Give each space its own colour from the palette or any #hex, and pick how much of the desktop shows through the window frame: none, low, medium or high. The page always stays solid.",
            appearance(s, look), look, bp))
}

pub fn footer(look: &Look, bp: Bp) -> El {
    let body = if bp.phone() { col().gap(16.0) } else { row().justify_between().items_start().gap(24.0) };
    col().key("download").role("contentinfo").w_full()
        .child(hairline("foot-rule", look))
        .child(body.key("foot").w_full().py(if bp.phone() { 36.0 } else { 48.0 })
            .child(col().key("foot-text").gap(6.0).min_w(0.0)
                .child(text("Lointain is a preview for macOS and isn't out yet.").key("foot-h").font(look.ui_strong()).color(look.ink).wrap())
                .child(text("This page is a Rune app too. What you read before it loads is the same app, written out as HTML.")
                    .key("foot-p").font(look.small()).color(look.muted).wrap().max_w(MEASURE)))
            .child(row().key("foot-links").gap(6.0)
                .child(link("foot-source", "Source", SOURCE, look, bp))
                .child(link("foot-rune", "Rune", "https://github.com/anomalyco/rune", look, bp))))
}
