//! M9.6 P4: editor "Play As Listen Server" launcher. SpacetimeDB has no
//! true listen server — the sim always runs in the SpacetimeDB process —
//! so this runs `cargo xtask host`, then the editor joins as a regular
//! client. The server deliberately outlives play-exit;
//! `cargo xtask host --stop` ends it. Publish Data of the table editor runs here too.

use std::process::Command;
use std::sync::mpsc::{channel, Receiver};

/// What a command printed, or why it failed.
pub type Ended = Result<String, String>;

/// Runs a command off the main thread; the receiver yields exactly one message. Dropping
/// the receiver abandons the wait but not the command (by design).
pub fn run(command: Command) -> Receiver<Ended> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(output(command));
    });
    rx
}

fn output(mut command: Command) -> Ended {
    let output = command.output().map_err(|e| format!("cargo xtask: {e}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    // The compiler writes there too; the reason is at the end.
    let text = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<_> = text.lines().collect();
    Err(lines[lines.len().saturating_sub(20)..].join("\n"))
}
