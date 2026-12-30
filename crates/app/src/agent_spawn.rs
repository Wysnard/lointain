//! How a task's processes start (`agent_proc.rs`): in a group of their own, with only the
//! environment they are given, none of this process's open files and none of its signal settings.
//!
//! On macOS never through `fork`: its child runs, before it becomes the agent, what every library
//! of this process asked to have run there, and one of those crashed in it (2026-12-25, in
//! `xpc_atfork_child`). `std` forks for anything `Command::pre_exec` does, so the system's own
//! `posix_spawn` is called here.

use std::path::Path;

/// What to start.
pub struct Start {
    /// Its whole path.
    pub program: std::path::PathBuf,
    pub args: Vec<String>,
    /// Its whole environment.
    pub env: Vec<(String, String)>,
    pub cwd: std::path::PathBuf,
    /// Whether it is spoken to and what it complains of is read; both are `/dev/null` otherwise.
    /// What it prints is always read.
    pub talks: bool,
}

impl Start {
    pub fn new(program: &Path, args: &[String], env: &[(String, String)], cwd: &Path) -> Start {
        Start { program: program.into(), args: args.into(), env: env.into(), cwd: cwd.into(), talks: true }
    }
}

/// Set back to what they do by default: the ones this process ignores would stay ignored.
const SIGNALS: [i32; 5] = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGPIPE, libc::SIGCHLD];

