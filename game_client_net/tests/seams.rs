//! What a client sees over the border of its zone (M17.3). Run by `cargo xtask
//! zones-check`, which hosts the four zones of the greybox: zone 0 has +x +y, zone 1
//! -x +y, zone 2 +x -y and zone 3 -x -y.

mod common;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::{env, login_file, own_home, Player, Raw};
use game_client_net::module_bindings::seed_offline_players;
use game_client_net::SpacetimeNetClient;
use game_shared::combat::STRIKE;
use game_shared::net::protocol::{ActorId, EntityState};
use game_shared::net::traits::NeighbourEvent;

/// The databases, by the number of their zone.
fn databases() -> [String; 4] {
    let world = env("CHECK_DATABASE");
    [0, 1, 2, 3].map(|zone| match zone {
        0 => world.clone(),
        _ => format!("{world}-{zone}"),
    })
}

fn client(name: &str) -> SpacetimeNetClient {
    let mut client = SpacetimeNetClient::new();
    client.set_world(env("CHECK_DATABASE"));
    client.set_net_id(name.to_string());
    client
}

/// Logs in, goes to that zone, and is at that place, on the ground. The place may be a little
/// outside the zone.
fn enter(zone: usize, name: &str, at: [f32; 2]) -> Player {
    let mut player = Player::connect(client(name), &databases()[0]).entered();
    let inside = |place: f32, positive| match positive {
        true => place.max(3.0),
        false => place.min(-3.0),
    };
    let (x, y) = (
        inside(at[0], matches!(zone, 0 | 2)),
        inside(at[1], zone < 2),
    );
    player.client.dev_go([x, y, 30.0]);
    player.wait(&format!("in zone {zone}"), |p| {
        p.client.zone_id() == Some(zone as u32)
    });
    go(&mut player, at);
    player
}

fn go(player: &mut Player, [x, y]: [f32; 2]) {
    let near = |p: &Player, low: f32, high: f32| {
        let at = |[px, py, pz]: [f32; 3]| (px - x).hypot(py - y) < 0.5 && pz > low && pz < high;
        p.pos.is_some_and(at)
    };
    player.client.dev_teleport([x, y, 30.0]);
    // It may have stood there already.
    player.wait(&format!("above {x} {y}"), |p| near(p, 15.0, 31.0));
    player.wait(&format!("at {x} {y}"), |p| p.grounded && near(p, 0.0, 15.0));
}

fn own(player: &Player) -> EntityState {
    let world = player.world.as_ref().expect("a snapshot");
    *world.own_state().expect("in the world")
}

/// How a player sees somebody, who must not be there twice.
fn seen(player: &Player, who: ActorId) -> Option<EntityState> {
    let world = player.world.as_ref()?;
    let mut rows = world.entities.iter().filter(|e| e.actor == who);
    let row = rows.next().copied();
    assert!(rows.next().is_none(), "{who} is there twice");
    row
}

/// Waits until one sees the other where they are.
fn sees(player: &mut Player, other: &Player) {
    let other = own(other);
    player.wait(&format!("in sight of {}", other.actor), |p| {
        seen(p, other.actor).is_some_and(|seen| {
            let near = |(a, b): (f32, f32)| (a - b).abs() < 0.05;
            let clock = p.client.clock(other.row.zone_id);
            seen.pos.into_iter().zip(other.pos).all(near)
                && clock.is_some_and(|clock| clock.synced())
                && (seen.row, seen.hp, seen.alive) == (other.row, other.hp, other.alive)
        })
    });
}

fn hurt(player: &mut Player, amount: f32) {
    player.client.dev_damage(own(player).row.entity_id, amount);
    // A call leaves with the next pump.
    player.pump();
}

