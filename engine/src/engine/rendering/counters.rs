use crate::engine::assets::AssetManager;
use crate::engine::physics::PhysicsWorld;
use crate::engine::rendering::rendering_3d::shadow::CASCADES;
use hecs::World;
use std::sync::Arc;

/// What one frame drew. The GPU decides which instances that are: the counters
/// that say so come from the CPU's test, in captured frames, and are 0 in others.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct RenderCounters {
    /// Draw calls for meshes, of both passes below and of an outline's mask.
    pub draw_calls: u32,
    /// Triangles of the instances that the camera sees.
    pub triangles: u32,
    /// Number of material transitions during geometry submission.
    pub material_changes: u32,
    /// Instances that the camera sees.
    pub visible_entities: u32,
    /// Draws of the geometry pass whose arguments the GPU wrote.
    #[serde(default)]
    pub geometry_indirect_draws: u32,
    /// Draws of the shadow pass whose arguments the GPU wrote, for each cascade.
    #[serde(default)]
    pub shadow_indirect_draws: [u32; CASCADES],
    /// Instances that each cascade holds.
    #[serde(default)]
    pub shadow_instances: [u32; CASCADES],
    /// Triangles of the instances that each cascade holds.
    #[serde(default)]
    pub shadow_triangles: [u32; CASCADES],
    /// Which instances the camera saw, and with which meshes: equal for the
    /// same set in any order.
    #[serde(default)]
    pub visible_fingerprint: u64,
    /// Bytes of the buffers and images the engine holds on the GPU.
    #[serde(default)]
    pub gpu_memory_bytes: u64,
    /// 1 if the frame's velocities go on from the last frame, 0 if nothing is
    /// known of that and they are all zero.
    #[serde(default)]
    pub has_last_frame: u32,
    /// Point and spot lights that the GPU got.
    #[serde(default)]
    pub lights: u32,
    /// Those whose sphere touches the camera's view.
    #[serde(default)]
    pub lights_in_view: u32,
    /// Lights of the cluster of the view that has the most. Only in a frame that is
    /// checked (`xtask verify`) and whose pixels read the clusters; else 0.
    #[serde(default)]
    pub max_lights_in_cluster: u32,
}

impl RenderCounters {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// A counter by the name it has in `counters.json`, for a check that
    /// names one (a replay's `AssertCounter`). Of the cascades, the sum.
    pub fn get(&self, name: &str) -> Option<u64> {
        let sum = |cascades: &[u32]| cascades.iter().copied().map(u64::from).sum();
        Some(match name {
            "draw_calls" => self.draw_calls.into(),
            "triangles" => self.triangles.into(),
            "material_changes" => self.material_changes.into(),
            "visible_entities" => self.visible_entities.into(),
            "geometry_indirect_draws" => self.geometry_indirect_draws.into(),
            "shadow_indirect_draws" => sum(&self.shadow_indirect_draws),
            "shadow_instances" => sum(&self.shadow_instances),
            "shadow_triangles" => sum(&self.shadow_triangles),
            "visible_fingerprint" => self.visible_fingerprint,
            "gpu_memory_bytes" => self.gpu_memory_bytes,
            "has_last_frame" => self.has_last_frame.into(),
            "lights" => self.lights.into(),
            "lights_in_view" => self.lights_in_view.into(),
            "max_lights_in_cluster" => self.max_lights_in_cluster.into(),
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
            geometry_indirect_draws: 6,
            shadow_indirect_draws: [8, 1, 0, 0],
            shadow_instances: [9, 0, 2, 0],
            shadow_triangles: [10, 0, 0, 3],
            visible_fingerprint: u64::MAX,
            gpu_memory_bytes: 5_000_000_000,
            has_last_frame: 11,
            lights: 12,
            lights_in_view: 13,
            max_lights_in_cluster: 14,
        };
        let RenderCounters {
            draw_calls,
            triangles,
            material_changes,
            visible_entities,
            geometry_indirect_draws,
            shadow_indirect_draws,
            shadow_instances,
            shadow_triangles,
            visible_fingerprint,
            gpu_memory_bytes,
            has_last_frame,
            lights,
            lights_in_view,
            max_lights_in_cluster,
        } = counters.clone();
        for (name, value) in [
            ("draw_calls", u64::from(draw_calls)),
            ("triangles", u64::from(triangles)),
            ("material_changes", u64::from(material_changes)),
            ("visible_entities", u64::from(visible_entities)),
            ("geometry_indirect_draws", geometry_indirect_draws.into()),
            (
                "shadow_indirect_draws",
                shadow_indirect_draws.iter().sum::<u32>().into(),
            ),
            (
                "shadow_instances",
                shadow_instances.iter().sum::<u32>().into(),
            ),
            (
                "shadow_triangles",
                shadow_triangles.iter().sum::<u32>().into(),
            ),
            ("visible_fingerprint", visible_fingerprint),
            ("gpu_memory_bytes", gpu_memory_bytes),
            ("has_last_frame", has_last_frame.into()),
            ("lights", lights.into()),
            ("lights_in_view", lights_in_view.into()),
            ("max_lights_in_cluster", max_lights_in_cluster.into()),
        ] {
            assert_eq!(counters.get(name), Some(value), "{name}");
        }
        assert_eq!(counters.get("lamps"), None);
    }
}
