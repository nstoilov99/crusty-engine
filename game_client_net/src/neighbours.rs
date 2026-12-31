//! The links to the zones next to the one a client plays in, so that it sees over the
//! border (contract § 9, ADR 0006 decision 5). They only look: whatever happens to one
//! of them, the player's own session goes on.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use game_shared::net::traits::{NeighbourEvent, NetEvent};
use game_shared::world_grid::cell_coord;
use game_shared::zones::area;
use glam::IVec2;

use crate::link::{runtime, take, Interest, Link, HANDSHAKE_TIMEOUT};
use crate::module_bindings::{Config, Zone};

/// The world as the own zone tells it.
pub(crate) struct World {
    config: Config,
    zones: Vec<Zone>,
    /// The places whose collision a zone has: where its players can be.
    areas: BTreeMap<u32, BTreeSet<(i32, i32)>>,
    revision: u64,
}

impl World {
    fn of(own: &Link, revision: u64) -> Option<Self> {
        let config = own.config()?;
        let zones = own.zones();
        let area_of = |zone: &Zone| {
            let cells: Vec<_> = zone.cells.iter().map(|cell| cell_coord(*cell)).collect();
            (zone.zone_id, area(&cells))
        };
        let areas = zones.iter().map(area_of).collect();
        Some(Self {
            config,
            zones,
            areas,
            revision,
        })
    }

    /// Whether players of `zone` can be within `radius` cells of the anchor.
    fn near(&self, zone: u32, anchor: IVec2, radius: i32) -> bool {
        let near = |cell: &(i32, i32)| (IVec2::from(*cell) - anchor).abs().max_element() <= radius;
        self.areas
            .get(&zone)
            .is_some_and(|area| area.iter().any(near))
    }

    /// Only a zone of the very same world can be looked into (contract § 9.3). While a
    /// world is filled, its zones differ for a moment.
    fn has(&self, zone: u32, link: &Link) -> bool {
        let Some(theirs) = link.config() else {
            return false;
        };
        let mine = &self.config;
        let place = self.zones.iter().find(|z| z.zone_id == zone);
        theirs.zone_id == Some(zone)
            && place.is_some_and(|place| place.database == theirs.database)
            && theirs.protocol_version == mine.protocol_version
            && theirs.collision_manifest_hash == mine.collision_manifest_hash
            && link.zones() == self.zones
    }
}

enum State {
    /// Until then.
    Waiting(Instant),
    /// The thread that opens it also throws it away if nobody waits for it any more. It
    /// has no limit, and there is no second one beside it: a server that never answers
    /// would get more and more of them.
    Opening {
        answer: Receiver<Result<Link, String>>,
        /// When it is said that nobody answers.
        silent_at: Option<Instant>,
    },
    Open {
        link: Box<Link>,
        /// It is a zone of this world.
        checked: bool,
        deadline: Option<Instant>,
    },
}

struct Neighbour {
    state: State,
    /// It is near enough. Without that it is only here until its thread is back.
    wanted: bool,
    /// Its rows count.
    used: bool,
    /// Since when it should be used and is not.
    missed_since: Instant,
    failures: u32,
}

impl Neighbour {
    fn new() -> Self {
        Self {
            state: State::Waiting(Instant::now()),
            wanted: true,
            used: false,
            missed_since: Instant::now(),
            failures: 0,
        }
    }

    fn lost(&mut self) {
        let again = Instant::now() + pause(self.failures, chance());
        self.state = State::Waiting(again);
        self.failures += 1;
        if self.used {
            self.missed_since = Instant::now();
        }
        self.used = false;
    }

