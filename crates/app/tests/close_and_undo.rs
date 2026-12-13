//! Focused tests for native 14 (Close & Undo):
//! - Single and bulk tab close execute immediately with a small Undo notification and no added
//!   confirmation dialog, keeping Chromium's close path, preserved links, targeted Undo, and
//!   private isolation intact.
//! - Archive Space and permanent Space deletion use compact confirmation popups with truthful
//!   consequences, safe cancellation (Cancel, Escape, backdrop click, safe default Cancel focus),
//!   and existing dispatch paths.

use std::cell::RefCell;
use std::rc::Rc;

use lointain::confirm::SpaceConfirm;
use lointain::state::State;
use lointain_core::config::Config;
use lointain_core::scope::{BarScope, CommandScope};
use lointain_core::theme::Theme;
use lointain_core::toast::ToastAction;
use lointain_core::{Browser, Section, SpaceColor, TabId};
use lointain_engine::seam::{Replay, Step, World};
use lointain_engine::{Command, Event};
use rune::{App, Env, Key, KeyEvent, Mods, Runtime};

fn press_key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent { key, mods: Mods::default() });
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

fn replay_app(steps: Vec<Step>, setup: impl FnOnce(&mut State)) -> (Runtime<State>, Rc<RefCell<Replay>>) {
    let (engine, replay) = Replay::shared(steps);
    replay.borrow_mut().world = World::default();
    let name = std::thread::current().name().unwrap_or("close-undo").replace("::", "-");
    let dir = std::env::temp_dir().join(format!("lointain-close-undo-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = State::with(
        dir,
        Config::default(),
        Theme::default_theme(),
        Browser::first_run(&["Personal".into(), "Work".into(), "Reading".into()]),
        vec![],
        Default::default(),
        engine,
    );
    s.set_keymap(Default::default());
    s.bar_inline = true;
    setup(&mut s);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(s));
    let mut rt = App::new(lointain::spec()).headless_runtime((1280.0, 1024.0), Env::new(true, 1.0));
    rt.frame(0.0);
    (rt, replay)
}

#[test]
fn single_regular_and_preserved_tab_close_immediately_with_targeted_undo_and_no_confirmation() {
    let (mut rt, replay) = replay_app(vec![Step::Got(Event::Ready)], |_| {});
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let sp = rt.state.b.active_space;
    let t1 = rt.state.open_new_tab("https://fieldnotes.travel/dolomites").unwrap();
    let t2 = rt.state.open_new_tab("https://trenitalia.it/bolzano").unwrap();
    let kept = rt.state.open_new_tab("https://forestis.it/stay").unwrap();
    rt.state.b.keep_tab(kept).unwrap();
    let fid = rt.state.b.create_folder(sp, "Trip", Section::Regular, &[t2]).unwrap();
    rt.state.select(t1);

    // 1. Closing a regular tab closes immediately with NO confirmation popup, sends CloseTab to
    //    Chromium, and posts a small "Tab closed" Undo toast.
    let sent_before = replay.borrow().sent.len();
    rt.state.close(t1);
    assert!(rt.state.confirm.is_none(), "single tab close must never open a confirmation dialog");
    assert!(!rt.state.bar.open);
    assert!(rt.state.b.tab(t1).is_none());
    assert!(replay.borrow().sent[sent_before..].contains(&Command::CloseTab(t1.0)));
    let toast = rt.state.visible_toast().expect("Undo toast shown");
    assert_eq!(toast.message, "Tab closed");
    assert_eq!(toast.action, Some(ToastAction::Undo));
    assert!(rt.state.can_undo_move());

    // Make an unrelated edit before clicking Undo: targeted Undo must preserve the newer tab!
    let newer = rt.state.open_new_tab("https://stay.example/newer").unwrap();
    rt.state.undo_move();
    assert!(rt.state.b.tab(t1).is_some(), "Undo restored closed regular tab");
    assert_eq!(rt.state.b.current().active, Some(t1), "Undo restored activity");
    assert!(rt.state.b.tab(newer).is_some(), "targeted Undo preserved unrelated newer tab");
    assert!(rt.state.closed.iter().all(|(_, u)| u != "https://fieldnotes.travel/dolomites"));

    // 2. Closing a regular tab inside a folder restores exact folder membership on Undo.
    rt.state.close(t2);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Tab closed"));
    let extra = rt.state.open_new_tab("https://stay.example/folder-sibling").unwrap();
    rt.state.undo_move();
    assert_eq!(rt.state.b.current().folder(fid).unwrap().tabs, vec![t2]);
    assert!(rt.state.b.tab(extra).is_some());

    // 3. Closing an open preserved (kept) link closes its running page, keeps the muted link in
    //    the sidebar, posts "Tab closed · Link kept", and targeted Undo reopens it even after
    //    unrelated edits!
    rt.state.select(kept);
    rt.state.close(kept);
    assert!(rt.state.confirm.is_none());
    assert!(rt.state.b.current().kept.contains(&kept), "kept link preserved in sidebar");
    assert!(!rt.state.b.tab(kept).unwrap().open, "kept link running page closed");
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("Tab closed · Link kept"));
    let unrelated = rt.state.open_new_tab("https://stay.example/after-kept-close").unwrap();
    assert!(rt.state.can_undo_move(), "kept-close Undo must stay valid after unrelated edits");
    rt.state.undo_move();
    assert!(rt.state.b.tab(kept).unwrap().open, "Undo reopened kept link");
    assert!(rt.state.b.tab(unrelated).is_some(), "unrelated tab preserved");
}

