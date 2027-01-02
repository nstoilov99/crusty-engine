//! The probes of Hearth in the test scenes and in the worlds that are made here.

use crate::project::Change;
use crate::still_tests::Folder;
use crate::village;
use glam::{DVec3, IVec2, Vec2, Vec3};
use hearth::{
    cell_of, directions, share_out, Apart, Hit, Kind, Packed, Probes, Scene, Sites, DIRECTIONS,
    FAR, SKY,
};
use light_trace::{Tree, Triangle};
use rayon::prelude::*;
use rust_engine::engine::assets::asset_source::AssetFiles;
use rust_engine::engine::world::still::{self, Still};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Instant;

/// The pool of ADR 0009.
const POOL: usize = 262_144;
/// Its tables and records, as `hearth_pass.rs` has them.
const WORDS: usize = 5 << 19;
/// Where the camera of the bench starts is in this cell, near enough.
const CAMERA: Vec2 = Vec2::new(8.0, 8.0);

fn around(cell: IVec2, reach: i32) -> Vec<IVec2> {
    let side = reach * 2 + 1;
    let all = (0..side * side).map(|i| IVec2::new(i % side, i / side) - reach);
    all.map(|it| it + cell).collect()
}

/// All of a fixture, and the cells whose probes are looked at.
struct Fixture {
    name: &'static str,
    still: Still,
    cells: Vec<IVec2>,
}

impl Fixture {
    fn of_scene(name: &'static str) -> Self {
        let project = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/visual/project/content"
        );
        let files = AssetFiles::in_folder(project);
        let still =
            still::read(&files, &format!("scenes/{name}.scene"), &[], true).expect("readable");
        assert!(still.missing.is_empty(), "{name}: {:?}", still.missing);
        let mut it = Self {
            name,
            still,
            cells: Vec::new(),
        };
        it.cells = it.scene().cells();
        it
    }

    /// With what is around one of its cells.
    fn of_world(name: &'static str, village: bool, reach: i32) -> Self {
        let change = Change {
            village,
            painted: !village,
            ..Default::default()
        };
        let folder = Folder::new(village::LEAST_CELLS, change, &format!("hearth_{name}"));
        let still = folder.read(&around(IVec2::ZERO, reach));
        Self {
            name,
            still,
            cells: vec![IVec2::ZERO],
        }
    }

    /// Read once for all tests: the folders of two at a time would be the same.
    fn all() -> &'static [Self] {
        static ALL: LazyLock<Vec<Fixture>> = LazyLock::new(|| {
            let scenes = ["closed_rooms", "houses", "window_room"].map(Fixture::of_scene);
            let worlds = [("village", true), ("flight", false)];
            let worlds = worlds.map(|(name, village)| Fixture::of_world(name, village, 3));
            scenes.into_iter().chain(worlds).collect()
        });
        &ALL
    }

    fn scene(&self) -> Scene {
        let (built, others) = self.still.triangles.split_at(self.still.of_entities);
        let (ground, props) = others.split_at(self.still.of_ground);
        Scene::of([
            (Kind::Built, built),
            (Kind::Ground, ground),
            (Kind::Prop, props),
        ])
    }

    fn probes(&self, apart: Apart) -> Vec<Probes> {
        let scene = self.scene();
        let of_cell = |cell: &IVec2| probes_of(&scene, *cell, apart);
        self.cells.par_iter().map(of_cell).collect()
    }
}

fn sites_of(scene: &Scene, cell: IVec2, apart: Apart) -> Sites {
    let near = scene.around(cell);
    Sites::new(&near, apart)
}

fn probes_of(scene: &Scene, cell: IVec2, apart: Apart) -> Probes {
    let sites = sites_of(scene, cell, apart);
    Probes::new(cell, &scene.around(cell), sites, None)
}

/// How far it is to a triangle, by how much the ray meets it, below 0 if it goes past, and the
/// normal of its front.
fn meets(it: &Triangle, from: DVec3, along: DVec3) -> Option<(f64, f64, DVec3)> {
    let [a, b, c] = it.corners.map(|it| it.as_dvec3());
    let normal = (c - a).cross(b - a);
    let steep = normal.dot(along);
    let distance = normal.dot(a - from) / steep;
    if steep == 0.0 || distance <= 0.0 || distance > f64::from(FAR) + 0.01 {
        return None;
    }
    let at = from + along * distance;
    // In metres from each edge, as it is seen.
    let inside = [[a, b], [b, c], [c, a]]
        .map(|[one, other]| (other - one).cross(normal).normalize().dot(one - at));
    let least = inside.into_iter().fold(f64::MAX, f64::min);
    let most = inside.into_iter().fold(f64::MIN, f64::max);
    let by = least.max(-most);
    Some((distance, by, normal.normalize()))
}

