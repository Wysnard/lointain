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
use objc2_foundation::NSString;

struct Controller(Retained<AnyObject>);
unsafe impl Send for Controller {}
unsafe impl Sync for Controller {}

enum InitState {
    Ready(Controller),
    Unavailable(&'static str),
}

static UPDATER: OnceLock<InitState> = OnceLock::new();

unsafe fn info_string(bundle: *const AnyObject, key: &str) -> Option<String> {
    let k = NSString::from_str(key);
    let val: *const AnyObject = unsafe { msg_send![bundle, objectForInfoDictionaryKey: &*k] };
    if val.is_null() {
        return None;
    }
    let ns_string_cls = AnyClass::get(c"NSString")?;
    let is_str: Bool = unsafe { msg_send![val, isKindOfClass: ns_string_cls] };
    if !is_str.as_bool() {
        return None;
    }
    let s: &NSString = unsafe { &*(val as *const NSString) };
    let out = s.to_string();
    (!out.trim().is_empty()).then_some(out)
}

fn init_updater() -> InitState {
    if MainThreadMarker::new().is_none() {
        return InitState::Unavailable("Update checks must run on the main thread.");
    }
    unsafe {
        let Some(ns_bundle_cls) = AnyClass::get(c"NSBundle") else {
            return InitState::Unavailable("NSBundle unavailable.");
        };
        let main_bundle: *const AnyObject = msg_send![ns_bundle_cls, mainBundle];
        if main_bundle.is_null() {
            return InitState::Unavailable("Updates are only available in the packaged Lointain.app bundle.");
        }

        let frameworks_path: *const NSString = msg_send![main_bundle, privateFrameworksPath];
        if frameworks_path.is_null() {
            return InitState::Unavailable("Updates are only available in the packaged Lointain.app bundle.");
        }
        let sparkle_path = format!("{}/Sparkle.framework", (&*frameworks_path).to_string());
        if !std::path::Path::new(&sparkle_path).exists() {
            return InitState::Unavailable("Updates are only available in the packaged Lointain.app bundle.");
        }

        if info_string(main_bundle, "SUFeedURL").is_none() {
            return InitState::Unavailable("This build has no update feed URL configured.");
        }
        if info_string(main_bundle, "SUPublicEDKey").is_none() {
            return InitState::Unavailable("This build has no update signing key configured.");
        }

        let ns_path = NSString::from_str(&sparkle_path);
        let fw_bundle: *const AnyObject = msg_send![ns_bundle_cls, bundleWithPath: &*ns_path];
        if fw_bundle.is_null() {
            return InitState::Unavailable("Could not open Sparkle.framework.");
        }
        let loaded: Bool = msg_send![fw_bundle, load];
        if !loaded.as_bool() {
            return InitState::Unavailable("Could not load Sparkle.framework.");
        }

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
