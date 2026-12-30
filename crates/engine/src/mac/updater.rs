//! Dynamic Sparkle 2 bridge for in-app macOS updates.
//!
//! Loads `Contents/Frameworks/Sparkle.framework` at runtime via `NSBundle` so `cargo test` and
//! unbundled dev binaries need no compile-time link to Sparkle. When running inside a bundled
//! `Lointain.app` with both `SUFeedURL` and `SUPublicEDKey` in `Info.plist`, starts
//! `SPUStandardUpdaterController` on the main thread and exposes `check_for_updates()`.
#![allow(unsafe_code)]

use std::ptr;
use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{MainThreadMarker, msg_send};
use objc2_foundation::{NSBundle, NSString};

struct Controller(Retained<AnyObject>);
unsafe impl Send for Controller {}
unsafe impl Sync for Controller {}

enum InitState {
    Ready(Controller),
    Unavailable(&'static str),
}

static UPDATER: OnceLock<InitState> = OnceLock::new();

fn info_string(bundle: &NSBundle, key: &str) -> Option<String> {
    let k = NSString::from_str(key);
    let val = bundle.objectForInfoDictionaryKey(&k)?;
    let s = val.downcast_ref::<NSString>()?;
    let out = s.to_string();
    (!out.trim().is_empty()).then_some(out)
}

unsafe fn alloc_and_init_controller(ctrl_cls: &AnyClass) -> Option<Retained<AnyObject>> {
    unsafe {
        let alloc: *mut AnyObject = msg_send![ctrl_cls, alloc];
        let ctrl_ptr: *mut AnyObject = msg_send![
            alloc,
            initWithStartingUpdater: Bool::YES,
            updaterDelegate: ptr::null::<AnyObject>(),
            userDriverDelegate: ptr::null::<AnyObject>(),
        ];
        Retained::from_raw(ctrl_ptr)
    }
}

unsafe fn trigger_check_for_updates(ctrl: &AnyObject) {
    unsafe {
        let _: () = msg_send![ctrl, checkForUpdates: ptr::null::<AnyObject>()];
    }
}

fn init_updater() -> InitState {
    if MainThreadMarker::new().is_none() {
        return InitState::Unavailable("Update checks must run on the main thread.");
    }
    let main_bundle = NSBundle::mainBundle();
    let Some(frameworks_path) = main_bundle.privateFrameworksPath() else {
        return InitState::Unavailable("Updates are only available in the packaged Lointain.app bundle.");
    };
    let sparkle_path = format!("{frameworks_path}/Sparkle.framework");
    if !std::path::Path::new(&sparkle_path).exists() {
        return InitState::Unavailable("Updates are only available in the packaged Lointain.app bundle.");
    }

    if info_string(&main_bundle, "SUFeedURL").is_none() {
        return InitState::Unavailable("This build has no update feed URL configured.");
    }
    if info_string(&main_bundle, "SUPublicEDKey").is_none() {
        return InitState::Unavailable("This build has no update signing key configured.");
    }

    let ns_path = NSString::from_str(&sparkle_path);
    let Some(fw_bundle) = NSBundle::bundleWithPath(&ns_path) else {
        return InitState::Unavailable("Could not open Sparkle.framework.");
    };
    if !unsafe { fw_bundle.load() } {
        return InitState::Unavailable("Could not load Sparkle.framework.");
    }

    unsafe {
        let Some(ctrl_cls) = AnyClass::get(c"SPUStandardUpdaterController") else {
            return InitState::Unavailable("Sparkle controller class not found.");
        };
        match alloc_and_init_controller(ctrl_cls) {
            Some(c) => InitState::Ready(Controller(c)),
            None => InitState::Unavailable("Could not start Sparkle updater."),
        }
    }
}

/// Initializes Sparkle's automatic background updater when running inside a configured
/// `Lointain.app` bundle. No-op in dev/headless/unbundled runs.
pub fn start() {
    let _ = UPDATER.get_or_init(init_updater);
}

/// Triggers an explicit Sparkle "Check for Updates" sheet, or returns a user-facing reason when
/// running outside a Sparkle-enabled bundle.
pub fn check_for_updates() -> Result<(), String> {
    match UPDATER.get_or_init(init_updater) {
        InitState::Ready(ctrl) => {
            if MainThreadMarker::new().is_none() {
                return Err("Update checks must run on the main thread.".into());
            }
            unsafe {
                trigger_check_for_updates(&ctrl.0);
            }
            Ok(())
        }
        InitState::Unavailable(reason) => Err((*reason).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::ClassType;
    use objc2::define_class;
    use objc2::runtime::{Bool, NSObject};
    use std::sync::atomic::{AtomicBool, Ordering};

    static CHECK_CALLED: AtomicBool = AtomicBool::new(false);

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "LointainMockSparkleController"]
        struct MockSparkleController;

        impl MockSparkleController {
            #[unsafe(method(initWithStartingUpdater:updaterDelegate:userDriverDelegate:))]
            fn init_with_starting_updater(
                &self,
                starting: Bool,
                _updater_delegate: *const AnyObject,
                _user_driver_delegate: *const AnyObject,
            ) -> *mut AnyObject {
                assert!(starting.as_bool());
                self as *const Self as *mut AnyObject
            }

            #[unsafe(method(checkForUpdates:))]
            fn check_for_updates(&self, _sender: *const AnyObject) {
                CHECK_CALLED.store(true, Ordering::SeqCst);
            }
        }
    );

    #[test]
    fn bundle_and_sparkle_msg_send_encodings_match() {
        let main = NSBundle::mainBundle();
        assert_eq!(info_string(&main, "SUFeedURL"), None, "test binary has no Sparkle feed URL");
        assert!(
            check_for_updates().is_err(),
            "unbundled test process must return Unavailable error cleanly"
        );

        let ctrl_cls = MockSparkleController::class();
        unsafe {
            let ctrl = alloc_and_init_controller(ctrl_cls).expect("production alloc_and_init_controller");
            CHECK_CALLED.store(false, Ordering::SeqCst);
            trigger_check_for_updates(&ctrl);
            assert!(CHECK_CALLED.load(Ordering::SeqCst), "production trigger_check_for_updates must invoke selector");
        }
    }
}


