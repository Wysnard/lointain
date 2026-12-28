use lointain_ui::dropdown::{Choice, Dropdown};
use lointain_ui::button::Button;

use super::*;

// Local onboarding UI stroke glyphs matching the approved prototype.
static ARROW_LEFT: Icon = Icon::svg(
    "welcome-arrow-left",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M19 12H5.5M10.5 7L5.5 12l5 5"/></svg>"##,
);
static ARROW_RIGHT: Icon = Icon::svg(
    "welcome-arrow-right",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h13.5M13.5 7l5 5-5 5"/></svg>"##,
);

// ---- Responsive geometry ------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Layout {
    win_w: f32,
    compact_w: bool,  // 700..=860
    single_col: bool, // < 700
    short_h: bool,    // <= 650
    tiny_h: bool,     // <= 550
    left_frac: f32,
    right_frac: f32,
    section_px: f32,
    footer_h: f32,
    content_fixed_h: Option<f32>,
    panel_h: f32,
    fig_w: f32,
    fig_h: f32,
}

impl Layout {
    /// `tall`: the first step holds the agent's card too, so the slot every step shares is taller.
    fn compute(win_w: f32, win_h: f32, tall: bool) -> Self {
        let single_col = win_w < 700.0;
        let compact_w = (700.0..=860.0).contains(&win_w);
        let medium_w = win_w > 860.0 && win_w <= 1080.0;
        let short_h = win_h <= if tall { 720.0 } else { 650.0 };
        let tiny_h = win_h <= 550.0;

        let (left_frac, right_frac, section_px, fig_width_frac) = if single_col {
            (1.0, 0.0, (win_w * 0.05).clamp(16.0, 32.0), 0.0)
        } else if compact_w {
            (0.60, 0.40, 17.0, 0.94)
        } else if medium_w {
            (0.54, 0.46, (win_w * 0.03).max(20.0), 0.86)
        } else {
            (0.49, 0.51, (win_w * 0.05).clamp(30.0, 95.0), 0.86)
        };

        let footer_h = if short_h { 62.0 } else { 82.0 };
        let card_w = (win_w - 16.0).max(0.0);
        let card_h = (win_h - 42.0 - 8.0).max(0.0);
        let slot: f32 = if tall { 580.0 } else { 490.0 };
        let content_fixed_h = if short_h { None } else { Some(slot.min((card_h - footer_h).max(260.0))) };

        let right_col_w = card_w * right_frac;
        let panel_w = (right_col_w - 12.0).max(0.0);
        let panel_h = (card_h - 24.0).max(0.0);
        let max_fig_w = (panel_w * fig_width_frac).max(0.0);
        let max_fig_h = (panel_h - 24.0).max(0.0);
        let fig_w = if max_fig_w > 0.0 && max_fig_h > 0.0 {
            max_fig_w.min(max_fig_h * 1.25)
        } else {
            0.0
        };
        let fig_h = fig_w * 0.8;

        Self {
            win_w,
            compact_w,
            single_col,
            short_h,
            tiny_h,
            left_frac,
            right_frac,
            section_px,
            footer_h,
            content_fixed_h,
            panel_h,
            fig_w,
            fig_h,
        }
    }

    fn h1_size(&self) -> f32 {
        if self.short_h {
            30.0
        } else {
            (self.win_w * 0.031).clamp(33.0, 48.0)
        }
    }

    fn logo_size(&self) -> f32 {
        if self.tiny_h {
            40.0
        } else if self.short_h {
            46.0
        } else {
            76.0
        }
    }

    fn subtitle_size(&self) -> f32 {
        if self.short_h { 14.0 } else { 16.0 }
    }
}

// ---- View ---------------------------------------------------------------------------------------

