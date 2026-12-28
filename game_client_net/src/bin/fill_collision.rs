//! `fill_collision <server> <database> <content>`: gives a published database the
//! cooked collision of its scene from the `content` folder. The login that
//! published it comes on stdin, because other users of the computer can read a
//! command line.
//! `fill_collision --check <content>` only looks whether it could.
//!
//! `cargo xtask host`, `cargo xtask server-gate` and `server/publish.ps1` run it.

use std::path::Path;
use std::process::ExitCode;

use game_client_net::collision::Publisher;
use game_shared::collision::cooked::CookedWorld;
use game_shared::net::schema::WORLD_COLLISION;

const USAGE: &str = "usage: fill_collision <server> <database> <content>  (the login on stdin)
       fill_collision --check <content>";

fn read(content: &str) -> Result<CookedWorld, String> {
    let world = CookedWorld::read(&Path::new(content).join(WORLD_COLLISION))?;
    // What cannot be built is not worth sending.
    world.store()?;
    Ok(world)
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (server, database, content) = match args.as_slice() {
        [check, content] if check == "--check" => return read(content).map(drop),
        [server, database, content] => (server, database, content),
        _ => return Err(USAGE.into()),
    };
    let world = read(content)?;
    let token = std::io::read_to_string(std::io::stdin()).map_err(|e| format!("stdin: {e}"))?;
    let token = token.trim();
    if token.is_empty() {
        return Err("no login on stdin".into());
    }
    let sent = Publisher::connect(server, database, token)?.fill(&world)?;
    let cells = world.cells.len();
    match sent {
        true => println!("'{database}' has new collision, {cells} cells."),
        false => println!("'{database}' has this collision, {cells} cells; none had to be sent."),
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
