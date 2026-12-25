//! `cargo xtask idc-check`: one database calls another, asynchronously.
//!
//! M17 (many server shards) rests on this feature of SpacetimeDB. The check
//! publishes two small modules (`server/idc_check`) to a throwaway server,
//! queues calls in the sender, and compares what the receiver got and what
//! came back to the sender, a refused call's error included.

use std::fs;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::at;
use crate::project::{root, target_dir};
use crate::spacetime::{BUILD_TIMEOUT, Server, check_cli, identity};

/// The receiver refuses the last one.
const CALLS: [&str; 4] = ["one", "two", "three", "fail"];

/// Delivery takes milliseconds.
const TIMEOUT: Duration = Duration::from_secs(20);

/// A folder of this run's own, so that two runs do not meet.
struct Run {
    dir: PathBuf,
    server: Server,
}

/// However the check ends. A run that passes has stopped the server itself.
impl Drop for Run {
    fn drop(&mut self) {
        if let Err(e) = self.server.stop() {
            eprintln!("{e}");
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub fn run(args: &[String]) -> Result<bool, String> {
    if let Some(unknown) = args.first() {
        return Err(format!("idc-check takes no argument, got '{unknown}'"));
    }
    let version = check_cli(root())?;
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .map_err(|e| format!("no free port: {e}"))?
        .port();
    let dir = target_dir(root())?.join(format!("idc-check-{}", std::process::id()));
    let server = Server::new(dir.join("server"), port);
    let run = Run { dir, server };
    let (dir, server) = (&run.dir, &run.server);
    copy_dir(&root().join("server/idc_check"), dir)?;
    server.start(true)?;

    // Writes sender/src/remote_bindings, as spacetime.json says.
    let mut generate = server.cli();
    generate.current_dir(dir);
    generate.args(["generate", "idc-sender", "--yes"]);
    server.run(generate, BUILD_TIMEOUT)?;
    let published = server.publish(&dir.join("receiver"), "idc-receiver", false)?;
    let receiver =
        identity(&published).ok_or_else(|| format!("publish named no identity:\n{published}"))?;
    server.publish(&dir.join("sender"), "idc-sender", false)?;
    for text in CALLS {
        let args = [format!("\"0x{receiver}\""), format!("\"{text}\"")];
        server.call("idc-sender", "send", &args)?;
    }

    let results = || server.rows("idc-sender", "SELECT text, error FROM result_log");
    let started = Instant::now();
    while results()?.len() < CALLS.len() && started.elapsed() < TIMEOUT {
        std::thread::sleep(Duration::from_millis(100));
    }
    // Long enough for a call that is delivered twice to show.
    std::thread::sleep(Duration::from_millis(500));
    let results = sorted(results()?);
    let received = sorted(server.rows("idc-receiver", "SELECT text FROM received")?);
    server.stop()?;

    let mut passed = true;
    for (what, got, expected) in [
        (
            "the receiver got",
            received,
            vec![json!(["one"]), json!(["three"]), json!(["two"])],
        ),
        (
            "the sender heard",
            results,
            vec![
                json!(["fail", "refused"]),
                json!(["one", ""]),
                json!(["three", ""]),
                json!(["two", ""]),
            ],
        ),
    ] {
        let as_expected = got == expected;
        passed &= as_expected;
        println!("{what} {}", Value::from(got));
        if !as_expected {
            println!("  FAILED  expected {}", Value::from(expected));
        }
    }
    println!(
        "SpacetimeDB {version}: {}",
        if passed { "ok" } else { "FAILED" }
    );
    Ok(passed)
}

fn sorted(mut rows: Vec<Value>) -> Vec<Value> {
    rows.sort_by_key(Value::to_string);
    rows
}

/// Everything but what an editor's build of the modules leaves in them.
fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(at(to))?;
    for entry in fs::read_dir(from).map_err(at(from))? {
        let name = entry.map_err(at(from))?.file_name();
        let (from, to) = (from.join(&name), to.join(&name));
        if !from.is_dir() {
            fs::copy(&from, &to).map_err(at(&from))?;
        } else if name != "target" && name != "remote_bindings" {
            copy_dir(&from, &to)?;
        }
    }
    Ok(())
}
