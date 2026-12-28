//! Generates `$OUT_DIR/collision_registry.rs`: `include_bytes!` references to
//! the cooked greybox collision chunks + manifest (M6 D1). The `.ccol` files
//! stay the single source of truth; only references are generated.
//!
//! Paths are emitted absolute with forward slashes — backslashes inside a
//! string literal would be parsed as escape sequences on Windows. No
//! `canonicalize()`: it yields `\\?\` UNC paths that `include_bytes!` rejects.

use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn literal_path(p: &Path) -> String {
    p.to_str()
        .expect("collision content path is not valid UTF-8")
        .replace('\\', "/")
}

fn git(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// M9 D4: soft build stamp — short git hash, `-dirty` when the tree has
/// uncommitted changes, `"unknown"` without git. Must match the format the
/// client stamps (`game_client/build.rs`) for the mismatch warning to work.
fn emit_build_id(workspace_root: &Path) {
    println!(
        "cargo:rerun-if-changed={}",
        workspace_root.join(".git/HEAD").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        workspace_root.join(".git/index").display()
    );
    // logs/HEAD changes on every commit — plain HEAD doesn't while the
    // branch stays the same.
    println!(
        "cargo:rerun-if-changed={}",
        workspace_root.join(".git/logs/HEAD").display()
    );
    let build_id = match git(&["rev-parse", "--short", "HEAD"]).filter(|h| !h.is_empty()) {
        Some(hash) => {
            let dirty = git(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
            if dirty { format!("{hash}-dirty") } else { hash }
        }
        None => "unknown".to_string(),
    };
    println!("cargo:rustc-env=GIT_HASH={build_id}");
}

/// M21.1: the server's part of every Claw script that has one.
/// `scripts/npc/wolf-2.claw` becomes the module `claw_npc_wolf_2`. A script
/// with a mistake fails the build with its file and line.
#[cfg(feature = "claw")]
fn emit_scripts(content: &Path) {
    let root = content.join("scripts");
    let (mut dirs, mut files) = (vec![root.clone()], Vec::new());
    while let Some(dir) = dirs.pop() {
        println!("cargo:rerun-if-changed={}", dir.display());
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "claw") {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut out = String::new();
    let mut names = std::collections::HashMap::new();
    for path in files {
        let source = fs::read_to_string(&path).expect("read a script");
        let script = claw::compile(&source).unwrap_or_else(|errors| {
            for e in &errors {
                println!("cargo:error={}: {e}", path.display());
            }
            std::process::exit(1);
        });
        if script.server.is_empty() {
            continue;
        }
        let name = path.strip_prefix(&root).expect("below its root").with_extension("");
        let name = name.to_string_lossy().replace(|c: char| !c.is_ascii_alphanumeric(), "_");
        if let Some(other) = names.insert(name.clone(), path.clone()) {
            println!(
                "cargo:error={} and {} need names that differ in more than punctuation",
                other.display(),
                path.display()
            );
            std::process::exit(1);
        }
        writeln!(out, "pub mod claw_{name} {{\n{}}}", script.server).expect("write to a string");
    }
    let target = PathBuf::from(env::var("OUT_DIR").unwrap()).join("claw_scripts.rs");
    fs::write(target, out).expect("write the scripts");
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    emit_build_id(&manifest_dir.join("../.."));
    #[cfg(feature = "claw")]
    emit_scripts(&manifest_dir.join("../../content"));
    let content = manifest_dir.join("../../content/collision/greybox");
    println!("cargo:rerun-if-changed={}", content.display());

    let manifest = content.join("manifest.ron");
    assert!(
        manifest.is_file(),
        "collision manifest missing: {} (run tools/greybox_gen)",
        manifest.display()
    );

    let mut chunks: Vec<PathBuf> = fs::read_dir(&content)
        .expect("read collision content dir")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "ccol"))
        .collect();
    chunks.sort();
    assert!(!chunks.is_empty(), "no .ccol chunks in {}", content.display());

    let mut out = String::new();
    let _ = writeln!(
        out,
        "pub static COLLISION_MANIFEST: &[u8] = include_bytes!(\"{}\");",
        literal_path(&manifest)
    );
    println!("cargo:rerun-if-changed={}", manifest.display());
    let _ = writeln!(out, "pub static COLLISION_CHUNKS: &[&[u8]] = &[");
    for chunk in &chunks {
        println!("cargo:rerun-if-changed={}", chunk.display());
        let _ = writeln!(out, "    include_bytes!(\"{}\"),", literal_path(chunk));
    }
    let _ = writeln!(out, "];");

    let dest = PathBuf::from(env::var("OUT_DIR").unwrap()).join("collision_registry.rs");
    fs::write(dest, out).expect("write collision_registry.rs");
}
