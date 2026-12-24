//! What the CLI does with Ctrl-C while a program runs.
//!
//! The terminal sends Ctrl-C to the CLI and to the program alike. The program
//! runs its finalizers, and the CLI has to outlive it to return its exit code
//! and to remove the directory it ran in.

use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::Once;
use std::time::Duration;

const INTERRUPTED: i32 = 130;

static COUNT: AtomicUsize = AtomicUsize::new(0);

/// Keeps the first Ctrl-C from ending this process, from now on. A second one
/// ends it, after a moment in which a program that stops can still be waited
/// for.
pub fn hold_interrupts() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        // Another handler in this process already decides what Ctrl-C does.
        let _ = ctrlc::set_handler(|| {
            if COUNT.fetch_add(1, SeqCst) > 0 {
                std::thread::sleep(Duration::from_secs(1));
                std::process::exit(INTERRUPTED);
            }
        });
    });
}

/// The exit code of an interrupted command, once Ctrl-C has come.
pub fn interrupted() -> Option<i32> {
    (COUNT.load(SeqCst) > 0).then_some(INTERRUPTED)
}

/// Runs a program and waits until it ends, also after Ctrl-C. The program does
/// not start when Ctrl-C came before it. The status is returned when another
/// signal killed the program.
pub fn run_program(command: &mut Command) -> std::io::Result<Result<i32, ExitStatus>> {
    hold_interrupts();
    if let Some(code) = interrupted() {
        return Ok(Ok(code));
    }
    let status = command.status()?;
    Ok(status.code().or_else(interrupted).ok_or(status))
}
