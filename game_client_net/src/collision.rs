//! Makes published databases the zones of a world and gives each its collision and its
//! abilities. Only the login that published them may do it. Used by the program `fill_collision` and the live tests.

use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use game_shared::collision::cooked::CookedWorld;
use game_shared::collision::CELL_MISSING;
use game_shared::combat::Abilities;
use game_shared::world_grid::{cell_coord, cell_key};
use game_shared::zones::{self, area};
use glam::{IVec2, Vec3};
use spacetimedb_sdk::{DbContext, Error, Identity, Table};

use crate::module_bindings::{
    publish_abilities, put_collision, use_world, Config, ConfigTableAccess, DbConnection,
    WorldCell, Zone, ZoneTableAccess,
};

const TIMEOUT: Duration = Duration::from_secs(30);

type Answered = Result<(), Failed>;
type Answer = mpsc::Sender<Answered>;

/// Why a call did not succeed.
enum Failed {
    /// The server says why, and nothing has changed.
    Refused(String),
    /// Whether the server did it is not known.
    Lost(String),
}

impl From<Failed> for String {
    fn from(failed: Failed) -> Self {
        match failed {
            Failed::Refused(e) | Failed::Lost(e) => e,
        }
    }
}

/// What a reducer answered, from what the library makes of it: an error of its own can also be
/// one after the change.
fn answered(result: Result<Result<(), String>, impl ToString>) -> Answered {
    let answer = result.map_err(|e| Failed::Lost(e.to_string()))?;
    answer.map_err(Failed::Refused)
}

