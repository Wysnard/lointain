//! The top bar, the three features and the footer.

use lointain_core::commands::Action;
use rune::{El, col, el, row, text};

use crate::look::{Bp, Look, MEASURE};
use crate::ui::{hairline, link};

pub const SOURCE: &str = "https://github.com/Wysnard/lointain";

pub fn topbar(look: &Look) -> El {
    row().key("top").role("banner").w_full().h(64.0).center_y().justify_between()
        .child(row().key("brand").href("/").gap(10.0).center_y()
            .child(el().key("brand-mark").size(14.0, 14.0).radius(4.0).fill(look.accent).a11y_hidden())
            .child(text("Lointain").font(rune::TextStyle::new(17.0, 650.0).tracking(-0.2)).color(look.ink)))
        .child(row().key("nav").role("navigation").label("Site").gap(24.0).center_y()
            .child(link("nav-features", "Features", "#features", look))
            .child(link("nav-source", "Source", SOURCE, look)))
}

/// One feature: a number, a heading that states the point, a paragraph and a picture.
fn feature(key: &str, n: &str, h: &str, p: &str, picture: El, look: &Look, bp: Bp) -> El {
    let words = col().key(format!("{key}-text")).min_w(0.0)
        .child(text(n.to_owned()).key(format!("{key}-n")).font(look.label()).color(look.accent))
        .child(text(h.to_owned()).key(format!("{key}-h")).role("heading").level(2).font(bp.h2()).color(look.ink).wrap().selectable(true).mt(12.0))
        .child(text(p.to_owned()).key(format!("{key}-p")).font(look.body()).color(look.muted).wrap().selectable(true).max_w(MEASURE).mt(14.0));
    let words = if bp.stack() { words.w_full() } else { words.w(0.0).grow(1.0) };
    let picture = if bp.stack() { picture.w_full() } else { picture.w(0.0).grow(1.0) };
    let body = if bp.stack() { col().gap(28.0) } else { row().gap(56.0).center_y() };
    col().key(key).role("region").label(h.to_owned()).w_full()
        .child(hairline(&format!("{key}-rule"), look))
        .child(body.key(format!("{key}-body")).w_full().py(if bp.phone() { 48.0 } else { 72.0 }).child(words).child(picture))
}

/// The budgets every commit is held to (`crates/app/tests/perf_gate.rs`), as rows.
fn budgets(look: &Look) -> El {
    let budget = |key: &str, limit: &str, what: &str| {
        row().key(key.to_owned()).w_full().gap(12.0).center_y()
            .child(el().h(34.0).min_w(84.0).px(12.0).radius(look.t.radius.control).fill(look.surface).border(1.0, look.line).center()
                .child(text(limit.to_owned()).font(look.ui_strong()).color(look.ink)))
            .child(text(what.to_owned()).font(look.small()).color(look.muted).wrap().min_w(0.0).grow(1.0))
    };
    col().key("budgets").role("figure").gap(12.0)
        .child(budget("budget-idle", "0", "Redraws and calls to Chromium while you only read"))
        .child(budget("budget-poll", "< 0.5 ms", "The interface's share of a frame, on average"))
        .child(budget("budget-redraw", "< 3 ms", "Redrawing the whole interface with 200 tabs open"))
}

/// The keys that open the bar, as chips.
fn keys(look: &Look) -> El {
    let chip = |key: &str, k: &str, what: &str| {
        row().key(key.to_owned()).w_full().gap(12.0).center_y()
            .child(el().h(34.0).px(12.0).radius(look.t.radius.control).fill(look.surface).border(1.0, look.line).center()
                .child(text(k.to_owned()).font(look.ui_strong()).color(look.ink)))
            .child(text(what.to_owned()).font(look.small()).color(look.muted).wrap().min_w(0.0).grow(1.0))
    };
    col().key("keys").role("figure").gap(12.0)
        .child(chip("key-t", "⌘ T", "New tab: the bar opens empty"))
        .child(chip("key-l", "⌘ L", "Edit the address: the bar opens on it"))
        .child(chip("key-enter", "⌘ ↵", "In the bar: open the choice in a new tab"))
}

/// The bundled themes, each as its frame with its accent and space colours.
fn themes(look: &Look) -> El {
    let mut grid = row().key("themes").role("figure").flex_wrap().gap(10.0);
    for (i, (name, t)) in Look::bundled().into_iter().enumerate() {
        let mut dots = row().gap(5.0);
        for j in 0..4 {
            dots = dots.child(el().size(8.0, 8.0).radius(4.0).fill(t.space(j)));
        }
        grid = grid.child(col().key(format!("theme-{i}")).w(112.0).padding(12.0).gap(10.0).radius(look.t.radius.control + 3.0)
            .fill(t.frame).border(1.0, t.line)
            .child(row().gap(8.0).center_y()
                .child(el().size(12.0, 12.0).radius(3.0).fill(t.accent))
                .child(text(name).font(look.ui_strong()).color(t.ink)))
            .child(dots));
    }
    grid
}

pub fn features(look: &Look, bp: Bp) -> El {
    let commands = Action::ALL.len();
    col().key("features").role("region").label("Features").w_full()
        .child(feature("bar", "01 · ONE BAR",
            "Everything in the browser is a ⌘T away.",
            &format!("Press ⌘T and type a few letters. The bar ranks your open tabs, your history, a search and {commands} commands as you go, and Enter takes you there. Every command can have a key, and every key is a line in keys.toml."),
            keys(look), look, bp))
        .child(feature("fast", "02 · FAST",
            "Smooth is a test, not a hope.",
            "Every change to Lointain runs against limits on how much of a frame the interface may take, so scrolling and video stay smooth. A change that makes pages less smooth doesn't go in.",
            budgets(look), look, bp))
        .child(feature("files", "03 · PLAIN FILES", "Themes, mods and settings are files you can read.",
            &format!("{} themes ship with it. Your own theme is a few lines that extend Dusk, Luau mods add commands, and the window follows each file as you save it.", number(lointain_core::theme::BUNDLED.len())),
            themes(look), look, bp))
}

/// A count as a word, for the start of a sentence.
fn number(n: usize) -> &'static str {
    ["No", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine"].get(n).copied().unwrap_or("Many")
}

pub fn footer(look: &Look, bp: Bp) -> El {
    let body = if bp.phone() { col().gap(16.0) } else { row().justify_between().items_start() };
    col().key("download").role("contentinfo").w_full()
        .child(hairline("foot-rule", look))
        .child(body.key("foot").w_full().py(40.0)
            .child(col().key("foot-text").gap(6.0).min_w(0.0)
                .child(text("Lointain is a preview for macOS and isn't out yet.").key("foot-h").font(look.ui_strong()).color(look.ink).wrap())
                .child(text("This page is a Rune app too. What you read before it loads is the same app, written out as HTML.")
                    .key("foot-p").font(look.small()).color(look.muted).wrap().max_w(MEASURE)))
            .child(row().key("foot-links").gap(20.0)
                .child(link("foot-source", "Source", SOURCE, look))
                .child(link("foot-rune", "Rune", "https://github.com/anomalyco/rune", look))))
}
