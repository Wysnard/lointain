use crate::look::Text;
use lointain_ui::dropdown::{Choice, Dropdown};
use lointain_ui::button::Button;
use lointain_ui::wizard::{self, Fit, Wizard};

use super::*;
use crate::look::Edges;
use lointain_ui::horizon;

/// A step's title: the horizon's serif. It is narrower than Inter, so a little larger, up to where
/// "Welcome to Lointain" still fits its column in one line.
fn title(l: &Look, fit: Fit, words: &str) -> El {
    let size = (fit.title_size() * 1.1).round().min(48.0);
    wizard::title(l, fit, words).font(horizon::title(size).lh(size * 1.09))
}

// ---- View ---------------------------------------------------------------------------------------

pub fn view(s: &State, l: &Look, win_w: f32, win_h: f32, reduced_transparency: bool, reduced_motion: bool) -> El {
    s.welcome.reduced_motion.store(reduced_motion, Ordering::Relaxed);
    // Both steps hold a lot.
    let fit = Fit::new(win_w, win_h, true);
    let raw_glass = s.glass();
    let glass = if reduced_transparency { 0.0 } else { raw_glass.clamp(0.0, 1.0) };
    let glassy = glass > 0.0 && rune::tooling::headless_run().is_none();

    let body = match s.welcome.step {
        Step::Welcome => step_welcome(s, l, fit),
        Step::MakeItYours => step_make_it_yours(s, l, fit),
    };
    let next = if s.welcome.step == Step::MakeItYours { "Start browsing" } else { "Continue" };
    let wizard = Wizard::new(l, "welcome", fit, Step::ALL.map(Step::label), step_at(s))
        .body(body)
        .picture(if fit.single { vec![] } else { preview_layers(s, l, fit, reduced_motion) })
        .next(next)
        .waits(s.welcome.step == Step::MakeItYours && asks_which_agent(s))
        .skip("Skip setup")
        .name(if win_w >= 900.0 { horizon::wordmark(l, 15.0) } else { horizon::mark(l.foreground, 14.0) })
        .buttons_in(&buttons(l))
        .behind(glassy.then(|| {
            let tint_alpha = (1.0 - glass * 0.95).clamp(0.55, 1.0);
            let tint = mix_oklab(around(l), l.wash, (glass * 0.35).min(0.25));
            el().w_full().h_full().fill(tint.alpha(tint_alpha)).absolute(0.0, 0.0).inert()
        }))
        .window(true)
        .on_move(go);
    // Air Refined shell background: crisp neutral `#F3F3F2` in headless & default Grey,
    // native macOS Liquid Glass + subtle frame tint when running live.
    if glassy { wizard.system_material(rune::SystemMaterial::Glass) } else { wizard.fill(around(l)) }
}

// ---- Its colours --------------------------------------------------------------------------------

/// The look of its buttons. In the light they are a grey Space's, whichever colour is picked here.
fn buttons(l: &Look) -> Look {
    thread_local!(static AIR: Look = Look::new(&lointain_core::theme::Theme::default_theme(), lointain_core::theme::DEFAULT_SPACE_COLOR));
    if l.deep { l.clone() } else { AIR.with(Look::clone) }
}

/// The window around the card: a grey Space's in the light, whichever colour is picked.
fn around(l: &Look) -> Color {
    buttons(l).sidebar
}

/// The line that is picked, on the page.
fn picked(l: &Look) -> Color {
    l.selected
}

// ---- Step 1: Welcome (interactive Command / Sidebar / Split demos) ------------------------------

