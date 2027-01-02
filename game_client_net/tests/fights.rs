//! Players who fight over a border, and who cross it in the middle of a fight (M17.6, ADR 0006,
//! decision 9). Run by `cargo xtask zones-check`, one test after the other: they publish
//! numbers of their own.

mod common;

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::MutexGuard;
use std::time::{Duration, Instant};

use common::{
    actor, alone, border_is, character, database, env, go, is_in, limit, log_in, lose_results,
    owner, plays, publisher, rows, Player, Raw,
};
use game_client_net::module_bindings::{
    attacks_from_neighbour, dev_hold_attacks, dev_teleport_npc,
};
use game_shared::combat::{Abilities, Ability, AbilityId, FIREBOLT, GCD_SECS, NOVA, STRIKE};
use game_shared::net::protocol::{ActorId, EntityState, Target};
use game_shared::table::Table;

/// On flat ground, so far from each other that no Nova reaches the next.
const ROWS: [f32; 4] = [122.0, 139.0, 156.0, 173.0];
const STANDING_Z: f32 = 8.93;

/// The numbers of the file, without what makes a test wait.
fn numbers(zones: Range<u32>, change: impl Fn(&mut BTreeMap<String, Ability>)) {
    let mut abilities = Abilities::read(include_str!("../../content/data/abilities.table"));
    let rows = &mut abilities.as_mut().expect("right").rows;
    for row in rows.values_mut() {
        (row.mana_cost, row.cooldown_secs) = (0.0, 0.0);
    }
    rows.get_mut("firebolt").expect("there").cast_secs = 0.2;
    change(rows);
    let text = Table::of(rows).write();
    for zone in zones {
        let publisher = publisher(&database(zone), &env("CHECK_LOGIN"));
        publisher.put_abilities(text.clone()).expect("published");
    }
}

fn hold(zone: u32, on: bool) {
    assert_eq!(call!(owner(zone), dev_hold_attacks_then, on), Ok(()));
}

/// Alone, with everything as it is by default, whatever became of the test before.
fn start() -> MutexGuard<'static, ()> {
    let turn = alone();
    numbers(0..4, |_| {});
    for zone in 0..2 {
        hold(zone, false);
        lose_results(zone, false);
        limit(zone, 250);
    }
    turn
}

/// One who attacks, and one who is attacked.
struct Duel {
    a: Player,
    b: Player,
    /// When the next attack may be.
    ready: Instant,
}

impl Duel {
    fn new(name: &str, a: [f32; 2], b: [f32; 2]) -> Self {
        let player = |who: &str, at: [f32; 2]| {
            let mut player = log_in(0, &format!("{name}-{who}"));
            go(&mut player, at);
            player
        };
        let mut duel = Self {
            a: player("a", a),
            b: player("b", b),
            ready: Instant::now(),
        };
        duel.heal();
        duel
    }

