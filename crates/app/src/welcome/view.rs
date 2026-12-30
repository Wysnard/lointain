use lointain_ui::dropdown::{Choice, Dropdown};
use lointain_ui::button::Button;
use lointain_ui::inputs::Segmented;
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
    // The first step holds the agent's card too, so the room every step shares is taller.
    let fit = Fit::new(win_w, win_h, s.config().agents.ask);
    let raw_glass = s.glass();
    let glass = if reduced_transparency { 0.0 } else { raw_glass.clamp(0.0, 1.0) };
    let glassy = glass > 0.0 && rune::tooling::headless_run().is_none();

    let body = match s.welcome.step {
        Step::Welcome => step_welcome(s, l, fit),
        Step::MakeItYours => step_make_it_yours(s, l, fit),
        Step::Agent => step_agent(s, l, fit),
        Step::Ready => step_ready(s, l, fit),
    };
    let steps = steps(s).map(Step::label);
    // While the agent's step has something to do, that is the page's black button, not going on.
    let waiting = s.welcome.step == Step::Agent && s.welcome.agent.waiting();
    let next = match s.welcome.step {
        Step::Ready => "Start browsing",
        _ if agent_first(s) => "Set up later",
        _ => "Continue",
    };
    let wizard = Wizard::new(l, "welcome", fit, steps, step_at(s).0)
        .body(body)
        .picture(if fit.single { vec![] } else { preview_layers(s, l, fit, reduced_motion) })
        .next(next)
        .step_first(agent_first(s) || waiting)
        .waits(s.welcome.step == Step::Agent && !s.welcome.agent_chosen)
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

/// Whether setting the agent up is what the page asks for: its button is the black one, and Return's.
/// One that is here and says nothing of its sign-in may well work.
pub(super) fn agent_first(s: &State) -> bool {
    let setup = &s.welcome.agent;
    s.welcome.step == Step::Agent && s.welcome.agent_chosen && !setup.waiting() && matches!(setup.found(), Some(Found::NotInstalled | Found::SignedOut))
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
    let choice_font = l.font(if fit.narrow { 14.0 } else { 15.0 }, 520.0);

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
                            .font(l.font(13.0, 440.0).lh(13.0 * 1.45))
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
                .font(l.font(13.0, 420.0).lh(13.0 * 1.45))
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
        .child(text(keys.to_string()).font(l.font(12.5, 450.0)).color(l.foreground))
}

fn format_kbd_spaced(hint: &str) -> String {
    if hint == "⌘T" {
        "⌘ T".into()
    } else {
        hint.to_string()
    }
}

// ---- Step 2: Make it yours (real search, 7 swatches incl neutral Grey, optional real import) ----

