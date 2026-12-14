//! Headless integration tests for native inline New Space creation (02 New Space):
//! - Footer `+` opens inline Space name input in the sidebar header matching existing inline rename.
//! - Automatic palette colour (no setup modal), Enter commits, Escape/blur/switch cancels cleanly.
//! - Zero phantom Space on open, empty Enter, Escape, outside click, or switching Space dots.
//! - Validation (trim, empty guard, MAX_SPACE_NAME cap) and IME preedit guard.
//! - Works in Private Night, right-side sidebar, compact 720×480 layout, and hidden-sidebar peek.
//! - Preserves command bar New Space (`CommandScope::NewSpace`) and existing inline Space rename.
//! - Zero idle redraws when inactive.

use lointain::bar;
use lointain::state::{BarMode, State};
use lointain_core::commands::{Action, Target};
use lointain_core::model::MAX_SPACE_NAME;
use lointain_core::scope::{BarScope, CommandScope};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

fn press_key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
    rt.frame(1.0 / 60.0);
}

fn type_text(rt: &mut Runtime<State>, text: &str) {
    for c in text.chars() {
        press_key(rt, Key::Text(c.to_string()));
    }
}

fn rect_of(rt: &Runtime<State>, key: &str) -> Option<[f32; 4]> {
    rt.elements()
        .into_iter()
        .find(|e| !e.exiting && e.key.as_deref() == Some(key))
        .map(|e| e.rect)
}

