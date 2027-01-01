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
    let near = scene.around(cell, FAR);
    let sites = Sites::new(&near, &Columns::new(&near), apart);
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
    let scene = Scene::of(&built, &others);
    let all: Vec<_> = [Apart::One, Apart::Two, Apart::Four]
        .into_iter()
        .flat_map(|apart| (0..4).map(move |i| (IVec2::new(i % 2, i / 2), apart)))
        .collect();
    let make = |(cell, apart): &(IVec2, Apart)| {
        let probes = probes_of(&scene, *cell, *apart);
        let near = scene.around(*cell, FAR);
        let to_sun = Vec3::new(-0.5, 0.3, 0.8).normalize();
        let sun = [false, true].map(|at_all| probes.sun(&near, to_sun, at_all));
        let seen_by = probes.seen_by(|it| (it == *cell).then_some(&probes));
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
    assert_eq!(of_all, 0x4952_ecaf_db9c_9bdd, "{of_all:#x}");
}

/// The order of the parts, and what else is there, are not in it.
#[test]
fn what_is_far_away_changes_nothing() {
    let [built, others] = village();
    let scene = Scene::of(&built, &others);
    let near = scene.around(IVec2::ZERO, 12.0);
    let all = scene.around(IVec2::ZERO, 1e4);
    for apart in [Apart::One, Apart::Two, Apart::Four] {
        let [one, other] = [&near, &all].map(|it| Sites::new(it, &Columns::new(it), apart));
        assert!(one == other, "{apart:?}");
    }
}

#[test]
fn rays_meet_what_the_exact_tree_says() {
    let [built, others] = village();
    let scene = Scene::of(&built, &others);
    let exact = Tree::new([built, others].concat());
    let near = scene.around(IVec2::ZERO, 1e4);
    let found = (0..100_000u32).into_par_iter().filter(|i| {
        let place = |i: u32| (part(i) * 4096.0).round() / 4096.0;
        let from = Vec3::from([0, 1, 2].map(|it| place(i * 7 + it)));
        let from = (from * Vec3::new(180.0, 180.0, 12.0) - Vec3::new(60.0, 60.0, 4.0)).round();
        let from = from + Vec3::from([3, 4, 5].map(|it| place(i * 7 + it)));
        let along = Vec3::from([0, 1, 2].map(|it| part(i * 5 + it + 800_000) - 0.5)).normalize();
        let found = near.first_hit(from, along, FAR);
        let expected = exact.first_hit(from.as_dvec3(), along, f64::from(FAR));
        let (distance, front) = match (found, expected) {
            (None, None) => return false,
            (Some(a), Some(b)) => (
                (f64::from(a.distance) - b.distance).abs(),
                a.front == b.front,
            ),
            _ => (f64::MAX, false),
        };
        // Flat along a surface a small step is a long way.
        !(distance < 2e-3 && front)
    });
    let other: Vec<_> = found.collect();
    // Right through an edge.
    assert!(other.len() < 5, "{other:?}");
}

