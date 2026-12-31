//! `cargo xtask shaders`: compiles the engine's GLSL to the SPIR-V that is
//! committed beside it and that `vulkano_shaders::shader!` reads. With
//! `--check` it compares instead of writing, which is a step of the Linux gate.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::at;
use crate::project::root;

const SHADERS: &str = "engine/src/engine/rendering/shaders";
/// What the SPIR-V was made from: the fingerprint of each source, also of those
/// that are only included. It tells without a compiler that one has changed.
const SOURCES: &str = "sources.txt";

pub fn run(args: &[String]) -> Result<bool, String> {
    let check = match args {
        [] => false,
        [flag] if flag == "--check" => true,
        _ => return Err("usage: cargo xtask shaders [--check]".to_string()),
    };
    let version = glslc::version()?;
    if !version.starts_with(glslc::PINNED) {
        let message = format!(
            "this glslc is `{version}`, and the SPIR-V in Git is made with `{}`, the package \
             `glslc` of Ubuntu 24.04",
            glslc::PINNED
        );
        if check {
            return Err(message);
        }
        println!("{message}.\nIt works here, but make it again with that one before a commit.");
    }

    let shaders = root().join(SHADERS);
    let folder = shaders.join("spirv");
    // Before they are compiled: one that is saved meanwhile then counts as changed.
    let sources = sources(&shaders)?;
    let mut compiled = compile_all(&shaders)?;
    let count = compiled.len();
    compiled.insert(SOURCES.to_string(), sources.into_bytes());
    let mut changed = 0;
    for (name, spirv) in &compiled {
        let path = folder.join(name);
        if std::fs::read(&path).is_ok_and(|now| now == *spirv) {
            continue;
        }
        changed += 1;
        println!("{} {name}", if check { "out of date:" } else { "wrote" });
        if !check {
            std::fs::create_dir_all(&folder).map_err(at(&folder))?;
            std::fs::write(&path, spirv).map_err(at(&path))?;
        }
    }
    for path in files(&folder)? {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        // Any other file here is not ours to remove.
        let ours = path.parent() == Some(&folder) && name.ends_with(".spv");
        if !ours || compiled.contains_key(name.as_ref()) {
            continue;
        }
        changed += 1;
        println!("{} {name}", if check { "no shader for" } else { "removed" });
        if !check {
            std::fs::remove_file(&path).map_err(at(&path))?;
        }
    }
    println!("{count} shaders, {changed} files changed");
    if check && changed > 0 {
        println!("`cargo xtask shaders` compiles them again.");
    }
    Ok(!check || changed == 0)
}

/// The SPIR-V of each shader in these folders, by the name of its file.
fn compile_all(shaders: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut sources = BTreeMap::new();
    for path in files(shaders)? {
        let stage = path.extension().and_then(|extension| extension.to_str());
        if !matches!(stage, Some("vert" | "frag" | "comp")) {
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Some(other) = sources.insert(format!("{name}.spv"), path.clone()) {
            let (one, two) = (other.display(), path.display());
            return Err(format!("{one} and {two} have the same name"));
        }
    }
    std::thread::scope(|scope| {
        let compile = |(name, path): (String, PathBuf)| {
            let words = scope.spawn(move || glslc::compile(&path));
            (name, words)
        };
        let compiled: Vec<_> = sources.into_iter().map(compile).collect();
        compiled
            .into_iter()
            .map(|(name, words)| {
                let words = words.join().map_err(|_| format!("{name}: a panic"))?;
                let words = words.map_err(|e| e.to_string())?;
                Ok((
                    name,
                    words.iter().flat_map(|word| word.to_le_bytes()).collect(),
                ))
            })
            .collect()
    })
}

/// The text of [`SOURCES`]: a line for each, `<fingerprint> <path from here>`.
fn sources(shaders: &Path) -> Result<String, String> {
    let mut lines = Vec::new();
    for path in files(shaders)? {
        let kind = path.extension().and_then(|extension| extension.to_str());
        if !matches!(kind, Some("vert" | "frag" | "comp" | "glsl")) {
            continue;
        }
        let source = std::fs::read_to_string(&path).map_err(at(&path))?;
        let name = path.strip_prefix(shaders).unwrap_or(&path);
        let name = name.to_string_lossy().replace('\\', "/");
        lines.push((name, glslc::fingerprint(&source)));
    }
    lines.sort();
    let lines = lines.iter().map(|(name, hash)| format!("{hash} {name}\n"));
    Ok(lines.collect())
}

/// Every file under the folder, without following a link. None if it is not there.
fn files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    if !folder.exists() {
        return Ok(found);
    }
    for entry in std::fs::read_dir(folder).map_err(at(folder))? {
        let entry = entry.map_err(at(folder))?;
        let kind = entry.file_type().map_err(at(folder))?;
        if kind.is_dir() {
            found.extend(files(&entry.path())?);
        } else if kind.is_file() {
            found.push(entry.path());
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The build does not notice that a source has changed since. This does,
    /// also where there is no `glslc`.
    #[test]
    fn the_sources_are_those_that_were_compiled() {
        let shaders = root().join(SHADERS);
        let compiled = std::fs::read_to_string(shaders.join("spirv").join(SOURCES));
        let compiled = compiled.expect("the list is in Git");
        let now = sources(&shaders).expect("readable");
        assert!(
            now.lines().eq(compiled.lines()),
            "run `cargo xtask shaders`"
        );
    }
}
