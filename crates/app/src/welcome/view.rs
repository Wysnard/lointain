use super::*;

// Local onboarding UI stroke glyphs matching the approved prototype.
static CHEVRON_DOWN: Icon = Icon::svg(
    "welcome-chevron-down",
    r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6.5 9.5L12 15l5.5-5.5"/></svg>"##,
);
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
    win_h: f32,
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
            win_h,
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
        root.fill(color("#F3F3F2"))
    };
    if glass > 0.0 && rune::tooling::headless_run().is_none() {
        let tint_alpha = (1.0 - glass * 0.95).clamp(0.55, 1.0);
        let tint = mix_oklab(color("#F3F3F2"), l.wash, (glass * 0.35).min(0.25));
        root = root.child(el().w_full().h_full().fill(tint.alpha(tint_alpha)).absolute(0.0, 0.0).inert());
    }

    let header = top_header(s, l, lay);

    // Left column: fixed-height content slot + fixed-height footer so buttons NEVER move across steps.
    let article_body = match s.welcome.step {
        Step::Welcome => step_welcome(s, l, lay),
        Step::MakeItYours => step_make_it_yours(s, l, lay),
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
        .fill(Color::WHITE)
        .shadow(1.0, 6.0, color("#00000018"))
        .clip_rounded(12.0)
        .child(left_col);

    if !lay.single_col {
        main_card = main_card.child(preview_panel(s, lay, reduced_motion));
    }

    // Anchored dropdown overlay rendered on top of main_card so it never shifts the fixed footer
    // or gets clipped by the scroll container.
    if let Some(dd) = s.welcome.open_dropdown {
        main_card = main_card.child(dropdown_overlay(s, l, lay, dd));
    }

    let body = col().w_full().grow(1.0).min_h(0.0).px(8.0).pb(8.0).child(main_card);

    root.child(header).child(body)
}

// ---- Top bar (42px) -----------------------------------------------------------------------------

fn top_header(s: &State, l: &Look, lay: Layout) -> El {
    let cur = s.welcome.step.index();
    let show_lines = lay.win_w > 550.0;

    let mut stepper = row().key("welcome-stepper").gap(10.0).center_y();
    for (idx, step) in Step::ALL.into_iter().enumerate() {
        if idx > 0 && show_lines {
            stepper = stepper.child(el().w(26.0).h(1.0).fill(color("#CCCCCC")));
        }
        let active = idx == cur;
        let item = row()
            .key(format!("welcome-step-{idx}"))
            .h(28.0)
            .px(6.0)
            .center_y()
            .radius(7.0)
            .hover_fill(color("#00000009"))
            .cursor(Cursor::Pointer)
            .role("tab")
            .focusable(true)
            .focus_selected(active)
            .label(step.label())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| go_step(s, step, tx))
            .child(
                text(step.label())
                    .font(l.font(12.0, if active { 620.0 } else { 450.0 }))
                    .color(if active { color("#171717") } else { color("#767676") }),
            );
        stepper = stepper.child(item);
    }

    let skip_btn = row()
        .key("welcome-skip")
        .w(80.0)
        .h(30.0)
        .center()
        .radius(9.0)
        .hover_fill(color("#00000009"))
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .label("Skip setup")
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.finish_welcome();
            tx.animated();
        })
        .child(text("Skip setup").font(l.font(13.0, 520.0)).color(color("#555555")));

    // 80px left balance slot clears macOS traffic lights and keeps the 3-step stepper dead center.
    let left_slot = if lay.win_w > 550.0 { el().w(80.0) } else { el().w(8.0) };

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

// ---- Fixed footer (zero button movement across steps 1..3) --------------------------------------

