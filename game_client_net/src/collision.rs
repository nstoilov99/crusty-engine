//! Gives a server the collision of its world. Only the login that published the
//! database may do it. Used by the program `fill_collision` and the live tests.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use game_shared::collision::cooked::CookedWorld;
use game_shared::collision::CELL_MISSING;
use spacetimedb_sdk::{DbContext, Error};

use crate::module_bindings::{put_collision, use_collision, DbConnection};

const TIMEOUT: Duration = Duration::from_secs(30);

type Answered = Result<(), String>;
type Answer = mpsc::Sender<Answered>;

/// A connection of the database's owner. It does not play.
pub struct Publisher {
    conn: DbConnection,
}

impl Publisher {
    pub fn connect(server: &str, database: &str, token: &str) -> Result<Self, String> {
        let (connected, answer) = mpsc::channel();
        let refused = connected.clone();
        let conn = DbConnection::builder()
            .with_uri(server)
            .with_database_name(database)
            .with_token(Some(token))
            .on_connect(move |_, _, _| drop(connected.send(Ok(()))))
            .on_connect_error(move |_, e, _| drop(refused.send(Err(e.to_string()))))
            .build()
            .map_err(|e| format!("connect to {server}: {e}"))?;
        let publisher = Self { conn };
        publisher.wait(&answer)?;
        Ok(publisher)
    }

    /// Stores one cell for a later [`Self::use_cells`].
    pub fn put(&self, bytes: Vec<u8>) -> Result<(), String> {
        self.call(|conn, answer| {
            conn.reducers.put_collision_then(bytes, move |_, result| {
                let result = result.unwrap_or_else(|e| Err(e.to_string()));
                drop(answer.send(result));
            })
        })
    }

    /// Switches to these cells. All of them have to be stored.
    pub fn use_cells(&self, world_hash: u64, cells: Vec<u64>) -> Result<(), String> {
        self.call(|conn, answer| {
            conn.reducers
                .use_collision_then(world_hash, cells, move |_, result| {
                    let result = result.unwrap_or_else(|e| Err(e.to_string()));
                    drop(answer.send(result));
                })
        })
    }

    /// Brings the server to this world and returns whether anything had to be
    /// sent. If a cell is missing it sends all of them, and the server skips
    /// those it has.
    pub fn fill(&self, world: &CookedWorld) -> Result<bool, String> {
        let cells = world.cell_hashes();
        match self.use_cells(world.hash, cells.clone()) {
            Ok(()) => return Ok(false),
            Err(e) if e.starts_with(CELL_MISSING) => {}
            Err(e) => return Err(e),
        }
        // One after the other: each waits for its turn between two ticks.
        for cell in &world.cells {
            self.put(cell.clone())?;
        }
        self.use_cells(world.hash, cells)?;
        Ok(true)
    }

    /// Sends a call and waits for what it answers.
    fn call(&self, send: impl FnOnce(&DbConnection, Answer) -> Result<(), Error>) -> Answered {
        let (sender, answer) = mpsc::channel();
        send(&self.conn, sender).map_err(|e| e.to_string())?;
        self.wait(&answer)
    }

    fn wait(&self, answer: &mpsc::Receiver<Answered>) -> Answered {
        let started = Instant::now();
        loop {
            let alive = self.conn.frame_tick();
            if let Ok(answer) = answer.try_recv() {
                return answer;
            }
            alive.map_err(|e| format!("the connection ended: {e}"))?;
            if started.elapsed() > TIMEOUT {
                return Err(format!("no answer in {} s", TIMEOUT.as_secs()));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        let _ = self.conn.disconnect();
    }
}