#[test]
fn bulk_close_closes_immediately_with_small_undo_toast_and_preserves_kept_links() {
    let mut rt = main_runtime(|_| {}, (1280.0, 1024.0));
    let sp = rt.state.b.active_space;
    let t1 = rt.state.b.new_tab(sp, "https://a.example/1").unwrap();
    let t2 = rt.state.b.new_tab(sp, "https://a.example/2").unwrap();
    let t3 = rt.state.b.new_tab(sp, "https://a.example/3").unwrap();
    rt.state.tab_selection.space = Some(sp);
    rt.state.tab_selection.tabs.extend([t1, t2, t3]);

    rt.update(|s, _| s.close_selected_tabs());
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm.is_none(), "bulk tab close must not add a confirmation popup");
    assert!(rt.state.b.tab(t1).is_none() && rt.state.b.tab(t2).is_none() && rt.state.b.tab(t3).is_none());
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some("3 tabs closed"));
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("toast-action") && !e.exiting));

    // Clicking Undo restores all 3 tabs without clobbering unrelated work.
    let stay = rt.state.b.new_tab(sp, "https://stay.example/bulk").unwrap();
    rt.click("toast-action");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.b.tab(t1).is_some() && rt.state.b.tab(t2).is_some() && rt.state.b.tab(t3).is_some());
    assert!(rt.state.b.tab(stay).is_some());
}

#[test]
fn private_tab_close_undo_stays_isolated_and_clears_on_end_private() {
    let mut rt = main_runtime(|_| {}, (1280.0, 1024.0));
    let normal = rt.state.b.active_space;
    let (priv_id, _) = rt.state.b.open_private("Private");
    let p1 = rt.state.b.new_tab(priv_id, "https://secret.example/one").unwrap();
    let p2 = rt.state.b.new_tab(priv_id, "https://secret.example/two").unwrap();
    rt.state.b.select_tab(p2).unwrap();

    // Closing one private tab shows a private-lane Undo toast.
    rt.state.close(p2);
    assert!(rt.state.b.in_private());
    assert!(rt.state.b.tab(p2).is_none());
    let pt = rt.state.visible_toast().expect("private close toast");
    assert!(pt.private);
    assert_eq!(pt.message, "Tab closed");
    assert!(rt.state.can_undo_move());

    // Switching to normal space hides the private toast and disables private Undo.
    rt.state.switch_space(normal);
    assert!(rt.state.visible_toast().is_none(), "private toast never leaks to normal space");
    assert!(!rt.state.can_undo_move(), "private Undo cannot run from normal space");

    // Switching back to Private: closing the last private tab ends private cleanly with zero leak.
    rt.state.switch_space(priv_id);
    rt.state.close(p1);
    assert!(!rt.state.b.in_private(), "closing last private tab ends private session");
    assert!(
        rt.state.visible_toast().is_none_or(|t| !t.private && t.action.is_none()),
        "no private toast or private Undo leaks after end_private"
    );
    assert!(!rt.state.can_undo_move(), "private Undo never survives end_private");
    assert!(rt.state.b.tab(p1).is_none() && rt.state.b.tab(p2).is_none());

    // Private mode refuses Space archive / delete confirmation popups.
    let (priv2, _) = rt.state.b.open_private("Private");
    let _ = rt.state.b.new_tab(priv2, "https://secret.example/x");
    rt.update(|s, tx| {
        assert!(!s.open_archive_space_popup(normal, None, tx));
        assert!(!s.open_delete_space_popup(normal, None, tx));
    });
    assert!(rt.state.confirm.is_none());
}