fn step_make_it_yours(s: &State, l: &Look, fit: Fit) -> El {
    let row_py = fit.pick(18.0, 10.0, 8.0);
    let label_font = l.font(if fit.narrow { 14.0 } else { 15.0 }, 560.0);

    let heading = title(l, fit, "Make it yours");

    let subtitle = wizard::lead(l, fit, "Choose how you search and give your Personal Space a colour. You can change both in Settings.");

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
    let (cur_colour_name, _, _) = personal_space_colour_info(s);
    let sp_hue = s.b.space(target_space).map(|sp| sp.hue).unwrap_or(DEFAULT_SPACE_HUE);
    let sp_has_own = s.b.space(target_space).is_some_and(|sp| sp.color.is_some());

    let dot_sz = if fit.narrow { 19.0 } else { 22.0 };
    let ring_pad = 3.0;
    let ring_sz = dot_sz + ring_pad * 2.0 + 3.2;
    let sw_gap = if fit.narrow { 1.0 } else { 3.0 };

    let mut swatches = row()
        .key("welcome-swatches")
        .role("radiogroup")
        .label("Personal Space colour")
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
                        .child(text("Personal Space").font(label_font).color(l.foreground))
                        .child(text(cur_colour_name).key("welcome-colour-name").font(l.font(13.0, 420.0)).color(l.muted_foreground)),
                )
                .child(spacer())
                .child(swatches),
        )
        .child(
            text("Each Space has its own logins, so you can use different accounts on the same site.")
                .key("welcome-space-logins")
                .font(l.font(13.0, 420.0))
                .color(l.muted_foreground)
                .wrap()
                .w_full()
                .mb(row_py),
        );

    // 3. Optional real Bookmarks and history import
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
    let source_trigger = Dropdown::new(l, "welcome-browser", "Import from")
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
    let can_import = !is_running && (!is_done || has_unread);
    let import_label = if is_running {
        "Importing…"
    } else if has_unread {
        "Try again"
    } else if is_done {
        "Imported"
    } else {
        "Import"
    };
    let import = Button::new(l, import_label).disabled(!can_import);
    let import_btn = if is_done && !has_unread { import.icon(&icons::CHECK) } else { import }
        .press(move |s: &mut State, tx: &mut rune::Tx| {
            s.open_menu.close();
            start_import(s, source);
            tx.animated();
        })
        .label(format!("Import from {}", source.name()))
        .key("welcome-import-btn");

    let row_title = if source == BrowserKind::Search {
        "Bookmarks, tabs and history"
    } else {
        "Bookmarks and history"
    };
    let import_text = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(text(row_title).font(label_font).color(l.foreground))
        .child(
            text(note_text)
                .key("welcome-import-note")
                .font(l.font(13.0, 420.0))
                .color(note_color)
                .wrap()
                .w_full(),
        );
    let import_controls = row().gap(8.0).center_y().child(source_trigger).child(import_btn);
    let import_body = if fit.narrow || source == BrowserKind::Search {
        col().w_full().py(row_py).gap(10.0).child(import_text).child(import_controls)
    } else {
        row().w_full().py(row_py).gap(12.0).center_y().child(import_text).child(import_controls)
    };
    let import_row = col()
        .w_full()
        .child(el().w_full().h(1.0).fill(l.border))
        .child(import_body);

    col()
        .w_full()
        .children(wizard::intro(fit, heading, subtitle))
        .child(search_row)
        .child(space_row)
        .child(import_row)
}

fn import_note_for(
    source: BrowserKind,
    det: Option<&DetectedBrowser>,
    state: &ImportState,
    scanned: bool,
    l: &Look,
) -> (String, Color) {
    match state {
        ImportState::Running => (format!("Importing from {}…", source.short()), l.foreground),
        ImportState::Done { summary, unread, .. } if !unread.is_empty() => {
            let got = format_import_counts(source, *summary);
            (format!("Imported {got} · {} could not be read", unread.join(" and ")), l.danger_tone().ink)
        }
        ImportState::Done { summary, bookmarks_only, .. } => {
            let text = if *bookmarks_only {
                format!("Imported {} bookmarks from {}", summary.bookmarks_added, source.short())
            } else {
                format!("Imported {}", format_import_counts(source, *summary))
            };
            (text, l.good_ink)
        }
        ImportState::Failed(err) => (err.clone(), l.danger_tone().ink),
        ImportState::Idle => {
            if let Some(d) = det {
                if !d.installed {
                    ("Not found on this Mac".into(), l.muted_foreground)
                } else if d.needs_permission {
                    ("Choose a bookmarks file".into(), l.muted_foreground)
                } else if source == BrowserKind::Search {
                    ("Pins, folders, open and closed tabs, Spaces, history".into(), l.muted_foreground)
                } else {
                    ("Ready to import".into(), l.muted_foreground)
                }
            } else if !scanned {
                ("Optional import".into(), l.muted_foreground)
            } else {
                ("Not found on this Mac".into(), l.muted_foreground)
            }
        }
    }
}

