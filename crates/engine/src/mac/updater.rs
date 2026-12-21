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
        let alloc: *mut AnyObject = msg_send![ctrl_cls, alloc];
        let ctrl_ptr: *mut AnyObject = msg_send![
            alloc,
            initWithStartingUpdater: Bool::YES,
            updaterDelegate: ptr::null::<AnyObject>(),
            userDriverDelegate: ptr::null::<AnyObject>(),
        ];
        match Retained::from_raw(ctrl_ptr) {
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
                let _: () = msg_send![&*ctrl.0, checkForUpdates: ptr::null::<AnyObject>()];
            }
            Ok(())
        }
        InitState::Unavailable(reason) => Err((*reason).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use objc2::{ClassType, define_class};
    use objc2_foundation::NSObject;

    static CHECK_CALLED: AtomicBool = AtomicBool::new(false);

    define_class!(
        /// Matches `SPUStandardUpdaterController`'s exact Objective-C selector signatures so
        /// debug `objc2` encoding checks verify our dynamic `msg_send!` calls without Sparkle.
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
        // Should return None or Some without encoding issues on the test binary's bundle.
        let _ = info_string(&main, "SUFeedURL");

        let ctrl_cls = MockSparkleController::class();
        unsafe {
            let alloc: *mut AnyObject = msg_send![ctrl_cls, alloc];
            let ctrl_ptr: *mut AnyObject = msg_send![
                alloc,
                initWithStartingUpdater: Bool::YES,
                updaterDelegate: ptr::null::<AnyObject>(),
                userDriverDelegate: ptr::null::<AnyObject>(),
            ];
            let ctrl = Retained::from_raw(ctrl_ptr).expect("mock controller init");
            CHECK_CALLED.store(false, Ordering::SeqCst);
            let _: () = msg_send![&*ctrl, checkForUpdates: ptr::null::<AnyObject>()];
            assert!(CHECK_CALLED.load(Ordering::SeqCst));
        }
    }
}
