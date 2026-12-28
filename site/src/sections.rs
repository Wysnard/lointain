//! The rest of the page: top bar, three features in the light Air look (one command bar, fast
//! work limits, per-space colours & transparency) and the build-from-source footer. Every word
//! matches what the app does today.

use lointain_core::commands::Action;
use lointain_core::config::TRANSPARENCY;
use rune::{Cursor, El, TextStyle, col, el, row, spacer, text};

use crate::State;
use crate::look::{Bp, Look, MEASURE};
use crate::ui::{Button, button, button_sm, hairline, link, tag};

const REPO: &str = "https://github.com/Wysnard/lointain";
const RUNE: &str = "https://github.com/anomalyco/rune";

const SWATCHES: [&str; 6] = ["Blue", "Pink", "Green", "Sand", "Lilac", "Stone"];

/// The app icon's mark at `d` points: a ring with its lower half filled. The same shape as
/// `scripts/icon.swift`, whose stroke is 1.5 on a 20.16 circle.
fn horizon_mark(d: f32, ink: rune::Color) -> El {
    let r = d / 2.0;
    // A whole disc pushed up out of a half-height box, which cuts it at the horizon. A box half the
    // disc's height cannot round its own lower corners that far.
    let lower = col().size(d, r).clip_rounded(0.0).justify_end()
        .child(el().size(d, d).shrink_by(0.0).radius(r).fill(ink));
    col().size(d, d).radius(r).border(d * 1.5 / 20.16, ink).justify_end().child(lower)
}

/// Top bar: clean Air header with the app's Horizon mark, text nav, and a black pill CTA.
pub fn topbar(look: &Look, bp: Bp) -> El {
    let brand_mark = horizon_mark(16.0, look.foreground).key("brand-mark");
    let brand = row().key("brand").gap(8.0).center_y().h(44.0).href("/").label("Lointain")
        .child(brand_mark)
        .child(text("Lointain").font(look.ui_strong()).color(look.foreground));
    let nav = row().key("nav").role("navigation").label("Primary").gap(if bp.narrow() { 8.0 } else if bp.phone() { 14.0 } else { 20.0 }).center_y()
        .child(link("nav-features", "Features", "#features", look))
        .child(link("nav-build", "Build", "#download", look))
        .child(button_sm("nav-source", "GitHub", REPO, look));
    row().key("top").role("banner").w_full().flex_wrap().py(if bp.phone() { 10.0 } else { 14.0 }).gap(8.0).justify_between().center_y()
        .child(brand)
        .child(nav)
}

/// Soft grey Air showcase card with a subtle border and large soft shadow.
fn showcase_card(key: &str, child: El, look: &Look, bp: Bp) -> El {
    let pad = if bp.phone() { 14.0 } else { 20.0 };
    let r = if bp.phone() { 16.0 } else { 20.0 };
    col().key(key.to_owned()).w_full().min_w(0.0).padding(pad).radius(r)
        .fill(look.sidebar)
        .border(1.0, look.border)
        .shadow(16.0, 48.0, look.page_shadow)
        .child(child)
}

/// One feature band in Air: modest heading, tight copy, and a soft grey showcase card.
fn feature(id: &str, kicker: &str, title: &str, copy: &str, figure: El, look: &Look, bp: Bp) -> El {
    let words = col().key(format!("{id}-words")).min_w(0.0).items_start()
        .child(tag(&format!("{id}-tag"), kicker, look))
        .child(text(title.to_owned()).key(format!("{id}-h")).role("heading").level(2)
            .font(bp.h2()).color(look.foreground).wrap().selectable(true).max_w(380.0).mt(12.0))
        .child(text(copy.to_owned()).key(format!("{id}-p")).font(look.body()).color(look.muted_foreground).wrap().selectable(true).max_w(MEASURE).mt(12.0));
    let card = showcase_card(&format!("{id}-card"), figure, look, bp);
    let (words, card, body) = if bp.phone() {
        (words.w_full(), card, col().gap(22.0))
    } else {
        (words.w(0.0).grow(0.95), card.w(0.0).grow(1.05), row().gap(44.0).items_center())
    };
    col().key(id.to_owned()).w_full()
        .child(hairline(&format!("{id}-rule"), look))
        .child(body.key(format!("{id}-body")).w_full().py(if bp.phone() { 48.0 } else { 72.0 }).child(words).child(card))
}

