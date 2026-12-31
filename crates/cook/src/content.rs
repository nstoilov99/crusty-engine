//! What is in the pak of a package, made of the files of the project.

use crate::collision::Cooked;
use crate::paint::PaintAsPacked;
use crate::{at, binary, cook_collision, files_of, paint, replace_sources, used, Log, Package};
use game_shared::hash::fnv1a_64;
use game_shared::net::schema::WORLD_SCENE;
use rules::{Cache, Rule, Work};
use rust_engine::engine::assets::asset_source;
use rust_engine::engine::assets::pak::{self, Source};
use rust_engine::engine::assets::texture::replace_textures;
use rust_engine::engine::input::input_file::INPUT_FILE;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::Path;

const PAK: Rule = Rule {
    name: "pak",
    version: pak::VERSION,
};
/// Its output.
const MADE: &str = "made";
/// The input of the pak: the path and the hash of each file.
const FILES: &str = "files";

/// The content of a package.
pub struct Content {
    pub pak: Vec<u8>,
    /// The files of the project that it needs, and why it needs each.
    pub why: BTreeMap<String, String>,
    /// Those that nothing names.
    pub left_out: Vec<String>,
    /// The rules that ran for it, each with what for. Without those that import models.
    pub ran: Vec<String>,
    collision: Vec<(String, Cooked)>,
    /// The paint of each scene that has some.
    paint: Vec<PaintAsPacked>,
}