/// What a probe keeps is what going through every triangle gives.
#[test]
fn a_probe_keeps_what_is_there() {
    for fixture in Fixture::all() {
        let triangles = &fixture.still.triangles;
        let probes = fixture.probes(Apart::One);
        // Some of them, as this takes its time.
        let of_cells = probes.iter().flat_map(|it| {
            let corner = (it.cell * hearth::CELL).as_vec2().extend(0.0);
            let places = it.sites.places().iter().zip(&it.seen);
            places.map(move |(at, seen)| (corner + at.as_vec3(), seen))
        });
        let of_cells: Vec<_> = of_cells.collect();
        let some = (100_000_000 / DIRECTIONS / triangles.len()).clamp(8, of_cells.len());
        let step = of_cells.len().div_ceil(some);
        let looks: Vec<_> = of_cells
            .iter()
            .skip(step / 2)
            .step_by(step)
            .flat_map(|(from, seen)| (0..DIRECTIONS).map(move |i| (*from, i, seen[i])))
            .collect();
        let (at_edges, sky): (Vec<_>, Vec<_>) = looks
            .par_iter()
            .map(|(from, i, seen)| {
                let along = directions()[*i].as_dvec3();
                let met = triangles.iter();
                let met = met.filter_map(|it| Some((meets(it, from.as_dvec3(), along)?, it)));
                // Those that it may take, and how far it gets in any case.
                let maybe: Vec<_> = met.filter(|((_, by, _), _)| *by > -1e-4).collect();
                let until = maybe.iter().filter(|((_, by, _), _)| *by > 1e-4);
                let until = until.map(|it| it.0 .0).fold(f64::from(FAR), f64::min);
                let what = format!("{} {from} {along}: {seen:x?}", fixture.name);
                if seen[0] & 0xffff == SKY {
                    assert!(until > f64::from(FAR) - 0.01, "{what}, not {until}");
                    return (maybe.iter().any(|it| it.0 .0 < until), true);
                }
                let distance = f64::from(seen[0] & 0xffff) / 65_534.0 * f64::from(FAR);
                assert!(distance < until + 3e-3, "{what}, not {until}");
                let is_it = |((far, _, normal), it): &&((f64, f64, DVec3), &Triangle)| {
                    let bytes = [0, 8, 16].map(|by| (seen[1] >> by & 255) as f32 / 255.0);
                    let at = [16, 24].map(|by| (seen[0] >> by & 255) as f64 / 127.5 - 1.0);
                    let over = -normal * normal.dot(along).signum() / normal.abs().element_sum();
                    let sign = |it: f64| if it < 0.0 { -1.0 } else { 1.0 };
                    let folded = match over.z < 0.0 {
                        true => [
                            (1.0 - over.y.abs()) * sign(over.x),
                            (1.0 - over.x.abs()) * sign(over.y),
                        ],
                        false => [over.x, over.y],
                    };
                    let same_normal = (0..2).all(|i| (folded[i] - at[i]).abs() < 0.0041);
                    let color = it.color.clamp(Vec3::ZERO, Vec3::ONE);
                    (far - distance).abs() < 3e-3
                        && (same_normal || over.z.abs() < 1e-3)
                        && (color - Vec3::from(bytes)).abs().max_element() < 0.0021
                };
                assert!(maybe.iter().any(|it| is_it(&it)), "{what}, not {until}");
                (
                    maybe
                        .iter()
                        .any(|((far, by, _), _)| *far < until && *by < 1e-4),
                    false,
                )
            })
            .unzip();
        let (at_edges, sky) = [at_edges, sky]
            .map(|it| it.iter().filter(|it| **it).count())
            .into();
        let all = looks.len();
        println!(
            "{}: {} probes, {all} looks, {at_edges} at edges, {sky} to the sky",
            fixture.name,
            of_cells.len()
        );
        assert!(
            all >= 8 * DIRECTIONS && at_edges * 100 < all,
            "{}: {at_edges}",
            fixture.name
        );
    }
}

