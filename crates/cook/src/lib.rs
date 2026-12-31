//! Makes what the game reads of what people edit, for now the [`collision`] of a scene. Its
//! results are in `.cache/cook`; that of the servers' world is written to the content
//! folder too, when somebody asks for a cook. The editor, and the game when it runs from
//! the project, call it for the scene that they open.
//!
//! It also makes a packaged game: the client without the editor, and one `game.pak` with
//! what it reads. `cargo xtask package` runs this as a program, and Build Game in the
//! editor calls it. That writes to the output folder and the cache alone, so nothing that
//! Git tracks changes.

mod binary;
pub mod collision;
mod content;
pub mod tables;
mod used;

use collision::Cooked;
pub use content::{content, Content};

use game_shared::net::protocol::{ModuleAddr, NetConfig};
use rust_engine::engine::assets::asset_source::{self, content_key, AssetFiles};
use rust_engine::engine::assets::import;
use rust_engine::engine::assets::pak::{self, Source};
use rust_engine::engine::physics::PhysicsSettings;
use rust_engine::engine::plugins::{
    export_features, EnginePlugin, GraphScriptingPlugin, ProjectPlugins, RapierPhysicsPlugin,
};
use rust_engine::engine::utils::stoppable::Stop;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Gets each line of what is going on.
pub type Log<'a> = &'a (dyn Fn(String) + Sync);

/// How the game is compiled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// As `cargo run` does. For `cargo xtask verify --packaged`, which has it built already.
    Dev,
    Release,
    /// Release, as small as it gets.
    Shipping,
}

impl Profile {
    /// The name cargo has for it.
    fn name(self) -> &'static str {
        match self {
            Profile::Dev => "dev",
            Profile::Release => "release",
            Profile::Shipping => "shipping",
        }
    }
}

/// What goes into a package besides the program.
pub struct Package {
    /// The folder to write to. What is in it and has other names stays.
    pub output: PathBuf,
    /// The scene the game starts with, below the content folder.
    pub scene: String,
    /// Others that it has too, with all that they name.
    pub more_scenes: Vec<String>,
    /// The server that the game joins by itself.
    pub server: Option<ModuleAddr>,
}

/// The features that the game of this project is built with: Build Game's, from
/// the plugins of its `project.ron`.
pub fn features(project: &Path) -> Result<Vec<String>, String> {
    let file = project.join(asset_source::PROJECT_FILE);
    let text = std::fs::read_to_string(&file).map_err(at(&file))?;
    let project: ProjectPlugins = ron::from_str(&text).map_err(at(&file))?;
    // Those of the engine that are in the editor as it is built by default.
    // `game_client` has a test that this comes to the same as its own set.
    let plugins = [
        RapierPhysicsPlugin.manifest(),
        GraphScriptingPlugin::new(AssetFiles::game()).manifest(),
    ];
    Ok(export_features(&plugins, &project.plugins))
}

/// Compiles the game with these features and no others. Returns the program. `stop` ends
/// cargo and its compilers.
pub fn build(
    profile: Profile,
    features: &[String],
    log: Log,
    stop: &Stop,
) -> Result<PathBuf, String> {
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.args(["build", "-p", "game_client", "--bin", "game"]);
    cargo.args(["--profile", profile.name(), "--no-default-features"]);
    cargo.args(["--features", &features.join(",")]);
    // cargo says on stdout where the program is, and all else on stderr.
    cargo.arg("--message-format=json-render-diagnostics");
    if std::env::var_os("CMAKE_POLICY_VERSION_MINIMUM").is_none() {
        // CMake 4 refuses shaderc-sys' bundled sources without it (see ci.yml).
        cargo.env("CMAKE_POLICY_VERSION_MINIMUM", "3.5");
    }
    log(format!("Building the game with {}", features.join(", ")));
    let child = stop.spawn(cargo.stdout(Stdio::piped()).stderr(Stdio::piped()));
    let mut child = child.map_err(|e| format!("cargo did not start: {e}"))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let game = std::thread::scope(|threads| {
        threads.spawn(|| {
            lines(stderr?).for_each(log);
            Some(())
        });
        let messages = lines(stdout?).filter_map(|line| serde_json::from_str(&line).ok());
        messages
            .filter(|m: &serde_json::Value| m["target"]["name"] == "game")
            .filter_map(|m| Some(PathBuf::from(m["executable"].as_str()?)))
            .last()
    });
    let status = stop.wait(&mut child).map_err(|e| format!("cargo: {e}"))?;
    if !status.success() {
        return Err(format!("building the game failed ({status})"));
    }
    game.ok_or_else(|| "cargo built no `game`".into())
}

