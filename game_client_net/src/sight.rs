//! Who is seen, of all that the links have: one row for each player. Around a handoff two
//! zones have a row of them, or none for a moment, because their changes come over two
//! connections and in any order (contract § 2.1).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use game_shared::net::protocol::{ActorId, CoarseState, EntityState, NetId, WorldSnapshot};

/// So long somebody stays where they were last seen, until the next zone's row is here. By
/// then that zone has told everybody, unless it is not there any more.
const WAIT: Duration = Duration::from_secs(5);
/// Nobody has an old row of somebody for so long after the last one.
const FORGET: Duration = Duration::from_secs(60);

/// A player as one zone has them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Seen {
    Full(EntityState),
    Far(CoarseState),
}

impl Seen {
    pub fn actor(&self) -> ActorId {
        match self {
            Self::Full(s) => s.actor,
            Self::Far(c) => c.actor,
        }
    }

    pub fn row(&self) -> NetId {
        match self {
            Self::Full(s) => s.row,
            Self::Far(c) => c.row,
        }
    }

    pub fn pos(&self) -> [f32; 3] {
        match self {
            Self::Full(s) => s.pos,
            Self::Far(c) => c.pos,
        }
    }
}

struct Known {
    /// Of the row that counts. An older one does not any more, also if this one is out of
    /// sight: it is where the player was before.
    handoffs: u32,
    /// What was shown last, as long as it is.
    shown: Option<Seen>,
    /// Since when there is no row that counts.
    gone: Option<Instant>,
    /// Since when there is not even an old one.
    forgotten: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct Sight {
    players: HashMap<ActorId, Known>,
    /// The next one of those who are waited for is given up.
    gives_up: Option<Instant>,
}

impl Sight {
    /// Whether [`Self::look`] would say something else now, although no row has changed.
    pub fn is_over(&self, now: Instant) -> bool {
        self.gives_up.is_some_and(|at| now >= at)
    }

