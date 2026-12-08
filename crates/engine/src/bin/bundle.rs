//! Builds `Lointain.app`: the main binary, the CEF framework and the helper apps.
//! Usage: lointain-bundle <target dir (target/debug or target/release)> <output dir>
use cef::build_util::mac::{BundleInfo, bundle};
use std::path::PathBuf;

fn main() {
    let mut a = std::env::args().skip(1);
    let target = PathBuf::from(a.next().expect("target dir"));
    let out = PathBuf::from(a.next().expect("output dir"));
    std::fs::create_dir_all(&out).unwrap();
    let info = BundleInfo::new("lointain", "app.lointain.browser", "Lointain", "English", semver::Version::new(0, 1, 0));
    let app = bundle(&out, &target, "lointain", "lointain_helper", None, info).expect("bundle");
    println!("{}", app.display());
}