/// What would keep [`pack`] from making this package, to know before the game is
/// built.
pub fn check(package: &Package, log: Log) -> Result<(), String> {
    content(package, log).map(drop)
}

fn replace_sources(files: &mut BTreeMap<String, Source>) -> Result<(), String> {
    let content = asset_source::content_root_path().ok_or("the content is in a pak")?;
    import::replace_sources(&content, files).map_err(|e| e.to_string())
}

/// The files of the content folder and the `project.ron` of the game, if this
/// package can be made of them.
fn files_of(package: &Package) -> Result<BTreeMap<String, Source>, String> {
    let content = asset_source::content_root_path().ok_or("the content is in a pak")?;
    let output = &package.output;
    let mut files = pak::files_for(&content, output).map_err(at(output))?;
    refuse_others(output, &[PROGRAM.into(), PAK.into(), CONFIG.into()])?;
    if let Some(server) = &package.server {
        server.check()?;
    }
    for scene in std::iter::once(&package.scene).chain(&package.more_scenes) {
        // As it is spelled there, for the game compares scenes by their paths.
        if !is_scene(scene) || !files.contains_key(scene) {
            return Err(format!(
                "no scene is called '{scene}'; one is called by its path in the content folder, like scenes/main.scene"
            ));
        }
    }
    let project = asset_source::PROJECT_FILE;
    if files.keys().any(|path| path.eq_ignore_ascii_case(project)) {
        return Err(format!(
            "content/{project}: the pak has another of this name"
        ));
    }
    files.insert(project.into(), Source::Bytes(project_for_game()?));
    Ok(files)
}

/// The `project.ron` of the pak: what the game reads of the project's own. The
/// rest, like the server's address, is not the player's to see.
fn project_for_game() -> Result<Vec<u8>, String> {
    let physics: PhysicsSettings = asset_source::read_project()?;
    content_format::to_binary(&physics)
}

/// The scenes in this content folder, in order.
pub fn scenes_of(content: &Path) -> Result<Vec<String>, String> {
    files_in(content, "scenes/", is_scene)
}

/// The paths in the folder `content` that begin with `folder`, which is empty or ends with a
/// slash, and that are `wanted`. In order.
fn files_in(
    content: &Path,
    folder: &str,
    wanted: impl Fn(&str) -> bool,
) -> Result<Vec<String>, String> {
    let mut paths = Vec::new();
    let mut folders = vec![folder.to_string()];
    while let Some(folder) = folders.pop() {
        let dir = content.join(&folder);
        for entry in std::fs::read_dir(&dir).map_err(at(&dir))? {
            let entry = entry.map_err(at(&dir))?;
            let path = format!("{folder}{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                folders.push(path + "/");
            } else if wanted(&path) {
                paths.push(path);
            }
        }
    }
    paths.sort();
    Ok(paths)
}

fn is_scene(path: &str) -> bool {
    path.starts_with("scenes/") && path.ends_with(".scene")
}

/// An error if one of these files is in the folder and no package is.
fn refuse_others(output: &Path, names: &[OsString]) -> Result<(), String> {
    if pak::is_pak(&output.join(PAK)) {
        return Ok(());
    }
    let mut files = names.iter().map(|name| output.join(name));
    match files.find(|file| file.symlink_metadata().is_ok()) {
        Some(file) => Err(format!(
            "{} is not of a package, and would be replaced: choose another folder",
            file.display()
        )),
        None => Ok(()),
    }
}

