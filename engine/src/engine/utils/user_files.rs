//! The files that remember one person's editor: window geometry, dock
//! layout, preferences, key map and per-graph view state.
//!
//! A headless run has to look the same on every machine and must leave the
//! checkout as it found it, so it calls [`ignore`]: from then on each of
//! those files loads as its built-in default and is never written.
//! Project content (scenes, assets, `project.ron`) is not a user file.

use std::sync::atomic::{AtomicBool, Ordering};

static IGNORED: AtomicBool = AtomicBool::new(false);

/// Stop reading and writing user files for the rest of the process.
pub fn ignore() {
    IGNORED.store(true, Ordering::Relaxed);
}

/// True once [`ignore`] was called. Every user-file loader returns its
/// default, and every saver returns `Ok(())` without writing, when it is.
pub fn ignored() -> bool {
    IGNORED.load(Ordering::Relaxed)
}
