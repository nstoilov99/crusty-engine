//! `cargo xtask idc-check`: one database calls another, asynchronously.
//!
//! M17 (many server shards) rests on this feature of SpacetimeDB. The check
//! publishes two small modules (`server/idc_check`) to a throwaway server,
//! queues calls in the sender, and compares what the receiver got and what
//! came back to the sender, a refused call's error included. Then it queues
//! many at once: they have to arrive, and be answered, once each and in order.

use std::fs;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::at;
use crate::project::{root, target_dir};
use crate::spacetime::{Server, check_cli, identity};

/// The receiver refuses the last one.
const CALLS: [&str; 4] = ["one", "two", "three", "fail"];

/// Queued in one transaction. More than the 16 that may be under way at once.
const BURST: usize = 50;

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
    server.generate(dir, "idc-sender")?;
    let published = server.publish(&dir.join("receiver"), "idc-receiver")?;
    let receiver =
        identity(&published).ok_or_else(|| format!("publish named no identity:\n{published}"))?;
    server.publish(&dir.join("sender"), "idc-sender")?;
    for text in CALLS {
        let args = [format!("\"0x{receiver}\""), format!("\"{text}\"")];
        server.call("idc-sender", "send", &args)?;
    }

    let wait_for = |answers: usize| -> Result<(), String> {
        let started = Instant::now();
        let all = "SELECT id FROM result_log";
        while server.rows("idc-sender", all)?.len() < answers && started.elapsed() < TIMEOUT {
            std::thread::sleep(Duration::from_millis(100));
        }
        // Long enough for a call that is delivered twice to show.
        std::thread::sleep(Duration::from_millis(500));
        Ok(())
    };
    wait_for(CALLS.len())?;
    let results = sorted(server.rows("idc-sender", "SELECT text, error FROM result_log")?);
    let received = sorted(server.rows("idc-receiver", "SELECT text FROM received")?);

    let args = [format!("\"0x{receiver}\""), BURST.to_string()];
    server.call("idc-sender", "send_burst", &args)?;
    wait_for(CALLS.len() + BURST)?;
    let arrived = server.rows("idc-receiver", "SELECT id, text, at_micros FROM received")?;
    let arrived = burst(arrived, received.len());
    let answered = server.rows("idc-sender", "SELECT id, text, error FROM result_log")?;
    let answered = burst(answered, results.len());
    let queued = server.rows("idc-sender", "SELECT at_micros FROM burst")?;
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
    let refused = answered.iter().find(|row| row[2] != json!(""));
    if let Some(row) = refused {
        passed = false;
        println!("FAILED  a call queued with {BURST} others was refused: {row}");
    }
    for (what, rows) in [("arrived", &arrived), ("were answered", &answered)] {
        let in_order = rows.len() == BURST
            && (rows.iter().enumerate()).all(|(n, row)| row[1] == json!(n.to_string()));
        passed &= in_order;
        if in_order {
            println!("{BURST} calls queued at once {what} once each and in order");
        } else {
            let texts: Vec<_> = rows.iter().map(|row| row[1].clone()).collect();
            println!(
                "FAILED  {BURST} calls queued at once {what} as {}",
                Value::from(texts)
            );
        }
    }
    let queued = queued.first().and_then(|row| row[0].as_i64());
    let last = arrived.last().and_then(|row| row[2].as_i64());
    if let (Some(queued), Some(last)) = (queued, last) {
        let ms = (last - queued) / 1000;
        println!("the last arrived {ms} ms after they were queued");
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

/// The rows by their `id`, the first column, without the `earlier` ones.
fn burst(mut rows: Vec<Value>, earlier: usize) -> Vec<Value> {
    rows.sort_by_key(|row| row[0].as_u64());
    rows.split_off(earlier.min(rows.len()))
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