/// Puts the program and its files into the output folder. Reads the content of
/// the asset source, which has to be a folder. Returns the size of the program. If it is
/// stopped, the output folder stays as it was.
pub fn pack(package: &Package, game: &Path, log: Log, stop: &Stop) -> Result<u64, String> {
    let go_on = || match stop.is_stopped() {
        true => Err("stopped".to_string()),
        false => Ok(()),
    };
    let content = content(package, log)?;
    log(format!(
        "{} files of the project are in the pak, {} are not. `cargo xtask cook --explain` lists them.",
        content.why.len(),
        content.left_out.len()
    ));

    go_on()?;
    let output = &package.output;
    std::fs::create_dir_all(output).map_err(at(output))?;
    let canonical = |dir: &Path| dir.canonicalize().map_err(at(dir));
    if canonical(output)? == canonical(folder_of(game))? {
        return Err(format!("{}: cargo builds there", output.display()));
    }
    // Whole in a folder of its own before the first file of an older package is
    // replaced. An error if it is there, for it is removed with all it holds.
    let unfinished = output.join("unfinished-package");
    std::fs::create_dir(&unfinished).map_err(|e| {
        let left = "left by a package that did not finish, or whose game was running";
        format!(
            "{}: {e} ({left}: look, and remove it)",
            unfinished.display()
        )
    })?;
    let made = fill(&unfinished, package, game, &content.pak).and_then(|made| {
        content.check_current(package)?;
        refuse_others(output, &made)?;
        go_on()?;
        Ok(made)
    });
    let published = made.and_then(|made| {
        let undone = publish(&unfinished, output, &made);
        undone.map(|()| made)
    });
    // What could not be put back is in it.
    let lost = unfinished.join(OLD).read_dir();
    if published.is_ok() || !lost.is_ok_and(|mut files| files.next().is_some()) {
        if let Err(e) = std::fs::remove_dir_all(&unfinished) {
            log(format!("{} is left: {e}", unfinished.display()));
        }
    }
    let mut sizes = Vec::new();
    for name in published? {
        let file = output.join(name);
        let size = std::fs::metadata(&file).map_err(at(&file))?.len();
        let mb = size as f64 / (1024.0 * 1024.0);
        log(format!("{} ({mb:.1} MB)", file.display()));
        sizes.push(size);
    }
    Ok(sizes[0])
}

const PROGRAM: &str = if cfg!(windows) { "game.exe" } else { "game" };
const PAK: &str = "game.pak";
const CONFIG: &str = "net_config.ron";
/// Where the files of the older package are while the new ones take their place.
const OLD: &str = "old";

/// Moves the files that are made to the output folder. If one cannot be, the
/// older package is there again as it was.
fn publish(unfinished: &Path, output: &Path, made: &[OsString]) -> Result<(), String> {
    let old = unfinished.join(OLD);
    std::fs::create_dir(&old).map_err(at(&old))?;
    // Also the config of a package that joined a server, when this one does not.
    let config = OsString::from(CONFIG);
    let config = Some(&config).filter(|config| !made.contains(config));
    let replaced = made.iter().chain(config);
    let replaced = replaced.filter(|name| output.join(name).symlink_metadata().is_ok());
    let mut moves: Vec<_> = replaced
        .map(|name| (output.join(name), old.join(name)))
        .collect();
    moves.extend(
        made.iter()
            .map(|name| (unfinished.join(name), output.join(name))),
    );
    for (done, (from, to)) in moves.iter().enumerate() {
        if let Err(e) = std::fs::rename(from, to) {
            let mut why = format!("{} to {}: {e}", from.display(), to.display());
            for (from, to) in moves[..done].iter().rev() {
                if let Err(e) = std::fs::rename(to, from) {
                    why += &format!("; {} stays: {e}", to.display());
                }
            }
            return Err(why);
        }
    }
    Ok(())
}

/// Makes all files of the package in this folder. Returns their names, the
/// program first.
fn fill(
    folder: &Path,
    package: &Package,
    game: &Path,
    pak: &[u8],
) -> Result<Vec<OsString>, String> {
    let mut made = Vec::new();
    for file in std::iter::once(game.to_path_buf()).chain(libraries(game)?) {
        let name = file.file_name().unwrap_or_default();
        std::fs::copy(&file, folder.join(name)).map_err(at(&file))?;
        made.push(name.to_owned());
    }
    let file = folder.join(PAK);
    std::fs::write(&file, pak).map_err(at(&file))?;
    made.push(PAK.into());
    if let Some(ModuleAddr { host, module }) = package.server.clone() {
        let config = NetConfig {
            host,
            module,
            auto_connect: true,
        };
        let text = ron::ser::to_string_pretty(&config, Default::default());
        let text = text.map_err(|e| e.to_string())?;
        let config = folder.join(CONFIG);
        std::fs::write(&config, text).map_err(at(&config))?;
        made.push(CONFIG.into());
    }
    Ok(made)
}

/// The libraries that cargo put beside the program, which it needs on Windows.
fn libraries(game: &Path) -> Result<Vec<PathBuf>, String> {
    let folder = folder_of(game);
    let mut found = Vec::new();
    for file in std::fs::read_dir(folder).map_err(at(folder))? {
        let path = file.map_err(at(folder))?.path();
        let is_library = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"));
        if is_library && path.is_file() {
            found.push(path);
        }
    }
    Ok(found)
}