fn step_welcome(s: &State, l: &Look, fit: Fit) -> El {
    let logo_sz = fit.pick(76.0, 46.0, 40.0);
    let bar_hint = {
        let h = s.keymap().hint("bar.open");
        if h.is_empty() { "⌘T".to_string() } else { h }
    };
    let bar_kbd = format_kbd_spaced(&bar_hint);

    let logo = el()
        .key("welcome-logo")
        .child(horizon::mark(l.foreground, (logo_sz * 0.68).round()));

    // With the agent's card, a short window has no room for the pictures' extras.
    let agent = s.config().agents.ask;
    let heading = title(l, fit, "Welcome to Lointain").key("welcome-title");

    let subtitle = wizard::lead(l, fit, "Explore the browser before you set it up. Choose a feature to see it in action.");

    let choice_py = fit.pick(13.0, 10.0, 8.0);
    let choice_font = l.font(if fit.narrow { Text::Body } else { Text::Title }, 520.0);

    let mut choices = col().key("welcome-demo-choices").role("radiogroup").label("Feature demonstrations").w_full().gap(2.0);
    for demo in DemoView::ALL.into_iter().take(demos(s)) {
        let active = s.welcome.demo == demo;
        let glyph = match demo {
            DemoView::Command => &icons::SEARCH,
            DemoView::Sidebar => &icons::SIDEBAR_LEFT,
            DemoView::Split => &icons::SPLIT,
            DemoView::Agent => &icons::SPARK,
        };
        let mut btn = row()
            .key(format!("welcome-demo-{}", demo.id()))
            .w_full()
            .px(14.0)
            .py(choice_py)
            .gap(13.0)
            .center_y()
            .radius(9.0)
            .fill(if active { picked(l) } else { Color::TRANSPARENT })
            .hover_fill(if active { picked(l) } else { l.accent })
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(active)
            .focusable(true)
            .focus_selected(active)
            .label(demo.title())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| select_demo(s, demo, tx))
            .child(match demo {
                // Its mark says which agent this is about: the words do not name it.
                DemoView::Agent if s.welcome.agent_chosen => crate::icons::agent_el(l, crate::agent_task::agent(s).name(), 20.0),
                _ => icon(glyph, 20.0).color(l.foreground),
            })
            .child(text(demo.title()).font(choice_font).color(l.foreground).grow(1.0).min_w(0.0).truncate());

        if demo == DemoView::Agent {
            btn = btn.child(key_chip(l, "⌥↵"));
            // Its whole statement is always on screen, in the body's ink: reading it and going
            // on is what accepts it, so none of it waits for a click or sits in small grey.
            let card = col()
                .key("welcome-agent-card")
                .w_full()
                .radius(9.0)
                .fill(if active { picked(l) } else { Color::TRANSPARENT })
                .border(1.0, l.border)
                .child(btn.fill(Color::TRANSPARENT).hover_fill(Color::TRANSPARENT))
                .child(
                    el().w_full().pl(47.0).pr(14.0).pb(if fit.short { 8.0 } else { 12.0 }).child(
                        text(AGENT_STATEMENT)
                            .key("welcome-agent-statement")
                            .font(l.font(Text::Detail, 440.0).lh(l.tall(19.0)))
                            .color(l.foreground)
                            .wrap()
                            .w_full(),
                    ),
                );
            choices = choices.child(el().w_full().pt(if fit.short { 4.0 } else { 8.0 }).child(card));
            continue;
        }

        if demo == DemoView::Command {
            btn = btn.child(key_chip(l, &bar_kbd));
        }
        choices = choices.child(btn);
    }

    let tip = row()
        .key("welcome-tip")
        .w_full()
        // Under the agent's card it starts where the card's words do.
        .pl(if s.welcome.demo == DemoView::Agent { 47.0 } else { 14.0 })
        .pt(if fit.tiny { 8.0 } else { 14.0 })
        .child(
            text(s.welcome.demo.tip(&bar_hint))
                .font(l.font(Text::Detail, 420.0).lh(l.tall(19.0)))
                .color(l.muted_foreground)
                .wrap()
                .w_full(),
        );

    let mut content = col().w_full();
    if !(agent && fit.short) {
        content = content.child(el().pb(if fit.short { 9.0 } else if agent { 14.0 } else { 21.0 }).child(logo));
    }
    content = content.child(heading);
    if !(agent && fit.tiny) {
        content = content.child(
            el().w_full()
                .pt(if fit.short { 8.0 } else if agent { 10.0 } else { 13.0 })
                .pb(if fit.tiny {
                    10.0
                } else if fit.short {
                    10.0
                } else if agent {
                    16.0
                } else {
                    29.0
                })
                .child(subtitle),
        );
    } else {
        content = content.child(el().h(6.0));
    }
    content.child(choices).child(tip)
}

/// A key beside a demonstration's name.
fn key_chip(l: &Look, keys: &str) -> El {
    row()
        .px(7.0)
        .py(3.0)
        .center_y()
        .radius(5.0)
        .fill(l.card)
        .border(1.0, l.border)
        .child(text(keys.to_string()).font(l.font(Text::Detail, 450.0)).color(l.foreground))
}

fn format_kbd_spaced(hint: &str) -> String {
    if hint == "⌘T" {
        "⌘ T".into()
    } else {
        hint.to_string()
    }
}

// ---- Step 2: Make it yours (real search, 7 swatches, agent, passwords, import, default) ---------

