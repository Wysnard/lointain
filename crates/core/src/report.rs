//! Crash reports and feedback: what one may say, and how it is told that Lointain crashed.
//!
//! **A whitelist, never a filter.** A report is built only from the fields named here. The log of
//! the last minutes takes words of the code (a command's id, or one of [`EVENTS`]), never a string a
//! page sent, and both are checked again when they are read back from disk. So no page address, page
//! title or text typed in a page can be in one, whatever the crash file or the log holds.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::commands::Action;

// ---- The last minutes ---------------------------------------------------------------------------

/// What Chromium's news is called in the log. A command is called by its id.
pub const EVENTS: [&str; 9] = [
    "started", "chromium ready", "page loaded", "page did not load", "page crashed", "page closed", "page opened a tab",
    "download", "link from another app",
];

/// How many lines are kept.
pub const RECENT_LINES: usize = 60;
/// What is older than this is not in a report: its heading says minutes.
const LAST_SECS: u64 = 3600;
/// The same word is written once in this many seconds.
const REPEAT_SECS: u64 = 5;

/// The log's own name for `word`, if it has one: the only way in. The commands that open and end
/// private browsing have none.
fn known(word: &str) -> Option<&'static str> {
    let command = || Action::from_id(word).filter(|a| !matches!(a, Action::NewPrivate | Action::EndPrivate)).map(Action::id);
    EVENTS.into_iter().find(|e| *e == word).or_else(command)
}

/// The last things Lointain did, each a time (Unix seconds) and a word of the code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recent(VecDeque<(u64, &'static str)>);

impl Recent {
    /// Adds `word`, unless it is unknown or was written a moment ago. True when it was added.
    pub fn add(&mut self, at: u64, word: &str) -> bool {
        let Some(word) = known(word) else { return false };
        if self.0.iter().rev().any(|(t, w)| *w == word && at.saturating_sub(*t) < REPEAT_SECS) {
            return false;
        }
        self.0.push_back((at, word));
        while self.0.len() > RECENT_LINES {
            self.0.pop_front();
        }
        true
    }

    /// One line of the file.
    pub fn line(at: u64, word: &str) -> String {
        format!("{at} {word}\n")
    }

    /// The whole file.
    pub fn file(&self) -> String {
        self.0.iter().map(|(t, w)| Self::line(*t, w)).collect()
    }

    /// Reads the file back. A line that is not one of ours is left out.
    pub fn read(file: &str) -> Self {
        let mut out = Recent::default();
        for (at, word) in file.lines().filter_map(|l| l.split_once(' ')) {
            if let (Ok(at), Some(word)) = (at.parse(), known(word)) {
                out.0.push_back((at, word));
            }
        }
        let extra = out.0.len().saturating_sub(RECENT_LINES);
        out.0.drain(..extra);
        out
    }

    /// Each line with how long before `end` it was.
    fn told(&self, end: u64) -> String {
        let line = |(at, w): &(u64, &str)| {
            let ago = end.saturating_sub(*at);
            format!("{:>7}  {w}\n", format!("-{}:{:02}", ago / 60, ago % 60))
        };
        let told: String = self.0.iter().filter(|(at, _)| end.saturating_sub(*at) < LAST_SECS).map(line).collect();
        if told.is_empty() { "nothing noted\n".into() } else { told }
    }
}

// ---- Did it crash? ------------------------------------------------------------------------------

/// Written when Lointain starts and removed when it quits: found at a start, the last one did not
/// quit. That alone is no crash (a force quit and a power cut leave it too): see [`crashed`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub pid: u32,
    /// Unix seconds.
    pub started: u64,
    pub version: String,
}

/// A panic on the main thread, as the panic hook wrote it. Never its message, which can hold
/// anything: only where in the code it was.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Panic {
    pub pid: u32,
    pub at: String,
    /// Unix seconds.
    #[serde(default)]
    pub when: u64,
}

