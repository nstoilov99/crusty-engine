//! A world on a server: one database, or one for each zone of the world manifest. What
//! there is of it, whether it can go on, how it is published, and the program
//! `fill_collision` of `game_client_net`, which gives it its zones, collision and abilities.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::at;
use crate::process::{stop, wait};
use crate::project::{build_tool, root};
use crate::spacetime::Server;

const KEEP_OR_WIPE: &str = "To keep its players, publish under another --module name; to delete \
                            them, add --wipe";

const OTHER: &str = "Take another --module name, or give that world's name";

/// 5 MB over a home connection; the program gives up on a silent server by
/// itself.
const TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// How many databases a world has: one, or one for each zone in its manifest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Division {
    One,
    Many,
}

impl Division {
    pub fn by_flag(zones: bool) -> Self {
        match zones {
            true => Self::Many,
            false => Self::One,
        }
    }
}

/// A database of a world: the number of its zone, and the ids of the zone's cells.
#[derive(Debug, Clone, PartialEq)]
pub struct Database {
    pub id: u64,
    pub name: String,
    pub cells: Vec<u64>,
}

/// The built program and the world it makes. Build it before the publish: a mistake in it,
/// in the world manifest, in the cooked files or in the table of abilities must not leave
/// a server without them.
pub struct Filler {
    program: PathBuf,
    division: Division,
    /// With the world and the abilities.
    content: PathBuf,
    world: String,
    databases: Vec<Database>,
    /// The same as the program wrote it, which compares it before it fills them.
    listed: String,
}

impl Filler {
    pub fn build(release: bool, division: Division, world: &str) -> Result<Self, String> {
        Self::built(release, division, world, None)
    }

    /// Only for [`publish_data`], which needs no collision, and does not look whether it is
    /// right.
    pub fn for_data(division: Division, world: &str, content: &Path) -> Result<Self, String> {
        Self::built(false, division, world, Some(content))
    }

