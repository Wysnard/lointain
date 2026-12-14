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
    // CLI commands: fast commands (live IPC, config, theme, extensions, mods, session client)
    // finish in <10ms without booting Chromium; `--headless` / `--headless-daemon` boot hidden Chromium.
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    if lointain_core::cli::is_cli_invocation(&cli_args) {
        let parsed = match lointain_core::cli::parse_args(&cli_args) {
            Ok(p) => p,
            Err(e) => {
                if cli_args.iter().any(|a| a == "--json") {
                    println!("{}", serde_json::to_string(&lointain_core::cli::IpcResponse::err(&e)).unwrap_or_default());
                } else {
                    eprintln!("error: {e}");
                }
                std::process::exit(2);
            }
        };
        if !lointain::cli::needs_chromium(&parsed) {
            std::process::exit(lointain::cli::run_fast(parsed));
        }
        let _lib = engine::boot();
        #[cfg(target_os = "macos")]
        std::process::exit(lointain::cli::run_with_chromium(parsed));
    }
    let _lib = engine::boot();
    // `--check-trace FILE`: the Chromium side of a replay test. No UI, no window, no focus.
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--check-trace") {
        std::process::exit(check_trace(args.get(i + 1).map(String::as_str)));
    }
    // `--bench URL [SECS] [UI_LOAD_MS]`: the perf bench (scripts/perf-audit.sh). No focus taken.
    if let Some(i) = args.iter().position(|a| a == "--bench") {
        let Some(url) = args.get(i + 1) else {
            eprintln!("usage: lointain --bench URL [SECS] [UI_LOAD_MS]");
            std::process::exit(2);
        };
        let secs = args.get(i + 2).and_then(|v| v.parse().ok()).unwrap_or(6.0);
        let load = args.get(i + 3).and_then(|v| v.parse().ok()).unwrap_or(4.0);
        let dir = scratch_profile();
        let r = engine::bench(url, dir.clone(), secs, load);
        let _ = std::fs::remove_dir_all(&dir);
        match r {
            Ok(r) => {
                println!("page {}", r.page);
                println!("{}", r.pump);
                if r.intruded {
                    println!("FAIL the bench became the active app or took the keys");
                    std::process::exit(1);
                }
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("bench: {e}");
                std::process::exit(2);
            }
        }
    }
    if let Some(i) = args.iter().position(|a| a == "--record-trace") {
        std::process::exit(record_trace(args.get(i + 1).map(String::as_str), args.get(i + 2).map(String::as_str)));
    }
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
    // The live checks (scripts/check-live.sh): the whole app, but behind every window and never
    // the active app, so it takes no focus. See `engine::Options::background`.
    let background = std::env::var("LOINTAIN_BACKGROUND").is_ok_and(|v| v == "1");
    let extension_list = lointain::extensions::read_all(&extensions, &dir.join("Profile"));
    let unpacked_extensions = extensions.clone();
    if let Err(e) = engine::start(engine::Options { extensions, data_dir: dir.join("Profile"), mute_audio: mute, mock_keychain, hidden: false, bench: false, background }) {
        eprintln!("lointain: {e}");
        std::process::exit(1);
    }
    engine::heartbeat();
    engine::listen_for_urls();

    let mods = if loaded.config.mods.enabled { mods::Mods::load(&dir.join("mods")) } else { mods::Mods::default() };
    let mut session_problem = None;
    let restored = if std::env::var("LOINTAIN_FRESH").is_err() {
        match files::read_session(&dir) {
            Ok(Some(saved)) if !loaded.config.restore_session => {
                Some((session::fresh_with_archives(&loaded.config.spaces, &saved), vec![]))
            }
            Ok(s) => s.and_then(|s| session::restore(&s)),
            Err(e) => {
                session_problem = Some(e);
                None
            }
        }
    } else {
        None
    };
    let (browser, history) = restored.unwrap_or_else(|| (Browser::first_run(&loaded.config.spaces), vec![]));
    let mut problems = loaded.problems.clone();
    problems.extend(mods.problems.clone());
    problems.extend(session_problem);
    problems.extend(missing);
    // Commands to Chromium, written to the file LOINTAIN_TRACE names when it is set.
    let mut state = State::with(dir.clone(), loaded.config, lointain_core::theme::Theme::default_theme(), browser, history, mods, engine::seam::live());
    state.saver = Some(files::Saver::new(&dir));
    // Chromium is starting: restored tabs out of view show asleep from the first frame, not
    // only once Chromium says it is ready (they would dim a moment after the window appears).
    state.sleep.starting = true;
    state.extension_icons = lointain::extensions::load_icons(&extension_list);
    state.extensions = extension_list;
    state.unpacked_extensions = unpacked_extensions;
    state.refresh_extension_access();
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
    let automated = background
        || std::env::var_os("LOINTAIN_POKE").is_some()
        || std::env::var_os("LOINTAIN_OPEN").is_some_and(|v| !v.is_empty());
    let open_welcome = !automated && state.b.tabs.is_empty() && !dir.join(".welcome-done").exists() && !dir.join("session.json").exists();
    if !problems.is_empty() {
        state.warn_all(&problems);
    } else if let Some(note) = loaded.notice {
        state.notify(note);
    } else if state.b.tabs.is_empty() && !open_welcome {
        state.notify("Press ⌘T to go anywhere. ⌘L edits the address, ⌘S hides the sidebar.");
    }
    if open_welcome {
        state.open_welcome();
    }
    if let Ok(u) = std::env::var("LOINTAIN_OPEN")
        && !u.is_empty()
    {
        let s = state.b.active_space;
        let _ = state.b.new_tab(s, &u);
    }
    engine::set_corner_radius(state.theme.radius.page as f64);
    lointain::INITIAL.with(|i| *i.borrow_mut() = Some(state));

    let mut app = App::new(lointain::spec())
        .on_quit(lointain::on_quit)
        .on_focus(lointain::on_focus)
        .chrome(Chrome { full_size_content: true, traffic_lights: Some((16.0, 13.0)), drag_regions: true })
        // Transparent, so `transparency` in config.toml can let the desktop show through the
        // frame. At "none" the frame fills the whole window, so it draws as an opaque one.
        .window_options(rune::WindowOptions::default().transparent(true));
    if background {
        // Its first open neither activates the app nor takes the keys. Not `accessory()`: that
        // sets winit's own policy at launch, over the one `engine::start` set, which can never
        // become active.
        app = app.open_inactive();
    }
    let bar = app.shared_window(lointain::bar_window());
    lointain::BAR_WINDOW.with(|b| *b.borrow_mut() = Some(bar));
    let drag = app.shared_window(lointain::drag_window());
    lointain::DRAG_WINDOW.with(|d| *d.borrow_mut() = Some(drag));
    let hover = app.shared_window(lointain::hover_window());
    lointain::HOVER_WINDOW.with(|h| *h.borrow_mut() = Some(hover));
    let status_w = app.shared_window(lointain::status_window());
    lointain::STATUS_WINDOW.with(|w| *w.borrow_mut() = Some(status_w));
    let toast_w = app.shared_window(lointain::toast_window());
    lointain::TOAST_WINDOW.with(|t| *t.borrow_mut() = Some(toast_w));
    let peek_w = app.shared_window(lointain::peek_window());
    lointain::PEEK_WINDOW.with(|p| *p.borrow_mut() = Some(peek_w));
    let preview_w = app.shared_window(lointain::preview_window());
    lointain::PREVIEW_WINDOW.with(|p| *p.borrow_mut() = Some(preview_w));
    let quick_w = app.shared_window(lointain::quick_window());
    lointain::QUICK_WINDOW.with(|q| *q.borrow_mut() = Some(quick_w));
    let nav_history_w = app.shared_window(lointain::nav_history_window());
    lointain::NAV_HISTORY_WINDOW.with(|n| *n.borrow_mut() = Some(nav_history_w));
    lointain::HAS_OVERLAY_WINDOWS.store(true, std::sync::atomic::Ordering::Release);
    let h = app.handle();
    engine::set_waker(move || h.wake());
    let h_files = app.handle();
    let h_ext = app.handle();
    let ipc_sock = lointain::ipc::live_socket_path(&dir);
    files::watch(
        dir,
        move || {
            lointain::FILES_CHANGED.store(true, std::sync::atomic::Ordering::SeqCst);
            h_files.wake();
        },
        move || {
            lointain::EXTENSIONS_CHANGED.store(true, std::sync::atomic::Ordering::SeqCst);
            h_ext.wake();
        },
    );
    let h = app.handle();
    lointain::ipc::start_server(ipc_sock, move || h.wake());
    let h = app.handle();
    lointain::hover_preview::set_waker(move || h.wake());
    let h = app.handle();
    lointain::SUGGESTER.with(|c| *c.borrow_mut() = Some(lointain::suggest::Suggester::new(move || h.wake())));
    lointain::HAS_SUGGESTER.store(true, std::sync::atomic::Ordering::Release);
    app.run();
    engine::shutdown();
}

