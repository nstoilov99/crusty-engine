//! The ground of a streamed world for the bodies that can fall on it. It is no object of the
//! scene, and it is not the cooked collision: they stand on the heights of now, also on those
//! that nobody has saved.

use super::world::{from_na, to_na, PhysicsWorld};
use game_shared::collision::heights::{corners, SPACING, SQUARES};
use game_shared::terrain::{sector_of, Terrain, SECTOR_SQUARES};
use game_shared::world_grid::{chunk_coord, CHUNK_SIZE};
use glam::{IVec2, Vec2, Vec3};
use rapier3d::prelude::{
    ColliderBuilder, ColliderSet, Point, RigidBody, RigidBodyBuilder, RigidBodyHandle, TriMeshFlags,
};
use std::collections::BTreeSet;

/// How far around a body there is ground, in metres. That is more than a character falls or
/// runs in a frame, and as far as a camera usually hangs behind it.
const NEAR: f32 = 16.0;
/// Ground that is there stays as long as a body is not farther away than this: one that goes
/// back and forth over an edge does not make it again each time.
const FAR: f32 = 48.0;
/// A frame does not take longer, in seconds.
const FRAME: f32 = 0.1;
/// No body gets ground farther away, in metres, however large or fast it is.
const FARTHEST: f32 = 1_024.0;

/// Cells from the first row and column to the last.
type Cells = [(i32, i32); 2];

/// What a body touches now and may touch in so many seconds, from above.
fn reach_of(body: &RigidBody, colliders: &ColliderSet, seconds: f32) -> (Vec2, Vec2) {
    let place = from_na(body.translation()).truncate();
    let (mut min, mut max) = (place, place);
    for collider in body.colliders().iter().filter_map(|it| colliders.get(*it)) {
        let within = collider.position_wrt_parent().copied().unwrap_or_default();
        // Its own position is of the last step.
        let bounds = collider.shape().compute_aabb(&(body.position() * within));
        min = min.min(from_na(&bounds.mins.coords).truncate());
        max = max.max(from_na(&bounds.maxs.coords).truncate());
    }
    let ahead = from_na(body.linvel()).truncate() * seconds;
    let min = min + ahead.min(Vec2::ZERO);
    let max = max + ahead.max(Vec2::ZERO);
    // In this order it also is right for what is no number.
    (min.max(place - FARTHEST), max.min(place + FARTHEST))
}

impl PhysicsWorld {
    /// Lays the ground of a world that stands `offset` from where it was made under all bodies
    /// that can fall, and takes away what none of them is near to any more. To be called before
    /// each step. It stays until the bodies are made anew, also if the heights change.
    ///
    /// Ground has no thickness, so all of these bodies look for what they hit on their way
    /// (`continuous_collision`), whatever the scene says.
    pub fn lay_ground(&mut self, heights: &Terrain, offset: Vec2) {
        crate::profile_function!();
        let (mut near, mut far) = (BTreeSet::<Cells>::new(), BTreeSet::<Cells>::new());
        let mut without_ccd = Vec::new();
        for (handle, body) in self.rigid_body_set.iter() {
            if !body.is_dynamic() {
                continue;
            }
            if !body.is_ccd_enabled() {
                without_ccd.push(handle);
            }
            // What is left of the last frame can bring one step more.
            let (min, max) = reach_of(body, &self.collider_set, FRAME + self.fixed_dt());
            let cell = |place: Vec2| {
                let at = chunk_coord((place - offset).extend(0.0));
                (at.y, at.x)
            };
            near.insert([cell(min - NEAR), cell(max + NEAR)]);
            far.insert([cell(min - FAR), cell(max + FAR)]);
        }
        for handle in without_ccd {
            if let Some(body) = self.rigid_body_set.get_mut(handle) {
                body.enable_ccd(true);
            }
        }

        let is_far = |(y, x): &(i32, i32)| {
            let mut far = far.iter();
            !far.any(|[from, to]| (from.0..=to.0).contains(y) && (from.1..=to.1).contains(x))
        };
        let gone: Vec<_> = self.ground.extract_if(.., |at, _| is_far(at)).collect();
        for (_, body) in gone {
            self.remove_body(body);
        }
        // Row by row, for the order of the bodies counts in a step.
        let rows = near.iter().flat_map(|[from, to]| {
            let row = |y| (from.1..=to.1).map(move |x| (y, x));
            (from.0..=to.0).flat_map(row)
        });
        for (y, x) in rows.collect::<BTreeSet<_>>() {
            let at = IVec2::new(x, y);
            // Beside the world there is none.
            let is_there = self.ground.contains_key(&(y, x));
            if is_there || heights.sector(sector_of(at)).is_none() {
                continue;
            }
            if let Some(body) = self.add_ground(heights, at, offset) {
                self.ground.insert((y, x), body);
            }
        }
    }