fn step_make_it_yours(s: &State, l: &Look, fit: Fit) -> El {
    let row_py = fit.pick(10.0, 9.0, 7.0);
    let label_font = l.font(if fit.narrow { Text::Body } else { Text::Title }, 560.0);

    let heading = title(l, fit, "Make it yours");

    let subtitle = wizard::lead(l, fit, "Choose what Lointain starts with. You can change your mind later.");

    // 1. Real Search Engine selector
    let cur_engine = s.config().search.name.clone();
    let ink = l.foreground;
    let engines = SEARCH_PRESETS.iter().map(|p| {
        Choice::new(p.name.to_ascii_lowercase(), p.name).mark(move || match icons::site_pixels(p.name) {
            Some(px) => icons::brand_el(px, 16.0, 4.0),
            None => icon(&icons::SEARCH, 15.0).color(ink),
        })
    });
    let current = SEARCH_PRESETS.iter().find(|p| p.name.eq_ignore_ascii_case(&cur_engine)).map_or(String::new(), |p| p.name.to_ascii_lowercase());
    let search_trigger = Dropdown::new(l, "welcome-search", "Search engine")
        .options(engines)
        .current(current)
        .placeholder(cur_engine)
        .open(&s.open_menu)
        .pick(|s: &mut State| &mut s.open_menu, |s: &mut State, name, _| {
            if let Some(p) = SEARCH_PRESETS.iter().find(|p| p.name.eq_ignore_ascii_case(name)) {
                crate::settings::select_search_preset(s, p.name, p.url);
            }
        });

    let search_row = col()
        .w_full()
        .child(el().w_full().h(1.0).fill(l.border))
        .child(
            row()
                .w_full()
                .py(row_py)
                .gap(8.0)
                .center_y()
                .child(text("Search engine").font(label_font).color(l.foreground))
                .child(spacer())
                .child(search_trigger),
        );

    // 2. Personal Space colour (7 swatches in SWATCH_ORDER: Grey neutral default first)
    let target_space = personal_space_id(s);
    let (mut cur_colour_name, own_hex, _) = personal_space_colour_info(s);
    // An import may have given it the name of the first Space there.
    let space_name = s.b.space(target_space).map_or("Personal", |sp| sp.name.as_str());
    let sp_hue = s.b.space(target_space).map(|sp| sp.hue).unwrap_or(DEFAULT_SPACE_HUE);
    let sp_has_own = s.b.space(target_space).is_some_and(|sp| sp.color.is_some());

    // A colour that came along is a choice of its own, not a code.
    if sp_has_own && let Some(kind) = s.welcome.last_imported {
        cur_colour_name = format!("From {}", kind.short());
    }

    let dot_sz = if fit.narrow { 19.0 } else { 22.0 };
    let ring_pad = 3.0;
    let ring_sz = dot_sz + ring_pad * 2.0 + 3.2;
    let sw_gap = if fit.narrow { 1.0 } else { 3.0 };

    let mut swatches = row()
        .key("welcome-swatches")
        .role("radiogroup")
        .label(format!("{space_name} Space colour"))
        .gap(sw_gap)
        .center_y();
    for &i in &SWATCH_ORDER {
        let name = SWATCHES[i];
        let hex = s.theme.space_color(i);
        let c = color(hex);
        let selected = !sp_has_own && sp_hue % s.theme.spaces.len() == i;
        let ring_color = if selected { l.foreground } else { Color::TRANSPARENT };
        swatches = swatches.child(
            row()
                .key(format!("welcome-swatch-{i}"))
                .size(ring_sz, ring_sz)
                .center()
                .radius(ring_sz * 0.5)
                .border(1.6, ring_color)
                .cursor(Cursor::Pointer)
                .role("radio")
                .checked(selected)
                .focusable(true)
                .focus_selected(selected)
                .label(name)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    let prev_wash = sidebar_wash_target(s);
                    crate::settings::set_space_colour_for(s, target_space, SpaceColor::Palette(i), name);
                    let next_wash = sidebar_wash_target(s);
                    s.welcome.trigger_wash(prev_wash, next_wash);
                    tx.animated();
                })
                .child(el().size(dot_sz, dot_sz).radius(dot_sz * 0.5).fill(c)),
        );
    }

    if sp_has_own {
        swatches = swatches.child(
            row()
                .key("welcome-swatch-own")
                .size(ring_sz, ring_sz)
                .center()
                .radius(ring_sz * 0.5)
                .border(1.6, l.foreground)
                .role("radio")
                .checked(true)
                .label(cur_colour_name.clone())
                .child(el().size(dot_sz, dot_sz).radius(dot_sz * 0.5).fill(color(&own_hex))),
        );
    }

    let space_row = col()
        .w_full()
        .child(el().w_full().h(1.0).fill(l.border))
        .child(
            row()
                .w_full()
                .py(row_py)
                .gap(8.0)
                .center_y()
                .child(
                    col()
                        .gap(4.0)
                        .child(text(format!("{space_name} Space")).font(label_font).color(l.foreground))
                        .child(text(cur_colour_name).key("welcome-colour-name").font(l.font(Text::Detail, 420.0)).color(l.muted_foreground)),
                )
                .child(spacer())
                .child(swatches),
        );

    // 5. Optional real Bookmarks and history import
    let source = s.welcome.selected_source;
    let source_det = s.welcome.detected(source);
    let source_state = s.welcome.import_state.get(&source).cloned().unwrap_or(ImportState::Idle);
    let (note_text, note_color) = import_note_for(source, source_det, &source_state, s.welcome.scanned_browsers, l);

    let mut ordered_browsers = IMPORT_BROWSER_ORDER.to_vec();
    if s.welcome.scanned_browsers {
        ordered_browsers.sort_by_key(|&kind| !s.welcome.detected(kind).is_none_or(|d| d.installed));
    }
    let browsers = ordered_browsers.into_iter().map(|kind| {
        let missing = s.welcome.scanned_browsers && !s.welcome.detected(kind).is_none_or(|d| d.installed);
        Choice::new(kind.id(), kind.short())
            .note(if missing { "Not found" } else { "" })
            .mark(move || icons::brand_el(icons::browser_pixels(kind), 16.0, 4.0).opacity(if missing { 0.5 } else { 1.0 }))
    });
    let source_trigger = Dropdown::new(l, "welcome-browser", "Move in from")
        .options(browsers)
        .current(source.id())
        .menu_min_w(248.0)
        .open(&s.open_menu)
        .pick(|s: &mut State| &mut s.open_menu, |s: &mut State, id, _| {
            if let Some(&kind) = IMPORT_BROWSER_ORDER.iter().find(|k| k.id() == id) {
                s.welcome.selected_source = kind;
                s.welcome.source_picked_by_user = true;
            }
        });

    let is_running = matches!(source_state, ImportState::Running);
    let is_done = matches!(source_state, ImportState::Done { .. });
    let has_unread = matches!(&source_state, ImportState::Done { unread, .. } if !unread.is_empty());
    // Until something else changes, what came can go again.
    let can_undo = is_done && s.welcome.last_imported == Some(source) && migrate::can_take_back(s);
    let can_import = !is_running && (!is_done || has_unread || can_undo);
    // macOS keeps Safari's files to itself: the way in is System Settings, and a file the second best.
    let needs_access = !is_done && source_det.is_some_and(|d| d.needs_permission);
    let import_label = if is_running {
        "Moving in…"
    } else if can_undo {
        "Undo"
    } else if has_unread {
        "Try again"
    } else if is_done {
        "Moved in"
    } else if needs_access {
        "Choose file…"
    } else {
        "Move in"
    };
    let import = Button::new(l, import_label).disabled(!can_import);
    let import_btn = if is_done && !has_unread && !can_undo { import.icon(&icons::CHECK) } else { import }
        .press(move |s: &mut State, tx: &mut rune::Tx| {
            s.open_menu.close();
            if can_undo && migrate::can_take_back(s) {
                s.undo_move();
                s.welcome.import_state.remove(&source);
                s.welcome.last_imported = None;
            } else {
                start_import(s, source);
            }
            tx.animated();
        })
        .label(if can_undo { format!("Undo moving in from {}", source.name()) } else if needs_access { "Choose a bookmarks file".to_string() } else { format!("Move in from {}", source.name()) })
        .key("welcome-import-btn");

    let note = text(note_text).key("welcome-import-note").font(l.font(Text::Detail, 420.0)).color(note_color).wrap().w_full();
    let allow = needs_access.then(|| {
        Button::new(l, "Allow…")
            .press(|s: &mut State, tx: &mut rune::Tx| {
                if let Err(e) = crate::move_in::open_full_disk_access() {
                    s.welcome.import_state.insert(BrowserKind::Safari, ImportState::Failed(e));
                }
                tx.animated();
            })
            .label("Allow Full Disk Access in System Settings")
            .key("welcome-import-allow")
    });
    let import_controls = row().gap(8.0).center_y().flex_wrap().child(source_trigger).children(allow).child(import_btn);
    // What comes is a long line, so it has the whole width under the controls.
    let title = text("Move in from").font(label_font).color(l.foreground);
    let rows = if fit.narrow || l.t.font.scale > 1.0 {
        col().w_full().gap(10.0).child(col().w_full().min_w(0.0).gap(4.0).child(title).child(note)).child(import_controls)
    } else {
        col().w_full().gap(4.0).child(row().w_full().gap(8.0).center_y().child(title).child(spacer()).child(import_controls)).child(note)
    };
    let import_row = col().w_full().child(el().w_full().h(1.0).fill(l.border)).child(rows.py(row_py));

    col()
        .key("welcome-yours")
        .w_full()
        .children(wizard::intro(fit, heading, subtitle))
        // First: it may name the first Space and give it its colour.
        .child(import_row)
        .child(search_row)
        .child(space_row)
        .children(s.config().agents.ask.then(|| agent_row(s, l, fit, row_py)))
        .child(password_row(s, l, fit, row_py))
        .child(default_row(s, l, fit, row_py))
}