#[test]
fn nothing_gets_through_between_two_triangles() {
    let [_, ground] = village();
    let ground = &ground[..128 * 128 * 2];
    let near = Scene::of(&[], ground).around(IVec2::ZERO, 1e4);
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
fn a_ray_says_which_side_it_met() {
    let cube = box_of([1.0; 3], [3.0; 3], Quat::IDENTITY, Vec3::ONE);
    let near = Scene::of(&cube, &[]).around(IVec2::ZERO, 10.0);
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
    let scene = Scene::of(&built, &others);
    let near = scene.around(IVec2::ZERO, FAR);
    let columns = Columns::new(&near);
    let [one, two, four] =
        [Apart::One, Apart::Two, Apart::Four].map(|apart| Sites::new(&near, &columns, apart));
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
    let rocks = Scene::of(&[], &others).around(IVec2::ZERO, FAR);
    let sites = Sites::new(&rocks, &Columns::new(&rocks), Apart::One);
    assert!(sites.places().iter().all(|at| *at % 4 == IVec3::ZERO));
}

/// Cut out by the exact tree, in the same way for boxes and for the ground.
#[test]
fn no_probe_is_in_a_wall_or_left_out_in_the_open() {
    let boxes = [
        box_of([3.2, 3.2, 1.0], [9.7, 8.1, 7.4], turned(0.4), Vec3::ONE),
        box_of(
            [12.02, 3.0, 1.0],
            [19.981, 9.03, 6.985],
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
    let scene = Scene::of(&boxes.concat(), &ground);
    let near = scene.around(IVec2::ZERO, FAR);
    let sites = Sites::new(&near, &Columns::new(&near), Apart::One);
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
            [12.02, 3.0, 1.0].into(),
            [19.981, 9.03, 6.985].into(),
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
fn a_closed_room_sees_no_sky_and_nobody_sees_into_it() {
    let [built, others] = village();
    let scene = Scene::of(&built, &others);
    for apart in [Apart::One, Apart::Two] {
        let probes = probes_of(&scene, IVec2::ZERO, apart);
        let seen_by = probes.seen_by(|it| (it == IVec2::ZERO).then_some(&probes));
        let is_in = |at: Vec3| {
            at.cmpgt(Vec3::from(ROOM[0]) - 0.1).all() && at.cmplt(Vec3::from(ROOM[1]) + 0.1).all()
        };
        let (mut inside, mut pairs) = (0, 0);
        for ((at, seen), seen_by) in probes.sites.places().iter().zip(&probes.seen).zip(&seen_by) {
            let from = is_in(at.as_vec3());
            inside += u32::from(from);
            for i in 0..DIRECTIONS {
                let Some((place, _)) = place_of(seen[i], at.as_vec3(), i) else {
                    assert!(!from, "{at} sees the sky");
                    continue;
                };
                assert_eq!(is_in(place), from, "{at} sees {place}");
                if from {
                    let size = apart as i32;
                    let first = place.floor().as_ivec3().div_euclid(IVec3::splat(size)) * size;
                    for corner in (0..8).filter(|corner| seen_by[i] >> corner & 1 == 1) {
                        let by =
                            first + IVec3::new(corner & 1, corner >> 1 & 1, corner >> 2) * size;
                        // A place on a wall at a whole metre can be rounded into the next cube.
                        let close = by.as_vec3().distance(place) < 2.0 * size as f32;
                        assert!(is_in(by.as_vec3()) || !close, "{by} sees {place}");
                        pairs += 1;
                    }
                }
            }
        }
        assert!(inside >= 12 && pairs > 1000, "{inside}, {pairs}");
    }
}

#[test]
fn closer_probes_keep_what_the_wider_ones_saw() {
    let [built, others] = village();
    let scene = Scene::of(&built, &others);
    let wide = probes_of(&scene, IVec2::ZERO, Apart::Two);
    let fresh = probes_of(&scene, IVec2::ZERO, Apart::One);
    // Without anything around only what was known can come out the same.
    let near = scene.around(IVec2::ZERO, FAR);
    let nothing = Scene::default().around(IVec2::ZERO, FAR);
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
    let scene = Scene::of(&built, &others);
    let (here, there) = (IVec2::ZERO, IVec2::X);
    let probes = probes_of(&scene, here, Apart::Two);
    let mut all = HashMap::from([(here, &probes)]);
    let mut seen_by = probes.seen_by(|it| all.get(&it).copied());
    let before = seen_by.clone();
    let beside = [Apart::Four, Apart::One].map(|apart| probes_of(&scene, there, apart));
    for beside in &beside {
        all.insert(there, beside);
        probes.look_again(&mut seen_by, |it| all.get(&it).copied(), |it| it == there);
        assert!(seen_by != before);
        assert!(seen_by == probes.seen_by(|it| all.get(&it).copied()));
    }
    all.remove(&there);
    probes.look_again(&mut seen_by, |it| all.get(&it).copied(), |it| it == there);
    assert!(seen_by == before);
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
    let scene = Scene::of(&wall, &ground);
    let near = scene.around(IVec2::ZERO, FAR);
    let sites = Sites::new(&near, &Columns::new(&near), Apart::Two);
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
            let wide = place.distance(at.as_vec3()) * 0.5;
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
    let count = |_: usize, apart: Apart| match apart {
        Apart::One => 1000,
        Apart::Two => 200,
        Apart::Four => 30,
    };
    let wanted: Vec<_> = cells
        .iter()
        .map(|it| Some(Apart::of(*it, camera)))
        .collect();
    let sum = |shares: &[Option<Apart>]| -> usize {
        shares.iter().flatten().map(|it| count(0, *it)).sum()
    };
    let all = sum(&wanted);
    assert_eq!(share_out(&cells, camera, all, count), wanted);
    let away = |i: usize| ((cells[i].as_vec2() + 0.5) * 64.0).distance(camera);
    for most in (49 * 30..all).step_by(137) {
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
        let mut others = share_out(&turned, camera, most, count);
        others.reverse();
        assert_eq!(shares, others);
    }
    let too_few = share_out(&cells, camera, 300, count);
    assert_eq!(too_few.iter().flatten().count(), 10);
    assert_eq!(too_few[24], Some(Apart::Four));
}

#[test]
fn a_scene_has_the_cells_that_something_touches() {
    let floor = box_of(
        [-64.0, 0.0, -1.0],
        [128.0, 65.0, 0.0],
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let scene = Scene::of(&[], &floor);
    let expected = (0..8).map(|i| IVec2::new(i % 4 - 1, i / 4));
    assert_eq!(scene.cells(), expected.collect::<Vec<_>>());
}
