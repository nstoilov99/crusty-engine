//! The rule that makes the `.mesh` and the `.anim` files of a source, and what
//! puts a source and its `.import` file into the content folder.

use super::{is_source, split_clip, ImportFile, ImportedClip, Take};
use crate::engine::assets::asset_source::{clean, AssetFiles};
use crate::engine::assets::mesh_import::{
    anim_binary_bytes, apply_import_settings, export_materials, load_anim_binary_from_bytes,
    mesh_binary_bytes, read_anim, write_anim_binary, MeshImportSettings, UpAxis,
};
use crate::engine::assets::model_loader::{load_model, RawAnimationClip};
use crate::engine::assets::{model_loader_gltf, model_loader_obj};
use crate::engine::utils::atomic_file::atomic_write;
use rules::{Cache, Made, Rule, Work};
use std::collections::BTreeMap;
use std::error::Error;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Another version makes every import again. It goes up with each change of what
/// comes out, also in a reader or in the formats of `.mesh` and `.anim`.
const IMPORT: Rule = Rule {
    name: "import",
    version: 1,
};

/// The name of the output that is the mesh. A clip's is `#` and its name.
const MESH: &str = "mesh";
/// The name of the output that says which clips there are, as `.import` files do.
const CLIPS: &str = "clips";

/// Reads one asset of a source: its mesh, or the clip after the `#`.
pub(super) fn read_import(folder: &Path, name: &str) -> Result<Vec<u8>, Box<dyn Error>> {
    let (source, clip) = split_clip(name);
    let output = clip.map_or(MESH.to_string(), |clip| format!("#{clip}"));
    let mut made = run(folder, source, |name| name == output)?;
    made.files.remove(&output).ok_or_else(|| {
        let missing = match clip {
            Some(clip) => format!("has no clip '{clip}', only {:?}", clip_names(&made)),
            None => "is imported for its clips alone and has no mesh".to_string(),
        };
        format!("'{source}' {missing}").into()
    })
}

/// What is in a source.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contents {
    pub has_mesh: bool,
    /// By the names that they have after the `#`.
    pub clips: Vec<String>,
    /// Those that the `.import` file has and the source no longer.
    pub missing: Vec<String>,
}

/// What is in a source, which is imported if it is not in the cache as it is now.
pub fn contents(files: &AssetFiles, source: &str) -> Result<Contents, Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak has no sources")?;
    let source = &clean(source);
    let made = run(&folder, source, |name| name == CLIPS)?;
    let missing = match found_clips(&made)? {
        Some(found) => {
            let mut recorded = ImportFile::read(files, source)?.clips;
            recorded.retain(|clip| found.iter().all(|found| found.name != clip.name));
            recorded.into_iter().map(|clip| clip.name).collect()
        }
        None => Vec::new(),
    };
    Ok(Contents {
        has_mesh: made.names.iter().any(|name| name == MESH),
        clips: clip_names(&made),
        missing,
    })
}

/// `None` for a source that is imported without its clips.
fn found_clips(made: &Made) -> Result<Option<Vec<ImportedClip>>, Box<dyn Error>> {
    let clips = made.files.get(CLIPS);
    Ok(clips.map(|text| ron::de::from_bytes(text)).transpose()?)
}

/// Writes the clips of a source to its `.import` file that are not in it yet, or
/// look different now. Until then a new clip can become another one, when the source
/// has two of its name and their order changes.
pub fn record_clips(files: &AssetFiles, source: &str) -> Result<(), Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak has no sources")?;
    let made = run(&folder, &clean(source), |name| name == CLIPS)?;
    let mut found = found_clips(&made)?.unwrap_or_default();
    let recorded = ImportFile::read(files, source)?.clips;
    let is_recorded = |clip: &ImportedClip| {
        let same = recorded.iter().find(|other| other.name == clip.name);
        same.is_some_and(|other| other.take.is_like(&clip.take))
    };
    found.retain(|clip| !is_recorded(clip));
    if found.is_empty() {
        return Ok(());
    }
    ImportFile::edit(files, source, |import| {
        for clip in found {
            match import.clips.iter_mut().find(|c| c.name == clip.name) {
                Some(recorded) => recorded.take = clip.take,
                None => import.clips.push(clip),
            }
        }
    })
}

