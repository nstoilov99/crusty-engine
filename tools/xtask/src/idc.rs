//! `cargo xtask idc-check`: one database calls another, asynchronously.
//!
//! M17 (many server shards) rests on this feature of SpacetimeDB. The check
//! publishes two small modules (`server/idc_check`) to a throwaway server,
//! queues calls in the sender and waits until the receiver has them and the
//! sender has every result, a refused call's error among them.

use std::fs;
use std::net::{Ipv4Addr, TcpListener};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::at;
use crate::project::target_dir;
use crate::spacetime::{Server, check_cli, run as run_cli};

/// The receiver refuses the last one.
const CALLS: [&str; 4] = ["one", "two", "three", "fail"];

/// Delivery takes milliseconds.
const TIMEOUT: Duration = Duration::from_secs(20);

/// Stops the server however the check ends.
struct Running(Server);

impl Drop for Running {
    fn drop(&mut self) {
        if let Err(e) = self.0.stop() {
            eprintln!("{e}");
        }
    }
}

pub fn run(args: &[String]) -> Result<bool, String> {
    if let Some(unknown) = args.first() {
        return Err(format!("idc-check takes no argument, got '{unknown}'"));
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let version = check_cli(&root)?;
    let modules = root.join("server/idc_check");
    let dir = target_dir(&root)?.join("idc-check");
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(at(&dir))?;
    }
    let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .map_err(|e| format!("no free port: {e}"))?
        .port();
    let server = Running(Server::new(dir, port));
    let server = &server.0;
    server.start(true)?;

    // Writes sender/src/remote_bindings, as spacetime.json says.
    let mut generate = server.cli();
    generate.current_dir(&modules);
    run_cli(generate.args(["generate", "idc-sender", "--yes"]))?;
    let receiver = server.publish(&modules.join("receiver"), "idc-receiver", false)?;
    server.publish(&modules.join("sender"), "idc-sender", false)?;
    for text in CALLS {
        let args = [format!("\"0x{receiver}\""), format!("\"{text}\"")];
        server.call("idc-sender", "send", &args)?;
    }

    let count = |database: &str, rows: &str| {
        server.number(database, &format!("SELECT COUNT(*) AS n FROM {rows}"))
    };
    let started = Instant::now();
    while (count("idc-sender", "result_log")? as usize) < CALLS.len() {
        if started.elapsed() > TIMEOUT {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let received = count("idc-receiver", "received")?;
    let accepted = count("idc-sender", "result_log WHERE ok = true")?;
    let refused = count("idc-sender", "result_log WHERE ok = false")?;
    println!(
        "SpacetimeDB {version}: {} calls sent, {received} received, {accepted} results ok, \
         {refused} refused.",
        CALLS.len()
    );
    let passed = (received, accepted, refused) == (3, 3, 1);
    println!(
        "{}",
        if passed {
            "ok"
        } else {
            "FAILED: expected 3, 3 and 1"
        }
    );
    Ok(passed)
}