fn folder_of(game: &Path) -> &Path {
    game.parent().unwrap_or(Path::new("."))
}

/// Puts the collision of every scene into the pak. That in the content folder, which the
/// servers' world has, stays as it is. Returns the scenes with what was cooked.
fn cook_collision(
    files: &mut BTreeMap<String, Source>,
    log: Log,
) -> Result<Vec<(String, Cooked)>, String> {
    let scenes = files.keys().filter(|path| is_scene(path));
    let scenes: Vec<String> = scenes.cloned().collect();
    let packed: BTreeSet<String> = files.keys().map(|path| content_key(path)).collect();
    let mut made = Vec::new();
    let mut dirs = BTreeMap::new();
    for scene in scenes {
        let game = AssetFiles::game();
        let cooked = collision::cook(&game, &scene, &|_| {})?;
        if let Some(other) = dirs.insert(cooked.dir.to_lowercase(), scene.clone()) {
            return Err(format!(
                "'{other}' and '{scene}' have the same name but for its case"
            ));
        }
        if !cooked.missing.is_empty() {
            let missing = cooked.missing.join(", ");
            return Err(format!("the collision of '{scene}' has holes: {missing}"));
        }
        // The game would have its collision and not the file.
        let is_new =
            |path: &&str| !packed.contains(&content_key(path)) && asset_source::exists(path);
        if let Some(new) = cooked.inputs().find(is_new) {
            return Err(format!("{new} is new since the package was begun"));
        }
        if cooked.ran {
            log(format!("Cooked the collision of {scene}"));
        }
        for warning in &cooked.warnings {
            log(format!("  {scene}: {warning}"));
        }
        if cooked.differs_in_content(&game) {
            log(format!(
                "  It is not that of content/{}, so a server that has that one does not go with this game. To give it this one, run `cargo xtask cook` first.",
                cooked.dir
            ));
        }
        for (name, bytes) in cooked.files() {
            let path = format!("{}/{name}", cooked.dir);
            files.insert(path, Source::Bytes(bytes.clone()));
        }
        made.push((scene, cooked));
    }
    Ok(made)
}

/// The lines of a child's output. One that is not UTF-8 does not end them.
fn lines(from: impl Read) -> impl Iterator<Item = String> {
    let lines = BufReader::new(from).split(b'\n').map_while(Result::ok);
    lines.map(|line| String::from_utf8_lossy(&line).trim_end().to_string())
}

