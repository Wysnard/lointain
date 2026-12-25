//! Builds `Lointain.app`: the main binary, the CEF framework and the helper apps.
//! Usage: lointain-bundle <target dir (target/debug or target/release)> <output dir>
#[cfg(target_os = "macos")]
use cef::build_util::mac::{BundleInfo, bundle};
#[cfg(target_os = "macos")]
use std::path::PathBuf;

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    let mut a = std::env::args().skip(1);
    let target = PathBuf::from(a.next().expect("target dir"));
    let out = PathBuf::from(a.next().expect("output dir"));
    std::fs::create_dir_all(&out).unwrap();
    let raw_version = std::env::var("LOINTAIN_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_string());
    let version = semver::Version::parse(raw_version.trim_start_matches('v'))
        .unwrap_or_else(|_| semver::Version::new(0, 1, 0));
    let bundle_id = std::env::var("LOINTAIN_BUNDLE_ID").unwrap_or_else(|_| "app.lointain.browser".to_string());
    let bundle_name = std::env::var("LOINTAIN_BUNDLE_NAME").unwrap_or_else(|_| "Lointain".to_string());
    let info = BundleInfo::new("lointain", &bundle_id, &bundle_name, "English", version);
    let app = bundle(&out, &target, "lointain", "lointain_helper", None, info).expect("bundle");
    println!("{}", app.display());
}