fn clip_names(made: &Made) -> Vec<String> {
    let names = made.names.iter().filter_map(|name| name.strip_prefix('#'));
    names.map(str::to_string).collect()
}

/// What a package has in place of a source: its mesh and its clips, by the paths
/// that [`super::read`] asks a pak for, and its materials.
pub fn for_the_pak(
    files: &AssetFiles,
    source: &str,
) -> Result<Vec<(String, Vec<u8>)>, Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak has no sources")?;
    if let [clip, ..] = contents(files, source)?.missing.as_slice() {
        return Err(missing_clip(source, clip).into());
    }
    let made = run(&folder, source, |name| name != CLIPS)?;
    let mut packed: Vec<_> = made
        .files
        .into_iter()
        .map(|(output, bytes)| match output.as_str() {
            MESH => (format!("{source}.mesh"), bytes),
            clip => (format!("{source}{clip}.anim"), bytes),
        })
        .collect();
    let import = ImportFile::read(files, source)?.for_the_pak();
    packed.push((ImportFile::path(source), import.to_text()?.into_bytes()));
    Ok(packed)
}

/// What to do about one of [`Contents::missing`].
pub fn missing_clip(source: &str, clip: &str) -> String {
    let import = ImportFile::path(source);
    format!(
        "'{source}': clip '{clip}' is no longer in it. Put it back, or remove '{clip}' from \
         '{import}' if nothing needs it"
    )
}

/// Runs the rule if it has to. The cache is beside the content folder.
fn run(folder: &Path, source: &str, wanted: impl Fn(&str) -> bool) -> Result<Made, Box<dyn Error>> {
    let project = folder.parent().unwrap_or(Path::new(""));
    let cache = Cache::new(project.join(".cache/import"), folder);
    let made = cache.run(IMPORT, source, wanted, |work| {
        make(work, folder, source).map_err(|e| e.to_string().into())
    });
    made.map_err(|e| format!("'{source}': {e}").into())
}

fn make(work: &mut Work, folder: &Path, source: &str) -> Result<(), Box<dyn Error>> {
    let import = match work.read(&ImportFile::path(source)) {
        Ok(bytes) => {
            ImportFile::parse(&bytes).map_err(|e| format!("'{}': {e}", ImportFile::path(source)))?
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => ImportFile::default(),
        Err(e) => return Err(e.into()),
    };
    // The readers open the files themselves. Read here first, so that a file that
    // changes in between has another hash than the one that is noted.
    let bytes = work.read(source)?;
    for other in files_named_in(source, &bytes)? {
        match work.read(&clean(&beside(source, &other))) {
            Ok(_) => {}
            // An OBJ is a model without its materials too.
            Err(e) if e.kind() == io::ErrorKind::NotFound && is_obj(source) => {}
            Err(e) => return Err(e.into()),
        }
    }

    let mut model = load_model(&folder.join(source))?;
    let settings = settings_for(source, &import.settings);
    apply_import_settings(&mut model, &settings);
    if !settings.animation_only {
        work.write(MESH, mesh_binary_bytes(&model));
    } else if model.animations.is_empty() {
        return Err("has no animation clips, and is imported for them alone".into());
    }
    if settings.import_animations || settings.animation_only {
        let clips = name_clips(&import.clips, &model.animations, stem(source))?;
        work.write(CLIPS, ron::ser::to_string(&clips)?.into_bytes());
        let bones: Vec<String> = model.bones.iter().map(|bone| bone.name.clone()).collect();
        for (mut clip, named) in model.animations.into_iter().zip(clips) {
            clip.name = named.name;
            clip.events = named.events;
            let bytes = anim_binary_bytes(std::slice::from_ref(&clip), &bones);
            work.write(format!("#{}", clip.name), bytes);
        }
    }
    Ok(())
}

/// FBX and glTF say which way is up, and their readers heed it, so that setting is
/// for the formats that do not.
fn settings_for(source: &str, settings: &MeshImportSettings) -> MeshImportSettings {
    let mut settings = settings.clone();
    if !is_obj(source) {
        settings.up_axis = UpAxis::YUp;
    }
    settings
}

/// In lower case.
fn extension(source: &str) -> String {
    let extension = Path::new(source).extension().unwrap_or_default();
    extension.to_string_lossy().to_ascii_lowercase()
}

fn is_obj(source: &str) -> bool {
    extension(source) == "obj"
}

/// The other files that a source names, by their paths from its folder.
fn files_named_in(source: &str, bytes: &[u8]) -> Result<Vec<String>, Box<dyn Error>> {
    let mut names = match extension(source).as_str() {
        "gltf" | "glb" => model_loader_gltf::files_named_in(bytes)?,
        "obj" => model_loader_obj::files_named_in(bytes),
        _ => Vec::new(),
    };
    names.sort();
    names.dedup();
    Ok(names)
}

/// The path of a file from the folder that `source` is in.
fn beside(source: &str, name: &str) -> String {
    match source.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/{name}"),
        None => name.to_string(),
    }
}

