//! Waiting for a child process and ending it, with what it started.

use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

/// The child's exit status, or `None` when it is still running after
/// `timeout`.
pub fn wait(child: &mut Child, timeout: Duration) -> Result<Option<ExitStatus>, String> {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(Some(status));
        }
        if started.elapsed() >= timeout {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Start the child in a process group of its own, so that [`stop`] can end
/// the display server and the client with the wrapper that started them.
#[cfg(unix)]
pub fn own_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(not(unix))]
pub fn own_group(_: &mut Command) {}

/// End the child and everything it started.
pub fn stop(child: &mut Child) {
    let id = child.id().to_string();
    // Best effort either way: the run has failed already.
    // `--`: without it procps reads the negative id as an option, kills
    // nothing and reports success.
    #[cfg(unix)]
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{id}")])
        .status();
    #[cfg(not(unix))]
    let _ = Command::new("taskkill")
        .args(["/PID", &id, "/T", "/F"])
        .status();
    let _ = child.kill();
    let _ = child.wait();
}
