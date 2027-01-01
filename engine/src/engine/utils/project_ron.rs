//! How RON files that belong to a project are written.

use ron::ser::PrettyConfig;

/// RON's own default has other line ends on Windows. A project's files are in Git and are
/// compared byte for byte, so they are the same on every system.
pub fn pretty() -> PrettyConfig {
    PrettyConfig::new().new_line("\n".into())
}

#[cfg(test)]
mod tests {
    /// Fails without the setting on Windows only.
    #[test]
    fn a_file_has_the_same_line_ends_on_every_system() {
        let text = ron::ser::to_string_pretty(&vec![1, 2], super::pretty()).expect("written");
        assert_eq!(text, "[\n    1,\n    2,\n]");
    }
}