/// `Duck` of `models/Duck.glb`.
fn stem(source: &str) -> &str {
    let name = source.rsplit('/').next().unwrap_or(source);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

// ── Clips ──

/// What no clip may have in its name: it is part of paths, on Windows too.
const NOT_IN_A_NAME: [char; 10] = ['/', '\\', '#', ':', '*', '?', '"', '<', '>', '|'];

impl Take {
    fn of(clip: &RawAnimationClip) -> Self {
        let (mut keys, mut place, mut sum, mut shape) = (0, 0u32, 0.0, 0.0);
        let mut add = |time: f32, values: &[f32]| {
            keys += 1;
            for value in std::iter::once(&time).chain(values) {
                let value = f64::from(*value);
                place += 1;
                sum += value.abs();
                shape += value * f64::from(place % 97) / 97.0;
            }
        };
        for channel in &clip.channels {
            for (time, position) in &channel.position_keys {
                add(*time, &position.to_array());
            }
            for (time, rotation) in &channel.rotation_keys {
                add(*time, &rotation.to_array());
            }
            for (time, scale) in &channel.scale_keys {
                add(*time, &scale.to_array());
            }
        }
        Self {
            seconds: clip.duration_seconds,
            keys,
            sum: sum as f32,
            shape: shape as f32,
        }
    }

    fn is_like(&self, other: &Self) -> bool {
        let near = |a: f32, b: f32| (a - b).abs() <= 1e-5 * self.sum.max(other.sum).max(1.0);
        self.keys == other.keys
            && near(self.seconds, other.seconds)
            && near(self.sum, other.sum)
            && near(self.shape, other.shape)
    }
}

/// The clips that were found in a source, in their order, each with its name.
///
/// One that was recorded keeps it: the only clip with that name in the source, or,
/// of several, the one with the same keys. If there is none, nothing has that name,
/// never another clip in its place. A new clip is called as in the source.
fn name_clips(
    recorded: &[ImportedClip],
    found: &[RawAnimationClip],
    stem: &str,
) -> Result<Vec<ImportedClip>, Box<dyn Error>> {
    check_names(recorded)?;
    let takes: Vec<Take> = found.iter().map(Take::of).collect();
    let mut named: Vec<Option<ImportedClip>> = vec![None; found.len()];
    for clip in recorded {
        let is_named = |i: &usize| found[*i].name == clip.source;
        let same_name: Vec<usize> = (0..found.len()).filter(is_named).collect();
        let is_only = recorded.iter().filter(|c| c.source == clip.source).count() == 1;
        let place = match same_name[..] {
            [only] if is_only => Some(only),
            _ => same_name
                .into_iter()
                .find(|i| named[*i].is_none() && takes[*i].is_like(&clip.take)),
        };
        if let Some(place) = place {
            named[place] = Some(ImportedClip {
                take: takes[place],
                ..clip.clone()
            });
        }
    }

    let mut names: Vec<String> = recorded.iter().map(|c| c.name.to_lowercase()).collect();
    let clips = named.into_iter().enumerate().map(|(i, named)| {
        named.unwrap_or_else(|| {
            let name = free_name(&first_name(&found[i].name, stem), &names);
            names.push(name.to_lowercase());
            ImportedClip {
                name,
                source: found[i].name.clone(),
                take: takes[i],
                events: Vec::new(),
            }
        })
    });
    Ok(clips.collect())
}

/// They are written by hand too.
fn check_names(recorded: &[ImportedClip]) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for ImportedClip { name, .. } in recorded {
        if name.is_empty() || name.contains(NOT_IN_A_NAME) {
            return Err(format!(
                "'{name}' cannot be the name of a clip: it is empty or has one of {}",
                NOT_IN_A_NAME.iter().collect::<String>()
            ));
        }
        if !seen.insert(name.to_lowercase()) {
            return Err(format!("two clips are called '{name}'"));
        }
    }
    Ok(())
}

