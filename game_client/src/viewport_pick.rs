//! Picking in the viewport: what [`pick`] needs to know of the scene, from
//! where the renderer has it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat4, Vec2, Vec3};
use hecs::{Entity, World};
use rust_engine::engine::assets::{AssetManager, Model};
use rust_engine::engine::camera::CameraView;
use rust_engine::engine::ecs::components::{EditorLocked, MeshRenderer, Transform};
use rust_engine::engine::ecs::hierarchy::{
    children_of, is_editor_visible, is_marked, TransformCache,
};
use rust_engine::engine::editor::viewport::{in_box, pick, PickGeometry, PickSource};
use rust_engine::engine::math::{Aabb, WorldRay};
use rust_engine::engine::rendering::rendering_3d::mesh::create_primitive;
use rust_engine::engine::world::LoadedWorld;

/// Models that are not kept anywhere else, for as long as the pointer looks for
/// an object: it asks for the same ones every frame.
#[derive(Default)]
pub struct ReadModels(RefCell<HashMap<String, Arc<Model>>>);

impl ReadModels {
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

/// Whether what is locked is there.
#[derive(Clone, Copy, PartialEq)]
pub enum Locked {
    /// For a selection.
    Skip,
    Hit,
}

struct Drawn<'a> {
    world: &'a World,
    assets: &'a AssetManager,
    transforms: &'a TransformCache,
    read: &'a ReadModels,
    locked: Locked,
    /// The streamed one, whose ground has no file to read.
    ground: Option<&'a LoadedWorld>,
}

/// The entity that is drawn where the ray goes, and how far along it.
pub fn entity_on(
    ray: WorldRay,
    world: &World,
    assets: &AssetManager,
    transforms: &TransformCache,
    read: &ReadModels,
    locked: Locked,
    ground: Option<&LoadedWorld>,
) -> Option<(Entity, f32)> {
    let drawn = Drawn {
        world,
        assets,
        transforms,
        read,
        locked,
        ground,
    };
    pick(world, ray, &drawn)
}

/// What a box on the picture selects: [`in_box`].
pub fn entities_in(
    area: [Vec2; 2],
    camera: &CameraView,
    world: &World,
    assets: &AssetManager,
    transforms: &TransformCache,
) -> Vec<Entity> {
    let drawn = Drawn {
        world,
        assets,
        transforms,
        read: &ReadModels::default(),
        locked: Locked::Skip,
        // It is for what stands on the ground.
        ground: None,
    };
    in_box(world, camera, area, &drawn)
}

/// The box around all meshes in `world`. None for a world without any.
pub fn bounds_of(world: &World, assets: &AssetManager, places: &TransformCache) -> Option<Aabb> {
    let mut drawn = world.query::<&MeshRenderer>();
    let all: Vec<_> = drawn.iter().map(|(entity, _)| entity).collect();
    bounds_among(world, assets, places, &all)
}

/// The box around the meshes of `tops` and of all below them. One without any is in it with
/// its place.
pub fn bounds_below(
    world: &World,
    assets: &AssetManager,
    places: &TransformCache,
    tops: &[Entity],
) -> Option<Aabb> {
    let drawn = |all: &[Entity]| bounds_among(world, assets, places, all);
    bounds_with(world, places, tops, drawn)
}

/// `drawn`: the box around the meshes of some entities.
fn bounds_with(
    world: &World,
    places: &TransformCache,
    tops: &[Entity],
    drawn: impl Fn(&[Entity]) -> Option<Aabb>,
) -> Option<Aabb> {
    let bounds = tops.iter().filter_map(|&top| {
        let mut all = vec![top];
        let mut next = 0;
        while let Some(&entity) = all.get(next) {
            all.extend(children_of(world, entity));
            next += 1;
        }
        drawn(&all).or_else(|| {
            let has_place = world.satisfies::<&Transform>(top).unwrap_or(false);
            let at = places.get_world(top).w_axis.truncate();
            has_place.then(|| Aabb::new(at - Vec3::ONE, at + Vec3::ONE))
        })
    });
    let corners: Vec<_> = bounds.flat_map(|it| [it.min, it.max]).collect();
    (!corners.is_empty()).then(|| Aabb::from_points(corners))
}

fn bounds_among(
    world: &World,
    assets: &AssetManager,
    places: &TransformCache,
    entities: &[Entity],
) -> Option<Aabb> {
    let meshes = assets.meshes.read();
    let drawn = entities.iter().filter_map(|&entity| {
        let mesh = world.get::<&MeshRenderer>(entity).ok()?;
        Some((entity, mesh))
    });
    let corners = drawn.flat_map(|(entity, mesh)| {
        let parts = meshes.indices_for_path(&mesh.mesh_path).unwrap_or_default();
        let parts = parts.iter().filter_map(|&i| meshes.get(i));
        let at = places.get_world(entity);
        let parts = parts.map(move |it| Aabb::new(it.aabb_min, it.aabb_max).transformed(&at));
        parts.flat_map(|it| [it.min, it.max]).collect::<Vec<_>>()
    });
    let corners: Vec<_> = corners.collect();
    (!corners.is_empty()).then(|| Aabb::from_points(corners))
}

impl PickSource for Drawn<'_> {
    fn is_shown(&self, entity: Entity) -> bool {
        is_editor_visible(self.world, entity)
    }

    fn is_locked(&self, entity: Entity) -> bool {
        self.locked == Locked::Skip && is_marked::<EditorLocked>(self.world, entity)
    }

    fn world_matrix(&self, entity: Entity) -> Mat4 {
        self.transforms.get_world(entity)
    }

    fn bounds(&self, mesh_path: &str) -> Vec<Aabb> {
        let meshes = self.assets.meshes.read();
        let parts = meshes.indices_for_path(mesh_path).unwrap_or_default();
        let parts = parts.iter().filter_map(|&i| meshes.get(i));
        parts.map(|m| Aabb::new(m.aabb_min, m.aabb_max)).collect()
    }

    fn geometry(&self, mesh_path: &str) -> Option<PickGeometry> {
        if let Some((vertices, indices)) = create_primitive(mesh_path) {
            return Some(PickGeometry::Primitive(vertices, indices));
        }
        if let Some(model) = self.read.0.borrow().get(mesh_path) {
            return Some(PickGeometry::Model(model.clone()));
        }
        let ground = self.ground.and_then(|it| it.ground_model(mesh_path));
        let model = match ground {
            Some(model) => Arc::new(model),
            None => self.assets.models.peek_or_read(mesh_path).ok()?,
        };
        let path = mesh_path.to_string();
        self.read.0.borrow_mut().insert(path, model.clone());
        Some(PickGeometry::Model(model))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_light_far_from_a_selected_mesh_is_in_the_frame_too() {
        let mut world = World::new();
        let at = |x: f32| Transform::new(Vec3::new(x, 0.0, 0.0));
        let (mesh, light) = (world.spawn((at(0.0),)), world.spawn((at(50.0),)));
        let mut places = TransformCache::new();
        places.propagate(&mut world);
        let cube = Aabb::new(Vec3::splat(-0.5), Vec3::splat(0.5));
        let drawn = |all: &[Entity]| all.contains(&mesh).then_some(cube);

        let of = |tops: &[Entity]| bounds_with(&world, &places, tops, drawn).unwrap();
        assert_eq!(of(&[mesh]).max.x, 0.5);
        assert_eq!(of(&[mesh, light]).max.x, 51.0);
        assert_eq!(of(&[light]).min.x, 49.0);
    }
}
