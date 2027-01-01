//! `cargo xtask <command>`: the repository's automation, as one program for
//! Linux and Windows. Each command is a module.

mod bench;
mod big_world;
mod data;
mod fill_world;
mod fly;
mod game_server;
mod handoff_check;
mod handoffs;
mod host;
mod idc;
mod import;
mod package;
mod process;
mod project;
mod scenario;
mod server_gate;
mod shaders;
mod smoke;
mod spacetime;
mod verify;
mod world;
mod zones;

use std::fmt::Display;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask verify [--bless | --packaged] [--server] [scenario…]\n       cargo xtask package <scene>… [--output <folder>] [--profile <dev | release | shipping>] [--connect <address> <module>]\n       cargo xtask cook [--explain] [scene…]\n       cargo xtask check-tables [--write]\n       cargo xtask shaders [--check]\n       cargo xtask import-anim <source> <folder in content> [--scale <scale of its mesh>]\n       cargo xtask smoke\n       cargo xtask bench [--check | --bless] [scene…]\n       cargo xtask big-world [--cells <along each side>] [--no-pak] [--raise <x>,<y>] [--rough] [--painted] [--village] [--force]\n       cargo xtask fly [--headless [--late <ground | textures | collision | props>:<x>,<y>:<frames | never> | --slow <frames>]] [--painted]\n       cargo xtask host [--module <name>] [--port <port>] [--zones] [--wipe | --stop]\n       cargo xtask server-gate [--runs <n>] [--minutes <n>] [--offline <players>] [--soak] [scenario…]\n       cargo xtask idc-check\n       cargo xtask collision-check\n       cargo xtask zones-check\n       cargo xtask handoff-check [--kills <n>]\n       cargo xtask fill-world [--zones] --server <address or name> --module <name>\n       cargo xtask publish-data [--zones] [--module <name>] [--port <port> | --server <address or name>] [--content <folder>]";

/// Puts the file's path in front of an error: `.map_err(at(path))`.
fn at<E: Display>(path: &Path) -> impl FnOnce(E) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.split_first() {
        Some((command, rest)) if command == "verify" => verify::run(rest),
        Some((command, rest)) if command == "package" => package::run(rest),
        Some((command, rest)) if command == "cook" => project::cook("cook", rest),
        Some((command, rest)) if command == "check-tables" => project::cook(command, rest),
        Some((command, rest)) if command == "shaders" => shaders::run(rest),
        Some((command, rest)) if command == "import-anim" => import::run(rest),
        Some((command, rest)) if command == "smoke" => smoke::run(rest),
        Some((command, rest)) if command == "bench" => bench::run(rest),
        Some((command, rest)) if command == "big-world" => big_world::run(rest),
        Some((command, rest)) if command == "fly" => fly::run(rest),
        Some((command, rest)) if command == "host" => host::run(rest),
        Some((command, rest)) if command == "collision-check" => fill_world::check(rest),
        Some((command, rest)) if command == "fill-world" => fill_world::run(rest),
        Some((command, rest)) if command == "publish-data" => data::run(rest),
        Some((command, rest)) if command == "server-gate" => server_gate::run(rest),
        Some((command, rest)) if command == "zones-check" => zones::run(rest),
        Some((command, rest)) if command == "handoff-check" => handoff_check::run(rest),
        Some((command, rest)) if command == "idc-check" => idc::run(rest),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}
