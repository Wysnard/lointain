//! Chromium's helper processes (renderer, GPU, utility). The bundle copies this binary into
//! `Lointain Helper (*).app`; it loads the framework and runs the process it is asked to.
use cef::{args::Args, *};

fn main() {
    let args = Args::new();
    // Renderers run sandboxed, as in Chrome: the helper enters the sandbox before anything else.
    let _sandbox = {
        let mut sandbox = cef::sandbox::Sandbox::new();
        sandbox.initialize(args.as_main_args());
        sandbox
    };
    let loader = library_loader::LibraryLoader::new(&std::env::current_exe().expect("exe"), true);
    assert!(loader.load());
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    execute_process(Some(args.as_main_args()), None::<&mut App>, std::ptr::null_mut());
}
