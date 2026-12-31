//! Which entity is under the pointer.
//!
//! On the CPU, triangle by triangle, against what the GPU draws: the box of a
//! mesh only decides whether its triangles are worth a look.

use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3};
use hecs::{Entity, World};
use std::collections::btree_map::{BTreeMap, Entry};

use crate::engine::animation::SkeletonInstance;
use crate::engine::assets::model_loader::{LoadedMesh, Model, VertexBoneData};
use crate::engine::camera::{world_to_screen, CameraView};
use crate::engine::ecs::components::{MeshRenderer, Transform};
use crate::engine::ecs::hierarchy::NotInScene;
use crate::engine::editor::instance_look::outermost;
use crate::engine::math::{Aabb, Ray, WorldRay};
use crate::engine::rendering::rendering_3d::Vertex3D;

/// The triangles of a mesh, as the scene knows it by path.
pub enum PickGeometry {
    Model(Arc<Model>),
    Primitive(Vec<Vertex3D>, Vec<u32>),
}

/// What [`pick`] asks its host for: the renderer has the boxes, the asset
/// cache the triangles.
pub trait PickSource {
    /// Whether the entity is drawn.
    fn is_shown(&self, entity: Entity) -> bool;
    /// Whether it is drawn, but nothing that can be selected.
    fn is_locked(&self, entity: Entity) -> bool;
    fn world_matrix(&self, entity: Entity) -> Mat4;
    /// The boxes of the parts of a mesh, in its own space.
    fn bounds(&self, mesh_path: &str) -> Vec<Aabb>;
    fn geometry(&self, mesh_path: &str) -> Option<PickGeometry>;
}