pub fn view(s: &State, l: &Look, win_w: f32, win_h: f32, reduced_transparency: bool, reduced_motion: bool) -> El {
    s.welcome.reduced_motion.store(reduced_motion, Ordering::Relaxed);
    let lay = Layout::compute(win_w, win_h, s.config.agents.ask);
    let raw_glass = s.glass();
    let glass = if reduced_transparency { 0.0 } else { raw_glass.clamp(0.0, 1.0) };

    // Air Refined shell background: crisp neutral `#F3F3F2` in headless & default Grey,
    // native macOS Liquid Glass + subtle frame tint when running live.
    let mut root = col().key("welcome-root").w_full().h_full();
    root = if glass > 0.0 && rune::tooling::headless_run().is_none() {
        root.system_material(rune::SystemMaterial::Glass)
    } else {
        root.fill(tone(l, Role::Around, "#F3F3F2"))
    };
    if glass > 0.0 && rune::tooling::headless_run().is_none() {
        let tint_alpha = (1.0 - glass * 0.95).clamp(0.55, 1.0);
        let tint = mix_oklab(tone(l, Role::Around, "#F3F3F2"), l.wash, (glass * 0.35).min(0.25));
        root = root.child(el().w_full().h_full().fill(tint.alpha(tint_alpha)).absolute(0.0, 0.0).inert());
    }

    let header = top_header(s, l, lay);

    // Left column: fixed-height content slot + fixed-height footer so buttons NEVER move across steps.
    let article_body = match s.welcome.step {
        Step::Welcome => step_welcome(s, l, lay),
        Step::MakeItYours => step_make_it_yours(s, l, lay),
        Step::Agent => step_agent(s, l, lay),
        Step::Ready => step_ready(s, l, lay),
    };

    let mut article = col()
        .key("welcome-article")
        .w_full()
        .max_w(450.0)
        .px(5.0)
        .py(if lay.tiny_h {
            10.0
        } else if lay.short_h {
            15.0
        } else {
            12.0
        })
        .scroll(ScrollSpec::default())
        .child(article_body);

    article = match lay.content_fixed_h {
        Some(h) => article.h(h),
        None => article.grow(1.0).min_h(0.0),
    };

    let footer = step_footer(s, l, lay);

    let mut left_col = col()
        .key("welcome-left")
        .w(0.0)
        .min_w(0.0)
        .grow(lay.left_frac * 100.0)
        .h_full()
        .px(lay.section_px)
        .items_center();

    if !lay.short_h {
        left_col = left_col.child(el().grow(1.0));
    }
    left_col = left_col.child(article).child(footer);
    if !lay.short_h {
        left_col = left_col.child(el().grow(1.0));
    }

    let mut main_card = row()
        .key("welcome-card")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(12.0)
        .fill(l.page)
        .shadow(1.0, 6.0, tone(l, Role::CardShadow, "#00000018"))
        .clip_rounded(12.0)
        .child(left_col);

    if !lay.single_col {
        main_card = main_card.child(preview_panel(s, l, lay, reduced_motion));
    }

    let body = col().w_full().grow(1.0).min_h(0.0).px(8.0).pb(8.0).child(main_card);

    root.child(header).child(body)
}

// ---- Top bar (42px) -----------------------------------------------------------------------------

/// "Skip setup", and the empty room across from it that keeps the steps in the middle.
const SKIP_W: f32 = 92.0;
/// "Back", and its room on the first step, where there is no back.
const BACK_W: f32 = 100.0;

/// The look of its buttons. In the light they are a grey Space's, whichever colour is picked here.
fn buttons(l: &Look) -> Look {
    thread_local!(static AIR: Look = Look::new(&lointain_core::theme::Theme::default_theme(), "#C8C8C8"));
    if l.deep { l.clone() } else { AIR.with(Look::clone) }
}

/// The line that is picked, on the page.
fn picked(l: &Look) -> Color {
    if l.deep { l.surface } else { l.on_page(color("#F3F3F2")) }
}

/// What a colour of the welcome is for. The light one is written where it is used.
#[derive(Clone, Copy)]
enum Role {
    Ink,
    Muted,
    /// It worked.
    Good,
    Line,
    /// The window around the card.
    Around,
    /// A chip on the page.
    Card,
    /// A line that is pointed at.
    Lit,
    CardShadow,
    /// Behind the photograph, which is dimmed in the dark: the evening's light.
    Sky,
    PictureShadow,
}

/// `light`, and in the dark what stands for it.
fn tone(l: &Look, role: Role, light: &str) -> Color {
    if !l.deep {
        return color(light);
    }
    match role {
        Role::Ink => l.ink,
        Role::Muted => l.muted,
        Role::Good => l.good_ink(),
        Role::Line => l.line,
        Role::Around => l.frame,
        Role::Card => l.surface,
        Role::Lit => l.wash(0.05),
        Role::CardShadow => Color::BLACK.alpha(0.40),
        Role::Sky => l.page,
        Role::PictureShadow => Color::BLACK.alpha(0.55),
    }
}

