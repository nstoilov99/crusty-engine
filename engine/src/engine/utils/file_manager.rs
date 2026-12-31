//! The system's file manager: Explorer, Finder or what Linux has.

/// What shows a file in the system's file manager.
pub const REVEAL_LABEL: &str = if cfg!(windows) {
    "Reveal in Explorer"
} else if cfg!(target_os = "macos") {
    "Reveal in Finder"
} else {
    "Reveal in File Manager"
};

/// Opens a file in the program that the system has for it.
pub fn open(path: &std::path::Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// Shows a file in its folder, or what is in a folder, in the system's file manager.
pub fn reveal(path: &std::path::Path) {
    use std::process::Command;
    let is_file = !path.is_dir();
    #[cfg(target_os = "windows")]
    let _ = Command::new("explorer")
        .args(is_file.then_some("/select,"))
        .arg(path)
        .spawn();
    #[cfg(target_os = "macos")]
    let _ = Command::new("open")
        .args(is_file.then_some("-R"))
        .arg(path)
        .spawn();
    #[cfg(target_os = "linux")]
    let _ = Command::new("xdg-open")
        .arg(path.parent().filter(|_| is_file).unwrap_or(path))
        .spawn();
}
