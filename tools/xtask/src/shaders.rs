//! `cargo xtask shaders`: compiles the engine's GLSL to the SPIR-V that is
//! committed beside it and that `vulkano_shaders::shader!` reads. With
//! `--check` it compares instead of writing, which is a step of the Linux gate.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::at;
use crate::project::root;

const SHADERS: &str = "engine/src/engine/rendering/shaders";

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
    let compiled = compile_all(&shaders)?;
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
        if compiled.contains_key(name.as_ref()) {
            continue;
        }
        changed += 1;
        println!("{} {name}", if check { "no shader for" } else { "removed" });
        if !check {
            std::fs::remove_file(&path).map_err(at(&path))?;
        }
    }
    println!("{} shaders, {changed} changed", compiled.len());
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

/// Every file under the folder. None if it is not there.
fn files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    if !folder.exists() {
        return Ok(found);
    }
    for entry in std::fs::read_dir(folder).map_err(at(folder))? {
        let path = entry.map_err(at(folder))?.path();
        match path.is_dir() {
            true => found.extend(files(&path)?),
            false => found.push(path),
        }
    }
    Ok(found)
}
