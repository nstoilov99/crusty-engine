//! Picking in the viewport: what [`pick`] needs to know of the scene, from
//! where the renderer has it.

use glam::Mat4;
use hecs::{Entity, World};
use rust_engine::engine::assets::AssetManager;
use rust_engine::engine::ecs::hierarchy::TransformCache;
use rust_engine::engine::editor::viewport::{pick, PickGeometry, PickSource, Ray};
use rust_engine::engine::math::Aabb;
use rust_engine::engine::rendering::rendering_3d::mesh::create_primitive;

struct Drawn<'a> {
    world: &'a World,
    assets: &'a AssetManager,
    transforms: &'a TransformCache,
}

/// The entity that is drawn where the ray goes.
pub fn entity_on(
    ray: Ray,
    world: &World,
    assets: &AssetManager,
    transforms: &TransformCache,
) -> Option<Entity> {
    let drawn = Drawn {
        world,
        assets,
        transforms,
    };
    pick(world, ray, &drawn)
}

impl PickSource for Drawn<'_> {
    fn is_shown(&self, entity: Entity) -> bool {
        crate::render_loop::is_editor_visible(self.world, entity)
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
        let model = self.assets.models.peek_or_read(mesh_path).ok()?;
        Some(PickGeometry::Model(model))
    }
}