    /// Adds to `world` one row for each player: that of the zone which has them after the
    /// most handoffs, in full if there is one. `rows` has that number with each. `comes_back`
    /// says of a row that is gone whether another zone may have the player.
    pub fn look(
        &mut self,
        rows: Vec<(u32, Seen)>,
        comes_back: impl Fn(&Seen) -> bool,
        now: Instant,
        world: &mut WorldSnapshot,
    ) {
        let mut here: HashMap<ActorId, (u32, Seen)> = HashMap::new();
        for (handoffs, seen) in rows {
            let rank = |(handoffs, seen): &(u32, Seen)| (*handoffs, matches!(seen, Seen::Full(_)));
            let best = here.entry(seen.actor()).or_insert((handoffs, seen));
            if rank(&(handoffs, seen)) > rank(best) {
                *best = (handoffs, seen);
            }
        }
        self.gives_up = None;
        self.players.retain(|actor, known| {
            if here.get(actor).is_some_and(|best| best.0 >= known.handoffs) {
                return true;
            }
            let has_old = here.remove(actor).is_some();
            let gone = *known.gone.get_or_insert(now);
            let until = gone + WAIT;
            known.shown = known.shown.filter(|seen| now < until && comes_back(seen));
            if let Some(seen) = known.shown {
                add(seen, world);
                self.gives_up = Some(self.gives_up.map_or(until, |at| at.min(until)));
            }
            // For as long as a zone has an old row, it must be known to be one.
            known.forgotten = known.forgotten.filter(|_| !has_old);
            has_old || now < *known.forgotten.get_or_insert(now) + FORGET
        });
        for (actor, (handoffs, seen)) in here {
            add(seen, world);
            let known = Known {
                handoffs,
                shown: Some(seen),
                gone: None,
                forgotten: None,
            };
            self.players.insert(actor, known);
        }
    }
}

fn add(seen: Seen, world: &mut WorldSnapshot) {
    match seen {
        Seen::Full(s) => world.entities.push(s),
        Seen::Far(c) => world.coarse.push(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANN: ActorId = ActorId::Player(7);

    fn row(zone_id: u32) -> NetId {
        NetId {
            zone_id,
            entity_id: 10 + u64::from(zone_id),
            generation: 1,
        }
    }

    fn full(zone_id: u32) -> Seen {
        Seen::Full(EntityState {
            row: row(zone_id),
            actor: ANN,
            pos: [0.0; 3],
            yaw: 0.0,
            cell_id: 0,
            hp: 1.0,
            hp_max: 1.0,
            alive: true,
            server_time_us: 1,
        })
    }

    fn far(zone_id: u32) -> Seen {
        Seen::Far(CoarseState {
            row: row(zone_id),
            actor: ANN,
            pos: [0.0; 3],
            server_time_us: 1,
        })
    }

    /// What is shown of Ann, who may come back if `waits`, after so many seconds.
    struct Ann(Sight, Instant);

    impl Ann {
        fn new() -> Self {
            Self(Sight::default(), Instant::now())
        }

        fn is(&mut self, rows: &[(u32, Seen)], waits: bool, seconds: f32) -> Option<Seen> {
            let mut world = WorldSnapshot {
                entities: Vec::new(),
                coarse: Vec::new(),
                own: None,
            };
            let now = self.1 + Duration::from_secs_f32(seconds);
            self.0.look(rows.to_vec(), |_| waits, now, &mut world);
            let full = world.entities.into_iter().map(Seen::Full);
            let all: Vec<_> = full
                .chain(world.coarse.into_iter().map(Seen::Far))
                .collect();
            assert!(all.len() < 2, "{all:?}");
            all.first().copied()
        }
    }

    #[test]
    fn the_newest_zone_counts_and_then_the_full_row() {
        let mut ann = Ann::new();
        let rows = [(1, far(0)), (1, full(0))];
        assert_eq!(ann.is(&rows, false, 0.0), Some(full(0)));
        let rows = [(2, far(1)), (1, full(0))];
        assert_eq!(ann.is(&rows, false, 0.0), Some(far(1)));
        // Back at once: the first zone's new row, beside its old one.
        let rows = [(1, full(0)), (2, full(1)), (3, far(0))];
        assert_eq!(ann.is(&rows, false, 0.0), Some(far(0)));
    }

    #[test]
    fn an_old_row_does_not_count_when_the_new_one_is_out_of_sight() {
        let mut ann = Ann::new();
        ann.is(&[(1, full(0)), (2, full(1))], false, 0.0);
        assert_eq!(ann.is(&[(1, full(0))], false, 1.0), None);
        assert_eq!(ann.is(&[(1, full(0))], true, 2.0), None, "once gone");
        assert_eq!(ann.is(&[(1, full(0))], true, 100.0), None, "still there");
        assert_eq!(ann.is(&[(1, full(0))], true, 200.0), None, "still there");
        let rows = [(2, full(1))];
        assert_eq!(ann.is(&rows, false, 250.0), Some(full(1)));
    }

    #[test]
    fn who_is_between_two_zones_stays_for_a_while() {
        let mut ann = Ann::new();
        ann.is(&[(1, full(0))], true, 0.0);
        assert!(!ann.0.is_over(ann.1 + WAIT));
        assert_eq!(ann.is(&[], true, 1.0), Some(full(0)));
        assert_eq!(ann.is(&[(2, far(1))], true, 5.5), Some(far(1)));
        assert!(!ann.0.is_over(ann.1 + WAIT * 10));

        assert_eq!(ann.is(&[], true, 10.0), Some(far(1)));
        assert!(!ann.0.is_over(ann.1 + Duration::from_secs(14)));
        assert!(ann.0.is_over(ann.1 + Duration::from_secs(15)));
        assert_eq!(ann.is(&[], true, 15.0), None);
        assert!(!ann.0.is_over(ann.1 + Duration::from_secs(100)));
        // Nobody else is waited for.
        ann.is(&[(2, far(1))], false, 20.0);
        assert_eq!(ann.is(&[], false, 20.1), None);
    }

    #[test]
    fn nobody_is_remembered_for_good() {
        let mut ann = Ann::new();
        ann.is(&[(2, full(1))], false, 0.0);
        ann.is(&[], false, 1.0);
        assert_eq!(ann.0.players.len(), 1);
        ann.is(&[], false, 62.0);
        assert_eq!(ann.0.players.len(), 0);
    }
}
