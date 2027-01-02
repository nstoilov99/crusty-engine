//! The commands of `cargo xtask` that need the engine and no window, such as `package`,
//! `cook` and `import-anim`. Started in the project's folder.

use cook::{collision, Package, Profile};
use game_shared::net::protocol::ModuleAddr;
use game_shared::table::types;
use rust_engine::engine::assets::asset_source::{self, AssetFiles};
use rust_engine::engine::assets::{import, MeshImportSettings};
use rust_engine::engine::utils::stoppable::Stop;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask package <scene>… [--output <folder>] \
[--profile <dev | release | shipping>] [--connect <address> <module>]";
const USAGE_COOK: &str = "usage: cargo xtask cook [--explain] [scene…]";
const USAGE_TABLES: &str = "usage: cargo xtask check-tables [--write]";
const USAGE_ANIM: &str =
    "usage: cargo xtask import-anim <source> <folder in content> [--scale <scale of its mesh>]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    asset_source::init_filesystem("content".into());
    match args.split_first().map(|(a, rest)| (a.as_str(), rest)) {
        Some(("package", args)) => package(args),
        Some(("cook", args)) => cook_scenes(args),
        Some(("import-anim", args)) => import_anim(args),
        Some(("check-tables", args)) => check_tables(args),
        _ => Err(format!(
            "{USAGE}\n{USAGE_COOK}\n{USAGE_TABLES}\n{USAGE_ANIM}"
        )),
    }
}

fn check_tables(args: &[String]) -> Result<(), String> {
    let write = match args {
        [] => false,
        [arg] if arg == "--write" => true,
        _ => return Err(USAGE_TABLES.into()),
    };
    let log = |line| println!("{line}");
    match cook::tables::check(Path::new("content"), types(), write, &log)? {
        true => Ok(()),
        false => Err("the game cannot take the tables as they are".into()),
    }
}

/// Of the new files of a scene, how many are printed. A stroke of the brush makes fewer.
const MOST_NAMES: usize = 100;

/// Cooks the collision of these scenes, or of all.
fn cook_scenes(scenes: &[String]) -> Result<(), String> {
    if let Some(("--explain", scenes)) = scenes.split_first().map(|(a, rest)| (a.as_str(), rest)) {
        return explain(scenes);
    }
    if scenes.iter().any(|scene| scene.starts_with('-')) {
        return Err(USAGE_COOK.into());
    }
    let game = AssetFiles::game();
    let all = match scenes {
        [] => cook::scenes_of(Path::new("content"))?,
        _ => Vec::new(),
    };
    let mut holes = 0;
    for scene in scenes.iter().chain(&all) {
        let cooked = collision::cook(&game, scene, &|_| {})?;
        let new = cooked.written.iter().filter(|name| name.ends_with(".ccol"));
        let new: Vec<&str> = new.map(String::as_str).collect();
        let state = match cooked.ran {
            true => format!("cooked, {} new", new.len()),
            false => "nothing changed".to_string(),
        };
        let cells = cooked.manifest.chunks.len();
        println!("{scene}: {cells} cells, {:016x}, {state}", cooked.hash());
        for name in new.iter().take(MOST_NAMES) {
            println!("  new: {name}");
        }
        if let Some(more) = new.len().checked_sub(MOST_NAMES).filter(|it| *it > 0) {
            println!("  and {more} more");
        }
        for warning in &cooked.warnings {
            println!("  warning: {warning}");
        }
        for missing in &cooked.missing {
            println!("  missing: {missing}");
        }
        holes += cooked.missing.len();
        let written = cooked.write_to_content(&game);
        if written.map_err(|e| format!("content/{}: {e}", cooked.dir))? {
            println!("  written to content/{}", cooked.dir);
        }
    }
    match holes {
        0 => Ok(()),
        _ => Err(format!("the collision has {holes} hole(s)")),
    }
}

