use crate::engine::assets::AssetManager;
use crate::engine::physics::PhysicsWorld;
use hecs::World;
use std::sync::Arc;

/// Per-frame rendering statistics collected during the geometry pass.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct RenderCounters {
    /// Number of draw calls submitted this frame.
    pub draw_calls: u32,
    /// Total triangles submitted this frame.
    pub triangles: u32,
    /// Number of material transitions during geometry submission.
    pub material_changes: u32,
    /// Number of entities that passed visibility checks and were rendered.
    pub visible_entities: u32,
    /// Bytes of the buffers and images the engine holds on the GPU.
    #[serde(default)]
    pub gpu_memory_bytes: u64,
}

impl RenderCounters {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// A counter by the name it has in `counters.json`, for a check that
    /// names one (a replay's `AssertCounter`).
    pub fn get(&self, name: &str) -> Option<u64> {
        Some(match name {
            "draw_calls" => self.draw_calls.into(),
            "triangles" => self.triangles.into(),
            "material_changes" => self.material_changes.into(),
            "visible_entities" => self.visible_entities.into(),
            "gpu_memory_bytes" => self.gpu_memory_bytes,
            _ => return None,
        })
    }
}

/// Scene-level resource counts (snapshot, not per-frame).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ResourceCounters {
    pub entity_count: u32,
    pub mesh_count: u32,
    pub texture_count: u32,
    pub rigid_body_count: u32,
}

impl ResourceCounters {
    pub fn collect(
        world: &World,
        asset_manager: &Arc<AssetManager>,
        physics_world: &PhysicsWorld,
    ) -> Self {
        let mesh_count = asset_manager.meshes.read().mesh_count();
        Self {
            entity_count: world.len(),
            mesh_count: mesh_count.min(u32::MAX as usize) as u32,
            texture_count: asset_manager.textures.cache_size().min(u32::MAX as usize) as u32,
            rigid_body_count: physics_world.rigid_body_count(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A counter added to the struct does not compile here until it is
    /// listed, and then fails until [`RenderCounters::get`] knows it: the
    /// struct is taken apart with no `..`.
    #[test]
    fn every_counter_can_be_read_by_name() {
        let counters = RenderCounters {
            draw_calls: 1,
            triangles: 2,
            material_changes: 3,
            visible_entities: 4,
            gpu_memory_bytes: 5_000_000_000,
        };
        let RenderCounters {
            draw_calls,
            triangles,
            material_changes,
            visible_entities,
            gpu_memory_bytes,
        } = counters.clone();
        for (name, value) in [
            ("draw_calls", u64::from(draw_calls)),
            ("triangles", u64::from(triangles)),
            ("material_changes", u64::from(material_changes)),
            ("visible_entities", u64::from(visible_entities)),
            ("gpu_memory_bytes", gpu_memory_bytes),
        ] {
            assert_eq!(counters.get(name), Some(value), "{name}");
        }
        assert_eq!(counters.get("lights"), None);
    }
}