fn step_footer(s: &State, l: &Look, lay: Layout) -> El {
    let step = s.welcome.step;
    let back_slot = match step.prev() {
        Some(prev) => row()
            .key("welcome-back")
            .w(90.0)
            .h(42.0)
            .gap(7.0)
            .center()
            .radius(9.0)
            .border(1.0, color("#DEDEDE"))
            .hover_fill(color("#00000009"))
            .cursor(Cursor::Pointer)
            .role("button")
            .focusable(true)
            .label("Back")
            .on_press(move |s: &mut State, tx: &mut rune::Tx| go_step(s, prev, tx))
            .child(icon(&ARROW_LEFT, 14.0).color(color("#171717")))
            .child(text("Back").font(l.font(14.0, 520.0)).color(color("#171717"))),
        None => el().key("welcome-back-placeholder").w(90.0).h(42.0),
    };

    let is_finish = step == Step::Ready;
    let next_label = if is_finish { "Start browsing" } else { "Continue" };
    let next_btn = row()
        .key("welcome-next")
        .w(166.0)
        .h(42.0)
        .gap(8.0)
        .center()
        .radius(9.0)
        .fill(color("#191919"))
        .hover_fill(color("#333333"))
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .label(next_label)
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            if is_finish {
                s.finish_welcome();
                tx.animated();
            } else if let Some(next) = s.welcome.step.next() {
                go_step(s, next, tx);
            }
        })
        .child(text(next_label).font(l.font(14.0, 550.0)).color(Color::WHITE))
        .child(icon(&ARROW_RIGHT, 15.0).color(Color::WHITE));

    col()
        .key("welcome-footer")
        .w_full()
        .max_w(450.0)
        .h(lay.footer_h)
        .child(el().w_full().h(1.0).fill(color("#E8E8E7")))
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
        .color(color("#171717"))
        .wrap();

    let subtitle = text("Explore the browser before you set it up. Choose a feature to see it in action.")
        .font(l.font(sub_sz, 420.0).tracking(-0.01 * sub_sz).lh(sub_sz * 1.55))
        .color(color("#646468"))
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
            .fill(if active { color("#F3F3F2") } else { Color::TRANSPARENT })
            .hover_fill(if active { color("#F3F3F2") } else { color("#00000009") })
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(active)
            .focusable(true)
            .focus_selected(active)
            .label(demo.title())
            .on_press(move |s: &mut State, tx: &mut rune::Tx| select_demo(s, demo, tx))
            .child(icon(glyph, 20.0).color(color("#171717")))
            .child(text(demo.title()).font(choice_font).color(color("#171717")).grow(1.0).min_w(0.0).truncate());

        if demo == DemoView::Agent {
            btn = btn.child(key_chip(l, "⌥↵"));
            // Its whole statement is always on screen, in the body's ink: reading it and going
            // on is what accepts it, so none of it waits for a click or sits in small grey.
            let card = col()
                .key("welcome-agent-card")
                .w_full()
                .radius(9.0)
                .fill(if active { color("#F3F3F2") } else { Color::TRANSPARENT })
                .border(1.0, color("#E4E4E3"))
                .child(btn.fill(Color::TRANSPARENT).hover_fill(Color::TRANSPARENT))
                .child(
                    el().w_full().pl(47.0).pr(14.0).pb(if lay.short_h { 8.0 } else { 12.0 }).child(
                        text(AGENT_STATEMENT)
                            .key("welcome-agent-statement")
                            .font(l.font(13.0, 440.0).lh(13.0 * 1.45))
                            .color(color("#2B2B2E"))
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
                .color(color("#68686C"))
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
        .fill(Color::WHITE)
        .border(1.0, color("#DDDDDD"))
        .child(text(keys.to_string()).font(l.font(12.5, 450.0)).color(color("#171717")))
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
    let ctrl_px = if lay.compact_w { 8.0 } else { 12.0 };

    let heading = text("Make it yours")
        .font(l.font(h1_sz, 520.0).tracking(-0.045 * h1_sz).lh(h1_sz * 1.09))
        .color(color("#171717"))
        .wrap();

    let subtitle = text("Choose how you search and give your Personal Space a colour. You can change both in Settings.")
        .font(l.font(sub_sz, 420.0).tracking(-0.01 * sub_sz).lh(sub_sz * 1.55))
        .color(color("#646468"))
        .wrap()
        .w_full();

    // 1. Real Search Engine selector
    let cur_engine = s.config.search.name.clone();
    let engine_icon = match icons::site_pixels(&cur_engine) {
        Some(px) => icons::brand_el(px, 18.0, 4.0),
        None => icon(&icons::SEARCH, 16.0).color(color("#171717")),
    };
    let search_open = s.welcome.open_dropdown == Some(Dropdown::Search);
    let search_trigger = row()
        .key("welcome-search-picker")
        .h(37.0)
        .px(ctrl_px)
        .gap(7.0)
        .center_y()
        .radius(8.0)
        .fill(if search_open { color("#F3F3F2") } else { Color::WHITE })
        .hover_fill(color("#00000009"))
        .border(1.0, if search_open { color("#486987") } else { color("#DEDEDE") })
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .label(format!("Search engine: {cur_engine}"))
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            if s.welcome.open_dropdown == Some(Dropdown::Search) {
                s.welcome.open_dropdown = None;
            } else {
                s.welcome.dropdown_sel = SEARCH_PRESETS
                    .iter()
                    .position(|p| p.name.eq_ignore_ascii_case(&s.config.search.name))
                    .unwrap_or(0);
                s.welcome.open_dropdown = Some(Dropdown::Search);
            }
            tx.animated();
        })
        .child(engine_icon)
        .child(text(cur_engine).font(l.font(13.0, 500.0)).color(color("#171717")))
        .child(icon(&CHEVRON_DOWN, 13.0).color(color("#555555")));

    let search_row = col()
        .w_full()
        .child(el().w_full().h(1.0).fill(color("#EEEEEE")))
        .child(
            row()
                .w_full()
                .py(row_py)
                .gap(8.0)
                .center_y()
                .child(text("Search engine").font(label_font).color(color("#171717")))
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
        let ring_color = if selected { color("#333333") } else { Color::TRANSPARENT };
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
        .child(el().w_full().h(1.0).fill(color("#EEEEEE")))
        .child(
            row()
                .w_full()
                .py(row_py)
                .gap(8.0)
                .center_y()
                .child(
                    col()
                        .gap(4.0)
                        .child(text("Personal Space").font(label_font).color(color("#171717")))
                        .child(text(cur_colour_name).key("welcome-colour-name").font(l.font(13.0, 420.0)).color(color("#68686C"))),
                )
                .child(spacer())
                .child(swatches),
        )
        .child(
            text("Each Space has its own logins, so you can use different accounts on the same site.")
                .key("welcome-space-logins")
                .font(l.font(13.0, 420.0))
                .color(color("#68686C"))
                .wrap()
                .w_full()
                .mb(row_py),
        );

    // 3. Optional real Bookmarks and history import
    let source = s.welcome.selected_source;
    let source_det = s.welcome.detected(source);
    let source_state = s.welcome.import_state.get(&source).cloned().unwrap_or(ImportState::Idle);
    let (note_text, note_color) = import_note_for(source, source_det, &source_state, s.welcome.scanned_browsers, l);

    let source_open = s.welcome.open_dropdown == Some(Dropdown::Source);
    let source_trigger = row()
        .key("welcome-source-picker")
        .h(37.0)
        .px(ctrl_px)
        .gap(7.0)
        .center_y()
        .radius(8.0)
        .fill(if source_open { color("#F3F3F2") } else { Color::WHITE })
        .hover_fill(color("#00000009"))
        .border(1.0, if source_open { color("#486987") } else { color("#DEDEDE") })
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .label(format!("Import from: {}", source.short()))
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            if s.welcome.open_dropdown == Some(Dropdown::Source) {
                s.welcome.open_dropdown = None;
            } else {
                s.welcome.dropdown_sel = IMPORT_BROWSER_ORDER
                    .iter()
                    .position(|&k| k == s.welcome.selected_source)
                    .unwrap_or(0);
                s.welcome.open_dropdown = Some(Dropdown::Source);
            }
            tx.animated();
        })
        .child(icons::brand_el(icons::browser_pixels(source), 18.0, 4.0))
        .child(text(source.short().to_string()).font(l.font(13.0, 500.0)).color(color("#171717")))
        .child(icon(&CHEVRON_DOWN, 13.0).color(color("#555555")));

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
    let mut import_btn = row()
        .key("welcome-import-btn")
        .h(37.0)
        .px(ctrl_px)
        .gap(6.0)
        .center()
        .radius(8.0)
        .border(1.0, if is_done { color("#8CCB9B") } else { color("#DEDEDE") })
        .fill(if is_done { color("#F2FAF4") } else { Color::WHITE })
        .role("button")
        .focusable(can_import)
        .aria_disabled(!can_import)
        .label(format!("Import from {}", source.name()))
        .child(text(import_label).font(l.font(13.0, 520.0)).color(if is_done {
            color("#1F6E43")
        } else if is_running {
            color("#68686C")
        } else {
            color("#171717")
        }));
    if can_import {
        import_btn = import_btn
            .hover_fill(color("#00000009"))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                s.welcome.open_dropdown = None;
                start_import(s, source);
                tx.animated();
            });
    }

    let import_row = col()
        .w_full()
        .child(el().w_full().h(1.0).fill(color("#EEEEEE")))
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
                        .child(text("Bookmarks and history").font(label_font).color(color("#171717")))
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
        ImportState::Running => (format!("Importing from {}…", source.short()), color("#171717")),
        ImportState::Done { summary, bookmarks_only } => {
            let text = if *bookmarks_only {
                format!("Imported {} bookmarks from {}", summary.bookmarks_added, source.short())
            } else {
                format!(
                    "Imported {} bookmarks · {} history",
                    summary.bookmarks_added, summary.history_added
                )
            };
            (text, color("#1F6E43"))
        }
        ImportState::Failed(err) => (err.clone(), l.danger_tone().ink),
        ImportState::Idle => {
            if let Some(d) = det {
                if !d.installed {
                    ("Not found on this Mac".into(), color("#68686C"))
                } else if d.needs_permission {
                    ("Choose a bookmarks file".into(), color("#68686C"))
                } else {
                    ("Optional import".into(), color("#68686C"))
                }
            } else if !scanned {
                ("Optional import".into(), color("#68686C"))
            } else {
                ("Not found on this Mac".into(), color("#68686C"))
            }
        }
    }
}