/// Wide full-width feature band (used for 02 · Fast to break the three-identical-splits rhythm):
/// two-column header above a wide horizontal showcase stage.
fn feature_wide(id: &str, kicker: &str, title: &str, copy: &str, figure: El, look: &Look, bp: Bp) -> El {
    let left = col().key(format!("{id}-left")).min_w(0.0).items_start()
        .child(tag(&format!("{id}-tag"), kicker, look))
        .child(text(title.to_owned()).key(format!("{id}-h")).role("heading").level(2)
            .font(bp.h2()).color(look.foreground).wrap().selectable(true).max_w(420.0).mt(12.0));
    let right = col().key(format!("{id}-right")).min_w(0.0).items_start()
        .child(text(copy.to_owned()).key(format!("{id}-p")).font(look.body()).color(look.muted_foreground).wrap().selectable(true).max_w(MEASURE));
    let (left, right, head) = if bp.phone() {
        (left.w_full(), right.w_full(), col().gap(10.0))
    } else {
        (left.w(0.0).grow(0.95), right.w(0.0).grow(1.05), row().gap(44.0).items_end())
    };
    let card = showcase_card(&format!("{id}-card"), figure, look, bp);
    col().key(id.to_owned()).w_full()
        .child(hairline(&format!("{id}-rule"), look))
        .child(col().key(format!("{id}-body")).w_full().py(if bp.phone() { 48.0 } else { 72.0 }).gap(24.0)
            .child(head.key(format!("{id}-head")).w_full().child(left).child(right))
            .child(card))
}

/// The keys that open the bar, as crisp tactile Air keycap rows inside the showcase card.
fn keys(look: &Look) -> El {
    let chip = |key: &str, k: &str, what: &str| {
        row().key(key.to_owned()).w_full().px(14.0).py(12.0).gap(14.0).center_y()
            .radius(12.0).fill(look.card)
            .border(1.0, look.border)
            .shadow(1.0, 4.0, look.tab_shadow)
            .child(row().h(28.0).min_w(54.0).px(10.0).radius(7.0).fill(look.sidebar)
                .border(1.0, look.border)
                .shadow(1.0, 0.0, look.page_shadow)
                .center()
                .child(text(k.to_owned()).font(TextStyle::new(12.0, 600.0)).color(look.foreground)))
            .child(text(what.to_owned()).font(look.small()).color(look.muted_foreground).wrap().min_w(0.0).grow(1.0))
    };
    col().key("keys").role("figure").label("Command bar shortcuts").w_full().gap(10.0)
        .child(chip("key-t", "⌘ T", "New tab: the bar opens empty"))
        .child(chip("key-l", "⌘ L", "Edit the address: the bar opens on it"))
        .child(chip("key-enter", "⌘ ↵", "In the bar: open the choice in a new tab"))
}

/// The limits on the interface's work every commit is held to (`crates/app/tests/perf_gate.rs`), laid out as three crisp
/// white metric cards across the wide showcase stage (stacking cleanly on phone).
fn budgets(look: &Look, bp: Bp) -> El {
    let card = |key: &str, limit: &str, what: &str| {
        let base = col().key(key.to_owned()).padding(18.0).gap(8.0)
            .radius(14.0).fill(look.card)
            .border(1.0, look.border)
            .shadow(1.0, 4.0, look.tab_shadow)
            .child(text(limit.to_owned()).font(TextStyle::new(24.0, 500.0).lh(28.0).tracking(-0.5)).color(look.foreground))
            .child(text(what.to_owned()).font(look.small()).color(look.muted_foreground).wrap());
        if bp.phone() { base.w_full() } else { base.w(0.0).min_w(0.0).grow(1.0) }
    };
    let grid = if bp.phone() { col().gap(10.0) } else { row().gap(12.0) };
    col().key("budgets").role("figure").label("Work limits").w_full().gap(12.0)
        .child(text("Per-commit limits on the interface's work").font(TextStyle::new(12.0, 500.0)).color(look.muted_foreground).wrap().px(2.0))
        .child(grid.w_full()
            .child(card("budget-idle", "0", "Redraws and calls to Chromium while you only read"))
            .child(card("budget-switch", "1", "Command to Chromium when you switch tabs"))
            .child(card("budget-title", "1", "Redraw when a page changes its title")))
}

