use super::*;

const MENU_ID_ZOOM_IN: i32 = cef::sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32 + 11;
const MENU_ID_ZOOM_OUT: i32 = cef::sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32 + 12;
const MENU_ID_ZOOM_RESET: i32 = cef::sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32 + 13;
const MENU_ID_ZOOM_CONTROLS: i32 = cef::sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32 + 14;
const MENU_ID_LINK_PREVIEW: i32 = cef::sys::cef_menu_id_t::MENU_ID_USER_FIRST as i32 + 20;

static NEXT_PAGE_MENU_REQ: AtomicU64 = AtomicU64::new(1);

struct PendingPageMenu {
    req: u64,
    tab: PageKey,
    callback: RunContextMenuCallback,
    allowed_commands: std::collections::HashSet<i32>,
}

/// Decision for dispatching a `Command::PageMenuCommand` against the currently pending CEF menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageMenuDispatch {
    /// Forward `command_id` to `RunContextMenuCallback::cont`.
    Execute(i32),
    /// Reject an invalid/disabled/fabricated command by calling `RunContextMenuCallback::cancel`.
    Cancel,
    /// `req` does not match the active pending menu (already dismissed/cancelled/superseded).
    IgnoreStale,
}

/// Chromium `RuntimeStyle::CHROME` extension context-menu command ID range
/// (`chrome/app/chrome_command_ids.h`: `IDC_EXTENSIONS_CONTEXT_CUSTOM_FIRST = 49000`,
/// `chrome/browser/extensions/context_menu_matcher.cc`: `kMaxExtensionCustomCommands = 1000`,
/// `IDC_EXTENSIONS_CONTEXT_CUSTOM_LAST = 50000`, verified against pinned Chromium 158.0.8127.108).
pub const IDC_EXTENSIONS_CONTEXT_CUSTOM_FIRST: i32 = 49000;
pub const IDC_EXTENSIONS_CONTEXT_CUSTOM_LAST: i32 = 50000;

/// Returns `true` iff `command_id` lies in Chromium's `ContextMenuMatcher` extension command range.
///
/// In pinned Chromium 158.0.8127.108 + CEF 158.0.7:
/// - `CefContextMenuObserver::ExecuteCommandCallback` invokes `RenderViewContextMenu::ExecuteCommand`
///   on the root menu model.
/// - `ContextMenuMatcher` creates every extension submenu with `delegate_ = RenderViewContextMenu`
///   and records all nested leaves in a flat `extension_item_map_`.
/// - `RenderViewContextMenu::ExecuteCommand` checks `ContextMenuMatcher::IsExtensionsCustomCommandId`
///   (`49000..=50000`) and dispatches directly to `extension_items_.ExecuteCommand(...)`, never
///   reaching `DUMP_WILL_BE_NOTREACHED()`.
/// - By contrast, non-extension submenus backed by separate `ui::SimpleMenuModel::Delegate`s
///   (e.g. macOS `TextServicesContextMenu` Writing Direction `103 -> 104..=106` and Speech
///   `100 -> 101..=102`) are outside this range and trap (`SIGTRAP`) if dispatched on the root menu.
pub fn is_extension_menu_command(command_id: i32) -> bool {
    (IDC_EXTENSIONS_CONTEXT_CUSTOM_FIRST..=IDC_EXTENSIONS_CONTEXT_CUSTOM_LAST).contains(&command_id)
}

/// Collects every executable, enabled leaf `command_id` offered by `items` that can be safely
/// dispatched through CEF's root `RunContextMenuCallback::cont(command_id, event_flags)`.
///
/// Allows:
/// - Enabled root-level leaf commands (`command_id > 0`).
/// - Enabled nested leaf commands inside enabled Chromium extension submenus (every ancestor
///   submenu container and the leaf itself must be enabled and satisfy [`is_extension_menu_command`]).
///
/// Rejects separators, disabled items, descendants of any disabled submenu, submenu container IDs,
/// and all non-extension submenus (such as macOS Writing Direction and Speech).
pub fn collect_allowed_menu_commands(items: &[ContextMenuItem]) -> std::collections::HashSet<i32> {
    fn visit_extension_submenu(items: &[ContextMenuItem], out: &mut std::collections::HashSet<i32>) {
        for item in items {
            if item.separator || !item.enabled || !is_extension_menu_command(item.command_id) {
                continue;
            }
            if !item.submenu.is_empty() {
                visit_extension_submenu(&item.submenu, out);
            } else {
                out.insert(item.command_id);
            }
        }
    }

    let mut out = std::collections::HashSet::new();
    for item in items {
        if item.separator || !item.enabled {
            continue;
        }
        if !item.submenu.is_empty() {
            if is_extension_menu_command(item.command_id) {
                visit_extension_submenu(&item.submenu, &mut out);
            }
        } else if item.command_id > 0 {
            out.insert(item.command_id);
        }
    }
    out
}

