//! Makes published databases the zones of a world and gives each its collision. Only
//! the login that published them may do it. Used by the program `fill_collision` and the live tests.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use game_shared::collision::cooked::CookedWorld;
use game_shared::collision::CELL_MISSING;
use game_shared::world_grid::{cell_coord, cell_key};
use game_shared::zones::{self, area};
use glam::{IVec2, Vec3};
use spacetimedb_sdk::{DbContext, Error, Identity, Table};

use crate::module_bindings::{
    put_collision, use_world, ConfigTableAccess, DbConnection, WorldCell, Zone, ZoneTableAccess,
};

const TIMEOUT: Duration = Duration::from_secs(30);

type Answered = Result<(), String>;
type Answer = mpsc::Sender<Answered>;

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
            .on_connect_error(move |_, e, _| drop(refused.send(Err(e.to_string()))))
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
            .on_error(move |_, e| drop(failed.send(Err(e.to_string()))))
            .subscribe(["SELECT * FROM config", "SELECT * FROM zone"]);
        publisher.wait(&answer)?;
        let config = publisher.conn.db.config().iter().next();
        publisher.database = config.ok_or("the database has no config")?.database;
        Ok(publisher)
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
        self.call(|conn, answer| {
            conn.reducers.put_collision_then(bytes, move |_, result| {
                let result = result.unwrap_or_else(|e| Err(e.to_string()));
                drop(answer.send(result));
            })
        })
    }

    /// Makes the database one of `zones`, with its part of `collision`, which is the
    /// whole world's. The cells of that part have to be stored.
    pub fn use_world(&self, zones: Vec<Zone>, collision: Vec<WorldCell>) -> Result<(), String> {
        self.call(|conn, answer| {
            conn.reducers
                .use_world_then(zones, collision, move |_, result| {
                    let result = result.unwrap_or_else(|e| Err(e.to_string()));
                    drop(answer.send(result));
                })
        })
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
