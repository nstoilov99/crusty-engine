//! A local SpacetimeDB that xtask starts, publishes to and stops.
//!
//! Each server has one directory with its data, its log and its own CLI
//! config. The databases and the identity that owns them so stay together,
//! and the user's login, default server (which may be the public Maincloud)
//! and default data are never used.

use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::at;

/// A cold start takes about a second.
const START_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Server {
    dir: PathBuf,
    port: u16,
}

impl Server {
    pub fn new(dir: PathBuf, port: u16) -> Self {
        Self { dir, port }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// `spacetime` with this server's config. `--server` is still needed:
    /// the config's default is not this server.
    pub fn cli(&self) -> Command {
        let mut command = Command::new("spacetime");
        command.arg("--config-path").arg(self.dir.join("cli.toml"));
        command.stdin(Stdio::null());
        command
    }

    /// Starts the server unless it is running. `Ok(true)` when it was
    /// started. It outlives this program; [`Server::stop`] ends it.
    pub fn start(&self, in_memory: bool) -> Result<bool, String> {
        if self.answers() {
            return match self.pid() {
                Some(_) => Ok(false),
                None => Err(format!(
                    "a server that xtask did not start is on port {}, and its version is \
                     unknown: stop it, or give another --port",
                    self.port
                )),
            };
        }
        fs::create_dir_all(&self.dir).map_err(at(&self.dir))?;
        let log = self.dir.join("server.log");
        let file = fs::File::create(&log).map_err(at(&log))?;
        let mut command = self.cli();
        command
            .args(["start", "--non-interactive", "--listen-addr"])
            .arg(format!("127.0.0.1:{}", self.port))
            .arg("--data-dir")
            .arg(self.dir.join("data"));
        if in_memory {
            command.arg("--in-memory");
        }
        command.stdout(file.try_clone().map_err(at(&log))?);
        command.stderr(file);
        detach(&mut command);
        let mut child = command.spawn().map_err(|e| format!("spacetime: {e}"))?;

        let started = Instant::now();
        while !self.answers() {
            let ended = child.try_wait().map_err(|e| e.to_string())?.is_some();
            if ended || started.elapsed() > START_TIMEOUT {
                let _ = child.kill();
                let text = fs::read_to_string(&log).unwrap_or_default();
                return Err(format!("the server did not start:\n{text}"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(true)
    }

    /// `Ok(false)` when it was not running.
    pub fn stop(&self) -> Result<bool, String> {
        // A pid file can be left over, and its number in use by something
        // else, so the port must answer as well.
        let Some(pid) = self.pid().filter(|_| self.answers()) else {
            return Ok(false);
        };
        let mut command = match cfg!(windows) {
            true => Command::new("taskkill"),
            false => Command::new("kill"),
        };
        if cfg!(windows) {
            command.args(["/F", "/PID"]);
        }
        let output = command
            .arg(&pid)
            .output()
            .map_err(|e| format!("stopping {pid}: {e}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("stopping {pid}: {}", stderr.trim()));
        }
        let started = Instant::now();
        while self.answers() {
            if started.elapsed() > START_TIMEOUT {
                return Err(format!("the server ({pid}) does not stop"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(true)
    }

    /// The process id that the running server wrote into its data directory.
    fn pid(&self) -> Option<String> {
        let text = fs::read_to_string(self.dir.join("data").join("spacetime.pid")).ok()?;
        let pid = text.trim();
        (!pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit())).then(|| pid.to_string())
    }

    /// Whether a SpacetimeDB answers on the port. Another program may hold
    /// it, so an open port alone says nothing.
    fn answers(&self) -> bool {
        let ping = || -> std::io::Result<String> {
            let address = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
            let timeout = Duration::from_secs(2);
            let mut stream = TcpStream::connect_timeout(&address, timeout)?;
            stream.set_read_timeout(Some(timeout))?;
            stream.write_all(b"GET /v1/ping HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
            let mut status = [0; 12];
            stream.read_exact(&mut status)?;
            Ok(String::from_utf8_lossy(&status).into_owned())
        };
        ping().is_ok_and(|status| status.starts_with("HTTP/1") && status.ends_with(" 200"))
    }

    /// Builds the module and publishes it. Returns the database's identity.
    pub fn publish(&self, module: &Path, database: &str, wipe: bool) -> Result<String, String> {
        let mut command = self.cli();
        command
            .args(["publish", "--server", &self.url(), "--module-path"])
            .arg(module)
            .args([database, "--yes"]);
        if wipe {
            command.arg("--delete-data=always");
        }
        let text = run(&mut command)?;
        identity(&text).ok_or_else(|| format!("publish named no identity:\n{text}"))
    }

    pub fn call(&self, database: &str, reducer: &str, args: &[String]) -> Result<(), String> {
        let mut command = self.cli();
        command.args(["call", "--server", &self.url(), database, reducer]);
        run(command.args(args)).map(drop)
    }

    /// The answer to a query for one number.
    pub fn number(&self, database: &str, query: &str) -> Result<u32, String> {
        let mut command = self.cli();
        command.args(["sql", "--server", &self.url(), database, query]);
        let text = run(&mut command)?;
        single_number(&text).ok_or_else(|| format!("'{query}' answered:\n{text}"))
    }
}

/// Runs a command to its end. Its output, or an error that contains it.
pub fn run(command: &mut Command) -> Result<String, String> {
    let output = command.output().map_err(|e| format!("spacetime: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if output.status.success() {
        return Ok(stdout.into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
    Err(format!(
        "spacetime {} failed:\n{stdout}{stderr}",
        args.join(" ")
    ))
}

/// Keeps Ctrl-C and a closing terminal away from the server.
#[cfg(unix)]
fn detach(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(windows)]
fn detach(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
}

/// Fails unless the `spacetime` on the path has the version the module is
/// locked to: another one generates other bindings and may refuse the module.
/// Returns that version.
pub fn check_cli(root: &Path) -> Result<String, String> {
    let lock = root.join("server/game_module/Cargo.lock");
    let text = fs::read_to_string(&lock).map_err(at(&lock))?;
    let wanted = locked_version(&text)
        .ok_or_else(|| format!("{}: no spacetimedb package", lock.display()))?;
    let answer = Command::new("spacetime")
        .arg("--version")
        .output()
        .map_err(|e| format!("spacetime: {e}\n  (install it: https://spacetimedb.com/install)"))?;
    let answer = String::from_utf8_lossy(&answer.stdout);
    let found = cli_version(&answer).unwrap_or("unknown");
    if found == wanted {
        return Ok(wanted.to_string());
    }
    Err(format!(
        "the spacetime CLI is {found}, the module needs {wanted}:\n  \
         spacetime version install {wanted} && spacetime version use {wanted}"
    ))
}

/// `spacetimedb`'s version in a `Cargo.lock`.
fn locked_version(lock: &str) -> Option<&str> {
    let (_, rest) = lock.split_once("name = \"spacetimedb\"")?;
    let (_, rest) = rest.split_once("version = \"")?;
    rest.split('"').next()
}

/// The version in the answer to `spacetime --version`.
fn cli_version(answer: &str) -> Option<&str> {
    let (_, rest) = answer.split_once("tool version ")?;
    rest.split(';').next()
}

/// `… database with name: x, identity: <64 hex digits>` from `publish`.
fn identity(text: &str) -> Option<String> {
    let (_, rest) = text.rsplit_once("identity: ")?;
    let id: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
    (id.len() == 64).then_some(id)
}

/// The value in the table of one row and one column that `sql` prints.
fn single_number(table: &str) -> Option<u32> {
    let mut lines = table.lines().filter(|line| !line.trim().is_empty());
    let value = lines.nth(2)?.trim().parse().ok()?;
    lines.next().is_none().then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_from_the_lockfile_and_the_cli() {
        let lock = "[[package]]\nname = \"spacetimedb-lib\"\nversion = \"9.9.9\"\n\n\
                    [[package]]\nname = \"spacetimedb\"\nversion = \"2.16.3\"\nsource = \"x\"\n";
        assert_eq!(locked_version(lock), Some("2.16.3"));
        let answer = "spacetime Path: /x/2.1.0/spacetimedb-cli\nCommit: d0413bd\n\
                      spacetimedb tool version 2.16.3; spacetimedb-lib version 2.16.3;\n";
        assert_eq!(cli_version(answer), Some("2.16.3"));
        assert_eq!(cli_version("command not found"), None);
    }

    #[test]
    fn an_identity_is_read_from_what_publish_prints() {
        let id = "c2".repeat(32);
        let text = format!("Created new database with name: x, identity: {id}\n");
        assert_eq!(identity(&text), Some(id));
        assert_eq!(identity("Updated database"), None);
    }

    #[test]
    fn a_number_is_read_from_a_table_of_one_value() {
        let table = " protocol_version \n------------------\n 7                \n\n";
        assert_eq!(single_number(table), Some(7));
        assert_eq!(single_number(" n \n---\n"), None);
        assert_eq!(single_number(" n \n---\n 1 \n 2 \n"), None);
    }

    /// Something else on the port must not be taken for the server.
    #[test]
    fn only_a_spacetimedb_answers() {
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let server = Server::new(PathBuf::from("unused"), port);
        let other = std::thread::spawn(move || {
            for reply in ["HTTP/1.1 404 Not Found\r\n\r\n", "HTTP/1.1 200 OK\r\n\r\n"] {
                let (mut stream, _) = listener.accept().expect("a connection");
                let mut request = [0; 64];
                let _ = stream.read(&mut request);
                stream.write_all(reply.as_bytes()).expect("sent");
            }
        });
        assert!(!server.answers(), "404");
        assert!(server.answers(), "200");
        other.join().expect("no panic");
        assert!(!server.answers(), "nobody there");
    }
}