/// A choice of the page: its name, a line of what is known of it, and its controls.
fn choice_row(l: &Look, fit: Fit, py: f32, name: &'static str, note: El, controls: El) -> El {
    col().w_full().child(el().w_full().h(1.0).fill(l.border)).child(
        row()
            .w_full()
            .py(py)
            .gap(8.0)
            .center_y()
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(text(name).font(l.font(if fit.narrow { Text::Body } else { Text::Title }, 560.0)).color(l.foreground))
                    .child(note),
            )
            .child(controls.shrink_by(0.0)),
    )
}

fn import_note_for(
    source: BrowserKind,
    det: Option<&DetectedBrowser>,
    state: &ImportState,
    scanned: bool,
    l: &Look,
) -> (String, Color) {
    match state {
        ImportState::Running => (format!("Moving in from {}…", source.short()), l.foreground),
        ImportState::Done { summary, unread, .. } if !unread.is_empty() => {
            let prefix = format_import_counts(summary);
            (format!("{prefix} The {} could not be read.", unread.join(" and ")), l.danger_tone().ink)
        }
        ImportState::Done { summary, bookmarks_only, .. } => {
            let text = if *bookmarks_only {
                format!("{} bookmarks came from the file", summary.bookmarks_added)
            } else {
                format_import_counts(summary)
            };
            (text, l.good_ink)
        }
        ImportState::Failed(err) => (err.clone(), l.danger_tone().ink),
        ImportState::Idle => {
            if let Some(d) = det {
                if !d.installed {
                    ("Not found on this Mac".into(), l.muted_foreground)
                } else if d.needs_permission {
                    ("Safari needs Full Disk Access. Once it is on, macOS restarts Lointain: move in then from Settings → General. Or bring bookmarks from a file, without history and Reading List.".into(), l.muted_foreground)
                } else {
                    (source.brings().into(), l.muted_foreground)
                }
            } else if !scanned {
                ("Optional import".into(), l.muted_foreground)
            } else {
                ("Not found on this Mac".into(), l.muted_foreground)
            }
        }
    }
}

/// `Moved in: 3 Spaces · 7 pins.`, or into which Space when it is one that is new.
fn format_import_counts(summary: &ImportSummary) -> String {
    let parts: Vec<String> = summary.parts().into_iter().map(|(_, words)| words).collect();
    let into = match summary.spaces.as_slice() {
        [one] if one.fresh => format!(" to a Space of its own, {}", one.name),
        _ => String::new(),
    };
    let mut words = if parts.is_empty() { "Everything is already here.".to_string() } else { format!("Moved in{into}: {}.", parts.join(" · ")) };
    if summary.elsewhere_stay {
        words += &format!(" {} kept in {} already, and did not come again.", if summary.elsewhere == 1 { "1 link is".to_string() } else { format!("{} links are", summary.elsewhere) }, summary.elsewhere_in.join(" and "));
    }
    if summary.left_out > 0 {
        words += &format!(" {} left behind, not web pages.", summary.left_out);
    }
    words
}

// ---- The agent, in words -------------------------------------------------------------------------

/// What the agent is, said wherever it can be set up: before anything is installed.
pub(crate) fn agent_needs(agent: Provider) -> &'static str {
    match agent {
        Provider::Claude => "Claude Code, by Anthropic, runs on your Mac and needs a paid Claude account.",
        Provider::Codex => "Codex, by OpenAI, runs on your Mac and signs in with your ChatGPT account.",
    }
}

/// What a look at the agent found, beside its name. Settings → Agent says the same.
pub(crate) fn agent_note(setup: &Setup) -> &'static str {
    let waiting = setup.waiting();
    match setup.found() {
        None => "Looking for it on this Mac…",
        Some(Found::NotInstalled) if waiting => "Setting up in Terminal…",
        Some(Found::NotInstalled) => "Not on this Mac yet",
        Some(Found::SignedOut) if waiting => "Installed. Signing in from Terminal…",
        Some(Found::SignedOut) => "Installed, not signed in yet",
        Some(Found::Unsure) => "Installed. Could not tell if it is signed in",
        Some(Found::Ready) => "Installed and signed in",
    }
}

