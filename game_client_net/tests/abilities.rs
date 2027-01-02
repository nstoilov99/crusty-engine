//! The abilities change while people play. Run by `cargo xtask collision-check`, after
//! the server has got its collision and the abilities of the game.

mod common;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use common::{env, login, own_home, publisher, Player};
use game_client_net::fill_world::{AbilityFile, Publisher};
use game_client_net::module_bindings::{
    AbilityCooldownTableAccess, AbilityTableAccess, ActiveCastTableAccess, ConfigTableAccess,
    DbConnection, ProjectileTableAccess,
};
use game_client_net::SpacetimeNetClient;
use game_shared::combat::{
    micros, Abilities, Ability, AbilityKind, FIREBOLT, GCD_SECS, HEAL, NOVA,
};
use game_shared::table::Table;
use spacetimedb_sdk::{DbContext, Table as _, TableWithPrimaryKey};

const FILE: &str = include_str!("../../content/data/abilities.table");
/// Pinned: `game_shared/tests/tables.rs` has the same number, so the module makes the hash
/// that every other machine makes.
const HASH: u64 = 0x6ca7_259b_3721_f845;

type Rows = BTreeMap<String, Ability>;

fn text(rows: &Rows) -> String {
    Table::of(rows).write()
}

/// Start and end of a cooldown, by the server's clock.
type Cooldown = (i64, i64);

/// A connection that sees what the server writes.
struct Seen {
    conn: DbConnection,
    /// Writes to the abilities and to their hash.
    writes: Arc<AtomicU32>,
    cooldowns: Arc<Mutex<Vec<Cooldown>>>,
}

impl Seen {
    fn connect() -> Self {
        let (ready, answer) = mpsc::channel();
        let conn = DbConnection::builder()
            .with_uri(env("CHECK_SERVER"))
            .with_database_name(env("CHECK_DATABASE"))
            .on_connect(move |conn, _, _| {
                conn.subscription_builder()
                    .on_applied(move |_| ready.send(()).expect("somebody waits"))
                    .subscribe([
                        "SELECT * FROM config",
                        "SELECT * FROM ability",
                        "SELECT * FROM ability_cooldown",
                        "SELECT * FROM active_cast",
                        "SELECT * FROM projectile",
                    ]);
            })
            .build()
            .expect("connected");
        while answer.try_recv().is_err() {
            conn.frame_tick().expect("still connected");
            std::thread::sleep(Duration::from_millis(5));
        }
        let writes = Arc::new(AtomicU32::new(0));
        let count = || {
            let writes = writes.clone();
            move || _ = writes.fetch_add(1, Ordering::Relaxed)
        };
        let (a, b, c, d) = (count(), count(), count(), count());
        conn.db.ability().on_insert(move |_, _| a());
        conn.db.ability().on_update(move |_, _, _| b());
        conn.db.ability().on_delete(move |_, _| c());
        conn.db.config().on_update(move |_, _, _| d());
        let cooldowns = Arc::new(Mutex::new(Vec::new()));
        let (new, again) = (cooldowns.clone(), cooldowns.clone());
        conn.db.ability_cooldown().on_insert(move |_, row| {
            let times = (row.started_at_micros, row.ready_at_micros);
            new.lock().unwrap().push(times);
        });
        conn.db.ability_cooldown().on_update(move |_, _, row| {
            let times = (row.started_at_micros, row.ready_at_micros);
            again.lock().unwrap().push(times);
        });
        Self {
            conn,
            writes,
            cooldowns,
        }
    }

    fn hash(&self) -> u64 {
        let config = self.conn.db.config().iter().next();
        config.expect("a config").abilities_hash
    }

    fn writes(&self) -> u32 {
        self.writes.load(Ordering::Relaxed)
    }

    /// Every cooldown that has started, or was changed.
    fn cooldowns(&self) -> Vec<Cooldown> {
        self.cooldowns.lock().unwrap().clone()
    }

    fn is_casting(&self) -> bool {
        self.conn.db.active_cast().count() > 0
    }

    fn is_flying(&self) -> bool {
        self.conn.db.projectile().count() > 0
    }
}