// ---- Dropdown popover overlay (Step 2 search engine & import source) ----------------------------

fn dropdown_overlay(s: &State, l: &Look, lay: Layout, dd: Dropdown) -> El {
    // Position the floating menu inside the left column aligned cleanly with the right edge of
    // the 450px content track, never shifting the fixed footer.
    let left_col_w = (lay.win_w - 16.0) * lay.left_frac;
    let inner_w = (left_col_w - lay.section_px * 2.0).min(450.0).max(200.0);
    let content_left = (left_col_w - inner_w) * 0.5;
    let menu_w = 210.0f32.min(inner_w);
    let menu_x = (content_left + inner_w - menu_w - 5.0).max(12.0);
    let card_h = (lay.win_h - 50.0).max(200.0);
    let article_top = match lay.content_fixed_h {
        Some(h) => ((card_h - h - lay.footer_h) * 0.5).max(8.0),
        None => 8.0,
    };
    let menu_y = match dd {
        Dropdown::Search => (article_top + if lay.short_h { 130.0 } else { 196.0 }).min(card_h - 240.0).max(12.0),
        Dropdown::Source => (article_top + if lay.short_h { 145.0 } else { 215.0 }).min(card_h - 220.0).max(12.0),
    };

    let mut menu = col()
        .key(match dd {
            Dropdown::Search => "welcome-search-menu",
            Dropdown::Source => "welcome-source-menu",
        })
        .role("listbox")
        .label(match dd {
            Dropdown::Search => "Search engines",
            Dropdown::Source => "Import browsers",
        })
        .absolute(menu_x, menu_y)
        .w(menu_w)
        .padding(5.0)
        .gap(2.0)
        .radius(10.0)
        .fill(Color::WHITE)
        .border(1.0, color("#DEDEDE"))
        .shadow(10.0, 28.0, color("#00000024"));

    match dd {
        Dropdown::Search => {
            for (idx, preset) in SEARCH_PRESETS.iter().enumerate() {
                let active = s.config.search.name.eq_ignore_ascii_case(preset.name);
                let highlighted = s.welcome.dropdown_sel == idx;
                let name = preset.name;
                let url = preset.url;
                let mark = match icons::site_pixels(name) {
                    Some(px) => icons::brand_el(px, 16.0, 4.0),
                    None => icon(&icons::SEARCH, 15.0).color(color("#171717")),
                };
                let mut item = row()
                    .key(format!("welcome-search-{}", name.to_ascii_lowercase()))
                    .w_full()
                    .h(32.0)
                    .px(9.0)
                    .gap(8.0)
                    .center_y()
                    .radius(7.0)
                    .fill(if highlighted { color("#F3F3F2") } else { Color::TRANSPARENT })
                    .hover_fill(color("#F3F3F2"))
                    .cursor(Cursor::Pointer)
                    .role("option")
                    .focusable(true)
                    .checked(active)
                    .label(name)
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        crate::settings::select_search_preset(s, name, url);
                        s.welcome.open_dropdown = None;
                        tx.animated();
                    })
                    .child(mark)
                    .child(text(name).font(l.font(13.0, if active { 600.0 } else { 460.0 })).color(color("#171717")).grow(1.0));
                if active {
                    item = item.child(icon(&icons::CHECK, 13.0).color(color("#171717")));
                }
                menu = menu.child(item);
            }
        }
        Dropdown::Source => {
            for (idx, &kind) in IMPORT_BROWSER_ORDER.iter().enumerate() {
                let active = s.welcome.selected_source == kind;
                let highlighted = s.welcome.dropdown_sel == idx;
                let installed = s.welcome.detected(kind).map(|d| d.installed).unwrap_or(true);
                let mut item = row()
                    .key(format!("welcome-browser-{}", kind.id()))
                    .w_full()
                    .h(32.0)
                    .px(9.0)
                    .gap(8.0)
                    .center_y()
                    .radius(7.0)
                    .fill(if highlighted { color("#F3F3F2") } else { Color::TRANSPARENT })
                    .hover_fill(color("#F3F3F2"))
                    .cursor(Cursor::Pointer)
                    .role("option")
                    .focusable(true)
                    .checked(active)
                    .label(kind.name())
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        s.welcome.selected_source = kind;
                        s.welcome.source_picked_by_user = true;
                        s.welcome.open_dropdown = None;
                        tx.animated();
                    })
                    .child(icons::brand_el(icons::browser_pixels(kind), 16.0, 4.0).opacity(if installed { 1.0 } else { 0.5 }))
                    .child(
                        text(kind.short())
                            .font(l.font(13.0, if active { 600.0 } else { 460.0 }))
                            .color(if installed { color("#171717") } else { color("#68686C") })
                            .grow(1.0),
                    );
                if !installed && s.welcome.scanned_browsers {
                    item = item.child(text("Not found").font(l.font(11.0, 450.0)).color(color("#767676")));
                } else if active {
                    item = item.child(icon(&icons::CHECK, 13.0).color(color("#171717")));
                }
                menu = menu.child(item);
            }
        }
    }

    // Transparent dismiss backdrop behind the menu so clicking anywhere outside closes it cleanly.
    el().key("welcome-dropdown-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .on_press(|s: &mut State, tx: &mut rune::Tx| {
            s.welcome.open_dropdown = None;
            tx.animated();
        })
        .child(menu)
}

