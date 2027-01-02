use crate::capture::place_of;
use crate::*;
use glam::{IVec2, IVec3, Quat, Vec2, Vec3};
use light_trace::Tree;
use rayon::prelude::*;
use std::collections::HashMap;

/// A box that is closed, turned around its middle.
pub fn box_of(min: [f32; 3], max: [f32; 3], turn: Quat, color: Vec3) -> Vec<Triangle> {
    let (min, max) = (Vec3::from(min), Vec3::from(max));
    let middle = (min + max) / 2.0;
    let mut all = Vec::new();
    for axis in 0..3 {
        let (u, v) = (Vec3::AXES[(axis + 1) % 3], Vec3::AXES[(axis + 2) % 3]);
        let half = (max - min) / 2.0;
        for side in [-1.0, 1.0] {
            let at =
                |a: f32, b: f32| middle + turn * (half * (Vec3::AXES[axis] * side + u * a + v * b));
            let [a, b, c, d] = [at(-1.0, -1.0), at(1.0, -1.0), at(-1.0, 1.0), at(1.0, 1.0)];
            let pairs = match side > 0.0 {
                true => [[a, c, b], [b, c, d]],
                false => [[a, b, c], [b, d, c]],
            };
            all.extend(pairs.map(|corners| Triangle { corners, color }));
        }
    }
    all
}

/// Whole numbers that look like chance.
fn chance(i: u32) -> u32 {
    let x = i.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    let x = (x ^ x >> 15).wrapping_mul(0x846c_a68b);
    x ^ x >> 13
}

fn part(i: u32) -> f32 {
    (chance(i) >> 8) as f32 / (1 << 24) as f32
}

fn turned(part: f32) -> Quat {
    Quat::from_xyzw(0.0, 0.0, part, 1.0).normalize()
}

const ROOM: [[f32; 3]; 2] = [[20.0, 20.0, 0.0], [28.0, 30.0, 3.0]];

/// The first triangles of `others` are ground if there are as many as [`village`] has, and all
/// of them if not.
fn scene_of(built: &[Triangle], others: &[Triangle]) -> Scene {
    let (ground, props) = others.split_at(others.len().min(GROUND));
    Scene::of([
        (Kind::Built, built),
        (Kind::Ground, ground),
        (Kind::Prop, props),
    ])
}

const GROUND: usize = 128 * 128 * 2;

/// Bumpy ground over some cells, rocks on it, a closed room and a house without a wall.
fn village() -> [Vec<Triangle>; 2] {
    let height = |x: i32, y: i32| part((x * 1000 + y) as u32) * 1.5 - 2.0;
    let mut others = Vec::new();
    for i in 0..128 * 128 {
        let [x, y] = [i % 128 - 32, i / 128 - 32];
        let at = |a: i32, b: i32| {
            let (x, y) = (x + a, y + b);
            Vec3::new(x as f32 * 2.0, y as f32 * 2.0, height(x, y))
        };
        let color = Vec3::new(part(i as u32), 0.5, 0.25);
        for corners in [
            [at(0, 0), at(0, 1), at(1, 0)],
            [at(1, 0), at(0, 1), at(1, 1)],
        ] {
            others.push(Triangle { corners, color });
        }
    }
    for i in 0..300 {
        let [x, y] = [0, 1].map(|it| part(i * 2 + it + 77_777) * 250.0 - 62.0);
        let size = 0.3 + part(i + 99_999);
        let turn = turned(part(i));
        let to = [x + size, y + size * 2.0, size];
        others.extend(box_of([x, y, -2.0], to, turn, Vec3::splat(0.4)));
    }
    let wall = |min: [f32; 3], max: [f32; 3]| box_of(min, max, Quat::IDENTITY, Vec3::splat(0.8));
    let [[x, y, z], [far_x, far_y, high]] = ROOM;
    let (w, low) = (0.2, -4.0);
    let built = [
        wall([x - w, y - w, low], [far_x + w, far_y + w, z]),
        wall([x - w, y - w, low], [x, far_y + w, high + w]),
        wall([far_x, y - w, low], [far_x + w, far_y + w, high + w]),
        wall([x - w, y - w, low], [far_x + w, y, high + w]),
        wall([x - w, far_y, low], [far_x + w, far_y + w, high + w]),
        wall([x - w, y - w, high], [far_x + w, far_y + w, high + w]),
        // Over the edge of the cell.
        box_of([58.3, 40.1, -4.0], [70.2, 48.7, 5.3], turned(0.3), Vec3::X),
    ];
    [built.concat(), others]
}

fn probes_of(scene: &Scene, cell: IVec2, apart: Apart) -> Probes {
    let near = scene.around(cell);
    let sites = Sites::new(&near, apart);
    Probes::new(cell, &near, sites, None)
}