/// Where a panic was, with no folder of the Mac that built it.
pub fn code_place(file: &str, line: u32) -> String {
    let parts: Vec<&str> = file.split(['/', '\\']).collect();
    let from = parts.iter().rposition(|p| *p == "src").map_or(parts.len() - 1, |i| i.saturating_sub(1));
    // Not a folder that is someone's name: `/Users/them/src/x.rs`.
    let from = if parts[from].is_empty() || from > 0 && matches!(parts[from - 1], "Users" | "home") { from + 1 } else { from };
    format!("{}:{line}", parts[from..].join("/"))
}

/// What is taken from a macOS crash file (`.ips`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashFacts {
    pub pid: u32,
    pub exception: String,
    pub signal: String,
    /// Which build it was, to find its symbols.
    pub build: String,
    pub main_thread: bool,
    pub frames: Vec<String>,
}

const MAX_FRAMES: usize = 48;

/// `v` as a name of capitals, digits and underscores (`EXC_BAD_ACCESS`), or nothing.
fn token(v: &Value) -> String {
    let s = v.as_str().unwrap_or("");
    if s.len() <= 40 && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') { s.into() } else { String::new() }
}

/// A build's id: hexadecimal and dashes, or nothing.
fn uuid(v: &Value) -> String {
    let s = v.as_str().unwrap_or("");
    if s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') { s.to_ascii_lowercase() } else { String::new() }
}

/// The name of a piece of code a frame is in: Lointain's own and macOS's by name. Anything else (a
/// tool someone installed) is only "other": its file name can say whose Mac it is.
fn image(v: &Value) -> Option<String> {
    let name = v["name"].as_str()?;
    let path = v["path"].as_str().unwrap_or("");
    let ours = ["lointain", "Chromium Embedded Framework", "Sparkle"];
    let macos = (path.starts_with("/System/") || path.starts_with("/usr/lib/")) && !path.contains("/Users/");
    (ours.contains(&name) || macos).then(|| name.chars().take(60).collect())
}

fn frames(list: &Value, images: &Value) -> Vec<String> {
    let of = |f: &Value| {
        let img = f["imageIndex"].as_u64().and_then(|i| images.get(i as usize)).and_then(image);
        let Some(img) = img else { return "other".to_string() };
        let at = format!("{img} + 0x{:x}", f["imageOffset"].as_u64().unwrap_or(0));
        match f["symbol"].as_str() {
            Some(s) => format!("{at}  {}", s.chars().filter(|c| !c.is_control()).take(100).collect::<String>()),
            None => at,
        }
    };
    list.as_array().map(|l| l.iter().take(MAX_FRAMES).map(of).collect()).unwrap_or_default()
}

impl CrashFacts {
    /// Reads a crash file: a line of JSON about it, then the JSON itself. Nothing for a file that is
    /// not one, or not the browser's (a page's own process has another name).
    pub fn read(file: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(file.split_once('\n')?.1).ok()?;
        if v["procName"].as_str() != Some("lointain") {
            return None;
        }
        let images = &v["usedImages"];
        let faulting = v["faultingThread"].as_u64();
        let mut all = frames(&v["lastExceptionBacktrace"], images);
        if all.is_empty() {
            all = faulting.map(|i| frames(&v["threads"][i as usize]["frames"], images)).unwrap_or_default();
        }
        Some(CrashFacts {
            pid: u32::try_from(v["pid"].as_u64()?).ok()?,
            exception: token(&v["exception"]["type"]),
            signal: token(&v["exception"]["signal"]),
            build: images.as_array().and_then(|l| l.iter().find(|i| i["name"] == "lointain")).map(|i| uuid(&i["uuid"])).unwrap_or_default(),
            main_thread: faulting == Some(0),
            frames: all,
        })
    }
}

/// A crash there is proof of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crash {
    pub version: String,
    pub panic: Option<String>,
    pub facts: Option<CrashFacts>,
}

