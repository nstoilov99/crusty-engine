//! A local SpacetimeDB that xtask starts, publishes to and stops.
//!
//! Each server has one directory with its data, signing keys, log and CLI
//! config. The databases and the identity that owns them so stay together,
//! and the user's login, default server (which may be the public Maincloud)
//! and default data are never used. The keys also tell this server from any
//! other one on the port: see [`Server::occupant`].
//!
//! `scripts/smoke_packaged.ps1` reads the CLI config of `cargo xtask host`,
//! `.spacetime/<port>/cli.toml`: change that path in both.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::at;
use crate::process::{end_tree, stop, wait};
use crate::project::{cargo, root, target_dir};

/// A cold start takes about a second.
const START_TIMEOUT: Duration = Duration::from_secs(30);

/// For a command that compiles a module, from nothing on a slow machine.
const BUILD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

/// For a command that only talks to the server.
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Server {
    dir: PathBuf,
    port: u16,
}

#[derive(Debug, PartialEq)]
enum Occupant {
    Free,
    /// This server answers.
    Ours,
    /// Something else does.
    Taken,
}

impl Server {
    pub fn new(dir: PathBuf, port: u16) -> Self {
        Self { dir, port }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn config(&self) -> PathBuf {
        self.dir.join("cli.toml")
    }

    /// `spacetime` with this server's config. `--server` is still needed:
    /// the config's default is not this server.
    pub fn cli(&self) -> Command {
        let mut command = Command::new("spacetime");
        command.arg("--config-path").arg(self.config());
        command.stdin(Stdio::null());
        command
    }

    /// Starts the server unless it is running. `Ok(true)` when it was
    /// started. It outlives this program; [`Server::stop`] ends it.
    pub fn start(&self, in_memory: bool) -> Result<bool, String> {
        match self.occupant() {
            Occupant::Free => {}
            Occupant::Ours => return Ok(false),
            Occupant::Taken => return Err(self.taken()),
        }
        fs::create_dir_all(&self.dir).map_err(at(&self.dir))?;
        let log = self.dir.join("server.log");
        let file = fs::File::create(&log).map_err(at(&log))?;
        let mut command = self.cli();
        command
            .args(["start", "--non-interactive", "--listen-addr"])
            .arg(format!("127.0.0.1:{}", self.port));
        for (option, name) in [
            ("--data-dir", "data"),
            ("--jwt-pub-key-path", PUBLIC_KEY),
            ("--jwt-priv-key-path", "key"),
        ] {
            command.arg(option).arg(self.dir.join(name));
        }
        if in_memory {
            command.arg("--in-memory");
        }
        command.stdout(file.try_clone().map_err(at(&log))?);
        command.stderr(file);
        detach(&mut command);
        let mut child = command.spawn().map_err(|e| format!("spacetime: {e}"))?;

        let started = Instant::now();
        while self.occupant() != Occupant::Ours {
            let ended = child.try_wait().map_err(|e| e.to_string())?.is_some();
            if ended || started.elapsed() > START_TIMEOUT {
                stop(&mut child);
                let text = fs::read_to_string(&log).unwrap_or_default();
                return Err(format!("the server did not start:\n{text}"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let file = self.dir.join(PID);
        if let Err(e) = fs::write(&file, child.id().to_string()) {
            stop(&mut child);
            return Err(at(&file)(e));
        }
        Ok(true)
    }

    fn taken(&self) -> String {
        format!(
            "port {} is in use by something `cargo xtask host` did not start here: \
             stop it, or give another --port",
            self.port
        )
    }

    /// An error unless this server runs.
    pub fn check_runs(&self) -> Result<(), String> {
        match self.occupant() {
            Occupant::Ours => Ok(()),
            Occupant::Taken => Err(self.taken()),
            Occupant::Free => Err(format!(
                "no server at port {}: `cargo xtask host` starts one",
                self.port
            )),
        }
    }

    /// `Ok(false)` when it was not running.
    pub fn stop(&self) -> Result<bool, String> {
        // The file outlives the server, and the number may be another
        // program's by now. While the server answers, it is the server's.
        if self.occupant() != Occupant::Ours {
            return Ok(false);
        }
        self.end_by_pid_file(true)?;
        Ok(true)
    }

    /// Ends the process of the pid file without asking who holds the port, so
    /// also a server too busy to answer. Only when that file is surely ours.
    pub fn end_by_pid_file(&self, gently: bool) -> Result<(), String> {
        // It crashed, and its number may be another program's by now.
        if self.port_is_free() {
            return Ok(());
        }
        // With what it started: on Windows `spacetime start` stays, as the
        // parent of the server itself.
        let pid = self.pid()?;
        end_tree(pid, gently)?;
        let started = Instant::now();
        while !self.port_is_free() {
            if started.elapsed() > START_TIMEOUT {
                return Err(format!("the server ({pid}) does not stop"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    pub fn port_is_free(&self) -> bool {
        self.occupant() == Occupant::Free
    }

    fn pid(&self) -> Result<u32, String> {
        let file = self.dir.join(PID);
        let pid = fs::read_to_string(&file).map_err(at(&file))?;
        pid.trim().parse().map_err(at(&file))
    }

    /// The processes that are this server, for measuring them.
    #[cfg(not(windows))]
    pub fn processes(&self) -> Result<Vec<u32>, String> {
        // `spacetime start` has become the server.
        Ok(vec![self.pid()?])
    }

    /// `spacetime start` picks the version and starts its CLI, and that starts
    /// the server.
    #[cfg(windows)]
    pub fn processes(&self) -> Result<Vec<u32>, String> {
        let all = crate::process::powershell(
            "Get-CimInstance Win32_Process | \
             ForEach-Object { \"$($_.ProcessId) $($_.ParentProcessId) $($_.Name)\" }",
        )?;
        let mut tree = vec![self.pid()?];
        let mut names = Vec::new();
        let mut next = 0;
        while let Some(parent) = tree.get(next).copied() {
            next += 1;
            for line in all.lines() {
                let mut words = line.split_whitespace();
                let mut number = || words.next()?.parse::<u32>().ok();
                let (Some(id), Some(of)) = (number(), number()) else {
                    continue;
                };
                if of == parent && !tree.contains(&id) {
                    tree.push(id);
                    names.extend(words.next());
                }
            }
        }
        match names.contains(&"spacetimedb-standalone.exe") {
            true => Ok(tree),
            false => Err(format!("spacetimedb-standalone is not in {names:?}")),
        }
    }

    /// Who is on the port. Every SpacetimeDB hands out its public key; this
    /// one's was made in its own directory, so no other server has it.
    fn occupant(&self) -> Occupant {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let timeout = Duration::from_secs(2);
        let Ok(mut stream) = TcpStream::connect_timeout(&address, timeout) else {
            return Occupant::Free;
        };
        let mut ask = || -> std::io::Result<String> {
            stream.set_read_timeout(Some(timeout))?;
            stream.write_all(b"GET /v1/identity/public-key HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
            let mut answer = String::new();
            (&mut stream).take(4096).read_to_string(&mut answer)?;
            Ok(answer)
        };
        let answer = ask().unwrap_or_default();
        let served = answer.split_once("\r\n\r\n").map(|(_, body)| body.trim());
        let own = fs::read_to_string(self.dir.join(PUBLIC_KEY)).unwrap_or_default();
        match !own.is_empty() && served == Some(own.trim()) {
            true => Occupant::Ours,
            false => Occupant::Taken,
        }
    }

    /// Builds the module and publishes it. Returns the CLI's output.
    pub fn publish(&self, module: &Path, database: &str) -> Result<String, String> {
        self.run(self.publish_command(module, database), BUILD_TIMEOUT)
    }

    /// The same, with the CLI's output on ours.
    pub fn publish_to_terminal(&self, module: &Path, database: &str) -> Result<(), String> {
        let mut command = self.publish_command(module, database);
        finish(&mut command, BUILD_TIMEOUT).map_err(|e| format!("spacetime publish: {e}"))
    }

    fn publish_command(&self, module: &Path, database: &str) -> Command {
        let mut command = self.on_server("publish");
        command.arg("--module-path").arg(module);
        command.args(["--yes", "--", database]);
        command
    }

    /// A module that is built already, whatever it does to the clients.
    pub fn publish_file(&self, module: &Path, database: &str) -> Result<(), String> {
        let mut command = self.on_server("publish");
        command.arg("--bin-path").arg(module);
        command.args(["--break-clients", "--yes", "--", database]);
        self.run(command, CALL_TIMEOUT).map(drop)
    }

    /// With everything in it.
    pub fn delete(&self, database: &str) -> Result<(), String> {
        let mut command = self.on_server("delete");
        command.args(["--yes", "--", database]);
        self.run(command, CALL_TIMEOUT).map(drop)
    }

    pub fn call(&self, database: &str, reducer: &str, args: &[String]) -> Result<(), String> {
        let mut command = self.on_server("call");
        command.args(["--", database, reducer]).args(args);
        self.run(command, CALL_TIMEOUT).map(drop)
    }

    /// The rows that a query returns, each a list of its columns.
    pub fn rows(&self, database: &str, query: &str) -> Result<Vec<serde_json::Value>, String> {
        let mut command = self.on_server("sql");
        command.args(["--format", "json", "--", database, query]);
        let text = self.run(command, CALL_TIMEOUT)?;
        rows(&text, query)
    }

    /// For queries in quick succession: [`Server::rows`] starts a program for each.
    pub fn asker(&self) -> Result<Asker, String> {
        Ok(Asker {
            port: self.port,
            login: login(self.cli())?,
        })
    }

    /// The server's own log since its last start.
    pub fn log(&self) -> Result<String, String> {
        let log = self.dir.join("server.log");
        fs::read_to_string(&log).map_err(at(&log))
    }

    /// Writes the bindings that `<project>/spacetime.json` lists for a
    /// database. Builds modules and asks no server.
    pub fn generate(&self, project: &Path, database: &str) -> Result<(), String> {
        let mut command = self.cli();
        command.current_dir(project);
        command.args(["generate", database, "--yes"]);
        self.run(command, BUILD_TIMEOUT).map(drop)
    }

    /// A subcommand that goes to this server and nowhere else, whatever a
    /// `spacetime.json` says.
    fn on_server(&self, subcommand: &str) -> Command {
        let mut command = self.cli();
        command.args([subcommand, "--no-config", "--server", &self.url()]);
        command
    }

    /// Runs a command to its end, or stops it after `timeout`. Its output,
    /// or an error that contains it.
    fn run(&self, mut command: Command, timeout: Duration) -> Result<String, String> {
        // Into files: nobody has to empty a pipe while waiting.
        let paths = [self.dir.join("cli.out"), self.dir.join("cli.err")];
        let [out, err] = &paths;
        command.stdout(fs::File::create(out).map_err(at(out))?);
        command.stderr(fs::File::create(err).map_err(at(err))?);
        let outcome = finish(&mut command, timeout);
        let [stdout, stderr] = paths.map(|path| {
            let text = fs::read(path).unwrap_or_default();
            String::from_utf8_lossy(&text).into_owned()
        });
        let Err(outcome) = outcome else {
            return Ok(stdout);
        };
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
        Err(format!(
            "spacetime {}: {outcome}\n{stdout}{stderr}",
            args.join(" ")
        ))
    }
}

/// Asks the server itself, as its owner.
pub struct Asker {
    port: u16,
    login: String,
}

impl Asker {
    pub fn rows(&self, database: &str, query: &str) -> Result<Vec<serde_json::Value>, String> {
        let ask = || -> std::io::Result<String> {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port))?;
            stream.set_read_timeout(Some(CALL_TIMEOUT))?;
            // In this version of HTTP the answer comes in one piece and ends the connection.
            write!(
                stream,
                "POST /v1/database/{database}/sql HTTP/1.0\r\nHost: localhost\r\n\
                 Authorization: Bearer {}\r\nContent-Length: {}\r\n\r\n{query}",
                self.login,
                query.len()
            )?;
            let mut answer = String::new();
            stream.read_to_string(&mut answer)?;
            Ok(answer)
        };
        let answer = ask().map_err(|e| format!("'{query}': {e}"))?;
        let (_, body) = answer.split_once("\r\n\r\n").unwrap_or_default();
        rows(body, query)
    }
}

/// The address behind what `spacetime --server` takes, for a server elsewhere.
pub fn address(server: &str) -> Result<String, String> {
    let list = Command::new("spacetime").args(["server", "list"]).output();
    let list = list.map_err(|e| format!("spacetime: {e}"))?;
    address_in(server, &String::from_utf8_lossy(&list.stdout))
        .ok_or_else(|| format!("'{server}' is not in `spacetime server list`"))
}

/// The address behind what `spacetime --server` takes: an address, a name from
/// `spacetime server list`, or a host in it.
fn address_in(server: &str, list: &str) -> Option<String> {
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

/// The rows that a query returns on the server at this address, for the user's own login.
pub fn rows_at(url: &str, database: &str, query: &str) -> Result<Vec<serde_json::Value>, String> {
    let mut command = Command::new("spacetime");
    command.args(["sql", "--no-config", "--server", url, "--format", "json"]);
    let output = command.args(["--", database, query]).output();
    let output = output.map_err(|e| format!("spacetime: {e}"))?;
    match output.status.success() {
        true => rows(&String::from_utf8_lossy(&output.stdout), query),
        false => Err(String::from_utf8_lossy(&output.stderr).into_owned()),
    }
}

/// Out of what `spacetime sql --format json` prints for a query.
fn rows(text: &str, query: &str) -> Result<Vec<serde_json::Value>, String> {
    let answer: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("'{query}': {e}:\n{text}"))?;
    let rows = answer[0]["rows"].as_array();
    rows.cloned()
        .ok_or_else(|| format!("'{query}' answered:\n{text}"))
}

/// A server for one check, on a free port and in a folder of its own, so that
/// two runs do not meet.
pub struct Throwaway {
    pub dir: PathBuf,
    pub server: Server,
}

impl Throwaway {
    /// Where the commands for a server of `cargo xtask host` find it, by its port.
    pub fn as_hosted() -> Result<Self, String> {
        loop {
            let port = free_port()?;
            let dir = crate::host::folder(port);
            let above = dir.parent().ok_or("no folder for a server")?;
            fs::create_dir_all(above).map_err(at(above))?;
            match fs::create_dir(&dir) {
                Ok(()) => {
                    let server = Server::new(dir.clone(), port);
                    return Ok(Self { dir, server });
                }
                // It has the players of somebody whose server may not run now.
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(at(&dir)(e)),
            }
        }
    }

    pub fn new(check: &str) -> Result<Self, String> {
        let port = free_port()?;
        let dir = target_dir(root())?.join(format!("{check}-{}", std::process::id()));
        let server = Server::new(dir.join("server"), port);
        Ok(Self { dir, server })
    }

    /// Runs one test of `game_client_net/tests/<file>.rs` against the server.
    pub fn live_test(&self, database: &str, file: &str, name: &str) -> Result<bool, String> {
        self.live_tests(database, file, &[name])
    }

    /// And several of a file at once.
    pub fn live_tests(&self, database: &str, file: &str, names: &[&str]) -> Result<bool, String> {
        let output = cargo()
            .current_dir(root())
            .args(["test", "-p", "game_client_net", "--test", file])
            .args(["--", "--ignored", "--exact"])
            .args(names)
            .env("CHECK_SERVER", self.server.url())
            .env("CHECK_DATABASE", database)
            .env("CHECK_LOGIN", login(self.server.cli())?)
            .env("CHECK_HOME", &self.dir)
            .stderr(Stdio::inherit())
            .output()
            .map_err(|e| format!("cargo: {e}"))?;
        let text = String::from_utf8_lossy(&output.stdout);
        print!("{text}");
        // A name that no test has is a success to cargo.
        let all = format!(" {} passed;", names.len());
        Ok(output.status.success() && text.contains(&all))
    }
}

/// The login of a `spacetime` command. In memory only, and in no error text.
pub fn login(mut spacetime: Command) -> Result<String, String> {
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

fn free_port() -> Result<u16, String> {
    let address = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|it| it.local_addr());
    Ok(address.map_err(|e| format!("no free port: {e}"))?.port())
}

/// However the check ends.
impl Drop for Throwaway {
    fn drop(&mut self) {
        // Nobody else has this folder, so its process is ours, also if it no longer answers.
        if self.server.pid().is_ok()
            && let Err(e) = self.server.end_by_pid_file(true)
        {
            eprintln!("{e}: its folder {} stays", self.dir.display());
            return;
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// Runs a command to its end, or stops it after `timeout`.
fn finish(command: &mut Command, timeout: Duration) -> Result<(), String> {
    // Left in xtask's process group, so that Ctrl-C ends it too: a publish that
    // goes on after it was cancelled is worse than a compiler that does after
    // a timeout.
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    match wait(&mut child, timeout)? {
        Some(status) if status.success() => Ok(()),
        Some(status) => Err(status.to_string()),
        None => {
            stop(&mut child);
            Err(format!("stopped after {} s", timeout.as_secs()))
        }
    }
}

/// In the server's directory; the server makes it on its first start.
const PUBLIC_KEY: &str = "key.pub";

/// The process we started. The server has a file like it among its data, but
/// on Windows nobody can read that one while the server runs.
const PID: &str = "server.pid";

/// Keeps Ctrl-C and a closing terminal away from the server.
#[cfg(unix)]
fn detach(command: &mut Command) {
    crate::process::own_group(command);
}

/// The same, and keeps our caller's output from the server: whoever reads it
/// through a pipe would wait until the server ends.
#[cfg(windows)]
fn detach(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const HANDLE_FLAG_INHERIT: u32 = 1;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetHandleInformation(handle: usize, mask: u32, flags: u32) -> i32;
    }
    command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    // Every handle, not only our three: cargo passes us its own output beside
    // the copies we use, and `std` lets a child inherit all of them. Windows
    // can limit a child to a list of handles, but stable `std` cannot pass
    // one on, and calling `CreateProcessW` ourselves is far more code. So this
    // tries each number a handle can have. Nothing in xtask relies on a child
    // that inherits a handle other than its output, which `std` copies.
    for handle in (4..1 << 20).step_by(4) {
        // SAFETY: the call only changes a flag, and reports a number that is
        // no handle by its result. A child that is to share our output gets
        // an inheritable copy from `std`.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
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
pub fn identity(text: &str) -> Option<String> {
    let (_, rest) = text.rsplit_once("identity: ")?;
    let id: String = rest.chars().take_while(char::is_ascii_hexdigit).collect();
    (id.len() == 64).then_some(id)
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
        assert_eq!(address_in("maincloud", list), maincloud);
        assert_eq!(address_in("maincloud.spacetimedb.com", list), maincloud);
        assert_eq!(
            address_in("local", list).as_deref(),
            Some("http://127.0.0.1:3000")
        );
        assert_eq!(
            address_in("http://10.0.0.1:80/", "").as_deref(),
            Some("http://10.0.0.1:80")
        );
        for unknown in ["other", "HOSTNAME", "NICKNAME", "This"] {
            assert_eq!(address_in(unknown, list), None, "{unknown}");
        }
    }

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

    /// Bindings from another CLI may not match what the server sends, and
    /// `idc-check` has to try the version that the game uses.
    #[test]
    fn everything_is_on_the_locked_version() {
        let read = |path: &str| fs::read_to_string(crate::project::root().join(path)).expect(path);
        let lock = read("server/game_module/Cargo.lock");
        let version = locked_version(&lock).expect("a spacetimedb package");
        assert!(
            read("game_client_net/src/module_bindings/mod.rs")
                .contains(&format!("spacetimedb cli version {version} ")),
            "regenerate the bindings with the spacetime CLI {version}"
        );
        for module in ["sender", "receiver"] {
            let lock = read(&format!("server/idc_check/{module}/Cargo.lock"));
            assert_eq!(locked_version(&lock), Some(version), "idc_check/{module}");
        }
    }

    #[test]
    fn an_identity_is_read_from_what_publish_prints() {
        let id = "c2".repeat(32);
        let text = format!("Created new database with name: x, identity: {id}\n");
        assert_eq!(identity(&text), Some(id));
        assert_eq!(identity("Updated database"), None);
    }

    /// Another server on the port must not be published to or stopped, even
    /// when this one left its pid file behind.
    #[test]
    fn only_the_server_with_our_key_is_ours() {
        let dir = crate::project::scratch("server");
        fs::write(dir.join(PID), "0").expect("writable");
        fs::write(dir.join(PUBLIC_KEY), "OUR KEY\n").expect("writable");
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let server = Server::new(dir.clone(), port);
        let other = std::thread::spawn(move || {
            for body in ["OUR KEY", "OTHER KEY", "", "OTHER KEY", "OTHER KEY"] {
                let (mut stream, _) = listener.accept().expect("a connection");
                let mut request = [0; 256];
                let _ = stream.read(&mut request);
                let answer = format!("HTTP/1.1 200 OK\r\n\r\n{body}\n");
                stream.write_all(answer.as_bytes()).expect("sent");
            }
        });
        assert_eq!(server.occupant(), Occupant::Ours);
        assert_eq!(server.occupant(), Occupant::Taken, "another key");
        assert_eq!(server.occupant(), Occupant::Taken, "no key");
        assert!(
            server.start(false).is_err(),
            "it would publish to the other"
        );
        assert_eq!(server.stop(), Ok(false), "it would stop another process");
        other.join().expect("no panic");
        assert_eq!(server.occupant(), Occupant::Free);
        let _ = fs::remove_dir_all(&dir);
    }
}
