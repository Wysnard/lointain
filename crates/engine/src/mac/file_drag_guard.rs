    use std::cell::Cell;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicPtr, Ordering};

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, ProtocolObject, Sel};
    use objc2::{AnyThread, ClassType, Message, define_class, msg_send, sel};
    use objc2_app_kit::{NSDragOperation, NSDraggingItem, NSPasteboardItem, NSPasteboardTypeFileURL, NSView};
    use objc2_foundation::{NSArray, NSObject, NSPoint, NSURL};

    static ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    thread_local! {
        /// Synchronous per-event flag armed by `file_drag::attach` right before Rune invokes
        /// `beginDraggingSessionWithItems:event:source:` inside the same `sendEvent:` turn, and
        /// cleared unconditionally when `sendEvent:` exits. No wall-clock fallback timer.
        static ARMED: Cell<bool> = const { Cell::new(false) };
    }

    type BeginFn = unsafe extern "C-unwind" fn(
        *mut AnyObject,
        Sel,
        *mut AnyObject,
        *mut AnyObject,
        *mut AnyObject,
    ) -> *mut AnyObject;

    define_class!(
        /// Harmless no-op stand-in returned (autoreleased) when `file_drag_guard` fails closed.
        /// Satisfies `objc2-app-kit`'s non-optional `Retained<NSDraggingSession>` return type
        /// without invoking AppKit's real `beginDraggingSessionWithItems:event:source:` or writing
        /// anything to the dragging pasteboard.
        #[unsafe(super(NSObject))]
        #[name = "LointainRefusedDraggingSession"]
        struct RefusedDraggingSession;

        impl RefusedDraggingSession {
            #[unsafe(method(setAnimatesToStartingPositionsOnCancelOrFail:))]
            fn set_animates(&self, _animates: Bool) {}

            #[unsafe(method(setDraggingFormation:))]
            fn set_formation(&self, _formation: isize) {}
        }
    );

    /// Marks that Lointain's `file_drag` is synchronously initiating a native file drag within
    /// the current event turn.
    pub fn arm_file_drag() {
        ARMED.with(|c| c.set(true));
    }

    /// Clears any unconsumed armed token (called at the end of `sendEvent:` and on resign active).
    pub fn disarm_file_drag() {
        ARMED.with(|c| c.set(false));
    }

    fn take_armed_file_drag() -> bool {
        ARMED.with(|c| c.replace(false))
    }

    #[cfg(test)]
    pub fn is_installed() -> bool {
        !ORIGINAL.load(Ordering::Acquire).is_null()
    }

    fn source_class_name(source: *mut AnyObject) -> Option<&'static [u8]> {
        if source.is_null() {
            return None;
        }
        let obj = unsafe { &*source };
        Some(obj.class().name().to_bytes())
    }

    fn is_rune_drag_source(source: *mut AnyObject) -> bool {
        source_class_name(source) == Some(b"RuneDragOutSource")
    }

    fn is_chromium_view(view: *mut AnyObject) -> bool {
        if view.is_null() {
            return false;
        }
        let name = unsafe { &*view }.class().name().to_bytes();
        name.starts_with(b"WebContentsView") || name.starts_with(b"RenderWidgetHostView") || name.starts_with(b"Cef")
    }

    enum SanitizeItemOutcome {
        Replaced(Retained<NSPasteboardItem>),
        Unchanged,
        Refuse(&'static str),
    }

    pub(crate) enum SanitizeOutcome {
        Sanitized(Retained<NSArray<NSDraggingItem>>),
        Unchanged,
        Refuse(&'static str),
    }

    /// Strict file-only allowlist for a file `NSPasteboardItem`: if `pb_item` carries
    /// `public.file-url` (`NSPasteboardTypeFileURL`), validates it is a real `file://` URL and
    /// rebuilds it with **only** `NSPasteboardTypeFileURL` so no `public.utf8-plain-text` /
    /// `public.url` / local path string can ever leak regardless of Unicode normalization (NFC vs
    /// NFD) or filename encoding.
    ///
    /// When `require_file_url` is `true` (armed download drag), items missing a valid `file://`
    /// `NSPasteboardTypeFileURL` fail closed (`Refuse`).
    fn sanitize_pasteboard_item(pb_item: &NSPasteboardItem, require_file_url: bool) -> SanitizeItemOutcome {
        let file_url_type = unsafe { NSPasteboardTypeFileURL };
        let types = pb_item.types();
        let has_file_url_type = types.iter().any(|t| &*t == file_url_type);
        match pb_item.stringForType(file_url_type) {
            Some(file_url_ns) => {
                let valid_file_url = NSURL::URLWithString(&file_url_ns).is_some_and(|u| u.isFileURL());
                if !valid_file_url {
                    return SanitizeItemOutcome::Refuse("invalid file:// URL in NSPasteboardTypeFileURL");
                }
                if types.count() == 1 && &*types.objectAtIndex(0) == file_url_type {
                    return SanitizeItemOutcome::Unchanged;
                }
                let clean = NSPasteboardItem::new();
                clean.setString_forType(&file_url_ns, file_url_type);
                SanitizeItemOutcome::Replaced(clean)
            }
            None => {
                if has_file_url_type {
                    SanitizeItemOutcome::Refuse("unreadable NSPasteboardTypeFileURL on pasteboard item")
                } else if require_file_url {
                    SanitizeItemOutcome::Refuse("armed download drag item missing NSPasteboardTypeFileURL")
                } else {
                    SanitizeItemOutcome::Unchanged
                }
            }
        }
    }

    /// Validates and rewrites Rune `NSDraggingItem`s so every file item carries **only**
    /// `public.file-url` (preserving `draggingFrame` and `imageComponentsProvider`).
    ///
    /// Fails closed (`SanitizeOutcome::Refuse`) for null/non-array `items`, non-`NSDraggingItem`
    /// elements, unexpected pasteboard writer classes (anything other than `NSPasteboardItem`),
    /// malformed file URLs, or missing file URLs on an armed download drag.
    pub(crate) fn sanitize_dragging_items(
        items_ptr: *mut AnyObject,
        require_file_url: bool,
    ) -> SanitizeOutcome {
        if items_ptr.is_null() {
            return SanitizeOutcome::Refuse("null items array");
        }
        let is_arr: Bool = unsafe { msg_send![items_ptr, isKindOfClass: NSArray::<AnyObject>::class()] };
        if !is_arr.as_bool() {
            return SanitizeOutcome::Refuse("items argument is not an NSArray");
        }
        let items = unsafe { &*(items_ptr as *const NSArray<AnyObject>) };
        if items.count() == 0 {
            return if require_file_url {
                SanitizeOutcome::Refuse("empty items array for armed download drag")
            } else {
                SanitizeOutcome::Unchanged
            };
        }

        let mut changed = false;
        let mut out: Vec<Retained<NSDraggingItem>> = Vec::with_capacity(items.count());
        for raw_el in items.iter() {
            let Some(orig) = raw_el.downcast_ref::<NSDraggingItem>() else {
                return SanitizeOutcome::Refuse("items array contains non-NSDraggingItem element");
            };
            let raw_writer = orig.item();
            let Some(pb_item) = raw_writer.downcast_ref::<NSPasteboardItem>() else {
                return SanitizeOutcome::Refuse("unexpected pasteboard writer class (expected NSPasteboardItem)");
            };
            match sanitize_pasteboard_item(pb_item, require_file_url) {
                SanitizeItemOutcome::Replaced(clean) => {
                    let d = NSDraggingItem::initWithPasteboardWriter(
                        NSDraggingItem::alloc(),
                        ProtocolObject::from_ref(&*clean),
                    );
                    d.setDraggingFrame(orig.draggingFrame());
                    let provider = orig.imageComponentsProvider();
                    if !provider.is_null() {
                        unsafe { d.setImageComponentsProvider(Some(&*provider)) };
                    }
                    changed = true;
                    out.push(d);
                }
                SanitizeItemOutcome::Unchanged => {
                    out.push(orig.retain());
                }
                SanitizeItemOutcome::Refuse(reason) => {
                    return SanitizeOutcome::Refuse(reason);
                }
            }
        }
        if changed {
            SanitizeOutcome::Sanitized(NSArray::from_retained_slice(&out))
        } else {
            SanitizeOutcome::Unchanged
        }
    }

    /// Fails closed without invoking AppKit's real `beginDraggingSessionWithItems:event:source:`.
    /// Notifies `source` of cancellation if it responds to `draggingSession:endedAtPoint:operation:`
    /// and returns an autoreleased no-op [`RefusedDraggingSession`].
    unsafe fn refuse_drag_session(source: *mut AnyObject, reason: &str) -> *mut AnyObject {
        eprintln!("lointain: ERROR: file_drag_guard refused drag session (fail-closed): {reason}");
        let session: Retained<RefusedDraggingSession> = unsafe {
            msg_send![<RefusedDraggingSession as objc2::AllocAnyThread>::alloc(), init]
        };
        if !source.is_null() {
            let responds: Bool = unsafe {
                msg_send![source, respondsToSelector: sel!(draggingSession:endedAtPoint:operation:)]
            };
            if responds.as_bool() {
                let session_ptr = Retained::as_ptr(&session) as *mut AnyObject;
                let zero = NSPoint::new(0.0, 0.0);
                let none_op = NSDragOperation::None;
                unsafe {
                    let _: () = msg_send![
                        source,
                        draggingSession: session_ptr,
                        endedAtPoint: zero,
                        operation: none_op
                    ];
                }
            }
        }
        Retained::autorelease_return(session) as *mut AnyObject
    }

    unsafe fn dispatch_hooked(
        orig_slot: &AtomicPtr<c_void>,
        this: *mut AnyObject,
        cmd: Sel,
        items: *mut AnyObject,
        event: *mut AnyObject,
        source: *mut AnyObject,
    ) -> *mut AnyObject {
        let known_rune = is_rune_drag_source(source);
        let armed = !is_chromium_view(this) && take_armed_file_drag();
        let orig_ptr = orig_slot.load(Ordering::Acquire);
        if orig_ptr.is_null() {
            if known_rune || armed {
                return unsafe { refuse_drag_session(source, "missing original IMP") };
            }
            eprintln!("lointain: ERROR: file_drag_guard invoked without original IMP");
            return std::ptr::null_mut();
        }
        let orig: BeginFn = unsafe { std::mem::transmute(orig_ptr) };

        // Fail closed when Lointain armed a download file drag but Rune's dragging source changed
        // (e.g. class renamed/replaced): never rely on a timed heuristic or forward unsanitized.
        if armed && !known_rune {
            let cls = source_class_name(source)
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_else(|| "<null>".into());
            return unsafe {
                refuse_drag_session(
                    source,
                    &format!("unexpected NSDraggingSource class {cls:?} for armed download drag (expected \"RuneDragOutSource\")"),
                )
            };
        }

        if known_rune {
            return match sanitize_dragging_items(items, armed) {
                SanitizeOutcome::Sanitized(sanitized) => {
                    let sanitized_ptr = Retained::as_ptr(&sanitized) as *mut AnyObject;
                    let session = unsafe { orig(this, cmd, sanitized_ptr, event, source) };
                    drop(sanitized);
                    session
                }
                SanitizeOutcome::Unchanged => unsafe { orig(this, cmd, items, event, source) },
                SanitizeOutcome::Refuse(reason) => unsafe { refuse_drag_session(source, reason) },
            };
        }

        unsafe { orig(this, cmd, items, event, source) }
    }

    unsafe fn dispatch_hooked_guarded(
        orig_slot: &AtomicPtr<c_void>,
        this: *mut AnyObject,
        cmd: Sel,
        items: *mut AnyObject,
        event: *mut AnyObject,
        source: *mut AnyObject,
    ) -> *mut AnyObject {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            dispatch_hooked(orig_slot, this, cmd, items, event, source)
        })) {
            Ok(session) => session,
            Err(payload) => {
                super::log_hook_panic("NSView.beginDraggingSessionWithItems:event:source:", payload);
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                    refuse_drag_session(source, "internal panic in file_drag_guard")
                }))
                .unwrap_or(std::ptr::null_mut())
            }
        }
    }

    unsafe extern "C-unwind" fn hooked_begin_dragging(
        this: *mut AnyObject,
        cmd: Sel,
        items: *mut AnyObject,
        event: *mut AnyObject,
        source: *mut AnyObject,
    ) -> *mut AnyObject {
        unsafe { dispatch_hooked_guarded(&ORIGINAL, this, cmd, items, event, source) }
    }

    fn install_on_class(
        cls: &AnyClass,
        slot: &AtomicPtr<c_void>,
        hook: BeginFn,
    ) -> Result<(), &'static str> {
        if !slot.load(Ordering::Acquire).is_null() {
            return Ok(());
        }
        let Some(m) = cls.instance_method(sel!(beginDraggingSessionWithItems:event:source:)) else {
            eprintln!(
                "lointain: ERROR: file_drag_guard could not find -[{} beginDraggingSessionWithItems:event:source:]",
                cls.name().to_string_lossy()
            );
            return Err("missing beginDraggingSessionWithItems:event:source: method");
        };
        let hook_imp: Imp = unsafe { std::mem::transmute(hook) };
        let prev = unsafe { m.set_implementation(hook_imp) };
        let prev_ptr = prev as *mut c_void;
        if slot
            .compare_exchange(std::ptr::null_mut(), prev_ptr, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            // Another call won the race; restore its hook target.
            unsafe { m.set_implementation(prev) };
        }
        Ok(())
    }

    /// Installs the `NSView` drag-session pasteboard guard once on the main thread.
    pub fn install() -> Result<(), &'static str> {
        install_on_class(NSView::class(), &ORIGINAL, hooked_begin_dragging)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::cell::RefCell;
        use objc2::rc::autoreleasepool;
        use objc2::{Message, define_class};
        use objc2::runtime::NSObjectProtocol;
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString, NSPasteboardTypeURL, NSPasteboardWriting};
        use objc2_foundation::{NSObject, NSString, NSURL};

        static TEST_ORIGINAL: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

        thread_local! {
            static CAPTURED_ITEMS: RefCell<Option<Retained<NSArray<NSDraggingItem>>>> = const { RefCell::new(None) };
            static ENDED_OPS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
        }

        define_class!(
            #[unsafe(super(NSObject))]
            #[name = "LointainTestDragHost"]
            struct TestDragHost;

            unsafe impl NSObjectProtocol for TestDragHost {}

            impl TestDragHost {
                #[unsafe(method(beginDraggingSessionWithItems:event:source:))]
                fn begin_dragging(
                    &self,
                    items: *mut AnyObject,
                    _event: *mut AnyObject,
                    _source: *mut AnyObject,
                ) -> *mut AnyObject {
                    if !items.is_null() {
                        let arr = unsafe { &*(items as *const NSArray<NSDraggingItem>) };
                        CAPTURED_ITEMS.with(|c| *c.borrow_mut() = Some(arr.retain()));
                    }
                    std::ptr::null_mut()
                }
            }
        );

        define_class!(
            #[unsafe(super(NSObject))]
            #[name = "RuneDragOutSource"]
            struct FakeRuneDragSource;

            unsafe impl NSObjectProtocol for FakeRuneDragSource {}

            impl FakeRuneDragSource {
                #[unsafe(method(draggingSession:endedAtPoint:operation:))]
                fn ended(&self, _session: *mut AnyObject, _point: NSPoint, op: usize) {
                    ENDED_OPS.with(|e| e.borrow_mut().push(op));
                }
            }
        );

        define_class!(
            #[unsafe(super(NSObject))]
            #[name = "RenamedRuneDragSourceV2"]
            struct FakeRenamedDragSource;

            unsafe impl NSObjectProtocol for FakeRenamedDragSource {}

            impl FakeRenamedDragSource {
                #[unsafe(method(draggingSession:endedAtPoint:operation:))]
                fn ended(&self, _session: *mut AnyObject, _point: NSPoint, op: usize) {
                    ENDED_OPS.with(|e| e.borrow_mut().push(op));
                }
            }
        );

        unsafe extern "C-unwind" fn hooked_test_begin_dragging(
            this: *mut AnyObject,
            cmd: Sel,
            items: *mut AnyObject,
            event: *mut AnyObject,
            source: *mut AnyObject,
        ) -> *mut AnyObject {
            unsafe { dispatch_hooked_guarded(&TEST_ORIGINAL, this, cmd, items, event, source) }
        }

        fn make_rune_file_dragging_item(path: &str, extra_text: Option<&str>) -> (Retained<NSDraggingItem>, String, objc2_foundation::NSRect) {
            let ns_path = NSString::from_str(path);
            let url = NSURL::fileURLWithPath(&ns_path);
            let url_str = url.absoluteString().expect("file url string");

            // Simulate Rune `drag_out/macos.rs` pasteboard item for `DragItem::new().file(path)`.
            let pb_item = NSPasteboardItem::new();
            unsafe {
                pb_item.setString_forType(&url_str, NSPasteboardTypeFileURL);
                pb_item.setString_forType(&url_str, NSPasteboardTypeURL);
                pb_item.setString_forType(&NSString::from_str(extra_text.unwrap_or(path)), NSPasteboardTypeString);
            }
            let orig = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&*pb_item),
            );
            let expected_frame = objc2_foundation::NSRect::new(
                objc2_foundation::NSPoint::new(14.0, 22.0),
                objc2_foundation::NSSize::new(220.0, 50.0),
            );
            unsafe {
                orig.setDraggingFrame_contents(expected_frame, None);
            }
            (orig, url_str.to_string(), expected_frame)
        }

        fn assert_pasteboard_is_file_only(item: &NSDraggingItem, expected_url: &str, expected_frame: objc2_foundation::NSRect) {
            let got_frame = item.draggingFrame();
            assert_eq!(got_frame.origin.x, expected_frame.origin.x);
            assert_eq!(got_frame.origin.y, expected_frame.origin.y);
            assert_eq!(got_frame.size.width, expected_frame.size.width);
            assert_eq!(got_frame.size.height, expected_frame.size.height);

            let raw_writer = item.item();
            let clean_pb_item = raw_writer
                .downcast_ref::<NSPasteboardItem>()
                .expect("item must be NSPasteboardItem");
            let pb = NSPasteboard::pasteboardWithUniqueName();
            let writer_ref: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(clean_pb_item);
            let writers = NSArray::from_slice(&[writer_ref]);
            assert!(pb.writeObjects(&writers));

            unsafe {
                assert!(
                    pb.stringForType(NSPasteboardTypeString).is_none(),
                    "sanitized file drag must NEVER expose local path via NSPasteboardTypeString / text/plain"
                );
                assert!(
                    pb.stringForType(NSPasteboardTypeURL).is_none(),
                    "sanitized file drag must NEVER expose file:// via NSPasteboardTypeURL"
                );
                assert_eq!(
                    pb.stringForType(NSPasteboardTypeFileURL).map(|s| s.to_string()),
                    Some(expected_url.to_string()),
                    "NSPasteboardTypeFileURL must be preserved for Chromium Files & Finder"
                );
            }
            let legacy_type = NSString::from_str("NSFilenamesPboardType");
            assert!(
                pb.propertyListForType(&legacy_type).is_some(),
                "AppKit must still bridge NSFilenamesPboardType for Finder"
            );
            unsafe {
                let _: () = msg_send![&*pb, releaseGlobally];
            }
        }

        fn assert_refused_session_is_safe(session: *mut AnyObject) {
            assert!(!session.is_null(), "fail-closed must return non-null RefusedDraggingSession for objc2 Retained");
            let obj = unsafe { &*session };
            assert_eq!(obj.class().name().to_bytes(), b"LointainRefusedDraggingSession");
            unsafe {
                let _: () = msg_send![obj, setAnimatesToStartingPositionsOnCancelOrFail: Bool::YES];
                let _: () = msg_send![obj, setDraggingFormation: 0isize];
            }
        }

        #[test]
        fn install_succeeds_and_is_idempotent() {
            install().expect("NSView hook installation must succeed");
            assert!(is_installed());
            install().expect("second install must be idempotent");
            assert!(is_installed());
        }

        #[test]
        fn installed_hook_enforces_file_only_allowlist_and_fails_closed_for_unexpected_writers_or_sources() {
            install_on_class(TestDragHost::class(), &TEST_ORIGINAL, hooked_test_begin_dragging)
                .expect("test host swizzle must install");

            let host: Retained<TestDragHost> = unsafe { msg_send![TestDragHost::alloc(), init] };
            let rune_src: Retained<FakeRuneDragSource> = unsafe { msg_send![FakeRuneDragSource::alloc(), init] };
            let renamed_src: Retained<FakeRenamedDragSource> = unsafe { msg_send![FakeRenamedDragSource::alloc(), init] };

            let paths = [
                // ASCII with spaces
                "/Users/example-user/Downloads/secret report 2026.bin",
                // NFC accented (the exact case NSURL decomposes to NFD on macOS)
                "/Users/example-user/Downloads/résumé-été.bin",
                // NFD decomposed accented
                "/Users/example-user/Downloads/re\u{0301}sume\u{0301}-e\u{0301}te\u{0301}.bin",
                // Japanese Hiragana + Katakana
                "/Users/example-user/Downloads/テスト-ひらがな-カタカナ.bin",
                // Korean Hangul NFC
                "/Users/example-user/Downloads/한글-파일-테스트.bin",
                // Korean Hangul NFD Jamo
                "/Users/example-user/Downloads/\u{1112}\u{1161}\u{11AB}\u{1100}\u{1173}\u{11AF}.bin",
            ];

            // 1. Known `RuneDragOutSource` while armed: every Unicode path (and mismatched string)
            //    passes through the installed ObjC hook and arrives strictly file-only.
            for (i, path) in paths.iter().enumerate() {
                let extra = if i == 0 { Some("/some/unrelated/string/that/would/bypass/equality") } else { None };
                let (orig, expected_url, expected_frame) = make_rune_file_dragging_item(path, extra);
                let arr = NSArray::from_retained_slice(&[orig]);
                CAPTURED_ITEMS.with(|c| *c.borrow_mut() = None);
                arm_file_drag();
                unsafe {
                    let _: *mut AnyObject = msg_send![
                        &*host,
                        beginDraggingSessionWithItems: Retained::as_ptr(&arr),
                        event: std::ptr::null_mut::<AnyObject>(),
                        source: Retained::as_ptr(&rune_src),
                    ];
                }
                let captured = CAPTURED_ITEMS.with(|c| c.borrow_mut().take()).expect("hook must invoke original IMP");
                assert_eq!(captured.count(), 1);
                assert_pasteboard_is_file_only(&captured.objectAtIndex(0), &expected_url, expected_frame);
            }

            // 2. Renamed Rune `NSDraggingSource` class while armed: MUST FAIL CLOSED (never invoke
            //    original IMP, never leak, return safe non-null RefusedDraggingSession, cancel source).
            autoreleasepool(|_| {
                let (orig, _, _) = make_rune_file_dragging_item("/Users/example-user/Downloads/résumé-été.bin", None);
                let arr = NSArray::from_retained_slice(&[orig]);
                CAPTURED_ITEMS.with(|c| *c.borrow_mut() = None);
                ENDED_OPS.with(|e| e.borrow_mut().clear());
                arm_file_drag();
                let session: *mut AnyObject = unsafe {
                    msg_send![
                        &*host,
                        beginDraggingSessionWithItems: Retained::as_ptr(&arr),
                        event: std::ptr::null_mut::<AnyObject>(),
                        source: Retained::as_ptr(&renamed_src),
                    ]
                };
                assert!(
                    CAPTURED_ITEMS.with(|c| c.borrow_mut().take()).is_none(),
                    "unexpected source class on armed download drag must fail closed without invoking original IMP"
                );
                assert_refused_session_is_safe(session);
                assert_eq!(ENDED_OPS.with(|e| e.borrow().clone()), vec![0], "source must receive Cancelled (0)");
            });

            // 3. Unexpected pasteboard writer (NSURL directly instead of NSPasteboardItem) on
            //    `RuneDragOutSource`: MUST FAIL CLOSED!
            autoreleasepool(|_| {
                let url = NSURL::fileURLWithPath(&NSString::from_str("/Users/example-user/Downloads/url-writer.bin"));
                let url_writer: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&*url);
                let drag_item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), url_writer);
                let arr = NSArray::from_retained_slice(&[drag_item]);
                CAPTURED_ITEMS.with(|c| *c.borrow_mut() = None);
                ENDED_OPS.with(|e| e.borrow_mut().clear());
                arm_file_drag();
                let session: *mut AnyObject = unsafe {
                    msg_send![
                        &*host,
                        beginDraggingSessionWithItems: Retained::as_ptr(&arr),
                        event: std::ptr::null_mut::<AnyObject>(),
                        source: Retained::as_ptr(&rune_src),
                    ]
                };
                assert!(
                    CAPTURED_ITEMS.with(|c| c.borrow_mut().take()).is_none(),
                    "unexpected NSURL pasteboard writer must fail closed without invoking original IMP"
                );
                assert_refused_session_is_safe(session);
                assert_eq!(ENDED_OPS.with(|e| e.borrow().clone()), vec![0]);
            });

            // 4. Armed download drag with an NSPasteboardItem carrying ONLY string (missing
            //    NSPasteboardTypeFileURL): MUST FAIL CLOSED!
            autoreleasepool(|_| {
                let pb_item = NSPasteboardItem::new();
                unsafe {
                    pb_item.setString_forType(&NSString::from_str("/Users/example-user/Downloads/leak.bin"), NSPasteboardTypeString);
                }
                let drag_item = NSDraggingItem::initWithPasteboardWriter(
                    NSDraggingItem::alloc(),
                    ProtocolObject::from_ref(&*pb_item),
                );
                let arr = NSArray::from_retained_slice(&[drag_item]);
                CAPTURED_ITEMS.with(|c| *c.borrow_mut() = None);
                ENDED_OPS.with(|e| e.borrow_mut().clear());
                arm_file_drag();
                let session: *mut AnyObject = unsafe {
                    msg_send![
                        &*host,
                        beginDraggingSessionWithItems: Retained::as_ptr(&arr),
                        event: std::ptr::null_mut::<AnyObject>(),
                        source: Retained::as_ptr(&rune_src),
                    ]
                };
                assert!(
                    CAPTURED_ITEMS.with(|c| c.borrow_mut().take()).is_none(),
                    "armed download drag missing NSPasteboardTypeFileURL must fail closed"
                );
                assert_refused_session_is_safe(session);
                assert_eq!(ENDED_OPS.with(|e| e.borrow().clone()), vec![0]);
            });

            // 5. Explicit disarm (simulating end of sendEvent:) prevents stale armed state from
            //    interfering with a subsequent unrelated non-Rune drag (e.g. Chromium web drag).
            arm_file_drag();
            disarm_file_drag();
            let (orig, _, _) = make_rune_file_dragging_item("/Users/example-user/Downloads/unarmed.bin", None);
            let arr = NSArray::from_retained_slice(&[orig]);
            CAPTURED_ITEMS.with(|c| *c.borrow_mut() = None);
            unsafe {
                let _: *mut AnyObject = msg_send![
                    &*host,
                    beginDraggingSessionWithItems: Retained::as_ptr(&arr),
                    event: std::ptr::null_mut::<AnyObject>(),
                    source: Retained::as_ptr(&renamed_src),
                ];
            }
            let captured = CAPTURED_ITEMS.with(|c| c.borrow_mut().take()).expect("unarmed non-Rune drag must pass through");
            let raw_writer = captured.objectAtIndex(0).item();
            let pb_item = raw_writer
                .downcast_ref::<NSPasteboardItem>()
                .expect("item must be NSPasteboardItem");
            assert!(
                unsafe { pb_item.stringForType(NSPasteboardTypeString) }.is_some(),
                "unarmed non-Rune drag source must not be altered"
            );
        }

        #[test]
        fn preserves_explicit_non_path_text_drag_untouched_when_unarmed() {
            let pb_item = NSPasteboardItem::new();
            unsafe {
                pb_item.setString_forType(&NSString::from_str("hello world"), NSPasteboardTypeString);
            }
            let orig = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&*pb_item),
            );
            let arr = NSArray::from_retained_slice(&[orig]);
            assert!(
                matches!(
                    sanitize_dragging_items(Retained::as_ptr(&arr) as *mut AnyObject, false),
                    SanitizeOutcome::Unchanged
                ),
                "unarmed plain text drag without file URL must remain untouched"
            );
            assert!(
                matches!(
                    sanitize_dragging_items(Retained::as_ptr(&arr) as *mut AnyObject, true),
                    SanitizeOutcome::Refuse(_)
                ),
                "armed file drag without file URL must fail closed"
            );
        }

        #[test]
        fn panic_inside_hook_is_contained_and_fails_closed() {
            static PANIC_ORIG: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

            unsafe extern "C-unwind" fn panicking_orig(
                _this: *mut AnyObject,
                _cmd: Sel,
                _items: *mut AnyObject,
                _event: *mut AnyObject,
                _source: *mut AnyObject,
            ) -> *mut AnyObject {
                panic!("simulated Rust panic inside drag hook");
            }

            PANIC_ORIG.store(panicking_orig as *mut c_void, Ordering::Release);
            let rune_src: Retained<FakeRuneDragSource> = unsafe { msg_send![FakeRuneDragSource::alloc(), init] };
            let pb_item = NSPasteboardItem::new();
            unsafe {
                pb_item.setString_forType(&NSString::from_str("hello"), NSPasteboardTypeString);
            }
            let drag_item = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&*pb_item),
            );
            let arr = NSArray::from_retained_slice(&[drag_item]);

            autoreleasepool(|_| {
                ENDED_OPS.with(|e| e.borrow_mut().clear());
                let session = unsafe {
                    dispatch_hooked_guarded(
                        &PANIC_ORIG,
                        std::ptr::null_mut(),
                        sel!(beginDraggingSessionWithItems:event:source:),
                        Retained::as_ptr(&arr) as *mut AnyObject,
                        std::ptr::null_mut(),
                        Retained::as_ptr(&rune_src) as *mut AnyObject,
                    )
                };
                assert_refused_session_is_safe(session);
                assert_eq!(ENDED_OPS.with(|e| e.borrow().clone()), vec![0], "source must receive Cancelled (0) on panic");
            });
        }
    }