/// Returns `true` iff `command_id` is in [`collect_allowed_menu_commands`].
pub fn is_valid_menu_command(items: &[ContextMenuItem], command_id: i32) -> bool {
    command_id > 0 && collect_allowed_menu_commands(items).contains(&command_id)
}

pub(crate) fn resolve_page_menu_command(
    active: Option<(u64, &std::collections::HashSet<i32>)>,
    req: u64,
    command_id: i32,
) -> PageMenuDispatch {
    let Some((active_req, allowed)) = active else {
        return PageMenuDispatch::IgnoreStale;
    };
    if active_req != req {
        return PageMenuDispatch::IgnoreStale;
    }
    if allowed.contains(&command_id) {
        PageMenuDispatch::Execute(command_id)
    } else {
        PageMenuDispatch::Cancel
    }
}

thread_local! {
    static PENDING_PAGE_MENU: RefCell<Option<PendingPageMenu>> = const { RefCell::new(None) };
}

/// Executes a native Chromium context-menu command (`command_id`) for the active menu `req`.
///
/// Only enabled root-level leaves and enabled nested extension submenu leaves (validated via
/// [`collect_allowed_menu_commands`]) are forwarded to `RunContextMenuCallback::cont`; fabricated,
/// disabled, disabled-ancestor, submenu-container, and unsupported non-extension submenu IDs cancel
/// the callback cleanly instead.
pub fn page_menu_command(req: u64, command_id: i32) {
    let (dispatch, cb) = PENDING_PAGE_MENU.with(|cell| {
        let mut slot = cell.borrow_mut();
        let active = slot.as_ref().map(|p| (p.req, &p.allowed_commands));
        let dispatch = resolve_page_menu_command(active, req, command_id);
        let cb = match dispatch {
            PageMenuDispatch::Execute(_) | PageMenuDispatch::Cancel => slot.take().map(|p| p.callback),
            PageMenuDispatch::IgnoreStale => None,
        };
        (dispatch, cb)
    });
    match (dispatch, cb) {
        (PageMenuDispatch::Execute(id), Some(cb)) => {
            cb.cont(id, EventFlags::default());
        }
        (PageMenuDispatch::Cancel, Some(cb)) => {
            if debug() {
                eprintln!(
                    "[page-menu] refused invalid/disabled command_id={command_id} for req={req}; cancelling callback"
                );
            }
            cb.cancel();
        }
        _ => {}
    }
}

/// Cancels the pending CEF context-menu callback for `req` without executing a Chromium command.
pub fn page_menu_cancel(req: u64) {
    let cb = PENDING_PAGE_MENU.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().is_some_and(|p| p.req == req) {
            slot.take().map(|p| p.callback)
        } else {
            None
        }
    });
    if let Some(cb) = cb {
        cb.cancel();
    }
}

pub(crate) fn cancel_page_menu_for_tab(tab: PageKey) {
    let prev = PENDING_PAGE_MENU.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().is_some_and(|p| p.tab == tab) {
            slot.take()
        } else {
            None
        }
    });
    if let Some(p) = prev {
        p.callback.cancel();
        emit(Event::PageContextMenuDismiss { req: p.req });
    }
}

fn strip_menu_mnemonic(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if let Some(&next) = chars.peek() {
                if next == '&' {
                    out.push('&');
                    chars.next();
                }
                continue;
            }
        }
        out.push(c);
    }
    out.trim().to_string()
}

