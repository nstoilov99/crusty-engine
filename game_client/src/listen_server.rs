//! M9.6 P4: editor "Play As Listen Server" launcher. SpacetimeDB has no
//! true listen server — the sim always runs in the SpacetimeDB process —
//! so this runs `cargo xtask host`, then the editor joins as a regular
//! client. The server deliberately outlives play-exit;
//! `cargo xtask host --stop` ends it.

use std::sync::mpsc::{channel, Receiver};

use rust_engine::engine::editor::local_server::host_command;

/// Off-thread launcher; the receiver yields exactly one message. Dropping
/// the receiver abandons the wait but not the server (by design).
pub fn spawn_launcher(port: u16, module: String) -> Receiver<Result<(), String>> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(launch(port, &module));
    });
    rx
}

fn launch(port: u16, module: &str) -> Result<(), String> {
    let output = host_command(port, module)
        .output()
        .map_err(|e| format!("cargo xtask host: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    // The compiler writes there too; the reason is at the end.
    let text = String::from_utf8_lossy(&output.stderr);
    let lines: Vec<_> = text.lines().collect();
    Err(lines[lines.len().saturating_sub(20)..].join("\n"))
}
