//! The top bar, the three Air feature sections and the footer.

use lointain_core::commands::Action;
use lointain_core::config::TRANSPARENCY;
use rune::{Cursor, El, TextStyle, col, el, row, spacer, text};

use crate::State;
use crate::hero::wallpaper;
use crate::look::{Bp, Look, MEASURE};
use crate::ui::{Button, button, button_sm, hairline, link, tag};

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
    row().key("top").role("banner").w_full().min_h(56.0).py(6.0).flex_wrap().center_y().justify_between().gap(8.0)
        .child(row().key("brand").href("/").h(44.0).gap(9.0).center_y()
            .child(brand_mark(look))
            .child(text("Lointain").font(TextStyle::new(15.0, 600.0).tracking(-0.2)).color(look.ink)))
        .child(row().key("nav").role("navigation").label("Site").gap(nav_gap).center_y()
            .child(link("nav-features", "Features", "#features", look))
            .child(link("nav-build", "Build", "#download", look))
            .child(button_sm("nav-source", "GitHub", SOURCE, look)))
}

/// Soft grey showcase card with a large soft shadow, shared by all three features.
fn showcase_card(key: &str, inner: El, look: &Look, bp: Bp) -> El {
    col().key(key.to_owned()).w_full().min_w(0.0)
        .padding(if bp.phone() { 16.0 } else { 24.0 })
        .radius(if bp.phone() { 16.0 } else { 22.0 })
        .fill(look.card)
        .border(1.0, look.wash(0.05))
        .shadow(20.0, 60.0, look.wash(0.07))
        .child(inner)
}

