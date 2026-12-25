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

/// Start the child in a process group of its own: Ctrl-C at the terminal no
/// longer reaches it, and [`end_tree`] can end it with everything it started.
#[cfg(unix)]
pub fn own_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(not(unix))]
pub fn own_group(_: &mut Command) {}

/// End a child of [`own_group`] and everything it started. `gently` lets them
/// finish first; Windows knows no such way for a program without a window.
pub fn end_tree(pid: u32, gently: bool) -> Result<(), String> {
    let mut command = match cfg!(windows) {
        true => Command::new("taskkill"),
        false => Command::new("kill"),
    };
    match cfg!(windows) {
        true => command.args(["/F", "/T", "/PID", &pid.to_string()]),
        // `--`: without it procps reads the negative id as an option, kills
        // nothing and reports success.
        false => command.args([
            if gently { "-TERM" } else { "-KILL" },
            "--",
            &format!("-{pid}"),
        ]),
    };
    let output = command
        .output()
        .map_err(|e| format!("stopping {pid}: {e}"))?;
    match output.status.success() {
        true => Ok(()),
        false => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            Err(format!("stopping {pid}: {}", stderr.trim()))
        }
    }
}

/// What a PowerShell script prints.
#[cfg(windows)]
pub fn powershell(script: &str) -> Result<String, String> {
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map_err(|e| format!("powershell: {e}"))?;
    match output.status.success() {
        true => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        false => Err(String::from_utf8_lossy(&output.stderr).into_owned()),
    }
}

/// End the child and everything it started.
pub fn stop(child: &mut Child) {
    // Best effort: the run has failed already.
    let _ = end_tree(child.id(), false);
    let _ = child.kill();
    let _ = child.wait();
}
