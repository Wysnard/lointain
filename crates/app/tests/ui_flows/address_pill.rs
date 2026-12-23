//! What the sidebar's address pill shows. The rules for hosts and lookalike addresses are unit tests
//! in `crates/core/src/url.rs`, `link_preview.rs` and `link_status.rs`.

use crate::common::*;
use rune::{Key, Mods};

/// Scenario 6: the pill shows an IPv6 address's host whole, "[::1]" and not "[".
#[test]
fn scenario_06_the_address_pill_shows_an_ipv6_host_whole() {
    let (s, _replay, _guard) = replay_state();
    let mut rt = runtime_for(s, (1320.0, 860.0));
    send_key(&mut rt, Key::Command('t'), Mods { cmd: true, ..Mods::default() });
    type_text(&mut rt, "http://[::1]:8080/x");
    press(&mut rt, Key::Enter);
    rt.frame(1.0 / 60.0);
    let rendered = all_texts(&rt);
    assert!(
        rendered.iter().any(|t| t == "[::1]"),
        "rendered address pill must show [::1] for IPv6 URL, got: {rendered:?}"
    );
    assert_state_invariants(&rt.state, "scenario_06 rendered ipv6");
}