    fn rest(&mut self, seconds: f32) {
        let started = Instant::now();
        while started.elapsed().as_secs_f32() < seconds {
            self.a.pump();
            self.b.pump();
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn wait(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(started.elapsed().as_secs() < 10, "not {what}");
            self.rest(0.01);
        }
    }

    /// As the attacker sees the other.
    fn seen(&self) -> Option<EntityState> {
        let world = self.a.world.as_ref()?;
        let who = actor(&self.b);
        let mut rows = world.entities.iter().filter(|e| e.actor == who);
        let row = rows.next().copied();
        assert!(rows.next().is_none(), "{who} is there twice");
        row
    }

    /// Waits for the time that every attack costs.
    fn get_ready(&mut self) {
        self.rest(
            self.ready
                .saturating_duration_since(Instant::now())
                .as_secs_f32(),
        );
    }

    fn cast_at(&mut self, ability: AbilityId, target: Target) {
        self.get_ready();
        self.a.client.cast_ability(ability.0, Some(target));
        self.a.pump();
        self.ready = Instant::now() + Duration::from_secs_f32(GCD_SECS + 0.05);
    }

    fn cast(&mut self, ability: AbilityId) {
        self.get_ready();
        let target = self.seen().expect("in sight").as_target();
        self.cast_at(ability, target);
    }

    fn nova(&mut self) {
        self.get_ready();
        self.a.client.cast_ability(NOVA.0, None);
        self.a.pump();
        self.ready = Instant::now() + Duration::from_secs_f32(GCD_SECS + 0.05);
    }

    /// The hit points of the one who is attacked. They are nowhere for a moment while they
    /// change zones.
    fn hp(&mut self) -> f32 {
        self.wait("in a zone", |duel| duel.b.client.own_combat().is_some());
        self.b.client.own_combat().expect("just seen").hp
    }

    fn heal(&mut self) {
        let missing = 100.0 - self.hp();
        let row = self.b.world.as_ref().and_then(|w| w.own_state());
        let id = row.expect("in the world").row.entity_id;
        self.b.client.dev_damage(id, -missing);
        self.wait("well", |duel| duel.hp() == 100.0);
    }

    /// The one who is attacked lost that much, and nothing more after it.
    fn lost(&mut self, hp: f32, why: &str) {
        let started = Instant::now();
        while self.hp() > 100.0 - hp && started.elapsed().as_secs_f32() < 3.0 {
            self.rest(0.01);
        }
        // What is still under way has to have come by then.
        self.rest(if hp > 0.0 { 0.3 } else { 1.0 });
        assert_eq!(100.0 - self.hp(), hp, "{why}");
        self.heal();
    }

    /// At rest from one place to the other, in one call of the server.
    fn b_steps_to(&mut self, [x, y]: [f32; 2]) {
        self.b.client.dev_teleport([x, y, STANDING_Z]);
        self.b.pump();
    }

    /// The one who is attacked stands on the last ground that is still their zone's.
    fn b_at(&mut self, [x, y]: [f32; 2], next: u32) {
        if !is_in(&self.b, 0) {
            self.b_steps_to([5.0, y]);
            self.wait("back", |duel| is_in(&duel.b, 0));
        }
        border_is(&mut self.b, next, true);
        self.b_steps_to([x, y]);
        self.wait("in sight", |duel| {
            let there = |seen: EntityState| (seen.pos[0] - x).abs() < 0.05;
            duel.seen().is_some_and(|b| there(b) && b.row.zone_id == 0)
        });
    }

    /// Looks on, and returns for how many frames a projectile was there. It is never there
    /// twice.
    fn watch(&mut self, seconds: f32) -> usize {
        let started = Instant::now();
        let mut frames = 0;
        while started.elapsed().as_secs_f32() < seconds {
            self.rest(0.01);
            let mut shown = self.a.client.projectiles();
            let y = self.a.pos.expect("somewhere")[1];
            shown.retain(|bolt| (bolt.pos[1] - y).abs() < 8.0);
            assert!(shown.len() <= 1, "{shown:?}");
            frames += shown.len();
        }
        frames
    }
}

/// The same test in each row at once.
fn in_rows(test: impl Fn(usize, f32) + Sync) {
    std::thread::scope(|scope| {
        for (n, y) in ROWS.into_iter().enumerate() {
            let test = &test;
            scope.spawn(move || test(n, y));
        }
    });
}

/// What one zone does, two do as well: the same duel inside a zone and over the border.
#[test]
#[ignore = "cargo xtask zones-check"]
fn as_if_there_were_no_border() {
    let _alone = start();
    in_rows(|n, y| {
        // Inside a zone, over the border, and in the other direction.
        let (a, b): (f32, f32) = [(17.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (1.5, -1.0)][n];
        let side = f32::signum(b - a);
        let mut duel = Duel::new(&format!("same-{n}"), [a, y], [a + side * 2.5, y]);
        let (zone_a, zone_b) = (u32::from(a < 0.0), u32::from(a + side * 2.5 < 0.0));
        assert!(is_in(&duel.a, zone_a) && is_in(&duel.b, zone_b));
        duel.wait("in sight", |duel| duel.seen().is_some());
        duel.cast(STRIKE);
        duel.lost(15.0, "a strike");
        duel.nova();
        duel.lost(15.0, "a nova");

        let far = a + side * 10.0;
        go(&mut duel.b, [far, y]);
        duel.wait("seen there", |duel| {
            duel.seen().is_some_and(|b| (b.pos[0] - far).abs() < 0.05)
        });
        duel.cast(STRIKE);
        duel.lost(0.0, "a strike from too far away");
        duel.nova();
        duel.lost(0.0, "a nova too far away");
        duel.cast(FIREBOLT);
        assert!(duel.watch(0.9) > 5, "nobody saw it");
        duel.lost(25.0, "a firebolt");

        go(&mut duel.b, [a + side * 27.0, y]);
        duel.wait("seen there", |duel| {
            (duel.seen()).is_some_and(|b| (b.pos[0] - a - side * 27.0).abs() < 0.05)
        });
        duel.cast(FIREBOLT);
        assert_eq!(duel.watch(0.9), 0, "a firebolt from too far away flies");
        duel.lost(0.0, "a firebolt from too far away");
    });
}

/// A wall of the greybox stands across the border of the zones 0 and 2.
#[test]
#[ignore = "cargo xtask zones-check"]
fn a_wall_between_them() {
    let _alone = start();
    let mut duel = Duel::new("wall", [97.2, 1.0], [98.8, -1.0]);
    assert!(is_in(&duel.a, 0) && is_in(&duel.b, 2));
    duel.wait("in sight", |duel| duel.seen().is_some());
    duel.cast(STRIKE);
    duel.lost(0.0, "a strike through the wall");
    duel.cast(FIREBOLT);
    duel.lost(0.0, "a firebolt through the wall");
    // No wall stops a Nova, so they were near enough.
    duel.nova();
    duel.lost(15.0, "a nova through the wall");
}

/// The NPCs of zone 2 are at home some 50 m behind the border.
#[test]
#[ignore = "cargo xtask zones-check"]
fn an_npc_over_the_border() {
    let _alone = start();
    numbers(0..4, |rows| {
        let bolt = rows.get_mut("firebolt").expect("there");
        bolt.projectile_speed_mps = 200.0;
    });
    let mut a = log_in(0, "npc");
    go(&mut a, [90.0, 5.0]);
    border_is(&mut a, 2, true);
    go(&mut a, [90.0, 3.0]);
    let npc = rows(&database(2), "SELECT entity_id FROM npc WHERE alive = true");
    let entity_id = npc[0][0].as_u64().expect("a number");
    let who = ActorId::Npc {
        zone_id: 2,
        entity_id,
    };
    let seen = |p: &Player| {
        let world = p.world.as_ref().expect("a snapshot");
        world.entities.iter().find(|e| e.actor == who).copied()
    };
    for _ in 0..5 {
        let moved = call!(owner(2), dev_teleport_npc_then, entity_id, 90.0, -12.0);
        assert_eq!(moved, Ok(()));
        a.wait("the npc is near", |p| {
            seen(p).is_some_and(|npc| npc.pos[1] > -14.0)
        });
        let before = seen(&a).expect("near");
        (a.client).cast_ability(FIREBOLT.0, Some(before.as_target()));
        a.rest(1.1);
        let hp = seen(&a).map_or(0.0, |npc| npc.hp);
        // It walks on, so one may miss.
        if hp != before.hp {
            assert_eq!(hp, before.hp - 25.0);
            return;
        }
    }
    panic!("never hit");
}

/// Both the zone that somebody leaves and the one they go to hear of it, in any order. The
/// attacker is in the first one or in the second.
#[test]
#[ignore = "cargo xtask zones-check"]
fn a_nova_while_somebody_crosses() {
    let _alone = start();
    in_rows(|n, y| {
        let mut duel = Duel::new(
            &format!("nova-{n}"),
            [[1.0, y], [-1.0, y]][n % 2],
            [20.0, y],
        );
        for step in 0..6 {
            duel.b_at([-3.5, y], 1);
            duel.get_ready();
            let wait = Duration::from_millis((step * 4 + n as u64) * 4);
            // One half before it, one after.
            if step % 2 == 0 {
                duel.b_steps_to([-4.5, y]);
                std::thread::sleep(wait);
            }
            duel.nova();
            if step % 2 == 1 {
                std::thread::sleep(wait);
                duel.b_steps_to([-4.5, y]);
            }
            duel.lost(15.0, &format!("row {n}, step {step}"));
            assert!(is_in(&duel.b, 1));
        }
    });
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn a_strike_while_somebody_crosses() {
    let _alone = start();
    in_rows(|n, y| {
        let mut duel = Duel::new(&format!("strike-{n}"), [-2.0, y], [20.0, y]);
        for step in 0..6 {
            duel.b_at([-3.5, y], 1);
            duel.get_ready();
            duel.b_steps_to([-4.5, y]);
            duel.rest((step * 4 + n) as f32 * 0.008);
            if duel.seen().is_none() {
                // For a moment in neither zone.
                duel.wait("in sight", |duel| duel.seen().is_some());
            }
            duel.cast(STRIKE);
            duel.lost(15.0, &format!("row {n}, step {step}"));
            assert!(is_in(&duel.b, 1));
        }
    });
}

/// From before the cast is done until after the bolt is there. It comes from behind, or from
/// where they go.
#[test]
#[ignore = "cargo xtask zones-check"]
fn a_bolt_while_somebody_crosses() {
    let _alone = start();
    in_rows(|n, y| {
        let mut duel = Duel::new(
            &format!("bolt-{n}"),
            [[8.0, y], [-16.0, y]][n % 2],
            [20.0, y],
        );
        for step in 0..6 {
            duel.b_at([-3.5, y], 1);
            duel.get_ready();
            duel.cast(FIREBOLT);
            let before = duel.watch((step * 4 + n) as f32 * 0.033);
            duel.b_steps_to([-4.5, y]);
            let after = duel.watch(0.7);
            assert!(
                before + after > 5,
                "row {n}, step {step}: seen {before} and {after}, {}",
                duel.hp()
            );
            duel.lost(25.0, &format!("row {n}, step {step}"));
            assert!(is_in(&duel.b, 1));
        }
    });
}

/// Around the corner of four zones, and back into the first one.
#[test]
#[ignore = "cargo xtask zones-check"]
fn at_the_corner_and_back() {
    let _alone = start();
    let mut duel = Duel::new("corner", [0.5, 0.5], [20.0, 1.5]);
    for zone in [1, 2, 3] {
        border_is(&mut duel.b, zone, true);
    }
    let round = [
        [-3.5, -3.5],
        [-4.5, -4.5],
        [4.5, -4.5],
        [4.5, 4.5],
        [-4.5, 4.5],
    ];
    for (n, at) in round.into_iter().enumerate() {
        duel.b_steps_to(at);
        duel.rest(0.1);
        duel.nova();
        duel.lost(15.0, &format!("place {n}"));
        duel.rest(1.0);
    }
    for (n, at) in round.into_iter().enumerate() {
        duel.wait("in sight", |duel| duel.seen().is_some());
        duel.cast(FIREBOLT);
        duel.watch(0.7);
        duel.lost(25.0, &format!("before place {n}"));
        duel.b_steps_to(at);
        duel.rest(1.1);
    }
    // Into the zone across while the bolt flies.
    for step in 0..6 {
        duel.b_steps_to([4.5, 4.5]);
        duel.wait("back", |duel| is_in(&duel.b, 0));
        for zone in [1, 2, 3] {
            border_is(&mut duel.b, zone, true);
        }
        duel.b_steps_to([-3.5, -3.5]);
        duel.wait("in sight", |duel| {
            duel.seen().is_some_and(|b| (b.pos[0] + 3.5).abs() < 0.05)
        });
        duel.cast(FIREBOLT);
        duel.watch(0.15 + step as f32 * 0.05);
        duel.b_steps_to([-4.5, -4.5]);
        duel.watch(0.6);
        duel.lost(25.0, &format!("into the zone across, step {step}"));
        assert!(is_in(&duel.b, 3));
    }
    // And its attacker.
    duel.b_steps_to([8.0, 8.0]);
    duel.wait("back", |duel| is_in(&duel.b, 0));
    for zone in [1, 2, 3] {
        border_is(&mut duel.a, zone, true);
    }
    duel.a.client.dev_teleport([-3.5, -3.5, STANDING_Z]);
    duel.rest(0.3);
    duel.cast(FIREBOLT);
    duel.rest(0.4);
    duel.a.client.dev_teleport([-4.5, -4.5, STANDING_Z]);
    duel.lost(25.0, "from the zone across");
    assert!(is_in(&duel.a, 3));
}

/// Somebody of the other zone stands between the two, and a bolt so fast that it gets to both
/// in its first step.
#[test]
#[ignore = "cargo xtask zones-check"]
fn who_stands_in_the_way() {
    let _alone = start();
    numbers(0..2, |rows| {
        rows.get_mut("firebolt")
            .expect("there")
            .projectile_speed_mps = 200.0;
    });
    let y = ROWS[1];
    let mut duel = Duel::new("way", [2.0, y], [-5.0, y]);
    let mut behind = log_in(0, "way-behind");
    go(&mut behind, [5.0, y]);
    behind.client.dev_teleport([-3.0, y, STANDING_Z]);
    behind.rest(0.3);
    duel.b_steps_to([-0.5, y]);
    duel.rest(0.3);
    assert!(is_in(&duel.b, 1) && is_in(&behind, 0));
    let at = behind.world.as_ref().and_then(|w| w.own_state()).copied();
    duel.cast_at(FIREBOLT, at.expect("in the world").as_target());
    duel.lost(25.0, "the one in between");
}

/// Two stand 8 m from each other on the way of one bolt, in different zones. It hits the first
/// one only, and the other zone hears of that. Without word of it, it hits the second one too.
#[test]
#[ignore = "cargo xtask zones-check"]
fn who_stands_behind() {
    let _alone = start();
    numbers(0..2, |rows| {
        rows.get_mut("firebolt")
            .expect("there")
            .projectile_speed_mps = 40.0;
    });
    let y = ROWS[1];
    let mut duel = Duel::new("ends", [7.0, y], [-5.0, y]);
    let mut behind = log_in(0, "ends-behind");
    go(&mut behind, [5.0, y]);
    behind.client.dev_teleport([-3.9, y, STANDING_Z]);
    border_is(&mut duel.b, 0, true);
    duel.b_steps_to([3.9, y]);
    behind.rest(0.3);
    duel.rest(0.3);
    assert!(is_in(&duel.b, 1) && is_in(&behind, 0));
    for told in [true, false] {
        let own = behind.world.as_ref().and_then(|w| w.own_state());
        let own = *own.expect("in the world");
        hold(1, !told);
        duel.cast_at(FIREBOLT, own.as_target());
        duel.lost(25.0, "the first one");
        behind.rest(0.1);
        let hp = behind.client.own_combat().expect("in the world").hp;
        assert_eq!(
            hp,
            if told { 100.0 } else { 75.0 },
            "the second one, {told}"
        );
        behind.client.dev_damage(own.row.entity_id, hp - 100.0);
        behind.rest(0.1);
    }
    hold(1, false);
}

/// A zone that hears only of the end of a bolt, and late, hits nobody of its own who stood far
/// before that.
#[test]
#[ignore = "cargo xtask zones-check"]
fn who_stood_far_before() {
    let _alone = start();
    numbers(0..2, |rows| {
        rows.get_mut("firebolt")
            .expect("there")
            .projectile_speed_mps = 60.0;
    });
    let y = ROWS[2];
    let mut duel = Duel::new("before", [12.0, y], [-2.0, y]);
    let mut before = log_in(0, "before-before");
    go(&mut before, [8.0, y]);
    duel.wait("in sight", |duel| duel.seen().is_some());
    for (late, a_hit, b_hit) in [(false, 25.0, 0.0), (true, 0.0, 25.0)] {
        hold(1, late);
        duel.cast(FIREBOLT);
        duel.rest(0.7);
        hold(1, false);
        duel.rest(0.2);
        before.rest(0.1);
        let hp = |p: &Player| p.client.own_combat().expect("in the world").hp;
        let lost = (100.0 - hp(&before), 100.0 - hp(&duel.b));
        // In time it may hit both, see ADR 0006.
        assert!(
            lost.0 == a_hit && (lost.1 == b_hit || !late),
            "{late}: {lost:?}"
        );
        duel.heal();
        let own = before.world.as_ref().and_then(|w| w.own_state());
        let id = own.expect("in the world").row.entity_id;
        before.client.dev_damage(id, -lost.0);
        before.rest(0.1);
    }
}

/// What the attacker started flies on when they are in another zone themselves.
#[test]
#[ignore = "cargo xtask zones-check"]
fn the_attacker_crosses() {
    let _alone = start();
    in_rows(|n, y| {
        let mut duel = Duel::new(&format!("leaves-{n}"), [20.0, y], [-14.0, y]);
        duel.wait("in sight", |duel| duel.seen().is_some());
        for at in [0.05, 0.35, 0.5] {
            go(&mut duel.a, [20.0, y]);
            border_is(&mut duel.a, 1, true);
            duel.a.client.dev_teleport([-3.5, y, STANDING_Z]);
            duel.rest(0.2);
            duel.cast(FIREBOLT);
            duel.rest(at);
            duel.a.client.dev_teleport([-4.5, y, STANDING_Z]);
            duel.a.pump();
            // Whoever goes during the cast of 0.2 s does not end it.
            let hp = if at < 0.2 { 0.0 } else { 25.0 };
            duel.lost(hp, &format!("row {n}, after {at} s"));
            assert!(is_in(&duel.a, 1));
            let own = duel.a.client.own_combat().expect("in the world");
            assert_eq!(own.hp, 100.0, "hit by their own bolt");
        }
    });
}

/// A client that takes its time does not make its player safe.
#[test]
#[ignore = "cargo xtask zones-check"]
fn before_the_client_has_taken_over() {
    let _alone = start();
    numbers(0..4, |rows| {
        rows.get_mut("nova").expect("there").amount = 60.0;
    });
    let y = ROWS[1];
    let mut duel = Duel::new("arrives", [1.0, y], [20.0, y]);
    for dies in [false, true] {
        duel.b_at([-3.5, y], 1);
        duel.get_ready();
        let who = character(&duel.b);
        let generation = duel.seen().expect("in sight").row.generation;
        duel.b_steps_to([-4.5, y]);
        let of_b = |what: &str| {
            let query = format!("SELECT {what} FROM player WHERE character_id = {who}");
            rows(&database(1), &query)
        };
        for _ in 0..=u32::from(dies) {
            duel.a.client.cast_ability(NOVA.0, None);
            duel.a.rest(1.05);
        }
        let hp = of_b("hp, session")[0].clone();
        assert_eq!(
            hp[0].as_f64(),
            Some(if dies { 0.0 } else { 40.0 }),
            "{hp:?}"
        );
        duel.wait("there", |duel| is_in(&duel.b, 1));
        if dies {
            duel.wait("alive again", |duel| duel.hp() == 100.0);
            assert_eq!(
                of_b("generation")[0][0].as_u64(),
                Some(generation as u64 + 1)
            );
            plays(&mut duel.b);
        } else {
            plays(&mut duel.b);
            duel.heal();
        }
    }
}

/// One death and one new life, and what was meant for the old one does nothing.
#[test]
#[ignore = "cargo xtask zones-check"]
fn a_kill_over_the_border() {
    let _alone = start();
    numbers(0..4, |rows| {
        rows.get_mut("firebolt").expect("there").amount = 60.0;
    });
    let y = ROWS[2];
    let mut duel = Duel::new("kill", [1.0, y], [-1.5, y]);
    duel.wait("in sight", |duel| duel.seen().is_some());
    let old = duel.seen().expect("in sight");
    for _ in 0..2 {
        duel.cast(FIREBOLT);
        duel.rest(1.05);
    }
    duel.wait("dead", |duel| duel.seen().is_some_and(|b| !b.alive));
    assert!(duel.b.client.own_combat().is_some_and(|own| own.hp == 0.0));
    duel.cast(FIREBOLT);
    assert_eq!(duel.watch(0.9), 0, "a bolt flies at a body");
    let refused_and_novas = || {
        let counts = rows(&database(1), "SELECT refused, novas FROM attack_counts");
        (counts[0][0].as_u64(), counts[0][1].as_u64())
    };
    let before = refused_and_novas();
    duel.cast(STRIKE);
    duel.nova();
    duel.rest(0.2);
    let refused = before.0.map(|n| n + 1);
    assert_eq!(refused_and_novas(), (refused, before.1));
    duel.wait("alive again", |duel| duel.hp() == 100.0);
    let new = duel.b.world.as_ref().and_then(|w| w.own_state()).copied();
    let new = new.expect("in the world");
    assert_eq!(new.row.generation, old.row.generation + 1);
    go(&mut duel.b, [-1.5, y]);
    duel.cast_at(FIREBOLT, old.as_target());
    duel.lost(0.0, "the one who died");
    duel.wait("in sight", |duel| {
        duel.seen().is_some_and(|b| b.row == new.row)
    });
    duel.cast(FIREBOLT);
    duel.lost(60.0, "the one who lives");
}

/// An attack that crosses has the numbers of its first zone (ADR 0008, decision 17).
#[test]
#[ignore = "cargo xtask zones-check"]
fn two_zones_with_other_numbers() {
    let _alone = start();
    let all = |by: f32| {
        move |rows: &mut BTreeMap<String, Ability>| {
            for row in rows.values_mut() {
                row.amount = by;
            }
            let bolt = rows.get_mut("firebolt").expect("there");
            (bolt.range_m, bolt.projectile_speed_mps) = (47.0, 50.0);
        }
    };
    numbers(0..1, all(7.0));
    numbers(1..2, all(40.0));
    let y = ROWS[0];
    for (name, a, b, hp) in [("first", 1.0, -1.0, 7.0), ("second", -1.0, 1.0, 40.0)] {
        let mut duel = Duel::new(&format!("numbers-{name}"), [a, y], [b, y]);
        duel.wait("in sight", |duel| duel.seen().is_some());
        for ability in [STRIKE, FIREBOLT] {
            duel.cast(ability);
            duel.lost(hp, &format!("{name}: {ability:?}"));
        }
        duel.nova();
        duel.lost(hp, name);
    }

    // At somebody in zone 0, who steps aside, and behind them stands somebody in zone 1. It
    // takes a second, and the last half second zone 1 has it too.
    let y = ROWS[2];
    let mut duel = Duel::new("numbers-air", [47.0, y], [-1.5, y]);
    let mut decoy = log_in(0, "numbers-decoy");
    for (after, hp) in [(0.1, 9.0), (0.8, 7.0)] {
        numbers(0..1, all(7.0));
        // It knows where it stands.
        decoy.rest(0.3);
        go(&mut decoy, [0.5, y]);
        let at = decoy.world.as_ref().and_then(|w| w.own_state()).copied();
        let target = at.expect("in the world").as_target();
        duel.rest(1.0);
        duel.cast_at(FIREBOLT, target);
        duel.wait("flying", |duel| !duel.a.client.projectiles().is_empty());
        decoy.client.dev_teleport([0.5, y - 12.0, STANDING_Z]);
        decoy.pump();
        duel.rest(after);
        numbers(0..1, all(9.0));
        duel.lost(hp, &format!("published after {after} s"));
    }
}

/// The results of the handoffs get lost, so the old zone does not know for a second or more
/// where its player is.
#[test]
#[ignore = "cargo xtask zones-check"]
fn the_old_zone_does_not_know_yet() {
    let _alone = start();
    let y = ROWS[3];
    let mut duel = Duel::new("unknown", [1.0, y], [20.0, y]);
    duel.b_at([-3.5, y], 1);
    lose_results(0, true);
    let as_seen = duel.seen().expect("in sight").as_target();
    duel.b_steps_to([-4.5, y]);
    duel.wait("there", |duel| is_in(&duel.b, 1));
    for n in 0..2 {
        duel.nova();
        duel.lost(15.0, &format!("nova {n}"));
        // At the row that the old zone still has.
        duel.cast_at(FIREBOLT, as_seen);
        duel.rest(0.8);
        duel.lost(25.0, &format!("bolt {n}"));
    }
    // They die and live again there, and the old zone still has the row of the old life.
    let hurt = duel.b.world.as_ref().and_then(|w| w.own_state());
    let id = hurt.expect("in the world").row.entity_id;
    duel.b.client.dev_damage(id, 100.0);
    duel.wait("dead", |duel| duel.hp() == 0.0);
    duel.wait("alive again", |duel| duel.hp() == 100.0);
    go(&mut duel.b, [-5.0, y]);
    duel.wait("in sight", |duel| {
        (duel.seen()).is_some_and(|b| b.alive && b.row.generation == as_seen.who.generation + 1)
    });
    duel.cast(FIREBOLT);
    duel.lost(25.0, "the new life");
    lose_results(0, false);
    duel.rest(1.5);
    duel.cast_at(FIREBOLT, as_seen);
    duel.lost(0.0, "the old life");
    duel.cast(FIREBOLT);
    duel.lost(25.0, "after it has heard");
}

/// The next zone is full, so whoever goes there is back at once.
#[test]
#[ignore = "cargo xtask zones-check"]
fn a_handoff_that_is_refused() {
    let _alone = start();
    let y = ROWS[1];
    let mut duel = Duel::new("refused", [1.0, y], [20.0, y]);
    // `Happened::RolledBack` is the sixth.
    let rolled_back = || {
        let log = rows(&database(0), "SELECT what FROM handoff_log");
        log.iter().filter(|row| row[0][0] == 5).count()
    };
    let before = rolled_back();
    for step in 0..4 {
        limit(1, 250);
        duel.b_at([-3.5, y], 1);
        duel.get_ready();
        limit(1, 0);
        duel.b_steps_to([-4.5, y]);
        std::thread::sleep(Duration::from_millis(step * 4));
        duel.nova();
        duel.lost(15.0, &format!("step {step}"));
        assert!(is_in(&duel.b, 0));
    }
    assert!(rolled_back() > before, "no handoff began");
    limit(1, 250);
}

/// Calls that take long: a little late they still count, and much too late they do not.
#[test]
#[ignore = "cargo xtask zones-check"]
fn attacks_that_come_late() {
    let _alone = start();
    let y = ROWS[0];
    let mut duel = Duel::new("late", [1.0, y], [-1.0, y]);
    duel.wait("in sight", |duel| duel.seen().is_some());
    for (late, hp) in [(0.4, 15.0), (1.3, 0.0)] {
        for ability in [STRIKE, NOVA] {
            hold(0, true);
            duel.cast(ability);
            duel.rest(late);
            assert_eq!(duel.hp(), 100.0);
            hold(0, false);
            duel.lost(hp, &format!("{ability:?} after {late} s"));
        }
    }
    // Zone 1 hears of a Nova when somebody has left it for zone 0, which cast it.
    go(&mut duel.a, [1.0, y]);
    duel.b_steps_to([3.5, y]);
    duel.wait("in sight", |duel| {
        duel.seen().is_some_and(|b| (b.pos[0] - 3.5).abs() < 0.05)
    });
    border_is(&mut duel.b, 0, true);
    assert!(is_in(&duel.b, 1));
    hold(0, true);
    duel.nova();
    duel.rest(0.15);
    duel.b_steps_to([4.5, y]);
    duel.rest(0.25);
    hold(0, false);
    duel.lost(15.0, "a nova that they ran to");
    assert!(is_in(&duel.b, 0));
}

#[test]
#[ignore = "cargo xtask zones-check"]
fn only_a_neighbour_tells_of_attacks() {
    let _alone = start();
    for login in [None, Some(env("CHECK_LOGIN"))] {
        let raw = Raw::connect(&database(1), login);
        let refused = call!(raw, attacks_from_neighbour_then, 0, Vec::new());
        assert!(refused
            .expect_err("not a zone")
            .contains("only a neighbour"));
    }
    let raw = Raw::connect(&database(1), None);
    assert!(call!(raw, dev_hold_attacks_then, true).is_err());
}