/// The nearest drawn entity that the ray meets, and how far along the ray. Triangles count from
/// both sides, as they are drawn.
pub fn pick(world: &World, ray: WorldRay, source: &dyn PickSource) -> Option<(Entity, f32)> {
    let mut near: Vec<(f32, Entity, Ray, Option<Mat4>)> = Vec::new();
    for (entity, (_, mesh, skeleton)) in world
        .query::<(&Transform, &MeshRenderer, Option<&SkeletonInstance>)>()
        .iter()
    {
        if !mesh.visible || mesh.mesh_path.is_empty() || !source.is_shown(entity) {
            continue;
        }
        if source.is_locked(entity) {
            continue;
        }
        let to_world = source.world_matrix(entity);
        // What is scaled flat has no space of its own. The ray stays around the camera, and the
        // triangles are moved there.
        let (local, flat) = match ray.into_space_of(to_world) {
            Some(local) => (local, None),
            None => (
                ray.around_the_camera(),
                Some(ray.seen_from_camera(to_world)),
            ),
        };
        let palette = skeleton.map_or(&[][..], |s| &s.palette);
        let boxes = source.bounds(&mesh.mesh_path);
        let enters = boxes.iter().filter_map(|b| {
            // The box is of the pose the mesh was made in.
            let posed = posed_box(*b, palette);
            local.enters(&flat.map_or(posed, |to| posed.transformed(&to)))
        });
        if let Some(enter) = enters.reduce(f32::min) {
            near.push((enter, entity, local, flat));
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut best: Option<(f32, Entity)> = None;
    for (enter, entity, local, flat) in near {
        if best.is_some_and(|(at, _)| at <= enter) {
            break;
        }
        let Ok(mesh) = world.get::<&MeshRenderer>(entity) else {
            continue;
        };
        let skeleton = world.get::<&SkeletonInstance>(entity).ok();
        let palette = skeleton.as_ref().map_or(&[][..], |s| &s.palette);
        let hit = match source.geometry(&mesh.mesh_path) {
            Some(PickGeometry::Model(model)) => {
                let parts = model.meshes.iter();
                parts
                    .filter_map(|m| local.meets_mesh(m, palette, flat))
                    .reduce(f32::min)
            }
            Some(PickGeometry::Primitive(vertices, indices)) => {
                let at = |i: usize| Some(moved(Vec3::from(vertices.get(i)?.position), flat));
                local.meets(&indices, at)
            }
            None => None,
        };
        if let Some(at) = hit.filter(|at| best.is_none_or(|(b, _)| *at < b)) {
            best = Some((at, entity));
        }
    }
    best.map(|(at, entity)| (entity, at))
}

/// What the box from `area[0]` to `area[1]` selects, in the coordinates of
/// [`EditorCamera::ray_through`](super::EditorCamera::ray_through): each thing that is in it as a
/// whole, so the floor that a box is drawn on stays out. An instance of a prefab is one thing,
/// also with a part of it that is locked.
/// What has no mesh is where its place is.
pub fn in_box(
    world: &World,
    camera: &CameraView,
    area: [Vec2; 2],
    source: &dyn PickSource,
) -> Vec<Entity> {
    let is_in = |at: Vec3| {
        world_to_screen(camera, at, [0.0, 0.0, 1.0, 1.0]).is_ok_and(|at| {
            let at = Vec2::from(at);
            area[0].cmple(at).all() && at.cmple(area[1]).all()
        })
    };
    struct Thing {
        entity: Entity,
        has_mesh: bool,
        is_whole: bool,
    }
    // As soon as one entity of an instance has a mesh, those without one do not count.
    let mut things: BTreeMap<u32, Thing> = BTreeMap::new();
    let mut query = (world
        .query::<(&Transform, Option<&MeshRenderer>, Option<&SkeletonInstance>)>())
    .without::<&NotInScene>();
    for (entity, (_, mesh, skeleton)) in query.iter() {
        if !source.is_shown(entity) {
            continue;
        }
        let to_world = source.world_matrix(entity);
        let mesh = mesh.filter(|it| it.visible && !it.mesh_path.is_empty());
        let boxes = mesh.map_or(Vec::new(), |it| source.bounds(&it.mesh_path));
        let is_seen = |at: Vec3| is_in(to_world.transform_point3(at));
        let palette = skeleton.map_or(&[][..], |s| &s.palette);
        let posed = mesh.filter(|_| !palette.is_empty() && !boxes.is_empty());
        let is_whole = match posed.and_then(|it| source.geometry(&it.mesh_path)) {
            // The boxes that its bones carry are far larger than what is drawn.
            Some(PickGeometry::Model(model)) => {
                let corners = model.meshes.iter().flat_map(|mesh| {
                    let corners = mesh.indices.iter();
                    corners.filter_map(|i| posed_at(mesh, palette, *i as usize))
                });
                let mut corners = corners.peekable();
                corners.peek().is_some() && corners.all(is_seen)
            }
            _ if boxes.is_empty() => is_seen(Vec3::ZERO),
            _ => {
                let mut parts = boxes.iter().map(|part| posed_box(*part, palette));
                parts.all(|part| part.corners().into_iter().all(is_seen))
            }
        };
        let thing = outermost(world, entity);
        let new = Thing {
            entity: thing,
            has_mesh: !boxes.is_empty(),
            is_whole,
        };
        match things.entry(thing.id()) {
            Entry::Vacant(place) => _ = place.insert(new),
            Entry::Occupied(mut old) => match (old.get().has_mesh, new.has_mesh) {
                (false, true) => _ = old.insert(new),
                (true, false) => {}
                _ => old.get_mut().is_whole &= is_whole,
            },
        }
    }
    let things = things.into_values();
    things
        .filter(|thing| thing.is_whole && !source.is_locked(thing.entity))
        .map(|thing| thing.entity)
        .collect()
}

fn moved(at: Vec3, to: Option<Mat4>) -> Vec3 {
    to.map_or(at, |to| to.transform_point3(at))
}

impl Ray {
    /// `flat`: see [`pick`].
    fn meets_mesh(&self, mesh: &LoadedMesh, palette: &[Mat4], flat: Option<Mat4>) -> Option<f32> {
        self.meets(&mesh.indices, |i| {
            let at = posed_at(mesh, palette, i)?;
            Some(moved(at, flat))
        })
    }

    /// The nearest triangle in front of the ray's start.
    fn meets(&self, indices: &[u32], at: impl Fn(usize) -> Option<Vec3>) -> Option<f32> {
        let mut best: Option<f32> = None;
        for &[a, b, c] in indices.as_chunks::<3>().0 {
            let (Some(a), Some(b), Some(c)) = (at(a as usize), at(b as usize), at(c as usize))
            else {
                continue;
            };
            if let Some(t) = self.meets_triangle(a, b, c) {
                best = Some(best.map_or(t, |b| b.min(t)));
            }
        }
        best
    }
}

/// Where the bones can take a box. A posed vertex is a mix of the places its
/// bones carry it to, so it is within the boxes the bones carry, together.
fn posed_box(b: Aabb, palette: &[Mat4]) -> Aabb {
    let mut carried = palette.iter().map(|bone| b.transformed(bone));
    let Some(first) = carried.next() else {
        return b;
    };
    carried.fold(first, |a, c| Aabb::new(a.min.min(c.min), a.max.max(c.max)))
}

/// Where a vertex is drawn, in the space of its entity.
fn posed_at(mesh: &LoadedMesh, palette: &[Mat4], vertex: usize) -> Option<Vec3> {
    let at = Vec3::from(mesh.vertices.get(vertex)?.position);
    match (&mesh.skinning, palette) {
        (_, []) => Some(at),
        (Some(skin), _) => posed(at, skin.get(vertex)?, palette),
        // Loaded with the first bone for all of it, so it is drawn there.
        (None, [first, ..]) => Some(first.transform_point3(at)),
    }
}

/// A vertex where the skeleton moved it, as the vertex shader does: the weights
/// need not sum to one, the perspective divide takes their sum out again. None
/// for a vertex that no bone holds, which is drawn nowhere.
fn posed(at: Vec3, bones: &VertexBoneData, palette: &[Mat4]) -> Option<Vec3> {
    let (mut out, mut total) = (Vec3::ZERO, 0.0);
    for (joint, weight) in bones.joints.into_iter().zip(bones.weights) {
        if let Some(bone) = palette.get(joint as usize).filter(|_| weight > 0.0) {
            out += bone.transform_point3(at) * weight;
            total += weight;
        }
    }
    (total > 0.0).then(|| out / total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::editor::EditorCamera;
    use crate::engine::rendering::rendering_3d::mesh::{create_primitive, PRIMITIVE_CUBE};
    use crate::engine::rendering::rendering_3d::mesh::{PRIMITIVE_PLANE, PRIMITIVE_SPHERE};
    use glam::{Quat, Vec2};
    use std::collections::{HashMap, HashSet};

    #[derive(Default)]
    struct Scene {
        world: World,
        at: HashMap<Entity, Mat4>,
        hidden: HashSet<Entity>,
        locked: HashSet<Entity>,
        models: HashMap<String, Arc<Model>>,
    }

    impl Scene {
        fn add(&mut self, mesh_path: &str, at: Mat4) -> Entity {
            let mesh = MeshRenderer {
                mesh_path: mesh_path.to_string(),
                ..Default::default()
            };
            let entity = self.world.spawn((mesh, Transform::default()));
            self.at.insert(entity, at);
            entity
        }

        fn pick(&self, from: Vec3, direction: Vec3) -> Option<Entity> {
            let ray = WorldRay {
                origin: from.as_dvec3(),
                direction,
                start: 0.0,
                reach: 1000.0,
            };
            let (entity, at) = pick(&self.world, ray, self)?;
            assert!((0.0..=ray.reach).contains(&at));
            Some(entity)
        }
    }

    impl PickSource for Scene {
        fn is_shown(&self, entity: Entity) -> bool {
            !self.hidden.contains(&entity)
        }
        fn is_locked(&self, entity: Entity) -> bool {
            self.locked.contains(&entity)
        }
        fn world_matrix(&self, entity: Entity) -> Mat4 {
            self.at[&entity]
        }
        fn bounds(&self, mesh_path: &str) -> Vec<Aabb> {
            let at = |v: &Vertex3D| Vec3::from(v.position);
            match self.geometry(mesh_path) {
                Some(PickGeometry::Primitive(v, _)) => vec![Aabb::from_points(v.iter().map(at))],
                Some(PickGeometry::Model(m)) => {
                    let part = |m: &LoadedMesh| Aabb::new(m.aabb_min, m.aabb_max);
                    m.meshes.iter().map(part).collect()
                }
                None => Vec::new(),
            }
        }
        fn geometry(&self, mesh_path: &str) -> Option<PickGeometry> {
            if let Some(model) = self.models.get(mesh_path) {
                return Some(PickGeometry::Model(model.clone()));
            }
            let (vertices, indices) = create_primitive(mesh_path)?;
            Some(PickGeometry::Primitive(vertices, indices))
        }
    }

    #[test]
    fn the_nearest_one_wins_and_a_hidden_one_does_not_count() {
        let mut scene = Scene::default();
        let far = scene.add(PRIMITIVE_CUBE, Mat4::from_translation(Vec3::X * 10.0));
        let near = scene.add(PRIMITIVE_CUBE, Mat4::from_translation(Vec3::X * 5.0));
        assert_eq!(scene.pick(Vec3::ZERO, Vec3::X), Some(near));
        scene.locked.insert(near);
        assert_eq!(scene.pick(Vec3::ZERO, Vec3::X), Some(far));
        scene.locked.clear();
        scene.hidden.insert(near);
        assert_eq!(scene.pick(Vec3::ZERO, Vec3::X), Some(far));
        assert_eq!(scene.pick(Vec3::ZERO, -Vec3::X), None, "behind the camera");
        assert_eq!(
            scene.pick(-Vec3::X * 995.0, Vec3::X),
            None,
            "too far to see"
        );
    }

    /// Past the edge of a ball, but inside its box, is the thing behind it.
    #[test]
    fn a_corner_of_the_box_is_not_the_shape() {
        let mut scene = Scene::default();
        let ball = scene.add(PRIMITIVE_SPHERE, Mat4::from_translation(Vec3::X * 5.0));
        let scale = Mat4::from_scale(Vec3::splat(10.0));
        let wall = scene.add(
            PRIMITIVE_CUBE,
            Mat4::from_translation(Vec3::X * 20.0) * scale,
        );
        let bounds = scene.bounds(PRIMITIVE_SPHERE)[0].half_extents();
        let corner = Vec3::new(0.0, bounds.y * 0.95, bounds.z * 0.95);
        assert_eq!(scene.pick(Vec3::ZERO, Vec3::X), Some(ball));
        assert_eq!(scene.pick(corner, Vec3::X), Some(wall));
    }

    /// Sizes must not decide who is nearer.
    #[test]
    fn a_scaled_and_turned_entity_is_hit_where_it_is() {
        let mut scene = Scene::default();
        let turn = Quat::from_rotation_z(0.7);
        let huge = Mat4::from_scale_rotation_translation(Vec3::splat(8.0), turn, Vec3::X * 30.0);
        scene.add(PRIMITIVE_CUBE, huge);
        let tiny = Mat4::from_scale_rotation_translation(Vec3::splat(0.1), turn, Vec3::X * 3.0);
        let tiny = scene.add(PRIMITIVE_CUBE, tiny);
        assert_eq!(scene.pick(Vec3::ZERO, Vec3::X), Some(tiny));
    }

    /// A plane has a box without height.
    #[test]
    fn a_floor_is_hit_from_both_sides() {
        let mut scene = Scene::default();
        let floor = scene.add(PRIMITIVE_PLANE, Mat4::IDENTITY);
        let aside = Vec3::new(0.1, 0.2, 0.0);
        assert_eq!(scene.pick(aside + Vec3::Z, -Vec3::Z), Some(floor));
        assert_eq!(scene.pick(aside - Vec3::Z, Vec3::Z), Some(floor));
    }

    #[test]
    fn what_is_scaled_flat_is_hit_too() {
        for far in [Vec3::ZERO, Vec3::new(16_000.0, 16_000.0, 0.0)] {
            let mut scene = Scene::default();
            let behind = scene.add(PRIMITIVE_CUBE, Mat4::from_translation(far + Vec3::X * 9.0));
            let flat = Mat4::from_scale_rotation_translation(
                Vec3::new(0.0, 2.0, 2.0),
                Quat::from_rotation_z(0.5),
                far + Vec3::X * 5.0,
            );
            let flat = scene.add(PRIMITIVE_CUBE, flat);
            assert_eq!(scene.pick(far, Vec3::X), Some(flat));
            // Beside the flat one, but still in the box around it.
            let beside = far - Vec3::Y * 0.95 - Vec3::X * 2.0;
            assert_eq!(scene.pick(beside, Vec3::X), None);
            scene.hidden.insert(flat);
            assert_eq!(scene.pick(far, Vec3::X), Some(behind));
        }
    }

    #[test]
    fn a_box_takes_what_is_in_it_as_a_whole() {
        let mut camera = EditorCamera::new(1000.0, 1000.0);
        camera.look_at(Vec3::new(-20.0, 0.0, 0.0), Vec3::ZERO);
        let mut scene = Scene::default();
        let mut cube = |at: Vec3| scene.add(PRIMITIVE_CUBE, Mat4::from_translation(at));
        let [left, middle, right] = [-4.0, 0.0, 4.0].map(|y| cube(Vec3::Y * y));
        let behind = cube(Vec3::X * -30.0);
        let floor = Mat4::from_translation(-Vec3::Z) * Mat4::from_scale(Vec3::splat(50.0));
        let floor = scene.add(PRIMITIVE_PLANE, floor);
        let place = |scene: &mut Scene, at| {
            let light = scene.world.spawn((Transform::default(),));
            scene.at.insert(light, Mat4::from_translation(at));
            light
        };
        let light = place(&mut scene, Vec3::Z);
        let of_a_cell = place(&mut scene, Vec3::Z);
        let _ = scene.world.insert_one(of_a_cell, NotInScene);

        let taken = |scene: &Scene, from: [f32; 2], to: [f32; 2]| {
            in_box(
                &scene.world,
                &camera.view(),
                [from.into(), to.into()],
                scene,
            )
        };
        let all = taken(&scene, [0.0, 0.0], [1.0, 1.0]);
        assert_eq!(all, [left, middle, right, light]);
        assert!(!all.contains(&behind) && !all.contains(&floor));
        // Around the one in the middle, and through it.
        assert_eq!(taken(&scene, [0.4, 0.4], [0.6, 0.6]), [middle, light]);
        assert_eq!(taken(&scene, [0.4, 0.5], [0.6, 0.6]), []);
        scene.hidden.extend([left, light]);
        assert_eq!(taken(&scene, [0.0, 0.0], [1.0, 1.0]), [middle, right]);
        scene.locked.insert(middle);
        assert_eq!(taken(&scene, [0.0, 0.0], [1.0, 1.0]), [right]);
    }

    #[test]
    fn a_character_is_hit_where_its_pose_is() {
        // Weights that do not sum to one: the renderer divides them out.
        hit_where_the_first_bone_is(Some(VertexBoneData {
            joints: [0; 4],
            weights: [0.5, 0.0, 0.0, 0.0],
        }));
    }

    /// A helmet, say, that came without a skin.
    #[test]
    fn a_part_without_a_skin_goes_with_the_first_bone() {
        hit_where_the_first_bone_is(None);
    }

    /// Nothing of it is drawn, so no box has it.
    #[test]
    fn a_character_without_weights_is_in_no_box() {
        let none = VertexBoneData {
            joints: [0; 4],
            weights: [0.0; 4],
        };
        let (mut scene, arm, _) = arm(Some(none));
        let mut skeleton = SkeletonInstance::from_bones(Vec::new());
        skeleton.palette = vec![Mat4::IDENTITY];
        scene.world.insert_one(arm, skeleton).expect("it is there");
        let mut camera = EditorCamera::new(1000.0, 1000.0);
        camera.look_at(Vec3::ZERO, Vec3::X);
        let taken = in_box(
            &scene.world,
            &camera.view(),
            [Vec2::ZERO, Vec2::ONE],
            &scene,
        );
        assert_eq!(taken, []);
    }

    /// A cube of this name at 5 m, and the box around what is drawn of it.
    fn arm(bone: Option<VertexBoneData>) -> (Scene, Entity, Aabb) {
        let (mut vertices, indices) = create_primitive(PRIMITIVE_CUBE).expect("a primitive");
        let bounds = Aabb::from_points(vertices.iter().map(|v| Vec3::from(v.position)));
        // One that no triangle has is drawn nowhere.
        let mut unused = vertices[0];
        unused.position = [0.0, 700.0, 0.0];
        vertices.push(unused);
        let mut model = Model::new("arm".into());
        model.meshes.push(LoadedMesh {
            skinning: bone.map(|bone| vec![bone; vertices.len()]),
            vertices,
            indices,
            material_index: None,
            center: Vec3::ZERO,
            radius: 1.0,
            aabb_min: bounds.min,
            aabb_max: bounds.max,
            levels: None,
        });
        let mut scene = Scene::default();
        scene.models.insert("arm.mesh".into(), Arc::new(model));
        let arm = scene.add("arm.mesh", Mat4::from_translation(Vec3::X * 5.0));
        (scene, arm, bounds)
    }

    fn hit_where_the_first_bone_is(bone: Option<VertexBoneData>) {
        let (mut scene, arm, bounds) = arm(bone);
        // Far out of the box of the bind pose, more than the box is wide.
        let up = bounds.max.z * 6.0;
        let mut skeleton = SkeletonInstance::from_bones(Vec::new());
        skeleton.palette = vec![Mat4::from_translation(Vec3::Z * up)];
        scene.world.insert_one(arm, skeleton).expect("it is there");
        assert_eq!(scene.pick(Vec3::Z * up, Vec3::X), Some(arm));
        assert_eq!(scene.pick(-Vec3::Z * bounds.max.z * 0.5, Vec3::X), None);

        // A second bone, which carries nothing, is far away: a box need not go there.
        let far = Mat4::from_translation(Vec3::Y * 500.0);
        let skeleton = scene.world.query_one_mut::<&mut SkeletonInstance>(arm);
        skeleton.expect("its own").palette.push(far);
        let mut camera = EditorCamera::new(1000.0, 1000.0);
        camera.look_at(Vec3::new(-5.0, 0.0, up), Vec3::new(5.0, 0.0, up));
        let taken = |to: f32| {
            let area = [Vec2::ZERO, Vec2::new(1.0, to)];
            in_box(&scene.world, &camera.view(), area, &scene)
        };
        assert_eq!(taken(1.0), [arm]);
        assert_eq!(taken(0.5), []);
    }

    /// The ray of a point is the inverse of drawing it there.
    #[test]
    fn the_ray_goes_through_what_is_drawn_at_the_point() {
        let mut camera = EditorCamera::new(1600.0, 900.0);
        camera.look_at(Vec3::new(3.0, -7.0, 4.0), Vec3::new(1.0, 2.0, 0.5));
        for drawn in [Vec3::new(1.0, 2.0, 0.5), Vec3::new(3.0, 1.0, 1.0)] {
            let view = camera.view();
            let at = crate::engine::camera::world_to_screen(&view, drawn, [0.0, 0.0, 1.0, 1.0]);
            let ray = camera.ray_through(Vec2::from(at.expect("in view")));
            let along = ray.direction.normalize();
            let to = drawn - ray.origin.as_vec3();
            assert!(to.dot(along) > 0.0);
            assert!(to.cross(along).length() < 1e-3, "{drawn} is off the ray");
        }
    }

    /// A thin rod, turned, from close by: a click beside it misses and one on it hits.
    #[test]
    fn a_thin_thing_is_picked_16_km_away() {
        let place = Vec3::new(16_000.0, 16_000.0, 0.0);
        let mut camera = EditorCamera::new(1920.0, 1080.0);
        camera.look_at(Vec3::X * -0.25, Vec3::ZERO);
        camera.move_by(place);
        let mut scene = Scene::default();
        let rod = Mat4::from_rotation_x(0.5) * Mat4::from_scale(Vec3::new(0.0005, 0.0005, 0.2));
        let rod = scene.add(PRIMITIVE_CUBE, Mat4::from_translation(place) * rod);
        // At 0.25 m a pixel is 0.19 mm, so the rod is 2.6 pixels wide.
        let at = |pixels: f32| {
            let point = Vec2::new(0.5 + pixels / 1920.0, 0.5);
            pick(&scene.world, camera.ray_through(point), &scene)
        };
        assert_eq!(at(0.0).map(|it| it.0), Some(rod));
        assert_eq!(at(1.0).map(|it| it.0), Some(rod));
        assert_eq!((at(3.0), at(-3.0)), (None, None));
    }
}