#[cfg(target_os = "macos")]
pub use mac::Child;
#[cfg(not(target_os = "macos"))]
pub use std::process::Child;

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CString, c_char};
    use std::io;
    use std::os::fd::{AsRawFd, OwnedFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{ChildStderr, ChildStdin, ChildStdout, ExitStatus};

    use super::{SIGNALS, Start};

    /// A started process: what is used here of `std::process::Child`, which only `std` can make.
    pub struct Child {
        pid: libc::pid_t,
        /// Once it is known. The id may be another process's from then on.
        ended: Option<ExitStatus>,
        pub stdin: Option<ChildStdin>,
        pub stdout: Option<ChildStdout>,
        pub stderr: Option<ChildStderr>,
    }

    impl Child {
        pub fn id(&self) -> u32 {
            self.pid as u32
        }

        /// How it ended, if it has.
        pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
            self.wait_with(libc::WNOHANG)
        }

        /// Closes its input and waits for its end.
        pub fn wait(&mut self) -> io::Result<ExitStatus> {
            self.stdin = None;
            loop {
                if let Some(status) = self.wait_with(0)? {
                    return Ok(status);
                }
            }
        }

        fn wait_with(&mut self, options: i32) -> io::Result<Option<ExitStatus>> {
            while self.ended.is_none() {
                let mut status = 0;
                // SAFETY: a child of ours that nothing has waited for yet; `status` outlives the call.
                #[allow(unsafe_code)]
                let pid = unsafe { libc::waitpid(self.pid, &mut status, options) };
                match pid {
                    0 => return Ok(None),
                    -1 => {
                        let e = io::Error::last_os_error();
                        if e.kind() != io::ErrorKind::Interrupted {
                            return Err(e);
                        }
                    }
                    _ => self.ended = Some(ExitStatus::from_raw(status)),
                }
            }
            Ok(self.ended)
        }
    }

    /// The `posix_spawn` calls answer with the error itself.
    fn ok(code: i32) -> io::Result<()> {
        if code == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(code)) }
    }

    fn text(bytes: &[u8]) -> io::Result<CString> {
        Ok(CString::new(bytes)?)
    }

    /// Pointers to `all`, then the null that ends a C list. Good for as long as `all` is.
    fn list(all: &[CString]) -> Vec<*mut c_char> {
        all.iter().map(|s| s.as_ptr().cast_mut()).chain([std::ptr::null_mut()]).collect()
    }

    /// The child's end of a pipe, out of the way of its 0, 1 and 2, which are set one by one.
    fn clear_of_the_three(end: impl Into<OwnedFd>) -> io::Result<OwnedFd> {
        let end = end.into();
        // `try_clone` gives a number from 3 up.
        if end.as_raw_fd() < 3 { end.try_clone() } else { Ok(end) }
    }

    /// `posix_spawn`'s two settings objects, freed when dropped.
    struct Settings {
        files: libc::posix_spawn_file_actions_t,
        attrs: libc::posix_spawnattr_t,
    }

    impl Drop for Settings {
        fn drop(&mut self) {
            // SAFETY: both were set up in `settings`, and are freed once.
            #[allow(unsafe_code)]
            unsafe {
                libc::posix_spawn_file_actions_destroy(&mut self.files);
                libc::posix_spawnattr_destroy(&mut self.attrs);
            }
        }
    }

    fn settings() -> io::Result<Settings> {
        let (mut files, mut attrs) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: each is set up before anything else is done with it, and freed if the other fails.
        #[allow(unsafe_code)]
        unsafe {
            ok(libc::posix_spawn_file_actions_init(&mut files))?;
            if let Err(e) = ok(libc::posix_spawnattr_init(&mut attrs)) {
                libc::posix_spawn_file_actions_destroy(&mut files);
                return Err(e);
            }
        }
        Ok(Settings { files, attrs })
    }

    impl Start {
        pub fn start(&self) -> io::Result<Child> {
            let program = text(self.program.as_os_str().as_bytes())?;
            let cwd = text(self.cwd.as_os_str().as_bytes())?;
            let args: Vec<CString> = std::iter::once(Ok(program.clone())).chain(self.args.iter().map(|a| text(a.as_bytes()))).collect::<io::Result<_>>()?;
            let env: Vec<CString> = self.env.iter().map(|(k, v)| text(format!("{k}={v}").as_bytes())).collect::<io::Result<_>>()?;

            let (out, its_out) = io::pipe()?;
            let its_out = clear_of_the_three(its_out)?;
            let (its_in, input, err, its_err) = if self.talks {
                let ((its_in, input), (err, its_err)) = (io::pipe()?, io::pipe()?);
                (clear_of_the_three(its_in)?, Some(input), Some(err), clear_of_the_three(its_err)?)
            } else {
                let null = std::fs::File::options().read(true).write(true).open("/dev/null")?;
                (clear_of_the_three(null.try_clone()?)?, None, None, clear_of_the_three(null)?)
            };

            let mut with = settings()?;
            let mut pid = 0;
            // SAFETY: `with` was set up; every string, list and file outlives the calls that take
            // it, and the lists end with a null.
            #[allow(unsafe_code)]
            unsafe {
                ok(libc::posix_spawn_file_actions_addchdir_np(&mut with.files, cwd.as_ptr()))?;
                for (from, to) in [(&its_in, 0), (&its_out, 1), (&its_err, 2)] as [(&OwnedFd, RawFd); 3] {
                    ok(libc::posix_spawn_file_actions_adddup2(&mut with.files, from.as_raw_fd(), to))?;
                }
                let (mut back, mut none) = (0, 0);
                libc::sigemptyset(&mut none);
                libc::sigemptyset(&mut back);
                for sig in SIGNALS {
                    libc::sigaddset(&mut back, sig);
                }
                ok(libc::posix_spawnattr_setsigdefault(&mut with.attrs, &back))?;
                ok(libc::posix_spawnattr_setsigmask(&mut with.attrs, &none))?;
                ok(libc::posix_spawnattr_setpgroup(&mut with.attrs, 0))?;
                // CLOEXEC_DEFAULT: the browser's files and sockets are not the agent's.
                let flags = libc::POSIX_SPAWN_SETPGROUP | libc::POSIX_SPAWN_SETSIGDEF | libc::POSIX_SPAWN_SETSIGMASK | libc::POSIX_SPAWN_CLOEXEC_DEFAULT;
                ok(libc::posix_spawnattr_setflags(&mut with.attrs, flags as libc::c_short))?;
                ok(libc::posix_spawnp(&mut pid, program.as_ptr(), &with.files, &with.attrs, list(&args).as_ptr(), list(&env).as_ptr()))?;
            }
            Ok(Child {
                pid,
                ended: None,
                stdin: input.map(|p| OwnedFd::from(p).into()),
                stdout: Some(OwnedFd::from(out).into()),
                stderr: err.map(|p| OwnedFd::from(p).into()),
            })
        }
    }
}

/// Lointain ships on macOS alone: elsewhere (the tests on GitHub) `std` does it, with a fork.
#[cfg(not(target_os = "macos"))]
impl Start {
    pub fn start(&self) -> std::io::Result<Child> {
        use std::os::unix::process::CommandExt;
        use std::process::{Command, Stdio};
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args).env_clear().envs(self.env.iter().map(|(k, v)| (k, v))).current_dir(&self.cwd).process_group(0);
        let talk = || if self.talks { Stdio::piped() } else { Stdio::null() };
        cmd.stdin(talk()).stdout(Stdio::piped()).stderr(talk());
        // SAFETY: only async-signal-safe calls between fork and exec.
        #[allow(unsafe_code)]
        unsafe {
            cmd.pre_exec(|| {
                for fd in 3..libc::getdtablesize().min(8192) {
                    libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                }
                for sig in SIGNALS {
                    libc::signal(sig, libc::SIG_DFL);
                }
                // `std` hands on what the calling thread holds back.
                let mut none = std::mem::zeroed();
                libc::sigemptyset(&mut none);
                libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
                Ok(())
            });
        }
        cmd.spawn()
    }
}