fn opened(player: &Player) -> usize {
    let open = |(_, what): &&(u32, NeighbourEvent)| matches!(what, NeighbourEvent::Opened(_));
    player.neighbours.iter().filter(open).count()
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn two_over_a_border() {
    own_home();
    let mut a = enter(0, "border-a", [5.0, 150.0]);
    let mut b = enter(1, "border-b", [-5.0, 150.0]);
    sees(&mut a, &b);
    sees(&mut b, &a);
    assert!(a.client.abilities().is_some() && b.client.abilities().is_some());
    // One server has both zones, so their clocks agree.
    let time = |zone| {
        let clock = a.client.clock(zone).expect("a clock");
        clock.server_time_us(1_000_000_000_000).expect("synced")
    };
    assert!(
        time(0).abs_diff(time(1)) < 500_000,
        "{} {}",
        time(0),
        time(1)
    );

    // Moves.
    go(&mut b, [-5.0, 160.0]);
    sees(&mut a, &b);
    // Is hurt, dies, and comes back far from there.
    let before = own(&b);
    hurt(&mut b, 30.0);
    let who = before.actor;
    a.wait("the other is hurt", |a| {
        seen(a, who).is_some_and(|b| b.hp == before.hp - 30.0)
    });
    hurt(&mut b, 10_000.0);
    a.wait("the other is dead", |a| {
        seen(a, who).is_some_and(|b| !b.alive && b.row == before.row)
    });
    b.wait("alive again", |b| {
        let own = b.world.as_ref().and_then(|w| w.own_state());
        own.is_some_and(|own| own.alive && own.row.generation > before.row.generation)
    });
    go(&mut b, [-5.0, 150.0]);
    sees(&mut a, &b);
    assert_eq!((&a.left, &b.left), (&None, &None));
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn four_at_the_corner() {
    own_home();
    let places = [[7.0, 7.0], [-7.0, 7.0], [7.0, -7.0], [-7.0, -7.0]];
    let mut players: Vec<_> = (0..4)
        .map(|zone| enter(zone, &format!("corner-{zone}"), places[zone]))
        .collect();
    for me in 0..4 {
        let mut player = players.remove(me);
        for other in &players {
            sees(&mut player, other);
        }
        players.insert(me, player);
    }
}

/// Two databases count alike, so the same number is somebody in each.
#[test]
#[ignore = "cargo xtask zones-check"]
fn the_same_number_in_two_zones() {
    own_home();
    let number = |p: &Player| own(p).row.entity_id;
    let mut here = enter(0, "same-0-0", [3.0, 170.0]);
    let mut there = enter(1, "same-1-0", [-1.5, 170.0]);
    let owner = Raw::connect(&databases()[1], Some(env("CHECK_LOGIN")));
    for n in 1.. {
        assert!(n < 60, "never the same number");
        let (a, b) = (number(&here), number(&there));
        match a.cmp(&b) {
            std::cmp::Ordering::Less => here = enter(0, &format!("same-0-{n}"), [3.0, 170.0]),
            std::cmp::Ordering::Greater => {
                // Everybody in zone 1 has taken a number in zone 0, too, so it never catches up
                // by itself.
                let skipped = (a - b - 1) as u32;
                let seeded = call!(owner, seed_offline_players_then, skipped, 60.0);
                assert_eq!(seeded, Ok(()));
                there = enter(1, &format!("same-1-{n}"), [-1.5, 170.0]);
            }
            std::cmp::Ordering::Equal => break,
        }
    }
    let mut player = enter(0, "same-sees", [1.0, 170.0]);
    sees(&mut player, &here);
    sees(&mut player, &there);

    // An ability on the one over there does not hit the one here.
    let (here, there) = (own(&here), own(&there));
    let hp = |p: &Player, who: EntityState| seen(p, who.actor).expect("in sight").hp;
    player
        .client
        .cast_ability(STRIKE.0, Some(there.as_target()));
    player.wait("a hit there", |p| hp(p, there) < there.hp);
    player.rest(1.0);
    let hurt = hp(&player, there);
    assert_eq!(hp(&player, here), here.hp);
    player.client.cast_ability(STRIKE.0, Some(here.as_target()));
    player.wait("a hit here", |p| hp(p, here) < here.hp);
    assert_eq!(hp(&player, there), hurt);
}

/// Whoever is a little outside their zone still belongs to it.
#[test]
#[ignore = "cargo xtask zones-check"]
fn somebody_outside_their_zone() {
    own_home();
    let place = [120.0, 180.0];
    drop(enter(0, "outside-sees", place));
    let other = enter(1, "outside", [2.0, 180.0]);
    let mut player = Player::connect(client("outside-sees"), &databases()[0]).entered();
    let at = player.pos.expect("a position");
    assert!((at[0] - place[0]).abs() < 1.0, "{at:?}");
    sees(&mut player, &other);
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn a_walk_along_a_border_opens_nothing() {
    own_home();
    // On the border of two cells of zone 0, where zone 1 comes near enough. It starts
    // there: from the zone's spawn point it would bring zone 2 along.
    drop(enter(0, "walks", [110.0, 180.0]));
    let mut player = Player::connect(client("walks"), &databases()[0]).entered();
    player.wait("zone 1", |p| opened(p) == 1);
    let swaps = player.client.interest_swap_count();
    for _ in 0..2 {
        for x in [120.0, 134.0, 145.0, 124.0] {
            go(&mut player, [x, 180.0]);
        }
    }
    assert!(
        player.client.interest_swap_count() > swaps,
        "the ring moves"
    );
    // And on the zones' own border, over that of two cells.
    for y in [185.0, 200.0, 190.0] {
        go(&mut player, [1.0, y]);
        go(&mut player, [-1.0, y]);
    }
    player.rest(0.5);
    let told = &player.neighbours;
    assert!(
        matches!(told[..], [(1, NeighbourEvent::Opened(_))]),
        "{told:?}"
    );
    // Far away, and it closes.
    go(&mut player, [240.0, 180.0]);
    player.wait("zone 1 closed", |p| {
        matches!(p.neighbours[..], [_, (1, NeighbourEvent::Closed)])
    });
}

/// What a zone's connections get, by its database.
#[derive(Clone, Copy, PartialEq)]
enum Answer {
    Pass,
    /// Nobody is there.
    Gone,
    /// Not with this login.
    Refuse,
    /// None, until it is another one.
    Hold,
}

/// Stands between a client and the server, to take single zones away.
#[derive(Clone, Default)]
struct Proxy(Arc<Mutex<ProxyState>>);

#[derive(Default)]
struct ProxyState {
    answers: HashMap<String, Answer>,
    open: Vec<(String, TcpStream)>,
    asked: HashMap<String, u32>,
    /// Connections that were let through and are over.
    ended: HashMap<String, u32>,
}

impl Proxy {
    /// The address for the client.
    fn start(&self) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let host = format!("http://{}", listener.local_addr().expect("an address"));
        let proxy = self.clone();
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let proxy = proxy.clone();
                std::thread::spawn(move || proxy.serve(client));
            }
        });
        host
    }

    fn set(&self, database: &str, answer: Answer) {
        let mut state = self.0.lock().expect("the state");
        state.answers.insert(database.to_string(), answer);
        state.open.retain(|(of, stream)| {
            let cut = answer != Answer::Pass && of == database;
            if cut {
                let _ = stream.shutdown(Shutdown::Both);
            }
            !cut
        });
    }

    fn asked(&self, database: &str) -> u32 {
        let state = self.0.lock().expect("the state");
        state.asked.get(database).copied().unwrap_or(0)
    }

    fn ended(&self, database: &str) -> u32 {
        let state = self.0.lock().expect("the state");
        state.ended.get(database).copied().unwrap_or(0)
    }

    fn answer(&self, database: &str) -> Answer {
        let state = self.0.lock().expect("the state");
        let answer = state.answers.get(database).copied();
        answer.unwrap_or(Answer::Pass)
    }

    /// `None` when either side ends early, which is none of the test's business.
    fn serve(&self, mut client: TcpStream) -> Option<()> {
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            client.read_exact(&mut byte).ok()?;
            head.push(byte[0]);
        }
        let text = String::from_utf8_lossy(&head).into_owned();
        let path = text.split(' ').nth(1).unwrap_or_default();
        let database = path.strip_prefix("/v1/database/").unwrap_or_default();
        let database = database.split('/').next().unwrap_or_default().to_string();
        let server = env("CHECK_SERVER");
        let mut server = TcpStream::connect(server.trim_start_matches("http://")).ok()?;
        let count = |of: &mut HashMap<String, u32>| *of.entry(database.clone()).or_default() += 1;
        count(&mut self.0.lock().ok()?.asked);
        while self.answer(&database) == Answer::Hold {
            std::thread::sleep(Duration::from_millis(5));
        }
        match self.answer(&database) {
            Answer::Gone => return None,
            Answer::Refuse => {
                let answer = "HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\n\r\n";
                return client.write_all(answer.as_bytes()).ok();
            }
            Answer::Pass | Answer::Hold => {}
        }
        let open = (database.clone(), client.try_clone().ok()?);
        self.0.lock().ok()?.open.push(open);
        server.write_all(&head).ok()?;
        let (mut up, mut down) = (client.try_clone().ok()?, server.try_clone().ok()?);
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut up, &mut server);
            let _ = server.shutdown(Shutdown::Both);
        });
        let _ = std::io::copy(&mut down, &mut client);
        let _ = client.shutdown(Shutdown::Both);
        count(&mut self.0.lock().ok()?.ended);
        Some(())
    }
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn a_neighbour_goes_away_and_comes_back() {
    own_home();
    let zones = databases();
    let (proxy, name) = (Proxy::default(), "alone");
    let host = proxy.start();
    let mut other = enter(1, "goes", [-5.0, 200.0]);
    let mut player = Player::connect_to(client(name), host.clone(), &zones[0]).entered();
    go(&mut player, [5.0, 200.0]);
    sees(&mut player, &other);

    let port = host.rsplit(':').next().expect("a port");
    let file = login_file(&env("CHECK_DATABASE"), &format!("-{name}"));
    let file = file.replace(
        env("CHECK_SERVER").rsplit(':').next().expect("a port"),
        port,
    );
    let home = Path::new(&env("CHECK_HOME")).join(".spacetimedb_client_credentials");
    let login = || {
        let path = home.join(&file);
        let text = std::fs::read(&path).expect("a stored login");
        let written = path.metadata().and_then(|file| file.modified());
        (text, written.expect("a time"))
    };
    let (who, before) = (own(&other), login());
    let me = player.client.identity_hex();
    for answer in [Answer::Gone, Answer::Refuse] {
        let asked = proxy.asked(&zones[1]);
        proxy.set(&zones[1], answer);
        player.wait("the other is gone", |p| seen(p, who.actor).is_none());
        // The client plays on, and tries again more than once.
        let from = player.pos.expect("a position")[0];
        let started = Instant::now();
        while proxy.asked(&zones[1]) < asked + 2 || started.elapsed().as_secs() < 3 {
            assert!(started.elapsed().as_secs() < 20, "it is not asked again");
            player.step(if started.elapsed().as_millis() % 1000 < 500 {
                1.0
            } else {
                -1.0
            });
            other.pump();
        }
        let ack = player.ack;
        player.step(1.0);
        player.wait("a new input is used", |p| {
            p.ack.1 > ack.1 && p.ack.0 == ack.0
        });
        assert!((player.pos.expect("a position")[0] - from).abs() < 10.0);
        assert_eq!(player.left, None);
        assert!(seen(&player, who.actor).is_none());
        assert_eq!(login(), before, "only the own zone's connection writes it");

        proxy.set(&zones[1], Answer::Pass);
        sees(&mut player, &other);
        assert_eq!(
            own(&other).row,
            who.row,
            "the same life, so it was never a death"
        );
    }
    assert_eq!(player.client.identity_hex(), me);
}

