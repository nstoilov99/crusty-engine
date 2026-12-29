//! What a world lets go of when the files of its models change.

use super::graph::{AnimClipCache, AnimGraphPlanCache, BlendSpaceCache};
use super::SkeletonInstance;
use crate::engine::assets::asset_source::content_key;
use crate::engine::assets::model_manager::ModelManager;
use crate::engine::ecs::components::MeshRenderer;
use crate::engine::ecs::game_world::GameWorld;
use std::collections::BTreeSet;

/// Gives the characters of a world the bones that their models have now, and lets go
/// of its clips and of what was made with them. `changed` has the `content_key` of each
/// model.
pub fn forget_models(
    world: &mut GameWorld,
    models: &ModelManager,
    changed: &BTreeSet<String>,
    clips: &[String],
) {
    let mut posed = world
        .hecs_mut()
        .query::<(&mut SkeletonInstance, &MeshRenderer)>();
    for (_, (skeleton, mesh)) in posed.iter() {
        if changed.contains(&content_key(&mesh.mesh_path)) {
            if let Ok(model) = models.peek_or_read(&mesh.mesh_path) {
                *skeleton = SkeletonInstance::from_bones(model.bones.clone());
            }
        }
    }
    drop(posed);
    let resources = world.resources_mut();
    if let Some(cache) = resources.get_mut::<AnimClipCache>() {
        clips.iter().for_each(|clip| cache.invalidate(clip));
    }
    if let Some(spaces) = resources.get_mut::<BlendSpaceCache>() {
        spaces.invalidate_all();
    }
    if let Some(plans) = resources.get_mut::<AnimGraphPlanCache>() {
        plans.invalidate_all();
    }
}