fn format_import_counts(source: BrowserKind, summary: ImportSummary) -> String {
    let mut parts = Vec::new();
    if source == BrowserKind::Search {
        if summary.pinned_added > 0 {
            parts.push(format!("{} {}", summary.pinned_added, if summary.pinned_added == 1 { "pin" } else { "pins" }));
        }
        if summary.bookmarks_added > 0 {
            parts.push(format!("{} {}", summary.bookmarks_added, if summary.bookmarks_added == 1 { "bookmark" } else { "bookmarks" }));
        }
        if summary.tabs_added > 0 {
            parts.push(format!("{} {}", summary.tabs_added, if summary.tabs_added == 1 { "tab" } else { "tabs" }));
        }
        if summary.archived_added > 0 {
            let tab_word = if summary.archived_added == 1 { "closed tab" } else { "closed tabs" };
            parts.push(format!("{} {tab_word} in Search Browser Archive", summary.archived_added));
        }
        if summary.spaces_added > 0 {
            parts.push(format!("{} {}", summary.spaces_added, if summary.spaces_added == 1 { "Space" } else { "Spaces" }));
        }
        if summary.history_added > 0 {
            parts.push(format!("{} history", summary.history_added));
        }
    } else {
        if summary.bookmarks_added > 0 {
            parts.push(format!("{} bookmarks", summary.bookmarks_added));
        }
        if summary.history_added > 0 {
            parts.push(format!("{} history", summary.history_added));
        }
    }
    if parts.is_empty() {
        "nothing".to_string()
    } else {
        parts.join(" · ")
    }
}

// ---- Step 3: Your agent (is it here, is it signed in, and the one thing left to do) --------------

