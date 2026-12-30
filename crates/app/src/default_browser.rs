//! Checks and requests making Lointain the macOS default web browser (`http` / `https`).
//! Uses CoreFoundation + CoreServices (`LSCopyDefaultHandlerForURLScheme` /
//! `LSSetDefaultHandlerForURLScheme`) with zero extra crates, and falls back gracefully when
//! running unbundled (e.g. `cargo run`).

use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefaultBrowserStatus {
    Checking,
    IsDefault,
    Other { current_name: Option<String> },
    NotBundled,
}

/// Opens macOS System Settings → Desktop & Dock (where "Default web browser" lives).
pub fn open_system_settings() -> Result<(), String> {
    Command::new("open")
        .arg("x-apple.systempreferences:com.apple.Desktop-Settings.extension")
        .status()
        .map_err(|e| format!("Could not open System Settings: {e}"))?
        .success()
        .then_some(())
        .ok_or_else(|| "Could not open System Settings.".into())
}

/// Maps a known macOS browser bundle identifier to a friendly display name.
pub fn friendly_bundle_name(bundle_id: &str) -> String {
    match bundle_id.to_ascii_lowercase().as_str() {
        "com.apple.safari" => "Safari".into(),
        "com.google.chrome" => "Google Chrome".into(),
        "company.thebrowser.browser" => "Arc".into(),
        "com.brave.browser" => "Brave".into(),
        "org.mozilla.firefox" => "Firefox".into(),
        "com.microsoft.edgemac" => "Microsoft Edge".into(),
        "com.operasoftware.opera" => "Opera".into(),
        "com.vivaldi.vivaldi" => "Vivaldi".into(),
        "app.zen-browser.zen" => "Zen Browser".into(),
        "com.officecommun.search" => "Search Browser".into(),
        other => other
            .rsplit('.')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or(other)
            .to_string(),
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CStr, CString, c_char, c_void};

    use super::{DefaultBrowserStatus, friendly_bundle_name};

    type CFTypeRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFBundleRef = *const c_void;
    type OSStatus = i32;

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFBundleGetMainBundle() -> CFBundleRef;
        fn CFBundleGetIdentifier(bundle: CFBundleRef) -> CFStringRef;
        fn CFStringCreateWithCString(alloc: CFTypeRef, c_str: *const c_char, encoding: u32) -> CFStringRef;
        fn CFStringGetCString(the_string: CFStringRef, buffer: *mut c_char, buffer_size: isize, encoding: u32) -> bool;
        fn CFRelease(cf: CFTypeRef);
    }

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn LSCopyDefaultHandlerForURLScheme(in_url_scheme: CFStringRef) -> CFStringRef;
        fn LSSetDefaultHandlerForURLScheme(in_url_scheme: CFStringRef, in_handler_bundle_id: CFStringRef) -> OSStatus;
    }

    unsafe fn cf_to_string(cf: CFStringRef) -> Option<String> {
        if cf.is_null() {
            return None;
        }
        let mut buf = [0u8; 512];
        let ok = unsafe { CFStringGetCString(cf, buf.as_mut_ptr() as *mut c_char, buf.len() as isize, K_CF_STRING_ENCODING_UTF8) };
        if !ok {
            return None;
        }
        let cstr = unsafe { CStr::from_ptr(buf.as_ptr() as *const c_char) };
        cstr.to_str().ok().map(str::to_string)
    }

    unsafe fn make_cf_string(s: &str) -> Option<CFStringRef> {
        let c = CString::new(s).ok()?;
        let cf = unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), K_CF_STRING_ENCODING_UTF8) };
        (!cf.is_null()).then_some(cf)
    }

    fn own_bundle_id() -> Option<String> {
        unsafe {
            let bundle = CFBundleGetMainBundle();
            if bundle.is_null() {
                return None;
            }
            let id = CFBundleGetIdentifier(bundle);
            cf_to_string(id).filter(|s| !s.is_empty())
        }
    }

    fn current_http_handler() -> Option<String> {
        unsafe {
            let scheme = make_cf_string("http")?;
            let handler = LSCopyDefaultHandlerForURLScheme(scheme);
            CFRelease(scheme);
            if handler.is_null() {
                return None;
            }
            let out = cf_to_string(handler);
            CFRelease(handler);
            out
        }
    }

    pub fn check_status() -> DefaultBrowserStatus {
        let Some(mine) = own_bundle_id() else {
            return DefaultBrowserStatus::NotBundled;
        };
        match current_http_handler() {
            Some(cur) if cur.eq_ignore_ascii_case(&mine) => DefaultBrowserStatus::IsDefault,
            Some(cur) => DefaultBrowserStatus::Other {
                current_name: Some(friendly_bundle_name(&cur)),
            },
            None => DefaultBrowserStatus::Other { current_name: None },
        }
    }

    pub fn request_default() -> Result<DefaultBrowserStatus, String> {
        let Some(mine) = own_bundle_id() else {
            return Ok(DefaultBrowserStatus::NotBundled);
        };
        unsafe {
            let Some(bundle_cf) = make_cf_string(&mine) else {
                return Err("Could not prepare bundle identifier.".into());
            };
            let mut status: OSStatus = 0;
            for scheme in ["http", "https"] {
                if let Some(scheme_cf) = make_cf_string(scheme) {
                    status = LSSetDefaultHandlerForURLScheme(scheme_cf, bundle_cf);
                    CFRelease(scheme_cf);
                    if status != 0 {
                        break;
                    }
                }
            }
            CFRelease(bundle_cf);
            if status != 0 {
                return Err(format!("macOS returned error {status}. You can also set Lointain in System Settings → Desktop & Dock."));
            }
        }
        Ok(check_status())
    }
}

#[cfg(not(target_os = "macos"))]
mod mac {
    use super::DefaultBrowserStatus;
    pub fn check_status() -> DefaultBrowserStatus {
        DefaultBrowserStatus::NotBundled
    }
    pub fn request_default() -> Result<DefaultBrowserStatus, String> {
        Ok(DefaultBrowserStatus::NotBundled)
    }
}

pub use mac::{check_status, request_default};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_known_and_fallback_browser_bundle_ids() {
        assert_eq!(friendly_bundle_name("com.apple.Safari"), "Safari");
        assert_eq!(friendly_bundle_name("COM.APPLE.SAFARI"), "Safari");
        assert_eq!(friendly_bundle_name("com.google.Chrome"), "Google Chrome");
        assert_eq!(friendly_bundle_name("company.thebrowser.Browser"), "Arc");
        assert_eq!(friendly_bundle_name("org.mozilla.firefox"), "Firefox");
        assert_eq!(friendly_bundle_name("com.officecommun.search"), "Search Browser");
        // Fallback branch: unknown reverse-DNS extracts last segment; single-segment/trailing-dot/empty stay safe.
        assert_eq!(friendly_bundle_name("com.kagi.kagimacOS.Orion"), "orion");
        assert_eq!(friendly_bundle_name("custombrowser"), "custombrowser");
        assert_eq!(friendly_bundle_name("com.example.trailing."), "com.example.trailing.");
        assert_eq!(friendly_bundle_name(""), "");
    }
}
