use super::*;

impl State {
    // ---- actions ----------------------------------------------------------------------------

    pub fn run(&mut self, a: Action, tx: &mut Tx) {
        self.reports.note(self.b.private_space().is_some(), a.id());
        let active = self.b.current().active;
        match a {
            Action::NewSpace => {
                self.close_appearance_picker();
                let n = self.b.spaces.iter().filter(|s| !s.private).count() + 1;
                self.b.new_space(&format!("Space {n}"));
                crate::spaces_footer::reveal_active(self);
                self.dirty = true;
            }
            Action::RenameSpace => {
                if !self.b.in_private() {
                    let cur = self.b.active_space;
                    if self.sidebar || self.peek.is_visible() {
                        self.start_space_rename(cur, tx);
                    } else {
                        self.open_rename_space_bar(cur, tx);
                    }
                }
            }
            Action::NewPrivate => self.open_private(),
            Action::EndPrivate => {
                if self.b.private_space().is_some() {
                    self.end_private()
                } else {
                    self.notify("No private browsing to end")
                }
            }
            Action::DeleteSpace if self.b.in_private() => self.end_private(),
            Action::DeleteSpace => {
                self.open_delete_space_popup(self.b.active_space, None, tx);
            }
            Action::ArchiveSpace => {
                // Nothing private goes to the shelf: letting go of that Space ends it.
                if self.b.in_private() {
                    self.open_end_private_popup(None, tx);
                } else {
                    let cur = self.b.active_space;
                    self.open_archive_space_popup(cur, None, tx);
                }
            }
            Action::ForgetUnusedLogins => {
                if !self.b.in_private() {
                    let jars = self.jar_map.kept.clone();
                    self.open_forget_jars_popup(jars, None, tx);
                }
            }
            Action::SignOutSpace => {
                if !self.b.in_private() {
                    let cur = self.b.active_space;
                    self.open_sign_out_space_popup(cur, None, tx);
                }
            }
            Action::Shelf => self.open_shelf(tx),
            Action::NextSpace => self.cycle_space(1),
            Action::PrevSpace => self.cycle_space(-1),
            Action::ToggleSidebar => {
                self.landed = None;
                let was_peeking = !self.sidebar && self.peek.is_visible();
                self.peek.hide_now();
                self.close_nav_history();
                self.nav_history.suppress_until_leave = true;
                self.sidebar = if was_peeking { true } else { !self.sidebar };
                if !self.sidebar {
                    self.hover_preview.dismiss_hard();
                    self.interrupt_drag(crate::drag::DragInterrupt::Cancel);
                    self.close_appearance_picker();
                    self.close_site_info();
                    self.renaming = None;
                    self.clear_new_space();
                }
                self.sidebar_anim = None;
            }
            Action::FocusSidebar => crate::sidebar_keys::toggle(self, tx),
            // The bar's own list of colours and transparency; again, and it closes.
            Action::Appearance => {
                let scope = CommandScope::Appearance;
                if self.bar.open && self.bar.scope == Some(BarScope::Command(scope)) {
                    self.close_bar(tx);
                } else {
                    self.open_bar(BarMode::NewTab, tx);
                    self.enter_command_scope(scope);
                    tx.instant();
                }
            }
            Action::Settings => {
                self.close_appearance_picker();
                self.close_site_info();
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::close(self, tx);
                }
                self.open_settings();
                if self.settings_active() {
                    tx.focus_when_shown("settings-search", false);
                }
            }
            Action::Welcome => {
                self.close_appearance_picker();
                self.close_site_info();
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::close(self, tx);
                }
                self.open_welcome();
                tx.animated();
            }
            Action::CloseTab => {
                if let Some(t) = active {
                    self.close(t);
                }
            }
            Action::PinTab => {
                if let Some(t) = active {
                    if self.b.pin(t).is_err() {
                        let _ = self.b.unpin(t);
                    }
                    self.dirty = true;
                }
            }
            Action::KeepTab => {
                if let Some(t) = active {
                    self.toggle_keep(t);
                }
            }
            Action::ReleaseTab => {
                if let Some(t) = active {
                    self.release_tab(t);
                }
            }
            Action::ReturnToOriginal => {
                if let Some(t) = active {
                    self.return_to_original(t);
                }
            }
            Action::UpdateSavedUrl => {
                if let Some(t) = active {
                    self.update_saved_url(t);
                }
            }
            Action::NewKeptFolder => {
                self.start_folder_editor(None, Section::Kept, vec![], tx);
            }
            Action::NewRegularFolder => {
                self.start_folder_editor(None, Section::Regular, vec![], tx);
            }
            Action::KeepFolder
            | Action::ReleaseFolder
            | Action::CloseFolderTabs
            | Action::LetGoFolder
            | Action::SplitInFolder
            | Action::DuplicateFolder
            | Action::SearchInFolder
            | Action::FolderColour => {
                if let Some(f) = self.bar_folder() {
                    self.run_folder_action(f, a, tx);
                }
            }
            Action::MoveTabUp | Action::MoveTabDown => {
                if let Some(t) = active
                    && self.b.nudge_tab(t, if a == Action::MoveTabUp { -1 } else { 1 }).is_ok()
                {
                    self.dirty = true;
                }
            }
            Action::Reload => {
                self.close_nav_history();
                if let Some(t) = active.filter(|t| !self.is_native_tab(*t)) {
                    if self.is_recovery_tab(t) {
                        self.retry_recovery(t);
                    } else {
                        self.hover_preview.on_tab_navigated(t);
                        self.engine.send(Command::Reload(t.0));
                    }
                }
            }
            Action::Back => {
                if let Some(t) = active.filter(|t| !self.is_native_tab(*t)) {
                    self.hover_preview.on_tab_navigated(t);
                    self.close_site_info();
                    self.close_nav_history();
                    self.engine.send(Command::Back(t.0));
                }
            }
            Action::Forward => {
                if let Some(t) = active.filter(|t| !self.is_native_tab(*t)) {
                    self.hover_preview.on_tab_navigated(t);
                    self.close_site_info();
                    self.close_nav_history();
                    self.engine.send(Command::Forward(t.0));
                }
            }
            Action::CopyUrl => self.copy_active_url(false, tx),
            Action::OpenConfig => {
                let now = std::time::Instant::now();
                if self.config_opened_at.is_some_and(|t| now.duration_since(t) < std::time::Duration::from_millis(800)) {
                    return;
                }
                self.config_opened_at = Some(now);
                let _ = std::process::Command::new("open").arg(&self.dir).spawn();
                self.notify_success("Opened the config folder. Edits apply as you save.");
            }
            Action::CheckForUpdates => {
                if !self.engine_live {
                    self.notify("Updates are only available in the packaged Lointain.app bundle.");
                    return;
                }
                if let Err(msg) = lointain_engine::check_for_updates() {
                    self.notify(msg);
                }
            }
            // Load unpacked sits behind Developer mode in Settings (its folder picker is the
            // Mac's, which a command must not open behind the person's back).
            // The person asked for it: macOS's folder picker, then Chromium loads it at once
            // (turning Developer mode on first, which Settings shows).
            Action::LoadExtension => {
                self.open_extensions_page();
                if self.engine_live {
                    crate::ext_manager::load_unpacked(self);
                } else {
                    self.notify("Chromium loads unpacked extensions once it has started");
                }
            }
            Action::ExtensionShortcuts => {
                self.open_extension_shortcuts();
            }
            Action::Extensions => self.open_extensions_page(),
            Action::ExtensionDeveloperMode => {
                self.open_extensions_page();
                match self.ext_bridge.snapshot.as_ref().map(|x| x.developer_mode) {
                    Some(on) => self.ext_request(lointain_core::ext_manage::ExtOp::SetDeveloperMode(!on), None),
                    None => self.notify("Developer mode is Chromium's: try again once Settings shows your extensions"),
                }
            }
            Action::History => {
                self.close_appearance_picker();
                self.close_site_info();
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::close(self, tx);
                }
                self.open_history();
                if self.history_active() {
                    tx.focus_when_shown(crate::history::SEARCH_KEY, false);
                }
            }
            Action::Downloads => self.open_downloads_drawer(tx),
            Action::ChromiumSettings => self.open_tab("chrome://settings"),
            Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => {
                let dir = match a {
                    Action::ZoomIn => 1,
                    Action::ZoomOut => -1,
                    _ => 0,
                };
                self.step_zoom(dir, false, tx);
            }
            Action::Print => {
                if let Some(id) = self.b.current().active.filter(|t| !self.is_native_tab(*t)) {
                    self.engine.send(Command::Print(id.0));
                }
            }
            Action::DevTools => {
                if let Some(id) = self.b.current().active.filter(|t| !self.is_native_tab(*t)) {
                    self.engine.send(Command::DevTools(id.0));
                }
            }
            Action::SplitWith => self.open_split_bar(tx),
            Action::NewTabInSplit => self.open_bar(BarMode::NewSplit, tx),
            Action::FlipSplit => self.flip_split(),
            Action::SwapSplit => self.swap_split(),
            Action::FocusOtherSplit => self.focus_other_split(),
            Action::Unsplit => self.end_split(),
            Action::SleepOthers => {
                // Private tabs never sleep: the private space is short-lived as it is.
                if !self.b.in_private() {
                    match self.sleep_others(tx.clock()) {
                        0 => self.notify("No other tab is awake here"),
                        1 => self.notify_success("1 tab asleep"),
                        n => self.notify_success(format!("{n} tabs asleep")),
                    }
                }
            }
            Action::DismissToast => {
                if self.visible_toast().is_some() {
                    self.dismiss_toast();
                }
            }
            Action::ToastAction => {
                if let Some(act) = self.visible_toast().and_then(|t| t.action.clone()) {
                    self.run_toast_action(&act, tx);
                }
            }
            Action::Feedback => crate::report::open_feedback(self, tx),
            Action::Quit => {
                self.quitting = true;
                tx.quit()
            }
        }
        tx.animated();
    }

    /// Only the permanent deletion dialog commits this action.
    pub(crate) fn delete_confirmed_space(&mut self, id: SpaceId) {
        if self.b.in_private() || !self.b.can_archive_normal() {
            return;
        }
        let Some(space) = self.b.space(id).filter(|sp| !sp.private) else { return };
        let name = space.name.clone();
        let jar = space.jar;
        // Reopen individual pages in the remaining Space with ⇧⌘T.
        let gone: Vec<(lointain_core::Tab, lointain_core::TabKind)> = space.ordered().filter_map(|t| self.b.tab(t).cloned().zip(space.tab_kind(t))).collect();
        match self.b.close_space(id) {
            Ok(closed) => {
                crate::spaces_footer::reveal_active(self);
                self.hover_preview.dismiss_hard();
                for &t in &closed {
                    self.hover_preview.on_tab_closed(t);
                }
                self.interrupt_drag(crate::drag::DragInterrupt::Cancel);
                for (tab, _) in gone.iter().rev() {
                    // They come back as plain tabs: the Space that kept them is gone.
                    self.note_closed(tab, lointain_core::TabKind::Regular, false, None);
                    if let Some(c) = self.closed.last_mut() {
                        c.space_name = name.clone();
                    }
                }
                self.held.seal();
                closed.iter().for_each(|t| self.engine.send(Command::CloseTab(t.0)));
                self.created.retain(|t| !closed.contains(t));
                // Its logins go with it: cookies now, the jar's folder at the next start.
                self.let_jar_go(jar);
                if let Some(t) = self.b.current().active {
                    self.ensure_engine_tab(t);
                }
                let n = closed.len();
                self.notify(if n == 0 { // sweep: allow, spans lines (a notice's wording); the space closing is what the delete tests check
                    format!("Deleted {name}")
                } else {
                    format!("Deleted {name} and its {n} tab{}. ⇧⌘T reopens them here, one at a time", if n == 1 { "" } else { "s" })
                });
                self.dirty = true;
            }
            Err(_) => self.notify("The last Space stays: make another one first"),
        }
    }

    pub fn run_mod(&mut self, id: &str, tx: &mut Tx) {
        let snapshot = mods::Snapshot {
            tabs: self
                .b
                .current()
                .ordered()
                .filter_map(|t| self.b.tab(t))
                .map(|t| (t.label(), t.url.clone(), Some(t.id) == self.b.current().active))
                .collect(),
            space: self.b.current().name.clone(),
        };
        match self.mods.run(id, snapshot) {
            Ok(effects) => {
                for e in effects {
                    match e {
                        mods::Effect::Open(u) => {
                            let u = match url::interpret(&u) {
                                Some(Typed::Url(u)) => u,
                                _ => u,
                            };
                            self.open_tab(&u)
                        }
                        mods::Effect::Search(q) => {
                            let u = url::search_url(&self.config.search.url, &q);
                            self.open_tab(&u)
                        }
                        mods::Effect::Run(a) => match Action::from_id(&a) {
                            Some(a) => self.run(a, tx),
                            None => self.warn(format!("A mod asked for \"{a}\", which is not a command")),
                        },
                        mods::Effect::Notify(t) => self.notify(t),
                    }
                }
            }
            Err(e) => self.warn(e),
        }
    }

    /// How much of the desktop shows through the window frame now: the config's transparency,
    /// except in private browsing's night look, which stays solid.
    pub fn glass(&self) -> f32 {
        if self.b.in_private() && crate::private::is_night(self) { 0.0 } else { self.config.glass() }
    }

    pub fn apply_theme(&mut self) {
        self.engine.host(Host::CornerRadius(self.theme.radius.page as f64));
        let sheet = lointain_core::theme::parse_hex(&self.theme.colors.sheet).expect("a colour");
        self.engine.host(Host::LoadingColour(self.theme.dark().then(|| [sheet[0], sheet[1], sheet[2]].map(|c| (c * 255.0).round() as u8))));
        // The extension popup panel takes the command bar's corners and edge, so it belongs
        // to the theme like the bar does; it fades in at half the bar's spring.
        let edge = &self.theme.borders.bar;
        let line = if edge.color.is_empty() { &self.theme.colors.line } else { &edge.color };
        let mut rgba = lointain_core::theme::parse_hex(line).unwrap_or([0.0; 4]).map(|c| c as f64);
        // The popup page is light when Light is picked (see [pages] scheme): a faint border would
        // vanish against a white popup and a white page under it, so a light popup gets a dark
        // hairline unless the bar's border is already strong on its own.
        let popup_light = self.config.pages.appearance() == Appearance::Light;
        if popup_light && rgba[3] < 0.5 {
            rgba = [0.0, 0.0, 0.0, 0.18];
        }
        self.engine.host(Host::PopoverLook(engine::PopoverLook { // sweep: allow, spans lines; settings_reach_the_engine asserts the PopoverLook host call
            radius: (self.theme.radius.bar as f64).min(16.0),
            edge: (edge.width as f64).max(if popup_light { 1.0 } else { 0.0 }),
            edge_rgba: rgba,
            fade: (self.theme.motion.bar as f64 * 0.55).min(0.3),
        }));
        self.shown = None;
    }

    /// Air in the light or in the dark, as the person picked: with System, as the Mac is now. Asked
    /// before every frame, so the window turns in the same frame as its glass; it answers true, and
    /// works, only when that changes.
    pub fn follow_appearance(&mut self) -> bool {
        let dark = match self.config.pages.appearance() {
            Appearance::Light => false,
            Appearance::Dark => true,
            Appearance::System => self.engine.system_dark() || crate::scenes::dark_mac(),
        };
        if dark == self.theme.dark() {
            return false;
        }
        self.theme = if dark { Theme::dark_theme() } else { Theme::default_theme() };
        self.apply_theme();
        true
    }

    /// Re-reads config, keys and mods after a file changed.
    pub fn reload(&mut self) {
        let loaded = files::load(&self.dir);
        let mut problems = loaded.problems;
        // A file that fails to parse keeps the last good values: a typo while editing never
        // drops the browser back to the defaults.
        let prev_config = self.config.clone();
        if loaded.config_ok {
            // The sidebar follows config.toml only when that setting itself changes, so another
            // edit never brings back a sidebar hidden with ⌘S.
            if loaded.config.sidebar.visible != self.config.sidebar.visible {
                self.sidebar = loaded.config.sidebar.visible;
                if self.sidebar {
                    self.peek.hide_now();
                }
            }
            self.config = loaded.config;
            self.history_expiry.config_read();
        }
        if self.config.mods.enabled {
            self.mods = Mods::load(&self.dir.join("mods"));
            problems.extend(self.mods.problems.clone());
        } else {
            self.mods = Mods::default();
        }
        self.mod_commands = self.mods.commands();
        match files::load_keys(&self.dir) {
            Ok(k) => self.set_keymap(k),
            Err(e) => problems.push(e),
        }
        self.apply_config();
        self.follow_appearance();
        self.apply_theme();
        if self.settings_active() {
            self.settings.sync_preserving_drafts(&prev_config, &self.config);
        }
        if std::env::var_os("LOINTAIN_DEBUG").is_some_and(|v| !v.is_empty()) {
            eprintln!("lointain: files reloaded: transparency {:?}", self.config.transparency);
        }
        if !problems.is_empty() {
            self.warn_all(&problems);
        } else {
            // The config file that was wrong is fine now: clear only config errors (active or held),
            // leaving unrelated errors like a failed download untouched.
            if self.toast.clear_source(lointain_core::toast::ToastSource::Config) {
                self.toast_last_clock = None;
                self.toast_measured_size = None;
            }
        }
    }

    /// Re-reads installed extensions (startup unpacked + Chromium profile) after Chromium updates
    /// its extension preferences. Returns true only when the visible extension list changed.
    pub fn reload_extensions(&mut self) -> bool {
        self.reload_extensions_checked().0
    }

    /// Like [`reload_extensions`], and also reports whether a previously loaded extension
    /// disappeared from disk while live Chromium is running, so the caller can ask Chromium for
    /// its authoritative `chrome.developerPrivate.getExtensionsInfo()` read.
    pub(crate) fn reload_extensions_checked(&mut self) -> (bool, bool) {
        let scan = crate::extensions::scan_disk_without_icons(&self.unpacked_extensions, &self.dir.join("Profile"));
        self.reconcile_extension_scan(scan, None)
    }

    /// Reconciles a pre-scanned off-thread [`crate::extensions::DiskSnapshot`] (disk reads, JSON
    /// parsing, manifest scan, and PNG icon decoding already completed off the main thread)
    /// against `ext_bridge.snapshot` and `known_extensions`.
    pub(crate) fn apply_extension_snapshot(&mut self, snap: crate::extensions::DiskSnapshot) -> (bool, bool) {
        let scan = crate::extensions::DiskScan {
            extensions: snap.extensions,
            access: snap.access,
            config_ids: snap.config_ids,
        };
        self.reconcile_extension_scan(scan, Some(snap.icons))
    }

    fn reconcile_extension_scan(
        &mut self,
        scan: crate::extensions::DiskScan,
        preloaded_icons: Option<HashMap<String, rune::Pixels>>,
    ) -> (bool, bool) {
        // Remember every extension, access record, and decoded icon seen in this session so a
        // transient disk gap (an in-flight Web Store update, or Chromium's PrefHashFilter +
        // GarbageCollectExtensions removing disk files while the extension is still loaded and
        // enabled in Chromium) never drops its dock button or crisp PNG icon.
        for e in &self.extensions {
            self.known_extensions.insert(e.id.clone(), e.clone());
        }
        for (id, acc) in &self.ext_manager.access {
            self.known_extension_access.insert(id.clone(), acc.clone());
        }
        for (id, px) in &self.extension_icons {
            self.known_extension_icons.insert(id.clone(), px.clone());
        }

        let mut next = scan.extensions;
        let mut next_access = scan.access;
        let disk_dropped = self.engine_live && self.extensions.iter().any(|prev| !next.iter().any(|e| e.id == prev.id));

        // What Chromium says is off stays out of the dock (a startup folder's files cannot say).
        if let Some(snap) = &self.ext_bridge.snapshot {
            next.retain(|e| snap.item(&e.id).is_none_or(|i| i.enabled()));
            // Anything Chromium still reports as enabled stays in the dock even if its folder or
            // Secure Preferences entry is missing on disk (a newly loaded unpacked folder before
            // prefs flush, an in-flight Web Store update, or a prefs reset while still running).
            for it in snap.items.iter().filter(|i| i.enabled()) {
                if next.iter().any(|e| e.id == it.id) {
                    continue;
                }
                if it.unpacked()
                    && let Some(dir) = it.path.as_deref().map(expand_home)
                    && let Some((e, manifest)) = crate::extensions::read_one_with_access(&dir, it.id.clone())
                {
                    next_access.entry(e.id.clone()).or_insert_with(|| crate::ext_manager::ExtensionAccess { manifest, profile: None });
                    next.push(e);
                } else if let Some(cached) = self.known_extensions.get(&it.id) {
                    if let Some(acc) = self.known_extension_access.get(&it.id) {
                        next_access.entry(it.id.clone()).or_insert_with(|| acc.clone());
                    }
                    next.push(cached.clone());
                }
            }
        } else if disk_dropped {
            // Live Chromium has not reported its extension list yet: hold onto previously loaded
            // extensions until `ext_refresh()` confirms whether Chromium actually removed them.
            for prev in &self.extensions {
                if !next.iter().any(|e| e.id == prev.id) {
                    if let Some(acc) = self.ext_manager.access.get(&prev.id) {
                        next_access.entry(prev.id.clone()).or_insert_with(|| acc.clone());
                    }
                    next.push(prev.clone());
                }
            }
        }

        // Keep `next_access` aligned with the final visible extension list.
        next_access.retain(|id, _| next.iter().any(|e| e.id == *id));

        if next == self.extensions && next_access == self.ext_manager.access {
            return (false, disk_dropped);
        }
        if next != self.extensions {
            let mut icons = if let Some(mut pre) = preloaded_icons {
                pre.retain(|id, _| next.iter().any(|e| e.id == *id));
                pre
            } else {
                // Synchronous path: reuse already-decoded icons when the icon path is unchanged,
                // and decode only newly added or updated icons.
                let mut out = HashMap::with_capacity(next.len());
                for e in &next {
                    let unchanged_path = self.extensions.iter().find(|prev| prev.id == e.id).is_some_and(|prev| prev.icon == e.icon);
                    if unchanged_path && let Some(px) = self.extension_icons.get(&e.id) {
                        out.insert(e.id.clone(), px.clone());
                        continue;
                    }
                    if let Some(path) = &e.icon
                        && let Some(px) = crate::extensions::decode_png(path)
                    {
                        out.insert(e.id.clone(), px);
                    }
                }
                out
            };
            for e in &next {
                if !icons.contains_key(&e.id) {
                    if let Some(px) = self.known_extension_icons.get(&e.id) {
                        icons.insert(e.id.clone(), px.clone());
                    } else if let Some(path) = &e.icon
                        && let Some(px) = crate::extensions::decode_png(path)
                    {
                        icons.insert(e.id.clone(), px);
                    }
                }
            }
            self.extension_icons = icons;
            self.extensions = next;
        }
        self.ext_manager.access = next_access;
        (true, disk_dropped)
    }

    // ---- link preview & external lightweight window -----------------------------------------

    fn alloc_preview_key(&mut self) -> engine::TabKey {
        let key = engine::LINK_PREVIEW_BASE + self.next_preview_key;
        self.next_preview_key = self.next_preview_key.wrapping_add(1);
        key
    }

    /// Closes an active in-app Link Preview silently (without changing focus), used when another
    /// navigation or overlay takes over (tab switch, space switch, command bar, end private).
    pub fn close_link_preview_quiet(&mut self) {
        if let Some(preview) = self.link_preview.take() {
            self.engine.send(Command::CloseTab(preview.key));
        }
        self.hide_preview_overlay();
    }

    pub(super) fn hide_preview_overlay(&mut self) {
        if let Some((win_num, _, _)) = self.preview_cef_rect.take() {
            self.engine.host(Host::ShowPreview { host_window: win_num, tab: None, rect: [0.0; 4], corner_radius: crate::link_preview::CARD_RADIUS as f64 });
        }
        if self.preview_overlay_rect.take().is_some()
            && let Some(w) = &self.preview_window
        {
            let _ = crate::overlay::show_preview_overlay(self.engine.as_mut(), w, None);
        }
    }

    pub(super) fn hide_quick_window(&mut self) {
        if let Some((win_num, _, _)) = self.quick_cef_rect.take() {
            self.engine.host(Host::ShowPreview { host_window: win_num, tab: None, rect: [0.0; 4], corner_radius: crate::link_preview::CARD_RADIUS as f64 });
        }
        if self.quick_window_rect.take().is_some()
            && let Some(w) = &self.quick_window
        {
            let _ = crate::overlay::show_quick_window(self.engine.as_mut(), w, None);
        }
    }

    /// Opens a live floating Link Preview above the originating content area.
    /// Never creates a sidebar tab, history visit, or session entry until promoted.
    pub fn open_link_preview(&mut self, from: Option<TabId>, url: &str, private: bool, tx: &mut Tx) {
        if url::is_internal(url) || !lointain_core::link_preview::is_web_url(url) {
            return;
        }
        let opener = from
            .and_then(|id| self.b.tab(id))
            .map(|t| t.space)
            .filter(|sp| self.b.space(*sp).is_some_and(|s| s.private == private));
        let source_space = if private {
            opener.or(self.b.private_space())
        } else {
            opener
                .or(Some(self.b.active_space).filter(|_| !self.b.in_private()))
                .or(self.b.private_return)
                .or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id))
        };
        let Some(source_space) = source_space else {
            return;
        };

        // Replace any existing in-app preview cleanly without leaking its CEF browser.
        self.close_link_preview_quiet();
        self.peek.hide_now();
        self.hover_preview.dismiss_hard();
        self.dismiss_tab_menu_quiet();
        self.dismiss_page_menu_quiet();
        crate::switcher::dismiss_quiet(self);
        self.close_site_info();
        self.close_zoom_popover();

        let key = self.alloc_preview_key();
        let clean = url::strip_pdf_navpanes(url);
        let nav_url = url::with_pdf_navpanes_hidden(&clean);
        // In the jar of the space it would become a tab in.
        let jar = self.b.space_jar(source_space).unwrap_or_default().0;
        if private {
            self.engine.send(Command::CreatePrivateTab { tab: key, url: nav_url });
        } else {
            self.engine.send(Command::CreateTab { tab: key, url: nav_url, jar });
        }
        self.engine.send(Command::FocusPage(key));

        self.link_preview = Some(crate::link_preview::LinkPreview {
            jar,
            key,
            source_tab: from,
            source_space,
            private,
            url: clean.clone(),
            title: String::new(),
            loading: true,
            secure: clean.starts_with("https://"),
            failed: false,
            demo: None,
        });
        tx.animated();
    }

    /// Dismisses the active in-app Link Preview and restores focus to the originating tab/page.
    pub fn dismiss_link_preview(&mut self, tx: &mut Tx) -> bool {
        let Some(preview) = self.link_preview.take() else {
            return false;
        };
        self.engine.send(Command::CloseTab(preview.key));
        self.hide_preview_overlay();

        // Restore focus to the originating tab (or active page in the current space).
        let target = preview
            .source_tab
            .filter(|id| self.b.tab(*id).is_some_and(|t| t.open && t.space == self.b.active_space))
            .or(self.b.current().active);
        if let Some(id) = target {
            if self.is_native_tab(id) {
                self.engine.send(Command::FocusUi);
            } else {
                self.engine.send(Command::FocusPage(id.0));
            }
        } else {
            self.engine.send(Command::FocusUi);
        }
        tx.animated();
        true
    }

    /// Promotes the active in-app Link Preview into a real tab in its originating space, keeping
    /// the live CEF WebContents (scroll position, DOM, history) via `Command::PromoteTab`.
    pub fn promote_link_preview(&mut self, tx: &mut Tx) -> Option<TabId> {
        let preview = self.link_preview.take()?;
        self.hide_preview_overlay();

        // Enforce private isolation: a private preview can ONLY promote into the private space.
        let target_space = if preview.private {
            self.b.private_space()
        } else {
            Some(preview.source_space)
                .filter(|sp| self.b.space(*sp).is_some_and(|s| !s.private))
                .or(Some(self.b.active_space).filter(|_| !self.b.in_private()))
                .or(self.b.private_return)
                .or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id))
        };
        let Some(space) = target_space else {
            self.engine.send(Command::CloseTab(preview.key));
            return None;
        };

        let clean = url::strip_pdf_navpanes(&preview.url);
        let Ok(id) = self.b.new_tab(space, &clean) else {
            self.engine.send(Command::CloseTab(preview.key));
            return None;
        };
        if let Some(t) = self.b.tab_mut(id) {
            if !preview.title.is_empty() {
                t.title = preview.title.clone();
            }
            t.loading = preview.loading;
        }
        self.secure.insert(id, preview.secure);
        self.promote_page(preview.key, id, preview.private, preview.jar, &clean);
        if space != self.b.active_space {
            let _ = self.b.switch_space(space);
        }
        let _ = self.b.select_tab(id);
        if !preview.private {
            self.record_visit(id, &clean, &preview.title);
            self.dirty = true;
        } else {
            self.private_pages += 1;
        }
        self.engine.send(Command::FocusPage(id.0));
        tx.animated();
        Some(id)
    }

    /// Opens an HTTP(S) URL received from another macOS app in the standalone lightweight browser
    /// window, always in the normal (non-private) profile so it stays isolated from Private Night.
    pub fn open_quick_preview(&mut self, url: &str, tx: &mut Tx) {
        if url::is_internal(url) || !lointain_core::link_preview::is_web_url(url) {
            return;
        }
        if let Some(old) = self.quick_preview.take() {
            self.engine.send(Command::CloseTab(old.key));
        }
        self.hide_quick_window();

        let key = self.alloc_preview_key();
        let clean = url::strip_pdf_navpanes(url);
        let nav_url = url::with_pdf_navpanes_hidden(&clean);
        let frame = crate::link_preview::default_quick_frame(&self.engine.screen_areas(), self.engine.window_frame());
        // In the jar of the space it would become a tab in (see `promote_quick_preview`).
        let jar = self.quick_preview_space().and_then(|sp| self.b.space_jar(sp)).unwrap_or_default().0;
        self.engine.send(Command::CreateTab { tab: key, url: nav_url, jar });
        self.engine.send(Command::FocusPage(key));
        self.engine.send(Command::Activate);

        self.quick_preview = Some(crate::link_preview::QuickPreview {
            jar,
            key,
            url: clean.clone(),
            title: String::new(),
            loading: true,
            secure: clean.starts_with("https://"),
            failed: false,
            frame,
            demo: None,
        });
        tx.animated();
    }

    /// Closes the standalone lightweight external window without touching the main browser's tabs,
    /// spaces, session, or recents.
    pub fn dismiss_quick_preview(&mut self, tx: &mut Tx) -> bool {
        let Some(quick) = self.quick_preview.take() else {
            return false;
        };
        self.engine.send(Command::CloseTab(quick.key));
        self.hide_quick_window();
        tx.animated();
        true
    }

    /// The normal space a quick preview becomes a tab in: the current one, or during private
    /// browsing the space it was opened from.
    fn quick_preview_space(&self) -> Option<lointain_core::SpaceId> {
        if self.b.in_private() {
            self.b
                .private_return
                .filter(|sp| self.b.space(*sp).is_some_and(|s| !s.private))
                .or_else(|| self.b.spaces.iter().find(|s| !s.private).map(|s| s.id))
        } else {
            Some(self.b.active_space)
        }
    }

    /// Turns a preview's live page (`from`) into tab `id`'s page, keeping its scroll and history,
    /// when it lives in the tab's jar. Otherwise (the space it lands in has other logins) the
    /// preview closes and the tab opens its address afresh in its own jar.
    fn promote_page(&mut self, from: lointain_engine::TabKey, id: TabId, private: bool, jar: u64, url: &str) {
        let made_in = if private { None } else { Some(lointain_core::JarId(jar)) };
        if self.b.tab_jar(id) == made_in {
            self.created.insert(id);
            self.note_page_jar(id, made_in);
            self.engine.send(Command::PromoteTab { from, to: id.0 });
        } else {
            self.engine.send(Command::CloseTab(from));
            self.create_page(id, url::with_pdf_navpanes_hidden(url));
        }
    }

    /// Promotes the standalone lightweight external window into a real tab in a normal (non-private)
    /// space of the main browser window, leaving any open Private session isolated and intact.
    pub fn promote_quick_preview(&mut self, tx: &mut Tx) -> Option<TabId> {
        let quick = self.quick_preview.take()?;
        self.hide_quick_window();

        let Some(space) = self.quick_preview_space() else {
            self.engine.send(Command::CloseTab(quick.key));
            return None;
        };

        let clean = url::strip_pdf_navpanes(&quick.url);
        let Ok(id) = self.b.new_tab(space, &clean) else {
            self.engine.send(Command::CloseTab(quick.key));
            return None;
        };
        if let Some(t) = self.b.tab_mut(id) {
            if !quick.title.is_empty() {
                t.title = quick.title.clone();
            }
            t.loading = quick.loading;
        }
        self.secure.insert(id, quick.secure);
        self.promote_page(quick.key, id, false, quick.jar, &clean);
        if space != self.b.active_space {
            let _ = self.b.switch_space(space);
        }
        let _ = self.b.select_tab(id);
        self.record_visit(id, &clean, &quick.title);
        self.dirty = true;
        self.engine.send(Command::FocusPage(id.0));
        self.engine.send(Command::Activate);
        tx.animated();
        Some(id)
    }

    /// Copies the active tab's valid URL and shows the existing brief confirmation.
    /// Retires the automatic copy-shortcut discovery hint only when invoked via the real keyboard
    /// shortcut (`from_shortcut == true`) on a valid URL. Private use never writes persistent state.
    pub fn copy_active_url(&mut self, from_shortcut: bool, tx: &mut Tx) {
        let Some(u) = crate::copy_hint::active_copyable_url(self) else {
            return;
        };
        tx.copy(u);
        self.notify_success("Link copied");
        if from_shortcut {
            self.retire_copy_hint();
        } else {
            self.copy_hint.dismiss();
        }
    }

    /// Permanently retires the automatic copy-link shortcut hint for normal browsing (writing a
    /// minimal local UI marker with no URL), or for the current private session only (no disk write).
    pub fn retire_copy_hint(&mut self) {
        self.copy_hint.dismiss();
        if self.b.in_private() {
            self.copy_hint.learned_private = true;
        } else if !self.copy_hint.learned {
            self.copy_hint.learned = true;
            if let Some(saver) = &self.saver {
                saver.save_copy_hint_learned();
            } else {
                files::save_copy_hint_learned(&self.dir);
            }
        }
    }

    /// Runs a key's command by its keys.toml id (`bar.open`, `tab.3`, or any bar action id).
    pub fn shortcut(&mut self, id: &str, tx: &mut Tx) {
        // A question on screen is answered first: nothing is kept or let go under it.
        if self.confirm.is_some() && (lointain_core::keys::page_first(id) || matches!(id, "space.let_go" | "agent.open")) {
            return;
        }
        // The open bar's digits run its rows (`bar_numbers.rs`). One that reaches here was pressed
        // while Chromium held the keys for a moment: it goes to no tab.
        if self.bar.open && self.bar.mode != BarMode::Find && tab_number(id).is_some() {
            return;
        }
        match id {
            "folder.keep" | "folder.let_go" if self.bar_folder().is_none() => {
                if self.b.current().active.is_some() {
                    self.notify("This tab is not in a folder");
                }
            }
            "agent.open" | "agent.look" => crate::agent_pill::toggle(self, tx),
            "page.copy_url" => self.copy_active_url(true, tx),
            "bar.open" => {
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::stop_active(self);
                    self.open_bar(BarMode::NewTab, tx);
                } else if self.bar.open {
                    self.close_bar(tx);
                } else {
                    self.open_bar(BarMode::NewTab, tx);
                }
            }
            "bar.edit" => {
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::stop_active(self);
                }
                self.open_bar(BarMode::Edit, tx);
            }
            "find.open" => {
                if self.settings_active() {
                    tx.focus("settings-search", false);
                } else if self.history_active() {
                    // Its right-click menu holds the focus for as long as it is open.
                    self.history_ui.context = None;
                    tx.focus_when_shown(crate::history::SEARCH_KEY, false);
                } else {
                    crate::find::open(self, tx);
                }
            }
            "tab.reopen" => self.reopen(),
            "tab.next" => self.cycle_tab(1),
            "tab.prev" => self.cycle_tab(-1),
            "page.zoom_in" => self.step_zoom(1, true, tx),
            "page.zoom_out" => self.step_zoom(-1, true, tx),
            "page.zoom_reset" => self.step_zoom(0, true, tx),
            "extension.popup" => {
                if let Some(e) = self.extensions.iter().find(|e| e.page.is_some()).map(|e| e.id.clone()) {
                    crate::extensions::toggle_popup(self, &e);
                }
            }
            "keys.open" => {
                if self.bar.open && self.bar.mode == BarMode::Find {
                    crate::find::close(self, tx);
                }
                self.open_settings_section(crate::settings::Section::Shortcuts);
                tx.focus_when_shown("settings-search", false);
            }
            n if tab_number(n).is_some() => self.nth_tab(tab_number(n).unwrap()), // sweep: allow, the argument's type comes from the call, so it cannot be planted; three_tabs_next_previous_and_last checks ⌘1 and ⌘9
            n if space_number(n).is_some() => self.nth_space(space_number(n).unwrap()),
            other => match Action::from_id(other) {
                Some(a) => self.run(a, tx),
                None => eprintln!("lointain: no command {other:?} for a key"),
            },
        }
        tx.animated();
    }

    /// Opens the in-place Downloads sidebar view without leaving the current web page.
    pub fn open_downloads_drawer(&mut self, tx: &mut rune::Tx) {
        self.close_appearance_picker();
        self.close_site_info();
        self.close_zoom_popover();
        self.close_nav_history();
        if !self.sidebar {
            self.sidebar = true;
            self.sidebar_shown = 1.0;
        }
        self.downloads_drawer.open = true;
        tx.animated();
    }

    /// Closes the in-place Downloads sidebar view and returns to the tabs sidebar.
    pub fn close_downloads_drawer(&mut self, tx: &mut rune::Tx) {
        if !self.downloads_drawer.open {
            return;
        }
        self.downloads_drawer.open = false;
        self.downloads_drawer.reset_transient();
        tx.animated();
    }

    /// Hands the engine the settings it keeps itself: the download folder, the popup's corner.
    pub fn apply_config(&mut self) {
        let dir = files::resolve(&self.dir, &self.config.downloads.folder);
        self.engine.host(Host::DownloadDir(dir));
        self.engine.host(Host::PopoverLeft(self.config.sidebar.popup.eq_ignore_ascii_case("left")));
        self.apply_scheme();
    }

    /// Light or dark mode for websites and extension popups, from `[pages] scheme`. With System
    /// Chromium follows the Mac by itself, as the window does (`follow_appearance`).
    pub fn apply_scheme(&mut self) {
        if !self.engine_live && !self.engine.ready() {
            return;
        }
        let dark = match self.config.pages.appearance() {
            Appearance::Light => Some(false),
            Appearance::Dark => Some(true),
            Appearance::System => None,
        };
        self.engine.send(Command::SetColorScheme(dark));
    }

    /// Takes a new keymap: the window side reads it from `self`, the page side gets its table.
    pub fn set_keymap(&mut self, k: lointain_core::keys::Keymap) {
        self.engine.host(Host::PageKeys(k.page_table_for(self.pills.key)));
        if k.chords("bar.open").is_empty() && !self.keymap.chords("bar.open").is_empty() {
            self.notify("keys.toml leaves the command bar with no key. The New tab row still opens it.");
        }
        self.keymap = k;
    }

    /// Opens keys.toml in the default editor.
    pub fn open_keys(&mut self) {
        let f = self.dir.join("keys.toml");
        files::ensure_keys_file(&self.dir);
        let _ = std::process::Command::new("open").arg("-t").arg(&f).spawn();
        self.notify("Opened keys.toml. Save it and the new keys work at once.");
    }

    pub fn save_session(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        // jars.json follows the session: a lost session or an older build's save then finds each
        // space's jar by its name as it is now, never by a name it had at start. Written only
        // when it changed (a rename, a new or deleted space), not with every save.
        let jars = self.changed_jar_map().map(|(map, version)| (self.dir.join("Profile"), map, version));
        match (&self.saver, jars) {
            (Some(s), Some(j)) => s.save_with_jars(session::save(&self.b), j),
            (Some(s), None) => s.save(session::save(&self.b)),
            (None, Some((profile, map, version))) => crate::jars::write_jar_map_at(&profile, &map, version),
            (None, None) => {}
        }
    }
}

/// The number in `space.1` to `space.9`.
fn space_number(id: &str) -> Option<usize> {
    id.strip_prefix("space.")?.parse().ok().filter(|n| (1..=9).contains(n))
}

/// The number in `tab.1` to `tab.9`.
fn tab_number(id: &str) -> Option<u8> {
    id.strip_prefix("tab.")?.parse().ok().filter(|n| (1..=9).contains(n))
}

/// Chromium's `~/…` (its prettified path) as a full path.
fn expand_home(p: &str) -> std::path::PathBuf {
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => std::path::Path::new(&home).join(rest),
        _ => std::path::PathBuf::from(p),
    }
}
