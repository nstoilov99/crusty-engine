//! The commands of `cargo xtask` that need the engine and no window, such as `package`,
//! `cook` and `import-anim`. Started in the project's folder.

use cook::{collision, Package, Profile};
use game_shared::net::protocol::ModuleAddr;
use rust_engine::engine::assets::asset_source::{self, AssetFiles};
use rust_engine::engine::assets::{import, MeshImportSettings};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask package <scene> [--output <folder>] \
[--profile <dev | release | shipping>] [--connect <address> <module>]";
const USAGE_COOK: &str = "usage: cargo xtask cook [scene…]";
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
        _ => Err(format!("{USAGE}\n{USAGE_COOK}\n{USAGE_ANIM}")),
    }
}

/// Cooks the collision of these scenes, or of all.
fn cook_scenes(scenes: &[String]) -> Result<(), String> {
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
        let state = match cooked.ran {
            true => "cooked",
            false => "nothing changed",
        };
        let cells = cooked.manifest.chunks.len();
        println!("{scene}: {cells} cells, {:016x}, {state}", cooked.hash());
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
    cook::check(&package)?;
    let log = |line| println!("{line}");
    let game = cook::build(profile, &cook::features(Path::new("."))?, &log)?;
    cook::pack(&package, &game, &log)?;
    Ok(())
}

fn parse(args: &[String]) -> Result<(Package, Profile), String> {
    let mut package = Package {
        output: "build/export".into(),
        scene: String::new(),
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
            scene if package.scene.is_empty() && !scene.starts_with('-') => package.scene = arg,
            _ => return Err(format!("unexpected {arg}\n{USAGE}")),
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
            "a b",
            "a --connect x",
            "a --connect x --profile dev",
            "a --profile fast",
            "a --x",
        ] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }
}
