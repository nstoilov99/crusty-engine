//! Which entity is under the pointer.
//!
//! On the CPU, triangle by triangle, against what the GPU draws: the box of a
//! mesh only decides whether its triangles are worth a look.

use std::sync::Arc;

use glam::{Mat4, Vec3};
use hecs::{Entity, World};

use crate::engine::animation::SkeletonInstance;
use crate::engine::assets::model_loader::{LoadedMesh, Model, VertexBoneData};
use crate::engine::ecs::components::{MeshRenderer, Transform};
use crate::engine::math::Aabb;
use crate::engine::rendering::rendering_3d::Vertex3D;

/// A line from the camera through a point of the picture.
#[derive(Debug, Clone, Copy)]
pub struct Ray {
    pub origin: Vec3,
    /// Of any length: distances along the ray are counted in it.
    pub direction: Vec3,
    /// How far the camera sees, along the ray.
    pub reach: f32,
}

/// The triangles of a mesh, as the scene knows it by path.
pub enum PickGeometry {
    Model(Arc<Model>),
    Primitive(Vec<Vertex3D>, Vec<u32>),
}

/// What [`pick`] asks its host for: the renderer has the boxes, the asset
/// cache the triangles.
pub trait PickSource {
    /// Whether the entity is drawn at all.
    fn is_shown(&self, entity: Entity) -> bool;
    fn world_matrix(&self, entity: Entity) -> Mat4;
    /// The boxes of the parts of a mesh, in its own space.
    fn bounds(&self, mesh_path: &str) -> Vec<Aabb>;
    fn geometry(&self, mesh_path: &str) -> Option<PickGeometry>;
}

/// The nearest drawn entity that the ray meets. Triangles count from both
/// sides, as they are drawn.
pub fn pick(world: &World, ray: Ray, source: &dyn PickSource) -> Option<Entity> {
    let mut near: Vec<(f32, Entity, Ray)> = Vec::new();
    for (entity, (_, mesh, skeleton)) in world
        .query::<(&Transform, &MeshRenderer, Option<&SkeletonInstance>)>()
        .iter()
    {
        if !mesh.visible || mesh.mesh_path.is_empty() || !source.is_shown(entity) {
            continue;
        }
        let Some(local) = ray.into_space_of(source.world_matrix(entity)) else {
            continue;
        };
        let palette = skeleton.map_or(&[][..], |s| &s.palette);
        let boxes = source.bounds(&mesh.mesh_path);
        let enters = boxes.iter().filter_map(|b| {
            // The box is of the pose the mesh was made in.
            let b = posed_box(*b, palette);
            local.enters(b.min, b.max)
        });
        if let Some(enter) = enters.reduce(f32::min) {
            near.push((enter, entity, local));
        }
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut best: Option<(f32, Entity)> = None;
    for (enter, entity, local) in near {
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
                    .filter_map(|m| local.meets_mesh(m, palette))
                    .reduce(f32::min)
            }
            Some(PickGeometry::Primitive(vertices, indices)) => {
                local.meets(&indices, |i| Some(Vec3::from(vertices.get(i)?.position)))
            }
            None => None,
        };
        if let Some(at) = hit.filter(|at| best.is_none_or(|(b, _)| *at < b)) {
            best = Some((at, entity));
        }
    }
    best.map(|(_, entity)| entity)
}

impl Ray {
    /// The same ray in the space that `to_world` leads out of. Distances along
    /// it stay the same. `None` for an entity that is flat to nothing.
    fn into_space_of(self, to_world: Mat4) -> Option<Ray> {
        let into = to_world.inverse();
        into.is_finite().then(|| Ray {
            origin: into.transform_point3(self.origin),
            direction: into.transform_vector3(self.direction),
            reach: self.reach,
        })
    }