fn step_agent(s: &State, l: &Look, fit: Fit) -> El {
    let row_py = fit.pick(18.0, 10.0, 8.0);
    let label_font = l.font(if fit.narrow { 14.0 } else { 15.0 }, 560.0);
    let note_font = l.font(13.0, 420.0).lh(13.0 * 1.45);
    let grey = l.muted_foreground;
    let setup = &s.welcome.agent;
    let chosen = s.welcome.agent_chosen;
    // Of an agent nobody chose nothing is left to do.
    let (found, ready, waiting) = if chosen { (setup.found(), setup.ready(), setup.waiting()) } else { (None, false, false) };

    let heading = title(l, fit, if !chosen { "Choose your agent" } else if ready { "Your agent is ready" } else if found.is_none() { "Your agent" } else { "Set up your agent" }).key("welcome-setup-title").role("status");
    let subtitle = wizard::lead(l, fit, if !chosen {
        "It does the tasks you hand over from the command bar, with an account of yours. You can change it later in Settings."
    } else if ready {
        "It works beside you in your Space while you browse, and is told to ask before it pays, books or sends."
    } else {
        agent_needs(s.welcome.agent_is)
    });

    let name = |label: &'static str| text(label).font(label_font.clone()).color(l.foreground);
    let line = |key: &'static str, label: El, note: &str, end: Option<El>| {
        col().key(key).w_full().child(el().w_full().h(1.0).fill(l.border)).child(
            row()
                .w_full()
                .py(row_py)
                .gap(12.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(label)
                        .child(
                            row().w_full().gap(6.0).center_y()
                                .child(text(note.to_string()).key(format!("{key}-note")).font(note_font.clone()).color(grey).wrap().grow(1.0).w(0.0).min_w(0.0)),
                        ),
                )
                .children(end),
        )
    };
    // One button in one place: it does whatever is left, and the words under it say what.
    let end = match found {
        None => None,
        // Its check stands by the words it belongs to.
        Some(Found::Ready) => None,
        Some(_) => Some(
            Button::new(&buttons(l), agent_button(setup))
                .primary_if(agent_first(s))
                .press(|s: &mut State, tx: &mut rune::Tx| {
                    set_up_agent(s, tx.clock());
                    tx.animated();
                })
                .key("welcome-setup-btn"),
        ),
    };
    // Both, side by side: a press on one chooses it. Under each name, what was found of it, or what it
    // takes; at the end of the chosen one, the button for what is left.
    let mut end = end;
    let mut options = col().key("welcome-agent-program").role("radiogroup").label("Your agent").w_full().gap(fit.pick(8.0, 6.0, 4.0));
    for p in Provider::ALL {
        let on = chosen && p == s.welcome.agent_is;
        let known = if p == s.welcome.agent_is { setup.found() } else { s.welcome.agents_said[p as usize] };
        let note = match known {
            _ if on => agent_note(setup),
            Some(Found::Ready) => "Installed and signed in",
            Some(Found::SignedOut | Found::Unsure) => "Installed",
            _ if p == Provider::Claude => "By Anthropic. Needs a paid Claude account.",
            _ => "By OpenAI. Uses your ChatGPT account.",
        };
        let mark = (on && ready).then(|| icon(&icons::CHECK, 15.0).color(l.good_ink).shrink_by(0.0).label("Done"));
        let pick = row().key(format!("welcome-agent-program-{}", p.key())).grow(1.0).min_w(0.0).px(12.0).py(fit.pick(12.0, 8.0, 6.0)).gap(12.0).center_y().radius(9.0)
            .cursor(Cursor::Pointer).role("radio").checked(on).focusable(true).focus_selected(on).label(p.name())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                // Pressed again, the chosen one stays as it is.
                if !s.welcome.agent_chosen || s.welcome.agent_is != p {
                    choose_agent(s, p.key());
                    tx.animated();
                }
            })
            .child(crate::icons::agent_el(l, p.name(), 24.0))
            .child(col().grow(1.0).min_w(0.0).gap(2.0).child(name(p.name())).child(
                row().w_full().gap(6.0).center_y().children(mark)
                    .child(text(note).key(format!("welcome-agent-note-{}", p.key())).font(note_font.clone()).color(grey).wrap().grow(1.0).w(0.0).min_w(0.0)),
            ));
        let pick = if on { pick } else { pick.hover_fill(l.accent) };
        let card = row().w_full().center_y().radius(9.0).border(1.0, if on { l.foreground } else { l.border }).fill(if on { picked(l) } else { Color::TRANSPARENT });
        options = options.child(card.child(pick).children(if on { end.take().map(|b| el().pr(12.0).shrink_by(0.0).child(b)) } else { None }));
    }
    let program = el().w_full().pb(row_py).child(options);

    // What happens now, in one place whatever the state.
    let mut say = if chosen { agent_say(s).to_string() } else { "No agent for now? Skip setup, and choose one later in Settings.".into() };
    if chosen && s.welcome.agent_trouble.is_none() && !waiting && matches!(found, Some(Found::NotInstalled | Found::SignedOut)) {
        say.push_str(" To do it later, type “Welcome” in ⌘T.");
    }
    let trouble = chosen && s.welcome.agent_trouble.is_some();
    // Terminal would not open: the page that says how, in a tab of the browser itself.
    let by_hand = (trouble && found == Some(Found::NotInstalled)).then(|| {
        Button::new(&buttons(l), "Read how")
            .press(|s: &mut State, tx: &mut rune::Tx| {
                s.finish_welcome();
                crate::agent_task::read_how(s, s.welcome.agent_is);
                tx.animated();
            })
            .key("welcome-setup-read")
            .shrink_by(0.0)
    });
    let foot = row().w_full().py(row_py).gap(12.0).center_y().child(
        text(say)
            .key("welcome-setup-say")
            .role("status")
            .font(note_font.clone())
            .color(if trouble { l.danger_tone().ink } else if waiting { l.foreground } else { grey })
            .wrap()
            .grow(1.0)
            .min_w(0.0),
    )
    .children(by_hand);

    // Ready, the last row is what to do with it.
    let last = if ready {
        let bar = s.keymap().hint("bar.open");
        let bar = format_kbd_spaced(if bar.is_empty() { "⌘T" } else { &bar });
        let keys = row().gap(6.0).center_y().shrink_by(0.0).child(key_chip(l, &bar)).child(key_chip(l, "⌥↵"));
        line("welcome-setup-try", name("Give it a task"), "Open the bar, type it, then hand it over", Some(keys))
    } else {
        col().w_full().child(el().w_full().h(1.0).fill(l.border)).child(foot)
    };

    col()
        .key("welcome-setup")
        .w_full()
        .children(wizard::intro(fit, heading, subtitle))
        .child(program)
        .child(last)
}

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

/// What the last step's summary says of the agent.
pub(super) fn agent_summary(setup: &Setup) -> &'static str {
    match setup.found() {
        None if setup.looking() => "Checking…",
        Some(Found::Ready) => "Ready",
        Some(Found::Unsure) => "Installed",
        Some(Found::SignedOut) => "Not signed in",
        None | Some(Found::NotInstalled) => "Not set up",
    }
}