/// Two who play, the owner, and what the server has.
struct Game {
    caster: Player,
    target: Player,
    owner: Publisher,
    seen: Seen,
}

impl Game {
    fn pump(&mut self) {
        for player in [&mut self.caster, &mut self.target] {
            player.pump();
            assert!(player.left.is_none(), "a client lost its connection");
        }
        self.seen.conn.frame_tick().expect("still connected");
        std::thread::sleep(Duration::from_millis(5));
    }

    /// Returns after how many seconds.
    fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let started = std::time::Instant::now();
        while !done(self) {
            assert!(started.elapsed() < Duration::from_secs(15), "not {what}");
            self.pump();
        }
    }

    fn rest(&mut self, seconds: f32) {
        let started = std::time::Instant::now();
        while started.elapsed().as_secs_f32() < seconds {
            self.pump();
        }
    }

    /// Until both who play have them.
    fn publish(&mut self, rows: &Rows) {
        self.owner.put_abilities(text(rows)).expect("published");
        let hash = Abilities::of(rows.clone()).expect("right").hash;
        self.wait("told of the abilities", |game| {
            let has = |p: &mut Player| p.client.abilities().is_some_and(|all| all.rows == *rows);
            has(&mut game.caster) && has(&mut game.target) && game.seen.hash() == hash
        });
    }

    /// The hit points of the target.
    fn hp(&self) -> f32 {
        let world = self.target.world.as_ref().expect("a snapshot");
        world.own_state().expect("in the world").hp
    }

    /// Whether the target is at that many now. It may only just have been told.
    fn is_hit_to(&mut self, hp: f32) {
        self.wait(&format!("at {hp} hit points"), |game| game.hp() <= hp);
        assert_eq!(self.hp(), hp);
    }

    fn cast(&mut self, id: u16) {
        let target = self.target.world.as_ref().and_then(|w| w.own_state());
        let target = target.expect("in the world").as_target();
        self.caster.client.cast_ability(id, Some(target));
    }

    /// Asks again and again for an ability, until it hits.
    fn cast_until_hit(&mut self, id: u16) {
        let hp = self.hp();
        self.wait("hit", |game| {
            game.cast(id);
            game.rest(0.05);
            game.hp() < hp
        });
    }

    /// When the last cast was, by the server's clock.
    fn last_cast(&self) -> i64 {
        let own = self.caster.client.own_combat().expect("in the world");
        own.gcd_until_us as i64 - micros(GCD_SECS) as i64
    }

    fn stand(&mut self, caster: [f32; 3], target: [f32; 3]) {
        self.caster.client.dev_teleport(caster);
        self.target.client.dev_teleport(target);
        self.caster.on_ground(0.0);
        self.target.on_ground(0.0);
    }
}

fn owner() -> Publisher {
    publisher(&env("CHECK_DATABASE"), &env("CHECK_LOGIN"))
}

fn game() -> Game {
    own_home();
    let enter = |name: &str| {
        let mut client = SpacetimeNetClient::new();
        client.set_net_id(name.to_string());
        Player::connect(client, &env("CHECK_DATABASE")).entered()
    };
    Game {
        caster: enter("caster"),
        target: enter("target"),
        owner: owner(),
        seen: Seen::connect(),
    }
}

/// Those of the file, with what the tests need: Nova costs nothing and takes one hit point,
/// so that only its cooldown counts, and the bolt flies for a second.
fn abilities() -> Rows {
    let mut rows = Abilities::read(FILE).expect("right").rows;
    let nova = rows.get_mut("nova").expect("there");
    (nova.mana_cost, nova.amount, nova.cooldown_secs) = (0.0, 1.0, 3.0);
    let bolt = rows.get_mut("firebolt").expect("there");
    (bolt.range_m, bolt.projectile_speed_mps) = (46.0, 50.0);
    (bolt.cast_secs, bolt.mana_cost, bolt.amount) = (0.6, 1.0, 5.0);
    rows
}

fn with(rows: &Rows, key: &str, change: impl FnOnce(&mut Ability)) -> Rows {
    let mut rows = rows.clone();
    change(rows.get_mut(key).expect("there"));
    rows
}

