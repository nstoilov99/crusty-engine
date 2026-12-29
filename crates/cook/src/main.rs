//! What `cargo xtask package` runs, in the project's folder.

use cook::{Package, Profile};
use game_shared::net::protocol::ModuleAddr;
use rust_engine::engine::assets::asset_source;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask package <scene> [--output <folder>] \
[--profile <dev | release | shipping>] [--connect <address> <module>]";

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
    let Some(("package", args)) = args.split_first().map(|(a, rest)| (a.as_str(), rest)) else {
        return Err(USAGE.into());
    };
    let (package, profile) = parse(args)?;
    asset_source::init_filesystem("content".into());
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