// ---- Step 4: Ready to browse (real setup summary + explicit native default browser action) ------

fn step_ready(s: &State, l: &Look, fit: Fit) -> El {
    let line_py = fit.pick(15.0, 10.0, 8.0);

    let heading = title(l, fit, "Ready to browse");

    let subtitle = wizard::lead(l, fit, "Here’s your setup. Make Lointain your default if you’d like links from other apps to open here.");

    let engine_name = s.config().search.name.clone();
    let engine_icon = match icons::site_pixels(&engine_name) {
        Some(px) => icons::brand_el(px, 18.0, 4.0),
        None => icon(&icons::SEARCH, 16.0).color(l.foreground),
    };

    let (colour_name, colour_hex, _) = personal_space_colour_info(s);
    let colour_dot = el()
        .size(16.0, 16.0)
        .radius(8.0)
        .fill(color(&colour_hex));

    // Only show Imported row when a real import succeeded in this onboarding session.
    let imported_line = s.welcome.last_imported.and_then(|kind| {
        if let Some(ImportState::Done { bookmarks_only, .. }) = s.welcome.import_state.get(&kind) {
            let left = if *bookmarks_only { "Bookmarks from" } else { "Imported from" };
            Some(summary_line(
                l,
                "welcome-summary-imported",
                left,
                kind.short().to_string(),
                icons::brand_el(icons::browser_pixels(kind), 18.0, 4.0),
                line_py,
                true,
            ))
        } else {
            None
        }
    });

    let is_default = s.welcome.default_browser == DefaultBrowserStatus::IsDefault;
    let (default_name, default_icon): (String, El) = match &s.welcome.default_browser {
        DefaultBrowserStatus::Checking => ("Checking…".into(), el()),
        DefaultBrowserStatus::IsDefault => (
            "Lointain".into(),
            horizon::mark(l.foreground, 16.0),
        ),
        DefaultBrowserStatus::Other { current_name: Some(name) } => {
            let ic = match icons::browser_name_pixels(name) {
                Some(px) => icons::brand_el(px, 18.0, 4.0),
                None => icon(&icons::GLOBE, 16.0).color(l.muted_foreground),
            };
            (name.clone(), ic)
        }
        DefaultBrowserStatus::Other { current_name: None } => ("Not set".into(), icon(&icons::GLOBE, 16.0).color(l.muted_foreground)),
        DefaultBrowserStatus::NotBundled => ("Lointain.app required".into(), icon(&icons::GLOBE, 16.0).color(l.muted_foreground)),
    };

    let mut list = col()
        .w_full()
        .child(summary_line(l, "welcome-summary-search", "Search engine", engine_name, engine_icon, line_py, true))
        .child(summary_line(l, "welcome-summary-space", "Personal Space", colour_name, colour_dot, line_py, true));
    if let Some(imp) = imported_line {
        list = list.child(imp);
    }
    if s.config().agents.ask {
        let mark = crate::icons::agent_el(l, s.welcome.agent_is.name(), 18.0).opacity(if s.welcome.agent.ready() { 1.0 } else { 0.4 });
        list = list.child(summary_line(l, "welcome-summary-agent", "Your agent", agent_summary(&s.welcome.agent).into(), mark, line_py, true));
    }
    list = list.child(password_line(s, l, fit, line_py));
    list = list.child(summary_line(
        l,
        "welcome-summary-default",
        "Default browser",
        default_name,
        default_icon,
        line_py,
        false,
    ));

    let mut content = col()
        .w_full()
        .children(wizard::intro(fit, heading, subtitle))
        .child(list);

    if !is_default {
        let busy = s.welcome.default_busy;
        let btn_label = if busy { "Asking macOS…" } else { "Make Lointain default…" };
        let make_btn = Button::new(&buttons(l), btn_label)
            .disabled(busy)
            .press(|s: &mut State, tx: &mut rune::Tx| {
                request_default_browser(s);
                tx.animated();
            })
            .key("welcome-set-default")
            .label("Make Lointain default");

        let mut action_row = row()
            .w_full()
            .pt(if fit.short { 6.0 } else { 15.0 })
            .gap(8.0)
            .center_y()
            .child(make_btn);

        if s.welcome.default_browser == DefaultBrowserStatus::NotBundled {
            action_row = action_row.child(
                Button::new(&buttons(l), "System Settings…").quiet().press(|s: &mut State, tx: &mut rune::Tx| {
                    if s.dir.as_os_str() == "/nonexistent" {
                        s.welcome.default_feedback = Some((
                            "Preview only — System Settings is not opened in preview mode.".into(),
                            false,
                        ));
                    } else if let Err(e) = default_browser::open_system_settings() {
                        s.welcome.default_feedback = Some((e, true));
                    }
                    tx.animated();
                }).key("welcome-open-sys-settings").label("Open System Settings"),
            );
        }

        content = content.child(action_row);
    }

    if let Some((msg, is_err)) = &s.welcome.default_feedback {
        content = content.child(
            el().key("welcome-default-feedback")
                .w_full()
                .pt(8.0)
                .child(
                    text(msg.clone())
                        .font(l.font(13.0, 420.0))
                        .color(if *is_err { l.danger_tone().ink } else { l.muted_foreground })
                        .wrap()
                        .w_full(),
                ),
        );
    }

    content
}