/// 100,000 rays between places that look like chance, in each.
#[test]
fn the_fast_tree_meets_what_the_exact_one_meets() {
    for fixture in Fixture::all() {
        let triangles = &fixture.still.triangles;
        let scene = fixture.scene();
        let exact = Tree::new(triangles.clone());
        let corners = || triangles.iter().flat_map(|it| it.corners);
        let low = corners()
            .fold(Vec3::MAX, Vec3::min)
            .max(Vec3::new(-192.0, -192.0, -1e4));
        let high = corners()
            .fold(Vec3::MIN, Vec3::max)
            .min(Vec3::new(256.0, 256.0, 1e4));
        let part = |i: u32, what: u32| {
            (crate::random(i as i32, what as i32, 400) >> 12) as f32 / (1 << 20) as f32
        };
        let parts = |i: u32, from: u32| Vec3::from([0, 1, 2].map(|it| part(i, from + it)));
        let edges = (0..100_000u32).into_par_iter().filter(|i| {
            let from = low - 1.0 + parts(*i, 0) * (high - low + 2.0);
            let along = (parts(*i, 3) - 0.5).normalize();
            let cell = cell_of(from);
            let corner = (cell * hearth::CELL).as_vec2().extend(0.0);
            // So that it is the same in the world.
            let from = ((from - corner) * 1024.0).round() / 1024.0;
            let found = scene.around(cell).first_hit(from, along, FAR);
            let expected = exact.first_hit((corner + from).as_dvec3(), along, f64::from(FAR));
            let same = |(a, b): (Hit, light_trace::Hit)| {
                // In a triangle of some hundred metres more is rounded off.
                let [one, two, three] = triangles[b.triangle as usize].corners;
                let size = f64::from(one.distance(two).max(one.distance(three)));
                let off = (f64::from(a.distance) - b.distance).abs();
                a.front == b.front && off < 1e-3 + 6e-6 * size
            };
            // One that starts on a surface is before it or behind it.
            let on_it = expected.is_some_and(|it| it.distance < 1e-4)
                || found.is_some_and(|it| it.distance < 1e-4);
            if on_it
                || found.is_some() == expected.is_some() && found.zip(expected).is_none_or(same)
            {
                return false;
            }
            // Only through an edge of something on its way, or where two surfaces cross.
            let along = along.as_dvec3();
            let mut met = triangles
                .iter()
                .filter_map(|it| meets(it, (corner + from).as_dvec3(), along));
            let far = |it: Option<f64>| it.unwrap_or(f64::INFINITY);
            let here = far(found.map(|it| f64::from(it.distance)));
            let cross = (here - far(expected.map(|it| it.distance))).abs() < 1e-3;
            let is_front = found.is_some_and(|it| it.front);
            let is_known = met.any(|(far, by, normal)| {
                let is_it = (normal.dot(along) < 0.0) == is_front && (far - here).abs() < 1e-3;
                by.abs() < 1e-4 || cross && by > 0.0 && is_it
            });
            let name = fixture.name;
            assert!(
                is_known,
                "{name}: {corner} {from} {along} {found:?} {expected:?}"
            );
            true
        });
        let edges = edges.count();
        println!("{}: {edges} of 100,000 differ", fixture.name);
        assert!(edges < 20, "{}: {edges}", fixture.name);
    }
}

#[test]
fn no_probe_in_a_closed_room_sees_the_sky() {
    let fixture = Fixture::of_scene("closed_rooms");
    for apart in [Apart::One, Apart::Two, Apart::Four] {
        let mut inside = [0; 3];
        for probes in fixture.probes(apart) {
            let corner = (probes.cell * hearth::CELL).as_vec2().extend(0.0);
            for (at, seen) in probes.sites.places().iter().zip(&probes.seen) {
                // 200 m apart, and each farther off the whole metres.
                let at = corner + at.as_vec3();
                for (number, off) in [0.0, 0.25, 0.5].into_iter().enumerate() {
                    let from = at - Vec3::new(200.0 * number as f32 - 2.0, -2.0, 0.0) - off;
                    if from.cmpge(Vec3::ZERO).all() && from.cmple(Vec3::new(4.0, 4.0, 3.0)).all() {
                        inside[number] += 1;
                        assert!(seen.iter().all(|it| it[0] & 0xffff != SKY), "{at}");
                    }
                }
            }
        }
        println!("{apart:?}: {inside:?}");
        assert!(
            apart > Apart::Two || inside.iter().all(|it| *it > 0),
            "{inside:?}"
        );
    }
}

/// How many probes each world has, seen from its middle, and where they give way in a small pool.
#[test]
fn the_worlds_have_room_in_the_pool() {
    for (name, village, most) in [("village_all", true, POOL), ("flight_all", false, 40_000)] {
        let fixture = Fixture::of_world(name, village, 4);
        let scene = fixture.scene();
        let cells = around(IVec2::ZERO, 3);
        let counts: Vec<[usize; 3]> = cells
            .par_iter()
            .map(|cell| {
                [Apart::One, Apart::Two, Apart::Four]
                    .map(|apart| sites_of(&scene, *cell, apart).places().len())
            })
            .collect();
        let count = |i: usize, apart: Apart| counts[i][(apart as usize).ilog2() as usize];
        let wanted: Vec<_> = cells
            .iter()
            .map(|it| Some(Apart::of(*it, CAMERA)))
            .collect();
        let sum = |shares: &[Option<Apart>]| -> usize {
            (0..)
                .zip(shares)
                .filter_map(|(i, it)| Some(count(i, (*it)?)))
                .sum()
        };
        let all = sum(&wanted);
        let sites = cells
            .par_iter()
            .map(|it| (*it, sites_of(&scene, *it, Apart::of(*it, CAMERA))));
        let sites: HashMap<IVec2, Sites> = sites.collect();
        let pack = |(cell, it): (&IVec2, &Sites)| {
            let beside = |beside| sites.get(&(*cell + beside));
            let open = it.open(&scene.around(*cell), beside);
            it.pack(&open, beside).len()
        };
        let words: usize = sites.par_iter().map(pack).sum();
        println!("{name}: {all} probes, {words} words");
        assert!(all <= most && words <= WORDS / 2, "{name}: {all} {words}");
        assert_eq!(share_out(&cells, CAMERA, POOL, count), wanted);
        if village {
            for pool in [all - 1, 131_072, 65_536] {
                let shares = share_out(&cells, CAMERA, pool, count);
                assert!(sum(&shares) <= pool && shares.iter().all(Option::is_some));
                assert!(shares != wanted);
            }
        }
    }
}