fn click_key(rt: &mut Runtime<State>, key: &str) {
    let r = rect_of(rt, key).unwrap_or_else(|| panic!("missing element {key:?}"));
    let (x, y) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

fn main_runtime(setup: impl FnOnce(&mut State), size: (f32, f32)) -> Runtime<State> {
    let mut s = State::demo();
    s.bar_inline = true;
    setup(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime(size, Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);
    rt
}

#[test]
fn footer_plus_opens_inline_header_input_enter_commits_escape_and_blur_leave_no_phantom_space() {
    let mut rt = main_runtime(|_| {}, (1280.0, 1024.0));
    let orig_space = rt.state.b.active_space;
    let orig_active_tab = rt.state.b.current().active;
    let orig_count = rt.state.b.spaces.len();
    let rest_rect = rect_of(&rt, "space-title").expect("space-title exists at rest");

    // Resting state: no create input or check button.
    assert!(rect_of(&rt, "space-create-input").is_none());
    assert!(rect_of(&rt, "space-create-save").is_none());

    // 1. Click footer `+` -> opens inline Space name input in sidebar header, NO phantom Space, NO modal.
    click_key(&mut rt, "new-space-button");
    assert!(rt.state.creating_space.is_some(), "footer + opens inline create");
    assert!(rt.state.renaming.is_none(), "existing rename stays untouched");
    assert!(!rt.state.bar.open, "no command bar modal opened");
    assert_eq!(rt.state.b.spaces.len(), orig_count, "zero phantom Space created on +");
    assert_eq!(rt.state.b.active_space, orig_space, "active Space unchanged while typing");
    assert_eq!(rt.state.b.current().active, orig_active_tab, "active page unchanged while typing");
    assert!(rect_of(&rt, "space-create-input").is_some(), "inline input rendered");
    assert!(rect_of(&rt, "space-create-save").is_some(), "compact check button rendered");
    let edit_rect = rect_of(&rt, "space-title").expect("space-title exists while creating");
    assert!(
        (edit_rect[0] - rest_rect[0]).abs() < 1.0 && (edit_rect[1] - rest_rect[1]).abs() < 1.0,
        "inline create keeps exact sidebar header row position"
    );

    // 2. Empty Enter refuses commit and creates NO phantom Space.
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.creating_space.is_some(), "empty Enter keeps editor open");
    assert_eq!(rt.state.b.spaces.len(), orig_count, "empty Enter creates no phantom Space");

    // 3. IME preedit suppresses Enter and Escape.
    {
        let ed = rt.state.creating_space.as_mut().unwrap();
        *ed = rune::TextEdit::new("Dolomites");
        ed.focused = true;
        ed.ime(&rune::Ime::Preedit("かな".into(), None, vec![]));
    }
    rt.frame(1.0 / 60.0);
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.creating_space.is_some(), "IME preedit suppresses Enter");
    assert_eq!(rt.state.b.spaces.len(), orig_count);
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.creating_space.is_some(), "IME preedit suppresses Escape");
    rt.state.creating_space.as_mut().unwrap().ime(&rune::Ime::Preedit(String::new(), None, vec![]));

    // 4. Escape cancels cleanly with zero phantom Space.
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.creating_space.is_none(), "Escape closes inline create");
    assert_eq!(rt.state.b.spaces.len(), orig_count, "Escape leaves no phantom Space");
    assert_eq!(rt.state.b.active_space, orig_space);

    // 5. Clicking outside on page background cancels cleanly (even if text was typed) with no phantom Space.
    click_key(&mut rt, "new-space-button");
    type_text(&mut rt, "Draft");
    assert_eq!(rt.state.creating_space.as_ref().unwrap().text, "Draft");
    rt.pointer_down(900.0, 500.0);
    rt.pointer_up(900.0, 500.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.state.creating_space.is_none(), "outside click cancels inline create");
    assert_eq!(rt.state.b.spaces.len(), orig_count, "outside click leaves no phantom Space");

    // 6. Clicking another Space dot cancels cleanly without creating a phantom Space.
    let work_id = rt.state.b.spaces[1].id;
    click_key(&mut rt, "new-space-button");
    type_text(&mut rt, "Abandoned");
    click_key(&mut rt, &format!("space-{}", work_id.0));
    assert!(rt.state.creating_space.is_none());
    assert_eq!(rt.state.b.spaces.len(), orig_count, "switching Space leaves no phantom Space");
    assert_eq!(rt.state.b.active_space, work_id);

    // 7. Enter commits trimmed name with automatic next palette hue, switches to new Space, persists cleanly.
    let expected_hue = rt.state.b.spaces.iter().filter(|s| !s.private).count();
    click_key(&mut rt, "new-space-button");
    type_text(&mut rt, "  Italy trip  ");
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.creating_space.is_none());
    assert_eq!(rt.state.b.spaces.len(), orig_count + 1);
    let created = rt.state.b.current();
    assert_eq!(created.name, "Italy trip");
    assert_eq!(created.hue, expected_hue, "automatic palette hue assigned");
    assert_eq!(created.color, None, "uses automatic theme palette, no custom override");
    assert!(!created.private);

    // Session persistence round-trip preserves the created Space.
    let saved = lointain_core::session::save(&rt.state.b, &rt.state.history);
    let (restored, _) = lointain_core::session::restore(&saved).expect("session restores");
    assert_eq!(restored.current().name, "Italy trip");
    assert_eq!(restored.current().hue, expected_hue);

    // 8. Check button commits valid name and enforces MAX_SPACE_NAME (40 chars).
    let expected_hue_2 = rt.state.b.spaces.iter().filter(|s| !s.private).count();
    click_key(&mut rt, "new-space-button");
    let long = "a".repeat(MAX_SPACE_NAME + 12);
    rt.update(|s, tx| {
        *s.creating_space.as_mut().unwrap() = rune::TextEdit::new(&long);
        tx.instant();
    });
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "space-create-save");
    assert!(rt.state.creating_space.is_none());
    assert_eq!(rt.state.b.spaces.len(), orig_count + 2);
    assert_eq!(rt.state.b.current().name.chars().count(), MAX_SPACE_NAME);
    assert_eq!(rt.state.b.current().hue, expected_hue_2);
}