/// What happens when the button is pressed, what is awaited, or why Terminal did not open. Empty
/// when nothing is left to do.
pub(crate) fn agent_say(s: &State) -> &'static str {
    let setup = &s.welcome.agent;
    if let Some(why) = s.welcome.agent_trouble {
        return why;
    }
    if setup.waiting() {
        return "Finish in the Terminal window. This page updates by itself.";
    }
    if setup.need() == Some(Need::SignIn) && crate::chatgpt::pays_for(s, s.welcome.agent_is) {
        return crate::chatgpt::Trouble::Ended.words();
    }
    match setup.need() {
        Some(_) if setup.found() == Some(Found::Unsure) => "You can try a task already. If your agent does not start, set it up here.",
        Some(Need::Install) => "Terminal opens, asks before it installs anything, then signs you in.",
        Some(Need::SignIn) => match s.welcome.agent_is {
            Provider::Claude => "Terminal opens and Claude Code signs you in. Lointain never sees your login.",
            Provider::Codex => "Terminal opens and Codex signs you in. Lointain never sees your login.",
        },
        None => "",
    }
}

/// What the button that sets the agent up says.
pub(crate) fn agent_button(setup: &Setup) -> &'static str {
    if setup.waiting() { "Open Terminal again" } else { "Set up…" }
}

// ---- Step 2: its rows of what lies outside Lointain ----------------------------------------------

/// What a press here leads to, or led to, under the row it belongs to.
fn more(l: &Look, key: &str, py: f32, words: String, color: Option<Color>) -> El {
    let say = text(words).key(format!("{key}-say")).role("status").font(l.font(Text::Detail, 420.0).lh(l.tall(19.0)));
    row().key(format!("{key}-more")).w_full().pb(py).gap(12.0).center_y().child(say.color(color.unwrap_or(l.muted_foreground)).wrap().grow(1.0).min_w(0.0))
}

/// The agent: which one, what was found of it, and the button for what is left to do.
fn agent_row(s: &State, l: &Look, fit: Fit, py: f32) -> El {
    let setup = &s.welcome.agent;
    let chosen = s.welcome.agent_chosen;
    // Of an agent nobody chose nothing is left to do.
    let need = setup.need().filter(|_| chosen);
    let ready = chosen && setup.ready();
    let note_font = l.font(Text::Detail, 420.0);

    let look = l.clone();
    let options = Provider::ALL.map(|p| {
        let known = if p == s.welcome.agent_is { setup.found() } else { s.welcome.agents_said[p as usize] };
        let (look, note) = (look.clone(), match known {
            Some(Found::Ready) => "Signed in",
            Some(Found::SignedOut | Found::Unsure) => "Installed",
            Some(Found::NotInstalled) => "Not on this Mac",
            None => "",
        });
        Choice::new(p.key(), p.name()).note(note).mark(move || crate::icons::agent_el(&look, p.name(), 16.0))
    });
    let ink = l.muted_foreground;
    let later = Choice::new("later", "Not now").mark(move || icon(&icons::SPARK, 16.0).color(ink));
    let which = Dropdown::new(l, "welcome-agent", "Your agent")
        .options(options.into_iter().chain([later]))
        .current(if chosen { s.welcome.agent_is.key() } else if s.welcome.agent_later { "later" } else { "" })
        .open(&s.open_menu)
        .pick(|s: &mut State| &mut s.open_menu, |s: &mut State, program, _| if program == "later" { put_agent_off(s) } else { choose_agent(s, program) });
    let set_up = need.map(|_| {
        Button::new(l, agent_button(setup))
            .press(|s: &mut State, tx: &mut rune::Tx| {
                s.open_menu.close();
                set_up_agent(s, tx.clock());
                tx.animated();
            })
            .key("welcome-setup-btn")
    });

    let note = if chosen { agent_note(setup) } else if s.welcome.agent_later { "Set one up later in Settings" } else { "Does tasks for you. Choose one to start." };
    let note = row()
        .w_full()
        .gap(5.0)
        .center_y()
        .children(ready.then(|| icon(&icons::CHECK, 13.0).color(l.good_ink).shrink_by(0.0).label("Done")))
        .child(text(note).key("welcome-agent-note").role("status").font(note_font).color(if ready { l.good_ink } else { l.muted_foreground }).wrap().grow(1.0).w(0.0).min_w(0.0));
    let line = choice_row(l, fit, py, "Your agent", note, row().gap(8.0).center_y().child(which).children(set_up)).key("welcome-agent-row");

    // What it takes and what the button does, before it is pressed; what is awaited; or what went wrong.
    let trouble = chosen && s.welcome.agent_trouble.is_some();
    if need.is_none() && !trouble {
        return line;
    }
    let say = match setup.found() {
        _ if trouble || setup.waiting() || crate::chatgpt::pays_for(s, s.welcome.agent_is) => agent_say(s),
        Some(Found::NotInstalled) if s.welcome.agent_is == Provider::Claude => "Terminal opens to install it. Needs a paid Claude account.",
        Some(Found::NotInstalled) => "Terminal opens to install it. Uses your ChatGPT account.",
        Some(Found::Unsure) => "Try a task. If it does not start, set it up here.",
        _ => "Terminal opens to sign you in. Lointain never sees your login.",
    };
    // Terminal would not open: the page that says how, in a tab of the browser itself.
    let by_hand = (trouble && setup.found() == Some(Found::NotInstalled)).then(|| {
        Button::new(l, "Read how")
            .press(|s: &mut State, tx: &mut rune::Tx| {
                s.finish_welcome();
                crate::agent_task::read_how(s, s.welcome.agent_is);
                tx.animated();
            })
            .key("welcome-setup-read")
            .shrink_by(0.0)
    });
    let ink = if trouble { Some(l.danger_tone().ink) } else { setup.waiting().then_some(l.foreground) };
    line.child(more(l, "welcome-setup", py, say.to_string(), ink).children(by_hand))
}