    /// Where the ray enters a box, 0 from inside it.
    fn enters(&self, min: Vec3, max: Vec3) -> Option<f32> {
        let (mut enter, mut leave) = (0.0_f32, self.reach);
        for axis in 0..3 {
            let (from, along) = (self.origin[axis], self.direction[axis]);
            if along == 0.0 {
                if from < min[axis] || from > max[axis] {
                    return None;
                }
                continue;
            }
            let (a, b) = ((min[axis] - from) / along, (max[axis] - from) / along);
            enter = enter.max(a.min(b));
            leave = leave.min(a.max(b));
        }
        (enter <= leave).then_some(enter)
    }

    fn meets_mesh(&self, mesh: &LoadedMesh, palette: &[Mat4]) -> Option<f32> {
        let at = |i: usize| Some(Vec3::from(mesh.vertices.get(i)?.position));
        match (&mesh.skinning, palette) {
            (_, []) => self.meets(&mesh.indices, at),
            (Some(skin), _) => self.meets(&mesh.indices, |i| posed(at(i)?, skin.get(i)?, palette)),
            // Loaded with the first bone for all of it, so it is drawn there.
            (None, [first, ..]) => {
                self.meets(&mesh.indices, |i| Some(first.transform_point3(at(i)?)))
            }
        }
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

    /// Möller and Trumbore's test, from both sides.
    fn meets_triangle(&self, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
        let (ab, ac) = (b - a, c - a);
        let p = self.direction.cross(ac);
        let det = ab.dot(p);
        if det == 0.0 {
            return None;
        }
        let from_a = self.origin - a;
        let u = from_a.dot(p) / det;
        let q = from_a.cross(ab);
        let v = self.direction.dot(q) / det;
        let t = ac.dot(q) / det;
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0 && t <= self.reach).then_some(t)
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
            let ray = Ray {
                origin: from,
                direction,
                reach: 1000.0,
            };
            pick(&self.world, ray, self)
        }
    }

    impl PickSource for Scene {
        fn is_shown(&self, entity: Entity) -> bool {
            !self.hidden.contains(&entity)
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

    fn hit_where_the_first_bone_is(bone: Option<VertexBoneData>) {
        let (vertices, indices) = create_primitive(PRIMITIVE_CUBE).expect("a primitive");
        let bounds = Aabb::from_points(vertices.iter().map(|v| Vec3::from(v.position)));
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
        });
        let mut scene = Scene::default();
        scene.models.insert("arm.mesh".into(), Arc::new(model));
        let arm = scene.add("arm.mesh", Mat4::from_translation(Vec3::X * 5.0));
        // Far out of the box of the bind pose, more than the box is wide.
        let up = bounds.max.z * 6.0;
        let mut skeleton = SkeletonInstance::from_bones(Vec::new());
        skeleton.palette = vec![Mat4::from_translation(Vec3::Z * up)];
        scene.world.insert_one(arm, skeleton).expect("it is there");
        assert_eq!(scene.pick(Vec3::Z * up, Vec3::X), Some(arm));
        assert_eq!(scene.pick(-Vec3::Z * bounds.max.z * 0.5, Vec3::X), None);
    }

    /// The ray of a point is the inverse of drawing it there.
    #[test]
    fn the_ray_goes_through_what_is_drawn_at_the_point() {
        let mut camera = EditorCamera::new(1600.0, 900.0);
        camera.look_at(Vec3::new(3.0, -7.0, 4.0), Vec3::new(1.0, 2.0, 0.5));
        for drawn in [Vec3::new(1.0, 2.0, 0.5), Vec3::new(3.0, 1.0, 1.0)] {
            let vp = camera.view_projection_matrix();
            let at = crate::engine::camera::world_to_screen(vp, drawn, [0.0, 0.0, 1.0, 1.0]);
            let ray = camera.ray_through(Vec2::from(at.expect("in view")));
            let along = ray.direction.normalize();
            let to = drawn - ray.origin;
            assert!(to.dot(along) > 0.0);
            assert!(to.cross(along).length() < 1e-3, "{drawn} is off the ray");
        }
    }
}