    /// Whether it stays.
    fn step(
        &mut self,
        zone_id: u32,
        world: &World,
        anchor: IVec2,
        opener: &Opener,
        out: &mut Vec<NetEvent>,
    ) -> bool {
        let tell = |out: &mut Vec<NetEvent>, what| out.push(NetEvent::Neighbour { zone_id, what });
        let known = world.areas.contains_key(&zone_id);
        if !(self.wanted && known) && !matches!(self.state, State::Opening { .. }) {
            if self.used {
                tell(out, NeighbourEvent::Closed);
            }
            return false;
        }
        match &mut self.state {
            State::Waiting(until) => {
                if Instant::now() >= *until {
                    match open(zone_id, world, opener) {
                        Ok(answer) => {
                            self.state = State::Opening {
                                answer,
                                silent_at: Some(Instant::now() + HANDSHAKE_TIMEOUT),
                            }
                        }
                        Err(why) => {
                            self.lost();
                            tell(out, NeighbourEvent::Lost(why));
                        }
                    }
                }
            }
            State::Opening { answer, silent_at } => {
                let result = match answer.try_recv() {
                    Ok(result) => result,
                    Err(TryRecvError::Empty) => {
                        if silent_at.take_if(|at| Instant::now() > *at).is_some() {
                            tell(out, NeighbourEvent::Lost("nobody answers".into()));
                        }
                        return true;
                    }
                    Err(TryRecvError::Disconnected) => Err("nobody opened it".into()),
                };
                match result {
                    // The next step closes it if nobody wants it any more.
                    Ok(link) => {
                        self.state = State::Open {
                            link: Box::new(link),
                            checked: false,
                            deadline: Some(Instant::now() + HANDSHAKE_TIMEOUT),
                        }
                    }
                    Err(why) => {
                        self.lost();
                        tell(out, NeighbourEvent::Lost(why));
                    }
                }
            }
            State::Open {
                link,
                checked,
                deadline,
            } => {
                let mut ended = link.tick().err();
                if link.base_applied() && link.flags.take_world_changed() {
                    *checked = world.has(zone_id, link);
                }
                // Also of a link that has just ended: who died is not only out of sight.
                let evidence = take(&link.flags.tombstones);
                if *checked {
                    out.extend(evidence.into_iter().map(NetEvent::TombstoneSeen));
                }
                if deadline.is_some_and(|deadline| Instant::now() > deadline) {
                    ended.get_or_insert_with(|| "it did not answer in time".to_string());
                }
                if let Some(why) = ended {
                    self.lost();
                    tell(out, NeighbourEvent::Lost(why));
                    return true;
                }
                if link.connected() {
                    link.subscribe_base();
                }
                if link.base_applied() {
                    link.ping(|| true);
                    let samples = link.clock_samples();
                    if *checked {
                        out.extend(samples.into_iter().map(NetEvent::ClockSample));
                    }
                }
                if *checked {
                    let area = &world.areas[&zone_id];
                    let interest = Interest {
                        anchor,
                        zones_revision: world.revision,
                        cooldowns_of: None,
                    };
                    link.ask_for(interest, |cell| area.contains(&cell.into()));
                }
                let used = *checked && link.sees();
                // One of another world may become one of this at any time, and waits.
                if used || (link.base_applied() && !*checked) {
                    *deadline = None;
                } else {
                    deadline.get_or_insert(Instant::now() + HANDSHAKE_TIMEOUT);
                }
                if !used {
                    take(&link.flags.samples);
                }
                if used && !self.used {
                    self.failures = 0;
                    tell(out, NeighbourEvent::Opened(self.missed_since.elapsed()));
                } else if self.used && !used {
                    tell(
                        out,
                        NeighbourEvent::Lost("it is of another world now".into()),
                    );
                    self.missed_since = Instant::now();
                }
                self.used = used;
            }
        }
        true
    }
}

/// How long to wait after that many failures: 1, 2, 4 and then 8 s, a quarter more or
/// less, so that not everybody comes back to a zone in the same moment.
fn pause(failures: u32, chance: f32) -> Duration {
    let secs = f32::from(1u8 << failures.min(3));
    Duration::from_secs_f32(secs * (0.75 + 0.5 * chance))
}

/// Between 0 and 1.
fn chance() -> f32 {
    let random = RandomState::new().build_hasher().finish();
    (random >> 40) as f32 / (1u32 << 24) as f32
}

/// How a link is opened.
pub(crate) struct Opener<'a> {
    pub host: &'a str,
    /// The one that the player's own zone gave. A neighbour that refuses it changes
    /// nothing: only the player's own link may forget a login (contract § 4.1).
    pub login: &'a str,
    pub world_events: bool,
}

#[derive(Default)]
pub(crate) struct Neighbours {
    world: Option<World>,
    links: BTreeMap<u32, Neighbour>,
    /// Somebody's rows came or went as a whole.
    changed: bool,
}

impl Neighbours {
    /// The own zone's world is another, or new: every neighbour is compared with it again.
    pub fn set_world(&mut self, own: &Link) {
        let before = self.world.take();
        self.world = World::of(own, 0).map(|mut world| {
            // The links ask again only for other zones, not for a new `abilities_hash`.
            if let Some(before) = before {
                let same = before.zones == world.zones;
                world.revision = before.revision + u64::from(!same);
            }
            world
        });
        for neighbour in self.links.values() {
            if let State::Open { link, .. } = &neighbour.state {
                link.flags.mark_world_changed();
            }
        }
    }