/// Cooks what a package of these scenes has, or of the scene that the project starts with,
/// and says why each file is in it.
fn explain(scenes: &[String]) -> Result<(), String> {
    #[derive(Default, serde::Deserialize)]
    #[serde(default)]
    struct Project {
        default_scene: String,
    }
    let (scene, more_scenes) = match scenes.split_first() {
        Some((first, others)) => (first.clone(), others.to_vec()),
        None => (
            asset_source::read_project::<Project>()?.default_scene,
            Vec::new(),
        ),
    };
    let package = Package {
        output: ".cache/cook".into(),
        scene,
        more_scenes,
        server: None,
    };
    let content = cook::content(&package, &|line| println!("{line}"))?;
    content.check_current(&package)?;
    for (path, why) in &content.why {
        println!("{path}: {why}");
    }
    println!("\nNot in the pak, for nothing names them:");
    for path in &content.left_out {
        println!("  {path}");
    }
    println!("\nWhat was made new: {}", content.ran.len());
    for rule in &content.ran {
        println!("  {rule}");
    }
    let mb = content.pak.len() as f64 / (1024.0 * 1024.0);
    println!("\nThe pak has {mb:.1} MB.");
    Ok(())
}

/// Copies a source into the content folder for its clips alone. The scale has to be
/// that of the mesh they are for, or the bones end up in the wrong places.
fn import_anim(args: &[String]) -> Result<(), String> {
    let (source, folder, scale) = match args {
        [source, folder] => (source, folder, "1"),
        [source, folder, option, scale] if option == "--scale" => (source, folder, scale.as_str()),
        _ => return Err(USAGE_ANIM.into()),
    };
    let settings = MeshImportSettings {
        scale: scale.parse().map_err(|e| format!("--scale {scale}: {e}"))?,
        animation_only: true,
        ..Default::default()
    };
    let added = import::add(&AssetFiles::game(), Path::new(source), folder, &settings);
    let added = added.map_err(|e| format!("'{source}': {e}"))?;
    if added.contents.clips.is_empty() {
        println!("It has no clips, so its mesh was imported.");
    }
    for clip in &added.contents.clips {
        println!("{}", import::clip_asset(&added.source, clip));
    }
    Ok(())
}

fn package(args: &[String]) -> Result<(), String> {
    let (package, profile) = parse(args)?;
    // Before the game is built, which takes minutes.
    let log = |line| println!("{line}");
    let never = Stop::never();
    cook::check(&package, &log)?;
    let game = cook::build(profile, &cook::features(Path::new("."))?, &log, &never)?;
    cook::pack(&package, &game, &log, &never)?;
    Ok(())
}

fn parse(args: &[String]) -> Result<(Package, Profile), String> {
    let mut package = Package {
        output: "build/export".into(),
        scene: String::new(),
        more_scenes: Vec::new(),
        server: None,
    };
    let mut profile = Profile::Release;
    let mut args = args.iter().cloned();
    while let Some(arg) = args.next() {
        let mut value = || {
            args.next()
                .filter(|value| !value.starts_with("--"))
                .ok_or_else(|| format!("{arg}: a value is missing"))
        };
        match arg.as_str() {
            "--output" => package.output = value()?.into(),
            "--connect" => {
                let (host, module) = (value()?, value()?);
                package.server = Some(ModuleAddr { host, module });
            }
            "--profile" => {
                profile = match value()?.as_str() {
                    "dev" => Profile::Dev,
                    "release" => Profile::Release,
                    "shipping" => Profile::Shipping,
                    other => return Err(format!("no profile is called {other}\n{USAGE}")),
                }
            }
            flag if flag.starts_with('-') => return Err(format!("unexpected {arg}\n{USAGE}")),
            _ if package.scene.is_empty() => package.scene = arg,
            _ => package.more_scenes.push(arg),
        }
    }
    match package.scene.is_empty() {
        true => Err(USAGE.into()),
        false => Ok((package, profile)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let parse = |args: &str| parse(&args.split(' ').map(String::from).collect::<Vec<_>>());
        let (package, profile) = parse("scenes/a.scene").expect("a scene is enough");
        assert_eq!(package.scene, "scenes/a.scene");
        assert_eq!((package.server, profile), (None, Profile::Release));
        assert_eq!(package.more_scenes, [""; 0]);
        let (package, _) = parse("a --output x b c").expect("more scenes");
        assert_eq!(
            (package.scene, package.more_scenes.join(" ")),
            ("a".into(), "b c".into())
        );
        let (package, profile) =
            parse("--connect http://h m --profile dev scenes/a.scene --output out").expect("all");
        let server = package.server.expect("a server");
        assert_eq!(
            (server.host.as_str(), server.module.as_str()),
            ("http://h", "m")
        );
        assert_eq!((package.output, profile), ("out".into(), Profile::Dev));
        for wrong in [
            "--output out",
            "a --connect x",
            "a --connect x --profile dev",
            "a --profile fast",
            "a --x",
        ] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }
}