fn without(rows: &Rows, key: &str) -> Rows {
    let mut rows = rows.clone();
    rows.remove(key).expect("there");
    rows
}

#[test]
#[ignore = "cargo xtask collision-check"]
fn only_a_new_table_of_the_owner_is_written() {
    let mut game = game();
    assert_eq!(game.seen.hash(), HASH, "made by the module itself");
    for player in [&mut game.caster, &mut game.target] {
        let abilities = player.client.abilities().expect("with the config");
        assert_eq!(abilities.hash, HASH);
        assert_eq!(abilities.rows["nova"].cooldown_secs, 8.0);
    }

    game.owner.put_abilities(FILE.into()).expect("the same");
    let database = env("CHECK_DATABASE");
    let stranger = publisher(&database, &login(&database, "-caster"));
    let error = stranger.put_abilities(text(&abilities()));
    assert!(error.expect_err("a stranger").contains("only the owner"));

    let rows = Abilities::read(FILE).expect("right").rows;
    let mut unknown = rows.clone();
    unknown.insert("meteor".into(), rows["nova"].clone());
    let odd = FILE.replacen("mana_cost", "spirit: 3, mana_cost", 1);
    let wrong = [
        ("no table".into(), "line 1"),
        (text(&Rows::new()), "without an ability"),
        (odd, "does not know"),
        (text(&unknown), "no such ability"),
        (
            text(&with(&rows, "nova", |it| it.kind = AbilityKind::Strike)),
            "it is a NovaAoe",
        ),
        (text(&with(&rows, "nova", |it| it.slot = 1)), "slot"),
        (text(&with(&rows, "nova", |it| it.slot = 9)), "slot"),
        (
            text(&with(&rows, "nova", |it| it.cast_secs = 1.0)),
            "cast_secs",
        ),
        (
            text(&with(&rows, "heal", |it| it.cast_secs = 0.0)),
            "cast_secs",
        ),
        (
            text(&with(&rows, "strike", |it| it.range_m = 0.0)),
            "range_m",
        ),
        (
            text(&with(&rows, "firebolt", |it| it.projectile_speed_mps = 5.0)),
            "projectile_speed_mps",
        ),
        (
            text(&with(&rows, "nova", |it| it.amount = f32::NAN)),
            "amount",
        ),
    ];
    for (text, why) in wrong {
        let error = game.owner.put_abilities(text).expect_err(why);
        assert!(error.contains(why), "{error}");
    }
    game.rest(0.3);
    assert_eq!(game.seen.writes(), 0);
}

#[test]
#[ignore = "cargo xtask collision-check"]
fn a_cooldown_changes_while_people_play() {
    let mut game = game();
    game.stand([40.0, 40.0, 2.0], [43.0, 40.0, 2.0]);
    let three = abilities();
    game.publish(&three);
    let hp = game.hp();
    let secs = |(start, end): Cooldown| (end - start) as f32 / 1e6;

    // Asked for all the time, it comes every 3 s.
    game.cast_until_hit(NOVA.0);
    game.cast_until_hit(NOVA.0);
    assert_eq!(game.hp(), hp - 2.0);
    let cooldowns = game.seen.cooldowns();
    let [first, second] = cooldowns[..] else {
        panic!("{cooldowns:?}");
    };
    assert_eq!((secs(first), secs(second)), (3.0, 3.0));
    assert!(second.0 >= first.1, "{cooldowns:?}");
    assert!(second.0 - first.1 < 300_000, "{cooldowns:?}");

    // One that runs ends when it would have, though there is none any more.
    game.publish(&with(&three, "nova", |it| it.cooldown_secs = 0.0));
    game.cast_until_hit(NOVA.0);
    assert!(game.last_cast() >= second.1);
    game.cast_until_hit(NOVA.0);
    assert_eq!(
        game.seen.cooldowns(),
        cooldowns,
        "nothing new, nothing changed"
    );

    // Taken away: nothing happens, and what runs stays as it is.
    game.publish(&three);
    game.cast_until_hit(NOVA.0);
    let cooldowns = game.seen.cooldowns();
    let hp = game.hp();
    game.publish(&without(&three, "nova"));
    let mut left = 0;
    for _ in 0..35 {
        game.cast(NOVA.0);
        game.rest(0.1);
        left += game.seen.conn.db.ability_cooldown().count();
    }
    assert!(left > 20, "the cooldown went with the ability");
    assert_eq!(game.seen.conn.db.ability_cooldown().count(), 0);
    assert_eq!((game.hp(), game.seen.cooldowns()), (hp, cooldowns));

    // Its id cannot come back as something else.
    let other = with(&three, "nova", |it| {
        (it.kind, it.cast_secs, it.range_m) = (AbilityKind::Heal, 1.0, 0.0);
    });
    let error = game.owner.put_abilities(text(&other));
    let error = error.expect_err("another kind");
    assert!(error.contains("it is a NovaAoe"), "{error}");
    game.publish(&three);
    game.cast_until_hit(NOVA.0);
    game.owner.put_abilities(FILE.into()).expect("published");
}