impl Content {
    /// An error if the project changed since, so that the pak may have a file and not one
    /// that it names, or a scene with other collision.
    pub fn check_current(&self, package: &Package) -> Result<(), String> {
        let _saves = asset_source::finish_saves().map_err(|e| e.to_string())?;
        if !used(package)?.1.keys().eq(self.why.keys()) {
            return Err("the project changed while it was packed".into());
        }
        // A save has the ground and its paint together, and the ground was read later.
        if let Some(paint) = self.paint.iter().find(|paint| !paint.is_current()) {
            return Err(format!(
                "content/{} changed while it was packed",
                paint.list
            ));
        }
        let mut scenes = self.collision.iter();
        match scenes.find(|(_, cooked)| !cooked.is_current()) {
            Some((scene, _)) => Err(format!("'{scene}' changed while it was packed")),
            None => Ok(()),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AlwaysPacked {
    /// What only code names, or a graph that puts a path together. A folder ends in `/`.
    always_packed: Vec<String>,
}

/// Cooks what this package needs.
pub fn content(package: &Package, log: Log) -> Result<Content, String> {
    // Of a save meanwhile, `check_current` tells. The editor does not wait for a package.
    let saves = asset_source::finish_saves().map_err(|e| e.to_string())?;
    let (mut files, why) = used(package)?;
    if package.server.is_some() && !why.contains_key(WORLD_SCENE) {
        return Err(format!(
            "the servers have the world of {WORLD_SCENE}, which this package has not: list it in `always_packed` of project.ron"
        ));
    }
    let project = asset_source::PROJECT_FILE;
    let for_game = files.remove(project);
    let (kept, left_out): (BTreeMap<_, _>, BTreeMap<_, _>) = files
        .into_iter()
        .partition(|(path, _)| why.contains_key(path));
    let mut files = kept;
    paint::read(&mut files)?;
    drop(saves);
    let paint = paint::check(&files)?;

    let collision = cook_collision(&mut files, log)?;
    let ran = collision.iter().filter(|(_, cooked)| cooked.ran);
    let mut ran: Vec<_> = ran.map(|(scene, _)| format!("collision {scene}")).collect();
    // After the scenes were read: a model that changes from here on is seen when it is
    // asked whether they are as they were.
    replace_sources(&mut files)?;
    binary::check_links(&files)?;
    binary::replace_text(&mut files, log)?;
    let content = asset_source::content_root_path().ok_or("the content is in a pak")?;
    let textures = replace_textures(&content, &mut files).map_err(|e| e.to_string())?;
    ran.extend(textures.iter().map(|texture| format!("texture {texture}")));
    files.extend(for_game.map(|file| (project.to_string(), file)));

    let cache = content
        .parent()
        .unwrap_or(Path::new(""))
        .join(".cache/cook");
    for source in files.values_mut() {
        if let Source::File(file) = source {
            *source = Source::Bytes(std::fs::read(&*file).map_err(at(file))?);
        }
    }
    let pak = make_pak(&cache, &package.scene, &files, &mut ran)?;
    Ok(Content {
        pak,
        why,
        left_out: left_out.into_keys().collect(),
        ran,
        collision,
        paint,
    })
}

/// All files that could be in it, and why those are that will be.
fn used(package: &Package) -> Result<(BTreeMap<String, Source>, BTreeMap<String, String>), String> {
    let mut files = files_of(package)?;
    // It is cooked for the scenes. Whatever its case, as the pak finds it.
    files.retain(|path, _| !path.to_lowercase().starts_with("collision/"));
    let why = used::used(&files, roots(package, &files)?)?;
    Ok((files, why))
}

/// What a package has whether a file names it or not.
fn roots(
    package: &Package,
    files: &BTreeMap<String, Source>,
) -> Result<Vec<(String, String)>, String> {
    let mut roots = vec![
        (package.scene.clone(), "the game starts with it".to_string()),
        (INPUT_FILE.to_string(), "it says what each key does".into()),
    ];
    for ty in game_shared::table::types() {
        // A folder on Windows would find it in another case.
        let mut paths = files.keys();
        match paths.find(|path| path.eq_ignore_ascii_case(ty.path)) {
            Some(path) if path == ty.path => {
                roots.push((path.clone(), "the game takes its numbers from it".into()));
            }
            Some(path) => return Err(format!("content/{path} has to be called {}", ty.path)),
            None => {}
        }
    }
    for scene in &package.more_scenes {
        roots.push((scene.clone(), "the package was to have it".into()));
    }
    let project: AlwaysPacked = asset_source::read_project()?;
    for name in project.always_packed {
        let why = format!("'{name}' in `always_packed` of project.ron");
        let paths = files.keys();
        let paths = paths.filter(|path| {
            **path == name || name.ends_with('/') && path.starts_with(name.as_str())
        });
        let before = roots.len();
        roots.extend(paths.map(|path| (path.clone(), why.clone())));
        if roots.len() == before {
            return Err(format!("{why} is no file in the content folder"));
        }
    }
    Ok(roots)
}

/// Its files are not on the disk as they are packed, so the rule reads their hashes.
fn make_pak(
    cache: &Path,
    start_scene: &str,
    files: &BTreeMap<String, Source>,
    ran: &mut Vec<String>,
) -> Result<Vec<u8>, String> {
    let mut hashes = String::new();
    for (path, source) in files {
        if let Source::Bytes(bytes) = source {
            hashes += &format!("{:016x} {path}\n", fnv1a_64(bytes));
        }
    }
    let cache = Cache::with_reader(cache, move |_| Ok(Some(hashes.clone().into_bytes())));
    run(&cache, PAK, start_scene, ran, |work| {
        work.read(FILES)?;
        Ok(pak::to_bytes(files, Some(start_scene))?)
    })
}

/// What this rule makes for `job`, and notes in `ran` if it had to be made.
fn run(
    cache: &Cache,
    rule: Rule,
    job: &str,
    ran: &mut Vec<String>,
    make: impl FnOnce(&mut Work) -> Result<Vec<u8>, rules::Error>,
) -> Result<Vec<u8>, String> {
    let made = cache.run(
        rule,
        job,
        |_| true,
        |work| {
            let bytes = make(work)?;
            work.write(MADE, bytes);
            Ok(())
        },
    );
    let mut made = made.map_err(|e| format!("{} {job}: {e}", rule.name))?;
    if made.ran {
        ran.push(format!("{} {job}", rule.name));
    }
    let bytes = made.files.remove(MADE);
    bytes.ok_or_else(|| format!("{} {job}: nothing was made", rule.name))
}
