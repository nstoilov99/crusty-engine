//! Which row of a projectile a client shows that several zones have: each flies its own copy.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use crate::ProjectileView;

/// Longer than a zone can be late with its copy.
const KEPT: Duration = Duration::from_secs(2);

/// The projectiles that are there, or were a moment ago.
#[derive(Default)]
pub(crate) struct Flights(BTreeMap<u64, Flight>);

struct Flight {
    /// That had a row of it.
    zones: BTreeSet<u32>,
    is_over: bool,
    seen: Instant,
}

impl Flights {
    /// That of the zone whose ground the projectile is over, since there it hits somebody
    /// first. Once its row is gone the projectile is over, and the other zones have only not
    /// heard of it. `owner` says whose ground a place is.
    pub fn show(
        &mut self,
        rows: impl IntoIterator<Item = ProjectileView>,
        owner: impl Fn([f32; 3]) -> Option<u32>,
    ) -> Vec<ProjectileView> {
        let mut flights: BTreeMap<u64, Vec<ProjectileView>> = BTreeMap::new();
        for row in rows {
            flights.entry(row.attack).or_default().push(row);
        }
        self.0.retain(|_, flight| flight.seen.elapsed() < KEPT);
        let mut shown = Vec::new();
        for (attack, rows) in flights {
            let flight = self.0.entry(attack).or_insert_with(|| Flight {
                zones: BTreeSet::new(),
                is_over: false,
                seen: Instant::now(),
            });
            flight.seen = Instant::now();
            flight.zones.extend(rows.iter().map(|row| row.zone_id));
            let Some(newest) = rows.iter().max_by_key(|row| row.server_time_us) else {
                continue;
            };
            // The zone where it is had a row, and has none any more.
            flight.is_over |= owner(newest.pos).is_some_and(|zone| {
                flight.zones.contains(&zone) && rows.iter().all(|row| row.zone_id != zone)
            });
            if flight.is_over {
                continue;
            }
            // At a border two copies may each be over the ground of their own zone.
            let at_home = rows
                .iter()
                .filter(|row| owner(row.pos) == Some(row.zone_id));
            let at_home = at_home.max_by_key(|row| row.server_time_us);
            shown.push(at_home.copied().unwrap_or(*newest));
        }
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Zone 0 is at x > 0, and zone 1 on the other side.
    fn owner(at: [f32; 3]) -> Option<u32> {
        Some(u32::from(at[0] < 0.0))
    }

    fn row(attack: u64, zone_id: u32, x: f32) -> ProjectileView {
        ProjectileView {
            attack,
            zone_id,
            pos: [x, 0.0, 0.0],
            vel: [-30.0, 0.0, 0.0],
            server_time_us: (100.0 - x) as u64,
        }
    }

    fn shown(flights: &mut Flights, rows: &[ProjectileView]) -> Vec<(u64, u32, f32)> {
        let shown = flights.show(rows.iter().copied(), owner);
        shown
            .iter()
            .map(|v| (v.attack, v.zone_id, v.pos[0]))
            .collect()
    }

    #[test]
    fn one_row_of_each_projectile() {
        let mut flights = Flights::default();
        // Launched in zone 1 from a place in zone 0, which hears of it a little later.
        assert_eq!(shown(&mut flights, &[row(7, 1, 9.0)]), [(7, 1, 9.0)]);
        let both = [row(7, 0, 8.0), row(7, 1, 6.0), row(8, 1, -5.0)];
        assert_eq!(shown(&mut flights, &both), [(7, 0, 8.0), (8, 1, -5.0)]);
        // Over the line, the newer one counts.
        let both = [row(7, 0, 0.5), row(7, 1, -1.0)];
        assert_eq!(shown(&mut flights, &both), [(7, 1, -1.0)]);
        // It hit somebody in zone 1.
        assert_eq!(shown(&mut flights, &[row(7, 0, -2.0)]), []);
        assert_eq!(shown(&mut flights, &[]), []);
    }

    #[test]
    fn a_projectile_ends_where_it_hit() {
        let mut flights = Flights::default();
        let both = [row(7, 0, 5.0), row(7, 1, 5.0)];
        assert_eq!(shown(&mut flights, &both), [(7, 0, 5.0)]);
        // Zone 1 flies on until it hears of it.
        assert_eq!(shown(&mut flights, &[row(7, 1, 3.5)]), []);
        // Over its own ground it is no new one, and not after a moment without any row.
        assert_eq!(shown(&mut flights, &[]), []);
        assert_eq!(shown(&mut flights, &[row(7, 1, -1.0)]), []);
    }
}
