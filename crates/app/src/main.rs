//! Lointain's entry point. Order matters: Chromium's helpers exit inside `engine::boot`/`start`,
//! and the app class must exist before Rune touches `NSApp`.

#![cfg_attr(not(target_os = "macos"), allow(unused))]

use lointain::state::State;
use lointain::files;
use lointain_core::agent_row::Provider;
use lointain_core::{Browser, session};
use lointain_engine as engine;
use rune::{App, Chrome};

fn main() {
    // The components on their own (`scripts/components.sh`): no browser state, no Chromium.
    #[cfg(feature = "tooling")]
    if std::env::args().any(|a| matches!(a.as_str(), "--playground" | "--list-stories")) {
        lointain::stories::app().run();
        return;
    }
    // A headless run (`--snap`, `--tree`, `--scene`) draws the UI from demo data: no Chromium.
    let tooling = std::env::args().any(|a| matches!(a.as_str(), "--snap" | "--tree" | "--list-scenes" | "--scene" | "--script" | "--video"));
    if tooling || rune::tooling::headless_run().is_some() {
        App::new(lointain::spec()).prewarm_effects(rune::PrewarmEffects::AFFINE).run();
        return;
    }
    // CLI commands: fast commands (live IPC, config, theme, extensions, session client)
    // finish in <10ms without booting Chromium; `--headless` / `--headless-daemon` boot hidden Chromium.
    // The released app has only `lointain mcp`, which it starts itself (`cli::runs`).
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    if lointain_core::cli::is_cli_invocation(&cli_args) {
        use lointain_core::cli::{DEV, NO_COMMAND_LINE, parse_args, runs, with_env_token};
        let parsed = parse_args(&cli_args);
        if !DEV && !parsed.as_ref().is_ok_and(|p| runs(&p.cmd, DEV)) {
            lointain::cli::print_error(cli_args.iter().any(|a| a == "--json"), NO_COMMAND_LINE);
            std::process::exit(2);
        }
        let parsed = match parsed.and_then(|p| with_env_token(p, std::env::var("LOINTAIN_RUN_TOKEN").ok())) {
            Ok(p) => p,
            Err(e) => {
                lointain::cli::print_error(cli_args.iter().any(|a| a == "--json"), &e);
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
    #[cfg(target_os = "macos")]
    if let Some(i) = args.iter().position(|a| a == "--check-trace") {
        std::process::exit(check_trace(args.get(i + 1).map(String::as_str)));
    }
    // `--bench URL [SECS] [UI_LOAD_MS]`: the perf bench (scripts/perf-audit.sh). No focus taken.
    #[cfg(target_os = "macos")]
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
    // `--check-ext-api`: Settings → Extensions' calls played into hidden Chromium
    // (scripts/check-ext-api.sh). No window, no focus.
    #[cfg(target_os = "macos")]
    if args.iter().any(|a| a == "--check-ext-api") {
        let dir = scratch_profile();
        let r = engine::run_hidden(dir.clone(), lointain::ext_bridge::check_chromium);
        let _ = std::fs::remove_dir_all(&dir);
        let code = match r {
            Ok((Ok(lines), intruded)) => {
                for l in &lines {
                    println!("{l}");
                }
                if intruded {
                    println!("FAIL the check became the active app or showed a window");
                    1
                } else {
                    println!("ok   Chromium made every change Settings asks for");
                    0
                }
            }
            Ok((Err(e), _)) => {
                println!("FAIL {e}");
                1
            }
            Err(e) => {
                eprintln!("check-ext-api: {e}");
                2
            }
        };
        std::process::exit(code);
    }
    #[cfg(target_os = "macos")]
    if let Some(i) = args.iter().position(|a| a == "--record-trace") {
        std::process::exit(record_trace(args.get(i + 1).map(String::as_str), args.get(i + 2).map(String::as_str)));
    }
    let dir = files::config_dir();
    files::ensure_defaults(&dir);
    lointain::report::install_early_hooks(&dir);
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
    // The live checks (scripts/check-live.sh): the whole app, but under the desktop picture and never
    // the active app, so it takes no focus. See `engine::Options::background`.
    let background = std::env::var("LOINTAIN_BACKGROUND").is_ok_and(|v| v == "1");
    lointain::ext_mirror::shield_first_space(&dir.join("Profile"));
    let initial_ext_snap = lointain::extensions::scan_disk(&extensions, &dir.join("Profile"));
    let unpacked_extensions = extensions.clone();
    // Lointain's own, which clears Chromium's copy of the history: in no list of extensions.
    extensions.extend(lointain::history_sweep::install_extension(&dir.join("Profile")));
    // The session is read before Chromium starts: each space's cookie jar is a profile folder,
    // and deleted spaces' folders go (and an upgraded session's spaces are given a copy of the
    // original logins) only while Chromium holds none of them open.
    let mut session_problem = None;
    let fresh = std::env::var("LOINTAIN_FRESH").is_ok();
    let restored = if !fresh {
        match files::read_session(&dir) {
            Ok(Some(saved)) if !loaded.config.restore_session => session::restore_without_open_tabs(&saved),
            Ok(s) => s.and_then(|s| session::restore(&s)),
            Err(e) => {
                session_problem = Some(e);
                None
            }
        }
    } else {
        None
    };
    let from_session = restored.is_some();
    let mut browser = restored.unwrap_or_else(Browser::new_profile);
    browser.saw_time(session::unix_now_secs());
    // Jar folders already on disk: whatever the session says, no new space is given one of them
    // (a lost, unreadable or empty session would otherwise start numbering on top of them).
    let profile = dir.join("Profile");
    let on_disk = engine::jars_on_disk(&profile);
    browser.reserve_jars(&on_disk);
    // The session cannot say which jar folder is whose, though folders exist: it has no jars
    // (the first start after the upgrade quit before it saved, or an older build saved over it),
    // or it was lost. Each space takes its jar back from the map the last start wrote; nothing
    // is copied again, and no folder is removed on a guess.
    let guessed = !on_disk.is_empty() && (!from_session || !browser.jar_seeds.is_empty());
    // jars.json is read, settled and written under its lock, until the drops are done: a
    // `lointain spaces jars forget` run meanwhile waits, and its change is never lost.
    let jars_lock = lointain::jars::lock_jars(&profile);
    let prev_map = lointain::jars::read_jar_map(&profile);
    let mut start_empty = vec![];
    if guessed {
        start_empty = browser.adopt_jar_map(&prev_map, &on_disk);
    }
    // Jars no space names are kept (the first space takes the original profile back, unless it
    // was ever let go): a folder is only ever removed when jars.json records it as let go
    // (`JarMap::dropped`).
    let mut jar_map = browser.settle_jars(&prev_map, &on_disk);
    start_empty.retain(|n| browser.spaces.iter().any(|s| &s.name == n && !s.private && s.jar.0 != 0 && !on_disk.contains(&s.jar.0)));
    // An upgrade's copies are made only from a session that restored and names every jar.
    let seeding = from_session && !fresh && session_problem.is_none() && !guessed;
    let plan = browser.jar_plan();
    let seed: Vec<u64> = if seeding { plan.seed.iter().map(|j| j.0).collect() } else { vec![] };
    // jars.json, not the session, says whether the first space's reset still has to empty the
    // original profile: written before the reset acted, marked done below once it is.
    browser.wipe_original = false;
    if !jar_map.kept.is_empty() {
        let names: Vec<String> = jar_map.kept.iter().map(|(n, j)| if n.is_empty() { format!("jar {j}") } else { format!("{n} (jar {j})") }).collect();
        eprintln!("lointain: kept the logins of {} that no space uses now; `lointain spaces jars` lists them", names.join(", "));
    }
    // Which jar each space has is written before any copy or removal (a start that follows a
    // crash or an older build's save finds them, `adopt_jar_map`); the drops and the reset's
    // wipe are done and recorded as done before Chromium starts.
    lointain::jars::tidy_jars_before_chromium(&jars_lock, &profile, &mut jar_map, seed);
    drop(jars_lock);
    // As each Space's profile opens, Chromium reads which extensions it is to have.
    lointain::ext_mirror::note_own(&profile, &on_disk);
    lointain::ext_mirror::write_files(&profile, initial_ext_snap.store.as_deref());
    // Chromium reads a file as an extension asks for its app: the links have to be there first.
    if let Err(e) = lointain::native_apps::link(&profile, &lointain::native_apps::sources(&files::home())) {
        eprintln!("lointain: extensions may not reach the Mac apps they work with: {e}");
    }
    if let Err(e) = engine::start(engine::Options { extensions, data_dir: dir.join("Profile"), mute_audio: mute, mock_keychain, hidden: false, bench: false, background, save_passwords: loaded.config.privacy.save_passwords, jars: None }) {
        eprintln!("lointain: {e}");
        std::process::exit(1);
    }
    // After Chromium's start, which installs handlers of its own.
    if let Err(e) = lointain::signals::quit_on_signals(engine::ask_quit) {
        eprintln!("lointain: signals will not quit cleanly: {e}");
    }
    // Only now: a second start on the same profile has ended by itself.
    let last_run = lointain::report::start(&dir);
    engine::heartbeat();
    engine::listen_for_urls();
    // Only once Chromium started: it ends a second start on the same profile.
    let history = lointain::history_store::HistoryStore::open(&dir);

    let startup_config_problems = loaded.problems.clone();
    let mut startup_keys_problems = Vec::new();
    let had_session_problem = session_problem.is_some();
    let had_missing_ext = !missing.is_empty();
    let mut problems = loaded.problems.clone();
    problems.extend(session_problem);
    if from_session && !start_empty.is_empty() {
        problems.push(format!("{} could not be matched to their logins and start signed out.", start_empty.join(", ")));
    }
    // An upgraded space whose copy of your logins failed starts signed out: say which.
    for j in engine::jar_seed_failures() {
        if let Some(sp) = browser.spaces.iter().find(|s| s.jar.0 == j) {
            problems.push(format!("Your logins could not be copied into {}: it starts signed out.", sp.name));
        }
    }
    problems.extend(missing);
    // Commands to Chromium, written to the file LOINTAIN_TRACE names when it is set.
    let keep_history = loaded.config_ok.then_some(loaded.config.history.keep_days);
    let startup_config_ok = loaded.config_ok;
    let startup_rejected_keys = loaded.rejected_keys.clone();
    let mut state = State::with(dir.clone(), loaded.config, lointain_core::theme::Theme::default_theme(), browser, vec![], engine::seam::live());
    state.seed_config_load(startup_config_ok, startup_rejected_keys);
    state.use_history(history);
    problems.extend(state.history_store.problem());
    state.saver = Some(files::Saver::new(&dir));
    state.reports.begin(last_run);
    if !loaded.problems.is_empty() {
        state.reports.record_subsystem_failure(false, "startup.config");
    }
    if had_session_problem {
        state.reports.record_subsystem_failure(false, "startup.session");
    }
    if (from_session && !start_empty.is_empty()) || !engine::jar_seed_failures().is_empty() {
        state.reports.record_subsystem_failure(false, "startup.jars");
    }
    if had_missing_ext {
        state.reports.record_subsystem_failure(false, "startup.extensions");
    }
    if state.history_store.problem().is_some() {
        state.reports.record_subsystem_failure(false, "startup.history");
    }
    state.history_sweeps = lointain::history_sweep::HistorySweeps::read(&dir);
    state.history_expiry = lointain::history_expiry::HistoryExpiry::start(keep_history);
    // What ⌥↵ in the bar starts: the person's own agent, with this program serving its tools.
    // What a Lointain that died left running and in the temporary folder.
    std::thread::spawn(|| {
        let tmp = std::env::temp_dir();
        lointain::agent_proc::sweep_leftovers(&tmp);
        lointain::browser_db::sweep_leftovers(&tmp);
    });
    state.tasks.starter = std::env::current_exe().ok().map(|lointain| lointain::agent_task::Starter {
        programs: [(Provider::Claude, "LOINTAIN_CLAUDE"), (Provider::Codex, "LOINTAIN_CODEX")].into_iter().filter_map(|(p, var)| Some((p, std::env::var_os(var).filter(|v| !v.is_empty())?.into()))).collect(),
        lointain,
        terminal: !background,
    });
    lointain::agent_task::look_for_agents(&mut state);
    state.chatgpt.reload(&dir);
    // jars.json as this start wrote it: every save of the session rewrites it from here.
    state.jar_map = jar_map;
    // Chromium is starting: restored tabs out of view show asleep from the first frame, not
    // only once Chromium says it is ready (they would dim a moment after the window appears).
    state.sleep.starting = true;
    let ext_watch = files::ExtensionWatch {
        unpacked: unpacked_extensions.clone(),
        initial_extensions: initial_ext_snap.extensions.clone(),
        initial_access: initial_ext_snap.access.clone(),
        initial_icons: initial_ext_snap.icons.clone(),
        initial_store: initial_ext_snap.store.clone(),
    };
    state.extension_icons = initial_ext_snap.icons;
    state.extensions = initial_ext_snap.extensions;
    state.everywhere_extensions = Some(initial_ext_snap.config_ids);
    state.ext_mirror = lointain::ext_mirror::ExtMirror::at_start(&profile, initial_ext_snap.store, &on_disk);
    state.unpacked_extensions = unpacked_extensions;
    state.ext_manager.access = initial_ext_snap.access;
    match files::load_keys(&dir) {
        Ok(k) => state.set_keymap(k),
        Err(e) => {
            startup_keys_problems.push(e.clone());
            problems.push(e);
            state.set_keymap(Default::default());
        }
    }
    state.seed_file_problems(startup_config_problems, startup_keys_problems);
    state.saved_window = files::read_window(&dir);
    state.pills.place = files::read_agent_place(&dir);
    state.apply_config();
    state.follow_appearance();
    state.apply_theme();
    let priority_hosts: std::collections::HashSet<String> = state
        .b
        .tabs
        .values()
        .filter_map(|t| lointain_core::url::host(&t.url))
        .collect();
    state.host_icons = files::load_icons_for(&dir, &priority_hosts);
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
    if !automated {
        engine::start_updater();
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
        .on_window(|w| lointain::MAIN_WINDOW.with(|m| *m.borrow_mut() = Some(w.clone())))
        .chrome(Chrome { full_size_content: true, traffic_lights: Some(lointain_ui::window_buttons::AT), drag_regions: true })
        // Register Rune's shader-backed layer hooks up front (and warm the affine pass off-thread)
        // so animated scale transitions and overlays never prepare a shader-backed layer before
        // `LAYER_SHADER_EFFECTS_HOOK` is registered.
        .prewarm_effects(rune::PrewarmEffects::AFFINE)
        // Transparent, so `transparency` in config.toml can let the desktop show through the
        // frame. At "none" the frame fills the whole window, so it draws as an opaque one.
        .window_options(rune::WindowOptions::default().transparent(true));
    if background {
        // Its first open neither activates the app nor takes the keys. Not `accessory()`: that
        // sets winit's own policy at launch, over the one `engine::start` set, which can never
        // become active.
        app = app.open_inactive();
    }
    // All 9 overlay windows (Bar, Drag, Hover, Status, Toast, Peek, Preview, Quick, NavHistory)
    // are opened lazily on first use via `tx.open_shared_window` so startup and browsing allocate
    // zero unused Metal swapchains and IOSurfaces. Under `LOINTAIN_MEM_AUDIT_PLANT=eager_overlays`
    // (or `all` / `no_cap`), eagerly allocate all 9 as before.
    if engine::planted_memory_regression("eager_overlays") {
        for o in lointain::Overlay::ALL {
            let w = app.shared_window(o.spec());
            lointain::OVERLAY_WINDOWS.with(|slots| slots.borrow_mut()[o as usize] = Some(w));
        }
    }
    lointain::HAS_OVERLAY_WINDOWS.store(true, std::sync::atomic::Ordering::Release);
    let h = app.handle();
    engine::set_waker(move || h.wake());
    let h_files = app.handle();
    let h_ext = app.handle();
    let ipc_sock = lointain::ipc::live_socket_path(&dir);
    let _file_watcher = files::watch(
        dir,
        ext_watch,
        move |delta| {
            lointain::signal_file_changes(delta);
            h_files.wake();
        },
        move |snap| {
            lointain::push_extension_snapshot(snap);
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
#[cfg(target_os = "macos")]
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
#[cfg(target_os = "macos")]
fn scratch_profile() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lointain-check-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir.canonicalize().unwrap_or(dir)
}

/// `--record-trace SCRIPT OUT`: sends the `sent` commands of SCRIPT (its `got` lines are
/// ignored) to hidden Chromium and writes what it answered to OUT, which must not exist yet.
/// SCRIPT's `#` header lines are kept. Exit 0 when written; 1, and nothing written, when a load
/// failed or did not end or the run took focus; 2 on a bad call.
#[cfg(target_os = "macos")]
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
    // `LOINTAIN_RECORD_PROFILE`: record into that profile folder and keep it, so a second run
    // reads what the first wrote (scripts/check-jar-upgrade.sh).
    let kept = std::env::var_os("LOINTAIN_RECORD_PROFILE").map(std::path::PathBuf::from);
    let dir = kept.clone().unwrap_or_else(scratch_profile);
    // `# expect: a failed load of <url>` in the script: the flow means that load to fail, so
    // keep Chromium's answer to it. Any other failed load is still a problem.
    let failing = text.lines().find_map(|l| l.trim().strip_prefix("# expect: a failed load of ").map(str::trim));
    let result = engine::record_trace(&commands, dir.clone(), std::time::Duration::from_secs_f64(2.0), std::time::Duration::from_secs_f64(20.0), failing);
    if kept.is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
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