/// Lointain saves no passwords by itself: which password manager to get, if any.
fn password_row(s: &State, l: &Look, fit: Fit, py: f32) -> El {
    let picked = s.welcome.password_manager;
    let ink = l.muted_foreground;
    let options = PasswordManager::ALL
        .map(|m| Choice::new(m.id(), m.name()).mark(move || icons::brand_el(m.pixels(), 16.0, 4.0)))
        .into_iter()
        .chain([Choice::new("none", "Not now").mark(move || icon(&icons::LOCK, 16.0).color(ink))]);
    let pick = Dropdown::new(l, "welcome-passwords", "Password manager")
        .options(options)
        .current(picked.map_or("none", |m| m.id()))
        .open(&s.open_menu)
        .pick(|s: &mut State| &mut s.open_menu, |s: &mut State, id, _| {
            s.welcome.password_manager = PasswordManager::ALL.into_iter().find(|m| m.id() == id);
        });
    let note = match picked {
        Some(_) => "Its Web Store page opens after setup",
        None => "Lointain saves no passwords itself",
    };
    let note = text(note).key("welcome-passwords-note").font(l.font(Text::Detail, 420.0)).color(l.muted_foreground).wrap().w_full();
    choice_row(l, fit, py, "Password manager", note, pick)
}

/// Which browser opens links from other apps, and the button that has macOS ask to change it.
fn default_row(s: &State, l: &Look, fit: Fit, py: f32) -> El {
    let now = &s.welcome.default_browser;
    let is_default = *now == DefaultBrowserStatus::IsDefault;
    let (words, mark) = match now {
        DefaultBrowserStatus::Checking => ("Checking…".to_string(), None),
        DefaultBrowserStatus::IsDefault => ("Links from other apps open here".into(), Some(icon(&icons::CHECK, 13.0).color(l.good_ink))),
        DefaultBrowserStatus::Other { current_name: Some(name) } => (format!("{name} opens links from other apps"), icons::browser_name_pixels(name).map(|px| icons::brand_el(px, 14.0, 3.0))),
        DefaultBrowserStatus::Other { current_name: None } => ("Not set".into(), None),
        DefaultBrowserStatus::NotBundled => ("Lointain.app required".into(), None),
    };
    // What came of a press takes the place of what is so.
    let said = s.welcome.default_feedback.as_ref();
    let bad = said.is_some_and(|(_, bad)| *bad);
    let (words, mark) = match said {
        Some((msg, _)) => (msg.clone(), mark.filter(|_| is_default)),
        _ => (words, mark),
    };
    let note = row().w_full().gap(6.0).center_y().children(mark.map(|m| m.shrink_by(0.0))).child(
        text(words).key("welcome-default-note").font(l.font(Text::Detail, 420.0)).color(if is_default { l.good_ink } else if bad { l.danger_tone().ink } else { l.muted_foreground }).wrap().grow(1.0).w(0.0).min_w(0.0),
    );
    let settings = (*now == DefaultBrowserStatus::NotBundled).then(|| {
        Button::new(l, "System Settings…").quiet().press(|s: &mut State, tx: &mut rune::Tx| {
            if s.dir.as_os_str() == "/nonexistent" {
                s.welcome.default_feedback = Some(("Preview only — System Settings is not opened in preview mode.".into(), false));
            } else if let Err(e) = default_browser::open_system_settings() {
                s.welcome.default_feedback = Some((e, true));
            }
            tx.animated();
        }).key("welcome-open-sys-settings").label("Open System Settings")
    });
    let busy = s.welcome.default_busy;
    let make = (!is_default).then(|| {
        Button::new(l, if busy { "Asking macOS…" } else { "Make default…" })
            .disabled(busy)
            .press(|s: &mut State, tx: &mut rune::Tx| {
                request_default_browser(s);
                tx.animated();
            })
            .key("welcome-set-default")
            .label("Make Lointain default")
    });
    choice_row(l, fit, py, "Default browser", note, row().gap(8.0).center_y().children(settings).children(make))
}

// ---- Right panel: the far landscape & the animated preview card ---------------------------------

/// What lies in the wizard's panel, from the back.
fn preview_layers(s: &State, l: &Look, fit: Fit, reduced_motion: bool) -> Vec<El> {
    let (e_scene, e_far) = if reduced_motion { (1.0, 1.0) } else { s.welcome.current_reveal_progress() };
    let reveal_kind = if reduced_motion { None } else { s.welcome.reveal.map(|r| r.kind) };

    // Subtle parallax over 400ms (`scale(1.022) translateY(0.55%)` -> `none`).
    let far_scale = 1.0 + 0.022 * (1.0 - e_far);
    let far_dy = fit.panel_h * 0.0055 * (1.0 - e_far);

    let far_layer = el()
        .key("welcome-far")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .transition(Transition::none())
        .instant_changes()
        .scale(far_scale)
        .offset(0.0, far_dy)
        .inert()
        .pixels_fit(asset_far(s.welcome.step, l.deep), SurfaceFit::Fill);
    // The next step's is ready before it is asked for.
    if let Some(&next) = Step::ALL.get(step_at(s) + 1) {
        asset_far(next, l.deep);
    }

    let figure = preview_figure(s, l, fit, reveal_kind, e_scene, reduced_motion);

    // By day it has a haze over its sky, as on the website.
    let night = l.deep;
    let haze = if night { el() } else { el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).inert().gradient(l.background.alpha(0.42), l.background.alpha(0.0)) };
    vec![far_layer, haze, figure]
}

