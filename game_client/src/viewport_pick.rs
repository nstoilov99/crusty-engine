//! Picking in the viewport: what [`pick`] needs to know of the scene, from
//! where the renderer has it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use glam::Mat4;
use hecs::{Entity, World};
use rust_engine::engine::assets::{AssetManager, Model};
use rust_engine::engine::ecs::components::MeshRenderer;
use rust_engine::engine::ecs::hierarchy::{is_editor_visible, TransformCache};
use rust_engine::engine::editor::viewport::{pick, PickGeometry, PickSource};
use rust_engine::engine::math::{Aabb, Ray};
use rust_engine::engine::rendering::rendering_3d::mesh::create_primitive;

/// Models that are not kept anywhere else, for as long as the pointer looks for
/// an object: it asks for the same ones every frame.
#[derive(Default)]
pub struct ReadModels(RefCell<HashMap<String, Arc<Model>>>);

impl ReadModels {
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }
}

struct Drawn<'a> {
    world: &'a World,
    assets: &'a AssetManager,
    transforms: &'a TransformCache,
    read: &'a ReadModels,
}

/// The entity that is drawn where the ray goes, and how far along it.
pub fn entity_on(
    ray: Ray,
    world: &World,
    assets: &AssetManager,
    transforms: &TransformCache,
    read: &ReadModels,
) -> Option<(Entity, f32)> {
    let drawn = Drawn {
        world,
        assets,
        transforms,
        read,
    };
    pick(world, ray, &drawn)
}

/// The box around all meshes in `world`. None for a world without any.
pub fn bounds_of(world: &World, assets: &AssetManager, places: &TransformCache) -> Option<Aabb> {
    let meshes = assets.meshes.read();
    let mut drawn = world.query::<&MeshRenderer>();
    let corners = drawn.iter().flat_map(|(entity, mesh)| {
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
        let model = self.assets.models.peek_or_read(mesh_path).ok()?;
        let path = mesh_path.to_string();
        self.read.0.borrow_mut().insert(path, model.clone());
        Some(PickGeometry::Model(model))
    }
}