/// Side-by-side feature band (used for 01 and 03): text left, soft grey card right.
fn feature(key: &str, n: &str, h: &str, p: &str, picture: El, look: &Look, bp: Bp) -> El {
    let words = col().key(format!("{key}-text")).items_start().min_w(0.0)
        .child(tag(&format!("{key}-n"), n, look))
        .child(text(h.to_owned()).key(format!("{key}-h")).role("heading").level(2)
            .font(bp.h2()).color(look.ink).wrap().selectable(true)
            .max_w(if bp.phone() { 270.0 } else if bp.stack() { MEASURE } else { 340.0 }).mt(14.0))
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

/// Full-width editorial feature band (used for 02 · Fast): header row above a 3-column metrics
/// stage, breaking the visual cadence between 01 and 03.
fn feature_wide(key: &str, n: &str, h: &str, p: &str, picture: El, look: &Look, bp: Bp) -> El {
    let head_left = col().key(format!("{key}-head-l")).items_start().min_w(0.0)
        .child(tag(&format!("{key}-n"), n, look))
        .child(text(h.to_owned()).key(format!("{key}-h")).role("heading").level(2)
            .font(bp.h2()).color(look.ink).wrap().selectable(true).mt(14.0));
    let head_right = col().key(format!("{key}-head-r")).items_start().min_w(0.0)
        .child(text(p.to_owned()).key(format!("{key}-p"))
            .font(look.body()).color(look.muted).wrap().selectable(true).max_w(MEASURE));
    let header = if bp.stack() {
        col().gap(12.0).child(head_left.w_full()).child(head_right.w_full())
    } else {
        row().gap(52.0).items_end().child(head_left.w(0.0).grow(1.0)).child(head_right.w(0.0).grow(1.12))
    };
    col().key(key).role("region").label(h.to_owned()).w_full()
        .child(hairline(&format!("{key}-rule"), look))
        .child(col().key(format!("{key}-body")).w_full().py(if bp.phone() { 44.0 } else { 68.0 }).gap(24.0)
            .child(header.key(format!("{key}-text")).w_full())
            .child(showcase_card(&format!("{key}-card"), picture, look, bp)))
}

/// The keys that open the bar, presented as tactile white rows inside the soft grey card.
fn keys(look: &Look) -> El {
    let chip = |key: &str, k: &str, what: &str| {
        row().key(key.to_owned()).w_full().px(14.0).py(12.0).gap(14.0).center_y()
            .radius(12.0).fill(look.surface)
            .border(1.0, look.wash(0.05))
            .shadow(1.0, 4.0, look.tab_shadow)
            .child(el().h(30.0).min_w(58.0).px(10.0).radius(7.0).fill(look.card)
                .border(1.0, look.wash(0.11)).shadow(1.0, 2.0, look.tab_shadow).center()
                .child(text(k.to_owned()).font(TextStyle::new(12.5, 500.0)).color(look.ink)))
            .child(text(what.to_owned()).font(look.small()).color(look.muted).wrap().min_w(0.0).grow(1.0))
    };
    col().key("keys").role("figure").label("Command bar shortcuts").w_full().gap(10.0)
        .child(chip("key-t", "⌘ T", "New tab: the bar opens empty"))
        .child(chip("key-l", "⌘ L", "Edit the address: the bar opens on it"))
        .child(chip("key-enter", "⌘ ↵", "In the bar: open the choice in a new tab"))
}

/// The budgets every commit is held to (`crates/app/tests/perf_gate.rs`), laid out as three crisp
/// white metric cards across the wide showcase stage (stacking cleanly on phone).
fn budgets(look: &Look, bp: Bp) -> El {
    let card = |key: &str, limit: &str, what: &str| {
        let base = col().key(key.to_owned()).padding(18.0).gap(8.0)
            .radius(14.0).fill(look.surface)
            .border(1.0, look.wash(0.05))
            .shadow(1.0, 4.0, look.tab_shadow)
            .child(text(limit.to_owned()).font(TextStyle::new(24.0, 500.0).lh(28.0).tracking(-0.5)).color(look.ink))
            .child(text(what.to_owned()).font(look.small()).color(look.muted).wrap());
        if bp.phone() { base.w_full() } else { base.w(0.0).min_w(0.0).grow(1.0) }
    };
    let grid = if bp.phone() { col().gap(10.0) } else { row().gap(12.0) };
    col().key("budgets").role("figure").label("Frame budgets").w_full().gap(12.0)
        .child(text("Per-commit limits · 16.6 ms frame at 60 fps").font(TextStyle::new(12.0, 500.0)).color(look.muted).wrap().px(2.0))
        .child(grid.w_full()
            .child(card("budget-idle", "0", "Redraws and calls to Chromium while you only read"))
            .child(card("budget-poll", "< 0.5 ms", "The interface's share of a frame, on average"))
            .child(card("budget-redraw", "< 3 ms", "Redrawing the whole interface with 200 tabs open")))
}

/// Air's appearance showcase: all six space colours plus a four-step transparency spectrum
/// sharing the exact same Air desktop wallpaper as the hero demo window so None/Low/Medium/High
/// glass reads identically in both places while the white page sheet stays 100% solid.
fn appearance(s: &State, look: &Look, bp: Bp) -> El {
    let tint = look.frame_for(s.space_idx);

    // Six space colour swatches with 36px/44px touch targets; tapping one retints both the four
    // miniature frames below and the hero demo window above.
    let swatch_hit = if bp.phone() { 40.0 } else { 32.0 };
    let mut swatches = row().key("appear-swatches").role("group").label("Air space colours").w_full().flex_wrap().gap(2.0).center_y();
    for (i, name) in SWATCHES.iter().enumerate() {
        let on = i == s.space_idx;
        let dot = el().size(20.0, 20.0).radius(10.0).fill(look.space(i)).border(1.0, look.wash(0.14));
        let ring = row().size(26.0, 26.0).radius(13.0).center()
            .border(1.5, if on { look.ink.alpha(0.75) } else { look.ink.alpha(0.0) })
            .child(dot);
        swatches = swatches.child(
            row().key(format!("swatch-{i}")).role("button").label(format!("Space colour {name}"))
                .size(swatch_hit, swatch_hit).radius(swatch_hit / 2.0).center()
                .cursor(Cursor::Pointer).hover(look.wash(0.05))
                .on_press(move |s: &mut State| s.select_space(i))
                .child(ring),
        );
    }
    swatches = swatches.child(
        text("+ any #hex").key("swatch-hex").font(TextStyle::new(12.0, 400.0)).color(look.muted).ml(6.0),
    );

    let palette_card = col().key("appear-palette").w_full().padding(14.0).gap(8.0)
        .radius(14.0).fill(look.surface)
        .border(1.0, look.wash(0.05))
        .shadow(1.0, 4.0, look.tab_shadow)
        .child(row().w_full().center_y()
            .child(text("Six space colours").font(TextStyle::new(12.5, 500.0)).color(look.ink))
            .child(spacer())
            .child(text(SWATCHES[s.space_idx % SWATCHES.len()]).font(TextStyle::new(12.0, 400.0)).color(look.muted)))
        .child(swatches);

    // Four transparency levels over the shared Air pastel wallpaper: 0% hides the wallpaper
    // completely under the solid space frame; 25%, 45% and 65% let more wallpaper shine through.
    let mut levels = row().key("appear-levels").role("group").label("Transparency levels").w_full().flex_wrap().gap(8.0);
    let tile_min_w = if bp.phone() { 96.0 } else { 0.0 };
    for (i, (name, alpha)) in TRANSPARENCY.iter().enumerate() {
        let on = i == s.glass_idx;
        let label = capitalize(name);
        let pct = format!("{}%", (alpha * 100.0).round() as u32);
        let preview_box = el().w_full().h(64.0).radius(8.0).clip_rounded(8.0)
            .child(wallpaper(look, &format!("tile-wall-{name}"), true).absolute(0.0, 0.0))
            .child(
                row().w_full().h_full().padding(6.0).gap(5.0)
                    .fill(tint.alpha(1.0 - alpha))
                    .child(col().w(20.0).h_full().gap(4.0).pt(2.0)
                        .child(el().w(14.0).h(4.0).radius(2.0).fill(look.wash(0.24)))
                        .child(el().w_full().h(12.0).radius(3.5).fill(look.surface))
                        .child(el().w(14.0).h(4.0).radius(2.0).fill(look.wash(0.16))))
                    .child(el().grow(1.0).min_w(0.0).h_full().radius(4.5).fill(look.page)
                        .shadow(1.0, 3.0, look.page_shadow)),
            );
        let tile = col().key(format!("glass-{name}")).role("button").label(format!("Transparency {label}"))
            .w(0.0).min_w(tile_min_w).grow(1.0).padding(6.0).gap(6.0)
            .radius(12.0).fill(look.surface)
            .cursor(Cursor::Pointer)
            .border(if on { 1.5 } else { 1.0 }, if on { look.ink.alpha(0.55) } else { look.wash(0.06) })
            .shadow(1.0, 4.0, look.tab_shadow)
            .on_press(move |s: &mut State| s.select_glass(i))
            .child(preview_box)
            .child(col().w_full().gap(1.0)
                .child(text(label).font(TextStyle::new(12.0, if on { 600.0 } else { 500.0 })).color(look.ink))
                .child(text(pct).font(TextStyle::new(12.0, 400.0)).color(look.muted)));
        levels = levels.child(tile);
    }

    col().key("appearance-fig").role("figure").label("Space colour and transparency").w_full().gap(10.0)
        .child(palette_card)
        .child(levels)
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
        .child(feature_wide("fast", "02 · Fast",
            "Smooth is a test, not a hope.",
            "Every change to Lointain runs against limits on how much of a frame the interface may take, so scrolling and video stay smooth. A change that makes pages less smooth doesn't go in.",
            budgets(look, bp), look, bp))
        .child(feature("appearance", "03 · Colour & glass",
            "One light look, tinted by each space.",
            "Give each space a colour from the palette or any #hex. Pick how much of the desktop shows through the frame: none, low, medium or high. The page always stays solid.",
            appearance(s, look, bp), look, bp))
}

pub fn footer(look: &Look, bp: Bp) -> El {
    let body = if bp.phone() { col().gap(20.0) } else { row().justify_between().items_center().gap(32.0) };
    let bottom = if bp.phone() { col().gap(8.0) } else { row().justify_between().center_y().gap(16.0) };
    col().key("download").role("contentinfo").w_full()
        .child(hairline("foot-rule", look))
        .child(body.key("foot").w_full().pt(if bp.phone() { 36.0 } else { 52.0 }).pb(24.0)
            .child(col().key("foot-text").gap(6.0).min_w(0.0)
                .child(text("Lointain is a preview for macOS and isn't out yet.").key("foot-h").font(look.ui_strong()).color(look.ink).wrap())
                .child(text("Build it from source on Apple silicon macOS with scripts/run.sh, or follow progress on GitHub.")
                    .key("foot-build-p").font(look.small()).color(look.muted).wrap().max_w(MEASURE)))
            .child(button("foot-github", "Build from source", SOURCE, Button::Primary, look)))
        .child(hairline("foot-sub-rule", look))
        .child(bottom.key("foot-bottom").w_full().py(20.0)
            .child(text("This page is a Rune app too. What you read before it loads is the same app, written out as HTML.")
                .key("foot-p").font(look.small()).color(look.muted).wrap().max_w(MEASURE))
            .child(row().key("foot-links").gap(6.0)
                .child(link("foot-source", "Source", SOURCE, look))
                .child(link("foot-rune", "Rune", "https://github.com/anomalyco/rune", look))))
}