fn top_header(s: &State, l: &Look, lay: Layout) -> El {
    let show_lines = lay.win_w > 550.0;

    let mut stepper = row().key("welcome-stepper").gap(10.0).center_y();
    for (idx, step) in Step::offered(s.config.agents.ask).enumerate() {
        if idx > 0 && show_lines {
            stepper = stepper.child(el().w(26.0).h(1.0).fill(tone(l, Role::Line, "#CCCCCC")));
        }
        let active = step == s.welcome.step;
        let item = row()
            .key(format!("welcome-step-{idx}"))
            .h(28.0)
            .px(6.0)
            .center_y()
            .radius(7.0)
            .hover_fill(tone(l, Role::Lit, "#00000009"))
            .cursor(Cursor::Pointer)
            .role("tab")
            .focusable(true)
            .focus_selected(active)
            .label(step.label())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| go_step(s, step, tx))
            .child(
                text(step.label())
                    .font(l.font(12.0, if active { 620.0 } else { 450.0 }))
                    .color(if active { tone(l, Role::Ink, "#171717") } else { l.quiet }),
            );
        stepper = stepper.child(item);
    }

    let skip_btn = Button::new(&buttons(l), "Skip setup").small().quiet().press(|s: &mut State, tx: &mut rune::Tx| {
        s.finish_welcome();
        tx.animated();
    }).key("welcome-skip").w(SKIP_W);

    // The left balance slot clears macOS traffic lights and keeps the stepper dead center.
    let left_slot = if lay.win_w > 550.0 { el().w(SKIP_W) } else { el().w(8.0) };

    row()
        .key("welcome-header")
        .w_full()
        .h(42.0)
        .px(18.0)
        .center_y()
        .window_drag()
        .child(left_slot)
        .child(spacer())
        .child(stepper)
        .child(spacer())
        .child(skip_btn)
}

// ---- Fixed footer (zero button movement across the steps) --------------------------------------

/// Whether setting the agent up is what the page asks for: its button is the black one, and Return's.
/// One that is here and says nothing of its sign-in may well work.
pub(super) fn agent_first(s: &State) -> bool {
    let setup = &s.welcome.agent;
    s.welcome.step == Step::Agent && !setup.waiting() && matches!(setup.found(), Some(Found::NotInstalled | Found::SignedOut))
}

fn step_footer(s: &State, l: &Look, lay: Layout) -> El {
    let step = s.welcome.step;
    let back_slot = match step.prev(s.config.agents.ask) {
        Some(prev) => Button::new(&buttons(l), "Back").large().icon(&ARROW_LEFT).press(move |s: &mut State, tx: &mut rune::Tx| go_step(s, prev, tx)).key("welcome-back").w(BACK_W),
        None => el().key("welcome-back-placeholder").w(BACK_W).h(42.0),
    };

    let is_finish = step == Step::Ready;
    // While the agent's step has something to do, that is the page's black button, not going on.
    let to_do = agent_first(s) || step == Step::Agent && s.welcome.agent.waiting();
    let next_label = match () {
        () if is_finish => "Start browsing",
        () if to_do && !s.welcome.agent.waiting() => "Set up later",
        () => "Continue",
    };
    let next_btn = Button::new(&buttons(l), next_label).large().primary_if(!to_do).trailing_icon(&ARROW_RIGHT).press(move |s: &mut State, tx: &mut rune::Tx| {
        if is_finish {
            s.finish_welcome();
            tx.animated();
        } else if let Some(next) = s.welcome.step.next(s.config.agents.ask) {
            go_step(s, next, tx);
        }
    }).key("welcome-next").w(166.0);

    col()
        .key("welcome-footer")
        .w_full()
        .max_w(450.0)
        .h(lay.footer_h)
        .child(el().w_full().h(1.0).fill(tone(l, Role::Line, "#E8E8E7")))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .px(5.0)
                .center_y()
                .child(back_slot)
                .child(spacer())
                .child(next_btn),
        )
}

// ---- Step 1: Welcome (interactive Command / Sidebar / Split demos) ------------------------------

