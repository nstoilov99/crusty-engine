//! `fill_collision <server> <database> <folder>`: gives a published database the
//! cooked collision in the folder. The login that published it comes on stdin,
//! because other users of the computer can read a command line.
//! `fill_collision --check <folder>` only looks whether it could.
//!
//! `cargo xtask host`, `cargo xtask server-gate` and `server/publish.ps1` run it.

use std::path::Path;
use std::process::ExitCode;

use game_client_net::collision::{CookedWorld, Publisher};

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (server, database, folder) =
        match args.as_slice() {
            [check, folder] if check == "--check" => {
                return CookedWorld::read(Path::new(folder)).map(drop);
            }
            [server, database, folder] => (server, database, folder),
            _ => return Err(
                "usage: fill_collision <server> <database> <folder>  (the login on stdin)\n       \
                 fill_collision --check <folder>"
                    .into(),
            ),
        };
    let world = CookedWorld::read(Path::new(folder))?;
    let token = std::io::read_to_string(std::io::stdin()).map_err(|e| format!("stdin: {e}"))?;
    let token = token.trim();
    if token.is_empty() {
        return Err("no login on stdin".into());
    }
    let sent = Publisher::connect(server, database, token)?.fill(&world)?;
    let cells = world.cells.len();
    match sent {
        true => println!("'{database}' has new collision, {cells} cells."),
        false => println!("'{database}' has this collision already, {cells} cells."),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: collision: {e}");
            ExitCode::FAILURE
        }
    }
}