/// Soft miniature desktop wallpaper behind Feature 03's four glass tiles so each transparency
/// step (0%, 25%, 45%, 65%) is immediately legible while keeping the space tint true to its colour.
fn tile_wallpaper(look: &Look, key: String) -> El {
    el().key(key).w_full().h_full().fill(look.space(3).alpha(0.5)).a11y_hidden()
        .child(el().size(48.0, 48.0).radius(24.0).fill(look.space(2).alpha(0.7)).absolute(-8.0, -10.0))
        .child(el().size(42.0, 42.0).radius(21.0).fill(look.space(1).alpha(0.65)).absolute(30.0, 14.0))
        .child(el().size(34.0, 34.0).radius(17.0).fill(look.space(0).alpha(0.6)).absolute(62.0, -6.0))
}

/// Air's appearance showcase: all six space colours plus a four-step transparency spectrum
/// (always 2×2 on phones, 1×4 on tablet/desktop) while the white page sheet stays 100% solid.
fn appearance(s: &State, look: &Look, bp: Bp) -> El {
    let tint = look.frame_for(s.space_idx);

    // Six space colour swatches with 44×44 touch targets; tapping one retints both the four
    // miniature frames below and the hero demo window above.
    let swatch_hit = 44.0;
    let mut swatches = row().key("appear-swatches").role("group").label("Air space colours").w_full().flex_wrap().gap(0.0).center_y();
    for (i, name) in SWATCHES.iter().enumerate() {
        let on = i == s.space_idx;
        let dot = el().size(20.0, 20.0).radius(10.0).fill(look.space(i)).border(1.0, look.border);
        let ring = row().size(26.0, 26.0).radius(13.0).center()
            .border(1.5, if on { look.muted_foreground } else { look.border })
            .child(dot);
        swatches = swatches.child(
            row().key(format!("swatch-{i}")).role("button").label(format!("Space colour {name}"))
                .size(swatch_hit, swatch_hit).radius(swatch_hit / 2.0).center()
                .cursor(Cursor::Pointer).hover(look.accent)
                .on_press(move |s: &mut State| s.select_space(i))
                .child(ring),
        );
    }
    swatches = swatches.child(
        text("+ any #hex").key("swatch-hex").font(TextStyle::new(12.0, 400.0)).color(look.muted_foreground).ml(6.0),
    );

    let palette_card = col().key("appear-palette").w_full().padding(14.0).gap(8.0)
        .radius(14.0).fill(look.card)
        .border(1.0, look.border)
        .shadow(1.0, 4.0, look.tab_shadow)
        .child(row().w_full().center_y()
            .child(text("Six space colours").font(TextStyle::new(12.5, 500.0)).color(look.foreground))
            .child(spacer())
            .child(text(SWATCHES[s.space_idx % SWATCHES.len()]).key("swatch-active").font(TextStyle::new(12.0, 400.0)).color(look.muted_foreground)))
        .child(swatches);

    // Four miniature Air frames for None (0%), Low (25%), Medium (45%) and High (65%).
    // Arranged as two paired rows: 2×2 on phones (<760), 1×4 on tablet/desktop (>=760),
    // so no single tile ever stretches onto a trailing row.
    let make_tile = |i: usize| -> El {
        let (name, glass) = TRANSPARENCY[i];
        let on = i == s.glass_idx;
        let label = format!("{}{}", &name[..1].to_uppercase(), &name[1..]);
        let pct = format!("{}%", (glass * 100.0).round() as u32);
        let preview = el().w_full().h(46.0).radius(8.0).clip_rounded(8.0)
            .border(1.0, look.border)
            .child(tile_wallpaper(look, format!("tile-wall-{name}")).absolute(0.0, 0.0))
            .child(row().w_full().h_full().padding(4.0).gap(4.0).fill(tint.alpha(1.0 - glass))
                .child(col().w(20.0).h_full().pt(2.0).gap(3.0)
                    .child(el().w(14.0).h(3.0).radius(1.5).fill(look.selected))
                    .child(el().w_full().h(6.0).radius(2.5).fill(look.background))
                    .child(el().w(12.0).h(3.0).radius(1.5).fill(look.selected)))
                .child(el().grow(1.0).h_full().radius(5.0).fill(look.background).border(1.0, look.border)));
        col().key(format!("glass-{name}")).role("button").label(format!("Transparency {label}, {pct}"))
            .w(0.0).min_w(0.0).grow(1.0)
            .padding(6.0).gap(5.0).radius(11.0)
            .fill(look.card)
            .border(if on { 1.5 } else { 1.0 }, if on { look.muted_foreground } else { look.border })
            .shadow(1.0, 3.0, look.tab_shadow)
            .cursor(Cursor::Pointer).hover(look.accent)
            .on_press(move |s: &mut State| s.select_glass(i))
            .child(preview)
            .child(col().w_full().gap(1.0)
                .child(text(label).font(TextStyle::new(12.0, if on { 600.0 } else { 500.0 })).color(look.foreground))
                .child(text(pct).font(TextStyle::new(12.0, 400.0)).color(look.muted_foreground)))
    };

    let pair_a = row().key("appear-pair-0").gap(8.0).child(make_tile(0)).child(make_tile(1));
    let pair_b = row().key("appear-pair-1").gap(8.0).child(make_tile(2)).child(make_tile(3));
    let levels = if bp.phone() {
        col().key("appear-levels").role("group").label("Transparency levels").w_full().gap(8.0)
            .child(pair_a.w_full())
            .child(pair_b.w_full())
    } else {
        row().key("appear-levels").role("group").label("Transparency levels").w_full().gap(8.0)
            .child(pair_a.w(0.0).min_w(0.0).grow(1.0))
            .child(pair_b.w(0.0).min_w(0.0).grow(1.0))
    };

    col().key("appearance-fig").role("figure").label("Space colours and transparency").w_full().gap(12.0)
        .child(palette_card)
        .child(levels)
}