/// What the game does before its first picture, until probes come and go with their cells.
#[test]
fn the_village_has_light_from_the_start() {
    let change = Change {
        village: true,
        ..Default::default()
    };
    let folder = Folder::new(village::LEAST_CELLS, change, "hearth_start");
    let started = Instant::now();
    let found = folder.probes(CAMERA.extend(2.0));
    let count: usize = found.cells.iter().map(|it| it.places.len()).sum();
    println!("{count} probes after {:.1?}", started.elapsed());
    assert!(found.missing.is_empty(), "{:?}", found.missing);
    assert_eq!(found.cells.len(), 49);
    assert_eq!(found.cells[0].cell, IVec2::ZERO);
    assert!((200_000..=POOL).contains(&count), "{count}");
}

#[test]
fn a_cell_of_a_world_has_the_same_bytes_on_every_system() {
    let of = |name: &str, apart: Apart| {
        let fixture = Fixture::all().iter().find(|it| it.name == name);
        let scene = fixture.expect("one of them").scene();
        let probes = probes_of(&scene, IVec2::ZERO, apart);
        let to_sun = Vec3::new(-0.5, 0.3, 0.8).normalize();
        let sun = probes.sun(&scene.around(IVec2::ZERO), to_sun, true);
        let words = probes.seen.iter().flatten().flatten();
        let bytes = words
            .chain(sun.iter().flatten())
            .flat_map(|it| it.to_le_bytes());
        // FNV-1a.
        let hash = bytes.fold(0xcbf2_9ce4_8422_2325, |hash: u64, it| {
            (hash ^ u64::from(it)).wrapping_mul(0x100_0000_01b3)
        });
        format!("{hash:x}")
    };
    let found = [of("village", Apart::Two), of("flight", Apart::Four)];
    assert_eq!(found, ["8d07b41469a6b3e8", "7e7f2aebfffa0a1d"]);
}

/// Where the time of one cell goes, on one thread.
#[test]
#[ignore = "what it says is only worth something on a quiet computer"]
fn a_cell_is_ready_in_time() {
    let to_sun = Vec3::new(-0.5, 0.3, 0.8).normalize();
    for (name, village, apart, most) in [
        ("flight_time", false, Apart::Four, 0.1),
        ("village_time", true, Apart::Four, 0.1),
        ("village_time", true, Apart::Two, 0.35),
        ("village_time", true, Apart::One, 2.0),
    ] {
        let fixture = Fixture::of_world(name, village, 4);
        let scene = fixture.scene();
        let near = scene.around(IVec2::ZERO);
        // What is around it has to be there to say which probes see a place.
        let cells = around(IVec2::ZERO, 3).into_par_iter();
        let cells: Vec<_> = cells.map(|it| (it, sites_of(&scene, it, apart))).collect();
        let mut last = Instant::now();
        let mut step = || {
            std::mem::replace(&mut last, Instant::now())
                .elapsed()
                .as_secs_f32()
        };
        let sites = Sites::new(&near, apart);
        let places = step();
        let probes = Probes::new(IVec2::ZERO, &near, sites, None);
        let capture = step();
        probes.sun(&near, to_sun, false);
        let one = step();
        let all = |cell: IVec2| cells.iter().find(|it| it.0 == cell).map(|it| &it.1);
        let by = probes.seen_by(&near, all);
        let seen_by = step();
        let open = probes.sites.open(&near, all);
        Packed::new(&probes, &open, &by, all);
        let packed = step();
        probes.sun(&near, to_sun, true);
        let all = step();
        let shows = places + capture + one + seen_by + packed;
        println!(
            "{name} {apart:?}: {} probes; places {places:.3} s, capture {capture:.3}, the sun \
             {one:.3}, seen by {seen_by:.3}, packed {packed:.3}: {shows:.3}; the sun at all places {all:.3}",
            probes.seen.len(),
        );
        assert!(shows <= most && all <= 2.0 * most);
    }
}