// ---- Step 3: Ready to browse (real setup summary + explicit native default browser action) ------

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
        .color(color("#171717"))
        .wrap();

    let subtitle = text("Here’s your setup. Make Lointain your default if you’d like links from other apps to open here.")
        .font(l.font(sub_sz, 420.0).tracking(-0.01 * sub_sz).lh(sub_sz * 1.55))
        .color(color("#646468"))
        .wrap()
        .w_full();

    let engine_name = s.config.search.name.clone();
    let engine_icon = match icons::site_pixels(&engine_name) {
        Some(px) => icons::brand_el(px, 18.0, 4.0),
        None => icon(&icons::SEARCH, 16.0).color(color("#171717")),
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
                None => icon(&icons::GLOBE, 16.0).color(color("#68686C")),
            };
            (name.clone(), ic)
        }
        DefaultBrowserStatus::Other { current_name: None } => ("Not set".into(), icon(&icons::GLOBE, 16.0).color(color("#68686C"))),
        DefaultBrowserStatus::NotBundled => ("Lointain.app required".into(), icon(&icons::GLOBE, 16.0).color(color("#68686C"))),
    };

    let mut list = col()
        .w_full()
        .child(summary_line(l, "welcome-summary-search", "Search engine", engine_name, engine_icon, line_py, true))
        .child(summary_line(l, "welcome-summary-space", "Personal Space", colour_name, colour_dot, line_py, true));
    if let Some(imp) = imported_line {
        list = list.child(imp);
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
        let mut make_btn = row()
            .key("welcome-set-default")
            .h(40.0)
            .px(14.0)
            .center_y()
            .radius(8.0)
            .border(1.0, color("#DEDEDE"))
            .fill(Color::WHITE)
            .role("button")
            .focusable(!busy)
            .aria_disabled(busy)
            .label("Make Lointain default")
            .child(text(btn_label).font(l.font(13.5, 520.0)).color(if busy { color("#68686C") } else { color("#171717") }));
        if !busy {
            make_btn = make_btn
                .hover_fill(color("#00000009"))
                .cursor(Cursor::Pointer)
                .on_press(|s: &mut State, tx: &mut rune::Tx| {
                    request_default_browser(s);
                    tx.animated();
                });
        }

        let mut action_row = row()
            .w_full()
            .pt(if lay.short_h { 6.0 } else { 15.0 })
            .gap(8.0)
            .center_y()
            .child(make_btn);

        if s.welcome.default_browser == DefaultBrowserStatus::NotBundled {
            action_row = action_row.child(
                row()
                    .key("welcome-open-sys-settings")
                    .h(40.0)
                    .px(12.0)
                    .center_y()
                    .radius(8.0)
                    .hover_fill(color("#00000009"))
                    .cursor(Cursor::Pointer)
                    .role("button")
                    .focusable(true)
                    .label("Open System Settings")
                    .on_press(|s: &mut State, tx: &mut rune::Tx| {
                        if s.dir.as_os_str() == "/nonexistent" {
                            s.welcome.default_feedback = Some((
                                "Preview only — System Settings is not opened in preview mode.".into(),
                                false,
                            ));
                        } else if let Err(e) = default_browser::open_system_settings() {
                            s.welcome.default_feedback = Some((e, true));
                        }
                        tx.animated();
                    })
                    .child(text("System Settings…").font(l.font(13.0, 500.0)).color(color("#555555"))),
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
                        .color(if *is_err { l.danger_tone().ink } else { color("#68686C") })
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
            .child(text(left.to_string()).font(l.font(14.0, 450.0)).color(color("#171717")))
            .child(spacer())
            .child(text(right).font(l.font(14.0, 450.0)).color(color("#171717")))
            .child(badge),
    );
    if divider {
        c = c.child(el().w_full().h(1.0).fill(color("#EEEEEE")));
    }
    c
}

// ---- Right photographic Alps panel & animated preview card --------------------------------------

fn preview_panel(s: &State, lay: Layout, reduced_motion: bool) -> El {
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
        .pixels_fit(asset_alps(), SurfaceFit::Fill);

    let figure = preview_figure(s, lay, reveal_kind, e_scene, reduced_motion);

    let panel = col()
        .key("welcome-preview-panel")
        .w_full()
        .h_full()
        .radius(9.0)
        .clip_rounded(9.0)
        .gradient(color("#E6EDF3"), color("#FAF6EE"))
        .center()
        .child(alps_layer)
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

fn preview_figure(s: &State, lay: Layout, reveal_kind: Option<RevealKind>, e: f32, reduced_motion: bool) -> El {
    let fig_w = lay.fig_w;
    let fig_h = lay.fig_h;
    if fig_w <= 1.0 || fig_h <= 1.0 {
        return el();
    }

    let target_px = match s.welcome.step {
        Step::Welcome => match s.welcome.demo {
            DemoView::Command => asset_command(),
            DemoView::Sidebar => asset_active(),
            DemoView::Split => asset_split(),
            DemoView::Agent => asset_agent(),
        },
        Step::MakeItYours => asset_personal(),
        Step::Ready => asset_active(),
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
        .fill(color("#F3F3F2"))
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
                            .pixels_fit(asset_command(), SurfaceFit::Fill),
                    )
                    .child(
                        el().key("welcome-reveal-base")
                            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                            .transition(Transition::none())
                            .instant_changes()
                            .opacity((1.0 - 0.13 * e).clamp(0.0, 1.0))
                            .pixels_fit(asset_active(), SurfaceFit::Fill),
                    )
                    .child(clipped_layer(
                        "welcome-reveal-command",
                        asset_command(),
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
                let base = if s.welcome.demo == DemoView::Agent { asset_agent() } else { asset_active() };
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
                        asset_split(),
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
                        asset_active(),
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
                        asset_split(),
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
        .shadow(26.0, 65.0, color("#17212D42"))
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