pub fn features(s: &State, look: &Look, bp: Bp) -> El {
    let commands = Action::ALL.len();
    col().key("features").role("region").label("Features").w_full()
        .child(feature("bar", "01 · One bar",
            "Everything in the browser is a ⌘T away.",
            &format!("Press ⌘T and type a few letters. The bar ranks your open tabs, your history, a search and {commands} built-in commands as you go, and Enter takes you there. Every one can have a key, and every shortcut is a line in keys.toml."),
            keys(look), look, bp))
        .child(feature_wide("fast", "02 · Fast",
            "Smooth is a test, not a hope.",
            "Changes to the browser are tested against limits on how much work the interface may do, alongside a live scroll and video audit, so pages stay smooth.",
            budgets(look, bp), look, bp))
        .child(feature("appearance", "03 · Colour & glass",
            "One light look, tinted by each space.",
            "Give each space a colour from the palette or any #hex. Pick how much of the desktop shows through the frame: none, low, medium or high. The page always stays solid.",
            appearance(s, look, bp), look, bp))
}

pub fn footer(look: &Look, bp: Bp) -> El {
    let heading = col().key("foot-text").min_w(0.0).gap(6.0)
        .child(text("Lointain is a preview for macOS and isn't out yet.").key("foot-h").font(look.ui_strong()).color(look.foreground).wrap())
        .child(text("Build it from source on Apple silicon macOS with scripts/run.sh, or follow progress on GitHub.").key("foot-build-p").font(look.small()).color(look.muted_foreground).wrap().max_w(480.0));
    let cta = button("foot-github", "Build from source", REPO, Button::Primary, look);
    let body = if bp.phone() { col().gap(20.0) } else { row().justify_between().items_center().gap(32.0) };
    let note = text("This page is a Rune app too. What you read before it loads is the same app, written out as HTML.")
        .key("foot-p").font(look.small()).color(look.muted_foreground).wrap().max_w(440.0);
    let links = row().key("foot-links").gap(20.0).center_y()
        .child(link("foot-source", "Source", REPO, look))
        .child(link("foot-rune", "Rune", RUNE, look));
    let bottom = if bp.phone() { col().gap(10.0) } else { row().justify_between().center_y().gap(24.0) };
    col().key("download").role("contentinfo").w_full()
        .child(hairline("foot-rule", look))
        .child(body.key("foot").w_full().py(if bp.phone() { 32.0 } else { 44.0 }).child(heading).child(cta))
        .child(hairline("foot-sub-rule", look))
        .child(bottom.key("foot-bottom").w_full().py(if bp.phone() { 20.0 } else { 24.0 }).child(note).child(links))
}
