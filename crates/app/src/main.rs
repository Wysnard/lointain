//! Spike: a Rune window with a sidebar and one Chromium page in the page slot.
use rune::{App, AppSpec, Color, Cx, El, Tx, col, el, row, text};

struct State {
    slot: Option<[f32; 4]>,
    started: bool,
    title: String,
}

fn init() -> State {
    State { slot: None, started: false, title: "Loading…".into() }
}

fn view(s: &State, _cx: &mut Cx<State>) -> El {
    let bg = rune::color::hex("#1d1b22").unwrap();
    let side = col().w(240.0).h_full().padding(16.0).gap(8.0).child(el().h(28.0)).child(text(&s.title).color(Color::WHITE));
    let page = el()
        .key("page-slot")
        .grow(1.0)
        .h_full()
        .radius(10.0)
        .fill(rune::color::hex("#2a2730").unwrap())
        .on_layout(|s: &mut State, r: [f32; 4]| s.slot = Some(r));
    row().w_full().h_full().fill(bg).padding(8.0).child(side).child(page)
}

fn poll(s: &mut State, _clock: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    for e in lointain_engine::take_events() {
        if let lointain_engine::Event::Title(_, t) = e {
            s.title = t;
            changed = true;
        }
    }
    if lointain_engine::ready() && !s.started && s.slot.is_some() {
        lointain_engine::set_parent_from_key_window();
        lointain_engine::create_tab(1, &std::env::var("LOINTAIN_URL").unwrap_or("https://example.com".into()));
        s.started = true;
    }
    if let Some([x, y, w, h]) = s.slot {
        lointain_engine::show(Some(1), [x as f64, y as f64, w as f64, h as f64]);
    }
    tx.wake_after(std::time::Duration::from_millis(100));
    changed
}

fn main() {
    let _lib = lointain_engine::boot();
    let data = std::env::var("HOME").map(std::path::PathBuf::from).unwrap_or_default().join("Library/Application Support/Lointain/Spike");
    lointain_engine::start(lointain_engine::Options { data_dir: data, mute_audio: true, extensions: std::env::var("LOINTAIN_EXT").ok().map(|p| vec![p.into()]).unwrap_or_default() }).expect("cef");
    lointain_engine::heartbeat();
    let spec = AppSpec { poll: Some(poll), ..AppSpec::new("Lointain", (1280.0, 800.0), init, view) };
    let app = App::new(spec);
    let h = app.handle();
    lointain_engine::set_waker(move || h.wake());
    app.run();
}
