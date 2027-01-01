//! What the CLI does with Ctrl-C and a termination signal while a program runs.
//!
//! A terminal sends Ctrl-C to the CLI and to the program alike, but `kill` and
//! a service manager send a signal to the CLI alone. So the CLI passes each one
//! on, and the program counts two that come together as one. The program runs
//! its finalizers, and the CLI has to outlive it to return its exit code and to
//! remove the directory it ran in.

use std::io::Read;
use std::process::{Child, Command, ExitStatus, Output, Stdio};

#[cfg(unix)]
use unix as host;
#[cfg(not(unix))]
use windows as host;

/// Keeps the first Ctrl-C or termination signal from ending this process, from
/// now on. A second one ends it, after a moment in which a program that stops
/// can still be waited for.
pub fn hold_interrupts() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(host::install);
}

/// The exit code of an interrupted command, once a signal has come.
pub fn interrupted() -> Option<i32> {
    host::interrupted()
}

/// Runs a program and waits until it ends, also after a signal. The program
/// does not start when a signal came before it. The status is returned when
/// another signal killed the program.
pub fn run_program(command: &mut Command) -> std::io::Result<Result<i32, ExitStatus>> {
    hold_interrupts();
    if let Some(code) = interrupted() {
        return Ok(Ok(code));
    }
    let mut child = command.spawn()?;
    host::started(&child);
    let status = host::wait(&mut child)?;
    Ok(status.code().or_else(interrupted).ok_or(status))
}

/// Runs a program as `run_program` does, and returns what it writes. `None`
/// means that a signal came before the program.
pub fn run_program_captured(command: &mut Command) -> std::io::Result<Option<Output>> {
    hold_interrupts();
    if interrupted().is_some() {
        return Ok(None);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    host::started(&child);
    let mut errors = child.stderr.take().expect("standard error is piped");
    let errors = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        errors.read_to_end(&mut bytes).map(|_| bytes)
    });
    let mut stdout = Vec::new();
    let read = child
        .stdout
        .take()
        .expect("standard output is piped")
        .read_to_end(&mut stdout);
    let status = host::wait(&mut child)?;
    read?;
    let stderr = errors.join().expect("reading does not panic")?;
    Ok(Some(Output {
        status,
        stdout,
        stderr,
    }))
}

#[cfg(unix)]
mod unix {
    use super::{Child, ExitStatus};
    use std::sync::atomic::{AtomicI32, AtomicI64, AtomicUsize, Ordering::SeqCst};
    use std::time::Duration;

    /// The program that runs, or 0.
    static PROGRAM: AtomicI32 = AtomicI32::new(0);
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    /// The first signal, or 0.
    static FIRST: AtomicI32 = AtomicI32::new(0);
    /// When each signal last counted, in milliseconds.
    static LAST: [AtomicI64; 2] = [AtomicI64::new(0), AtomicI64::new(0)];
    /// Wakes the thread that waits for `COUNT` to change.
    static WAKE: AtomicI32 = AtomicI32::new(-1);

    /// The same signal counts once in this time, as it does in a program.
    const TOGETHER_MS: i64 = 500;

    fn now_ms() -> i64 {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut time) };
        // Zero means that the signal has not come.
        time.tv_sec as i64 * 1000 + time.tv_nsec as i64 / 1_000_000 + 1
    }

    /// Calls only what a signal handler can call.
    extern "C" fn received(signal: libc::c_int) {
        let last = &LAST[usize::from(signal == libc::SIGTERM)];
        let now = now_ms();
        let before = last.load(SeqCst);
        if before != 0 && now - before < TOGETHER_MS {
            return;
        }
        if last.compare_exchange(before, now, SeqCst, SeqCst).is_err() {
            return;
        }
        let _ = FIRST.compare_exchange(0, signal, SeqCst, SeqCst);
        COUNT.fetch_add(1, SeqCst);
        let program = PROGRAM.load(SeqCst);
        if program != 0 {
            unsafe { libc::kill(program, signal) };
        }
        unsafe { libc::write(WAKE.load(SeqCst), [0u8].as_ptr().cast(), 1) };
    }

    pub(super) fn install() {
        unsafe {
            let mut current: libc::sigaction = std::mem::zeroed();
            libc::sigaction(libc::SIGINT, std::ptr::null(), &mut current);
            if ![libc::SIG_DFL, libc::SIG_IGN].contains(&current.sa_sigaction) {
                // Another handler in this process already decides.
                return;
            }
            let mut pipe = [0; 2];
            if libc::pipe(pipe.as_mut_ptr()) != 0 {
                return;
            }
            for end in pipe {
                libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            WAKE.store(pipe[1], SeqCst);
            std::thread::spawn(move || watch(pipe[0]));
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = received as extern "C" fn(libc::c_int) as usize;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut());
            libc::sigaction(libc::SIGTERM, &action, std::ptr::null_mut());
        }
    }

    /// Ends what the signal alone did not end: the work before or after a
    /// program after the first signal, and a program after the second.
    fn watch(pipe: libc::c_int) {
        loop {
            let mut byte = [0u8];
            if unsafe { libc::read(pipe, byte.as_mut_ptr().cast(), 1) } != 1 {
                continue;
            }
            let second = COUNT.load(SeqCst) > 1;
            if !second && PROGRAM.load(SeqCst) != 0 {
                continue;
            }
            std::thread::sleep(Duration::from_secs(1));
            match PROGRAM.load(SeqCst) {
                0 => std::process::exit(interrupted().unwrap_or(130)),
                program if second => unsafe {
                    libc::kill(program, libc::SIGKILL);
                },
                _ => {}
            }
        }
    }

    pub(super) fn interrupted() -> Option<i32> {
        match FIRST.load(SeqCst) {
            0 => None,
            signal => Some(128 + signal),
        }
    }

    pub(super) fn started(child: &Child) {
        let program = child.id() as i32;
        PROGRAM.store(program, SeqCst);
        // A signal can come while the program starts.
        let first = FIRST.load(SeqCst);
        if first != 0 {
            unsafe { libc::kill(program, first) };
        }
    }

    pub(super) fn wait(child: &mut Child) -> std::io::Result<ExitStatus> {
        // The program keeps its number until it is waited for, so no signal
        // goes to another process that gets the number next.
        loop {
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            let flags = libc::WEXITED | libc::WNOWAIT;
            if unsafe { libc::waitid(libc::P_PID, child.id(), &mut info, flags) } == 0 {
                break;
            }
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
        PROGRAM.store(0, SeqCst);
        child.wait()
    }
}

#[cfg(not(unix))]
mod windows {
    use super::{Child, ExitStatus};
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::time::Duration;

    const INTERRUPTED: i32 = 130;

    static COUNT: AtomicUsize = AtomicUsize::new(0);

    pub(super) fn install() {
        // Another handler in this process already decides what Ctrl-C does.
        let _ = ctrlc::set_handler(|| {
            if COUNT.fetch_add(1, SeqCst) > 0 {
                std::thread::sleep(Duration::from_secs(1));
                std::process::exit(INTERRUPTED);
            }
        });
    }

    pub(super) fn interrupted() -> Option<i32> {
        (COUNT.load(SeqCst) > 0).then_some(INTERRUPTED)
    }

    /// The console sends Ctrl-C to the program too.
    pub(super) fn started(_child: &Child) {}

    pub(super) fn wait(child: &mut Child) -> std::io::Result<ExitStatus> {
        child.wait()
    }
}