fn capture_menu_model(model: &MenuModel, depth: u8) -> Vec<ContextMenuItem> {
    let mut items = Vec::new();
    let count = model.count();
    for i in 0..count {
        if model.is_visible_at(i) == 0 {
            continue;
        }
        let kind = model.type_at(i);
        if kind == MenuItemType::SEPARATOR {
            if !items.is_empty() && !items.last().is_some_and(|x: &ContextMenuItem| x.separator) {
                items.push(ContextMenuItem {
                    command_id: -1,
                    label: String::new(),
                    enabled: false,
                    checked: false,
                    separator: true,
                    submenu: Vec::new(),
                });
            }
            continue;
        }
        let command_id = model.command_id_at(i);
        let label = strip_menu_mnemonic(&CefString::from(&model.label_at(i)).to_string());
        if label.is_empty() {
            continue;
        }
        let enabled = model.is_enabled_at(i) != 0;
        let checked = matches!(kind, MenuItemType::CHECK | MenuItemType::RADIO) && model.is_checked_at(i) != 0;
        let submenu = if kind == MenuItemType::SUBMENU {
            if depth >= 6 {
                continue;
            }
            let sub = model.sub_menu_at(i).map(|sub| capture_menu_model(&sub, depth + 1)).unwrap_or_default();
            if sub.is_empty() {
                continue;
            }
            sub
        } else {
            if command_id <= 0 {
                continue;
            }
            Vec::new()
        };
        items.push(ContextMenuItem {
            command_id,
            label,
            enabled,
            checked,
            separator: false,
            submenu,
        });
    }
    while items.last().is_some_and(|x| x.separator) {
        items.pop();
    }
    items
}

fn media_type_code(m: ContextMenuMediaType) -> u8 {
    if m == ContextMenuMediaType::IMAGE {
        1
    } else if m == ContextMenuMediaType::VIDEO {
        2
    } else if m == ContextMenuMediaType::AUDIO {
        3
    } else if m == ContextMenuMediaType::CANVAS {
        4
    } else if m == ContextMenuMediaType::FILE {
        5
    } else if m == ContextMenuMediaType::PLUGIN {
        6
    } else {
        0
    }
}

