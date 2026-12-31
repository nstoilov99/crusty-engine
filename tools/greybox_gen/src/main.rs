//! Greybox world generator CLI (M3).
//!
//! Usage:
//!   greybox_gen [content_root] [--check | --force]
//!
//! Default: write all generated content (heights, scene, world
//! manifest) into the content root. `--check`: regenerate in memory and
//! byte-compare against the checked-in files — non-zero exit on any drift
//! (CI + export precondition; generated content is checked in, never rebuilt
//! by packaging). Remember to run the collision cook after regenerating.
//! Once somebody has sculpted the ground in the editor, its heights are not
//! checked any more, and only `--force` writes over them.

use std::path::{Path, PathBuf};

use greybox_gen::outputs::generate_all;
use greybox_gen::params::{GENERATOR_VERSION, SEED};
use greybox_gen::terrain::sculpted_path;
use rust_engine::engine::utils::save_together::{finish_saves, Saved, Saving};

fn main() {
    if let Err(e) = run() {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let check = args.iter().any(|a| a == "--check");
    let force = args.iter().any(|a| a == "--force");
    args.retain(|a| a != "--check" && a != "--force");
    let content_root = PathBuf::from(args.first().map(String::as_str).unwrap_or("content"));
    if !content_root.is_dir() {
        let root = content_root.display();
        return Err(format!("content root '{root}' is not a directory").into());
    }

    let mut outputs = generate_all();
    println!(
        "greybox_gen v{GENERATOR_VERSION} (seed {SEED:#010x}): {} output file(s)",
        outputs.len()
    );
    // Asked under the lock: a save that is ended there can bring it.
    let sculpted = content_root.join(sculpted_path());
    if check {
        let _saves = finish_saves(&content_root)?;
        if sculpted.try_exists()? {
            println!("the ground is sculpted: its heights are not checked");
            outputs.retain(|(rel, _)| !rel.ends_with(".heights"));
        }
        return compare(&content_root, &outputs);
    }

    let mut saving = Saving::start(&content_root)?;
    let is_sculpted = sculpted.try_exists()?;
    if is_sculpted && !force {
        let mark = sculpted.display();
        return Err(format!(
            "somebody has sculpted this ground ('{mark}' is there): --force writes over it"
        )
        .into());
    }
    if let Saved::Later(e) = saving.save(&outputs)? {
        return Err(e.into());
    }
    // Last: ground that is half written still counts as sculpted.
    if is_sculpted {
        std::fs::remove_file(&sculpted)?;
    }
    println!(
        "Wrote {} file(s) -> {} (now run: cargo xtask cook scenes/greybox.scene)",
        outputs.len(),
        content_root.display()
    );
    Ok(())
}

fn compare(
    content_root: &Path,
    outputs: &[(String, Vec<u8>)],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut drifted = 0usize;
    for (rel, bytes) in outputs {
        match std::fs::read(content_root.join(rel)) {
            Ok(on_disk) if &on_disk == bytes => {}
            Ok(_) => {
                eprintln!("DRIFT: '{rel}' differs from generated output");
                drifted += 1;
            }
            Err(e) => {
                eprintln!("DRIFT: '{rel}' unreadable: {e}");
                drifted += 1;
            }
        }
    }
    if drifted > 0 {
        let text = format!("{drifted} file(s) drifted — rerun greybox_gen and re-cook collision");
        return Err(text.into());
    }
    println!("check OK: all generated content matches");
    Ok(())
}