    fn built(
        release: bool,
        division: Division,
        world: &str,
        only_data_of: Option<&Path>,
    ) -> Result<Self, String> {
        let filler = Self {
            program: build_tool("game_client_net", "fill_collision", release)?,
            division,
            content: only_data_of.map_or_else(|| root().join("content"), Path::to_path_buf),
            world: world.to_string(),
            databases: Vec::new(),
            listed: String::new(),
        };
        let mut command = filler.command();
        command.args(["--databases", world]);
        command.args(only_data_of.map(|_| "--data"));
        command.arg(&filler.content).stderr(Stdio::inherit());
        let output = command.output().map_err(|e| filler.failed(e))?;
        if !output.status.success() {
            return Err("nothing was published, see above".into());
        }
        let listed = String::from_utf8_lossy(&output.stdout).into_owned();
        let line = |line: &str| {
            let mut words = line.split_whitespace();
            Some(Database {
                id: words.next()?.parse().ok()?,
                name: words.next()?.to_string(),
                cells: words.map(|cell| cell.parse().ok()).collect::<Option<_>>()?,
            })
        };
        let databases: Option<_> = listed.lines().map(line).collect();
        let databases = databases.ok_or_else(|| filler.failed(format!("printed '{listed}'")))?;
        Ok(Self {
            databases,
            listed,
            ..filler
        })
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args((self.division == Division::Many).then_some("--zones"));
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

    /// `spacetime` knows the login that owns the databases.
    pub fn fill(&self, spacetime: Command, url: &str) -> Result<(), String> {
        let mut command = self.command();
        command.args([url, &self.world]);
        match self.send(command, spacetime, &self.listed)? {
            true => Ok(()),
            false => Err(format!(
                "'{}' is not filled, see above. A database lets nobody in before it has been \
                 filled once",
                self.world
            )),
        }
    }

    /// Gives only the abilities to these databases, and returns whether all have them.
    fn fill_abilities(
        &self,
        spacetime: Command,
        url: &str,
        databases: &[String],
    ) -> Result<bool, String> {
        let mut command = Command::new(&self.program);
        command.args(["--abilities", url]);
        self.send(command, spacetime, &(databases.join("\n") + "\n"))
    }

    /// Runs the program with the login and `input`, and returns whether it succeeded.
    fn send(&self, mut command: Command, spacetime: Command, input: &str) -> Result<bool, String> {
        let login = login(spacetime)?;
        command.arg(&self.content).stdin(Stdio::piped());
        let mut child = command.spawn().map_err(|e| self.failed(e))?;
        // Closed at the end of the statement. If the program has ended
        // already, its status says more than this error.
        let _ = child
            .stdin
            .take()
            .map(|mut to| write!(to, "{login}\n{input}"));
        match wait(&mut child, TIMEOUT)? {
            Some(status) => Ok(status.success()),
            None => {
                stop(&mut child);
                Err(self.failed(format!("stopped after {} s", TIMEOUT.as_secs())))
            }
        }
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

/// The protocol that clients of this checkout speak. Read from the source:
/// depending on `game_shared` would make xtask build the physics library.
fn client_protocol(root: &Path) -> Result<u32, String> {
    let schema = root.join("game_shared/src/net/schema.rs");
    let text = fs::read_to_string(&schema).map_err(at(&schema))?;
    text.split_once("pub const PROTOCOL_VERSION: u32 = ")
        .and_then(|(_, rest)| rest.split(';').next()?.parse().ok())
        .ok_or_else(|| format!("{}: no PROTOCOL_VERSION", schema.display()))
}

/// What there is on the server under the name of a database.
#[derive(Debug)]
pub struct Found {
    pub name: String,
    /// The databases of its world, `None` if it is from before there were zones.
    /// Empty: its publisher did not finish.
    pub zones: Option<Vec<Database>>,
}

/// The rows that a query returns, by the database and the query.
type Ask<'a> = &'a dyn Fn(&str, &str) -> Result<Vec<serde_json::Value>, String>;

/// Which of the names has a database.
pub fn find(ask: Ask, name: &str) -> Result<Option<Found>, String> {
    let found = |zones| {
        let name = name.to_string();
        Ok(Some(Found { name, zones }))
    };
    let rows = match ask(name, "SELECT zone_id, database_name, cells FROM zone") {
        Ok(rows) => rows,
        // As the CLI says it, of a name that never was one and of a deleted database.
        // Anything else must not pass for a new one.
        Err(e) if e.contains("failed to find database") || e.contains("No such database") => {
            return Ok(None);
        }
        Err(e) if e.contains("no such table: `zone`") => return found(None),
        Err(e) => return Err(e),
    };
    let zone = |row: &serde_json::Value| {
        let cells = row[2].as_array()?.iter().map(|cell| cell.as_u64());
        Some(Database {
            id: row[0].as_u64()?,
            name: row[1].as_str()?.to_string(),
            cells: cells.collect::<Option<_>>()?,
        })
    };
    let zones: Option<_> = rows.iter().map(zone).collect();
    found(Some(zones.ok_or_else(|| {
        format!("the zones of '{name}' are {rows:?}")
    })?))
}

/// All that is on the server of the world `world`, which is to have the databases `new`,
/// also what it will not have any more. An error if some of it is another world's.
pub fn find_world(ask: Ask, world: &str, new: &[Database]) -> Result<Vec<Found>, String> {
    let looked = look(ask, world, new)?.into_iter();
    let found = looked.filter_map(|(_, found)| found.transpose());
    let found: Vec<Found> = found.collect::<Result<_, _>>()?;
    check_world(world, &found)?;
    Ok(found)
}

/// The names of the databases that a world has or is to have, and what each of them is.
type Look = Vec<(String, Result<Option<Found>, String>)>;

/// The same for each database by itself, whatever another one answers.
fn look(ask: Ask, world: &str, new: &[Database]) -> Result<Look, String> {
    // A zone does not know that it is one until its publisher has finished, but its
    // start zone does.
    if let Some(start) = start_of(world)
        && let Some(Found { zones, .. }) = find(ask, start)?
        && zones.iter().flatten().any(|zone| zone.name == world)
    {
        return Err(format!(
            "the database '{world}' belongs to the world '{start}'.\n  {OTHER}"
        ));
    }
    let mut names: Vec<String> = new.iter().map(|d| d.name.clone()).collect();
    let mut looked = Look::new();
    while let Some(name) = names.get(looked.len()).cloned() {
        let found = find(ask, &name);
        for zone in found
            .iter()
            .flatten()
            .flat_map(|found| found.zones.iter().flatten())
        {
            if !names.contains(&zone.name) {
                names.push(zone.name.clone());
            }
        }
        looked.push((name, found));
    }
    Ok(looked)
}

/// The world that a database would be a zone of by its name: `w` for `w-1`.
fn start_of(name: &str) -> Option<&str> {
    let (start, number) = name.rsplit_once('-')?;
    number.bytes().all(|b| b.is_ascii_digit()).then_some(start)
}

/// Whether the databases that were found are all of one world, and that world is
/// `world`. Not even a wipe may touch another one.
fn check_world(world: &str, found: &[Found]) -> Result<(), String> {
    for Found { name, zones } in found {
        let of = match zones {
            Some(zones) => zones.iter().find(|zone| zone.id == 0),
            None if name == world => None,
            None => {
                return Err(format!(
                    "the database '{name}' is no zone of '{world}'.\n  {OTHER}"
                ));
            }
        };
        if let Some(start) = of
            && start.name != world
        {
            return Err(format!(
                "the database '{name}' belongs to the world '{}'.\n  {OTHER}",
                start.name
            ));
        }
    }
    Ok(())
}

/// Whether the world that was found can go on with the databases `new`. The server checks
/// the same (`game_shared::zones::check_change`), but only after the publish.
fn check_change(world: &str, found: &[Found], new: &[Database]) -> Result<(), String> {
    let refused = |why: String| Err(format!("{why}.\n  {KEEP_OR_WIPE}"));
    let zones = |found: &Found| found.zones.clone().unwrap_or_default();
    let start = found.iter().find(|found| found.name == world);
    let started = start.is_some_and(|start| !zones(start).is_empty());
    for old in found {
        if !started && !zones(old).is_empty() {
            let name = &old.name;
            return refused(format!(
                "'{name}' is left of a world without its start zone"
            ));
        }
        for was in zones(old) {
            let Database { id, name, cells } = &was;
            let goes_on = new.iter().any(|new| {
                (new.id, &new.name) == (*id, name)
                    && cells.iter().all(|cell| new.cells.contains(cell))
            });
            if !goes_on {
                return refused(format!("zone {id} ('{name}') would be gone or lose a cell"));
            }
            if !found.iter().any(|found| found.name == *name) {
                return refused(format!("the database '{name}' of zone {id} is gone"));
            }
        }
    }
    Ok(())
}

/// Whether clients of this checkout can use a database. `init` runs on the first publish
/// only, so an older one would run this module and still name its old protocol.
pub fn check_protocol(ask: Ask, database: &str) -> Result<(), String> {
    let spoken = client_protocol(root())?;
    let rows = ask(database, "SELECT protocol_version FROM config")?;
    let found = rows.first().map(|row| row[0].to_string());
    let found = found.unwrap_or_else(|| "unknown".into());
    if found == spoken.to_string() {
        return Ok(());
    }
    Err(format!(
        "the database '{database}' is of protocol {found} and clients of this checkout \
         speak {spoken}"
    ))
}

/// The databases of a world that can get new abilities, and why the others cannot. Also one
/// that the world manifest does not have any more is of the world.
fn ready_for_data(
    ask: Ask,
    world: &str,
    new: &[Database],
) -> Result<(Vec<String>, Vec<String>), String> {
    let (mut found, mut errors) = (Vec::new(), Vec::new());
    for (name, there) in look(ask, world, new)? {
        match there {
            Ok(Some(database)) => found.push(database),
            Ok(None) => errors.push(format!("there is no database '{name}' on the server")),
            Err(e) => errors.push(format!("'{name}': {e}")),
        }
    }
    check_world(world, &found)?;
    let mut ready = Vec::new();
    for Found { name, .. } in found {
        match check_protocol(ask, &name) {
            Ok(()) => ready.push(name),
            Err(e) => errors.push(format!("{e}. It needs the server module of this checkout")),
        }
    }
    Ok((ready, errors))
}

/// Gives the abilities of the filler's folder to each database of the filler's world, and nothing
/// else. Goes on after one that fails.
pub fn publish_data(
    ask: Ask,
    spacetime: Command,
    url: &str,
    filler: &Filler,
) -> Result<(), String> {
    let (ready, mut errors) = ready_for_data(ask, filler.world(), filler.databases())?;
    if !ready.is_empty() && !filler.fill_abilities(spacetime, url, &ready)? {
        errors.push("some did not take them, see above".into());
    }
    match errors.is_empty() {
        true => Ok(()),
        false => Err(format!(
            "{}\nThis can be run again, and changes nothing where the abilities are new already",
            errors.join("\n")
        )),
    }
}

/// Publishes the filler's world, a database for each of its zones, and gives it its
/// collision and abilities.
pub fn publish(server: &Server, filler: &Filler, wipe: bool) -> Result<(), String> {
    let root = root();
    let (world, databases) = (filler.world(), filler.databases());
    let ask = |database: &str, query: &str| server.rows(database, query);
    let mut found = find_world(&ask, world, databases)?;
    if wipe {
        // The start zone last: until it is gone, it names the others. A wipe that was
        // interrupted is so noticed by the next publish.
        found.sort_by_key(|found| found.name == world);
        for Found { name, .. } in &found {
            server.delete(name)?;
            println!("deleted: {name}");
        }
    } else {
        for Found { name, .. } in &found {
            check_protocol(&ask, name).map_err(|e| format!("{e}.\n  {KEEP_OR_WIPE}"))?;
        }
        check_change(world, &found, databases)?;
    }

    for Database { name, .. } in databases {
        server.publish_to_terminal(&root.join("server/game_module"), name)?;
        // The build id has a reducer of its own, because `init` does not run again.
        server.call(name, "set_build_id", &[])?;
        check_protocol(&ask, name)?;
    }
    // A zone sleeps until somebody talks to it; this talks to each.
    filler.fill(server.cli(), &server.url())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By its name, the start zone or the one with that number.
    fn database(name: &str, cells: &[u64]) -> Database {
        let number = start_of(name).map_or("0", |start| &name[start.len() + 1..]);
        Database {
            id: number.parse().expect("a number"),
            name: name.into(),
            cells: cells.to_vec(),
        }
    }

    /// What is found of a world of these zones.
    fn found(names: &[&str], world: &[Database]) -> Vec<Found> {
        let found = |name: &&str| Found {
            name: name.to_string(),
            zones: Some(world.to_vec()),
        };
        names.iter().map(found).collect()
    }

    #[test]
    fn a_world_goes_on_only_whole() {
        let old = [database("w", &[1, 2]), database("w-1", &[3])];
        let both = found(&["w", "w-1"], &old);
        let change = |found: &[Found], new: &[Database]| check_change("w", found, new);
        assert_eq!(change(&[], &old), Ok(()), "the first time");
        assert_eq!(change(&both, &old), Ok(()));
        let grown = [
            database("w", &[2, 1, 9]),
            database("w-1", &[3]),
            database("w-2", &[4]),
        ];
        assert_eq!(change(&both, &grown), Ok(()));

        let refused = |found: &[Found], new: &[Database], why: &str| {
            let error = change(found, new).expect_err(why);
            assert!(error.contains(why) && error.contains("--wipe"), "{error}");
        };
        refused(&both, &[database("w", &[1, 2, 3])], "zone 1 ('w-1') would");
        let mut other = old.clone();
        other[1].id = 5;
        refused(&both, &other, "zone 1 ('w-1') would");
        let moved = [database("w", &[1]), database("w-1", &[2, 3])];
        refused(&both, &moved, "zone 0 ('w') would");
        // One zone becomes two, and the cells of the new one were in the old one.
        let one = [database("w", &[1, 2, 3])];
        refused(&found(&["w"], &one), &old, "zone 0 ('w') would");

        // Half a wipe, before and after the start zone was published again.
        refused(&found(&["w"], &old), &old, "'w-1' of zone 1 is gone");
        refused(&found(&["w-1"], &old), &old, "'w-1' is left");
        let mut again = found(&["w", "w-1"], &old);
        again[0].zones = Some(Vec::new());
        refused(&again, &old, "'w-1' is left");
        // Half a first publish.
        again[1].zones = Some(Vec::new());
        assert_eq!(change(&again, &old), Ok(()));
    }

    #[test]
    fn another_world_is_left_alone() {
        let old = [database("w", &[1]), database("w-1", &[2])];
        assert_eq!(check_world("w", &found(&["w", "w-1"], &old)), Ok(()));
        let error = check_world("w-1", &found(&["w-1"], &old)).expect_err("a zone of w");
        assert!(error.contains("belongs to the world 'w'"), "{error}");
        let mut start = database("w-1", &[1]);
        start.id = 0;
        let alone = found(&["w-1"], &[start]);
        let error = check_world("w", &alone).expect_err("a world by itself");
        assert!(error.contains("belongs to the world 'w-1'"), "{error}");

        // While `w` is filled: its zone does not know yet that it is one.
        let ask = |name: &str, _: &str| match name {
            "w" => Ok(vec![
                serde_json::json!([0, "w", [1]]),
                serde_json::json!([1, "w-1", [2]]),
            ]),
            "w-1" => Ok(Vec::new()),
            "w-7" => Err("Error: No such database.".into()),
            _ => Err(format!("Error: failed to find database `{name}`.")),
        };
        let error = find_world(&ask, "w-1", &[database("w-1", &[2])]).expect_err("taken");
        assert!(error.contains("belongs to the world 'w'"), "{error}");
        let whole = find_world(&ask, "w", &old).expect("one world");
        assert_eq!(check_change("w", &whole, &old), Ok(()), "done again");
        for free in ["w-7", "w-8"] {
            let none = find_world(&ask, free, &[database(free, &[1])]);
            assert_eq!(none.expect("no zone of w").len(), 0);
        }
        let error = find_world(&|_, _| Err("timeout".into()), "w", &old);
        assert_eq!(error.expect_err("no answer"), "timeout");

        let before_zones = |name: &str| {
            let name = name.to_string();
            [Found { name, zones: None }]
        };
        assert_eq!(check_world("w", &before_zones("w")), Ok(()));
        let error = check_world("w", &before_zones("w-1")).expect_err("some old world");
        assert!(error.contains("is no zone of 'w'"), "{error}");
    }

    #[test]
    fn a_database_of_an_older_protocol_is_refused() {
        let ours = client_protocol(root()).expect("found");
        assert!(ours >= 10);
        let of = |protocol: u32| {
            let ask = move |_: &str, _: &str| Ok(vec![serde_json::json!([protocol])]);
            check_protocol(&ask, "w")
        };
        assert_eq!(of(ours), Ok(()));
        let error = of(ours - 1).expect_err("older");
        assert!(error.contains("'w'"), "{error}");
    }

    #[test]
    fn data_goes_to_each_zone_that_can_take_it() {
        let ours = client_protocol(root()).expect("found");
        let ask = move |name: &str, query: &str| match (name, query.contains("protocol")) {
            ("w-1", _) => Err("timeout".into()),
            ("w-2", _) => Err("Error: No such database.".into()),
            ("w-3", true) => Ok(vec![serde_json::json!([ours - 1])]),
            (_, true) => Ok(vec![serde_json::json!([ours])]),
            // The last one is not in the manifest any more.
            _ => Ok(vec![
                serde_json::json!([0, "w", [1]]),
                serde_json::json!([4, "w-4", [2]]),
            ]),
        };
        let new = ["w", "w-1", "w-2", "w-3"].map(|name| database(name, &[1]));
        let (ready, errors) = ready_for_data(&ask, "w", &new).expect("one world");
        assert_eq!(ready, ["w", "w-4"]);
        assert_eq!(errors.len(), 3, "{errors:?}");
        for (error, (name, why)) in errors.iter().zip([
            ("w-1", "timeout"),
            ("w-2", "there is no database"),
            ("w-3", "is of protocol"),
        ]) {
            assert!(
                error.contains(&format!("'{name}'")) && error.contains(why),
                "{error}"
            );
        }
    }

    #[test]
    fn a_login_is_found_and_nothing_else_is_one() {
        let shown = "You are logged in as c200ab\n\
                     Your auth token (don't share this!) is aa.bb-b.c_c\n";
        assert_eq!(token(shown).as_deref(), Some("aa.bb-b.c_c"));
        let none = "You are not logged in. Run `spacetime login` to log in.";
        assert_eq!(token(none), None);
        assert_eq!(token("Your auth token is hidden"), None);
    }
}
