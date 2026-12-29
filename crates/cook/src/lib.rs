//! Makes a packaged game: the client without the editor, and one `game.pak` with
//! what it reads. `cargo xtask package` runs this as a program, and Build Game in
//! the editor calls it. It writes to the output folder and to no other, so that
//! nothing Git tracks changes.

use rust_engine::engine::assets::asset_source::{self, AssetFiles};
use rust_engine::engine::assets::pak::{self, Source, START_SCENE};
use rust_engine::engine::collision::{collision_dir_rel, output};
use rust_engine::engine::plugins::{
    export_features, EnginePlugin, GraphScriptingPlugin, PluginEntry, RapierPhysicsPlugin,
};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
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
    /// The server that the game joins by itself: its address, and the module.
    pub server: Option<(String, String)>,
}

/// The features that the game of this project is built with: Build Game's, from
/// the plugins of its `project.ron`.
pub fn features(project: &Path) -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    struct Project {
        #[serde(default)]
        plugins: Vec<PluginEntry>,
    }
    let file = project.join("project.ron");
    let text = std::fs::read_to_string(&file).map_err(at(&file))?;
    let project: Project = ron::from_str(&text).map_err(at(&file))?;
    // The engine's, which are all that have a feature. `game_client` has a test
    // that its own set comes to the same.
    let plugins = [
        RapierPhysicsPlugin.manifest(),
        GraphScriptingPlugin::new(AssetFiles::game()).manifest(),
    ];
    Ok(export_features(&plugins, &project.plugins))
}

/// Compiles the game with these features and no others. Returns the program.
pub fn build(profile: Profile, features: &[String], log: Log) -> Result<PathBuf, String> {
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
    let child = cargo.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let mut child = child.map_err(|e| format!("cargo did not start: {e}"))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let game = std::thread::scope(|threads| {
        threads.spawn(|| {
            let lines = BufReader::new(stderr?).lines();
            lines.map_while(Result::ok).for_each(log);
            Some(())
        });
        let lines = BufReader::new(stdout?).lines().map_while(Result::ok);
        let messages = lines.filter_map(|line| serde_json::from_str(&line).ok());
        messages
            .filter(|m: &serde_json::Value| m["target"]["name"] == "game")
            .filter_map(|m| Some(PathBuf::from(m["executable"].as_str()?)))
            .last()
    });
    let status = child.wait().map_err(|e| format!("cargo: {e}"))?;
    if !status.success() {
        return Err(format!("building the game failed ({status})"));
    }
    game.ok_or_else(|| "cargo built no `game`".into())
}

/// Puts the program and its files into the output folder. Reads the content of
/// the asset source, which has to be a folder. Returns the size of the program.
pub fn pack(package: &Package, game: &Path, log: Log) -> Result<u64, String> {
    let Package {
        output,
        scene,
        server,
    } = package;
    if !asset_source::exists(scene) {
        return Err(format!("'{scene}' is not in the content folder"));
    }
    let content = asset_source::content_root_path().ok_or("the content is in a pak")?;
    pak::refuse_inside(&content, output).map_err(at(output))?;
    std::fs::create_dir_all(output).map_err(at(output))?;

    let mut size = 0;
    for file in std::iter::once(game.to_path_buf()).chain(libraries(game)) {
        let to = output.join(file.file_name().unwrap_or_default());
        let copied = std::fs::copy(&file, &to).map_err(at(&to))?;
        if file == game {
            size = copied;
        }
        log(format!("{} ({})", to.display(), megabytes(copied)));
    }

    let mut files = pak::files_below(&content).map_err(at(&content))?;
    cook_collision(&mut files, log)?;
    files.insert(START_SCENE.into(), Source::Bytes(scene.clone().into()));
    let pak = output.join("game.pak");
    let packed = pak::write(&pak, &files).map_err(at(&pak))?;
    let (count, packed) = (files.len(), megabytes(packed));
    log(format!("{} ({count} files, {packed})", pak.display()));

    // Always, so that a package without a server does not keep an older one's.
    let config = output.join("net_config.ron");
    match server {
        Some((host, module)) => {
            let text = format!("(host: {host:?}, module: {module:?}, auto_connect: true)\n");
            std::fs::write(&config, text).map_err(at(&config))?;
            log(format!("{} ({host}, {module})", config.display()));
        }
        None if config.exists() => std::fs::remove_file(&config).map_err(at(&config))?,
        None => {}
    }
    Ok(size)
}

/// The libraries that cargo put beside the program, which it needs on Windows.
fn libraries(game: &Path) -> impl Iterator<Item = PathBuf> {
    let folder = game.parent().and_then(|dir| std::fs::read_dir(dir).ok());
    let files = folder.into_iter().flatten().flatten();
    files
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "dll"))
}

/// Cooks the collision of every scene whose cook is out of date, into the pak
/// alone: the one in the content folder stays as it is.
fn cook_collision(files: &mut BTreeMap<String, Source>, log: Log) -> Result<(), String> {
    let is_scene = |path: &String| {
        let name = path.strip_prefix("scenes/");
        name.is_some_and(|name| name.ends_with(".scene") && !name.contains('/'))
    };
    let scenes: Vec<String> = files
        .keys()
        .filter(|path| is_scene(path))
        .cloned()
        .collect();
    for scene in scenes {
        if output::cook_is_current(&scene) {
            continue;
        }
        let (cooked, warnings) = output::cook_scene_file(&scene, &|_| {})
            .and_then(output::CookedFile::into_files)
            .map_err(|e| format!("collision of '{scene}': {e}"))?;
        if let Some(dir) = collision_dir_rel(&scene) {
            let old = format!("{dir}/");
            files.retain(|path, _| !path.starts_with(&old));
        }
        log(format!("Cooked the collision of {scene}"));
        for warning in warnings {
            log(format!("  {warning}"));
        }
        let cooked = cooked.into_iter();
        files.extend(cooked.map(|(path, bytes)| (path, Source::Bytes(bytes))));
    }
    Ok(())
}

fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

/// Puts the file's path in front of an error: `.map_err(at(path))`.
fn at<E: std::fmt::Display>(path: &Path) -> impl FnOnce(E) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}