    fn add_ground(
        &mut self,
        heights: &Terrain,
        cell: IVec2,
        offset: Vec2,
    ) -> Option<RigidBodyHandle> {
        // It has the first squares of the cells around it too. At the edge of a mesh a ball on
        // a ridge would touch neither of its sides.
        let side = SQUARES + 2;
        let first = cell * SQUARES as i32 - 1;
        let mut vertices = Vec::new();
        let mut indices = vec![None; (side + 1) * (side + 1)];
        for (i, index) in indices.iter_mut().enumerate() {
            let (x, y) = (i % (side + 1), i / (side + 1));
            if let Some(height) = heights.height(first + IVec2::new(x as i32, y as i32)) {
                *index = Some(vertices.len() as u32);
                let place = Vec2::new(x as f32, y as f32) - 1.0;
                vertices.push(Point::from(to_na((place * SPACING).extend(height))));
            }
        }
        let squares = (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
        // A sector that is not there can have all corners of a square, of those around it.
        let squares = squares.filter(|(x, y)| {
            let square = first + IVec2::new(*x as i32, *y as i32);
            let sector = square.div_euclid(IVec2::splat(SECTOR_SQUARES));
            heights.sector(sector).is_some()
        });
        let triangles = squares.flat_map(|(x, y)| [(x, y, 0), (x, y, 1)]);
        let triangles = triangles.filter_map(|(x, y, half)| {
            let index = |(dx, dy)| indices[(y + dy) * (side + 1) + x + dx];
            let [a, b, c] = corners(half).map(index);
            // Rapier's axes are right-handed, and its front is where they go round to the left.
            Some([a?, c?, b?])
        });
        // Without it a body that slides over the flat edge between two triangles jumps.
        let flags = TriMeshFlags::FIX_INTERNAL_EDGES;
        let triangles = triangles.collect();
        let shape = ColliderBuilder::trimesh_with_flags(vertices, triangles, flags).ok()?;
        let corner: Vec3 = (offset + cell.as_vec2() * CHUNK_SIZE).extend(0.0);
        let body = RigidBodyBuilder::fixed().translation(to_na(corner));
        let body = self.rigid_body_set.insert(body);
        self.collider_set
            .insert_with_parent(shape, body, &mut self.rigid_body_set);
        Some(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ecs::components::Transform;
    use crate::engine::physics::{rebuild_bodies_from_world, Collider, RigidBody};
    use game_shared::terrain::Sector;

    /// A slope along x, which ends 256 m from the origin each way.
    fn slope() -> Terrain {
        let mut terrain = Terrain::default();
        for at in [(-1, -1), (0, -1), (-1, 0), (0, 0)].map(IVec2::from) {
            let height = |x, _| (at.x * 128 + x) as f32 * 0.1;
            terrain.insert(at, Sector::new("", height));
        }
        terrain
    }

    fn drop_ball(world: &mut hecs::World, place: Vec3) -> hecs::Entity {
        world.spawn((
            Transform::new(place),
            RigidBody::dynamic(),
            Collider::ball(0.5).with_friction(1.0),
        ))
    }

    #[test]
    fn a_ball_falls_on_the_ground_of_its_place() {
        let offset = Vec2::new(1_000.0, 0.0);
        let mut world = hecs::World::new();
        let places = [
            Vec2::new(-30.0, 70.0),
            Vec2::new(64.0, 0.0),
            Vec2::new(300.0, 0.0),
        ];
        let balls = places.map(|at| drop_ball(&mut world, (offset + at).extend(20.0)));
        let mut physics = PhysicsWorld::new();
        rebuild_bodies_from_world(&mut physics, &mut world);
        for _ in 0..180 {
            physics.lay_ground(&slope(), offset);
            physics.step(1.0 / 60.0, &world);
        }
        for ball in &balls[..2] {
            let place = world.get::<&Transform>(*ball).expect("a ball").position;
            // The slope is 5 % of the place, and the ball stands half a metre from it.
            let above = place.z - (place.x - offset.x) * 0.05;
            assert!((above - 0.5).abs() < 0.05, "{place}");
        }
        let beside = world.get::<&Transform>(balls[2]).expect("a ball").position;
        assert!(beside.z < -20.0, "the world has no ground there");
    }

    #[test]
    fn ground_comes_and_goes_with_the_bodies() {
        let mut world = hecs::World::new();
        let ball = drop_ball(&mut world, Vec3::new(32.0, 32.0, 100.0));
        world.spawn((
            Transform::new(Vec3::splat(-100.0)),
            RigidBody::fixed(),
            Collider::ball(1.0),
        ));
        let mut physics = PhysicsWorld::new();
        let mut cells = |world: &mut hecs::World, x: f32| {
            world
                .get::<&mut Transform>(ball)
                .expect("a ball")
                .position
                .x = x;
            physics.follow(world);
            physics.lay_ground(&slope(), Vec2::ZERO);
            assert_eq!(
                physics.rigid_body_count() as usize,
                2 + physics.ground.len()
            );
            physics.ground.keys().copied().collect::<Vec<_>>()
        };
        // None is within 16 m, then one, and then one is not yet 48 m away.
        assert_eq!(cells(&mut world, 32.0), [(0, 0)]);
        assert_eq!(cells(&mut world, 50.0), [(0, 0), (0, 1)]);
        assert_eq!(cells(&mut world, 100.0), [(0, 0), (0, 1)]);
        assert_eq!(cells(&mut world, 120.0), [(0, 1), (0, 2)]);
        assert_eq!(cells(&mut world, 5_000.0), []);
        assert_eq!(cells(&mut world, 32.0), [(0, 0)]);
        rebuild_bodies_from_world(&mut physics, &mut world);
        assert_eq!((physics.ground.len(), physics.rigid_body_count()), (0, 2));
    }

    /// Where two cells meet, neither has the triangles on the other side of the edge.
    #[test]
    fn a_ball_on_a_ridge_between_two_cells_rests_as_on_one_in_a_cell() {
        let ridge_at = |ridge: i32| {
            let mut terrain = Terrain::default();
            let height = |x: i32, _| (x - ridge).abs() as f32 * -2.0 / 3.0;
            terrain.insert(IVec2::ZERO, Sector::new("", height));
            terrain
        };
        for (beside, above) in [(0.0, 0.6), (0.005, 5.0), (0.05, 0.6), (0.4, 2.0)] {
            // Squares of 2 m, and cells of 64 m.
            let [within, between] = [16, 32].map(|ridge| {
                let mut world = hecs::World::new();
                let x = ridge as f32 * SPACING;
                let ball = drop_ball(&mut world, Vec3::new(x + beside, 30.0, above));
                let mut physics = PhysicsWorld::new();
                rebuild_bodies_from_world(&mut physics, &mut world);
                let mut path = Vec::new();
                for _ in 0..90 {
                    physics.lay_ground(&ridge_at(ridge), Vec2::ZERO);
                    physics.step(1.0 / 60.0, &world);
                    let place = world.get::<&Transform>(ball).expect("a ball").position;
                    path.push(place - Vec3::X * x);
                }
                path
            });
            assert!(beside != 0.0 || within.iter().all(|place| place.z > 0.3));
            for (within, between) in within.iter().zip(&between) {
                assert!(
                    (*within - *between).length() < 0.1,
                    "{within} and {between} from {beside} m beside it"
                );
            }
        }
    }

    #[test]
    fn a_small_ball_does_not_fall_through() {
        let mut world = hecs::World::new();
        let balls: Vec<_> = (0..40)
            .map(|i| {
                let place = Vec3::new(-20.0 + i as f32, 20.0, 5.0 + i as f32 * 1.13);
                let collider = Collider::ball(0.1).with_friction(1.0);
                world.spawn((Transform::new(place), RigidBody::dynamic(), collider))
            })
            .collect();
        let mut physics = PhysicsWorld::new();
        rebuild_bodies_from_world(&mut physics, &mut world);
        for _ in 0..240 {
            physics.lay_ground(&slope(), Vec2::ZERO);
            physics.step(1.0 / 60.0, &world);
        }
        for ball in balls {
            let place = world.get::<&Transform>(ball).expect("a ball").position;
            assert!(place.z > place.x * 0.05, "{place}");
        }
    }

    #[test]
    fn ground_is_there_where_a_body_reaches_and_where_it_flies() {
        let cells = |collider: Collider, speed: Vec3| {
            let mut world = hecs::World::new();
            let place = Transform::new(Vec3::new(32.0, 32.0, 100.0));
            world.spawn((place, RigidBody::dynamic(), collider));
            let mut physics = PhysicsWorld::new();
            rebuild_bodies_from_world(&mut physics, &mut world);
            let body = physics.rigid_body_set.iter().next().expect("a body").0;
            physics.set_linear_velocity(body, speed);
            physics.lay_ground(&slope(), Vec2::ZERO);
            physics.ground.keys().copied().collect::<Vec<_>>()
        };
        let ball = || Collider::ball(0.5);
        let plank = Collider::cuboid(60.0, 1.0, 1.0);
        assert_eq!(cells(plank, Vec3::ZERO), [(0, -1), (0, 0), (0, 1)]);
        assert_eq!(cells(ball(), Vec3::Z * -900.0), [(0, 0)]);
        assert_eq!(cells(ball(), Vec3::X * 400.0), [(0, 0), (0, 1)]);
        for speed in [1e6, f32::INFINITY] {
            let far = cells(ball(), Vec3::NEG_Y * speed);
            assert!(far.contains(&(-4, 0)), "{speed}: {far:?}");
        }
        // Nobody makes such a one, but a file can say so.
        assert_eq!(cells(Collider::ball(1e9), Vec3::ZERO).len(), 64);
    }

    /// One step can take longer than a frame.
    #[test]
    fn a_ball_that_flies_far_in_one_step_hits_the_ground() {
        for rate in [60.0, 1.0] {
            let mut world = hecs::World::new();
            let ball = drop_ball(&mut world, Vec3::new(-190.0, 32.0, 5.0));
            let mut physics = PhysicsWorld::new();
            physics.set_timestep(1.0 / rate);
            rebuild_bodies_from_world(&mut physics, &mut world);
            let body = physics.rigid_body_set.iter().next().expect("a body").0;
            physics.set_linear_velocity(body, Vec3::new(300.0, 0.0, 0.0));
            for _ in 0..120 {
                physics.lay_ground(&slope(), Vec2::ZERO);
                physics.step(1.0 / 60.0, &world);
                let place = world.get::<&Transform>(ball).expect("a ball").position;
                assert!(
                    place.z > place.x * 0.05 || place.x > 255.0,
                    "{place} at {rate}"
                );
            }
        }
    }

    #[test]
    fn a_sector_that_is_missing_among_others_has_no_ground() {
        let mut terrain = slope();
        let whole = [(-1, -1), (0, -1), (-1, 0)].map(IVec2::from);
        let mut holed = Terrain::default();
        for at in whole {
            holed.insert(at, terrain.sector(at).expect("it is there").clone());
        }
        for (terrain, stays) in [(&mut terrain, true), (&mut holed, false)] {
            let mut world = hecs::World::new();
            let collider = Collider::ball(0.1);
            let place = Transform::new(Vec3::new(0.4, 0.4, 2.0));
            let ball = world.spawn((place, RigidBody::dynamic(), collider));
            let mut physics = PhysicsWorld::new();
            rebuild_bodies_from_world(&mut physics, &mut world);
            for _ in 0..90 {
                physics.lay_ground(terrain, Vec2::ZERO);
                physics.step(1.0 / 60.0, &world);
            }
            let place = world.get::<&Transform>(ball).expect("a ball").position;
            assert_eq!(place.z > -1.0, stays, "{place}");
        }
    }

    /// Where cells meet, their meshes lie on each other, up to four of them.
    #[test]
    fn a_box_slides_as_far_over_a_corner_of_cells_as_in_a_cell() {
        let mut terrain = Terrain::default();
        terrain.insert(IVec2::ZERO, Sector::new("", |_, _| 0.0));
        let slid = [32.0, 64.0].map(|middle| {
            let mut world = hecs::World::new();
            let start = Vec3::new(middle - 1.5, middle - 1.5, 0.5);
            let collider = Collider::cuboid(0.5, 0.5, 0.5).with_friction(0.5);
            let slider = world.spawn((Transform::new(start), RigidBody::dynamic(), collider));
            let mut physics = PhysicsWorld::new();
            rebuild_bodies_from_world(&mut physics, &mut world);
            let body = physics.rigid_body_set.iter().next().expect("a body").0;
            physics.set_linear_velocity(body, Vec3::new(4.0, 4.0, 0.0));
            for _ in 0..180 {
                physics.lay_ground(&terrain, Vec2::ZERO);
                physics.step(1.0 / 60.0, &world);
            }
            let place = world.get::<&Transform>(slider).expect("it").position;
            place - start
        });
        assert!(slid[0].x > 1.0, "{slid:?}");
        assert!((slid[0] - slid[1]).length() < 0.1, "{slid:?}");
    }
}