/// Plays a recorded trace into real Chromium (hidden, unable to take focus) and says whether
/// Chromium still answers as recorded. Exit 0 when it does, 1 when not, 2 on a bad call.
fn check_trace(path: Option<&str>) -> i32 {
    let Some(path) = path else {
        eprintln!("usage: lointain --check-trace FILE");
        return 2;
    };
    let steps = match engine::seam::read_trace(std::path::Path::new(path)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("check-trace: {path}: {e}");
            return 2;
        }
    };
    if !steps.iter().any(|s| matches!(s, engine::seam::Step::Sent(_))) {
        eprintln!("check-trace: {path}: no steps in this trace (no `sent` line)");
        return 2;
    }
    let secs = std::env::var("LOINTAIN_CHECK_TIMEOUT").ok().and_then(|v| v.parse().ok()).unwrap_or(20.0);
    let dir = scratch_profile();
    let result = engine::check_trace(&steps, dir.clone(), std::time::Duration::from_secs_f64(secs));
    let _ = std::fs::remove_dir_all(&dir);
    match result {
        Err(e) => {
            eprintln!("check-trace: {e}");
            2
        }
        Ok((report, intruded)) => {
            let mut code = 0;
            if let Some(m) = &report.missing {
                println!("FAIL {path}: Chromium did not send {:?} (after {:?}) within {secs}s", m.expected, m.after);
                code = 1;
            }
            if let Some(e) = &report.trouble {
                println!("FAIL {path}: Chromium sent {e:?}, which the trace does not have and which is never noise");
                code = 1;
            }
            if intruded {
                println!("FAIL {path}: the check became the active app or showed a window");
                code = 1;
            }
            if code == 0 {
                println!("ok   {path}: Chromium still answers as recorded ({} events)", report.received.len());
                let none: Vec<String> = engine::seam::unanswered(&steps).into_iter().map(|(k, n)| if n > 1 { format!("{k} x{n}") } else { k }).collect();
                if !none.is_empty() {
                    println!("     sent, not checked (no event answers them): {}", none.join(", "));
                }
            }
            if code != 0 || std::env::var_os("LOINTAIN_DEBUG").is_some() {
                for e in &report.received {
                    println!("  got {}", serde_json::to_string(e).unwrap_or_default());
                }
            }
            code
        }
    }
}