/// The name of a new clip. What programs write when nobody named it says
/// nothing, so that is the name of the file.
fn first_name(source: &str, stem: &str) -> String {
    let says_nothing = ["", "mixamo.com", "Take 001", "Unnamed"].contains(&source);
    let name = if says_nothing { stem } else { source };
    name.replace(NOT_IN_A_NAME, "_")
}

/// `name`, or the first of `name-2`, `name-3` and so on that is not taken.
/// `taken` is in lower case, as Windows sees them.
fn free_name(name: &str, taken: &[String]) -> String {
    let mut free = name.to_string();
    let mut next = 2;
    while taken.contains(&free.to_lowercase()) {
        free = format!("{name}-{next}");
        next += 1;
    }
    free
}

// ── Writing ──

impl ImportFile {
    fn to_text(&self) -> Result<String, Box<dyn Error>> {
        Ok(ron::ser::to_string_pretty(self, Default::default())?)
    }

    /// Changes the file of this asset. It is read again for that, so that what
    /// somebody else wrote to another part of it stays.
    pub fn edit(
        files: &AssetFiles,
        asset: &str,
        change: impl FnOnce(&mut Self),
    ) -> Result<(), Box<dyn Error>> {
        let folder = files.folder().ok_or("a pak cannot be written to")?;
        let mut import = Self::read(files, asset)?;
        change(&mut import);
        let path = folder.join(Self::path(&clean(asset)));
        atomic_write(&path, import.to_text()?)
            .map_err(|e| format!("{}: {e}", path.display()).into())
    }
}

/// The bones and all clips of an `.anim` or of a source, each by its own name.
pub fn read_clips(files: &AssetFiles, asset: &str) -> Result<Clips, Box<dyn Error>> {
    if !is_source(asset) {
        return read_anim(files, asset);
    }
    let folder = files.folder().ok_or("a pak has no sources")?;
    let mut all = Clips::default();
    let made = run(&folder, &clean(asset), |name| name.starts_with('#'))?;
    for bytes in made.files.values() {
        let (bones, clips) = load_anim_binary_from_bytes(bytes)?;
        all.0 = bones;
        all.1.extend(clips);
    }
    Ok(all)
}

/// The names of the bones, and the clips.
type Clips = (Vec<String>, Vec<RawAnimationClip>);

/// Saves the events of what [`read_clips`] gave: in the `.anim`, or in the
/// `.import` file of the source, which then holds the names of its clips too.
pub fn save_events(
    files: &AssetFiles,
    asset: &str,
    (bones, clips): (&[String], &[RawAnimationClip]),
) -> Result<(), Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak cannot be written to")?;
    let file = folder.join(clean(asset));
    if !is_source(asset) {
        return write_anim_binary(&file, clips, bones)
            .map_err(|e| format!("'{asset}': {e}").into());
    }
    record_clips(files, asset)?;
    ImportFile::edit(files, asset, |import| {
        for clip in clips {
            if let Some(named) = import.clips.iter_mut().find(|c| c.name == clip.name) {
                named.events = clip.events.clone();
            }
        }
    })
}

/// Moves an asset within the content folder, and its `.import` file with it.
/// Refuses if there is one of either at the new place, and if a source would lose the
/// files that it names.
pub fn move_asset(files: &AssetFiles, from: &str, to: &str) -> Result<(), Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak cannot be written to")?;
    let (from, to) = (&*clean(from), &*clean(to));
    let file = |path: &str| folder.join(path);
    let imports = (ImportFile::path(from), ImportFile::path(to));
    for (old, new) in [(from, to), (&imports.0, &imports.1)] {
        // On Windows a name in another case is the same file.
        let is_same = || file(old).canonicalize().ok() == file(new).canonicalize().ok();
        if file(new).exists() && !is_same() {
            return Err(format!("'{new}' already exists").into());
        }
    }
    if is_source(from) && Path::new(from).parent() != Path::new(to).parent() {
        // A broken one can be moved too.
        let named = files_named_in(from, &std::fs::read(file(from))?).unwrap_or_default();
        let is_there = |other: &&String| file(&clean(&beside(from, other))).exists();
        if let Some(other) = named.iter().find(is_there) {
            return Err(format!(
                "it needs '{other}', which would stay behind: move them together in a file manager"
            )
            .into());
        }
    }
    std::fs::rename(file(from), file(to))?;
    let import = file(&ImportFile::path(from));
    if import.exists() {
        // Together or not at all: the model without it is another one.
        std::fs::rename(&import, file(&ImportFile::path(to)))
            .inspect_err(|_| drop(std::fs::rename(file(to), file(from))))?;
    }
    Ok(())
}