#[test]
fn archive_space_compact_popup_shows_truthful_consequences_cancels_safely_and_dispatches_archive() {
    let mut rt = main_runtime(|_| {}, (1280.0, 1024.0));
    let personal = rt.state.b.active_space;
    let work = rt.state.b.spaces.iter().find(|s| s.id != personal && !s.private).unwrap().id;
    let work_name = rt.state.b.space(work).unwrap().name.clone();
    let w_tab = rt.state.b.new_tab(work, "https://work.example/spec").unwrap();
    let _ = rt.state.b.add_kept_link(work, "https://work.example/docs", "Docs", None, None);
    let _ = rt.state.b.switch_space(personal);
    assert_eq!(rt.state.b.active_space, personal);

    // 1. Open compact Archive confirmation popup for Work.
    rt.update(|s, tx| {
        assert!(s.open_archive_space_popup(work, Some("space-name".into()), tx));
    });
    rt.frame(1.0 / 60.0);
    assert!(matches!(rt.state.confirm, Some(SpaceConfirm::Archive { space, .. }) if space == work));
    let title = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("confirm-title") && !e.exiting)
        .and_then(|e| e.text)
        .expect("confirm-title");
    let body = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("confirm-body") && !e.exiting)
        .and_then(|e| e.text)
        .expect("confirm-body");
    assert_eq!(title, format!("Archive {work_name}?"));
    assert!(body.contains("1 kept link") && body.contains("tab"), "truthful counts in body: {body}");
    assert!(body.contains("unsaved page edits") && body.contains("Archived Spaces"), "truthful consequences: {body}");

    // 2. Escape safely cancels without archiving.
    press_key(&mut rt, Key::Escape);
    assert!(rt.state.confirm.is_none());
    assert!(rt.state.b.space(work).is_some() && rt.state.b.tab(w_tab).is_some());

    // 3. Reopen and click Cancel -> safely cancels.
    rt.update(|s, tx| {
        assert!(s.open_archive_space_popup(work, None, tx));
    });
    rt.frame(1.0 / 60.0);
    rt.click("confirm-cancel");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm.is_none());
    assert!(rt.state.b.space(work).is_some());

    // 4. Reopen and click primary "Archive Space" -> dispatches existing archive_space with Undo!
    rt.update(|s, tx| {
        assert!(s.open_archive_space_popup(work, None, tx));
    });
    rt.frame(1.0 / 60.0);
    rt.click("confirm-primary");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm.is_none());
    assert!(rt.state.b.space(work).is_none(), "Work archived via existing dispatch");
    assert_eq!(rt.state.b.archived.len(), 1);
    assert_eq!(rt.state.b.active_space, personal);
    assert_eq!(rt.state.visible_toast().map(|t| t.message.as_str()), Some(format!("{work_name} archived").as_str()));
    assert!(rt.state.can_undo_move());

    // Undo restores Work cleanly.
    rt.state.undo_move();
    assert!(rt.state.b.spaces.iter().any(|s| s.name == work_name));

    // 5. Final normal Space cannot be archived.
    let others: Vec<_> = rt.state.b.spaces.iter().skip(1).filter(|s| !s.private).map(|s| s.id).collect();
    for id in others {
        let _ = rt.state.b.archive_space(id, 100);
    }
    rt.update(|s, tx| {
        assert!(!s.open_archive_space_popup(personal, None, tx));
    });
    assert!(rt.state.confirm.is_none());
}