/// A fresh profile for one hidden run, at its real path (Chromium refuses a cache path through
/// a symlink, and /var is one).
fn scratch_profile() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lointain-check-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir.canonicalize().unwrap_or(dir)
}

/// `--record-trace SCRIPT OUT`: sends the `sent` commands of SCRIPT (its `got` lines are
/// ignored) to hidden Chromium and writes what it answered to OUT, which must not exist yet.
/// SCRIPT's `#` header lines are kept. Exit 0 when written; 1, and nothing written, when a load
/// failed or did not end or the run took focus; 2 on a bad call.
fn record_trace(script: Option<&str>, out: Option<&str>) -> i32 {
    let (Some(script), Some(out)) = (script, out) else {
        eprintln!("usage: lointain --record-trace SCRIPT OUT");
        return 2;
    };
    let text = match std::fs::read_to_string(script) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("record-trace: {script}: {e}");
            return 2;
        }
    };
    let commands: Vec<engine::Command> = match engine::seam::parse_trace(&text) {
        Ok(steps) => steps.into_iter().filter_map(|s| if let engine::seam::Step::Sent(c) = s { Some(c) } else { None }).collect(),
        Err(e) => {
            eprintln!("record-trace: {script}: {e}");
            return 2;
        }
    };
    let file = match std::fs::File::create_new(out) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("record-trace: {out}: {e}");
            return 2;
        }
    };
    let dir = scratch_profile();
    // `# expect: a failed load of <url>` in the script: the flow means that load to fail, so
    // keep Chromium's answer to it. Any other failed load is still a problem.
    let failing = text.lines().find_map(|l| l.trim().strip_prefix("# expect: a failed load of ").map(str::trim));
    let result = engine::record_trace(&commands, dir.clone(), std::time::Duration::from_secs_f64(2.0), std::time::Duration::from_secs_f64(20.0), failing);
    let _ = std::fs::remove_dir_all(&dir);
    let (rec, intruded) = match result {
        Ok(r) => r,
        Err(e) => {
            let _ = std::fs::remove_file(out);
            eprintln!("record-trace: {e}");
            return 2;
        }
    };
    if !rec.problems.is_empty() || intruded {
        // Nothing written: a trace of a failed or unfinished load would test the app against it.
        let _ = std::fs::remove_file(out);
        for p in &rec.problems {
            eprintln!("record-trace: {p}");
        }
        if intruded {
            eprintln!("record-trace: the run became the active app or showed a window");
        }
        eprintln!("record-trace: nothing written to {out}; run it again");
        return 1;
    }
    let steps = rec.steps;
    use std::io::Write;
    let mut w = std::io::BufWriter::new(file);
    let written = (|| -> std::io::Result<()> {
        for line in text.lines().filter(|l| l.trim_start().starts_with('#')) {
            writeln!(w, "{line}")?;
        }
        writeln!(w, "{}", engine::seam::format_line())?;
        for s in &steps {
            writeln!(w, "{}", serde_json::to_string(s).map_err(std::io::Error::other)?)?;
        }
        w.flush()?;
        w.get_ref().sync_all()
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(out);
        eprintln!("record-trace: writing {out} failed: {e}; nothing kept");
        return 1;
    }
    println!("wrote {out}: {} commands, {} events", commands.len(), steps.len() - commands.len());
    0
}