/// Deletes an asset and its `.import` file.
pub fn delete_asset(files: &AssetFiles, asset: &str) -> io::Result<()> {
    let folder = files.folder().ok_or(io::ErrorKind::ReadOnlyFilesystem)?;
    std::fs::remove_file(folder.join(asset))?;
    match std::fs::remove_file(folder.join(ImportFile::path(asset))) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// A source that was put into the content folder.
#[derive(Debug)]
pub struct Added {
    /// Its path there.
    pub source: String,
    pub contents: Contents,
    pub bones: usize,
    /// How many `.material` files were written.
    pub materials: usize,
}

/// Copies a source into a folder of the content, with the files that it names, and
/// writes its materials and its `.import` file. A file that is there already stays
/// as it is: a source whose name is taken gets another, `Duck (1).glb`.
pub fn add(
    files: &AssetFiles,
    from: &Path,
    to: &str,
    settings: &MeshImportSettings,
) -> Result<Added, Box<dyn Error>> {
    let folder = files.folder().ok_or("a pak cannot be written to")?;
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    if !is_source(&name) {
        return Err("is not an FBX, glTF or OBJ file".into());
    }
    let bytes = std::fs::read(from)?;
    // Read whole first, so that one that is broken leaves nothing behind.
    let model = load_model(from)?;
    let mut settings = settings_for(&name, settings);
    settings.animation_only &= !model.animations.is_empty();

    let mut copies: BTreeMap<PathBuf, Vec<u8>> = BTreeMap::new();
    for other in files_named_in(&name, &bytes)? {
        let other = clean(&other);
        if other.starts_with("..") {
            return Err(format!("names '{other}', which is not in its folder or below").into());
        }
        let file = from.with_file_name(&other);
        // The reader did without it, so it is one that may be missing.
        let Ok(bytes) = std::fs::read(&file) else {
            continue;
        };
        let copy = folder.join(clean(&format!("{to}/{other}")));
        if std::fs::read(&copy).is_ok_and(|there| there != bytes) {
            return Err(format!("needs '{other}', and another file of that name is there").into());
        }
        copies.insert(copy, bytes);
    }

    let source = free_source(&folder, to, &name, &bytes);
    copies.insert(folder.join(&source), bytes);
    for (copy, bytes) in &copies {
        if !copy.exists() {
            if let Some(parent) = copy.parent() {
                std::fs::create_dir_all(parent)?;
            }
            // Not over one that another editor puts there now.
            let written = File::create_new(copy).and_then(|mut file| file.write_all(bytes));
            written.map_err(|e| format!("{}: {e}", copy.display()))?;
        }
    }

    let with_materials = settings.import_materials && !settings.animation_only;
    let (materials, written) = match with_materials {
        true => export_materials(&folder, &source, &model)?,
        false => Default::default(),
    };
    let clips = name_clips(&[], &model.animations, stem(&source))?;
    ImportFile::edit(files, &source, |import| {
        import.settings = settings;
        import.materials = materials;
        import.clips = clips;
    })?;
    Ok(Added {
        contents: contents(files, &source)?,
        source,
        bones: model.bones.len(),
        materials: written,
    })
}

/// The path for a new source. The same file without an `.import` beside it is
/// one that somebody copied there, and is taken as it is.
fn free_source(folder: &Path, to: &str, name: &str, bytes: &[u8]) -> String {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut source = clean(&format!("{to}/{name}"));
    let mut next = 1;
    loop {
        let other = std::fs::read(folder.join(&source)).is_ok_and(|there| there != bytes);
        if !other && !folder.join(ImportFile::path(&source)).exists() {
            return source;
        }
        source = clean(&format!("{to}/{stem} ({next}).{extension}"));
        next += 1;
    }
}

#[cfg(test)]
mod tests;
