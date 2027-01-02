//! The system's file manager: Explorer, Finder or what Linux has.

use super::stoppable::spawn_apart;
use std::process::Command;

/// What shows a file in the system's file manager.
pub const REVEAL_LABEL: &str = "Open Folder";

/// Opens a file in the program that the system has for it.
pub fn open(path: &std::path::Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = spawn_apart(Command::new(program).arg(path));
}

/// Shows a file in its folder, or what is in a folder, in the system's file manager.
pub fn reveal(path: &std::path::Path) {
    let is_file = !path.is_dir();
    #[cfg(target_os = "windows")]
    let _ = spawn_apart(
        Command::new("explorer")
            .args(is_file.then_some("/select,"))
            .arg(path),
    );
    #[cfg(target_os = "macos")]
    let _ = spawn_apart(Command::new("open").args(is_file.then_some("-R")).arg(path));
    #[cfg(target_os = "linux")]
    let _ = spawn_apart(
        Command::new("xdg-open").arg(path.parent().filter(|_| is_file).unwrap_or(path)),
    );
}