/// `s` if it is what this code writes there: read back from disk, it could be anything.
fn version(s: &str) -> Option<&str> {
    let part = |p: &str| (1..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    (s.split('.').count() == 3 && s.split('.').all(part)).then_some(s)
}

/// The same for the place of a panic: `ui/src/field.rs:12`, as [`code_place`] writes it.
fn place(s: &str) -> Option<&str> {
    let (file, line) = s.rsplit_once(':')?;
    let name = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    let parts: Vec<&str> = file.strip_suffix(".rs")?.split('/').collect();
    // A crate's folder can hold its version (`serde-1.0.2`), before `src`.
    let at = parts.iter().position(|p| *p == "src")?;
    let folder = at == 0 || at == 1 && parts[0].split('.').all(name);
    (folder && s.len() <= 120 && parts[at..].iter().all(|p| name(p)) && line.parse::<u32>().is_ok()).then_some(s)
}

/// Whether the run that left `running` crashed: macOS wrote a crash file for it, or it panicked.
/// Without either it was force quit, or the Mac stopped: nothing is said.
pub fn crashed(running: &Running, panic: Option<Panic>, facts: Option<CrashFacts>) -> Option<Crash> {
    let panic = panic.filter(|p| p.pid == running.pid).map(|p| place(&p.at).unwrap_or("an unknown place").to_string());
    let facts = facts.filter(|f| f.pid == running.pid);
    (panic.is_some() || facts.is_some()).then(|| Crash { version: version(&running.version).unwrap_or("of an unknown version").into(), panic, facts })
}

// ---- The text that is sent ----------------------------------------------------------------------

/// The Mac a report is from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    pub version: String,
    pub macos: String,
    /// Apple's name for the model, such as `Mac15,10`.
    pub mac: String,
}

impl Setup {
    /// In one line, as the card says it.
    pub fn line(&self) -> String {
        format!("Lointain {}, macOS {}, {}", self.version, self.macos, self.mac)
    }
    fn told(&self) -> String {
        format!("YOUR SETUP\nLointain {}\nmacOS {}\n{}\n", self.version, self.macos, self.mac)
    }
}

/// The text of a report on a crash of the browser, which ended at `end`.
pub fn crash_text(crash: &Crash, recent: &Recent, end: u64, setup: &Setup) -> String {
    let mut t = format!("THE CRASH\nLointain {}\n", crash.version);
    if let Some(at) = &crash.panic {
        t += &format!("panic at {at}\n");
    }
    if let Some(f) = &crash.facts {
        t += &format!("{} {}, {}\n", f.exception, f.signal, if f.main_thread { "main thread" } else { "another thread" });
        t += &format!("build {}\n", f.build);
        for (i, frame) in f.frames.iter().enumerate() {
            t += &format!("{i:<2} {frame}\n");
        }
    }
    t + &format!("\nTHE LAST MINUTES\n{}\n{}", recent.told(end), setup.told())
}

/// The text of a report on a page that stopped working. `error` is Chromium's name for it.
pub fn page_text(code: Option<i32>, error: Option<&str>, recent: &Recent, now: u64, setup: &Setup) -> String {
    let error = error.map(|e| token(&Value::from(e))).filter(|e| !e.is_empty());
    let mut t = String::from("THE CRASH\nA page stopped working\n");
    if let Some(e) = error {
        t += &format!("{e}\n");
    }
    if let Some(c) = code {
        t += &format!("exit code {c}\n");
    }
    t + &format!("\nTHE LAST MINUTES\n{}\n{}", recent.told(now), setup.told())
}

/// The text that goes with feedback: one line, as tall in the card as what it says before.
pub fn feedback_text(setup: &Setup) -> String {
    setup.line()
}

/// What a report is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The browser crashed.
    Crash,
    /// A page's process did.
    Page,
    Bug,
    Idea,
}

impl Kind {
    pub fn feedback(self) -> bool {
        matches!(self, Kind::Bug | Kind::Idea)
    }
}

/// The most a person can write, in bytes. The inbox (`inbox/`) refuses more.
pub const MAX_NOTE: usize = 8_000;
const MAX_EMAIL: usize = 200;

/// Whether `c` can be seen, or is a space. An address copied from a page can hold others, such as a
/// zero-width space, which the inbox refuses.
pub fn seen(c: char) -> bool {
    c.is_alphanumeric() || c.is_ascii_graphic() || c == ' '
}

/// All that is sent: the kind, what the person wrote, and the text the card showed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub kind: Kind,
    pub note: String,
    pub email: String,
    pub text: String,
}

