//! Lointain's entry point. Order matters: Chromium's helpers exit inside `engine::boot`/`start`,
//! and the app class must exist before Rune touches `NSApp`.

use lointain::state::State;
use lointain::{files, mods};
use lointain_core::{Browser, session};
use lointain_engine as engine;
use rune::{App, Chrome};

fn main() {
    // A headless run (`--snap`, `--tree`, `--scene`) draws the UI from demo data: no Chromium.
    let tooling = std::env::args().any(|a| matches!(a.as_str(), "--snap" | "--tree" | "--list-scenes" | "--scene" | "--script" | "--video"));
    if tooling || rune::tooling::headless_run().is_some() {
        App::new(lointain::spec()).run();
        return;
    }
    let _lib = engine::boot();
    let dir = files::config_dir();
    files::ensure_defaults(&dir);
    let loaded = files::load(&dir);

    let mut missing = vec![];
    let mut extensions: Vec<std::path::PathBuf> = vec![];
    // Folders from config.toml and from LOINTAIN_EXTENSIONS take the same check: one whose
    // manifest is missing or not JSON would stop Chromium's start behind an alert.
    let extra: Vec<std::path::PathBuf> = std::env::var("LOINTAIN_EXTENSIONS").map(|v| v.split(':').filter(|p| !p.is_empty()).map(std::path::PathBuf::from).collect()).unwrap_or_default();
    for p in loaded.config.extensions.iter().map(|p| files::resolve(&dir, p)).chain(extra) {
        let manifest = std::fs::read_to_string(p.join("manifest.json")).ok();
        match manifest.as_deref().map(serde_json::from_str::<serde_json::Value>) {
            Some(Ok(_)) => extensions.push(p),
            Some(Err(e)) => {
                eprintln!("lointain: extension skipped, manifest.json in {} is not valid: {e}", p.display());
                missing.push(format!("Extension not loaded: manifest.json is not valid in {} ({e})", p.display()));
            }
            None => {
                eprintln!("lointain: extension skipped, no manifest.json in {}", p.display());
                missing.push(format!("Extension not loaded: no manifest.json in {}", p.display()));
            }
        }
    }
    let mock_keychain = std::env::var("LOINTAIN_MOCK_KEYCHAIN").is_ok_and(|v| v != "0");
    let mute = std::env::var("LOINTAIN_MUTE").is_ok_and(|v| v != "0");
    let extension_list = lointain::extensions::read(&extensions);
    if let Err(e) = engine::start(engine::Options { extensions, data_dir: dir.join("Profile"), mute_audio: mute, mock_keychain }) {
        eprintln!("lointain: {e}");
        std::process::exit(1);
    }
    engine::heartbeat();
    engine::listen_for_urls();

    let mods = if loaded.config.mods.enabled { mods::Mods::load(&dir.join("mods")) } else { mods::Mods::default() };
    let mut session_problem = None;
    let restored = if loaded.config.restore_session && std::env::var("LOINTAIN_FRESH").is_err() {
        match files::read_session(&dir) {
            Ok(s) => s.and_then(|s| session::restore(&s)),
            Err(e) => {
                session_problem = Some(e);
                None
            }
        }
    } else {
        None
    };
    let (browser, history) = restored.unwrap_or_else(|| {
        let names = if loaded.config.spaces.is_empty() { vec!["Personal".to_string()] } else { loaded.config.spaces.clone() };
        let mut b = Browser::new(&names[0]);
        let first = b.active_space;
        for n in &names[1..] {
            b.new_space(n);
        }
        let _ = b.switch_space(first);
        (b, vec![])
    });
    let mut problems = loaded.problems.clone();
    problems.extend(mods.problems.clone());
    problems.extend(session_problem);
    problems.extend(missing);
    let mut state = State::with(dir.clone(), loaded.config, loaded.theme, browser, history, mods);
    state.theme_names = files::theme_names(&dir);
    state.saver = Some(files::Saver::new(&dir));
    state.extension_icons = lointain::extensions::load_icons(&extension_list);
    state.extensions = extension_list;
    match files::load_keys(&dir) {
        Ok(k) => state.set_keymap(k),
        Err(e) => {
            problems.push(e);
            state.set_keymap(Default::default());
        }
    }
    state.saved_window = files::read_window(&dir);
    state.apply_config();
    state.apply_theme();
    state.host_icons = files::load_icons(&dir);
    state.real_keychain = !mock_keychain;
    if !problems.is_empty() {
        state.warn_all(&problems);
    } else if state.b.tabs.is_empty() {
        state.notify("Press ⌘T to go anywhere. ⌘L edits the address, ⌘S hides the sidebar.");
    }
    if let Ok(u) = std::env::var("LOINTAIN_OPEN")
        && !u.is_empty()
    {
        let s = state.b.active_space;
        let _ = state.b.new_tab(s, &u);
    }
    engine::set_corner_radius(state.theme.radius.page as f64);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(state));

    let mut app = App::new(lointain::spec()).chrome(Chrome { full_size_content: true, traffic_lights: Some((16.0, 13.0)), drag_regions: true });
    let bar = app.shared_window(lointain::bar_window());
    lointain::BAR_WINDOW.with(|b| *b.borrow_mut() = Some(bar));
    let h = app.handle();
    engine::set_waker(move || h.wake());
    let h = app.handle();
    let dir_for_quit = dir.clone();
    files::watch(dir, move || {
        lointain::FILES_CHANGED.store(true, std::sync::atomic::Ordering::SeqCst);
        h.wake();
    });
    app.run();
    // The last place the window had, in case it moved in the final half second.
    if let Some(f) = *lointain::LAST_FRAME.lock().unwrap()
        && let Ok(json) = serde_json::to_vec(&lointain_core::window::Saved::from_rect(f))
    {
        let _ = std::fs::write(dir_for_quit.join("window.json"), json);
    }
    engine::shutdown();
}