#[test]
#[ignore = "cargo xtask collision-check"]
fn a_cast_and_a_bolt_end_by_the_newest_numbers() {
    let mut game = game();
    // No NPC walks between them.
    game.stand([40.0, 40.0, 2.0], [40.0, -5.0, 2.0]);
    // Long enough to publish in, on a busy machine too.
    let old = with(&abilities(), "firebolt", |it| it.cast_secs = 2.5);
    let mana = |game: &Game| game.caster.client.own_combat().expect("own rows").mana;
    let start = |game: &mut Game| {
        game.publish(&old);
        game.wait("full of mana", |game| mana(game) > 95.0);
        game.rest(1.6);
        game.cast(FIREBOLT.0);
        game.wait("casting", |game| game.seen.is_casting());
    };

    // Under way: it costs and hits by the new numbers, and takes the time it had.
    start(&mut game);
    let started = std::time::Instant::now();
    let hp = game.hp();
    game.publish(&with(&old, "firebolt", |it| {
        (it.mana_cost, it.amount, it.cast_secs) = (60.0, 7.0, 10.0);
    }));
    game.wait("flying", |game| game.seen.is_flying());
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(mana(&game) < 50.0, "{}", mana(&game));
    game.is_hit_to(hp - 7.0);

    // Taken away under way: it ends in nothing.
    start(&mut game);
    game.publish(&without(&old, "firebolt"));
    game.wait("at the end of the cast", |game| {
        assert!(!game.seen.is_flying());
        !game.seen.is_casting()
    });
    game.rest(0.3);
    assert!(!game.seen.is_flying() && mana(&game) > 95.0);

    // In the air.
    let hp = hp - 7.0;
    start(&mut game);
    game.wait("flying", |game| game.seen.is_flying());
    game.publish(&with(&old, "firebolt", |it| it.amount = 9.0));
    assert!(game.seen.is_flying(), "too late to say anything");
    game.is_hit_to(hp - 9.0);
    let hp = hp - 9.0;
    start(&mut game);
    game.wait("flying", |game| game.seen.is_flying());
    game.publish(&without(&old, "firebolt"));
    assert!(game.seen.is_flying(), "too late to say anything");
    game.wait("gone", |game| !game.seen.is_flying());
    game.rest(0.3);
    assert_eq!(game.hp(), hp);

    // The fastest one does not go past somebody who is near.
    game.stand([40.0, 40.0, 2.0], [40.0, 35.0, 2.0]);
    game.publish(&with(&old, "firebolt", |it| {
        // Faster than it is cast anew.
        (it.projectile_speed_mps, it.cast_secs) = (200.0, 0.6);
    }));
    game.cast_until_hit(FIREBOLT.0);
    assert_eq!(game.hp(), hp - 5.0);

    // Healing goes by the row too.
    game.publish(&with(&old, "heal", |it| {
        (it.amount, it.cast_secs, it.cooldown_secs) = (3.0, 0.1, 1.0);
    }));
    let own = game.caster.world.as_ref().and_then(|w| w.own_state());
    let own = own.expect("in the world").row.entity_id;
    game.caster.client.dev_damage(own, 50.0);
    // The bolts of just now started the cooldown of all.
    game.rest(GCD_SECS + 0.8);
    let hp = |game: &Game| game.caster.client.own_combat().expect("own rows").hp;
    game.wait("hurt", |game| hp(game) < 60.0);
    let before = hp(&game);
    game.caster.client.cast_ability(HEAL.0, None);
    game.wait("healed", |game| hp(game) > before);
    assert_eq!(hp(&game), before + 3.0);
    game.owner.put_abilities(FILE.into()).expect("published");
}