#[test]
fn permanent_space_delete_popup_shows_truthful_counts_cancels_safely_and_cannot_be_undone() {
    let mut rt = main_runtime(
        |s| {
            let trip = s.b.new_space("Italy trip");
            let _ = s.b.set_color(trip, SpaceColor::Own("#8CCB9B".into()));
            for i in 1..=12 {
                let _ = s.b.add_kept_link(trip, &format!("https://italy.example/k-{i}"), &format!("Kept {i}"), None, None);
            }
            for i in 1..=3 {
                let _ = s.b.new_tab(trip, &format!("https://italy.example/t-{i}"));
            }
            lointain_core::session::visit(&mut s.history, "https://italy.example/t-1", "Italy 1", 10, 1000);
            let _ = s.b.archive_space(trip, 1_797_125_000);
            let personal = s.b.spaces[0].id;
            let _ = s.b.switch_space(personal);
        },
        (1280.0, 1024.0),
    );
    let aid = rt.state.b.archived[0].id;

    // 1. Open compact permanent delete confirmation popup with preserved filter.
    rt.update(|s, tx| {
        assert!(s.open_delete_archived_space_popup(aid, Some("Italy".into()), None, tx));
    });
    rt.frame(1.0 / 60.0);
    let title = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("confirm-title") && !e.exiting)
        .and_then(|e| e.text)
        .expect("confirm-title");
    let body = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("confirm-body") && !e.exiting)
        .and_then(|e| e.text)
        .expect("confirm-body");
    assert_eq!(title, "Delete Italy trip permanently?");
    assert_eq!(body, "12 kept links and 3 tabs will be deleted. Browsing history is unchanged. This can’t be undone.");

    // 2. Accidental Enter immediately hits focused Cancel and returns to filtered Archived Spaces!
    press_key(&mut rt, Key::Enter);
    assert!(rt.state.confirm.is_none());
    assert!(rt.state.b.archived_space(aid).is_some(), "accidental Enter must never delete");
    assert_eq!(rt.state.bar.scope, Some(BarScope::Command(CommandScope::ArchivedSpaces)));
    assert_eq!(rt.state.bar.query.text, "Italy");

    // 3. Confirming permanent delete removes archive, keeps browsing history, invalidates Undo,
    //    and posts a plain "Archive deleted" toast with NO Undo button!
    rt.update(|s, tx| {
        assert!(s.open_delete_archived_space_popup(aid, None, None, tx));
    });
    rt.frame(1.0 / 60.0);
    rt.click("confirm-primary");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.confirm.is_none());
    assert!(rt.state.b.archived_space(aid).is_none(), "archive permanently deleted");
    assert!(rt.state.history.iter().any(|h| h.url == "https://italy.example/t-1"), "history untouched");
    assert!(!rt.state.can_undo_move(), "permanent delete must not offer Undo");
    let toast = rt.state.visible_toast().expect("Archive deleted toast");
    assert_eq!(toast.message, "Archive deleted");
    assert_eq!(toast.action, None, "permanent delete toast must have no Undo button");
}

#[test]
fn confirm_popup_fits_compact_viewport_and_idles_with_zero_redraws() {
    // 1. Compact 720×480 geometry invariant.
    for size in [(1280.0, 1024.0), (720.0, 480.0)] {
        let mut rt = main_runtime(|_| {}, size);
        let work = rt.state.b.spaces[1].id;
        rt.update(|s, tx| {
            assert!(s.open_archive_space_popup(work, None, tx));
        });
        rt.frame(1.0 / 60.0);
        let els = rt.elements();
        let dlg = els.iter().find(|e| e.key.as_deref() == Some("confirm-dialog") && !e.exiting).unwrap();
        let cancel = els.iter().find(|e| e.key.as_deref() == Some("confirm-cancel") && !e.exiting).unwrap();
        let primary = els.iter().find(|e| e.key.as_deref() == Some("confirm-primary") && !e.exiting).unwrap();
        assert!(dlg.rect[0] >= 12.0 && dlg.rect[0] + dlg.rect[2] <= size.0 - 12.0, "fits width at {size:?}: {:?}", dlg.rect);
        assert!(dlg.rect[1] >= 12.0 && dlg.rect[1] + dlg.rect[3] <= size.1 - 12.0, "fits height at {size:?}: {:?}", dlg.rect);
        assert!(cancel.rect[0] + cancel.rect[2] < primary.rect[0], "Cancel left of primary");
    }

    // 2. Perf gate: idle frames with confirmation popup open ask for 0 redraws and 0 engine calls.
    let (mut rt, replay) = replay_app(vec![Step::Got(Event::Ready)], |_| {});
    for _ in 0..4 {
        rt.frame(1.0 / 60.0);
    }
    let work = rt.state.b.spaces[1].id;
    rt.update(|s, tx| {
        assert!(s.open_archive_space_popup(work, None, tx));
    });
    for _ in 0..20 {
        rt.frame(1.0 / 60.0);
    }
    let (sent0, host0) = {
        let r = replay.borrow();
        (r.sent.len(), r.host.len())
    };
    let redraws0 = lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
    for _ in 0..120 {
        rt.frame(1.0 / 120.0);
    }
    let redraws1 = lointain::UI_PERF.with(|g| g.borrow().as_ref().map_or(0, |p| p.redraws));
    let r = replay.borrow();
    assert_eq!(redraws1 - redraws0, 0, "120 idle frames with confirm popup redrew");
    assert_eq!(r.sent.len(), sent0);
    assert_eq!(r.host.len(), host0);
    let _: TabId = TabId(1);
}
