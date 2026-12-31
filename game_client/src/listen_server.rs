//! M9.6 P4: editor "Play As Listen Server" launcher. SpacetimeDB has no
//! true listen server — the sim always runs in the SpacetimeDB process —
//! so this runs `cargo xtask host`, then the editor joins as a regular
//! client. The server deliberately outlives play-exit;
//! `cargo xtask host --stop` ends it. Publish Data of the table editor runs here too.

use std::process::Command;
use std::sync::mpsc::{channel, Receiver};

/// What a command had to say.
pub struct Ended {
    /// Also of one that failed: it may have done a part.
    pub printed: String,
    pub result: Result<(), String>,
}

/// Runs a command off the main thread; the receiver yields exactly one message. Dropping
/// the receiver abandons the wait but not the command (by design).
pub fn run(command: Command) -> Receiver<Ended> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let ended = output(command).unwrap_or_else(|e| Ended {
            printed: String::new(),
            result: Err(format!("cargo xtask: {e}")),
        });
        let _ = tx.send(ended);
    });
    rx
}

fn output(mut command: Command) -> std::io::Result<Ended> {
    let output = command.output()?;
    // The compiler writes there too; the reason is at the end.
    let text = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<_> = text.lines().collect();
    let why = || lines[lines.len().saturating_sub(20)..].join("\n");
    Ok(Ended {
        printed: String::from_utf8_lossy(&output.stdout).into_owned(),
        result: output.status.success().then_some(()).ok_or_else(why),
    })
}