/// Lointain saves no passwords by itself: which password manager to get, if any.
fn password_line(s: &State, l: &Look, fit: Fit, py: f32) -> El {
    let picked = s.welcome.password_manager;
    let options = PasswordManager::ALL.map(|m| (m.id(), m.name())).into_iter().chain([("none", "Not now")]);
    let pick = Segmented::new(l, "welcome-passwords").options(options).current(picked.map_or("none", |m| m.id())).pick(|s: &mut State, val, tx| {
        s.welcome.password_manager = PasswordManager::ALL.into_iter().find(|m| m.id() == val);
        tx.animated();
    });
    let note = match picked {
        Some(_) => "Opens in the Web Store next.",
        None => "Lointain leaves your passwords to one.",
    };
    col().key("welcome-summary-passwords").w_full().child(
        row()
            .w_full()
            // The control is taller than a line of words: the row stays the height of the others.
            .py((py - 5.0).max(3.0))
            .gap(10.0)
            .center_y()
            .child(
                col().grow(1.0).min_w(0.0).gap(1.0)
                    .child(text("Password manager").font(l.font(14.0, 450.0)).color(l.foreground))
                    .children((!fit.short).then(|| text(note).key("welcome-passwords-note").font(l.small()).color(l.muted_foreground).wrap())),
            )
            .child(pick),
    )
    .child(el().w_full().h(1.0).fill(l.border))
}

fn summary_line(l: &Look, key: &'static str, left: &str, right: String, badge: El, py: f32, divider: bool) -> El {
    let mut c = col().key(key).w_full().child(
        row()
            .w_full()
            .py(py)
            .gap(10.0)
            .center_y()
            .child(text(left.to_string()).font(l.font(14.0, 450.0)).color(l.foreground))
            .child(spacer())
            .child(text(right).font(l.font(14.0, 450.0)).color(l.foreground))
            .child(badge),
    );
    if divider {
        c = c.child(el().w_full().h(1.0).fill(l.border));
    }
    c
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
    if let Some(next) = steps(s).nth(step_at(s).0 + 1) {
        asset_far(next, l.deep);
    }

    let figure = preview_figure(s, l, fit, reveal_kind, e_scene, reduced_motion);

    // By day it has a haze over its sky, as on the website.
    let night = l.deep || s.welcome.step == Step::Ready;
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
        // Where a task is typed; and, once there is an agent, its answer.
        Step::Agent if s.welcome.agent_chosen && s.welcome.agent.ready() => asset_agent(crate::agent_task::agent(s), l.deep),
        Step::Agent => asset_command(l.deep),
        Step::Ready => asset_active(l.deep),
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
                let base = if s.welcome.demo == DemoView::Agent || s.welcome.step == Step::Agent { asset_agent(crate::agent_task::agent(s), l.deep) } else { asset_active(l.deep) };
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