/// A connection of the database's owner. It does not play.
pub struct Publisher {
    conn: DbConnection,
    database: Identity,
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
            .on_connect_error(move |_, e, _| drop(refused.send(Err(Failed::Lost(e.to_string())))))
            .build()
            .map_err(|e| format!("connect to {server}: {e}"))?;
        let mut publisher = Self {
            conn,
            database: Identity::ZERO,
        };
        publisher.wait(&answer)?;
        let (applied, answer) = mpsc::channel();
        let failed = applied.clone();
        let conn = &publisher.conn;
        conn.subscription_builder()
            .on_applied(move |_| drop(applied.send(Ok(()))))
            .on_error(move |_, e| drop(failed.send(Err(Failed::Lost(e.to_string())))))
            .subscribe(["SELECT * FROM config", "SELECT * FROM zone"]);
        publisher.wait(&answer)?;
        publisher.database = publisher.config()?.database;
        Ok(publisher)
    }

    fn config(&self) -> Result<Config, String> {
        let config = self.conn.db.config().iter().next();
        config.ok_or("the database has no config".into())
    }

    /// What the table `zone` calls this database.
    pub fn database(&self) -> Identity {
        self.database
    }

    /// Whether this database, as one of the world `zones`, may get them: it is of no other
    /// world, and what it knows of this one goes on.
    pub fn check_change(&self, zones: &[zones::Zone]) -> Result<(), String> {
        let was: Vec<_> = self.conn.db.zone().iter().map(|row| zone(&row)).collect();
        zones::check_change(&was, zones)
    }

    /// Stores one cell for a later [`Self::use_world`].
    pub fn put(&self, bytes: Vec<u8>) -> Result<(), String> {
        Ok(self.call(|conn, answer| {
            conn.reducers.put_collision_then(bytes, move |_, result| {
                drop(answer.send(answered(result)));
            })
        })?)
    }

    /// Makes the database one of `zones`, with its part of `collision`, which is the
    /// whole world's. The cells of that part have to be stored.
    pub fn use_world(&self, zones: Vec<Zone>, collision: Vec<WorldCell>) -> Result<(), String> {
        Ok(self.call(|conn, answer| {
            conn.reducers
                .use_world_then(zones, collision, move |_, result| {
                    drop(answer.send(answered(result)));
                })
        })?)
    }

    /// Brings the database to this world and returns whether any cell had to be
    /// sent. If one is missing it sends all of the zone's area, and the server
    /// skips those it has.
    pub fn fill(&self, zones: &[Zone], world: &CookedWorld) -> Result<bool, String> {
        let cells = world_cells(world);
        match self.use_world(zones.to_vec(), cells.clone()) {
            Ok(()) => return Ok(false),
            Err(e) if e.starts_with(CELL_MISSING) => {}
            Err(e) => return Err(e),
        }
        let own = zones.iter().find(|zone| zone.database == self.database);
        let own = own.ok_or("this database is none of the zones")?;
        let own: Vec<IVec2> = own.cells.iter().map(|cell| cell_coord(*cell)).collect();
        let area = area(&own);
        // One after the other: each waits for its turn between two ticks.
        for cell in &world.cells {
            if area.contains(&cell.chunk.coord.into()) {
                self.put(cell.bytes.clone())?;
            }
        }
        self.use_world(zones.to_vec(), cells)?;
        Ok(true)
    }

    /// The hash of the abilities that the database has.
    pub fn abilities(&self) -> Result<u64, String> {
        Ok(self.config()?.abilities_hash)
    }

    /// Sends the text of a table of abilities, which this program has not checked.
    pub fn put_abilities(&self, text: String) -> Result<(), String> {
        Ok(self.send_abilities(text)?)
    }

    fn send_abilities(&self, text: String) -> Answered {
        self.call(|conn, answer| {
            conn.reducers
                .publish_abilities_then(text, move |_, result| {
                    drop(answer.send(answered(result)));
                })
        })
    }

    /// Sends a call and waits for what it answers.
    fn call(&self, send: impl FnOnce(&DbConnection, Answer) -> Result<(), Error>) -> Answered {
        let (sender, answer) = mpsc::channel();
        send(&self.conn, sender).map_err(|e| Failed::Lost(e.to_string()))?;
        self.wait(&answer)
    }

    fn wait(&self, answer: &mpsc::Receiver<Answered>) -> Answered {
        let started = Instant::now();
        loop {
            let alive = self.conn.frame_tick();
            if let Ok(answer) = answer.try_recv() {
                return answer;
            }
            alive.map_err(|e| Failed::Lost(format!("the connection ended: {e}")))?;
            if started.elapsed() > TIMEOUT {
                let secs = TIMEOUT.as_secs();
                return Err(Failed::Lost(format!("no answer in {secs} s")));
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

/// The table of abilities as it is published: checked here, and checked again by the server.
pub struct AbilityFile {
    text: String,
    hash: u64,
    /// The keys of those that the game has and the table does not.
    pub taken_away: Vec<&'static str>,
}

impl AbilityFile {
    pub fn read(path: &Path) -> Result<Self, String> {
        let at = |e: String| format!("{}: {e}", path.display());
        let text = std::fs::read_to_string(path).map_err(|e| at(e.to_string()))?;
        Self::parse(text).map_err(at)
    }

    /// The error has a line for each mistake.
    pub fn parse(text: String) -> Result<Self, String> {
        let abilities = Abilities::read(&text).map_err(|mistakes| {
            let mistakes: Vec<_> = mistakes.iter().map(ToString::to_string).collect();
            mistakes.join("\n")
        })?;
        Ok(Self {
            hash: abilities.hash,
            taken_away: abilities.taken_away().collect(),
            text,
        })
    }

    pub fn hash(&self) -> u64 {
        self.hash
    }

    /// Gives a database these abilities and returns whether it had others. If the answer
    /// does not arrive, it connects again and looks whether the server did it.
    pub fn publish(&self, server: &str, database: &str, token: &str) -> Result<bool, String> {
        let had = |publisher: &Publisher| Ok::<_, String>(publisher.abilities()? == self.hash);
        let publisher = Publisher::connect(server, database, token)?;
        if had(&publisher)? {
            return Ok(false);
        }
        match publisher.send_abilities(self.text.clone()) {
            Ok(()) if had(&publisher)? => Ok(true),
            Ok(()) => Err("the server reads this table as another one. Publish its module".into()),
            Err(Failed::Refused(e)) => Err(e),
            Err(Failed::Lost(e)) => {
                let again = Publisher::connect(server, database, token);
                let again = again.map_err(|again| {
                    format!("{e}, and then: {again}. Whether it has the new abilities is not known")
                })?;
                match had(&again)? {
                    true => Ok(true),
                    false => Err(format!(
                        "{e}. It does not have the new abilities. Do it again"
                    )),
                }
            }
        }
    }
}

/// The world's cells as the server wants them.
pub fn world_cells(world: &CookedWorld) -> Vec<WorldCell> {
    let cells = world.cells.iter().map(|cell| WorldCell {
        cell_id: cell_key(cell.chunk.coord.into()),
        content_hash: cell.chunk.content_hash,
    });
    cells.collect()
}

fn zone(row: &Zone) -> zones::Zone {
    zones::Zone {
        id: row.zone_id,
        database: row.database_name.clone(),
        cells: row.cells.iter().map(|cell| cell_coord(*cell)).collect(),
        spawn_point: Vec3::new(row.spawn_x, row.spawn_y, row.spawn_z),
    }
}

/// The rows of the table `zone`, which every zone gets.
pub fn zone_rows(zones: &[(zones::Zone, Publisher)]) -> Vec<Zone> {
    let rows = zones.iter().map(|(zone, database)| Zone {
        zone_id: zone.id,
        database: database.database(),
        database_name: zone.database.clone(),
        cells: zone.cells.iter().map(|cell| cell_key(*cell)).collect(),
        spawn_x: zone.spawn_point.x,
        spawn_y: zone.spawn_point.y,
        spawn_z: zone.spawn_point.z,
    });
    rows.collect()
}
