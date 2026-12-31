//! Characterization tests for live (`crates/app/src/ipc.rs`) and headless
//! (`crates/app/src/cli.rs` `HeadlessWorld`) page automation, explicit live-vs-headless drift
//! points, and agent security / authorization / revalidation / egress invariants.
//!
//! Added in Track D (PR D1) with zero production behavior changes so D2 (shared operation state
//! machine) and D3 (consolidated agent authorization & validation policy) have an executable spec.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use lointain::cli::HeadlessWorld;
use lointain_core::cli::{IpcRequest, TabInfo};
use lointain_engine::seam::Replay;
use lointain_engine::{Command, Event};

fn eval_result(value: serde_json::Value) -> String {
    serde_json::json!({ "result": { "type": "object", "value": value } }).to_string()
}

/// Core slice: proves `HeadlessWorld` compiles cross-platform and runs deterministically against
/// `Replay` with fast scripted turns (`wait_ready`, `Goto`, `Click`, and `wait_cdp` timeout).
#[test]
fn headless_world_core_slice_runs_deterministically_through_replay() {
    let (mut engine, replay): (_, Rc<RefCell<Replay>>) = Replay::shared(vec![]);
    let mut world = HeadlessWorld::new("https://search.example/?q={}".into());

    // wait_ready transitions once Event::Ready is drained on turn 2.
    let mut turns = 0usize;
    let replay_for_ready = replay.clone();
    world
        .wait_ready(
            engine.as_mut(),
            &mut || {
                turns += 1;
                if turns == 2 {
                    replay_for_ready.borrow_mut().deliver(Event::Ready);
                }
            },
            Duration::from_millis(200),
        )
        .expect("becomes ready on turn 2");
    assert_eq!(turns, 2);

    // Goto creates tab 1, receives Loading true -> Title -> Loading false, settles, and returns TabInfo.
    let mut delivered_goto = false;
    let replay_for_goto = replay.clone();
    let (resp, quit) = world.handle_ipc(
        engine.as_mut(),
        &mut || {
            if !delivered_goto {
                delivered_goto = true;
                let mut r = replay_for_goto.borrow_mut();
                r.deliver(Event::Loading { tab: 1, loading: true, back: false, forward: false, secure: true });
                r.deliver(Event::Title(1, "Example Page".into()));
                r.deliver(Event::Loading { tab: 1, loading: false, back: false, forward: false, secure: true });
            }
        },
        IpcRequest::Goto { tab: None, url: "example.com".into(), timeout_ms: 1000 },
    );
    assert!(!quit && resp.ok, "{resp:?}");
    let info: TabInfo = serde_json::from_value(resp.data.unwrap()).unwrap();
    assert_eq!((info.id, info.url.as_str(), info.title.as_str()), (1, "https://example.com", "Example Page"));

    // Click resolves target -> sends mouseMoved/Pressed/Released -> finishes with clicked=true.
    let mut answered = 0usize;
    let replay_for_click = replay.clone();
    let (resp, quit) = world.handle_ipc(
        engine.as_mut(),
        &mut || {
            let mut r = replay_for_click.borrow_mut();
            let pending: Vec<(u64, u64, String)> = r
                .sent
                .iter()
                .skip(answered)
                .filter_map(|c| match c {
                    Command::Cdp { id, tab, method, .. } => Some((*id, *tab, method.clone())),
                    _ => None,
                })
                .collect();
            answered = r.sent.len();
            for (id, tab, method) in pending {
                if method == "Runtime.evaluate" {
                    r.deliver(Event::CdpResult {
                        id,
                        tab,
                        ok: true,
                        result: eval_result(serde_json::json!({
                            "ok": true, "x": 12.0, "y": 34.0, "tag": "button", "text": "Go", "done": false
                        })),
                    });
                } else {
                    r.deliver(Event::CdpResult { id, tab, ok: true, result: "{}".into() });
                }
            }
        },
        IpcRequest::Click { tab: None, target: "@e1".into() },
    );
    assert!(!quit && resp.ok, "{resp:?}");
    let data = resp.data.unwrap();
    assert_eq!(data["clicked"], true);
    assert_eq!(data["x"], 12.0);
    assert_eq!(data["y"], 34.0);

    // wait_cdp timeout returns exact headless error string quickly.
    let err = world.wait_cdp(engine.as_mut(), &mut || std::thread::sleep(Duration::from_millis(2)), 999_999, Duration::from_millis(15)).unwrap_err();
    assert_eq!(err, "CDP command timed out");
}