fn step_welcome(s: &State, l: &Look, lay: Layout) -> El {
    let logo_sz = lay.logo_size();
    let h1_sz = lay.h1_size();
    let sub_sz = lay.subtitle_size();
    let bar_hint = {
        let h = s.keymap.hint("bar.open");
        if h.is_empty() { "⌘T".to_string() } else { h }
    };
    let bar_kbd = format_kbd_spaced(&bar_hint);

    let logo = el()
        .key("welcome-logo")
        .size(logo_sz, logo_sz)
        .pixels_fit(asset_beacon(), SurfaceFit::Fit);

    // With the agent's card, a short window has no room for the pictures' extras.
    let agent = s.config.agents.ask;
    let heading = text("Welcome to Lointain")
        .font(l.font(h1_sz, 520.0).tracking(-0.045 * h1_sz).lh(h1_sz * 1.09))
        .color(tone(l, Role::Ink, "#171717"))
        .wrap();

    let subtitle = text("Explore the browser before you set it up. Choose a feature to see it in action.")
        .font(l.font(sub_sz, 420.0).tracking(-0.01 * sub_sz).lh(sub_sz * 1.55))
        .color(tone(l, Role::Muted, "#646468"))
        .wrap()
        .w_full();

    let choice_py = if lay.tiny_h {
        8.0
    } else if lay.short_h {
        10.0
    } else {
        13.0
    };
    let choice_font = l.font(if lay.compact_w { 14.0 } else { 15.0 }, 520.0);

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
            .hover_fill(if active { picked(l) } else { tone(l, Role::Lit, "#00000009") })
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(active)
            .focusable(true)
            .focus_selected(active)
            .label(demo.title())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| select_demo(s, demo, tx))
            .child(match demo {
                // Its mark says which agent this is about: the words do not name it.
                DemoView::Agent => crate::icons::agent_el(l, lointain_core::claude_code::NAME, 20.0),
                _ => icon(glyph, 20.0).color(tone(l, Role::Ink, "#171717")),
            })
            .child(text(demo.title()).font(choice_font).color(tone(l, Role::Ink, "#171717")).grow(1.0).min_w(0.0).truncate());

        if demo == DemoView::Agent {
            btn = btn.child(key_chip(l, "⌥↵"));
            // Its whole statement is always on screen, in the body's ink: reading it and going
            // on is what accepts it, so none of it waits for a click or sits in small grey.
            let card = col()
                .key("welcome-agent-card")
                .w_full()
                .radius(9.0)
                .fill(if active { picked(l) } else { Color::TRANSPARENT })
                .border(1.0, tone(l, Role::Line, "#E4E4E3"))
                .child(btn.fill(Color::TRANSPARENT).hover_fill(Color::TRANSPARENT))
                .child(
                    el().w_full().pl(47.0).pr(14.0).pb(if lay.short_h { 8.0 } else { 12.0 }).child(
                        text(AGENT_STATEMENT)
                            .key("welcome-agent-statement")
                            .font(l.font(13.0, 440.0).lh(13.0 * 1.45))
                            .color(tone(l, Role::Ink, "#2B2B2E"))
                            .wrap()
                            .w_full(),
                    ),
                );
            choices = choices.child(el().w_full().pt(if lay.short_h { 4.0 } else { 8.0 }).child(card));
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
        .pt(if lay.tiny_h { 8.0 } else { 14.0 })
        .child(
            text(s.welcome.demo.tip(&bar_hint))
                .font(l.font(13.0, 420.0).lh(13.0 * 1.45))
                .color(tone(l, Role::Muted, "#68686C"))
                .wrap()
                .w_full(),
        );

    let mut content = col().w_full();
    if !(agent && lay.short_h) {
        content = content.child(el().pb(if lay.short_h { 9.0 } else if agent { 14.0 } else { 21.0 }).child(logo));
    }
    content = content.child(heading);
    if !(agent && lay.tiny_h) {
        content = content.child(
            el().w_full()
                .pt(if lay.short_h { 8.0 } else if agent { 10.0 } else { 13.0 })
                .pb(if lay.tiny_h {
                    10.0
                } else if lay.short_h {
                    10.0
                } else if agent {
                    16.0
                } else {
                    29.0
                })
                .child(subtitle),
        );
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
        .fill(tone(l, Role::Card, "#FFFFFF"))
        .border(1.0, tone(l, Role::Line, "#DDDDDD"))
        .child(text(keys.to_string()).font(l.font(12.5, 450.0)).color(tone(l, Role::Ink, "#171717")))
}

fn format_kbd_spaced(hint: &str) -> String {
    if hint == "⌘T" {
        "⌘ T".into()
    } else {
        hint.to_string()
    }
}

// ---- Step 2: Make it yours (real search, 7 swatches incl neutral Grey, optional real import) ----

fn step_make_it_yours(s: &State, l: &Look, lay: Layout) -> El {
    let h1_sz = lay.h1_size();
    let sub_sz = lay.subtitle_size();
    let row_py = if lay.tiny_h {
        8.0
    } else if lay.short_h {
        10.0
    } else {
        18.0
    };
    let label_font = l.font(if lay.compact_w { 14.0 } else { 15.0 }, 560.0);

    let heading = text("Make it yours")
        .font(l.font(h1_sz, 520.0).tracking(-0.045 * h1_sz).lh(h1_sz * 1.09))
        .color(tone(l, Role::Ink, "#171717"))
        .wrap();

    let subtitle = text("Choose how you search and give your Personal Space a colour. You can change both in Settings.")
        .font(l.font(sub_sz, 420.0).tracking(-0.01 * sub_sz).lh(sub_sz * 1.55))
        .color(tone(l, Role::Muted, "#646468"))
        .wrap()
        .w_full();

    // 1. Real Search Engine selector
    let cur_engine = s.config.search.name.clone();
    let ink = tone(l, Role::Ink, "#171717");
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
        .child(el().w_full().h(1.0).fill(tone(l, Role::Line, "#EEEEEE")))
        .child(
            row()
                .w_full()
                .py(row_py)
                .gap(8.0)
                .center_y()
                .child(text("Search engine").font(label_font).color(tone(l, Role::Ink, "#171717")))
                .child(spacer())
                .child(search_trigger),
        );

    // 2. Personal Space colour (7 swatches in SWATCH_ORDER: Grey neutral default first)
    let target_space = personal_space_id(s);
    let (cur_colour_name, _, _) = personal_space_colour_info(s);
    let sp_hue = s.b.space(target_space).map(|sp| sp.hue).unwrap_or(DEFAULT_SPACE_HUE);
    let sp_has_own = s.b.space(target_space).is_some_and(|sp| sp.color.is_some());

    let dot_sz = if lay.compact_w { 19.0 } else { 22.0 };
    let ring_pad = 3.0;
    let ring_sz = dot_sz + ring_pad * 2.0 + 3.2;
    let sw_gap = if lay.compact_w { 1.0 } else { 3.0 };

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
        let ring_color = if selected { tone(l, Role::Ink, "#333333") } else { Color::TRANSPARENT };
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
        .child(el().w_full().h(1.0).fill(tone(l, Role::Line, "#EEEEEE")))
        .child(
            row()
                .w_full()
                .py(row_py)
                .gap(8.0)
                .center_y()
                .child(
                    col()
                        .gap(4.0)
                        .child(text("Personal Space").font(label_font).color(tone(l, Role::Ink, "#171717")))
                        .child(text(cur_colour_name).key("welcome-colour-name").font(l.font(13.0, 420.0)).color(tone(l, Role::Muted, "#68686C"))),
                )
                .child(spacer())
                .child(swatches),
        )
        .child(
            text("Each Space has its own logins, so you can use different accounts on the same site.")
                .key("welcome-space-logins")
                .font(l.font(13.0, 420.0))
                .color(tone(l, Role::Muted, "#68686C"))
                .wrap()
                .w_full()
                .mb(row_py),
        );

    // 3. Optional real Bookmarks and history import
    let source = s.welcome.selected_source;
    let source_det = s.welcome.detected(source);
    let source_state = s.welcome.import_state.get(&source).cloned().unwrap_or(ImportState::Idle);
    let (note_text, note_color) = import_note_for(source, source_det, &source_state, s.welcome.scanned_browsers, l);

    let browsers = IMPORT_BROWSER_ORDER.iter().map(|&kind| {
        let missing = s.welcome.scanned_browsers && !s.welcome.detected(kind).is_none_or(|d| d.installed);
        Choice::new(kind.id(), kind.short())
            .note(if missing { "Not found" } else { "" })
            .mark(move || icons::brand_el(icons::browser_pixels(kind), 16.0, 4.0).opacity(if missing { 0.5 } else { 1.0 }))
    });
    let source_trigger = Dropdown::new(l, "welcome-browser", "Import from")
        .options(browsers)
        .current(source.id())
        .open(&s.open_menu)
        .pick(|s: &mut State| &mut s.open_menu, |s: &mut State, id, _| {
            if let Some(&kind) = IMPORT_BROWSER_ORDER.iter().find(|k| k.id() == id) {
                s.welcome.selected_source = kind;
                s.welcome.source_picked_by_user = true;
            }
        });

    let is_running = matches!(source_state, ImportState::Running);
    let is_done = matches!(source_state, ImportState::Done { .. });
    let can_import = !is_running && !is_done;
    let import_label = if is_running {
        "Importing…"
    } else if is_done {
        "Imported"
    } else {
        "Import"
    };
    let import = Button::new(l, import_label).disabled(!can_import);
    let import_btn = if is_done { import.icon(&icons::CHECK) } else { import }
        .press(move |s: &mut State, tx: &mut rune::Tx| {
            s.open_menu.close();
            start_import(s, source);
            tx.animated();
        })
        .label(format!("Import from {}", source.name()))
        .key("welcome-import-btn");

    let import_row = col()
        .w_full()
        .child(el().w_full().h(1.0).fill(tone(l, Role::Line, "#EEEEEE")))
        .child(
            row()
                .w_full()
                .py(row_py)
                .gap(8.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text("Bookmarks and history").font(label_font).color(tone(l, Role::Ink, "#171717")))
                        .child(
                            text(note_text)
                                .key("welcome-import-note")
                                .font(l.font(13.0, 420.0))
                                .color(note_color)
                                .wrap()
                                .w_full(),
                        ),
                )
                .child(row().gap(8.0).center_y().child(source_trigger).child(import_btn)),
        );

    col()
        .w_full()
        .child(heading)
        .child(
            el().w_full()
                .pt(if lay.short_h { 8.0 } else { 13.0 })
                .pb(if lay.tiny_h {
                    10.0
                } else if lay.short_h {
                    15.0
                } else {
                    29.0
                })
                .child(subtitle),
        )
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
        ImportState::Running => (format!("Importing from {}…", source.short()), tone(l, Role::Ink, "#171717")),
        ImportState::Done { summary, unread, .. } if !unread.is_empty() => {
            let got = if unread.contains(&"history") {
                format!("{} bookmarks", summary.bookmarks_added)
            } else {
                format!("{} history", summary.history_added)
            };
            (format!("Imported {got} · {} could not be read", unread.join(" and ")), l.danger_tone().ink)
        }
        ImportState::Done { summary, bookmarks_only, .. } => {
            let text = if *bookmarks_only {
                format!("Imported {} bookmarks from {}", summary.bookmarks_added, source.short())
            } else {
                format!(
                    "Imported {} bookmarks · {} history",
                    summary.bookmarks_added, summary.history_added
                )
            };
            (text, tone(l, Role::Good, "#1F6E43"))
        }
        ImportState::Failed(err) => (err.clone(), l.danger_tone().ink),
        ImportState::Idle => {
            if let Some(d) = det {
                if !d.installed {
                    ("Not found on this Mac".into(), tone(l, Role::Muted, "#68686C"))
                } else if d.needs_permission {
                    ("Choose a bookmarks file".into(), tone(l, Role::Muted, "#68686C"))
                } else {
                    ("Optional import".into(), tone(l, Role::Muted, "#68686C"))
                }
            } else if !scanned {
                ("Optional import".into(), tone(l, Role::Muted, "#68686C"))
            } else {
                ("Not found on this Mac".into(), tone(l, Role::Muted, "#68686C"))
            }
        }
    }
}