fn preview_figure(s: &State, l: &Look, fit: Fit, reveal_kind: Option<RevealKind>, e: f32, reduced_motion: bool) -> El {
    let (fig_w, fig_h) = fit.figure;
    if fig_w <= 1.0 || fig_h <= 1.0 {
        return el();
    }

    let target_px = match s.welcome.step {
        Step::Welcome => match s.welcome.demo {
            DemoView::Command => asset_command(l.deep),
            DemoView::Sidebar => asset_active(l.deep),
            DemoView::Split => asset_split(l.deep),
            DemoView::Agent => asset_agent(crate::agent_task::agent(s), l.deep),
        },
        Step::MakeItYours => asset_personal(l.deep),
    };

    // Active sidebar tint wash (`320ms` OKLab transition unless reduced motion).
    let wash_color = if reduced_motion {
        sidebar_wash_target(s)
    } else if let Some(wm) = s.welcome.wash_anim {
        let p = wm.progress.clamp(0.0, 1.0);
        Color {
            r: wm.from.r + (wm.to.r - wm.from.r) * p,
            g: wm.from.g + (wm.to.g - wm.from.g) * p,
            b: wm.from.b + (wm.to.b - wm.from.b) * p,
            a: wm.from.a + (wm.to.a - wm.from.a) * p,
        }
    } else {
        sidebar_wash_target(s)
    };

    let mut stage = el()
        .key("welcome-preview-stage")
        .size(fig_w, fig_h)
        .radius(11.0)
        .clip_rounded(11.0)
        .fill(around(l))
        .transition(Transition::none())
        .instant_changes();

    let animating = reveal_kind.is_some() && e < 0.999;
    if !animating {
        stage = stage.child(
            el().key("welcome-preview-img")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .transition(Transition::none())
                .instant_changes()
                .pixels_fit(target_px, SurfaceFit::Fill),
        );
    } else {
        match reveal_kind.expect("checked animating") {
            RevealKind::Command => {
                // Command bar opens over Active page: base dims slightly while clipped command bar drops in.
                stage = stage
                    .child(
                        el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                            .transition(Transition::none())
                            .instant_changes()
                            .pixels_fit(asset_command(l.deep), SurfaceFit::Fill),
                    )
                    .child(
                        el().key("welcome-reveal-base")
                            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                            .transition(Transition::none())
                            .instant_changes()
                            .opacity((1.0 - 0.13 * e).clamp(0.0, 1.0))
                            .pixels_fit(asset_active(l.deep), SurfaceFit::Fill),
                    )
                    .child(clipped_layer(
                        "welcome-reveal-command",
                        asset_command(l.deep),
                        fig_w,
                        fig_h,
                        [0.3325, 0.08, 0.5315, 0.375],
                        fig_w * 0.021,
                        0.0,
                        -fig_h * 0.03 * (1.0 - e),
                        0.97 + 0.03 * e,
                        e,
                    ));
            }
            RevealKind::Sidebar => {
                let base = if s.welcome.demo == DemoView::Agent { asset_agent(crate::agent_task::agent(s), l.deep) } else { asset_active(l.deep) };
                // Sidebar slides out from left edge while page area glides into place.
                stage = stage
                    .child(clipped_layer(
                        "welcome-reveal-page",
                        base,
                        fig_w,
                        fig_h,
                        [0.197, 0.0, 0.803, 1.0],
                        0.0,
                        -fig_w * 0.18 * (1.0 - e),
                        0.0,
                        1.0,
                        1.0,
                    ))
                    .child(clipped_layer(
                        "welcome-reveal-sidebar",
                        base,
                        fig_w,
                        fig_h,
                        [0.0, 0.0, 0.197, 1.0],
                        0.0,
                        -fig_w * 0.197 * (1.0 - e),
                        0.0,
                        1.0,
                        1.0,
                    ));
            }
            RevealKind::Split => {
                // Left 64% cross-fades cleanly into Split's left pane while Split's right 36% pane
                // slides in from the right edge (no ghosting behind the incoming right pane).
                let active_vis_w = 1.0 - 0.36 * e;
                stage = stage
                    .child(clipped_layer(
                        "welcome-reveal-split-left",
                        asset_split(l.deep),
                        fig_w,
                        fig_h,
                        [0.0, 0.0, 0.64, 1.0],
                        0.0,
                        0.0,
                        0.0,
                        1.0,
                        e,
                    ))
                    .child(clipped_layer(
                        "welcome-reveal-split-old",
                        asset_active(l.deep),
                        fig_w,
                        fig_h,
                        [0.0, 0.0, active_vis_w, 1.0],
                        0.0,
                        0.0,
                        0.0,
                        1.0,
                        (1.0 - e).clamp(0.0, 1.0),
                    ))
                    .child(clipped_layer(
                        "welcome-reveal-split-pane",
                        asset_split(l.deep),
                        fig_w,
                        fig_h,
                        [0.64, 0.0, 0.36, 1.0],
                        0.0,
                        fig_w * 0.36 * (1.0 - e),
                        0.0,
                        1.0,
                        1.0,
                    ));
            }
            RevealKind::StepCard => {
                stage = stage.child(
                    el().key("welcome-preview-img")
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .transition(Transition::none())
                        .instant_changes()
                        .pixels_fit(target_px, SurfaceFit::Fill),
                );
            }
        }
    }

    // In the dark a Space's colour fills the page too, and what is over it.
    if l.deep && wash_color.a > 0.001 {
        stage = stage.child(
            el().key("welcome-preview-page-wash")
                .absolute(fig_w * 0.197, 0.0)
                .size(fig_w * 0.803, fig_h)
                .transition(Transition::none())
                .instant_changes()
                .fill(wash_color.alpha(wash_color.a * 0.45))
                .inert(),
        );
    }

    // Sidebar tint overlay (left 19.7% of figure, transparent for neutral Grey).
    if wash_color.a > 0.001 {
        stage = stage.child(
            el().key("welcome-preview-wash")
                .absolute(0.0, 0.0)
                .size(fig_w * 0.197, fig_h)
                .transition(Transition::none())
                .instant_changes()
                .fill(wash_color)
                .inert(),
        );
    }

    // What came from the other browser takes the picture's place.
    if s.welcome.step == Step::MakeItYours
        && !animating
        && let Some(sp) = arrived_space(s)
    {
        stage = stage.child(arrived_preview(s, sp, fig_w, fig_h));
    }

    let mut card = el()
        .key("welcome-preview-card")
        .size(fig_w, fig_h)
        .radius(11.0)
        .transition(Transition::none())
        .instant_changes()
        .shade(l.shadow_dialog)
        .child(stage);

    if reveal_kind == Some(RevealKind::StepCard) && animating {
        card = card
            .offset(0.0, 10.0 * (1.0 - e))
            .scale(0.985 + 0.015 * e)
            .opacity(0.4 + 0.6 * e);
    }

    card
}

