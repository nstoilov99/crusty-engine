//! `cargo xtask big-world`: writes the world into a folder and cooks it.

use big_world::project::{files, sculpted_path, Change, SCENE};
use cook::{collision, Package};
use glam::IVec2;
use rust_engine::engine::assets::asset_source::{self, AssetFiles};
use rust_engine::engine::utils::save_together::Saving;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "usage: cargo xtask big-world [--cells <along each side>] [--no-pak] \
[--raise <x>,<y>] [--rough] [--painted] [--village] [--force]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse(&args).and_then(|options| make(&options)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Debug, PartialEq)]
struct Options {
    folder: PathBuf,
    cells: i32,
    /// Without it the game runs from the files.
    pak: bool,
    /// `--raise` gives a place on the grid of the heights: to see what a change to one costs.
    change: Change,
    /// Also over ground that somebody has sculpted.
    force: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut args = args.iter();
    let mut options = Options {
        folder: args.next().ok_or(USAGE)?.into(),
        cells: 0,
        pak: true,
        change: Change::default(),
        force: false,
    };
    let mut cells = None;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(USAGE);
        let number = |text: &str| text.parse::<i32>().map_err(|e| format!("{text}: {e}"));
        match arg.as_str() {
            "--cells" => cells = Some(number(value()?)?),
            "--no-pak" => options.pak = false,
            "--raise" => {
                let (x, y) = value()?.split_once(',').ok_or(USAGE)?;
                options.change.raised = Some(IVec2::new(number(x)?, number(y)?));
            }
            "--rough" => options.change.rough = true,
            "--painted" => options.change.painted = true,
            "--village" => options.change.village = true,
            "--force" => options.force = true,
            _ => return Err(USAGE.into()),
        }
    }
    options.cells = cells.unwrap_or(match options.change.village {
        true => big_world::village::LEAST_CELLS,
        false => big_world::height::CELLS,
    });
    Ok(options)
}

fn at<E: std::fmt::Display>(path: &Path) -> impl FnOnce(E) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

fn make(options: &Options) -> Result<(), String> {
    let start = Instant::now();
    let change = options.change;
    let mut folder = options.cells.to_string();
    for (is_so, name) in [
        (change.rough, "-rough"),
        (change.painted, "-painted"),
        (change.village, "-village"),
    ] {
        folder += if is_so { name } else { "" };
    }
    let folder = options.folder.join(folder);
    let files = files(options.cells, change)?;
    let content = folder.join("content");
    std::fs::create_dir_all(&content).map_err(at(&content))?;
    let saving = Saving::start(&content).map_err(|e| e.to_string())?;
    let sculpted = folder.join(sculpted_path());
    let is_sculpted = sculpted.exists();
    if is_sculpted && !options.force {
        return Err(format!(
            "somebody has sculpted this ground ({} is there): --force writes over it",
            sculpted.display()
        ));
    }
    let (mut count, mut new) = (0, 0);
    for (path, bytes) in files {
        let file = folder.join(path);
        count += 1;
        if std::fs::read(&file).is_ok_and(|old| old == bytes) {
            continue;
        }
        new += 1;
        let parent = file.parent().unwrap_or(&folder);
        std::fs::create_dir_all(parent).map_err(at(parent))?;
        std::fs::write(&file, bytes).map_err(at(&file))?;
    }
    let seconds = || start.elapsed().as_secs_f32();
    println!("{:.1} s: {count} files, {new} of them new", seconds());
    // Last: ground that is half written still counts as sculpted.
    if is_sculpted {
        std::fs::remove_file(&sculpted).map_err(at(&sculpted))?;
    }
    drop(saving);

    asset_source::init_filesystem(folder.join("content"));
    if options.pak {
        let output = folder.join("game");
        let package = Package {
            output: output.clone(),
            scene: SCENE.into(),
            more_scenes: Vec::new(),
            server: None,
        };
        let content = cook::content(&package, &|line| println!("{line}"))?;
        content.check_current(&package)?;
        std::fs::create_dir_all(&output).map_err(at(&output))?;
        // One that is cut short is not taken for a pak.
        let (pak, unfinished) = (output.join("game.pak"), output.join("unfinished.pak"));
        std::fs::write(&unfinished, &content.pak).map_err(at(&unfinished))?;
        std::fs::rename(&unfinished, &pak).map_err(at(&pak))?;
        let mb = content.pak.len() as f64 / (1024.0 * 1024.0);
        println!("{:.1} s: {} ({mb:.1} MB)", seconds(), pak.display());
        println!("The game shows it when it is started in that folder.");
    } else {
        let cooked = collision::cook(&AssetFiles::game(), SCENE, &|_| {})?;
        if let Some(missing) = cooked.missing.first() {
            return Err(format!("the collision has a hole: {missing}"));
        }
        let cells = cooked.manifest.chunks.len();
        let new = cooked.written.iter().filter(|name| name.ends_with(".ccol"));
        let new = new.count();
        println!(
            "{:.1} s: collision of {cells} cells, {new} of them new",
            seconds()
        );
        println!(
            "A game with the feature asset-disk shows it with --scene {SCENE}, started in {}. \
             A pak from before stays as it was.",
            folder.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        let parse = |args: &str| parse(&args.split(' ').map(String::from).collect::<Vec<_>>());
        let all = Options {
            folder: "out".into(),
            cells: 128,
            pak: true,
            change: Change::default(),
            force: false,
        };
        assert_eq!(parse("out"), Ok(all));
        let some =
            parse("out --raise -3,40 --rough --painted --no-pak --cells 32 --force").expect("good");
        assert_eq!((some.cells, some.pak, some.force), (32, false, true));
        let change = Change {
            raised: Some(IVec2::new(-3, 40)),
            rough: true,
            painted: true,
            village: false,
        };
        assert_eq!(some.change, change);
        for (args, cells) in [("out --village", 16), ("out --cells 32 --village", 32)] {
            let village = parse(args).expect("good");
            assert_eq!((village.cells, village.change.village), (cells, true));
        }
        for wrong in ["out --cells", "out --cells x", "out --raise 3", "out more"] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }
}