/// What becomes of the first table that goes through a [`proxy`].
#[derive(Clone, Copy, PartialEq)]
enum Cut {
    BeforeTheServer,
    BeforeTheAnswer,
}

/// Another address of the server, where the connection breaks at the first table. Counts the
/// tables.
fn proxy(cut: Cut) -> (String, Arc<AtomicU32>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = format!("http://{}", listener.local_addr().expect("bound"));
    let tables = Arc::new(AtomicU32::new(0));
    let counted = tables.clone();
    std::thread::spawn(move || {
        for client in listener.incoming().map_while(Result::ok) {
            let server = env("CHECK_SERVER");
            let server = server.trim_start_matches("http://");
            let server = TcpStream::connect(server).expect("the server");
            let both = || (client.try_clone().unwrap(), server.try_clone().unwrap());
            let silent = Arc::new(AtomicU32::new(0));
            let (mut to, mut from) = both();
            let is_silent = silent.clone();
            std::thread::spawn(move || {
                let mut part = [0; 1 << 16];
                while let Ok(size @ 1..) = from.read(&mut part) {
                    if is_silent.load(Ordering::SeqCst) == 0 && to.write_all(&part[..size]).is_err()
                    {
                        break;
                    }
                }
                let _ = to.shutdown(Shutdown::Both);
            });
            let (mut from, mut to) = both();
            let tables = counted.clone();
            std::thread::spawn(move || {
                let mut part = [0; 1 << 16];
                let mut login = Vec::new();
                // Bytes after the login. Nothing but a table has as many.
                let mut sent = 0;
                while let Ok(size @ 1..) = from.read(&mut part) {
                    let had = sent > 1000;
                    if login.ends_with(b"\r\n\r\n") {
                        sent += size;
                    } else {
                        login.extend(&part[..size]);
                    }
                    let is_table = !had && sent > 1000;
                    if is_table && tables.fetch_add(1, Ordering::SeqCst) == 0 {
                        if cut == Cut::BeforeTheServer {
                            break;
                        }
                        silent.store(1, Ordering::SeqCst);
                        // For the rest of the table, and more than enough for the server.
                        let time = Some(Duration::from_millis(700));
                        from.set_read_timeout(time).expect("set");
                    }
                    if to.write_all(&part[..size]).is_err() {
                        break;
                    }
                }
                let _ = from.shutdown(Shutdown::Both);
                let _ = to.shutdown(Shutdown::Both);
            });
        }
    });
    (address, tables)
}

#[test]
#[ignore = "cargo xtask collision-check"]
fn an_answer_that_is_lost() {
    let (database, login) = (env("CHECK_DATABASE"), env("CHECK_LOGIN"));
    let new = AbilityFile::parse(text(&abilities())).expect("right");
    let old = AbilityFile::parse(FILE.into()).expect("right");
    let hash = || owner().abilities().expect("there");
    assert_eq!(hash(), old.hash());

    let (server, tables) = proxy(Cut::BeforeTheServer);
    let error = new.publish(&server, &database, &login);
    let error = error.expect_err("it never arrived");
    assert!(error.contains("does not have the new abilities"), "{error}");
    assert_eq!((hash(), tables.load(Ordering::SeqCst)), (old.hash(), 1));

    let (server, tables) = proxy(Cut::BeforeTheAnswer);
    assert_eq!(new.publish(&server, &database, &login), Ok(true));
    assert_eq!((hash(), tables.load(Ordering::SeqCst)), (new.hash(), 1));
    assert_eq!(new.publish(&server, &database, &login), Ok(false));
    assert_eq!(tables.load(Ordering::SeqCst), 1);

    assert_eq!(old.publish(&server, &database, &login), Ok(true));
    assert_eq!((hash(), tables.load(Ordering::SeqCst)), (HASH, 2));
}