/// The person's own sidebar, drawn small: the Space that came, as it will be when browsing starts.
fn arrived_preview(s: &State, sp: &lointain_core::Space, fig_w: f32, fig_h: f32) -> El {
    // The window is drawn 1320 points wide.
    let k = fig_w / 1320.0;
    let l = &Look::new(&s.theme, sp.color(&s.theme));
    let side = fig_w * 0.197;
    let dot = |sp: &lointain_core::Space, size: f32| lointain_ui::labels::Dot::new(l, l.space_of(sp)).size(size * k).view();
    let words = |t: String, size: f32, ink: Color| text(t).font(l.fixed(size * k, 460.0)).color(ink).truncate();
    let line = |mark: El, t: String| row().w_full().h(34.0 * k).px(10.0 * k).gap(9.0 * k).center_y().child(mark).child(words(t, 13.5, l.foreground).grow(1.0).min_w(0.0));
    // Nothing was opened, so no site has shown its icon yet.
    let site = |size: f32| icon(&icons::GLOBE, size * k).color(l.muted_foreground);
    let label = |id: lointain_core::TabId| s.b.tab(id).map(|t| t.label()).unwrap_or_default();

    let mut list = col().w_full().gap(3.0 * k);
    list = list.child(row().w_full().h(26.0 * k).px(6.0 * k).gap(8.0 * k).center_y().child(dot(sp, 8.0)).child(words(sp.name.to_uppercase(), 11.0, l.muted_foreground)));
    for pins in sp.pinned.chunks(4).take(3) {
        list = list.child(
            row().w_full().gap(6.0 * k).children(pins.iter().map(|_| row().grow(1.0).h(42.0 * k).center().radius(8.0 * k).fill(l.muted).child(site(16.0)))),
        );
    }
    let kept = sp.kept.iter().map(|&id| line(site(14.0), label(id)));
    let folder = |f: &lointain_core::Folder| line(icon(&icons::FOLDER_CLOSED, 16.0 * k).color(l.muted_foreground), f.name.clone());
    let new_tab = line(icon(&icons::PLUS, 15.0 * k).color(l.muted_foreground), "New tab".into());
    let grouped = sp.folders_in(lointain_core::Section::Regular).map(folder);
    let tabs = sp.tabs.iter().map(|&id| line(site(14.0), label(id)));
    // As many as the window would show.
    let room = (17 - sp.pinned.len().div_ceil(4).min(3)).max(8);
    let folders = sp.folders_in(lointain_core::Section::Kept).map(folder);
    list = list.children(kept.chain(folders).chain([new_tab]).chain(grouped).chain(tabs).take(room));
    let dots = row().w_full().gap(16.0 * k).center_y().children(s.b.spaces.iter().filter(|sp| !sp.private).take(6).map(|other| dot(other, if other.id == sp.id { 14.0 } else { 9.0 })));

    row()
        .key("welcome-preview-arrived")
        .absolute(0.0, 0.0)
        .size(fig_w, fig_h)
        .fill(l.sidebar)
        .inert()
        .transition(Transition::none())
        .instant_changes()
        .child(col().w(side).h(fig_h).px(9.0 * k).pt(48.0 * k).pb(18.0 * k).gap(8.0 * k)
            .child(
                row().w_full().h(36.0 * k).px(12.0 * k).gap(9.0 * k).center_y().radius(9.0 * k).fill(l.card)
                    .child(icon(&icons::SEARCH, 14.0 * k).color(l.muted_foreground))
                    .child(words("Search or type a URL".into(), 13.0, l.muted_foreground)),
            )
            .child(list.grow(1.0).min_h(0.0).clip_rounded(0.0)).child(dots))
        .child(
            col().grow(1.0).h(fig_h).py(8.0 * k).pr(8.0 * k).child(
                col().w_full().grow(1.0).radius(10.0 * k).fill(l.background).center().gap(14.0 * k)
                    .child(dot(sp, 10.0))
                    .child(words(sp.name.clone(), 34.0, l.foreground))
                    .child(
                        row().h(44.0 * k).px(18.0 * k).gap(9.0 * k).center_y().radius(12.0 * k).fill(l.muted)
                            .child(icon(&icons::SEARCH, 15.0 * k).color(l.muted_foreground))
                            .child(words("Go anywhere".into(), 13.0, l.foreground)),
                    ),
            ),
        )
}

/// Renders a clipped fractional sub-rectangle `[x, y, w, h]` of a preview image with animated
/// offset, scale, and opacity.
#[allow(clippy::too_many_arguments)]
fn clipped_layer(
    key: &'static str,
    px: &'static Pixels,
    fig_w: f32,
    fig_h: f32,
    frac: [f32; 4],
    radius: f32,
    dx: f32,
    dy: f32,
    scale: f32,
    opacity: f32,
) -> El {
    let cx = fig_w * frac[0];
    let cy = fig_h * frac[1];
    let cw = (fig_w * frac[2]).max(1.0);
    let ch = (fig_h * frac[3]).max(1.0);
    el().key(key)
        .absolute(cx, cy)
        .size(cw, ch)
        .clip_rounded(radius)
        .transition(Transition::none())
        .instant_changes()
        .offset(dx, dy)
        .scale(scale)
        .opacity(opacity.clamp(0.0, 1.0))
        .inert()
        .child(el().absolute(-cx, -cy).size(fig_w, fig_h).pixels_fit(px, SurfaceFit::Fill))
}