#[test]
fn works_from_private_right_sidebar_compact_peek_preserves_command_bar_and_idle_perf() {
    // 1. From Private Night: footer + opens inline editor; Escape stays in Private; Enter creates normal Space.
    let mut rt_priv = main_runtime(
        |s| {
            let _ = s.b.open_private("Private");
        },
        (1280.0, 1024.0),
    );
    let priv_id = rt_priv.state.b.active_space;
    let count_before = rt_priv.state.b.spaces.len();
    click_key(&mut rt_priv, "new-space-button");
    assert!(rt_priv.state.creating_space.is_some());
    assert!(rect_of(&rt_priv, "space-create-input").is_some());
    assert_eq!(rt_priv.state.b.spaces.len(), count_before);
    press_key(&mut rt_priv, Key::Escape);
    assert!(rt_priv.state.creating_space.is_none());
    assert_eq!(rt_priv.state.b.active_space, priv_id, "Escape stays in Private");
    assert_eq!(rt_priv.state.b.spaces.len(), count_before);

    click_key(&mut rt_priv, "new-space-button");
    type_text(&mut rt_priv, "Studio");
    press_key(&mut rt_priv, Key::Enter);
    assert!(rt_priv.state.creating_space.is_none());
    assert!(!rt_priv.state.b.in_private(), "switched to new normal Space");
    assert_eq!(rt_priv.state.b.current().name, "Studio");
    assert!(rt_priv.state.b.private_space().is_some(), "Private session preserved");

    // 2. Right sidebar, compact 720×480 layout, and peek hold-open.
    let mut rt_compact = main_runtime(
        |s| {
            s.config.sidebar.side = "right".into();
            let mut ed = rune::TextEdit::new("Italy trip");
            ed.focused = true;
            s.creating_space = Some(ed);
        },
        (720.0, 480.0),
    );
    let title_r = rect_of(&rt_compact, "space-title").expect("space-title in compact right sidebar");
    let save_r = rect_of(&rt_compact, "space-create-save").expect("save check button in compact right sidebar");
    assert!(title_r[0] >= 0.0 && title_r[0] + title_r[2] <= 720.0, "space-title fits 720px: {title_r:?}");
    assert!(save_r[0] + save_r[2] <= title_r[0] + title_r[2] + 0.5, "save button fits inside space-title");

    rt_compact.state.sidebar = false;
    rt_compact.state.peek.phase = lointain::sidebar_peek::Phase::Visible;
    assert!(lointain::sidebar_peek::is_held_open(&rt_compact.state), "peek held open while creating Space");
    rt_compact.state.creating_space = None;

    // 3. Command bar New Space (`CommandScope::NewSpace`) remains completely preserved.
    let mut s_bar = State::demo();
    s_bar.bar_inline = true;
    let mut rt_bar = Runtime::new(s_bar, bar::view, (1280.0, 1024.0), Env::new(true, 1.0));
    rt_bar.frame(0.0);
    rt_bar.update(|s, tx| s.open_bar(BarMode::NewTab, tx));
    rt_bar.frame(1.0);
    type_text(&mut rt_bar, "new space");
    let idx = rt_bar
        .state
        .results()
        .iter()
        .position(|r| r.target == Target::Action(Action::NewSpace))
        .expect("New space command preserved in command bar");
    for _ in 0..idx {
        press_key(&mut rt_bar, Key::Down);
    }
    press_key(&mut rt_bar, Key::Tab);
    assert_eq!(rt_bar.state.bar.scope, Some(BarScope::Command(CommandScope::NewSpace)));
    type_text(&mut rt_bar, "From Bar");
    press_key(&mut rt_bar, Key::Enter);
    assert!(!rt_bar.state.bar.open);
    assert_eq!(rt_bar.state.b.current().name, "From Bar");

    // 4. Idle perf: zero redraws when creating_space is None.
    let mut idle_rt = main_runtime(|_| {}, (1280.0, 1024.0));
    idle_rt.frame(1.0 / 60.0);
    let mut redraws = 0usize;
    for i in 0..30 {
        let clock = 1.0 + i as f64 / 60.0;
        idle_rt.update(|st, tx| {
            if lointain::poll(st, clock, tx) {
                redraws += 1;
            }
        });
        idle_rt.frame(1.0 / 60.0);
    }
    assert_eq!(redraws, 0, "idle poll with no Space creation active must request zero redraws");
}