/// FNV-1a.
fn hash(words: impl IntoIterator<Item = u32>) -> u64 {
    let bytes = words.into_iter().flat_map(u32::to_le_bytes);
    bytes.fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

#[test]
fn a_cell_gives_the_same_bytes_in_any_order_and_on_any_system() {
    let [built, others] = village();
    let scene = scene_of(&built, &others);
    let all: Vec<_> = [Apart::One, Apart::Two, Apart::Four]
        .into_iter()
        .flat_map(|apart| (0..4).map(move |i| (IVec2::new(i % 2, i / 2), apart)))
        .collect();
    let make = |(cell, apart): &(IVec2, Apart)| {
        let probes = probes_of(&scene, *cell, *apart);
        let near = scene.around(*cell);
        let to_sun = Vec3::new(-0.5, 0.3, 0.8).normalize();
        let sun = [false, true].map(|at_all| probes.sun(&near, to_sun, at_all));
        let seen_by = probes.seen_by(&near, |it| (it == *cell).then_some(&probes.sites));
        let places = probes.sites.places().iter();
        hash(
            places
                .flat_map(|it| it.to_array().map(|it| it as u32))
                .chain(probes.seen.iter().flatten().flatten().copied())
                .chain(sun.iter().flatten().flatten().copied())
                .chain(seen_by.iter().flatten().map(|it| u32::from(*it))),
        )
    };
    let in_order: Vec<_> = all.iter().map(make).collect();
    let mut by_many: Vec<_> = all.par_iter().rev().map(make).collect();
    by_many.reverse();
    assert_eq!(in_order, by_many);
    let of_all = hash(in_order.iter().map(|it| (*it ^ *it >> 32) as u32));
    assert_eq!(of_all, 0xcda2_0d62_6c6e_a2f6, "{of_all:#x}");
}

/// Not even surfaces that close nothing.
#[test]
fn what_is_far_away_changes_nothing() {
    let [built, mut others] = village();
    let near = scene_of(&built, &others).around(IVec2::ZERO);
    for i in 0..200 {
        let angle = Vec3::new(part(i) - 0.5, part(i + 500) - 0.5, 0.0).normalize();
        let at = Vec3::new(32.0, 32.0, part(i + 900) * 300.0) + angle * 400.0;
        let corners = [Vec3::ZERO, Vec3::Y * 90.0, Vec3::X * 90.0].map(|it| it + at);
        others.push(Triangle {
            corners,
            color: Vec3::ONE,
        });
    }
    let all = scene_of(&built, &others).within(IVec2::ZERO, 1e4);
    for apart in [Apart::One, Apart::Two, Apart::Four] {
        let [one, other] = [&near, &all].map(|it| Sites::new(it, apart));
        assert!(one == other, "{apart:?}");
    }
}

#[test]
fn rays_meet_what_the_exact_tree_says() {
    let [built, others] = village();
    let scene = scene_of(&built, &others);
    let all = [built, others].concat();
    let exact = Tree::new(all.clone());
    let near = scene.within(IVec2::ZERO, 1e4);
    let others = (0..100_000u32).into_par_iter().filter(|i| {
        let place = |i: u32| (part(i) * 4096.0).round() / 4096.0;
        let from = Vec3::from([0, 1, 2].map(|it| place(i * 7 + it)));
        let from = (from * Vec3::new(180.0, 180.0, 12.0) - Vec3::new(60.0, 60.0, 4.0)).round();
        let from = from + Vec3::from([3, 4, 5].map(|it| place(i * 7 + it)));
        let along = Vec3::from([0, 1, 2].map(|it| part(i * 5 + it + 800_000) - 0.5)).normalize();
        let found = near.first_hit(from, along, FAR);
        let Some(expected) = exact.first_hit(from.as_dvec3(), along, f64::from(FAR)) else {
            assert!(found.is_none(), "{from} {along}");
            return false;
        };
        let found = found.expect("a surface");
        // The same triangle, by its color and its normal.
        let is_it = |triangle: &Triangle| {
            let alone = scene_of(&[], &[*triangle]).within(IVec2::ZERO, 1e4);
            let hit = alone.first_hit(from, along, FAR);
            hit.is_some_and(|it| {
                let close = (f64::from(it.distance) - expected.distance).abs() < 1e-3;
                close && alone.look(it) == near.look(found)
            })
        };
        assert!((f64::from(found.distance) - expected.distance).abs() < 1e-3);
        if is_it(&exact.triangles()[expected.triangle as usize]) {
            return false;
        }
        // Where two surfaces cross each other.
        assert!(all.iter().any(is_it), "{from} {along}");
        true
    });
    let others = others.count();
    assert!(others < 50, "{others}");
}

#[test]
fn nothing_gets_through_between_two_triangles() {
    let [_, ground] = village();
    let ground = &ground[..GROUND];
    let near = scene_of(&[], ground).within(IVec2::ZERO, 1e4);
    let missed = (0..ground.len() * 20).into_par_iter().filter(|i| {
        // To a place on an edge, and right to a corner.
        let it = &ground[i / 20];
        let [a, b, c] = it.corners;
        let middle = (a + b + c) / 3.0;
        if middle.truncate().abs().max_element() > 60.0 {
            return false;
        }
        let share = part(*i as u32).max(0.0) * f32::from(u8::from(i % 4 != 0));
        let to = [a, b, c][i % 3].lerp([a, b, c][(i + 1) % 3], share);
        let off = Vec3::new(part(*i as u32 + 7) - 0.5, part(*i as u32 + 9) - 0.5, 1.0);
        let from = ((to + off * 20.0) * 4096.0).round() / 4096.0;
        near.first_hit(from, (to - from).normalize(), FAR).is_none()
    });
    assert_eq!(missed.count(), 0);
}

#[test]
fn a_floor_in_pieces_is_met_as_the_exact_tree_says() {
    let sheet = |corners: &[[f32; 3]]| {
        let corners = corners.as_chunks::<3>().0.iter();
        let corners = corners.map(|it| it.map(Vec3::from));
        corners
            .map(|corners| Triangle {
                corners,
                color: Vec3::ONE,
            })
            .collect::<Vec<_>>()
    };
    let (a, b) = (
        [-1.285_888_7, 24.117_188, 0.0],
        [-1.285_644_5, 26.117_188, 0.0],
    );
    let middle = [0, 1, 2].map(|i| (a[i] + b[i]) / 2.0);
    let (west, east) = ([-20.0, 25.0, 0.0], [20.0, 25.0, 0.0]);
    // The edge between both is whole on one side and has a corner in it on the other.
    let split = sheet(&[west, b, a, a, middle, east, middle, b, east]);
    let half = |x: f32, y: f32| [x - 1.285_675, y + 26.012_863, 0.0];
    let (a, b, middle) = (half(11.0, -3.0), half(-11.0, 3.0), half(0.0, 0.0));
    let (west, east) = (half(-3.0, -11.0), half(3.0, 11.0));
    let short = sheet(&[a, west, middle, middle, west, b, a, b, east]);
    let slab = |from: f32, to: f32| {
        box_of(
            [from, 0.0, -1.0],
            [to, 64.0, 0.0],
            Quat::IDENTITY,
            Vec3::ONE,
        )
    };
    let slabs = [slab(-4096.0, 1.0 / 4096.0), slab(1.0 / 4096.0, 10.0)].concat();
    let from = Vec3::new(0.0, 32.0, 4.0);
    // Goes through the edges by less than an `f32` can tell.
    let close = Vec3::new(-0.17577513, -0.8185541, -0.546875);
    for (floor, from, along) in [
        (split, from, close),
        (short, from, close),
        (
            slabs,
            from - Vec3::Z * 3.0,
            Vec3::new(1.041_406_2e-4, 0.0, -1.0),
        ),
    ] {
        let found = scene_of(&[], &floor).around(IVec2::ZERO);
        let found = found.first_hit(from, along, FAR).expect("a floor");
        let expected = Tree::new(floor).first_hit(from.as_dvec3(), along, 192.0);
        let off = f64::from(found.distance) - expected.expect("a floor").distance;
        assert!(off.abs() < 1e-3, "{off}");
    }
}

/// Two triangles of two cells, whose corners are not round numbers in either.
#[test]
fn nothing_gets_through_between_two_cells() {
    let missed = (0..200u32).into_par_iter().map(|i| {
        let x = -part(i) * 3.0;
        let at = |x: f32, y: f32| Vec3::new(x, y, 0.0);
        let floor = [[-50.0, x], [x, 40.0]].map(|[low, high]| {
            let [a, b, c, d] = [at(low, 2.0), at(low, 62.0), at(high, 2.0), at(high, 62.0)];
            [[a, b, c], [b, d, c]].map(|corners| Triangle {
                corners,
                color: Vec3::ONE,
            })
        });
        let near = scene_of(&[], &floor.concat()).around(IVec2::ZERO);
        let to_edge = (0..2000).map(|n| {
            let to = Vec3::new(x, 2.5 + part(n) * 59.0, 0.0);
            let from = to + Vec3::new(part(n + 9) * 9.0 - 4.0, part(n + 99) * 9.0 - 4.0, 4.0);
            let from = (from * 4096.0).round() / 4096.0;
            near.first_hit(from, (to - from).normalize(), FAR)
        });
        to_edge.filter(Option::is_none).count()
    });
    assert_eq!(missed.sum::<usize>(), 0);
}

#[test]
fn a_ray_says_which_side_it_met() {
    let cube = box_of([1.0; 3], [3.0; 3], Quat::IDENTITY, Vec3::ONE);
    let near = scene_of(&cube, &[]).within(IVec2::ZERO, 10.0);
    for axis in Vec3::AXES.into_iter().chain(Vec3::AXES.map(|it| -it)) {
        let middle = Vec3::new(2.1, 2.2, 1.9);
        let inside = near.first_hit(middle, axis, 10.0).expect("a wall");
        let outside = near
            .first_hit(middle + axis * 5.0, -axis, 10.0)
            .expect("a wall");
        assert!(!inside.front && outside.front, "{axis}");
        let distance = inside.distance + outside.distance;
        assert!((distance - 5.0).abs() < 1e-5, "{distance}");
        assert_eq!(near.first_hit(middle + axis * 5.0, -axis, 3.0), None);
    }
}

#[test]
fn probes_stand_closer_around_what_is_built_and_in_nothing() {
    let [built, others] = village();
    let scene = scene_of(&built, &others);
    let near = scene.around(IVec2::ZERO);
    let [one, two, four] =
        [Apart::One, Apart::Two, Apart::Four].map(|apart| Sites::new(&near, apart));
    let counts = [&one, &two, &four].map(|it| it.places().len());
    assert!(
        counts[0] > counts[1] && counts[1] > counts[2] && counts[2] > 256,
        "{counts:?}"
    );
    // The wider ones stay when closer ones come.
    for (wider, closer) in [(&four, &two), (&two, &one)] {
        assert!(wider.places().iter().all(|at| closer.find(*at).is_some()));
    }
    for (sites, apart) in [(&one, Apart::One), (&two, Apart::Two), (&four, Apart::Four)] {
        for (at, number) in sites.places().iter().zip(0..) {
            assert_eq!(sites.find(*at), Some(number));
        }
        // In the room, beside the house, and on the open ground.
        assert_eq!(sites.apart(IVec3::new(24, 25, 1)), Some(apart));
        assert_eq!(sites.apart(IVec3::new(56, 44, 1)), Some(apart));
        assert_eq!(sites.apart(IVec3::new(4, 4, 1)), Some(Apart::Four));
        assert_eq!(sites.apart(IVec3::new(4, 4, 40)), None);
        // In a wall, in a house, in the ground.
        for at in [[28, 24, 1], [62, 44, 2], [4, 4, -4]] {
            assert_eq!(sites.find(at.into()), None, "{at:?}");
        }
        assert!(sites.find(IVec3::new(24, 24, 0)).is_none(), "on the floor");
    }
    // Rocks have none.
    let rocks = scene_of(&[], &others).around(IVec2::ZERO);
    let sites = Sites::new(&rocks, Apart::One);
    assert!(sites.places().iter().all(|at| *at % 4 == IVec3::ZERO));
}

/// Cut out by the exact tree, in the same way for boxes and for the ground.
#[test]
fn no_probe_is_in_a_wall_or_left_out_in_the_open() {
    let boxes = [
        box_of([3.2, 3.2, 1.0], [9.7, 8.1, 7.4], turned(0.4), Vec3::ONE),
        box_of(
            [12.015, 3.0, 1.0],
            [19.985, 9.985, 6.985],
            Quat::IDENTITY,
            Vec3::ONE,
        ),
    ];
    let ground = box_of(
        [-40.0, -40.0, -9.0],
        [100.0, 100.0, 0.5],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let scene = scene_of(&boxes.concat(), &ground);
    let near = scene.around(IVec2::ZERO);
    let sites = Sites::new(&near, Apart::One);
    let distance = |at: Vec3, min: Vec3, max: Vec3, turn: Quat| {
        let middle = (min + max) / 2.0;
        let off = (turn.inverse() * (at - middle)).abs() - (max - min) / 2.0;
        off.max(Vec3::ZERO).length() + off.max_element().min(0.0)
    };
    let mut left_out = 0;
    for at in (0..24 * 12 * 8).map(|i| IVec3::new(i % 24, i / 24 % 12, i / 288 + 1)) {
        let place = at.as_vec3();
        let one = distance(
            place,
            [3.2, 3.2, 1.0].into(),
            [9.7, 8.1, 7.4].into(),
            turned(0.4),
        );
        let other = distance(
            place,
            [12.015, 3.0, 1.0].into(),
            [19.985, 9.985, 6.985].into(),
            Quat::IDENTITY,
        );
        let to_it = one.min(other);
        let is_corner = (0..8).any(|i| {
            let cube = at - IVec3::new(i & 1, i >> 1 & 1, i >> 2);
            sites.apart(cube) == Some(Apart::One)
        });
        // Where either would be right.
        if !is_corner || (to_it - 0.02).abs() < 1e-3 {
            continue;
        }
        left_out += u32::from(to_it < 0.02);
        assert_eq!(sites.find(at).is_none(), to_it < 0.02, "{at}: {to_it}");
    }
    assert!(left_out > 200, "{left_out}");
}

#[test]
fn a_closed_room_sees_no_sky() {
    let [built, others] = village();
    let scene = scene_of(&built, &others);
    for apart in [Apart::One, Apart::Two] {
        let probes = probes_of(&scene, IVec2::ZERO, apart);
        let [low, high] = ROOM.map(Vec3::from);
        let is_in = |at: Vec3| at.cmpgt(low - 0.1).all() && at.cmplt(high + 0.1).all();
        let mut inside = 0;
        for (at, seen) in probes.sites.places().iter().zip(&probes.seen) {
            let from = at.as_vec3();
            inside += u32::from(is_in(from));
            for (i, seen) in seen.iter().enumerate() {
                let place = place_of(*seen, from, i).map(|it| it.0);
                assert!(
                    place.is_some_and(is_in) == is_in(from),
                    "{at} sees {place:?}"
                );
            }
        }
        assert!(inside >= 12, "{inside}");
    }
}

/// Seen by the exact tree, with a house over the edge between two densities.
#[test]
fn a_probe_sees_a_place_that_nothing_stands_before() {
    let [built, others] = village();
    let scene = scene_of(&built, &others);
    let exact = Tree::new([built, others].concat());
    for densities in [
        [Apart::One, Apart::Two],
        [Apart::Two, Apart::Four],
        [Apart::Four, Apart::One],
    ] {
        let [here, there] = [0, 1].map(|x| probes_of(&scene, IVec2::X * x, densities[x as usize]));
        let near = scene.around(IVec2::ZERO);
        let all = |cell: IVec2| match cell.to_array() {
            [0, 0] => Some(&here.sites),
            [1, 0] => Some(&there.sites),
            _ => None,
        };
        let seen_by = here.seen_by(&near, all);
        let find = |at: IVec3| {
            let x = at.x.div_euclid(64);
            let sites = all(IVec2::X * x).expect("one of both");
            (sites, at - IVec3::X * 64 * x)
        };
        let pairs_of = |number: usize| {
            let from = here.sites.places()[number].as_vec3();
            let mut pairs = Vec::new();
            for (i, bits) in seen_by[number].iter().enumerate() {
                let Some((place, normal)) = place_of(here.seen[number][i], from, i) else {
                    continue;
                };
                let place = place + normal * 0.03;
                let (low, high) = (Vec3::new(4.0, 4.0, -9.0), Vec3::new(120.0, 60.0, 99.0));
                let (sites, at) = match place.clamp(low, high) == place {
                    true => find(place.floor().as_ivec3()),
                    false => continue,
                };
                let Some(size) = sites.apart(at).map(|it| it as i32) else {
                    assert_eq!(*bits, 0);
                    continue;
                };
                let first = place.floor().as_ivec3().div_euclid(IVec3::splat(size)) * size;
                for corner in 0..8 {
                    let site = IVec3::new(corner & 1, corner >> 1 & 1, corner >> 2);
                    let site = first + site * size;
                    let (sites, at) = find(site);
                    let sees = bits >> corner & 1 == 1;
                    if sites.find(at).is_none() {
                        assert!(!sees);
                    } else if normal.dot(site.as_vec3() - place) > 1e-3 {
                        pairs.push((place, site.as_vec3(), sees));
                    }
                }
            }
            pairs
        };
        let numbers = (0..here.seen.len()).into_par_iter();
        let pairs: Vec<(Vec3, Vec3, bool)> = numbers.flat_map_iter(pairs_of).collect();
        let wrong = pairs.par_iter().filter(|(place, site, sees)| {
            exact.is_hit(place.as_dvec3(), *site - *place, 1.0) == *sees
        });
        let wrong = wrong.count();
        let blind = pairs.iter().filter(|it| !it.2).count();
        // Past an edge of a triangle, by what is rounded off.
        assert!(wrong * 20_000 < pairs.len(), "{wrong} of {}", pairs.len());
        assert!(blind > 100, "{blind}");
    }
}

/// Its western half has the closer probes.
#[test]
fn a_room_over_two_cells_has_light_on_both_sides() {
    let wall = |min: [f32; 3], max: [f32; 3]| box_of(min, max, Quat::IDENTITY, Vec3::ONE);
    let (w, [x, y, far_x, far_y, high]) = (0.2, [63.0, 16.0, 69.0, 24.0, 3.0]);
    let built = [
        wall([x - w, y - w, -w], [far_x + w, far_y + w, 0.0]),
        wall([x - w, y - w, high], [far_x + w, far_y + w, high + w]),
        wall([x - w, y - w, -w], [x, far_y + w, high + w]),
        wall([far_x, y - w, -w], [far_x + w, far_y + w, high + w]),
        wall([x - w, y - w, -w], [far_x + w, y, high + w]),
        wall([x - w, far_y, -w], [far_x + w, far_y + w, high + w]),
    ];
    let ground = box_of(
        [-40.0, -40.0, -3.0],
        [150.0, 100.0, -0.1],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let scene = scene_of(&built.concat(), &ground);
    let east = probes_of(&scene, IVec2::X, Apart::Two);
    let near = scene.around(IVec2::X);
    for apart in [Apart::One, Apart::Two, Apart::Four] {
        let west = probes_of(&scene, IVec2::ZERO, apart);
        let seen_by = east.seen_by(&near, |cell| match cell.to_array() {
            [0, 0] => Some(&west.sites),
            [1, 0] => Some(&east.sites),
            _ => None,
        });
        let mut places = 0;
        for ((at, seen), seen_by) in east.sites.places().iter().zip(&east.seen).zip(&seen_by) {
            let at = at.as_vec3();
            let is_in = at.x < 5.0 && at.y > 16.0 && at.y < 24.0 && at.z > 0.0 && at.z < 3.0;
            for i in (0..DIRECTIONS).filter(|_| is_in) {
                let (place, _) = place_of(seen[i], at, i).expect("a wall");
                if place.x < 0.0 {
                    places += 1;
                    assert!(
                        apart == Apart::Four || seen_by[i] != 0,
                        "{apart:?}: {place}"
                    );
                }
            }
        }
        assert!(places > 20, "{places}");
    }
}

#[test]
fn a_surface_that_closes_nothing_has_probes_on_both_sides() {
    let sheet = |corners: [[f32; 3]; 4]| {
        let [a, b, c, d] = corners.map(Vec3::from);
        [[a, b, c], [b, d, c]].map(|corners| Triangle {
            corners,
            color: Vec3::ONE,
        })
    };
    let flat = |from: f32, to: f32, z: f32| {
        sheet([[from, from, z], [from, to, z], [to, from, z], [to, to, z]])
    };
    let ground = flat(-100.0, 200.0, 0.1);
    let roof = flat(10.0, 20.0, 3.1);
    // As thin as it can be, and not on a whole metre.
    let wall = sheet([
        [40.5, 10.0, 0.0],
        [40.5, 20.0, 0.0],
        [40.5, 10.0, 5.9],
        [40.5, 20.0, 5.9],
    ]);
    let built = [roof, wall].concat();
    let near = scene_of(&built, &ground).around(IVec2::ZERO);
    let sites = Sites::new(&near, Apart::One);
    for at in [[15, 15, 2], [15, 15, 4], [40, 15, 3], [41, 15, 3]] {
        assert!(sites.find(at.into()).is_some(), "{at:?}");
    }
    assert!(sites.places().iter().all(|it| it.z > 0));
}

/// A box that is closed has none inside, whatever touches it, is above it or is cut into it.
#[test]
fn what_is_closed_has_no_probes_inside() {
    let cube = box_of(
        [8.0, 8.0, 0.0],
        [12.0, 12.0, 4.0],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let triangle = |corners: [[f32; 3]; 3]| {
        let corners = corners.map(Vec3::from);
        Triangle {
            corners,
            color: Vec3::ONE,
        }
    };
    let flag = triangle([[8.0, 8.0, 4.0], [12.0, 8.0, 4.0], [10.0, 6.0, 4.0]]);
    // Both triangles at an edge get one corner more, very close to another.
    let (from, to) = (Vec3::new(8.0, 8.0, 4.0), Vec3::new(12.0, 8.0, 4.0));
    let new = Vec3::new(8.000_1, 8.0, 4.0);
    let cut = cube.iter().flat_map(|it| {
        let on_edge = it.corners.contains(&from) && it.corners.contains(&to);
        let piece = |gone: Vec3| {
            let corners = it.corners.map(|at| if at == gone { new } else { at });
            Triangle { corners, ..*it }
        };
        if on_edge {
            vec![piece(from), piece(to)]
        } else {
            vec![*it]
        }
    });
    let cut: Vec<_> = cut.collect();
    assert_eq!(cut.len(), 14);
    let above = box_of(
        [-100.0, -100.0, 160.0],
        [125.0, 125.0, 220.0],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let mut with_flag = cube.clone();
    with_flag.push(flag);
    let ground = box_of(
        [-90.0, -90.0, -5.0],
        [150.0, 150.0, -0.3],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    for (i, built) in [cube.clone(), with_flag, cut, [cube, above].concat()]
        .iter()
        .enumerate()
    {
        let near = scene_of(built, &ground).around(IVec2::ZERO);
        let sites = Sites::new(&near, Apart::One);
        let inside = |at: &&IVec3| {
            at.cmpge(IVec3::new(8, 8, 0)).all() && at.cmple(IVec3::new(12, 12, 4)).all()
        };
        assert_eq!(sites.places().iter().filter(inside).count(), 0, "{i}");
        assert!(sites.find(IVec3::new(7, 10, 2)).is_some(), "{i}");
    }
}

#[test]
fn what_is_under_the_ground_takes_no_probes_from_above_it() {
    let [_, mut others] = village();
    others.truncate(GROUND);
    let wall = |min: [f32; 3], max: [f32; 3]| box_of(min, max, Quat::IDENTITY, Vec3::ONE);
    let buried = wall([4.0, 4.0, -16.0], [20.0, 20.0, -12.0]);
    // From 30 to 40 m, with half a metre of floor, ceiling and walls.
    let cellar = [
        wall([29.5, 29.5, -9.5], [40.5, 40.5, -9.0]),
        wall([29.5, 29.5, -5.0], [40.5, 40.5, -4.5]),
        wall([29.5, 29.5, -9.5], [30.0, 40.5, -4.5]),
        wall([40.0, 29.5, -9.5], [40.5, 40.5, -4.5]),
        wall([29.5, 29.5, -9.5], [40.5, 30.0, -4.5]),
        wall([29.5, 40.0, -9.5], [40.5, 40.5, -4.5]),
    ];
    let built = [buried, cellar.concat()].concat();
    let near = scene_of(&built, &others).around(IVec2::ZERO);
    let bare = scene_of(&[], &others).around(IVec2::ZERO);
    let bare = Sites::new(&bare, Apart::Four);
    for apart in [Apart::One, Apart::Two, Apart::Four] {
        let sites = Sites::new(&near, apart);
        assert!(
            bare.places().iter().all(|it| sites.find(*it).is_some()),
            "{apart:?}"
        );
        let under = sites.places().iter().filter(|it| it.z < -2);
        let (mut rooms, mut all) = (0, 0);
        for at in under {
            all += 1;
            let low = at.cmpgt(IVec3::new(30, 30, -9)).all();
            rooms += u32::from(low && at.cmplt(IVec3::new(40, 40, -5)).all());
        }
        assert_eq!(rooms, all, "{apart:?}");
        assert!(apart == Apart::Four || rooms > 10, "{apart:?}: {rooms}");
    }
}

#[test]
fn what_is_too_far_away_is_so_whatever_is_beside_it() {
    let ground = box_of(
        [-200.0, -200.0, -9.0],
        [400.0, 200.0, 0.0],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let wall = box_of(
        [260.0, 15.0, 0.0],
        [261.0, 30.0, 120.0],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let corners = [
        [255.0, 2.0, -10.0],
        [260.0, 2.0, -10.0],
        [260.0, 3.0, -10.0],
    ];
    let corners = corners.map(Vec3::from);
    let beside = [
        wall.clone(),
        vec![Triangle {
            corners,
            color: Vec3::ONE,
        }],
    ]
    .concat();
    for built in [wall, beside] {
        let near = scene_of(&built, &ground).around(IVec2::ZERO);
        let (from, along) = (Vec3::new(161.7, 23.6, 0.01), Vec3::new(1.0, 0.0, 1.0));
        assert!(!near.is_hit(from, along, FAR));
    }
}

#[test]
fn closer_probes_keep_what_the_wider_ones_saw() {
    let [built, others] = village();
    let scene = scene_of(&built, &others);
    let wide = probes_of(&scene, IVec2::ZERO, Apart::Two);
    let fresh = probes_of(&scene, IVec2::ZERO, Apart::One);
    // Without anything around only what was known can come out the same.
    let near = scene.around(IVec2::ZERO);
    let nothing = Scene::default().around(IVec2::ZERO);
    let kept = Probes::new(IVec2::ZERO, &near, fresh.sites.clone(), Some(&wide));
    assert!(kept == fresh);
    let kept = Probes::new(IVec2::ZERO, &nothing, fresh.sites.clone(), Some(&wide));
    for (at, seen) in kept.sites.places().iter().zip(&kept.seen) {
        let is_known = wide.sites.find(*at).is_some();
        assert_eq!(is_known, seen.iter().any(|it| it[0] != SKY), "{at}");
    }
}

#[test]
fn what_sees_a_place_is_looked_up_again_where_probes_changed() {
    let [built, others] = village();
    // One more house at each side of the cell, as few others are at its edges.
    let sides = [
        [-9.0, 20.0],
        [20.0, -9.0],
        [20.0, 60.0],
        [-9.0, -9.0],
        [60.0, -9.0],
        [-9.0, 60.0],
        [66.0, 66.0],
    ];
    let houses = sides.map(|[x, y]| {
        box_of(
            [x, y, -4.0],
            [x + 7.9, y + 7.9, 4.0],
            turned(0.1),
            Vec3::ONE,
        )
    });
    let scene = scene_of(&[built, houses.concat()].concat(), &others);
    let probes = probes_of(&scene, IVec2::ZERO, Apart::Two);
    let near = scene.around(IVec2::ZERO);
    let cells = (0..9).map(|i| IVec2::new(i % 3, i / 3) - 1);
    let sites = |cell: IVec2, apart: Apart| {
        let near = scene.around(cell);
        Sites::new(&near, apart)
    };
    let mut all: HashMap<_, _> = cells
        .clone()
        .map(|it| (it, sites(it, Apart::Two)))
        .collect();
    let mut seen_by = probes.seen_by(&near, |it| all.get(&it));
    for cell in cells {
        let before = all.remove(&cell).expect("one of them");
        for now in [None, Some(sites(cell, Apart::One)), Some(before)] {
            let old = seen_by.clone();
            match now {
                Some(now) => all.insert(cell, now),
                None => all.remove(&cell),
            };
            probes.look_again(&mut seen_by, &near, |it| all.get(&it), |it| it == cell);
            assert!(seen_by != old, "{cell}");
            assert!(
                seen_by == probes.seen_by(&near, |it| all.get(&it)),
                "{cell}"
            );
        }
    }
}

/// What `hearth.glsl` makes of a record is what the places say.
#[test]
fn a_packed_cell_says_the_same_as_its_places() {
    let [built, others] = village();
    let scene = scene_of(&built, &others);
    let all: HashMap<IVec2, Sites> = (0..9)
        .map(|i| IVec2::new(i % 3, i / 3) - 1)
        .map(|it| (it, Sites::new(&scene.around(it), Apart::One)))
        .collect();
    let sites = &all[&IVec2::ZERO];
    let near = scene.around(IVec2::ZERO);
    let open = sites.open(&near, |it| all.get(&it));
    let words = sites.pack(&open, |it| all.get(&it));
    let (lowest, layers) = sites.heights();
    let side = CELL / BLOCK;
    let filled = |at: IVec3, size: i32| {
        let cell = at.truncate().div_euclid(IVec2::splat(CELL));
        let sites = &all[&cell];
        let at = at - (cell * CELL).extend(0);
        // Only probes that are closer say how close they are.
        let apart = sites.apart(at);
        apart.is_some_and(|it| it as i32 <= size)
    };
    let (mut inside, mut opened) = ([0; 2], [0; 2]);
    for i in 0..CELL * CELL * BLOCK * layers as i32 {
        let at = IVec3::new(i % CELL, i / CELL % CELL, i / CELL.pow(2)) + IVec3::Z * lowest * BLOCK;
        let (block, within) = (
            at.div_euclid(IVec3::splat(BLOCK)),
            at.rem_euclid(IVec3::splat(BLOCK)),
        );
        let table = ((block.z - lowest) * side + block.y) * side + block.x;
        let record = words[table as usize] as usize;
        if record == 0 {
            assert!(
                sites.find(at).is_none() && sites.apart(at).is_none(),
                "{at}"
            );
            continue;
        }
        let record = &words[record..record + RECORD];
        let bit = within.x + within.y * 4 + within.z * 16;
        let has = |first: usize| {
            let both = u64::from(record[first]) | u64::from(record[first + 1]) << 32;
            (both >> bit & 1 == 1, (both & ((1 << bit) - 1)).count_ones())
        };
        let (is_there, before) = has(1);
        assert_eq!(sites.find(at), is_there.then(|| record[0] + before), "{at}");
        assert_eq!(has(3).0, filled(at, 1), "{at}");
        let corners = (0..8).map(|i| at + IVec3::new(i & 1, i >> 1 & 1, i >> 2));
        let has_probe = |it: &IVec3| {
            let cell = it.truncate().div_euclid(IVec2::splat(CELL));
            all[&cell].find(it - (cell * CELL).extend(0)).is_some()
        };
        let corners = corners.filter(has_probe).map(|it| it.as_vec3());
        let corners: Vec<_> = corners.collect();
        // Each tenth one, as this asks for its rays again.
        if i % 10 == 0 {
            let is_open = filled(at, 1) && near.is_open(at.as_vec3(), 1.0, &corners);
            assert_eq!(has(10).0, is_open, "{at}");
            opened[usize::from(is_open)] += i32::from(filled(at, 1));
        }
        // One that is deep inside has nothing but such cubes two metres around it, but for what
        // is under the ground.
        let (is_inside, is_deep) = (has(5).0, has(8).0);
        assert!(is_inside || !is_deep, "{at}");
        let reach = if is_deep { 2 } else { i32::from(is_inside) };
        for i in 0..8 * reach.pow(3) {
            let across = 2 * reach;
            let there = at + IVec3::new(i % across, i / across % across, i / across.pow(2)) - reach;
            let beside = |up: i32| filled(there + IVec3::Z * up, 1);
            let is_covered = beside(0) || (1..64).any(beside) && !(-64..0).any(beside);
            assert!(is_covered, "{at} {there}");
        }
        inside[0] += i32::from(is_inside);
        inside[1] += i32::from(is_deep);
    }
    assert!(inside[1] > 1000 && inside[0] > inside[1], "{inside:?}");
    assert!(opened.iter().all(|it| *it > 10), "{opened:?}");
}

/// A cube is open unless it has a place that is shut off from its probes.
#[test]
fn a_room_in_a_cube_shuts_it() {
    let solid = |from: [f32; 3], to: [f32; 3]| box_of(from, to, Quat::IDENTITY, Vec3::ONE);
    let ground = solid([-200.0, -200.0, -9.0], [200.0, 200.0, 0.1]);
    let corners = (0..8).map(|i| IVec3::new(i & 1, i >> 1 & 1, i >> 2).as_vec3());
    let corners: Vec<_> = corners.map(|it| it + Vec3::new(20.0, 20.0, 1.0)).collect();
    let is_open = |built: &[Triangle]| {
        let near = scene_of(built, &ground).around(IVec2::ZERO);
        near.is_open(corners[0], 1.0, &corners)
    };
    let (from, to) = ([20.2, 20.2, 1.2], [20.8, 20.8, 1.8]);
    let block = solid(from, to);
    assert!(is_open(&[]) && is_open(&block));
    // Its walls are seen from both sides.
    let room = [block, solid([20.25, 20.25, 1.25], [20.75, 20.75, 1.75])];
    let [outside, inside] = room;
    let turned = inside.into_iter().map(|mut it| {
        it.corners.swap(1, 2);
        it
    });
    let room: Vec<_> = outside.into_iter().chain(turned).collect();
    assert!(!is_open(&room));
    // One that is between all places that are spread over the cube.
    let hall = |inside: [[f32; 3]; 2]| {
        let [low, high] = inside.map(Vec3::from);
        let walls = solid((low - 0.2).into(), (high + 0.2).into());
        let inside = solid(low.into(), high.into()).into_iter().map(|mut it| {
            it.corners.swap(1, 2);
            it
        });
        walls.into_iter().chain(inside).collect::<Vec<_>>()
    };
    let hall = hall([[20.12, 10.0, 0.5], [20.95, 30.0, 3.0]]);
    let near = scene_of(&hall, &ground).around(IVec2::ZERO);
    let corners_of = |at: Vec3, size: f32| {
        let all = (0..8).map(|i| at + IVec3::new(i & 1, i >> 1 & 1, i >> 2).as_vec3() * size);
        let free = all.filter(|it| !near.is_inside(*it));
        free.collect::<Vec<_>>()
    };
    let at = Vec3::new(20.0, 20.0, 2.0);
    assert!(!near.is_open(at, 2.0, &corners_of(at, 2.0)));
    // And none of its probes sees the lower half of a notch, which another place there does.
    let notch = [
        solid([20.0, 20.0, 1.0], [20.35, 21.0, 1.6]),
        solid([20.65, 20.0, 1.0], [21.0, 21.0, 1.6]),
    ];
    assert!(is_open(&notch.concat()));
}

/// Of slabs, so that a ray to a probe can go along the edge of one.
#[test]
fn a_narrow_hall_shuts_its_cubes() {
    let solid = |from: [f32; 3], to: [f32; 3]| box_of(from, to, Quat::IDENTITY, Vec3::ONE);
    let ground = solid([-200.0, -200.0, -9.0], [200.0, 200.0, -0.1]);
    // Anywhere, and with walls where the places in a cube are.
    let halls = (0..40).flat_map(|i| {
        let from = 30.013 + (i / 4) as f32 * 0.25;
        let on_metres = 30.0 + i as f32 * 0.05;
        let wide = [0.35, 0.6, 0.83, 0.5][i % 4];
        [(from, from + wide), (on_metres, on_metres + wide)]
    });
    for ((from, to), size) in halls.flat_map(|it| [(it, 1), (it, 2)]) {
        let walls = [
            solid([from - 0.2, 7.8, -0.2], [to + 0.2, 52.2, 0.0]),
            solid([from - 0.2, 7.8, 2.5], [to + 0.2, 52.2, 2.7]),
            solid([from - 0.2, 7.8, 0.0], [from, 52.2, 2.5]),
            solid([to, 7.8, 0.0], [to + 0.2, 52.2, 2.5]),
            solid([from, 7.8, 0.0], [to, 8.0, 2.5]),
            solid([from, 52.0, 0.0], [to, 52.2, 2.5]),
        ];
        let near = scene_of(&walls.concat(), &ground).around(IVec2::ZERO);
        let apart = if size == 1 { Apart::One } else { Apart::Two };
        let sites = Sites::new(&near, apart);
        let first = from as i32 / size * size;
        // None of its probes is in the hall.
        if first as f32 > from || to > (first + size) as f32 {
            continue;
        }
        for at in (8..11).flat_map(|i| [IVec3::new(first, i * 2, 0), IVec3::new(first, i * 2, 2)]) {
            let corners = (0..8).map(|i| at + IVec3::new(i & 1, i >> 1 & 1, i >> 2) * size);
            let corners = corners.filter(|it| sites.find(*it).is_some());
            let corners: Vec<_> = corners.map(|it| it.as_vec3()).collect();
            let is_open = near.is_open(at.as_vec3(), size as f32, &corners);
            assert!(!is_open, "{from} to {to}, {size} m from {at}");
        }
    }
}

/// What has no bottom, stands right on the ground or reaches into something else hides nothing.
#[test]
fn what_is_in_something_shuts_no_cube() {
    let solid = |from: [f32; 3], to: [f32; 3]| box_of(from, to, Quat::IDENTITY, Vec3::ONE);
    let without_bottoms = |all: &[Triangle]| -> Vec<Triangle> {
        let is_bottom = |it: &&Triangle| it.corners.iter().all(|it| it.z == 0.0);
        all.iter().filter(|it| !is_bottom(it)).copied().collect()
    };
    let step = |i: i32| {
        let at = 30.3 + i as f32 * 0.4;
        solid([at, 28.8, 0.0], [at + 0.4, 31.8, 0.25 * (i + 1) as f32])
    };
    let stair: Vec<_> = (0..8).flat_map(step).collect();
    // A board that goes 2 cm into the wall beside the stair.
    let wall = solid([29.0, 31.8, 0.0], [34.0, 32.1, 4.0]);
    let board = solid([30.0, 31.75, 2.5], [33.0, 31.82, 2.6]);
    let board = [&stair[..], &wall, &board].concat();
    let far = 200.0;
    let plane = [
        [[-far, -far], [-far, far], [far, -far]],
        [[far, far], [far, -far], [-far, far]],
    ];
    let plane = plane.map(|it| Triangle {
        corners: it.map(|[x, y]| Vec3::new(x, y, 0.0)),
        color: Vec3::ONE,
    });
    let rock = box_of([30.3, 29.2, 0.1], [33.1, 32.1, 3.3], turned(0.3), Vec3::ONE);
    for (what, built, high) in [
        ("a stair", stair.clone(), 0.0),
        ("without bottoms", without_bottoms(&stair), 0.0),
        ("with a board", board, 0.0),
        ("a rock in the ground", rock, 0.6),
    ] {
        let plane = plane.map(|mut it| {
            it.corners = it.corners.map(|it| it + Vec3::Z * high);
            it
        });
        // One that is an entity, too. What is sunk into it is only known to be if it is closed.
        let on_entity = match high > 0.0 {
            true => [&built[..], &solid([-far, -far, -9.0], [far, far, high])].concat(),
            false => [&built[..], &plane].concat(),
        };
        for scene in [scene_of(&built, &plane), scene_of(&on_entity, &[])] {
            let near = scene.around(IVec2::ZERO);
            for apart in [Apart::One, Apart::Two] {
                let sites = Sites::new(&near, apart);
                let size = apart as i32;
                let places = (0..512).map(|i| IVec3::new(i % 8, i / 8 % 8, i / 64));
                let places = places.map(|it| it * size + IVec3::new(28, 28, -2));
                let mut cubes = 0;
                for from in places.filter(|it| sites.is_filled(*it, apart)) {
                    let corners = (0..8).map(|i| IVec3::new(i & 1, i >> 1 & 1, i >> 2));
                    let corners = corners.map(|it| from + it * size);
                    let corners = corners.filter(|it| sites.find(*it).is_some());
                    let corners: Vec<_> = corners.map(|it| it.as_vec3()).collect();
                    let is_open = near.is_open(from.as_vec3(), size as f32, &corners);
                    // One that is all in it has none.
                    assert!(
                        is_open || corners.is_empty(),
                        "{what}: {size} m from {from}"
                    );
                    cubes += 1;
                }
                assert!(cubes > 20, "{what}: {cubes}");
            }
        }
    }
}

#[test]
fn the_sun_reaches_what_nothing_stands_before() {
    let ground = box_of(
        [-200.0, -200.0, -9.0],
        [200.0, 200.0, 0.1],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    // The sun comes from behind it, 45 degrees high: 10 m of shadow.
    let wall = box_of(
        [30.0, -200.0, -1.0],
        [30.5, 200.0, 10.1],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let scene = scene_of(&wall, &ground);
    let near = scene.around(IVec2::ZERO);
    let sites = Sites::new(&near, Apart::Two);
    let probes = Probes::new(IVec2::ZERO, &near, sites, None);
    let to_sun = Vec3::new(-1.0, 0.0, 1.0).normalize();
    let [one, all] = [false, true].map(|at_all| probes.sun(&near, to_sun, at_all));
    let (mut lit, mut dark, mut parts) = (0, 0, 0);
    for (number, at) in probes.sites.places().iter().enumerate() {
        for i in 0..DIRECTIONS {
            let share = |of: &[[u32; 8]]| of[number][i / 8] >> (i % 8 * 4) & 15;
            let (one, all) = (share(&one), share(&all));
            let Some((place, normal)) = place_of(probes.seen[number][i], at.as_vec3(), i) else {
                assert_eq!((one, all), (0, 0));
                continue;
            };
            let away = place.x - 30.5;
            let expected = match () {
                _ if normal.z > 0.9 && place.z < 1.0 => !(0.0..10.0).contains(&away),
                _ => normal.dot(to_sun) > 0.1,
            };
            if away.abs() > 0.05 && (away - 10.0).abs() > 0.05 {
                assert_eq!(one, 15 * u32::from(expected), "{at} {place}");
            }
            lit += u32::from(all == 15);
            dark += u32::from(all == 0);
            parts += u32::from(all % 15 > 0);
            // Far from the edge of the shadow all are alike.
            let wide = place.distance_squared(at.as_vec3()) / (at.z as f32 - 0.1) * 0.5;
            if normal.z > 0.9 && away > wide && away < 10.0 - wide {
                assert_eq!(all, 0, "{at} {place}");
            }
        }
    }
    assert!(
        lit > 1000 && dark > 1000 && parts > 100,
        "{lit} {dark} {parts}"
    );
}

#[test]
fn directions_are_spread_evenly() {
    let sum: Vec3 = directions().iter().sum();
    assert!(sum.length() < 0.2, "{sum}");
    for (i, along) in directions().iter().enumerate() {
        assert!((along.length() - 1.0).abs() < 1e-6);
        let next = directions().iter().enumerate().filter(|it| it.0 != i);
        let next = next.map(|it| it.1.dot(*along)).fold(-1.0, f32::max);
        // 20 to 30 degrees.
        assert!((0.87..0.95).contains(&next), "{i}: {next}");
        // The same from four sides.
        let turned = Vec3::new(-along.y, along.x, along.z);
        assert!(directions().contains(&turned), "{i}");
    }
}

#[test]
fn a_cell_is_as_dense_as_it_is_near() {
    let of = |x: i32, y: i32, camera: [f32; 2]| Apart::of(IVec2::new(x, y), camera.into());
    assert_eq!(of(0, 0, [10.0, 32.0]), Apart::One);
    assert_eq!(of(-1, 0, [31.9, 32.0]), Apart::One);
    assert_eq!(of(-1, 0, [32.0, 32.0]), Apart::Two);
    assert_eq!(of(1, 1, [60.0, 60.0]), Apart::One);
    assert_eq!(of(2, -2, [60.0, 60.0]), Apart::Two);
    assert_eq!(of(3, 0, [60.0, 60.0]), Apart::Four);
    assert_eq!(of(-3, -3, [-1.0, -1.0]), Apart::Two);
}

#[test]
fn a_short_pool_takes_from_the_farthest() {
    let cells: Vec<_> = (0..49).map(|i| IVec2::new(i % 7, i / 7) - 3).collect();
    let camera = Vec2::new(20.0, 30.0);
    // Each has another number.
    let of_cell = |cell: IVec2, apart: Apart| match apart {
        Apart::One => 1000 + cell.x.unsigned_abs() as usize,
        Apart::Two => 200 + 10 * cell.y.unsigned_abs() as usize,
        Apart::Four => 30 + cell.x.unsigned_abs() as usize,
    };
    let count = |i: usize, apart: Apart| of_cell(cells[i], apart);
    let wanted: Vec<_> = cells
        .iter()
        .map(|it| Some(Apart::of(*it, camera)))
        .collect();
    let sum = |shares: &[Option<Apart>]| -> usize {
        (0..)
            .zip(shares)
            .filter_map(|(i, it)| Some(count(i, (*it)?)))
            .sum()
    };
    let all = sum(&wanted);
    assert_eq!(share_out(&cells, camera, all, count), wanted);
    let away = |i: usize| ((cells[i].as_vec2() + 0.5) * 64.0).distance(camera);
    for most in (49 * 33..all).step_by(137) {
        let shares = share_out(&cells, camera, most, count);
        assert!(sum(&shares) <= most && shares.iter().all(Option::is_some));
        // Of two that wanted the same the nearer one has no fewer.
        for (i, j) in (0..49 * 49).map(|i| (i % 49, i / 49)) {
            if wanted[i] == wanted[j] && away(i) < away(j) {
                assert!(shares[i] <= shares[j], "{most}");
            }
        }
        // The list may come in another order.
        let turned: Vec<_> = cells.iter().rev().copied().collect();
        let count = |i: usize, apart: Apart| of_cell(turned[i], apart);
        let mut others = share_out(&turned, camera, most, count);
        others.reverse();
        assert_eq!(shares, others);
    }
    let too_few = share_out(&cells, camera, 300, count);
    assert!(sum(&too_few) <= 300 && too_few.iter().flatten().count() > 8);
    assert_eq!(too_few[24], Some(Apart::Four));
}

#[test]
fn a_scene_has_the_cells_that_light_what_is_in_it() {
    // The cubes at its sides go on into the cells beside it.
    let floor = box_of(
        [-64.0, 0.0, -1.0],
        [127.9, 65.0, 0.0],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let scene = scene_of(&[], &floor);
    let expected = (0..15).map(|i| IVec2::new(i % 5 - 2, i / 5 - 1));
    assert_eq!(scene.cells(), expected.collect::<Vec<_>>());
}

/// Of places all over what is seen from above, how many are in no cube with probes.
fn without_cubes(near: &Near, sites: &Sites) -> usize {
    let places = (0..320 * 320).map(|i| Vec2::new((i % 320) as f32, (i / 320) as f32) * 0.2 + 0.07);
    let is_without = |at: &Vec2| {
        let hit = near.first_hit(at.extend(500.0), -Vec3::Z, 1000.0);
        let height = 500.0 - hit.expect("a surface").distance;
        let at = at.extend(height + 0.03).floor().as_ivec3();
        sites.apart(at).is_none()
    };
    places.filter(is_without).count()
}

#[test]
fn every_place_on_a_slope_is_between_probes() {
    let hills = |x: f32, y: f32| 6.0 * ((x * 0.13).sin() + (y * 0.11 + 1.0).sin());
    let diagonal = |x: f32, y: f32| (x + y) * 0.707;
    let steep = |x: f32, _: f32| 0.5 + 5.0 * x;
    for height in [&hills as &dyn Fn(f32, f32) -> f32, &diagonal, &steep] {
        let mut ground = Vec::new();
        for i in 0..100 * 100 {
            let at = |a: i32, b: i32| {
                let (x, y) = ((i % 100 - 18 + a) as f32, (i / 100 - 18 + b) as f32);
                Vec3::new(x, y, height(x, y))
            };
            for corners in [
                [at(0, 0), at(0, 1), at(1, 0)],
                [at(1, 0), at(0, 1), at(1, 1)],
            ] {
                ground.push(Triangle {
                    corners,
                    color: Vec3::ONE,
                });
            }
        }
        let near = Scene::of([
            (Kind::Built, &[]),
            (Kind::Ground, &ground),
            (Kind::Prop, &[]),
        ]);
        let near = near.around(IVec2::ZERO);
        assert_eq!(without_cubes(&near, &Sites::new(&near, Apart::Four)), 0);
    }
}

#[test]
fn a_field_over_a_dungeon_has_its_probes() {
    let [_, mut others] = village();
    others.truncate(GROUND);
    let slab = |min: [f32; 3], max: [f32; 3]| box_of(min, max, Quat::IDENTITY, Vec3::ONE);
    let dungeon = [
        slab([10.0, 10.0, -31.0], [50.0, 50.0, -30.0]),
        slab([10.0, 10.0, -26.0], [50.0, 50.0, -25.0]),
    ]
    .concat();
    let near = scene_of(&dungeon, &others).around(IVec2::ZERO);
    for apart in [Apart::One, Apart::Four] {
        assert_eq!(without_cubes(&near, &Sites::new(&near, apart)), 0);
    }
    // The same without any ground that is called so.
    let floor = slab([-90.0, -90.0, 0.0], [150.0, 150.0, 1.0]);
    let near = scene_of(&[dungeon, floor].concat(), &[]).around(IVec2::ZERO);
    for apart in [Apart::One, Apart::Four] {
        let sites = Sites::new(&near, apart);
        assert_eq!(without_cubes(&near, &sites), 0);
        assert!(sites.find(IVec3::new(12, 12, 4)).is_some());
    }
}

#[test]
fn a_surface_that_is_there_twice_makes_nothing_solid() {
    let slab = box_of(
        [8.0, 8.0, 3.0],
        [12.0, 12.0, 4.0],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let is_top = |it: &&Triangle| it.corners.iter().all(|at| at.z == 4.0);
    let top: Vec<_> = slab.iter().filter(is_top).copied().collect();
    assert_eq!(top.len(), 2);
    // Cut along the other diagonal, too: each has its corner that is not on it.
    let along = |it: &Triangle, other: &Triangle| {
        let i = (0..3)
            .find(|i| !other.corners.contains(&it.corners[*i]))
            .expect("a corner");
        let far = (0..3)
            .find(|i| !it.corners.contains(&other.corners[*i]))
            .expect("a corner");
        let corners = [it.corners[i], it.corners[(i + 1) % 3], other.corners[far]];
        Triangle { corners, ..*it }
    };
    let across = vec![along(&top[0], &top[1]), along(&top[1], &top[0])];
    let ground = box_of(
        [-90.0, -90.0, -5.0],
        [150.0, 150.0, 0.0],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    for twice in [vec![], top, across] {
        for built in [
            [slab.clone(), twice.clone()].concat(),
            [twice, slab.clone()].concat(),
        ] {
            let near = scene_of(&built, &ground).around(IVec2::ZERO);
            let sites = Sites::new(&near, Apart::One);
            let under = (0..18).map(|i| IVec3::new(9 + i % 3, 9 + i / 3 % 3, 1 + i / 9));
            assert!(under.clone().all(|at| sites.find(at).is_some()));
        }
    }
}

#[test]
fn a_ray_ends_where_the_surroundings_end() {
    let wall = box_of(
        [255.0, 0.0, 0.0],
        [265.0, 30.0, 50.0],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let near = scene_of(&wall, &[]).around(IVec2::ZERO);
    let mut met = Vec::new();
    near.walk(
        Vec3::new(250.0, 10.0, 10.0),
        Vec3::X,
        f32::INFINITY,
        |hit| {
            met.push(hit.distance.round());
            f32::INFINITY
        },
    );
    met.dedup();
    assert_eq!(met, [5.0]);
}
