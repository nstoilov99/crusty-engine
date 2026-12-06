//! `cargo xtask <command>`: the repository's automation, as one program for
//! Linux and Windows. Each command is a module.

mod scenario;
mod verify;

use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask verify [--bless] [scenario…]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.split_first() {
        Some((command, rest)) if command == "verify" => verify::run(rest),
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