    /// Those whose rows count.
    pub fn used(&self) -> impl Iterator<Item = &Link> {
        self.links.values().filter_map(|n| match &n.state {
            State::Open { link, .. } if n.used => Some(&**link),
            _ => None,
        })
    }

    /// Whether what they show has changed since the last time.
    pub fn take_dirty(&mut self) -> bool {
        let mut dirty = std::mem::take(&mut self.changed);
        for link in self.used() {
            dirty |= link.flags.take_dirty();
        }
        dirty
    }

    /// Opens and closes what the place asks for, and takes in what has arrived.
    /// Evidence of deaths goes to `out`, samples wait until the snapshot is made.
    pub fn pump(&mut self, playing: u32, anchor: IVec2, opener: &Opener, out: &mut Vec<NetEvent>) {
        let Some(world) = &self.world else {
            return;
        };
        for zone in world.areas.keys().filter(|zone| **zone != playing) {
            match self.links.get_mut(zone) {
                // One cell more, so that nobody who paces opens and closes it.
                Some(neighbour) => neighbour.wanted = world.near(*zone, anchor, 2),
                None if world.near(*zone, anchor, 1) => {
                    self.links.insert(*zone, Neighbour::new());
                }
                None => {}
            }
        }
        self.links.retain(|zone, neighbour| {
            let used = neighbour.used;
            let keep = neighbour.step(*zone, world, anchor, opener, out);
            self.changed |= used != (keep && neighbour.used);
            keep
        });
    }
}

/// Opens it on a thread of its own. A link that nobody waits for any more closes there.
fn open(
    zone: u32,
    world: &World,
    opener: &Opener,
) -> Result<Receiver<Result<Link, String>>, String> {
    let place = world.zones.iter().find(|z| z.zone_id == zone);
    let database = place.ok_or("no such zone")?.database_name.clone();
    let (host, login) = (opener.host.to_string(), opener.login.to_string());
    let world_events = opener.world_events;
    let (sender, answer) = mpsc::channel();
    runtime()?.spawn_blocking(move || {
        let link = Link::open(&host, &database, Some(login), world_events, |_| {});
        drop(sender.send(link));
    });
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use spacetimedb_sdk::Identity;

    /// The four zones of the greybox, 4 × 4 cells each, which meet at the origin.
    fn world() -> World {
        let corners = [(0, 0), (-4, 0), (0, -4), (-4, -4)];
        let areas = corners.iter().zip(0..).map(|((x, y), zone)| {
            let cells: Vec<_> = (0..16).map(|n| IVec2::new(x + n % 4, y + n / 4)).collect();
            (zone, area(&cells))
        });
        World {
            config: Config {
                id: 0,
                protocol_version: 1,
                build_id: String::new(),
                world_scene: String::new(),
                collision_manifest_hash: 1,
                zone_id: Some(0),
                database: Identity::ZERO,
                abilities_hash: 0,
            },
            zones: Vec::new(),
            areas: areas.collect(),
            revision: 0,
        }
    }

    fn near(anchor: (i32, i32), radius: i32) -> Vec<u32> {
        let world = world();
        (0..4)
            .filter(|zone| world.near(*zone, anchor.into(), radius))
            .collect()
    }

    /// A zone's players can also be one cell outside it, so its link opens when the client
    /// is two cells from it, and closes when it is four away.
    #[test]
    fn a_link_opens_where_its_players_could_be_seen() {
        assert_eq!(near((0, 0), 1), [0, 1, 2, 3]);
        assert_eq!(near((1, 3), 1), [0, 1]);
        assert_eq!(near((2, 3), 1), [0]);
        assert_eq!(near((2, 3), 2), [0, 1]);
        assert_eq!(near((3, 3), 2), [0]);
        // Beside the border to zone 1, too far from the other two to open or keep them.
        assert_eq!(near((0, 3), 2), [0, 1]);
    }

    #[test]
    fn pauses_get_longer_and_never_long() {
        let secs: Vec<_> = (0..6).map(|n| pause(n, 0.5).as_secs_f32()).collect();
        assert_eq!(secs, [1.0, 2.0, 4.0, 8.0, 8.0, 8.0]);
        assert!(pause(200, 1.0) <= Duration::from_secs(10));
        assert!((0..100).all(|_| (0.0..1.0).contains(&chance())));
    }
}
