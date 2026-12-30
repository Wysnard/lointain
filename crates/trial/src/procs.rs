//! Starting an agent with nothing of this process's environment, in its own process group, and
//! proving that nothing it started is left when it is over.

use std::collections::BTreeSet;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Set in every process of one agent, so one that left the group is still found.
pub const MARKER: &str = "LOINTAIN_AGENT_TRIAL";

/// A command for `program` with only `env` and the marker, its own process group, and `cwd`.
pub fn command(program: &Path, args: &[String], env: &[(String, String)], cwd: &Path, marker: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args).env_clear().envs(env.iter().map(|(k, v)| (k, v))).env(MARKER, marker).current_dir(cwd).process_group(0);
    cmd
}

/// Every spawn in this program goes through here, one at a time. macOS makes a pipe and marks it
/// close-on-exec in two steps, so a child spawned on another thread in between inherits it: an
/// agent that holds `ps`'s output pipe open keeps `ps`'s reader waiting for as long as the agent
/// runs, and the reader may be the one that would stop the agent (the trial's own tests hung so).
pub fn spawning<T>(spawn: impl FnOnce() -> T) -> T {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _lock = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    spawn()
}

/// `Command::output`, spawned as [`spawning`] says.
pub fn output(cmd: &mut Command) -> std::io::Result<std::process::Output> {
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    spawning(|| cmd.spawn())?.wait_with_output()
}

pub fn ps(args: &[&str]) -> String {
    output(Command::new("/bin/ps").args(args)).map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

/// Every live process as `(pid, parent, group)`; a zombie is not live.
fn table() -> Vec<(u32, u32, u32)> {
    ps(&["-axo", "pid=,ppid=,pgid=,stat="])
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            let (pid, ppid, pgid) = (f.next()?.parse().ok()?, f.next()?.parse().ok()?, f.next()?.parse().ok()?);
            (!f.next()?.starts_with('Z')).then_some((pid, ppid, pgid))
        })
        .collect()
}

/// The processes whose environment holds this run's exact marker entry (`LOINTAIN_AGENT_TRIAL=<marker>`).
#[cfg(target_os = "macos")]
fn marked(marker: &str) -> Vec<u32> {
    let needle = format!("{MARKER}={marker}");
    ps(&["-axwwE", "-o", "pid=,command="])
        .lines()
        .filter(|l| l.split_whitespace().any(|tok| tok == needle))
        .filter_map(|l| l.split_whitespace().next()?.parse().ok())
        .collect()
}

/// On Linux, `/bin/ps` does not support BSD `-E`; read `/proc/<pid>/environ` directly (NUL-separated).
#[cfg(target_os = "linux")]
fn marked(marker: &str) -> Vec<u32> {
    let needle = format!("{MARKER}={marker}").into_bytes();
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else { return out };
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        let Ok(env) = std::fs::read(entry.path().join("environ")) else { continue };
        if env.split(|&b| b == 0).any(|kv| kv == needle.as_slice()) {
            out.push(pid);
        }
    }
    out
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn marked(_marker: &str) -> Vec<u32> {
    Vec::new()
}

/// Follows one agent's processes from the moment it starts.
pub struct Watch {
    root: u32,
    marker: String,
    seen: Arc<Mutex<BTreeSet<u32>>>,
    over: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// What was left when the agent was told to end.
#[derive(Debug, Default, Clone, serde::Serialize)]
pub struct Leftovers {
    /// Processes of the agent ever seen, the first included.
    pub seen: usize,
    /// Still running after their input closed and a short wait, so killed.
    pub killed: usize,
    /// What the killed ones were: the program of each.
    pub killed_programs: Vec<String>,
    /// Still running after the kill. Must be none.
    pub alive: Vec<u32>,
}

fn family(root: u32, seen: &mut BTreeSet<u32>) {
    let table = table();
    seen.insert(root);
    loop {
        let before = seen.len();
        for &(pid, ppid, pgid) in &table {
            if seen.contains(&ppid) || pgid == root {
                seen.insert(pid);
            }
        }
        if seen.len() == before {
            break;
        }
    }
}

impl Watch {
    pub fn start(root: u32, marker: &str) -> Watch {
        let seen = Arc::new(Mutex::new(BTreeSet::new()));
        let over = Arc::new(AtomicBool::new(false));
        let thread = {
            let (seen, over) = (seen.clone(), over.clone());
            std::thread::spawn(move || {
                while !over.load(Ordering::Acquire) {
                    family(root, &mut seen.lock().unwrap());
                    std::thread::sleep(Duration::from_millis(250));
                }
            })
        };
        Watch { root, marker: marker.into(), seen, over, thread: Some(thread) }
    }