/// Puts the file's path in front of an error: `.map_err(at(path))`.
fn at<E: std::fmt::Display>(path: &Path) -> impl FnOnce(E) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_engine::engine::assets::pak::PakReader;

    /// One test for all of it, because a process has one content folder.
    #[test]
    fn a_package_is_whole_or_the_old_one_stays() {
        let dir = std::env::temp_dir().join(format!("crusty_cook_{}", std::process::id()));
        std::fs::create_dir(&dir).expect("a folder of its own");
        let write = |path: &str, text: &str| {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().expect("a folder")).expect("created");
            std::fs::write(file, text).expect(path);
        };
        let scene = r#"(version: "1.0", name: "a", entities: [])"#;
        write("content/scenes/deep/a.scene", scene);
        write("content/collision/deep/a/1_1.ccol", "of another day");
        write("content/input/default.input", "(actions: {}, contexts: [])");
        write("build/game", "the program");
        write("build/part.DLL", "a library");
        write("build/other.txt", "");
        write("content/maps/a.scene", scene);
        write("mine/net_config.ron", "written by hand");
        let project = r#"(name: "secret", gravity_z: -1.62, plugins: [(id: "p", enabled: true)],
            always_packed: ["scenes/greybox.scene"])"#;
        write("project.ron", project);
        asset_source::init_filesystem(dir.join("content"));
        let package = |scene: &str, output: &str, server: Option<(&str, &str)>| Package {
            output: dir.join(output),
            scene: scene.into(),
            more_scenes: Vec::new(),
            server: server.map(|(host, module)| ModuleAddr {
                host: host.into(),
                module: module.into(),
            }),
        };
        let pack = |package: Package| {
            super::pack(&package, &dir.join("build/game"), &|_| {}, &Stop::never())
        };
        let made = |file: &str| std::fs::read_to_string(dir.join("export").join(file));

        let local = Some(("http://127.0.0.1:3100", "test"));
        let refused = pack(package("scenes/deep/a.scene", "export", local));
        assert!(refused.is_err(), "it has not the world of the servers");
        write("content/scenes/greybox.scene", scene);
        let size = pack(package("scenes/deep/a.scene", "export", local)).expect("packed");
        assert_eq!(size, "the program".len() as u64);
        assert_eq!(made("part.DLL").expect("copied"), "a library");
        let config = made("net_config.ron").expect("there");
        let config: NetConfig = ron::from_str(&config).expect("read as the client does");
        assert_eq!(
            (config.module.as_str(), config.auto_connect),
            ("test", true)
        );
        assert!(made("other.txt").is_err());
        let pak = || PakReader::open(&dir.join("export/game.pak")).expect("a pak");
        let entry = |path: &str| pak().read(path).expect(path);
        let has = |file: &[u8], text: &str| file.windows(text.len()).any(|w| w == text.as_bytes());
        assert_eq!(pak().start_scene(), Some("scenes/deep/a.scene"));
        let project = entry("project.ron");
        let physics =
            content_format::read::<PhysicsSettings>(&project).expect("read as the game does");
        assert_eq!(physics.gravity_z, -1.62);
        assert!(has(&project, "gravity_z") && !has(&project, "secret"));
        // The plugins were decided by what the game was built with.
        assert!(!has(&project, "plugins"));
        let manifest = entry("collision/deep/a/manifest.ron");
        assert!(content_format::is_binary(&manifest) && has(&manifest, "deep/a"));
        assert!(!pak().contains("collision/deep/a/1_1.ccol"));

        for (scene, output, server) in [
            ("scenes/b.scene", "export", None),
            ("./scenes/deep/a.scene", "export", None),
            ("scenes", "export", None),
            ("maps/a.scene", "export", None),
            ("scenes/deep/a.scene", "", None),
            ("scenes/deep/a.scene", "build", None),
            ("scenes/deep/a.scene", "mine", None),
            ("scenes/deep/a.scene", "content/export", None),
            ("scenes/deep/a.scene", "export", Some(("nowhere", "test"))),
            (
                "scenes/deep/a.scene",
                "export",
                Some(("http://:3100", "test")),
            ),
        ] {
            let refused = pack(package(scene, output, server));
            assert!(refused.is_err(), "{scene} {output}");
        }
        // Two scenes may have the same name, but not with another mesh that is missing.
        write("content/scenes/a.scene", scene);
        let mesh =
            r#"(type: "MeshRenderer", mesh_path: "models/gone.mesh"), (type: "StaticCollision")"#;
        let holes = scene.replace("[]", &format!(r#"[(name: "b", components: [{mesh}])]"#));
        write("content/scenes/b.scene", &holes);
        let mut both = package("scenes/deep/a.scene", "export", None);
        both.more_scenes = vec!["scenes/a.scene".into(), "scenes/b.scene".into()];
        let refused = pack(both).expect_err("a hole");
        assert!(refused.contains("scenes/b.scene"), "{refused}");
        assert!(refused.contains("models/gone.mesh"), "{refused}");
        assert_eq!(pak().start_scene(), Some("scenes/deep/a.scene"));
        assert!(made("net_config.ron").is_ok(), "the old package stays");
        let mine = std::fs::read_to_string(dir.join("mine/net_config.ron"));
        assert_eq!(mine.expect("there"), "written by hand");

        // One that cannot be put in place, after others that were.
        let names = ["game", "game.pak", "net_config.ron"];
        let before = names.map(|name| std::fs::read(dir.join("export").join(name)).ok());
        write("half/game", "a new program");
        let half = ["game".into(), "game.pak".into()];
        assert!(publish(&dir.join("half"), &dir.join("export"), &half).is_err());
        let after = names.map(|name| std::fs::read(dir.join("export").join(name)).ok());
        assert_eq!(before, after);

        let stop = Stop::default();
        stop.stop();
        let again = package("scenes/deep/a.scene", "export", None);
        assert!(super::pack(&again, &dir.join("build/game"), &|_| {}, &stop).is_err());
        let after = names.map(|name| std::fs::read(dir.join("export").join(name)).ok());
        assert_eq!(before, after, "a stop leaves the old package");

        // The scene with the hole is not in this one.
        pack(package("scenes/deep/a.scene", "export", None)).expect("packed again");
        assert!(made("net_config.ron").is_err(), "it joins no server now");
        assert!(!dir.join("export/unfinished-package").exists());
        std::fs::remove_dir_all(&dir).expect("removed");
    }
}
