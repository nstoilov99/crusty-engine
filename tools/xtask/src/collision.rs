//! Makes published databases a world and gives them its collision, with the
//! program `fill_collision` of `game_client_net`. Until it has some, the server lets
//! nobody in. `cargo xtask host`, `server-gate` and `collision-check` do it for
//! their own servers, `cargo xtask fill-collision` (`server/publish.ps1`) for a
//! server elsewhere.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::process::{stop, wait};
use crate::project::{build_tool, cargo, root};
use crate::spacetime::{Throwaway, check_cli};

const USAGE: &str = "usage: cargo xtask fill-collision [--zones] --server <address or name> --module <name>\n       \
                     cargo xtask fill-collision [--zones] --check --server <address or name>  (before a publish)";

/// 5 MB over a home connection; the program gives up on a silent server by
/// itself.
const TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// A database of a world, and the ids of the cells that are its zone's.
#[derive(Debug, Clone, PartialEq)]
pub struct Database {
    pub name: String,
    pub cells: Vec<u64>,
}

/// The built program and the world it makes. Build it before the publish: a mistake in it,
/// in the world manifest or in the cooked files must not leave a server without
/// collision.
pub struct Filler {
    program: PathBuf,
    /// Whether the world has a database for each zone in its manifest, or one for
    /// everything.
    zones: bool,
    world: String,
    databases: Vec<Database>,
}

impl Filler {
    pub fn build(release: bool, zones: bool, world: &str) -> Result<Self, String> {
        let mut filler = Self {
            program: build_tool("game_client_net", "fill_collision", release)?,
            zones,
            world: world.to_string(),
            databases: Vec::new(),
        };
        filler.databases = filler.read()?;
        Ok(filler)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(self.zones.then_some("--zones"));
        command
    }

    fn failed(&self, e: impl std::fmt::Display) -> String {
        format!("{}: {e}", self.program.display())
    }

    pub fn world(&self) -> &str {
        &self.world
    }

    /// Those of the world, that of the start zone first. All have to be published
    /// before [`Self::fill`].
    pub fn databases(&self) -> &[Database] {
        &self.databases
    }