wrap_context_menu_handler! {
    pub(crate) struct LointainContextMenu {
        key: SharedKey,
    }
    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            let key = self.key.get();
            if matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Stray | PageKey::Preview(_)) {
                return;
            }
            // Keep Chromium's native MenuModel intact (edit, spellcheck, selection, media, frame,
            // extensions); `run_context_menu` intercepts display and renders the native Lointain
            // Air / Private Night menu above CEF while forwarding Chromium commands through
            // `RunContextMenuCallback::cont`.
            if let Some(b) = browser {
                sync_tab_zoom(key, b);
            }
            let _ = (params, model);
        }
        fn run_context_menu(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
            callback: Option<&mut RunContextMenuCallback>,
        ) -> ::std::os::raw::c_int {
            let key = self.key.get();
            if matches!(key, PageKey::Popover | PageKey::Popup | PageKey::Stray | PageKey::Preview(_)) {
                return 0;
            }
            let (Some(params), Some(callback)) = (params, callback) else {
                return 0;
            };
            let req = NEXT_PAGE_MENU_REQ.fetch_add(1, Ordering::Relaxed);
            let native_items = model.map(|m| capture_menu_model(m, 0)).unwrap_or_default();
            let allowed_commands = collect_allowed_menu_commands(&native_items);
            if debug() {
                let format_item = |it: &ContextMenuItem| -> String {
                    if it.submenu.is_empty() {
                        format!("{}:{:?}(en={})", it.command_id, it.label, it.enabled)
                    } else {
                        let kids: Vec<String> = it
                            .submenu
                            .iter()
                            .filter(|c| !c.separator)
                            .map(|c| format!("{}:{:?}(en={},sub={})", c.command_id, c.label, c.enabled, c.submenu.len()))
                            .collect();
                        format!("{}:{:?}(en={},sub=[{}])", it.command_id, it.label, it.enabled, kids.join(", "))
                    }
                };
                let summary: Vec<String> = native_items
                    .iter()
                    .filter(|it| !it.separator)
                    .map(format_item)
                    .collect();
                eprintln!(
                    "[page-menu] req={req} tab={key} editable={} sel={} link={} items=[{}]",
                    params.is_editable() != 0,
                    !CefString::from(&params.selection_text()).to_string().is_empty(),
                    !CefString::from(&params.link_url()).to_string().is_empty(),
                    summary.join(", "),
                );
            }
            let prev = PENDING_PAGE_MENU.with(|cell| {
                cell.borrow_mut().replace(PendingPageMenu {
                    req,
                    tab: key,
                    callback: callback.clone(),
                    allowed_commands,
                })
            });
            if let Some(old) = prev {
                old.callback.cancel();
                emit(Event::PageContextMenuDismiss { req: old.req });
            }

            let page_x = params.xcoord();
            let page_y = params.ycoord();
            let pos = if let Some([rx, ry, _, _]) = page_rect(key) {
                [(rx + page_x as f64) as f32, (ry + page_y as f64) as f32]
            } else {
                #[cfg(target_os = "macos")]
                let fallback = mac::pointer_in_parent_top_left().unwrap_or([page_x as f32, page_y as f32]);
                #[cfg(not(target_os = "macos"))]
                let fallback = [page_x as f32, page_y as f32];
                fallback
            };

            let (private, can_back, can_forward, is_loading, zoom_percent, zoom_can_in, zoom_can_out) =
                match browser {
                    Some(b) => {
                        sync_tab_zoom(key, b);
                        let (zp, ci, co) = read_browser_zoom(b).unwrap_or((100, true, true));
                        (
                            in_private(b),
                            b.can_go_back() != 0,
                            b.can_go_forward() != 0,
                            b.is_loading() != 0,
                            zp,
                            ci,
                            co,
                        )
                    }
                    None => (false, false, false, false, 100, true, true),
                };

            let ctx = PageContextMenu {
                req,
                tab: key,
                pos,
                page_x,
                page_y,
                private,
                can_back,
                can_forward,
                is_loading,
                zoom_percent,
                zoom_can_in,
                zoom_can_out,
                page_url: CefString::from(&params.page_url()).to_string(),
                link_url: CefString::from(&params.link_url()).to_string(),
                source_url: CefString::from(&params.source_url()).to_string(),
                selection_text: CefString::from(&params.selection_text()).to_string(),
                is_editable: params.is_editable() != 0,
                has_image: params.has_image_contents() != 0,
                media_type: media_type_code(params.media_type()),
                native_items,
            };
            emit(Event::PageContextMenu(ctx));
            1
        }
        fn on_context_menu_dismissed(&self, _browser: Option<&mut Browser>, _frame: Option<&mut Frame>) {
            let key = self.key.get();
            let dropped = PENDING_PAGE_MENU.with(|cell| {
                let mut slot = cell.borrow_mut();
                if slot.as_ref().is_some_and(|p| p.tab == key) {
                    slot.take().map(|p| p.req)
                } else {
                    None
                }
            });
            if let Some(req) = dropped {
                emit(Event::PageContextMenuDismiss { req });
            }
        }
        fn on_context_menu_command(
            &self,
            browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            command_id: ::std::os::raw::c_int,
            _event_flags: EventFlags,
        ) -> ::std::os::raw::c_int {
            let key = self.key.get();
            match command_id {
                MENU_ID_LINK_PREVIEW => {
                    if let Some(p) = params {
                        let url = CefString::from(&p.link_url()).to_string();
                        if lointain_core::link_preview::is_web_url(&url) {
                            let private = browser.is_some_and(|b| in_private(b));
                            emit(Event::LinkPreview { from: key, url, private });
                            return 1;
                        }
                    }
                    0
                }
                MENU_ID_ZOOM_IN => {
                    zoom(key, 1);
                    emit(Event::ZoomMenu { tab: key });
                    1
                }
                MENU_ID_ZOOM_OUT => {
                    zoom(key, -1);
                    emit(Event::ZoomMenu { tab: key });
                    1
                }
                MENU_ID_ZOOM_RESET => {
                    zoom(key, 0);
                    emit(Event::ZoomMenu { tab: key });
                    1
                }
                MENU_ID_ZOOM_CONTROLS => {
                    emit(Event::ZoomMenu { tab: key });
                    1
                }
                _ => 0,
            }
        }
    }
}

#[cfg(test)]
mod page_menu_tests {
    use super::*;