#[cfg(test)]
#[allow(unsafe_code)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::process::ExitStatusExt;

    fn sh(script: &str) -> Start {
        Start::new(Path::new("/bin/sh"), &["-c".into(), script.into()], &[("ONLY".into(), "this".into())], Path::new("/"))
    }

    /// What it printed, and how it ended.
    fn run(start: &Start) -> (String, std::process::ExitStatus) {
        let mut child = start.start().expect("starts");
        let mut said = String::new();
        child.stdout.take().unwrap().read_to_string(&mut said).unwrap();
        (said, child.wait().unwrap())
    }

    #[test]
    fn it_gets_its_words_environment_folder_and_group_and_is_heard() {
        let mut child = sh("read line; echo \"$line $ONLY ${HOME-none} $(pwd) $$\"; ps -o pgid= -p $$; echo oh >&2; exit 7").start().unwrap();
        writeln!(child.stdin.as_mut().unwrap(), "hello").unwrap();
        let (mut said, mut complained) = (String::new(), String::new());
        child.stdout.take().unwrap().read_to_string(&mut said).unwrap();
        child.stderr.take().unwrap().read_to_string(&mut complained).unwrap();
        let id = child.id();
        assert_eq!(said.split_whitespace().collect::<Vec<_>>(), ["hello", "this", "none", "/", &id.to_string(), &id.to_string()]);
        assert_eq!(complained, "oh\n");
        assert_eq!(child.wait().unwrap().code(), Some(7));
        assert_eq!(child.try_wait().unwrap().and_then(|s| s.code()), Some(7), "asked again");

        let quiet = Start { talks: false, ..sh("read line || echo nothing to read; echo oh >&2") };
        assert_eq!(run(&quiet).0, "nothing to read\n");
    }

    #[test]
    fn one_that_runs_is_not_over_and_one_that_is_not_there_does_not_start() {
        let mut child = sh("read line").start().unwrap();
        assert!(child.try_wait().unwrap().is_none());
        assert!(child.wait().unwrap().code().is_some(), "its input is closed");
        let none = Start::new(Path::new("/nonexistent/agent"), &[], &[], Path::new("/"));
        assert_eq!(none.start().err().map(|e| e.kind()), Some(std::io::ErrorKind::NotFound));
    }

    #[test]
    fn it_has_none_of_this_process_s_open_files() {
        // SAFETY: a copy of our own output, left open to children, and closed here.
        let open = unsafe { libc::fcntl(1, libc::F_DUPFD, 200) };
        assert!(open >= 200);
        let look = format!("test -e /dev/fd/{open} && echo open || echo closed");
        let plain = std::process::Command::new("/bin/sh").args(["-c", &look]).output().unwrap();
        let ours = run(&sh(&look)).0;
        unsafe { libc::close(open) };
        assert_eq!(String::from_utf8_lossy(&plain.stdout), "open\n", "a plain start hands it on");
        assert_eq!(ours, "closed\n");
    }

    #[test]
    fn signals_this_process_ignores_or_holds_back_still_end_it() {
        // SAFETY: only this thread's mask, and a signal nothing here sends to this process; both
        // are put back.
        let (ignored, held) = unsafe {
            let (before, mut set, mut mask) = (libc::signal(libc::SIGHUP, libc::SIG_IGN), std::mem::zeroed(), std::mem::zeroed());
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, libc::SIGUSR1);
            libc::pthread_sigmask(libc::SIG_BLOCK, &set, &mut mask);
            let ran = (run(&sh("kill -HUP $$; echo still here")), run(&sh("kill -USR1 $$; echo still here")));
            libc::pthread_sigmask(libc::SIG_SETMASK, &mask, std::ptr::null_mut());
            libc::signal(libc::SIGHUP, before);
            ran
        };
        assert_eq!((ignored.0.as_str(), ignored.1.signal()), ("", Some(libc::SIGHUP)));
        assert_eq!((held.0.as_str(), held.1.signal()), ("", Some(libc::SIGUSR1)));
    }

    /// The crash of 2026-12-25 was in what a library runs around a fork.
    #[cfg(target_os = "macos")]
    #[test]
    fn it_never_forks() {
        use std::os::unix::process::CommandExt;
        thread_local!(static FORKS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
        // Runs on the thread that forks: other tests are not counted.
        unsafe extern "C" fn count() {
            FORKS.set(FORKS.get() + 1);
        }
        // SAFETY: it only counts.
        assert_eq!(unsafe { libc::pthread_atfork(Some(count), None, None) }, 0);
        let mut forking = std::process::Command::new("/usr/bin/true");
        // SAFETY: it does nothing.
        unsafe { forking.pre_exec(|| Ok(())) };
        forking.status().unwrap();
        assert_eq!(FORKS.replace(0), 1, "a fork is counted");
        assert_eq!(run(&sh("echo hi")).0, "hi\n");
        assert_eq!(FORKS.get(), 0);
    }
}