    /// From the project's files, as they are now.
    fn read(&self) -> Result<Vec<Database>, String> {
        let mut command = self.command();
        command.args(["--databases", &self.world]);
        command.arg(root().join("content")).stderr(Stdio::inherit());
        let output = command.output().map_err(|e| self.failed(e))?;
        if !output.status.success() {
            return Err("the project's world cannot be published, see above".into());
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let line = |line: &str| {
            let mut words = line.split(' ');
            Some(Database {
                name: words.next()?.to_string(),
                cells: words.map(|cell| cell.parse().ok()).collect::<Option<_>>()?,
            })
        };
        let databases: Option<_> = text.lines().map(line).collect();
        databases.ok_or_else(|| self.failed(format!("printed '{text}'")))
    }

    /// `spacetime` knows the login that owns the databases.
    pub fn fill(&self, spacetime: Command, url: &str) -> Result<(), String> {
        if self.read()? != self.databases {
            return Err("the world manifest has just changed. Do it again".into());
        }
        let login = login(spacetime)?;
        let mut command = self.command();
        command.args([url, &self.world]).arg(root().join("content"));
        command.stdin(Stdio::piped());
        let mut child = command.spawn().map_err(|e| self.failed(e))?;
        // Closed at the end of the statement. If the program has ended
        // already, its status says more than this error.
        let _ = child
            .stdin
            .take()
            .map(|mut to| to.write_all(login.as_bytes()));
        match wait(&mut child, TIMEOUT)? {
            Some(status) if status.success() => Ok(()),
            Some(_) => Err(format!(
                "'{}' is not filled, see above. A database lets nobody in before it has been \
                 filled once",
                self.world
            )),
            None => {
                stop(&mut child);
                Err(self.failed(format!("stopped after {} s", TIMEOUT.as_secs())))
            }
        }
    }
}

/// The login of a `spacetime` command. In memory only, and in no error text.
fn login(mut spacetime: Command) -> Result<String, String> {
    spacetime.args(["login", "show", "--token"]);
    let output = spacetime.output().map_err(|e| format!("spacetime: {e}"))?;
    // Without a login the command succeeds too.
    token(&String::from_utf8_lossy(&output.stdout))
        .ok_or_else(|| "`spacetime login show --token` shows no login: log in first".into())
}

fn token(shown: &str) -> Option<String> {
    let line = shown.lines().find(|line| line.contains("auth token"))?;
    let token = line.split_whitespace().last()?;
    // Three parts in base64: a changed sentence must not pass for a login.
    (token.split('.').count() == 3).then(|| token.to_string())
}

/// The address behind what `spacetime --server` takes: an address, a name from
/// `spacetime server list`, or a host in it.
fn address(server: &str, list: &str) -> Option<String> {
    if server.contains("://") {
        return Some(server.trim_end_matches('/').to_string());
    }
    list.lines().find_map(|line| {
        let mut words = line.split_whitespace().filter(|word| *word != "***");
        let (host, protocol) = (words.next()?, words.next()?);
        let named = host == server || words.next() == Some(server);
        let known = protocol == "http" || protocol == "https";
        (named && known).then(|| format!("{protocol}://{host}"))
    })
}

/// `--check` finds all that can go wrong before the publish, and sends nothing.
pub fn run(args: &[String]) -> Result<bool, String> {
    let zones = args.iter().any(|arg| arg == "--zones");
    let args = args.iter().map(String::as_str);
    let args: Vec<&str> = args.filter(|arg| *arg != "--zones").collect();
    let (server, module) = match args[..] {
        ["--check", "--server", server] => (server, None),
        ["--server", server, "--module", module] => (server, Some(module)),
        _ => return Err(USAGE.into()),
    };
    let list = Command::new("spacetime")
        .args(["server", "list"])
        .output()
        .map_err(|e| format!("spacetime: {e}"))?;
    let list = String::from_utf8_lossy(&list.stdout);
    let url = address(server, &list)
        .ok_or_else(|| format!("'{server}' is not in `spacetime server list`"))?;
    // The check needs no name, and `world` can be one.
    let filler = Filler::build(false, zones, module.unwrap_or("world"))?;
    match module {
        Some(_) => filler.fill(Command::new("spacetime"), &url)?,
        None => login(Command::new("spacetime")).map(drop)?,
    }
    Ok(true)
}

/// `cargo xtask collision-check`: a server without collision gets some, gets
/// another one while people play, and is restarted. The checks are the live
/// tests in `game_client_net/tests/collision.rs`.
pub fn check(args: &[String]) -> Result<bool, String> {
    if let Some(unknown) = args.first() {
        return Err(format!(
            "collision-check takes no argument, got '{unknown}'"
        ));
    }
    const DATABASE: &str = "collision-check";
    check_cli(root())?;
    let run = Throwaway::new("collision-check")?;
    let server = &run.server;
    // On disk, for the restart.
    server.start(false)?;
    server.publish(&root().join("server/game_module"), DATABASE)?;
    let started = Instant::now();
    while server
        .rows(DATABASE, "SELECT id FROM clock WHERE tick > 3")?
        .is_empty()
    {
        if started.elapsed() > Duration::from_secs(10) {
            return Err("the module does not tick".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let npcs = server.rows(DATABASE, "SELECT entity_id FROM npc")?;
    if !npcs.is_empty() {
        return Err(format!("NPCs without ground to stand on: {npcs:?}"));
    }
    let test = |name: &str| live_test(&run, DATABASE, "collision", name);
    if !test("from_no_collision_to_another_one")? {
        return Ok(false);
    }
    server.stop()?;
    server.start(false)?;
    test("after_a_restart")
}

/// Runs one test of `game_client_net/tests/<file>.rs` against the server of a check.
pub fn live_test(run: &Throwaway, database: &str, file: &str, name: &str) -> Result<bool, String> {
    let output = cargo()
        .current_dir(root())
        .args(["test", "-p", "game_client_net", "--test", file])
        .args(["--", "--ignored", "--exact", name])
        .env("CHECK_SERVER", run.server.url())
        .env("CHECK_DATABASE", database)
        .env("CHECK_LOGIN", login(run.server.cli())?)
        .env("CHECK_HOME", &run.dir)
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    print!("{text}");
    // A name that no test has is a success to cargo.
    Ok(output.status.success() && text.contains(" 1 passed;"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_is_found_and_nothing_else_is_one() {
        let shown = "You are logged in as c200ab\n\
                     Your auth token (don't share this!) is aa.bb-b.c_c\n";
        assert_eq!(token(shown).as_deref(), Some("aa.bb-b.c_c"));
        let none = "You are not logged in. Run `spacetime login` to log in.";
        assert_eq!(token(none), None);
        assert_eq!(token("Your auth token is hidden"), None);
    }

    #[test]
    fn a_server_by_address_name_or_host() {
        let list = "WARNING: This command is UNSTABLE and subject to breaking changes.\n\n \
                    DEFAULT  HOSTNAME                   PROTOCOL  NICKNAME\n     \
                    ***  maincloud.spacetimedb.com  https     maincloud\n          \
                    127.0.0.1:3000             http      local\n";
        let maincloud = Some("https://maincloud.spacetimedb.com".to_string());
        assert_eq!(address("maincloud", list), maincloud);
        assert_eq!(address("maincloud.spacetimedb.com", list), maincloud);
        assert_eq!(
            address("local", list).as_deref(),
            Some("http://127.0.0.1:3000")
        );
        assert_eq!(
            address("http://10.0.0.1:80/", "").as_deref(),
            Some("http://10.0.0.1:80")
        );
        for unknown in ["other", "HOSTNAME", "NICKNAME", "This"] {
            assert_eq!(address(unknown, list), None, "{unknown}");
        }
    }

    /// Without it a server elsewhere would let nobody in.
    #[test]
    fn publish_ps1_fills_the_server() {
        let script = std::fs::read_to_string(root().join("server/publish.ps1"));
        let script = script.expect("the script");
        let find = |line: &str| script.find(&format!("\n{line}")).expect(line);
        let check = find("    cargo xtask fill-collision --check --server $Server");
        let publish = find("& spacetime @modArgs");
        let fill = find("    cargo xtask fill-collision --server $Server --module $Module");
        assert!(check < publish && publish < fill && fill < find("exit 0"));
    }
}