    #[test]
    fn page_menu_command_validation_allows_root_and_extension_submenus_but_rejects_unsupported_submenus() {
        let items = vec![
            ContextMenuItem { command_id: 50154, label: "Undo".into(), enabled: false, checked: false, separator: false, submenu: vec![] },
            ContextMenuItem { command_id: 50156, label: "Select All".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
            ContextMenuItem { command_id: 50164, label: "Language Settings".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
            ContextMenuItem { command_id: -1, label: String::new(), enabled: false, checked: false, separator: true, submenu: vec![] },
            ContextMenuItem { command_id: 49000, label: "Single Ext Root".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
            ContextMenuItem {
                command_id: 49001,
                label: "Multi Ext Submenu".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![
                    ContextMenuItem { command_id: 49002, label: "Ext Leaf One".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                    ContextMenuItem { command_id: 49003, label: "Ext Leaf Disabled".into(), enabled: false, checked: false, separator: false, submenu: vec![] },
                    ContextMenuItem {
                        command_id: 49004,
                        label: "Ext Nested Group".into(),
                        enabled: true,
                        checked: false,
                        separator: false,
                        submenu: vec![ContextMenuItem { command_id: 49005, label: "Ext Deep Leaf".into(), enabled: true, checked: true, separator: false, submenu: vec![] }],
                    },
                    ContextMenuItem {
                        command_id: 49006,
                        label: "Ext Disabled Nested Group".into(),
                        enabled: false,
                        checked: false,
                        separator: false,
                        submenu: vec![ContextMenuItem { command_id: 49007, label: "Child Of Disabled Group".into(), enabled: true, checked: false, separator: false, submenu: vec![] }],
                    },
                    ContextMenuItem { command_id: 105, label: "Spoofed Non-Ext Child".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                ],
            },
            ContextMenuItem {
                command_id: 49010,
                label: "Disabled Root Ext Submenu".into(),
                enabled: false,
                checked: false,
                separator: false,
                submenu: vec![ContextMenuItem { command_id: 49011, label: "Child Of Disabled Root Ext".into(), enabled: true, checked: false, separator: false, submenu: vec![] }],
            },
            ContextMenuItem {
                command_id: 103,
                label: "Writing Direction".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![
                    ContextMenuItem { command_id: 104, label: "Default".into(), enabled: true, checked: true, separator: false, submenu: vec![] },
                    ContextMenuItem { command_id: 105, label: "Left to Right".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                    ContextMenuItem { command_id: 106, label: "Right to Left".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                    ContextMenuItem { command_id: 49099, label: "Spoofed Ext Inside Native Submenu".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                ],
            },
            ContextMenuItem {
                command_id: 100,
                label: "Speech".into(),
                enabled: true,
                checked: false,
                separator: false,
                submenu: vec![
                    ContextMenuItem { command_id: 101, label: "Start Speaking".into(), enabled: true, checked: false, separator: false, submenu: vec![] },
                    ContextMenuItem { command_id: 102, label: "Stop Speaking".into(), enabled: false, checked: false, separator: false, submenu: vec![] },
                ],
            },
        ];

        let allowed = collect_allowed_menu_commands(&items);
        for ok_id in [50156, 50164, 49000, 49002, 49005] {
            assert!(allowed.contains(&ok_id), "{ok_id} must be allowed");
            assert_eq!(resolve_page_menu_command(Some((7, &allowed)), 7, ok_id), PageMenuDispatch::Execute(ok_id));
            assert!(is_valid_menu_command(&items, ok_id));
        }
        for bad in [117, 50154, 49001, 49003, 49004, 49006, 49007, 49010, 49011, 49099, 103, 104, 105, 106, 100, 101, 102, -1] {
            assert!(!allowed.contains(&bad), "{bad} must be rejected");
            assert_eq!(resolve_page_menu_command(Some((7, &allowed)), 7, bad), PageMenuDispatch::Cancel);
            assert!(!is_valid_menu_command(&items, bad));
        }
        assert_eq!(resolve_page_menu_command(Some((8, &allowed)), 7, 49002), PageMenuDispatch::IgnoreStale);
        assert_eq!(resolve_page_menu_command(None, 7, 49002), PageMenuDispatch::IgnoreStale);
    }
}