impl Report {
    /// Why it can't be sent as it is, in words for the person, and whether that is their address.
    pub fn problem(&self) -> Option<(&'static str, bool)> {
        let email = &self.email;
        if self.kind.feedback() && self.note.is_empty() {
            Some(("Write a few words first.", false))
        } else if self.note.len() > MAX_NOTE {
            Some(("That is too long to send. Please shorten it.", false))
        } else if !email.is_empty() && (email.len() > MAX_EMAIL || !email.chars().all(seen) || email.contains(char::is_whitespace) || !email.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.'))) {
            Some(("That email address does not look right.", true))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const SECRETS: [&str; 6] = ["margaux", "/Users/", "bank.example", "My diary", "hunter2", "Library/"];

    /// A crash file in the shape macOS writes, with something private in every place that has room.
    fn planted(pid: u32) -> String {
        let body = serde_json::json!({
            "pid": pid, "procName": "lointain", "procPath": "/Users/margaux/Applications/Lointain.app/Contents/MacOS/lointain",
            "userID": 501, "crashReporterKey": "hunter2", "responsibleProc": "My diary",
            "exception": {"type": "EXC_BAD_ACCESS", "signal": "SIGSEGV", "subtype": "KERN_INVALID_ADDRESS bank.example"},
            "termination": {"indicator": "hunter2", "byProc": "margaux"},
            "asi": {"libsystem_c.dylib": ["abort: https://bank.example/hunter2"]},
            "faultingThread": 0,
            "threads": [{"name": "My diary", "queue": "bank.example", "frames": [
                {"imageOffset": 4857632, "imageIndex": 0},
                {"imageOffset": 16, "imageIndex": 1, "symbol": "objc_msgSend"},
                {"imageOffset": 32, "imageIndex": 2, "symbol": "margaux_hook"},
                {"imageOffset": 48, "imageIndex": 99}
            ]}],
            "usedImages": [
                {"name": "lointain", "uuid": "65EA738A-81F5-3266-B185-DCE44BF92EAD", "path": "/Users/margaux/Lointain.app/lointain"},
                {"name": "libobjc.A.dylib", "path": "/usr/lib/libobjc.A.dylib"},
                {"name": "margaux-tool.dylib", "path": "/Users/margaux/Library/margaux-tool.dylib"}
            ]
        });
        format!("{{\"app_name\":\"lointain\"}}\n{body}")
    }

    fn running() -> Running {
        Running { pid: 7, started: 1000, version: "0.7.0".into() }
    }

    fn setup() -> Setup {
        Setup { version: "0.7.1".into(), macos: "26.6".into(), mac: "Mac15,10".into() }
    }

    #[test]
    fn a_report_holds_nothing_private_a_crash_file_or_the_log_was_given() {
        let recent = Recent::read("990 started\n995 https://bank.example/hunter2\n996 My diary\n997 tab.close\nmargaux\n");
        let crash = crashed(&running(), None, CrashFacts::read(&planted(7))).expect("proof");
        let text = crash_text(&crash, &recent, 1000, &setup());
        for s in SECRETS {
            assert!(!text.contains(s), "{s:?} in {text}");
        }
        for s in ["EXC_BAD_ACCESS SIGSEGV, main thread", "lointain + 0x4a1f20", "objc_msgSend", "2  other", "3  other", "65ea738a-", "-0:10  started", "-0:03  tab.close", "macOS 26.6", "Lointain 0.7.0", "Lointain 0.7.1"] {
            assert!(text.contains(s), "{s:?} not in {text}");
        }
        // What the last run left on disk is checked too.
        let told = |at: &str, version: &str| crash_text(&crashed(&Running { version: version.into(), ..running() }, Some(Panic { pid: 7, at: at.into(), when: 0 }), None).unwrap(), &recent, 1000, &setup());
        assert!(told("app/src/lib.rs:1", "0.7.0").contains("panic at app/src/lib.rs:1"));
        assert!(told("serde-1.0.2/src/de/mod.rs:7", "0.7.0").contains("serde-1.0.2/src/de/mod.rs:7"));
        for (at, version) in [("https://bank.example/hunter2", "My diary"), ("margaux/Library/Mail/plan.rs:3", "bank.example"), ("margaux/src/My diary.rs:3", "0.7.0.margaux")] {
            let odd = told(at, version);
            assert!(SECRETS.iter().all(|s| !odd.contains(s)), "{odd}");
        }
        let page = page_text(Some(11), Some("https://bank.example/hunter2"), &recent, 1000, &setup());
        assert!(SECRETS.iter().all(|s| !page.contains(s)), "{page}");
    }

    #[test]
    fn only_a_crash_there_is_proof_of_is_one() {
        let r = running();
        let panic = |pid| Some(Panic { pid, at: "app/src/lib.rs:1".into(), when: 0 });
        assert_eq!(crashed(&r, None, None), None, "a force quit or a power cut");
        assert_eq!(crashed(&r, panic(8), CrashFacts::read(&planted(9))), None, "another process");
        assert!(crashed(&r, panic(7), None).is_some());
        assert!(crashed(&r, None, CrashFacts::read(&planted(7))).is_some());
        assert_eq!(CrashFacts::read(&planted(7).replace("\"procName\":\"lointain\"", "\"procName\":\"lointain Helper (Renderer)\"")), None);
        assert_eq!(CrashFacts::read("not a crash file"), None);
    }

    #[test]
    fn a_panic_says_where_and_not_on_whose_mac() {
        assert_eq!(code_place("crates/app/src/state/mod.rs", 12), "app/src/state/mod.rs:12");
        assert_eq!(code_place("/Users/margaux/.cargo/git/checkouts/rune-1/2/crates/rune/src/el.rs", 3), "rune/src/el.rs:3");
        assert_eq!(code_place("/Users/margaux/x.rs", 3), "x.rs:3");
        assert_eq!(code_place("/src/x.rs", 3), "src/x.rs:3");
        assert_eq!(code_place("/Users/margaux/src/x.rs", 3), "src/x.rs:3");
    }

    #[test]
    fn the_same_word_is_written_once_in_a_while() {
        let mut r = Recent::default();
        assert!(r.add(10, "download"));
        assert!(!r.add(12, "download"));
        assert!(r.add(12, "tab.close"));
        assert!(r.add(15, "download"));
        assert!(!r.add(99, "https://bank.example") && !r.add(99, "private.open") && !r.add(99, "private.end"));
        assert_eq!(Recent::read(&r.file()), r);
        assert_eq!(r.told(20), "  -0:10  download\n  -0:08  tab.close\n  -0:05  download\n");
        assert_eq!(r.told(9000), "nothing noted\n", "hours ago is not the last minutes");
    }

    #[test]
    fn a_report_says_why_it_cannot_go() {
        let r = |kind, note: &str, email: &str| Report { kind, note: note.into(), email: email.into(), text: String::new() }.problem().is_some();
        assert!(!r(Kind::Crash, "", ""));
        assert!(r(Kind::Bug, "", "") && !r(Kind::Idea, "x", ""));
        assert!(r(Kind::Crash, "", "me") && r(Kind::Crash, "", "me@x") && r(Kind::Crash, "", "a b@x.fr") && !r(Kind::Crash, "", "me@x.fr"));
        assert!(!r(Kind::Bug, &"x".repeat(MAX_NOTE), "") && r(Kind::Bug, &"x".repeat(MAX_NOTE + 1), ""));
    }

    proptest! {
        /// Whatever is in the log's file, only words of the code come out, and never too many.
        #[test]
        fn the_log_only_ever_says_words_of_the_code(lines in proptest::collection::vec("([0-9]{1,4} )?(started|tab\\.close|[a-z./:]{0,12})", 0..200)) {
            let r = Recent::read(&lines.join("\n"));
            prop_assert!(r.0.len() <= RECENT_LINES);
            prop_assert!(r.0.iter().all(|(_, w)| known(w) == Some(*w)));
        }

        /// A crash file cut short or altered anywhere is read or refused, never a panic.
        #[test]
        fn a_broken_crash_file_does_no_harm(cut in 0usize..1400, junk in "[\\[\\]{}\",:a-z0-9]{0,6}") {
            let f = planted(7);
            let cut = cut.min(f.len());
            let _ = CrashFacts::read(&format!("{}{junk}{}", &f[..cut], &f[cut..]));
            let _ = CrashFacts::read(&f[..cut]);
        }
    }
}