// ---- Step 3: Your agent (is it here, is it signed in, and the one thing left to do) --------------

fn step_agent(s: &State, l: &Look, lay: Layout) -> El {
    let h1_sz = lay.h1_size();
    let sub_sz = lay.subtitle_size();
    let row_py = if lay.tiny_h {
        8.0
    } else if lay.short_h {
        10.0
    } else {
        18.0
    };
    let label_font = l.font(if lay.compact_w { 14.0 } else { 15.0 }, 560.0);
    let note_font = l.font(13.0, 420.0).lh(13.0 * 1.45);
    let grey = tone(l, Role::Muted, "#68686C");
    let setup = &s.welcome.agent;
    let (found, ready, waiting) = (setup.found(), setup.ready(), setup.waiting());

    let heading = text(if ready { "Your agent is ready" } else if found.is_none() { "Your agent" } else { "Set up your agent" })
        .key("welcome-setup-title")
        .role("status")
        .font(l.font(h1_sz, 520.0).tracking(-0.045 * h1_sz).lh(h1_sz * 1.09))
        .color(tone(l, Role::Ink, "#171717"))
        .wrap();
    let subtitle = text(if ready {
        "It works beside you in your Space while you browse, and is told to ask before it pays, books or sends."
    } else {
        AGENT_NEEDS
    })
        .font(l.font(sub_sz, 420.0).tracking(-0.01 * sub_sz).lh(sub_sz * 1.55))
        .color(tone(l, Role::Muted, "#646468"))
        .wrap()
        .w_full();

    let line = |key: &'static str, label: &str, note: &str, end: Option<El>| {
        col().key(key).w_full().child(el().w_full().h(1.0).fill(tone(l, Role::Line, "#EEEEEE"))).child(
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
                        .child(text(label.to_string()).font(label_font.clone()).color(tone(l, Role::Ink, "#171717")))
                        .child(text(note.to_string()).key(format!("{key}-note")).font(note_font.clone()).color(grey).wrap().w_full()),
                )
                .children(end),
        )
    };
    // One button in one place: it does whatever is left, and the words under it say what.
    let end = match found {
        None => None,
        Some(Found::Ready) => Some(icon(&icons::CHECK, 18.0).color(l.good_ink()).label("Done")),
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
    let note = agent_note(setup);
    let program = line("welcome-setup-program", "Claude Code", note, end);

    // What happens now, in one place whatever the state.
    let mut say = agent_say(s).to_string();
    if s.welcome.agent_trouble.is_none() && !waiting && matches!(found, Some(Found::NotInstalled | Found::SignedOut)) {
        say.push_str(" To do it later, type “Welcome” in ⌘T.");
    }
    let trouble = s.welcome.agent_trouble.is_some();
    // Terminal would not open: the page that says how, in a tab of the browser itself.
    let by_hand = (trouble && found == Some(Found::NotInstalled)).then(|| {
        Button::new(&buttons(l), "Read how")
            .press(|s: &mut State, tx: &mut rune::Tx| {
                s.finish_welcome();
                crate::agent_task::get_claude(s);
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
            .color(if trouble { l.danger_tone().ink } else if waiting { tone(l, Role::Ink, "#171717") } else { grey })
            .wrap()
            .grow(1.0)
            .min_w(0.0),
    )
    .children(by_hand);

    // Ready, the last row is what to do with it.
    let last = if ready {
        let bar = s.keymap.hint("bar.open");
        let bar = format_kbd_spaced(if bar.is_empty() { "⌘T" } else { &bar });
        let keys = row().gap(6.0).center_y().shrink_by(0.0).child(key_chip(l, &bar)).child(key_chip(l, "⌥↵"));
        line("welcome-setup-try", "Give it a task", "Open the bar, type it, then hand it over", Some(keys))
    } else {
        col().w_full().child(el().w_full().h(1.0).fill(tone(l, Role::Line, "#EEEEEE"))).child(foot)
    };

    col()
        .key("welcome-setup")
        .w_full()
        .child(heading)
        .child(
            el().w_full()
                .pt(if lay.short_h { 8.0 } else { 13.0 })
                .pb(if lay.tiny_h {
                    10.0
                } else if lay.short_h {
                    15.0
                } else {
                    29.0
                })
                .child(subtitle),
        )
        .child(program)
        .child(last)
}

/// What the agent is, said wherever it can be set up: before anything is installed.
pub(crate) const AGENT_NEEDS: &str = "Lointain works with Claude Code, by Anthropic. It runs on your Mac and needs a paid Claude account.";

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
    match setup.need() {
        Some(_) if setup.found() == Some(Found::Unsure) => "You can try a task already. If your agent does not start, set it up here.",
        Some(Need::Install) => "Terminal opens, asks before it installs anything, then signs you in.",
        Some(Need::SignIn) => "Terminal opens and Claude Code signs you in. Lointain never sees your login.",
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

fn step_ready(s: &State, l: &Look, lay: Layout) -> El {
    let h1_sz = lay.h1_size();
    let sub_sz = lay.subtitle_size();
    let line_py = if lay.tiny_h {
        8.0
    } else if lay.short_h {
        10.0
    } else {
        15.0
    };

    let heading = text("Ready to browse")
        .font(l.font(h1_sz, 520.0).tracking(-0.045 * h1_sz).lh(h1_sz * 1.09))
        .color(tone(l, Role::Ink, "#171717"))
        .wrap();

    let subtitle = text("Here’s your setup. Make Lointain your default if you’d like links from other apps to open here.")
        .font(l.font(sub_sz, 420.0).tracking(-0.01 * sub_sz).lh(sub_sz * 1.55))
        .color(tone(l, Role::Muted, "#646468"))
        .wrap()
        .w_full();

    let engine_name = s.config.search.name.clone();
    let engine_icon = match icons::site_pixels(&engine_name) {
        Some(px) => icons::brand_el(px, 18.0, 4.0),
        None => icon(&icons::SEARCH, 16.0).color(tone(l, Role::Ink, "#171717")),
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
            el().size(18.0, 18.0).radius(4.0).pixels_fit(asset_beacon(), SurfaceFit::Fit),
        ),
        DefaultBrowserStatus::Other { current_name: Some(name) } => {
            let ic = match icons::browser_name_pixels(name) {
                Some(px) => icons::brand_el(px, 18.0, 4.0),
                None => icon(&icons::GLOBE, 16.0).color(tone(l, Role::Muted, "#68686C")),
            };
            (name.clone(), ic)
        }
        DefaultBrowserStatus::Other { current_name: None } => ("Not set".into(), icon(&icons::GLOBE, 16.0).color(tone(l, Role::Muted, "#68686C"))),
        DefaultBrowserStatus::NotBundled => ("Lointain.app required".into(), icon(&icons::GLOBE, 16.0).color(tone(l, Role::Muted, "#68686C"))),
    };

    let mut list = col()
        .w_full()
        .child(summary_line(l, "welcome-summary-search", "Search engine", engine_name, engine_icon, line_py, true))
        .child(summary_line(l, "welcome-summary-space", "Personal Space", colour_name, colour_dot, line_py, true));
    if let Some(imp) = imported_line {
        list = list.child(imp);
    }
    if s.config.agents.ask {
        let mark = crate::icons::agent_el(l, lointain_core::claude_code::NAME, 18.0).opacity(if s.welcome.agent.ready() { 1.0 } else { 0.4 });
        list = list.child(summary_line(l, "welcome-summary-agent", "Your agent", agent_summary(&s.welcome.agent).into(), mark, line_py, true));
    }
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
        .child(heading)
        .child(
            el().w_full()
                .pt(if lay.short_h { 8.0 } else { 13.0 })
                .pb(if lay.tiny_h {
                    10.0
                } else if lay.short_h {
                    15.0
                } else {
                    29.0
                })
                .child(subtitle),
        )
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
            .pt(if lay.short_h { 6.0 } else { 15.0 })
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
                        .color(if *is_err { l.danger_tone().ink } else { tone(l, Role::Muted, "#68686C") })
                        .wrap()
                        .w_full(),
                ),
        );
    }

    content
}