    fn alive(&self) -> Vec<u32> {
        let seen = self.seen.lock().unwrap();
        let marked = marked(&self.marker);
        table().iter().filter(|&&(pid, _, pgid)| pgid == self.root || seen.contains(&pid) || marked.contains(&pid)).map(|&(pid, ..)| pid).collect()
    }

    fn signal(pids: &[u32], signal: i32) {
        for &pid in pids {
            // SAFETY: a plain signal to a pid this run started or marked.
            unsafe { libc::kill(pid as i32, signal) };
        }
    }

    /// Ends what is left: waits `grace` for the processes to go by themselves, then terminates and
    /// kills the rest, the group with them.
    pub fn finish(mut self, grace: Duration) -> Leftovers {
        let until = Instant::now() + grace;
        let mut left = self.alive();
        while !left.is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
            left = self.alive();
        }
        self.over.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        let killed = left.len();
        let killed_programs = left.iter().map(|pid| ps(&["-o", "comm=", "-p", &pid.to_string()]).trim().rsplit('/').next().unwrap_or("").to_string()).collect();
        for signal in [libc::SIGTERM, libc::SIGKILL] {
            if left.is_empty() {
                break;
            }
            Self::signal(&left, signal);
            let until = Instant::now() + Duration::from_secs(2);
            while !left.is_empty() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(100));
                left = self.alive();
            }
        }
        Leftovers { seen: self.seen.lock().unwrap().len(), killed, killed_programs, alive: left }
    }
}

/// A process spoken to in lines: its output arrives on `lines` (`None` once it closes), its own
/// log is kept, and it is watched with everything it starts.
pub struct Piped {
    pub child: std::process::Child,
    pub stdin: Option<std::process::ChildStdin>,
    pub lines: std::sync::mpsc::Receiver<String>,
    errors: Option<std::thread::JoinHandle<String>>,
    watch: Option<Watch>,
}

impl Piped {
    pub fn start(mut cmd: Command, marker: &str, record: &crate::record::Record) -> std::io::Result<Piped> {
        use std::io::BufRead;
        cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let mut child = spawning(|| cmd.spawn())?;
        let watch = Watch::start(child.id(), marker);
        let (stdout, stderr) = (child.stdout.take().expect("piped"), child.stderr.take().expect("piped"));
        let (tx, lines) = std::sync::mpsc::channel();
        let seen = record.clone();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(stdout).lines().map_while(Result::ok) {
                seen.line('<', &line);
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let seen = record.clone();
        let errors = std::thread::spawn(move || {
            let mut tail = String::new();
            for line in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                seen.line('!', &line);
                tail = line;
            }
            tail
        });
        Ok(Piped { stdin: child.stdin.take(), child, lines, errors: Some(errors), watch: Some(watch) })
    }

    pub fn send(&mut self, record: &crate::record::Record, line: &str) -> std::io::Result<()> {
        use std::io::Write;
        record.line('>', line);
        match self.stdin.as_mut() {
            Some(stdin) => writeln!(stdin, "{line}").and_then(|()| stdin.flush()),
            None => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    }

    /// Ends the process and its group now.
    pub fn kill(&mut self) {
        // SAFETY: a plain signal to the group of a child this run started and has not reaped.
        unsafe { libc::kill(-(self.child.id() as i32), libc::SIGTERM) };
    }

    /// Closes its input, then kills what does not end. The last line it wrote on its error
    /// output comes back with what was left.
    pub fn finish(mut self) -> (Leftovers, String) {
        self.stdin = None;
        let leftovers = self.watch.take().expect("watched").finish(Duration::from_secs(3));
        let _ = self.child.wait();
        let tail = self.errors.take().and_then(|t| t.join().ok()).unwrap_or_default();
        (leftovers, tail)
    }
}