/// Whoever leaves while a neighbour is opened, or after it, leaves no connection behind.
#[test]
#[ignore = "cargo xtask zones-check"]
fn leaving_while_a_neighbour_opens() {
    own_home();
    let zones = databases();
    let proxy = Proxy::default();
    let host = proxy.start();
    let until = |what: &str, done: &dyn Fn() -> bool| {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed().as_secs() < 10, "not {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let other = enter(1, "stays", [-5.0, 220.0]);
    let again = || Player::connect_to(client("hurries"), host.clone(), &zones[0]).entered();
    go(&mut again(), [5.0, 220.0]);
    // Zone 1 is not asked from the zone's spawn point, but maybe from there.
    until("all closed", &|| {
        proxy.ended(&zones[0]) == 1 && proxy.ended(&zones[1]) == proxy.asked(&zones[1])
    });

    let before = proxy.asked(&zones[1]);
    proxy.set(&zones[1], Answer::Hold);
    let mut player = again();
    player.wait("zone 1 is asked", |_| proxy.asked(&zones[1]) > before);
    drop(player);
    proxy.set(&zones[1], Answer::Pass);
    until("closed by its thread", &|| {
        proxy.ended(&zones[1]) == before + 1
    });

    let mut player = again();
    sees(&mut player, &other);
    assert_eq!(opened(&player), 1);
    drop(player);
    until("closed with the client", &|| {
        proxy.ended(&zones[1]) == before + 2
    });
    until("all of zone 0 closed", &|| proxy.ended(&zones[0]) == 3);
}

/// Nobody is handed over to a zone that their client cannot get to. The border to it is a
/// wall for them, and for nobody else.
#[test]
#[ignore = "cargo xtask zones-check"]
fn a_neighbour_that_cannot_be_reached() {
    own_home();
    let zones = databases();
    let proxy = Proxy::default();
    let host = proxy.start();
    let again = || Player::connect_to(client("walled"), host.clone(), &zones[0]).entered();
    go(&mut again(), [1.0, 190.0]);
    proxy.set(&zones[1], Answer::Gone);
    let mut player = again();
    player.walk([-1.0, 0.0], 30);
    player.wait("all are used", Player::all_used);
    assert_eq!(player.client.zone_id(), Some(0));
    let x = player.pos.expect("a position")[0];
    assert!((x + 3.0).abs() < 0.01, "{x}");

    let mut other = enter(0, "not-walled", [-1.0, 190.0]);
    other.wait("open", |p| p.client.crosses_to(1));
    other.walk([-1.0, 0.0], 30);
    other.wait("in zone 1", |p| p.client.zone_id() == Some(1));

    proxy.set(&zones[1], Answer::Pass);
    player.wait("open", |p| p.client.crosses_to(1));
    player.walk([-1.0, 0.0], 15);
    player.wait("in zone 1", |p| p.client.zone_id() == Some(1));
}