fn summary_line(l: &Look, key: &'static str, left: &str, right: String, badge: El, py: f32, divider: bool) -> El {
    let mut c = col().key(key).w_full().child(
        row()
            .w_full()
            .py(py)
            .gap(10.0)
            .center_y()
            .child(text(left.to_string()).font(l.font(14.0, 450.0)).color(tone(l, Role::Ink, "#171717")))
            .child(spacer())
            .child(text(right).font(l.font(14.0, 450.0)).color(tone(l, Role::Ink, "#171717")))
            .child(badge),
    );
    if divider {
        c = c.child(el().w_full().h(1.0).fill(tone(l, Role::Line, "#EEEEEE")));
    }
    c
}

// ---- Right photographic Alps panel & animated preview card --------------------------------------

fn preview_panel(s: &State, l: &Look, lay: Layout, reduced_motion: bool) -> El {
    let (e_scene, e_alps) = if reduced_motion { (1.0, 1.0) } else { s.welcome.current_reveal_progress() };
    let reveal_kind = if reduced_motion { None } else { s.welcome.reveal.map(|r| r.kind) };

    // Subtle Alps parallax over 400ms (`scale(1.022) translateY(0.55%)` -> `none`).
    let alps_scale = 1.0 + 0.022 * (1.0 - e_alps);
    let alps_dy = lay.panel_h * 0.0055 * (1.0 - e_alps);

    let alps_layer = el()
        .key("welcome-alps")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .transition(Transition::none())
        .instant_changes()
        .scale(alps_scale)
        .offset(0.0, alps_dy)
        .inert()
        .pixels_fit(asset_alps(), SurfaceFit::Fill)
        .opacity(if l.deep { 0.42 } else { 1.0 });

    let figure = preview_figure(s, l, lay, reveal_kind, e_scene, reduced_motion);

    let panel = col()
        .key("welcome-preview-panel")
        .w_full()
        .h_full()
        .radius(9.0)
        .clip_rounded(9.0)
        .gradient(tone(l, Role::Sky, "#E6EDF3"), tone(l, Role::Sky, "#FAF6EE"))
        .center()
        .child(alps_layer)
        // The photograph takes the Space's colour in the dark, as the rest of the screen does.
        .child(if l.deep { el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).inert().fill(l.wash.alpha(0.45)) } else { el() })
        .child(figure);

    col()
        .w(0.0)
        .min_w(0.0)
        .grow(lay.right_frac * 100.0)
        .h_full()
        .pt(12.0)
        .pr(12.0)
        .pb(12.0)
        .child(panel)
}

fn preview_figure(s: &State, l: &Look, lay: Layout, reveal_kind: Option<RevealKind>, e: f32, reduced_motion: bool) -> El {
    let fig_w = lay.fig_w;
    let fig_h = lay.fig_h;
    if fig_w <= 1.0 || fig_h <= 1.0 {
        return el();
    }

    let target_px = match s.welcome.step {
        Step::Welcome => match s.welcome.demo {
            DemoView::Command => asset_command(l.deep),
            DemoView::Sidebar => asset_active(l.deep),
            DemoView::Split => asset_split(l.deep),
            DemoView::Agent => asset_agent(l.deep),
        },
        Step::MakeItYours => asset_personal(l.deep),
        // Where a task is typed; and, once there is an agent, its answer.
        Step::Agent if s.welcome.agent.ready() => asset_agent(l.deep),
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
        .fill(tone(l, Role::Around, "#F3F3F2"))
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
                let base = if s.welcome.demo == DemoView::Agent || s.welcome.step == Step::Agent { asset_agent(l.deep) } else { asset_active(l.deep) };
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
        .shadow(26.0, 65.0, tone(l, Role::PictureShadow, "#17212D42"))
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
