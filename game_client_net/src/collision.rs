//! Gives a server the collision of its world. Only the login that published the
//! database may do it. Used by the program `fill_collision` and the live tests.

use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use game_shared::collision::format::CollisionManifest;
use game_shared::collision::{manifest_hash, ChunkStore};
use game_shared::hash::fnv1a_64;
use spacetimedb_sdk::{DbContext, Error};

use crate::module_bindings::{put_collision, use_collision, DbConnection, ReducerEventContext};

const TIMEOUT: Duration = Duration::from_secs(30);

/// A cooked scene as the server stores it.
#[derive(Clone)]
pub struct CookedWorld {
    pub hash: u64,
    /// The bytes of each `.ccol` file.
    pub cells: Vec<Vec<u8>>,
}

impl CookedWorld {
    /// What the manifest in `dir` lists, so that a file that is gone is an
    /// error and not a hole in the world. Builds it once, as the server will.
    pub fn read(dir: &Path) -> Result<Self, String> {
        let read = |name: &str| {
            let path = dir.join(name);
            std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
        };
        let bytes = read("manifest.ron")?;
        let manifest: CollisionManifest = ron::de::from_bytes(&bytes)
            .map_err(|e| format!("{}: manifest.ron: {e}", dir.display()))?;
        let mut store = ChunkStore::new();
        let mut cells = Vec::with_capacity(manifest.chunks.len());
        for chunk in &manifest.chunks {
            let name = format!("{}_{}.ccol", chunk.coord[0], chunk.coord[1]);
            let cell = read(&name)?;
            if fnv1a_64(&cell) != chunk.content_hash {
                return Err(format!(
                    "{}: {name} is not what the manifest lists: cook the scene again",
                    dir.display()
                ));
            }
            let built = store.insert_chunk(&cell);
            built.map_err(|e| format!("{}: {name}: {e}", dir.display()))?;
            cells.push(cell);
        }
        if cells.is_empty() || store.len() != cells.len() {
            return Err(format!("{}: no cells, or two for one place", dir.display()));
        }
        Ok(Self {
            hash: manifest_hash(&bytes),
            cells,
        })
    }

    pub fn cell_hashes(&self) -> Vec<u64> {
        self.cells.iter().map(|cell| fnv1a_64(cell)).collect()
    }
}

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
        self.call(|conn, done| conn.reducers.put_collision_then(bytes, done))
    }

    /// Switches to these cells. All of them have to be stored.
    pub fn use_cells(&self, world_hash: u64, cells: Vec<u64>) -> Result<(), String> {
        self.call(|conn, done| conn.reducers.use_collision_then(world_hash, cells, done))
    }

    /// Brings the server to this world and returns whether anything had to be
    /// sent. After a fill that stopped halfway it stores only what is missing.
    pub fn fill(&self, world: &CookedWorld) -> Result<bool, String> {
        let cells = world.cell_hashes();
        if self.use_cells(world.hash, cells.clone()).is_ok() {
            return Ok(false);
        }
        // One after the other: each waits for its turn between two ticks.
        for cell in &world.cells {
            self.put(cell.clone())?;
        }
        self.use_cells(world.hash, cells)?;
        Ok(true)
    }

    fn call(
        &self,
        send: impl FnOnce(&DbConnection, Done) -> Result<(), Error>,
    ) -> Result<(), String> {
        let (sender, answer) = mpsc::channel();
        let done: Done = Box::new(move |_, result| {
            let result = result.unwrap_or_else(|e| Err(e.to_string()));
            drop(sender.send(result));
        });
        send(&self.conn, done).map_err(|e| e.to_string())?;
        self.wait(&answer)
    }

    fn wait(&self, answer: &mpsc::Receiver<Result<(), String>>) -> Result<(), String> {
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

type Done = Box<
    dyn FnOnce(
            &ReducerEventContext,
            Result<Result<(), String>, spacetimedb_sdk::__codegen::InternalError>,
        ) + Send,
>;

impl Drop for Publisher {
    fn drop(&mut self) {
        let _ = self.conn.disconnect();
    }
}
